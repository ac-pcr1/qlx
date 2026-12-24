//! QLX store (port of `src/look/store.js`): the data folder mirrored to an S3 bucket, so a hosted redeploy keeps the
//! show. Off unless `QLX_STORE` names a store. Same variables, same key layout (`<prefix>/<folder name>/<file>`) and
//! same behaviour as Node, so a bucket written by either copy is read by the other.
//!
//!   start:   every object under the prefix is written into the folder (newer copies only), before the show loads.
//!            An empty bucket: start as without a store and upload what the server makes.
//!   running: the folder is checked every 2 s; a new or changed file is uploaded, a removed one deleted.
//!   stop:    one last upload, at most 5 s.
//!   errors:  missing variables, or a bucket that can't be read at start: one log line, then local-only for the run
//!            (so the bucket's copy is never replaced by a fresh import). A failed upload is kept and retried,
//!            backing off to once a minute.
//! Credentials, in order: AWS_ACCESS_KEY_ID/AWS_SECRET_ACCESS_KEY, the shared files (profile static keys or
//! credential_process), web identity token, container credentials, EC2 instance metadata.

use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Env = HashMap<String, String>;

fn sha256_hex(b: &[u8]) -> String { Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect() }
fn hmac(k: &[u8], s: &str) -> Vec<u8> { let mut m = <Hmac<Sha256> as Mac>::new_from_slice(k).unwrap(); m.update(s.as_bytes()); m.finalize().into_bytes().to_vec() }

/// `encodeURIComponent`, with `!'()*` encoded too.
pub fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() { if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { o.push(b as char) } else { o.push_str(&format!("%{b:02X}")) } }
    o
}
pub fn enc_path(p: &str) -> String { p.split('/').map(enc).collect::<Vec<_>>().join("/") }

fn xml_text(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(j) = tail.find(';').filter(|j| *j <= 10) {
            let e = &tail[1..j];
            let rep = match e.to_ascii_lowercase().as_str() {
                "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
                x if x.starts_with("#x") => u32::from_str_radix(&x[2..], 16).ok().and_then(char::from_u32),
                x if x.starts_with('#') => x[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = rep { out.push(c); rest = &tail[j + 1..]; continue; }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}
fn tag(xml: &str, name: &str) -> Option<String> {
    let (o, c) = (format!("<{name}>"), format!("</{name}>"));
    let i = xml.find(&o)? + o.len();
    let j = xml[i..].find(&c)? + i;
    Some(xml_text(&xml[i..j]))
}

// ---- configuration ----

#[derive(Clone, Debug, PartialEq)]
pub struct StoreConfig {
    pub name: String, pub title: String, pub bucket: String, pub prefix: String, pub region: String, pub endpoint: String,
    pub path_style: bool, pub vars: Vec<String>, pub url: String, pub problem: Option<String>,
}

/// The store named by `QLX_STORE`, from the environment; None when it is not set.
pub fn store_config(env: &Env) -> Option<StoreConfig> {
    let name = env.get("QLX_STORE").map(|s| s.trim().to_string()).unwrap_or_default();
    if name.is_empty() { return None; }
    let up: String = { let mut s = String::new(); let mut sep = false; for c in name.to_uppercase().chars() { if c.is_ascii_alphanumeric() { s.push(c); sep = false } else if !sep { s.push('_'); sep = true } } s };
    let head = format!("STUDIOSHARE_STORE_{up}_");
    let mut vars: Vec<String> = env.keys().filter(|k| k.to_uppercase().starts_with(&head)).cloned().collect();
    vars.sort();
    // First variable whose name (after the head) is one of `exact`; else the first containing one of `has`.
    let find = |exact: &[&str], has: &[&str]| -> String {
        let pick = |f: &dyn Fn(&str) -> bool| vars.iter().find(|v| f(&v[head.len()..].to_uppercase())).map(|k| env[k].trim().to_string());
        pick(&|s| exact.contains(&s)).or_else(|| pick(&|s| has.iter().any(|h| s.contains(h)))).unwrap_or_default()
    };
    let set = |k: &str| env.get(k).filter(|v| !v.is_empty()).cloned();
    let mut bucket = set("QLX_STORE_BUCKET").unwrap_or_else(|| find(&["BUCKET", "BUCKET_NAME", "NAME"], &["BUCKET"]));
    let mut prefix = env.get("QLX_STORE_PREFIX").cloned().unwrap_or_else(|| find(&["PREFIX", "BUCKET_PREFIX", "KEY_PREFIX", "PATH"], &["PREFIX"]));
    let url = find(&["URL", "URI", "BUCKET_URL", "ENDPOINT"], &["URL", "URI", "ENDPOINT"]);
    let mut region = set("QLX_STORE_REGION").unwrap_or_else(|| find(&[], &["REGION"]));
    if region.is_empty() { region = set("AWS_REGION").or_else(|| set("AWS_DEFAULT_REGION")).unwrap_or_default(); }
    if !url.is_empty() {
        let l = url.to_lowercase();
        let m: Option<(String, String, String)> = if l.starts_with("s3://") {
            let r = &url[5..];
            let (b, p) = r.split_once('/').unwrap_or((r, ""));
            if b.is_empty() { None } else { Some((b.to_string(), p.to_string(), String::new())) }
        } else if l.starts_with("http://") || l.starts_with("https://") {
            let r = &url[url.find("://").unwrap() + 3..];
            let (host, p) = r.split_once('/').unwrap_or((r, ""));
            let h = host.to_lowercase();
            h.strip_suffix(".amazonaws.com").and_then(|x| {
                let i = x.rfind(".s3")?;
                let (b, rest) = (&host[..i], &x[i + 3..]);
                if b.is_empty() { return None; }
                let reg = rest.strip_prefix('.').or_else(|| rest.strip_prefix('-')).unwrap_or("");
                if !rest.is_empty() && !rest.starts_with('.') && !rest.starts_with('-') { return None; }
                Some((b.to_string(), p.to_string(), if reg == "dualstack" { String::new() } else { reg.to_string() }))
            })
        } else { None };
        if let Some((b, p, r)) = m {
            if bucket.is_empty() { bucket = b; }
            if prefix.is_empty() { prefix = p; }
            if region.is_empty() { region = r; }
        }
    }
    let endpoint = env.get("QLX_STORE_ENDPOINT").map(|e| e.trim_end_matches('/').to_string()).unwrap_or_default();
    let path_style = match set("QLX_STORE_PATH_STYLE") { Some(v) => v != "0", None => !endpoint.is_empty() || bucket.contains('.') };
    let problem = bucket.is_empty().then(|| format!("no bucket for store {name}: set QLX_STORE_BUCKET"));
    let title: String = env.get("QLX_STORE_LABEL").map(|s| s.trim().chars().take(40).collect()).filter(|s: &String| !s.is_empty()).unwrap_or_else(|| name.clone());
    Some(StoreConfig { name, title, bucket, prefix: prefix.trim_matches('/').to_string(), region: if region.is_empty() { "us-east-1".into() } else { region }, endpoint, path_style, vars, url, problem })
}

// ---- SigV4 ----

#[derive(Clone, Debug)]
pub struct Credentials { pub access_key_id: String, pub secret_access_key: String, pub session_token: Option<String>, pub expires_ms: f64 }

/// Sign one S3 request. `path` is the already-encoded path, `query` the already-encoded `k=v` pairs. Returns the
/// headers to send (lower-case, `host` left out): authorization, x-amz-date, x-amz-content-sha256, token.
pub fn sign_s3(method: &str, host: &str, path: &str, query: &[(String, String)], headers: &[(&str, &str)], body: &[u8], region: &str, c: &Credentials, now: SystemTime) -> Vec<(String, String)> {
    let t = time::OffsetDateTime::from(now);
    let amz = format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", t.year(), t.month() as u8, t.day(), t.hour(), t.minute(), t.second());
    let day = amz[..8].to_string();
    let day = day.as_str();
    let payload = sha256_hex(body);
    let mut h: BTreeMap<String, String> = headers.iter().map(|(k, v)| (k.to_lowercase(), v.trim().to_string())).collect();
    h.insert("host".into(), host.into());
    h.insert("x-amz-date".into(), amz.clone());
    h.insert("x-amz-content-sha256".into(), payload.clone());
    if let Some(tok) = &c.session_token { h.insert("x-amz-security-token".into(), tok.clone()); }
    let names: Vec<&String> = h.keys().collect();
    let mut q: Vec<(String, String)> = query.to_vec();
    q.sort();
    let query_s = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let signed = names.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(";");
    let canonical = [method.to_string(), if path.is_empty() { "/".into() } else { path.to_string() }, query_s, names.iter().map(|n| format!("{n}:{}\n", h[*n])).collect::<String>(), signed.clone(), payload].join("\n");
    let scope = format!("{day}/{region}/s3/aws4_request");
    let to_sign = ["AWS4-HMAC-SHA256".to_string(), amz, scope.clone(), sha256_hex(canonical.as_bytes())].join("\n");
    let k = hmac(&hmac(&hmac(&hmac(format!("AWS4{}", c.secret_access_key).as_bytes(), day), region), "s3"), "aws4_request");
    let sig: String = hmac(&k, &to_sign).iter().map(|x| format!("{x:02x}")).collect();
    let mut out: Vec<(String, String)> = h.into_iter().filter(|(k, _)| k != "host").collect();
    out.push(("authorization".into(), format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={sig}", c.access_key_id)));
    out
}

// ---- credentials ----

fn now_ms() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0) }

fn agent(timeout: Duration) -> ureq::Agent {
    let _ = super::tls::ring_provider().install_default();
    ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_global(Some(timeout)).build())
}
fn body_bytes(r: ureq::http::Response<ureq::Body>) -> Vec<u8> { r.into_body().with_config().limit(u64::MAX).read_to_vec().unwrap_or_default() }
/// The whole body, or an error when the answer was cut short or timed out.
fn whole_body(r: ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, StoreError> {
    r.into_body().with_config().limit(u64::MAX).read_to_vec().map_err(|e| StoreError { code: "NetworkError".into(), message: format!("answer cut short: {e}"), status: None })
}
fn body_text(r: ureq::http::Response<ureq::Body>) -> String { String::from_utf8_lossy(&body_bytes(r)).to_string() }
fn expiry(s: &str) -> f64 {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).map(|t| t.unix_timestamp() as f64 * 1000.0).unwrap_or(f64::INFINITY)
}

/// An INI file as `{ section: { key: value } }`. `~/.aws/config` names sections "profile x" (except default).
pub fn parse_ini(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut cur: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') { continue; }
        if line.starts_with('[') && line.ends_with(']') { let n = line[1..line.len() - 1].trim().to_string(); out.entry(n.clone()).or_default(); cur = Some(n); continue; }
        if let (Some((k, v)), Some(c)) = (line.split_once('='), &cur) { out.get_mut(c).unwrap().insert(k.trim().to_lowercase(), v.trim().to_string()); }
    }
    out
}

fn run_process(cmd: &str) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let cmd = cmd.to_string();
    std::thread::spawn(move || {
        #[cfg(windows)]
        let o = std::process::Command::new("cmd").args(["/C", &cmd]).output();
        #[cfg(not(windows))]
        let o = std::process::Command::new("sh").args(["-c", &cmd]).output();
        let _ = tx.send(o);
    });
    match rx.recv_timeout(Duration::from_secs(30)) {
        Ok(Ok(o)) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).to_string()),
        Ok(Ok(o)) => Err(format!("exit {}", o.status)),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("timed out".into()),
    }
}

