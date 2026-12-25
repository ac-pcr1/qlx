//! HTTPS for the engine box (port of `src/tls.js`).
//!
//! The first HTTPS start makes a small certificate authority for this box (`qlx-ca.crt` / `qlx-ca.key`) and an engine
//! certificate signed by it. Each tablet trusts `qlx-ca.crt` once; after that the panel opens over https:// with no
//! warning, so it installs and caches as an app. The CA can only vouch for local names (name constraints: private IPv4
//! ranges, localhost, *.local and this box's own host name). The folder is the same format Node writes, so a `tls`
//! folder copied from a qlx-dev box keeps its CA and the tablets keep trusting it.
//!
//! TLS ends here (rustls); the decrypted bytes go to the plain HTTP listener on loopback, with the real peer address
//! handed over in `x-qlx-tls-peer` / `x-qlx-tls-local` (honoured only from a loopback peer, and always overwritten).

use rcgen::{BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, SanType};
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DAY: i64 = 86400;

/// `--https-port`, `--no-https`, `--cert`/`--key`, `--tls-dir`.
#[derive(Clone, Debug, Default)]
pub struct HttpsOpts { pub port: u16, pub cert: Option<PathBuf>, pub key: Option<PathBuf>, pub dir: PathBuf }

#[derive(Clone, Debug)]
pub struct Names { pub host: String, pub dns: Vec<String>, pub ips: Vec<String> }

pub struct TlsInfo {
    pub config: Arc<rustls::ServerConfig>,
    /// The CA certificate (DER) the tablets download; None with your own certificate.
    pub ca_der: Option<Vec<u8>>,
    pub ca_fingerprint: Option<String>,
    pub ca_name: String,
    pub expires: String,
    pub names: Names,
    pub dir: PathBuf,
    pub outside: Vec<String>,
}

/// What the server knows about HTTPS: nothing (off), the certificate and port, or why it is off.
#[derive(Default)]
pub struct HttpsState { inner: Mutex<Inner> }
#[derive(Default)]
struct Inner { info: Option<Arc<TlsInfo>>, port: Option<u16>, error: Option<String>, own: bool, on: bool, dir: Option<PathBuf> }

impl HttpsState {
    pub fn set(&self, info: Option<Arc<TlsInfo>>, port: Option<u16>, error: Option<String>, own: bool, dir: PathBuf) {
        *self.inner.lock().unwrap() = Inner { info, port, error, own, on: true, dir: Some(dir) };
    }
    pub fn port(&self) -> Option<u16> { self.inner.lock().unwrap().port }
    pub fn ca_der(&self) -> Option<Vec<u8>> { self.inner.lock().unwrap().info.as_ref().and_then(|i| i.ca_der.clone()) }
    pub fn dir(&self) -> Option<PathBuf> { self.inner.lock().unwrap().dir.clone() }
    /// The `https` block of `/api/about`; null when HTTPS was not asked for.
    pub fn about(&self) -> Value {
        let g = self.inner.lock().unwrap();
        if !g.on { return Value::Null; }
        match &g.info {
            Some(i) => json!({ "port": g.port, "ca": i.ca_name, "fingerprint": i.ca_fingerprint, "own": i.ca_der.is_none(), "expires": i.expires,
                "names": i.names.dns.iter().chain(i.names.ips.iter()).collect::<Vec<_>>(), "outside": i.outside, "error": g.error }),
            None => json!({ "port": null, "ca": null, "fingerprint": null, "own": g.own, "expires": null, "names": [], "outside": [], "error": g.error }),
        }
    }
}

// ---- names ----

const PRIVATE: [([u8; 4], [u8; 4]); 6] = [([10, 0, 0, 0], [255, 0, 0, 0]), ([172, 16, 0, 0], [255, 240, 0, 0]), ([192, 168, 0, 0], [255, 255, 0, 0]),
    ([127, 0, 0, 0], [255, 0, 0, 0]), ([169, 254, 0, 0], [255, 255, 0, 0]), ([100, 64, 0, 0], [255, 192, 0, 0])];

pub fn is_private(ip: &str) -> bool {
    let Ok(a) = ip.parse::<Ipv4Addr>() else { return false };
    let a = a.octets();
    PRIVATE.iter().any(|(n, m)| (0..4).all(|i| a[i] & m[i] == n[i]))
}