/// The shared-file profile: static keys, else `credential_process` (a command that prints
/// `{ AccessKeyId, SecretAccessKey, SessionToken, Expiration }`).
pub fn profile_credentials(env: &Env, profile: Option<&str>) -> Result<Option<Credentials>, String> {
    let profile = profile.map(String::from).or_else(|| env.get("AWS_PROFILE").cloned()).unwrap_or_else(|| "default".into());
    let home = env.get("HOME").or_else(|| env.get("USERPROFILE")).cloned().unwrap_or_default();
    let read = |f: PathBuf| std::fs::read_to_string(f).map(|t| parse_ini(&t)).unwrap_or_default();
    let creds = read(env.get("AWS_SHARED_CREDENTIALS_FILE").map(PathBuf::from).unwrap_or_else(|| Path::new(&home).join(".aws").join("credentials")));
    let cfg = read(env.get("AWS_CONFIG_FILE").map(PathBuf::from).unwrap_or_else(|| Path::new(&home).join(".aws").join("config")));
    let conf = cfg.get(&if profile == "default" { "default".to_string() } else { format!("profile {profile}") }).or_else(|| cfg.get(&profile)).cloned().unwrap_or_default();
    let mut p = conf;
    if let Some(c) = creds.get(&profile) { p.extend(c.clone()); }
    if let (Some(k), Some(s)) = (p.get("aws_access_key_id"), p.get("aws_secret_access_key")) {
        return Ok(Some(Credentials { access_key_id: k.clone(), secret_access_key: s.clone(), session_token: p.get("aws_session_token").cloned(), expires_ms: f64::INFINITY }));
    }
    if let Some(cmd) = p.get("credential_process") {
        let out = run_process(cmd).map_err(|e| format!("credential_process for profile {profile}: {e}"))?;
        let j: Value = serde_json::from_str(&out).map_err(|e| format!("credential_process for profile {profile}: {e}"))?;
        let (Some(k), Some(s)) = (j["AccessKeyId"].as_str(), j["SecretAccessKey"].as_str()) else { return Err(format!("credential_process for profile {profile}: no keys")) };
        return Ok(Some(Credentials { access_key_id: k.into(), secret_access_key: s.into(), session_token: j["SessionToken"].as_str().map(String::from), expires_ms: j["Expiration"].as_str().map_or(f64::INFINITY, expiry) }));
    }
    Ok(None)
}

pub struct CredentialChain { env: Env, region: String, profile: Option<String>, cached: Mutex<Option<(Credentials, String)>> }

impl CredentialChain {
    pub fn new(env: Env, region: &str, profile: Option<String>) -> Self { Self { env, region: region.into(), profile, cached: Mutex::new(None) } }
    pub fn source(&self) -> Option<String> { self.cached.lock().unwrap().as_ref().map(|c| c.1.clone()) }
    /// Fixed credentials (a location's own access key): the chain is not searched.
    pub fn with_fixed(self, c: Credentials) -> Self { *self.cached.lock().unwrap() = Some((c, "fixed".into())); self }
    pub fn get(&self) -> Result<Credentials, StoreError> {
        if let Some((c, _)) = &*self.cached.lock().unwrap() { if c.expires_ms - now_ms() > 5.0 * 60_000.0 { return Ok(c.clone()); } }
        let e = &self.env;
        let mut tried: Vec<(&str, Option<Credentials>)> = vec![];
        if self.profile.is_none() {
            if let (Some(k), Some(s)) = (e.get("AWS_ACCESS_KEY_ID").filter(|v| !v.is_empty()), e.get("AWS_SECRET_ACCESS_KEY").filter(|v| !v.is_empty())) {
                tried.push(("environment", Some(Credentials { access_key_id: k.clone(), secret_access_key: s.clone(), session_token: e.get("AWS_SESSION_TOKEN").cloned().filter(|v| !v.is_empty()), expires_ms: f64::INFINITY })));
            }
        }
        let load: [(&str, &dyn Fn() -> Result<Option<Credentials>, String>); 4] = [
            ("shared file", &|| profile_credentials(e, self.profile.as_deref())),
            ("web identity", &|| if self.profile.is_some() { Ok(None) } else { self.web_identity() }),
            ("container", &|| if self.profile.is_some() { Ok(None) } else { self.container() }),
            ("instance metadata", &|| if self.profile.is_some() { Ok(None) } else { self.imds() }),
        ];
        for (name, c) in tried { if let Some(c) = c { *self.cached.lock().unwrap() = Some((c.clone(), name.into())); return Ok(c); } }
        for (name, f) in load {
            if let Some(c) = f().map_err(|m| StoreError { code: "NoCredentials".into(), message: m, status: None })? {
                *self.cached.lock().unwrap() = Some((c.clone(), name.into()));
                return Ok(c);
            }
        }
        Err(StoreError { code: "NoCredentials".into(), status: None, message: match &self.profile {
            Some(p) => format!("no AWS credentials for profile {p}"),
            None => "no AWS credentials (environment, shared files, web identity, container or instance metadata)".into() } })
    }
    fn web_identity(&self) -> Result<Option<Credentials>, String> {
        let e = &self.env;
        let (Some(file), Some(role)) = (e.get("AWS_WEB_IDENTITY_TOKEN_FILE").filter(|v| !v.is_empty()), e.get("AWS_ROLE_ARN").filter(|v| !v.is_empty())) else { return Ok(None) };
        let token = std::fs::read_to_string(file).map_err(|e| e.to_string())?.trim().to_string();
        let region = e.get("AWS_REGION").or_else(|| e.get("AWS_DEFAULT_REGION")).cloned().unwrap_or_else(|| self.region.clone());
        let session = e.get("AWS_ROLE_SESSION_NAME").cloned().unwrap_or_else(|| format!("qlx-{}", now_ms() as u64));
        let form = format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&RoleArn={}&RoleSessionName={}&WebIdentityToken={}", enc(role), enc(&session), enc(&token));
        let r = agent(Duration::from_secs(5)).post(&format!("https://sts.{region}.amazonaws.com/")).header("content-type", "application/x-www-form-urlencoded").send(form.as_bytes()).map_err(|e| e.to_string())?;
        let ok = r.status().is_success();
        let st = r.status().as_u16();
        let x = body_text(r);
        if !ok { return Err(format!("STS {st} {}", tag(&x, "Code").unwrap_or_default()).trim().to_string()); }
        Ok(Some(Credentials { access_key_id: tag(&x, "AccessKeyId").unwrap_or_default(), secret_access_key: tag(&x, "SecretAccessKey").unwrap_or_default(),
            session_token: tag(&x, "SessionToken"), expires_ms: tag(&x, "Expiration").map_or(f64::INFINITY, |s| expiry(&s)) }))
    }
    fn container(&self) -> Result<Option<Credentials>, String> {
        let e = &self.env;
        let (rel, full) = (e.get("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").filter(|v| !v.is_empty()), e.get("AWS_CONTAINER_CREDENTIALS_FULL_URI").filter(|v| !v.is_empty()));
        if rel.is_none() && full.is_none() { return Ok(None); }
        let auth = match e.get("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE") { Some(f) => std::fs::read_to_string(f).ok().map(|s| s.trim().to_string()), None => e.get("AWS_CONTAINER_AUTHORIZATION_TOKEN").cloned() };
        let url = match rel { Some(r) => format!("http://169.254.170.2{r}"), None => full.unwrap().clone() };
        let mut req = agent(Duration::from_secs(3)).get(&url);
        if let Some(a) = &auth { req = req.header("authorization", a.as_str()); }
        let r = req.call().map_err(|e| e.to_string())?;
        if !r.status().is_success() { return Err(format!("container credentials {}", r.status().as_u16())); }
        let j: Value = serde_json::from_slice(&body_bytes(r)).map_err(|e| e.to_string())?;
        Ok(Some(Credentials { access_key_id: j["AccessKeyId"].as_str().unwrap_or("").into(), secret_access_key: j["SecretAccessKey"].as_str().unwrap_or("").into(),
            session_token: j["Token"].as_str().map(String::from), expires_ms: j["Expiration"].as_str().map_or(f64::INFINITY, expiry) }))
    }
    fn imds(&self) -> Result<Option<Credentials>, String> {
        if self.env.get("AWS_EC2_METADATA_DISABLED").map_or(false, |v| v.eq_ignore_ascii_case("true")) { return Ok(None); }
        let base = "http://169.254.169.254/latest";
        let a = agent(Duration::from_secs(1));
        let Ok(tr) = a.put(&format!("{base}/api/token")).header("x-aws-ec2-metadata-token-ttl-seconds", "21600").send_empty() else { return Ok(None) };
        let tok = body_text(tr);
        let get = |p: String| a.get(&format!("{base}{p}")).header("x-aws-ec2-metadata-token", tok.as_str()).call().map_err(|e| e.to_string()).map(body_text);
        let role = get("/meta-data/iam/security-credentials/".into())?.lines().next().unwrap_or("").trim().to_string();
        if role.is_empty() { return Ok(None); }
        let j: Value = serde_json::from_str(&get(format!("/meta-data/iam/security-credentials/{role}"))?).map_err(|e| e.to_string())?;
        Ok(Some(Credentials { access_key_id: j["AccessKeyId"].as_str().unwrap_or("").into(), secret_access_key: j["SecretAccessKey"].as_str().unwrap_or("").into(),
            session_token: j["Token"].as_str().map(String::from), expires_ms: j["Expiration"].as_str().map_or(f64::INFINITY, expiry) }))
    }
}

// ---- S3 client ----