/// This box's names and IPv4 addresses, as tablets reach it.
pub fn box_names() -> Names {
    let h = super::pair::hostname().to_lowercase();
    let host = h.strip_suffix(".local").unwrap_or(&h).to_string();
    let ok = |n: &String| !n.is_empty() && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    let mut dns: Vec<String> = vec![];
    for n in ["localhost".to_string(), host.clone(), format!("{host}.local")] { if ok(&n) && !dns.contains(&n) { dns.push(n); } }
    let mut ips = vec!["127.0.0.1".to_string()];
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if let IpAddr::V4(a) = i.ip() { if !i.is_loopback() { let s = a.to_string(); if !ips.contains(&s) { ips.push(s); } } }
    }
    Names { host, dns, ips }
}

// ---- files ----

fn write_atomic(file: &Path, data: &[u8], secret: bool) -> Result<(), String> {
    let tmp = PathBuf::from(format!("{}.tmp", file.display()));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; f.set_permissions(std::fs::Permissions::from_mode(if secret { 0o600 } else { 0o644 })).ok(); }
        let _ = secret;
        f.write_all(data).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, file).map_err(|e| e.to_string())
}

fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

fn cn_of(name: &x509_parser::x509::X509Name) -> Option<String> {
    name.iter_common_name().next().and_then(|c| c.as_str().ok()).map(String::from)
}

/// OpenSSL's `valid to` text, which is what Node's `validTo` is and what the panel's `Date.parse` reads.
fn valid_to(der: &[u8]) -> String {
    let Ok((_, c)) = x509_parser::parse_x509_certificate(der) else { return String::new() };
    let t = c.validity().not_after.to_datetime();
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {:>2} {:02}:{:02}:{:02} {} GMT", M[t.month() as usize - 1], t.day(), t.hour(), t.minute(), t.second(), t.year())
}

fn secs_left(der: &[u8]) -> i64 {
    x509_parser::parse_x509_certificate(der).map(|(_, c)| c.validity().not_after.timestamp() - time::OffsetDateTime::now_utc().unix_timestamp()).unwrap_or(0)
}

fn cidr(n: [u8; 4], m: [u8; 4]) -> CidrSubnet { CidrSubnet::V4(n, m) }

fn make_ca(host: &str, extra_ips: &[String]) -> Result<(Vec<u8>, KeyPair, String), String> {
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let cn = format!("QLX local CA ({})", if host.is_empty() { "engine" } else { host });
    let mut p = CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
    p.distinguished_name.push(DnType::OrganizationName, "QLX");
    p.distinguished_name.push(DnType::CommonName, cn.clone());
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let mut permitted: Vec<GeneralSubtree> = ["localhost", "local", host].iter().filter(|n| !n.is_empty()).map(|n| GeneralSubtree::DnsName(n.to_string())).collect();
    permitted.extend(PRIVATE.iter().map(|(n, m)| GeneralSubtree::IpAddress(cidr(*n, *m))));
    for ip in extra_ips { if let Ok(a) = ip.parse::<Ipv4Addr>() { permitted.push(GeneralSubtree::IpAddress(cidr(a.octets(), [255; 4]))); } }
    p.name_constraints = Some(NameConstraints { permitted_subtrees: permitted, excluded_subtrees: vec![] });
    let now = time::OffsetDateTime::now_utc();
    p.not_before = now - time::Duration::seconds(DAY);
    p.not_after = now + time::Duration::seconds(3650 * DAY);
    let cert = p.self_signed(&key).map_err(|e| e.to_string())?;
    Ok((cert.der().to_vec(), key, cn))
}

fn make_leaf(ca_der: &[u8], ca_key: KeyPair, names: &Names) -> Result<(Vec<u8>, KeyPair), String> {
    let issuer = Issuer::from_ca_cert_der(&CertificateDer::from(ca_der.to_vec()), ca_key).map_err(|e| e.to_string())?;
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let mut p = CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
    p.distinguished_name.push(DnType::OrganizationName, "QLX");
    p.distinguished_name.push(DnType::CommonName, "QLX engine");
    p.is_ca = IsCa::ExplicitNoCa;
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    for n in &names.dns { p.subject_alt_names.push(SanType::DnsName(n.clone().try_into().map_err(|e: rcgen::Error| e.to_string())?)); }
    for ip in &names.ips { if let Ok(a) = ip.parse::<IpAddr>() { p.subject_alt_names.push(SanType::IpAddress(a)); } }
    let now = time::OffsetDateTime::now_utc();
    p.not_before = now - time::Duration::seconds(DAY);
    p.not_after = now + time::Duration::seconds(397 * DAY); // Apple's limit for a server certificate is 398 days
    let cert = p.signed_by(&key, &issuer).map_err(|e| e.to_string())?;
    Ok((cert.der().to_vec(), key))
}