#[derive(Debug, Clone)]
pub struct StoreError { pub code: String, pub message: String, pub status: Option<u16> }
impl std::fmt::Display for StoreError { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{}", self.message) } }

#[derive(Clone, Debug)]
pub struct Object { pub key: String, pub size: u64, pub modified_ms: f64 }

pub struct S3Store {
    pub bucket: String, region: Mutex<String>, endpoint: String, path_style: bool, credentials: CredentialChain, timeout: Duration,
}

impl S3Store {
    pub fn new(bucket: &str, region: &str, endpoint: &str, path_style: bool, credentials: CredentialChain) -> Self {
        Self { bucket: bucket.into(), region: Mutex::new(region.into()), endpoint: endpoint.trim_end_matches('/').into(), path_style, credentials, timeout: Duration::from_secs(30) }
    }
    /// `(url, host, encoded path)` for a key.
    fn locate(&self, key: &str, region: &str) -> (String, String, String) {
        let k = enc_path(key);
        if !self.endpoint.is_empty() {
            let rest = self.endpoint.split_once("://").map(|x| x.1).unwrap_or(&self.endpoint);
            let host = rest.split('/').next().unwrap_or("").to_string();
            let path = format!("/{}/{k}", self.bucket);
            return (format!("{}{path}", self.endpoint), host, path);
        }
        let h = format!("s3.{region}.amazonaws.com");
        if self.path_style { let path = format!("/{}/{k}", self.bucket); (format!("https://{h}{path}"), h, path) }
        else { let host = format!("{}.{h}", self.bucket); let path = format!("/{k}"); (format!("https://{host}{path}"), host, path) }
    }
    fn request(&self, method: &str, key: &str, query: &[(&str, &str)], body: &[u8], headers: &[(&str, &str)], retried: bool) -> Result<ureq::http::Response<ureq::Body>, StoreError> {
        let cred = self.credentials.get()?;
        let region = self.region.lock().unwrap().clone();
        let (url, host, path) = self.locate(key, &region);
        let q: Vec<(String, String)> = query.iter().map(|(k, v)| (enc(k), enc(v))).collect();
        let signed = sign_s3(method, &host, &path, &q, headers, body, &region, &cred, SystemTime::now());
        let full = if q.is_empty() { url } else { let mut s = q.clone(); s.sort(); format!("{url}?{}", s.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")) };
        let ag = agent(self.timeout);
        let err = |e: ureq::Error| StoreError { code: "NetworkError".into(), message: format!("{method} {}: {e}", if key.is_empty() { "/" } else { key }), status: None };
        let mut b = ureq::http::Request::builder().method(method).uri(full.as_str());
        for (k, v) in &signed { b = b.header(k.as_str(), v.as_str()); }
        let r = if method == "PUT" { ag.run(b.body(body.to_vec()).map_err(|e| StoreError { code: "BadRequest".into(), message: e.to_string(), status: None })?) }
            else { ag.run(b.body(()).map_err(|e| StoreError { code: "BadRequest".into(), message: e.to_string(), status: None })?) }.map_err(err)?;
        let st = r.status().as_u16();
        // A bucket in another region than the one given: S3 says which, once.
        if let Some(other) = r.headers().get("x-amz-bucket-region").and_then(|v| v.to_str().ok()).map(String::from) {
            if !retried && other != region && [301, 307, 400].contains(&st) { *self.region.lock().unwrap() = other; let _ = body_bytes(r); return self.request(method, key, query, body, headers, true); }
        }
        if r.status().is_success() || (method == "DELETE" && st == 404) { return Ok(r); }
        let x = body_text(r);
        let code = tag(&x, "Code").unwrap_or_else(|| match st { 403 => "AccessDenied".into(), 404 => "NoSuchKey".into(), s => format!("HTTP{s}") });
        Err(StoreError { message: format!("{method} {}: {st} {code}", if key.is_empty() { "/" } else { key }), code, status: Some(st) })
    }
    pub fn list(&self, prefix: &str) -> Result<Vec<Object>, StoreError> {
        let mut out = vec![];
        let mut token: Option<String> = None;
        loop {
            let mut q = vec![("list-type", "2"), ("prefix", prefix)];
            if let Some(t) = &token { q.push(("continuation-token", t.as_str())); }
            let x = String::from_utf8_lossy(&whole_body(self.request("GET", "", &q, b"", &[], false)?)?).to_string();
            let mut rest = x.as_str();
            while let Some(i) = rest.find("<Contents>") {
                let Some(j) = rest[i..].find("</Contents>") else { break };
                let c = &rest[i + 10..i + j];
                out.push(Object { key: tag(c, "Key").unwrap_or_default(), size: tag(c, "Size").and_then(|s| s.parse().ok()).unwrap_or(0),
                    modified_ms: tag(c, "LastModified").map_or(f64::NAN, |s| expiry(&s)) });
                rest = &rest[i + j + 11..];
            }
            token = if tag(&x, "IsTruncated").as_deref() == Some("true") { tag(&x, "NextContinuationToken") } else { None };
            if token.is_none() { break; }
        }
        Ok(out)
    }
    pub fn get(&self, key: &str) -> Result<Vec<u8>, StoreError> { whole_body(self.request("GET", key, &[], b"", &[], false)?) }
    pub fn put(&self, key: &str, body: &[u8]) -> Result<(), StoreError> {
        let ct = if key.ends_with(".json") { "application/json" } else { "application/octet-stream" };
        self.request("PUT", key, &[], body, &[("content-type", ct)], false).map(|r| { let _ = body_bytes(r); })
    }
    pub fn del(&self, key: &str) -> Result<(), StoreError> { self.request("DELETE", key, &[], b"", &[], false).map(|r| { let _ = body_bytes(r); }) }
}

// ---- the data folder, mirrored ----

/// Never stored: temp files mid-write, the HTTPS certificates (a key stays on the box), the remote locations'
/// config and sign-in tokens, and this machine's sACN sender ID.
fn skip(rel: &str) -> bool {
    rel.ends_with(".tmp") || rel.split('/').any(|p| p == "tls" || p == ".locations") || matches!(rel.rsplit('/').next(), Some("locations.json" | super::sacn::CID_FILE))
}

/// Every file under `dir`. Folders that could not be read go to `unread`: what is in them is unknown, not gone.
fn walk(dir: &Path, rel: &str, out: &mut HashMap<String, (u64, f64)>, unread: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir.join(rel)) else { unread.push(rel.to_string()); return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        if skip(&r) { continue; }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() { walk(dir, &r, out, unread); }
        else if ft.is_file() { if let Ok(m) = e.metadata() { out.insert(r, (m.len(), mtime_ms(&m))); } }
    }
}
fn mtime_ms(m: &std::fs::Metadata) -> f64 { m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64() * 1000.0) }

#[derive(Default)]
struct State { index: HashMap<String, (u64, f64)>, last_sync: Option<String>, error: Option<String>, failures: u32, next_try: Option<Instant>, mode: String, restored: usize }

/// The data folder and its bucket. `mode`: `starting`, `sync`, or `local-only`.
pub struct DirStore {
    client: Option<S3Store>, pub dir: PathBuf, pub prefix: String, pub label: String, pub title: String,
    log: Box<dyn Fn(&str) + Send + Sync>, interval: Duration, max_backoff: Duration,
    st: Mutex<State>, busy: Mutex<()>, stop: AtomicBool,
}

const FINAL: [&str; 6] = ["AccessDenied", "NoSuchBucket", "NoCredentials", "InvalidAccessKeyId", "SignatureDoesNotMatch", "AllAccessDisabled"];

impl DirStore {
    pub fn new(client: Option<S3Store>, dir: &Path, prefix: &str, label: &str, title: &str, log: Box<dyn Fn(&str) + Send + Sync>) -> Self {
        let mode = if client.is_some() { "starting" } else { "local-only" };
        Self { client, dir: std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf()), prefix: if prefix.is_empty() { String::new() } else { format!("{}/", prefix.trim_end_matches('/')) },
            label: label.into(), title: title.into(), log, interval: Duration::from_millis(2000), max_backoff: Duration::from_secs(60),
            st: Mutex::new(State { mode: mode.into(), ..Default::default() }), busy: Mutex::new(()), stop: AtomicBool::new(false) }
    }
    pub fn with_interval(mut self, ms: u64) -> Self { self.interval = Duration::from_millis(ms); self }
    pub fn where_(&self) -> String { format!("s3://{}/{}", self.client.as_ref().map_or("?", |c| c.bucket.as_str()), self.prefix) }
    pub fn mode(&self) -> String { self.st.lock().unwrap().mode.clone() }
    pub fn offline(&self, why: &str) {
        { let mut s = self.st.lock().unwrap(); s.mode = "local-only".into(); s.error = Some(why.into()); }
        (self.log)(&format!("{}: {why}. Running local-only: nothing is restored or saved to the bucket.", self.label));
    }
    /// Before the show loads: the bucket's copies into the folder. Never panics; errors leave the store local-only.
    pub fn restore(&self) -> bool {
        let Some(c) = &self.client else { return false };
        let _ = std::fs::create_dir_all(&self.dir);
        let mut attempt = 0;
        let objects = loop {
            attempt += 1;
            match c.list(&self.prefix) {
                Ok(o) => break o,
                Err(e) => {
                    if FINAL.contains(&e.code.as_str()) || attempt >= 3 { self.offline(&format!("can't read {} ({})", self.where_(), if e.code.is_empty() { &e.message } else { &e.code })); return false; }
                    std::thread::sleep(Duration::from_millis(1000 * attempt));
                }
            }
        };
        let mut n = 0;
        let r: Result<(), StoreError> = (|| {
            for o in &objects {
                let rel = o.key.strip_prefix(&self.prefix).unwrap_or("");
                if rel.is_empty() || rel.ends_with('/') || skip(rel) || rel.split('/').any(|p| p == ".." || p == "." || p.is_empty()) { continue; }
                let file = rel.split('/').fold(self.dir.clone(), |p, s| p.join(s));
                let st = std::fs::metadata(&file).ok();
                let (same, local_newer) = match &st {
                    Some(m) => (m.len() == o.size && (mtime_ms(m) - o.modified_ms).abs() <= 1000.0, mtime_ms(m) > o.modified_ms + 1000.0),
                    None => (false, false),
                };
                if !same && !local_newer {
                    let body = c.get(&o.key)?;
                    if let Some(d) = file.parent() { let _ = std::fs::create_dir_all(d); }
                    let tmp = PathBuf::from(format!("{}.{}.tmp", file.display(), std::process::id()));
                    std::fs::write(&tmp, &body).and_then(|_| std::fs::rename(&tmp, &file)).map_err(|e| StoreError { code: "WriteError".into(), message: e.to_string(), status: None })?;
                    if o.modified_ms.is_finite() {
                        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&file) { let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(o.modified_ms as u64)); }
                    }
                    n += 1;
                }
                if !local_newer { if let Ok(m) = std::fs::metadata(&file) { self.st.lock().unwrap().index.insert(rel.to_string(), (m.len(), mtime_ms(&m))); } }
            }
            Ok(())
        })();
        if let Err(e) = r { self.offline(&format!("restore from {} stopped ({})", self.where_(), if e.code.is_empty() { &e.message } else { &e.code })); return false; }
        { let mut s = self.st.lock().unwrap(); s.restored = n; s.mode = "sync".into(); s.last_sync = Some(iso_now()); }
        (self.log)(&format!("{}: {}", self.label, if objects.is_empty() { format!("{} is empty, saving there from now on", self.where_()) }
            else { format!("restored {n} of {} file{} from {}", objects.len(), if objects.len() == 1 { "" } else { "s" }, self.where_()) }));
        true
    }
    /// Check the folder every `interval` on a thread of its own, never holding up output.
    pub fn start(self: &Arc<Self>) {
        if self.mode() != "sync" { return; }
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let mut waited = Duration::ZERO;
            while !me.stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
                waited += Duration::from_millis(50);
                if waited >= me.interval { waited = Duration::ZERO; me.sync(false); }
            }
        });
    }
    pub fn stop(&self) { self.stop.store(true, Ordering::SeqCst); }
    fn pending_changes(&self) -> Vec<(bool, String, (u64, f64))> {
        let mut now = HashMap::new();
        let mut unread = vec![];
        walk(&self.dir, "", &mut now, &mut unread);
        // A folder that is gone or empty is a drive or share that dropped off, not a show deleted: a running copy always
        // has its show file there.
        let lost = |rel: &str| now.is_empty() || unread.iter().any(|d| d.is_empty() || rel.strip_prefix(d.as_str()).map_or(false, |r| r.starts_with('/')));
        let s = self.st.lock().unwrap();
        let mut ch: Vec<(bool, String, (u64, f64))> = vec![];
        for (rel, v) in &now { if s.index.get(rel) != Some(v) { ch.push((true, rel.clone(), *v)); } }
        for rel in s.index.keys() { if !now.contains_key(rel) && !lost(rel) { ch.push((false, rel.clone(), (0, 0.0))); } }
        ch.sort_by(|a, b| a.1.cmp(&b.1));
        ch
    }
    pub fn pending(&self) -> usize { if self.mode() == "sync" { self.pending_changes().len() } else { 0 } }
    /// One pass: upload what changed, delete what went. One at a time; a failed file waits for the next pass.
    pub fn sync(&self, force: bool) {
        if self.mode() != "sync" { return; }
        if !force { if let Some(t) = self.st.lock().unwrap().next_try { if Instant::now() < t { return; } } }
        let Ok(_g) = self.busy.lock() else { return };
        let Some(c) = &self.client else { return };
        let changes = self.pending_changes();
        if changes.is_empty() { return; }
        let r: Result<(), StoreError> = (|| {
            for (put, rel, s) in &changes {
                let key = format!("{}{rel}", self.prefix);
                if *put {
                    let Ok(body) = std::fs::read(rel.split('/').fold(self.dir.clone(), |p, s| p.join(s))) else { continue };
                    c.put(&key, &body)?;
                    self.st.lock().unwrap().index.insert(rel.clone(), *s);
                } else { c.del(&key)?; self.st.lock().unwrap().index.remove(rel); }
            }
            Ok(())
        })();
        match r {
            Ok(()) => {
                let again = { let mut s = self.st.lock().unwrap(); let f = s.failures > 0; s.failures = 0; s.error = None; s.next_try = None; s.last_sync = Some(iso_now()); f };
                if again { (self.log)(&format!("{}: saving to {} again", self.label, self.where_())); }
            }
            Err(e) => {
                let msg = if e.code.is_empty() { e.message.clone() } else { e.code.clone() };
                let mut s = self.st.lock().unwrap();
                if s.error.as_deref() != Some(msg.as_str()) { (self.log)(&format!("{}: not saved to {} ({msg}); trying again", self.label, self.where_())); }
                s.error = Some(msg);
                s.failures += 1;
                let back = (self.interval * 2u32.pow(s.failures.min(10))).min(self.max_backoff);
                s.next_try = Some(Instant::now() + back);
            }
        }
    }
    /// On stop: a last pass, at most `ms`.
    pub fn flush(self: &Arc<Self>, ms: u64) {
        self.stop();
        if self.mode() != "sync" { return; }
        let (tx, rx) = std::sync::mpsc::channel();
        let me = Arc::clone(self);
        std::thread::spawn(move || { me.sync(true); let _ = tx.send(()); });
        let _ = rx.recv_timeout(Duration::from_millis(ms));
    }
    pub fn status(&self) -> Value {
        let (mode, last, err) = { let s = self.st.lock().unwrap(); (s.mode.clone(), s.last_sync.clone(), s.error.clone()) };
        json!({ "store": self.label, "title": self.title, "mode": mode, "bucket": self.client.as_ref().map(|c| c.bucket.clone()), "prefix": self.prefix,
            "lastSync": last, "pending": if mode == "sync" { self.pending_changes().len() } else { 0 }, "error": err })
    }
}

fn iso_now() -> String {
    let t = time::OffsetDateTime::now_utc();
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", t.year(), t.month() as u8, t.day(), t.hour(), t.minute(), t.second(), t.millisecond())
}

/// The store for a data folder from the environment, or None without `QLX_STORE`. Missing variables give a store in
/// local-only mode (logged once), never an error. Keys go under `<prefix>/<folder name>/`.
pub fn store_from_env(env: &Env, dir: &Path, log: Box<dyn Fn(&str) + Send + Sync>) -> Option<DirStore> {
    let c = store_config(env)?;
    let label = format!("store {}", c.name);
    log(&format!("{label}: variables {}{}", if c.vars.is_empty() { "none".to_string() } else { c.vars.join(", ") }, if c.url.is_empty() { String::new() } else { format!(" \u{b7} URL {}", c.url) }));
    if let Some(p) = &c.problem { let s = DirStore::new(None, dir, "", &label, &c.title, log); s.offline(p); return Some(s); }
    let creds = CredentialChain::new(env.clone(), &c.region, None);
    let client = S3Store::new(&c.bucket, &c.region, &c.endpoint, c.path_style, creds);
    let base = std::path::absolute(dir).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_default();
    let prefix = [c.prefix.as_str(), base.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("/");
    log(&format!("{label}: s3://{}/{prefix}/ (region {}{})", c.bucket, c.region, if c.endpoint.is_empty() { String::new() } else { format!(", endpoint {}", c.endpoint) }));
    Some(DirStore::new(Some(client), dir, &prefix, &label, &c.title, log))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env(pairs: &[(&str, &str)]) -> Env { pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }

    #[test]
    fn sigv4_matches_the_aws_documented_example() {
        // https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html (GET Object, Range header)
        let c = Credentials { access_key_id: "AKIAIOSFODNN7EXAMPLE".into(), secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(), session_token: None, expires_ms: f64::INFINITY };
        let at = UNIX_EPOCH + Duration::from_secs(1369353600); // 2013-05-24T00:00:00Z
        let h = sign_s3("GET", "examplebucket.s3.amazonaws.com", "/test.txt", &[], &[("range", "bytes=0-9")], b"", "us-east-1", &c, at);
        let auth = h.iter().find(|(k, _)| k == "authorization").unwrap().1.clone();
        assert!(auth.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{auth}");
        assert!(auth.contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date"));
        // The listing example from the same page.
        let h = sign_s3("GET", "examplebucket.s3.amazonaws.com", "/", &[("max-keys".into(), "2".into()), ("prefix".into(), "J".into())], &[], b"", "us-east-1", &c, at);
        assert!(h.iter().find(|(k, _)| k == "authorization").unwrap().1.ends_with("Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"));
    }

    #[test]
    fn config_reads_the_hosts_variables_and_the_url() {
        assert!(store_config(&env(&[])).is_none());
        let c = store_config(&env(&[("QLX_STORE", "qlx-data"), ("STUDIOSHARE_STORE_QLX_DATA_BUCKET_NAME", "my-bucket"), ("STUDIOSHARE_STORE_QLX_DATA_PREFIX", "/env1/"), ("AWS_REGION", "us-west-2")])).unwrap();
        assert_eq!((c.bucket.as_str(), c.prefix.as_str(), c.region.as_str(), c.path_style, c.problem.is_none()), ("my-bucket", "env1", "us-west-2", false, true));
        let c = store_config(&env(&[("QLX_STORE", "s"), ("STUDIOSHARE_STORE_S_URL", "https://data-bkt.s3.eu-west-1.amazonaws.com/some/prefix")])).unwrap();
        assert_eq!((c.bucket.as_str(), c.prefix.as_str(), c.region.as_str()), ("data-bkt", "some/prefix", "eu-west-1"));
        let c = store_config(&env(&[("QLX_STORE", "s"), ("STUDIOSHARE_STORE_S_URL", "s3://b2/p/q")])).unwrap();
        assert_eq!((c.bucket.as_str(), c.prefix.as_str()), ("b2", "p/q"));
        let c = store_config(&env(&[("QLX_STORE", "s"), ("QLX_STORE_BUCKET", "b"), ("QLX_STORE_ENDPOINT", "http://minio:9000/"), ("QLX_STORE_LABEL", "KGO CLOUD")])).unwrap();
        assert_eq!((c.endpoint.as_str(), c.path_style, c.title.as_str()), ("http://minio:9000", true, "KGO CLOUD"));
        assert_eq!(store_config(&env(&[("QLX_STORE", "s")])).unwrap().problem.as_deref(), Some("no bucket for store s: set QLX_STORE_BUCKET"));
    }

    #[test]
    fn encoding_follows_javascript() {
        assert_eq!(enc("a b/c!'()*~"), "a%20b%2Fc%21%27%28%29%2A~");
        assert_eq!(enc_path("show history/2026-12-15 (1).json"), "show%20history/2026-12-15%20%281%29.json");
        assert_eq!(xml_text("a&amp;b &#65;&#x42; &lt;"), "a&b AB <");
    }

    #[test]
    fn ini_and_profile_credentials() {
        let dir = std::env::temp_dir().join(format!("qlx-aws-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("credentials"), "[default]\naws_access_key_id = AK\naws_secret_access_key = SK\n[ci]\naws_access_key_id = CK\n").unwrap();
        std::fs::write(dir.join("config"), "[default]\nregion = us-east-2\n[profile ci]\ncredential_process = echo '{\"AccessKeyId\":\"PK\",\"SecretAccessKey\":\"PS\",\"SessionToken\":\"T\"}'\n").unwrap();
        let e = env(&[("AWS_SHARED_CREDENTIALS_FILE", dir.join("credentials").to_str().unwrap()), ("AWS_CONFIG_FILE", dir.join("config").to_str().unwrap())]);
        assert_eq!(profile_credentials(&e, None).unwrap().unwrap().access_key_id, "AK");
        #[cfg(unix)]
        { let c = profile_credentials(&e, Some("nope")).unwrap(); assert!(c.is_none()); }
        std::fs::write(dir.join("credentials"), "[default]\n").unwrap();
        #[cfg(unix)]
        { let c = profile_credentials(&e, Some("ci")).unwrap().unwrap(); assert_eq!((c.access_key_id.as_str(), c.session_token.as_deref()), ("PK", Some("T"))); }
        let chain = CredentialChain::new(env(&[("AWS_ACCESS_KEY_ID", "EK"), ("AWS_SECRET_ACCESS_KEY", "ES")]), "us-east-1", None);
        assert_eq!(chain.get().unwrap().access_key_id, "EK");
        assert_eq!(chain.source().as_deref(), Some("environment"));
        let none = CredentialChain::new(env(&[("AWS_EC2_METADATA_DISABLED", "true"), ("AWS_SHARED_CREDENTIALS_FILE", "/nonexistent"), ("AWS_CONFIG_FILE", "/nonexistent")]), "us-east-1", None);
        assert_eq!(none.get().unwrap_err().code, "NoCredentials");
    }

    // ---- an in-process S3 stub: path-style, list-type 2, get, put, delete; checks the request is signed ----

    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[derive(Default)]
    struct Bucket { objects: BTreeMap<String, (Vec<u8>, f64)>, puts: usize, dels: usize, bad_auth: usize, fail_puts: bool, cut: bool }

    fn stub() -> (String, Arc<Mutex<Bucket>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let b: Arc<Mutex<Bucket>> = Arc::new(Mutex::new(Bucket::default()));
        let bb = Arc::clone(&b);
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let b = Arc::clone(&bb);
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 8192];
                    let end = loop {
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break i + 4; }
                        let n = s.read(&mut tmp).unwrap_or(0);
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                    };
                    let head = String::from_utf8_lossy(&buf[..end]).to_string();
                    let len: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                    while buf.len() < end + len { let n = s.read(&mut tmp).unwrap_or(0); if n == 0 { break; } buf.extend_from_slice(&tmp[..n]); }
                    let body = buf[end..end + len].to_vec();
                    let mut first = head.lines().next().unwrap().split_whitespace();
                    let (m, target) = (first.next().unwrap().to_string(), first.next().unwrap().to_string());
                    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                    let mut g = b.lock().unwrap();
                    if !head.to_lowercase().contains("authorization: aws4-hmac-sha256 credential=akid/") || !head.contains("/us-east-1/s3/aws4_request") { g.bad_auth += 1; }
                    let key = path.strip_prefix("/bkt/").unwrap_or("").to_string();
                    let key: String = { let mut o = Vec::new(); let kb = key.as_bytes(); let mut i = 0; while i < kb.len() { if kb[i] == b'%' { o.push(u8::from_str_radix(&key[i + 1..i + 3], 16).unwrap()); i += 3 } else { o.push(kb[i]); i += 1 } } String::from_utf8(o).unwrap() };
                    let (code, ctype, out): (u16, &str, Vec<u8>) = match (m.as_str(), key.is_empty()) {
                        ("GET", true) => {
                            let prefix = query.split('&').find_map(|p| p.strip_prefix("prefix=")).unwrap_or("");
                            let prefix = prefix.replace("%2F", "/");
                            let mut x = String::from("<?xml version=\"1.0\"?><ListBucketResult><IsTruncated>false</IsTruncated>");
                            for (k, (v, t)) in g.objects.iter().filter(|(k, _)| k.starts_with(&prefix)) {
                                let ts = time::OffsetDateTime::from_unix_timestamp((*t / 1000.0) as i64).unwrap();
                                x.push_str(&format!("<Contents><Key>{k}</Key><LastModified>{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z</LastModified><Size>{}</Size></Contents>", ts.year(), ts.month() as u8, ts.day(), ts.hour(), ts.minute(), ts.second(), v.len()));
                            }
                            x.push_str("</ListBucketResult>");
                            (200, "application/xml", x.into_bytes())
                        }
                        ("GET", false) => match g.objects.get(&key) { Some((v, _)) => (200, "application/octet-stream", v.clone()), None => (404, "application/xml", b"<Error><Code>NoSuchKey</Code></Error>".to_vec()) },
                        ("PUT", _) => if g.fail_puts { (500, "application/xml", b"<Error><Code>InternalError</Code></Error>".to_vec()) } else { g.puts += 1; g.objects.insert(key, (body, now_ms().floor())); (200, "text/plain", vec![]) },
                        ("DELETE", _) => { g.dels += 1; g.objects.remove(&key); (204, "text/plain", vec![]) }
                        _ => (400, "text/plain", vec![]),
                    };
                    let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len());
                    let _ = s.write_all(if g.cut { &out[..out.len() / 2] } else { &out });
                });
            }
        });
        (url, b)
    }

    fn mk(url: &str, dir: &Path) -> Arc<DirStore> {
        let e = env(&[("AWS_ACCESS_KEY_ID", "AKID"), ("AWS_SECRET_ACCESS_KEY", "SECRET")]);
        let client = S3Store::new("bkt", "us-east-1", url, true, CredentialChain::new(e, "us-east-1", None));
        Arc::new(DirStore::new(Some(client), dir, "env1/kgo", "store test", "TEST", Box::new(|_| {})).with_interval(100))
    }
    fn tmpdir(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("qlx-store-{}-{n}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }

    #[test]
    fn restore_then_mirror_changes_deletes_and_skips_private_files() {
        let (url, bucket) = stub();
        bucket.lock().unwrap().objects.insert("env1/kgo/show.qlx.json".into(), (b"{\"from\":\"bucket\"}".to_vec(), 1_700_000_000_000.0));
        bucket.lock().unwrap().objects.insert("env1/kgo/shows/My Show (1).json".into(), (b"[1]".to_vec(), 1_700_000_000_000.0));
        bucket.lock().unwrap().objects.insert("env1/kgo/tls/engine.key".into(), (b"SECRET".to_vec(), 1_700_000_000_000.0));
        let dir = tmpdir("a");
        let s = mk(&url, &dir);
        assert!(s.restore());
        assert_eq!(std::fs::read_to_string(dir.join("show.qlx.json")).unwrap(), "{\"from\":\"bucket\"}");
        assert_eq!(std::fs::read(dir.join("shows/My Show (1).json")).unwrap(), b"[1]");
        assert!(!dir.join("tls").exists(), "the key never comes down");
        assert_eq!(s.pending(), 0);
        // Local changes go up; tls, locations.json, .locations and .tmp stay home.
        std::fs::write(dir.join("show.qlx.json"), "{\"from\":\"local\",\"n\":2}").unwrap();
        std::fs::create_dir_all(dir.join("tls")).unwrap();
        std::fs::write(dir.join("tls/qlx-ca.key"), "k").unwrap();
        std::fs::write(dir.join("locations.json"), "{}").unwrap();
        std::fs::write(dir.join("sacn-cid.json"), "{}").unwrap();
        std::fs::write(dir.join("x.tmp"), "t").unwrap();
        std::fs::write(dir.join("new.json"), "{}").unwrap();
        assert_eq!(s.pending(), 2);
        s.sync(true);
        {
            let g = bucket.lock().unwrap();
            assert_eq!(g.objects["env1/kgo/show.qlx.json"].0, b"{\"from\":\"local\",\"n\":2}");
            assert!(g.objects.contains_key("env1/kgo/new.json"));
            assert!(!g.objects.keys().any(|k| k.contains("qlx-ca.key") || k.contains("locations.json") || k.contains("sacn-cid") || k.ends_with(".tmp")));
            assert_eq!(g.bad_auth, 0);
        }
        // A removed file is deleted from the bucket.
        std::fs::remove_file(dir.join("shows/My Show (1).json")).unwrap();
        s.sync(true);
        assert!(!bucket.lock().unwrap().objects.contains_key("env1/kgo/shows/My Show (1).json"));
        assert_eq!(s.status()["mode"], "sync");
        assert_eq!(s.status()["pending"], 0);
        assert_eq!(s.status()["bucket"], "bkt");
    }

    #[test]
    fn a_data_folder_that_is_gone_or_empty_deletes_nothing_from_the_bucket() {
        let (url, bucket) = stub();
        let dir = tmpdir("gone");
        std::fs::create_dir_all(dir.join("shows")).unwrap();
        for f in ["show.qlx.json", "shows/a.qlx.json"] { std::fs::write(dir.join(f), "{}").unwrap(); }
        let s = mk(&url, &dir);
        assert!(s.restore());
        s.sync(true);
        assert_eq!(bucket.lock().unwrap().objects.len(), 2);
        // The drive or share that holds the folder drops off, then comes back as an empty mount point.
        let away = dir.with_extension("away");
        let _ = std::fs::remove_dir_all(&away);
        std::fs::rename(&dir, &away).unwrap();
        s.sync(true);
        assert_eq!(bucket.lock().unwrap().objects.len(), 2, "folder gone");
        std::fs::create_dir_all(&dir).unwrap();
        s.sync(true);
        assert_eq!(bucket.lock().unwrap().objects.len(), 2, "folder empty");
        std::fs::remove_dir(&dir).unwrap();
        std::fs::rename(&away, &dir).unwrap();
        std::fs::remove_file(dir.join("shows/a.qlx.json")).unwrap();
        s.sync(true);
        assert_eq!(bucket.lock().unwrap().objects.keys().collect::<Vec<_>>(), ["env1/kgo/show.qlx.json"], "a real delete still goes up");
    }

    #[test]
    fn a_bucket_answer_cut_short_is_an_error_not_an_empty_show() {
        let (url, bucket) = stub();
        bucket.lock().unwrap().objects.insert("env1/kgo/show.qlx.json".into(), (b"{\"from\":\"bucket\"}".to_vec(), 1_700_000_000_000.0));
        bucket.lock().unwrap().cut = true;
        let s = mk(&url, &tmpdir("cut"));
        let c = s.client.as_ref().unwrap();
        assert!(c.get("env1/kgo/show.qlx.json").is_err());
        assert!(c.list("env1/kgo/").is_err(), "not an empty bucket: that would upload a new empty show over the real one");
    }

    #[test]
    fn the_background_thread_uploads_and_flush_sends_the_last_change() {
        let (url, bucket) = stub();
        let dir = tmpdir("b");
        let s = mk(&url, &dir);
        assert!(s.restore());
        s.start();
        std::fs::write(dir.join("a.json"), "1").unwrap();
        for _ in 0..40 { if bucket.lock().unwrap().objects.contains_key("env1/kgo/a.json") { break; } std::thread::sleep(Duration::from_millis(100)); }
        assert!(bucket.lock().unwrap().objects.contains_key("env1/kgo/a.json"));
        std::fs::write(dir.join("b.json"), "2").unwrap();
        s.flush(5000);
        assert!(bucket.lock().unwrap().objects.contains_key("env1/kgo/b.json"));
    }

    #[test]
    fn a_hosted_start_reads_its_show_from_the_bucket_and_saves_edits_back() {
        use crate::look::server::{start_look_server, LookServerOpts};
        let (url, bucket) = stub();
        let sample = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/sample-show.qlx.json")).unwrap();
        bucket.lock().unwrap().objects.insert("env1/kgo/show.qlx.json".into(), (sample, 1_700_000_000_000.0));
        let dir = tmpdir("e");
        let store = mk(&url, &dir);
        assert!(store.restore());
        let mut o = LookServerOpts::for_tests(dir.join("show.qlx.json"));
        o.store = Some(Arc::clone(&store));
        let s = start_look_server(o).expect("start");
        let (_, about) = s.request("GET", "/api/about", None);
        assert_eq!(about["store"]["mode"], "sync");
        assert_eq!(about["store"]["bucket"], "bkt");
        for l in ["GROUP keys", "AT 55", "RECORD LOOK bucketed"] {
            let r = s.request("POST", "/api/cmd", Some(json!({ "client": "t1", "line": l }))).1;
            assert_eq!(r["ok"], true, "{l}: {r}");
        }
        s.close();
        let g = bucket.lock().unwrap();
        let saved = String::from_utf8(g.objects["env1/kgo/show.qlx.json"].0.clone()).unwrap();
        assert!(saved.contains("bucketed"), "the edit reached the bucket");
    }

    #[test]
    fn a_failed_upload_is_kept_and_retried_and_an_unreadable_bucket_stays_local() {
        let (url, bucket) = stub();
        let dir = tmpdir("c");
        let s = mk(&url, &dir);
        assert!(s.restore());
        bucket.lock().unwrap().fail_puts = true;
        std::fs::write(dir.join("a.json"), "1").unwrap();
        s.sync(true);
        assert_eq!(s.pending(), 1);
        assert_eq!(s.status()["error"], "InternalError");
        bucket.lock().unwrap().fail_puts = false;
        s.sync(true);
        assert_eq!(s.pending(), 0);
        assert_eq!(s.status()["error"], Value::Null);
        // No credentials: local-only, nothing uploaded.
        let none = CredentialChain::new(env(&[("AWS_EC2_METADATA_DISABLED", "true"), ("AWS_SHARED_CREDENTIALS_FILE", "/nonexistent"), ("AWS_CONFIG_FILE", "/nonexistent")]), "us-east-1", None);
        let d2 = tmpdir("d");
        let s2 = DirStore::new(Some(S3Store::new("bkt", "us-east-1", &url, true, none)), &d2, "p", "store x", "X", Box::new(|_| {}));
        assert!(!s2.restore());
        assert_eq!(s2.status()["mode"], "local-only");
        std::fs::write(d2.join("a.json"), "1").unwrap();
        s2.sync(true);
        assert!(!bucket.lock().unwrap().objects.contains_key("p/a.json"));
    }
}

#[cfg(test)]
mod node_cross_check {
    use super::*;
    /// The same request signed by `src/tls`-sibling `store.js` (Node, 2026-12-15) gives this exact Authorization.
    #[test]
    fn signs_a_put_with_an_awkward_key_and_a_session_token_as_node_does() {
        let c = Credentials { access_key_id: "AKID".into(), secret_access_key: "SECRET".into(), session_token: Some("TOK".into()), expires_ms: f64::INFINITY };
        let at = UNIX_EPOCH + Duration::from_secs(1797343200); // 2026-12-15T14:00:00Z
        let path = format!("/bkt/{}", enc_path("env1/kgo/shows/My Show (1).json"));
        let h = sign_s3("PUT", "127.0.0.1:9000", &path, &[], &[("content-type", "application/json")], b"{\"a\":1}", "us-east-1", &c, at);
        let auth = h.iter().find(|(k, _)| k == "authorization").unwrap().1.clone();
        assert_eq!(auth, "AWS4-HMAC-SHA256 Credential=AKID/20261215/us-east-1/s3/aws4_request, SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date;x-amz-security-token, Signature=eac6e470a29a2ff92ec5e7b9c7652d0c01f08583d6f08925d99fce701856c187");
    }
}