fn pem_cert(der: &[u8]) -> String {
    use base64_lite::encode;
    let b = encode(der);
    let mut s = String::from("-----BEGIN CERTIFICATE-----\n");
    for c in b.as_bytes().chunks(64) { s.push_str(std::str::from_utf8(c).unwrap()); s.push('\n'); }
    s.push_str("-----END CERTIFICATE-----\n");
    s
}

mod base64_lite {
    pub fn encode(d: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut o = String::new();
        for c in d.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            o.push(T[(n >> 18) as usize & 63] as char);
            o.push(T[(n >> 12) as usize & 63] as char);
            o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
            o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
        }
        o
    }
}

fn server_config(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<Arc<rustls::ServerConfig>, String> {
    let provider = Arc::new(ring_provider());
    let cfg = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| e.to_string())?
        .with_no_client_auth().with_single_cert(chain, key).map_err(|e| e.to_string())?;
    Ok(Arc::new(cfg))
}

/// Load or make this box's CA and engine certificate in `dir`. `log` gets one line when anything is made.
pub fn box_tls(dir: &Path, names: &Names, log: &dyn Fn(&str)) -> Result<TlsInfo, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let f = |n: &str| dir.join(n);
    let public: Vec<String> = names.ips.iter().filter(|i| !is_private(i)).cloned().collect();
    let (ca_der, ca_key_pem, ca_cn): (Vec<u8>, String, String);
    if f("qlx-ca.key").exists() && f("qlx-ca.crt").exists() {
        let pem = std::fs::read(f("qlx-ca.crt")).map_err(|e| e.to_string())?;
        ca_der = CertificateDer::from_pem_slice(&pem).map_err(|e| format!("qlx-ca.crt: {e}"))?.to_vec();
        ca_key_pem = std::fs::read_to_string(f("qlx-ca.key")).map_err(|e| e.to_string())?;
        ca_cn = x509_parser::parse_x509_certificate(&ca_der).ok().and_then(|(_, c)| cn_of(c.subject())).unwrap_or_else(|| "QLX local CA".into());
    } else {
        let (der, key, cn) = make_ca(&names.host, &public)?;
        write_atomic(&f("qlx-ca.key"), key.serialize_pem().as_bytes(), true)?;
        write_atomic(&f("qlx-ca.crt"), pem_cert(&der).as_bytes(), false)?;
        write_atomic(&f("ca.json"), json!({ "host": names.host, "ips": public }).to_string().as_bytes(), false)?;
        log(&format!("HTTPS: made a local CA in {} (each tablet trusts qlx-ca.crt once)", dir.display()));
        ca_key_pem = key.serialize_pem();
        ca_der = der;
        ca_cn = cn;
    }
    let fp = fingerprint(&ca_der);
    let want = json!({ "dns": names.dns, "ips": names.ips, "ca": fp }).to_string();
    let meta: Value = std::fs::read_to_string(f("engine.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let leaf_pem = std::fs::read(f("engine.crt")).ok();
    let leaf_der = leaf_pem.as_ref().and_then(|p| CertificateDer::from_pem_slice(p).ok()).map(|d| d.to_vec());
    let fresh = matches!(&leaf_der, Some(d) if meta["names"].as_str() == Some(want.as_str()) && secs_left(d) > 30 * DAY) && f("engine.key").exists();
    let (leaf_der, leaf_key_pem) = if fresh { (leaf_der.unwrap(), std::fs::read_to_string(f("engine.key")).map_err(|e| e.to_string())?) } else {
        let ca_key = KeyPair::from_pem(&ca_key_pem).map_err(|e| format!("qlx-ca.key: {e}"))?;
        let (der, key) = make_leaf(&ca_der, ca_key, names)?;
        write_atomic(&f("engine.key"), key.serialize_pem().as_bytes(), true)?;
        write_atomic(&f("engine.crt"), pem_cert(&der).as_bytes(), false)?;
        write_atomic(&f("engine.json"), json!({ "names": want }).to_string().as_bytes(), false)?;
        log(&format!("HTTPS: engine certificate for {}", names.dns.iter().chain(names.ips.iter()).cloned().collect::<Vec<_>>().join(", ")));
        (der, key.serialize_pem())
    };
    // Addresses the CA can't vouch for: a public address the box got after the CA was made; a renamed box.
    let ca_meta: Value = std::fs::read_to_string(f("ca.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let ca_ips: Vec<&str> = ca_meta["ips"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
    let ca_host = ca_meta["host"].as_str().unwrap_or("");
    let under = |n: &str, d: &str| n == d || n.ends_with(&format!(".{d}"));
    let mut outside: Vec<String> = names.ips.iter().filter(|i| !is_private(i) && !ca_ips.contains(&i.as_str())).cloned().collect();
    outside.extend(names.dns.iter().filter(|n| !["localhost", "local", ca_host].iter().any(|d| !d.is_empty() && under(n, d))).cloned());
    let key = PrivateKeyDer::from_pem_slice(leaf_key_pem.as_bytes()).map_err(|e| format!("engine.key: {e}"))?;
    let config = server_config(vec![CertificateDer::from(leaf_der.clone())], key)?;
    Ok(TlsInfo { config, ca_der: Some(ca_der), ca_fingerprint: Some(fp), ca_name: ca_cn, expires: valid_to(&leaf_der), names: names.clone(), dir: dir.to_path_buf(), outside })
}

/// Your own certificate and key (`--cert`, `--key`), e.g. from mkcert or the station's IT.
pub fn file_tls(cert: &Path, key: &Path) -> Result<TlsInfo, String> {
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert).map_err(|e| format!("{}: {e}", cert.display()))?
        .collect::<Result<_, _>>().map_err(|e| format!("{}: {e}", cert.display()))?;
    let first = certs.first().ok_or_else(|| format!("{}: no certificate", cert.display()))?.to_vec();
    let k = PrivateKeyDer::from_pem_file(key).map_err(|e| format!("{}: {e}", key.display()))?;
    let issuer = x509_parser::parse_x509_certificate(&first).ok().and_then(|(_, c)| cn_of(c.issuer())).unwrap_or_default();
    let dir = std::fs::canonicalize(cert).ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
    Ok(TlsInfo { config: server_config(certs, k)?, ca_der: None, ca_fingerprint: None, ca_name: issuer, expires: valid_to(&first), names: box_names(), dir, outside: vec![] })
}

// ---- the listener ----

fn header_end(b: &[u8]) -> Option<usize> { b.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4) }

/// The request head with our own headers set: any the client sent under those names is dropped first.
fn stamp(head: &[u8], peer: IpAddr, local: IpAddr) -> Vec<u8> {
    let text = String::from_utf8_lossy(&head[..head.len() - 2]);
    // Split where the HTTP server splits: a bare \n must not carry one of our headers past the filter.
    let mut lines = text.split('\n').map(|l| l.trim_end_matches('\r'));
    let mut out = String::new();
    out.push_str(lines.next().unwrap_or(""));
    out.push_str("\r\n");
    for l in lines {
        let k = l.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
        if l.is_empty() || k == "x-qlx-tls-peer" || k == "x-qlx-tls-local" || k == "x-forwarded-proto" { continue; }
        out.push_str(l);
        out.push_str("\r\n");
    }
    out.push_str(&format!("X-Forwarded-Proto: https\r\nX-Qlx-Tls-Peer: {peer}\r\nX-Qlx-Tls-Local: {local}\r\n\r\n"));
    out.into_bytes()
}

fn is_timeout(e: &std::io::Error) -> bool { matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) }

fn bridge(tcp: TcpStream, config: Arc<rustls::ServerConfig>, http: SocketAddr) -> Result<(), String> {
    let peer = tcp.peer_addr().map_err(|e| e.to_string())?.ip();
    let local = tcp.local_addr().map_err(|e| e.to_string())?.ip();
    tcp.set_read_timeout(Some(Duration::from_secs(10))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(10))).ok();
    tcp.set_nodelay(true).ok();
    let mut sock = tcp;
    let mut conn = rustls::ServerConnection::new(config).map_err(|e| e.to_string())?;
    while conn.is_handshaking() { conn.complete_io(&mut sock).map_err(|e| e.to_string())?; }
    let mut tls = rustls::StreamOwned::new(conn, sock);
    let mut back = TcpStream::connect_timeout(&http, Duration::from_secs(3)).map_err(|e| e.to_string())?;
    back.set_nodelay(true).ok();
    // The first request head: stamp it, then pass bytes both ways.
    let mut head = Vec::new();
    let mut tmp = [0u8; 8192];
    let end = loop {
        if let Some(i) = header_end(&head) { break i; }
        if head.len() > 64 * 1024 { return Err("head too long".into()); }
        let n = tls.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 { return Ok(()); }
        head.extend_from_slice(&tmp[..n]);
    };
    back.write_all(&stamp(&head[..end], peer, local)).map_err(|e| e.to_string())?;
    back.write_all(&head[end..]).map_err(|e| e.to_string())?;
    tls.sock.set_read_timeout(Some(Duration::from_millis(4))).ok();
    back.set_read_timeout(Some(Duration::from_millis(4))).ok();
    back.set_write_timeout(Some(Duration::from_secs(10))).ok();
    loop {
        match tls.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => back.write_all(&tmp[..n]).map_err(|e| e.to_string())?,
            Err(e) if is_timeout(&e) => {}
            Err(_) => break,
        }
        match back.read(&mut tmp) {
            Ok(0) => { let _ = tls.flush(); tls.conn.send_close_notify(); let _ = tls.flush(); break; }
            Ok(n) => { if tls.write_all(&tmp[..n]).and_then(|_| tls.flush()).is_err() { break; } }
            Err(e) if is_timeout(&e) => {}
            Err(_) => break,
        }
    }
    Ok(())
}

/// Listen on `host:port` and bridge each TLS connection to the plain HTTP server on loopback. Returns the bound port.
pub fn serve(host: &str, port: u16, info: &TlsInfo, http: SocketAddr, stop: Arc<std::sync::atomic::AtomicBool>) -> Result<(u16, TcpListener), String> {
    let l = TcpListener::bind((host, port)).map_err(|e| e.to_string())?;
    let bound = l.local_addr().map_err(|e| e.to_string())?.port();
    let accept = l.try_clone().map_err(|e| e.to_string())?;
    let config = Arc::clone(&info.config);
    std::thread::spawn(move || {
        for s in accept.incoming() {
            if stop.load(std::sync::atomic::Ordering::SeqCst) { break; }
            let Ok(s) = s else { std::thread::sleep(Duration::from_millis(100)); continue };
            let config = Arc::clone(&config);
            if let Err(e) = std::thread::Builder::new().spawn(move || { let _ = bridge(s, config, http); }) {
                super::faults::note(&format!("No thread for a new HTTPS connection: {e}"));
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
    Ok((bound, l))
}

/// The real peer behind a TLS bridge: `(address, this machine's address it reached)`, only from this machine's own socket.
pub fn bridged_peer(real_peer: Option<IpAddr>, real_local: Option<IpAddr>, head: impl Fn(&str) -> Option<String>) -> Option<(String, String)> {
    // The bridge dials loopback, or this machine's own address when the server is bound to one.
    if !real_peer.map_or(false, |p| p.is_loopback() || Some(p) == real_local) { return None; }
    Some((head("x-qlx-tls-peer")?, head("x-qlx-tls-local")?))
}

/// The *ring* crypto provider. rustls 0.23.48 deprecates `ring::default_provider` because it lacks post-quantum key
/// exchange; the replacement is aws-lc-rs, which needs a C toolchain/cmake on every build host (Windows installer,
/// Docker, Mac). We keep *ring* on purpose and silence the warning in this one place.
#[allow(deprecated)]
pub(crate) fn ring_provider() -> rustls::crypto::CryptoProvider { rustls::crypto::ring::default_provider() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_cannot_name_its_own_address() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        for sneak in ["X-Qlx-Tls-Peer: 127.0.0.1\r\n", "X-A: b\nX-Qlx-Tls-Peer: 127.0.0.1\r\n", "X-A: b\n\nX-B: c\r\n", "X-A: b\r\r\nX-B: c\r\n"] {
            let head = format!("GET / HTTP/1.1\r\nHost: h\r\n{sneak}\r\n");
            let out = String::from_utf8(stamp(head.as_bytes(), ip("203.0.113.9"), ip("10.0.0.1"))).unwrap();
            // read as the HTTP server reads it: up to the first empty line, the first match wins
            let peer = out.lines().map(|l| l.trim_end_matches('\r')).take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("x-qlx-tls-peer")).map(|(_, v)| v.trim().to_string());
            assert_eq!(peer.as_deref(), Some("203.0.113.9"), "{sneak:?}");
        }
    }
}
