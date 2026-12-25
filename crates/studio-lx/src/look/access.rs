//! The Setup PIN and its sessions (port of the PIN part of `src/look/server.js`). The PIN is stored as a salted
//! PBKDF2-SHA1 hash (100 000 rounds, same as Node, so a show's `.access.json` works in both). A session is a random key
//! the browser sends as `x-qlx-setup`; it ends after the idle timeout.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{json, Map, Value};
use sha1_smol::Sha1;

use crate::util::now_ms;

use super::accounts::{self, Role};

const PIN_ITER: u32 = 100_000;

pub(crate) fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&Sha1::from(key).digest().bytes());
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).chain(msg.iter().copied()).collect();
    let ih = Sha1::from(&inner[..]).digest().bytes();
    let outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).chain(ih.iter().copied()).collect();
    Sha1::from(&outer[..]).digest().bytes()
}

/// PBKDF2-HMAC-SHA1, one 20-byte block (all the PIN needs).
pub fn pbkdf2_sha1(pw: &[u8], salt: &[u8], iter: u32) -> [u8; 20] {
    let mut s = salt.to_vec();
    s.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha1(pw, &s);
    let mut t = u;
    for _ in 1..iter {
        u = hmac_sha1(pw, &u);
        for (a, b) in t.iter_mut().zip(u.iter()) {
            *a ^= b;
        }
    }
    t
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).expect("system random");
    hex(&b)
}

/// Equal-time string compare.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// What a Setup PIN or override PIN may look like.
fn valid_pin(p: &str) -> bool {
    (4..=12).contains(&p.chars().count()) && !p.chars().any(|c| c.is_whitespace())
}

pub struct Access {
    file: PathBuf,
    fixed_pin: Option<String>,
    /// The public demo: every caller has SETUP and there is no PIN to ask for. The demo's route list is the limit.
    open: bool,
    timeout_ms: f64,
    data: Mutex<Option<Value>>,
    sessions: Mutex<HashMap<String, Sess>>,
    bad_pins: Mutex<HashMap<String, Vec<f64>>>,
    /// The last TOTP step each account used, so one code can't be replayed.
    totp_used: Mutex<HashMap<String, u64>>,
    /// An authenticator secret handed out by `totp_begin` that its owner hasn't confirmed yet.
    totp_pending: Mutex<HashMap<String, String>>,
}

/// A session: ends at `exp` unless used again. `user` is `None` for the Setup PIN (which counts as Admin: it is the
/// way back in when nobody remembers an account).
struct Sess {
    exp: f64,
    user: Option<String>,
}

impl Access {
    /// `file` is `<show>.access.json`; `fixed_pin` is `--setup-pin`; `timeout_min` is the idle timeout (default 30).
    pub fn new(file: PathBuf, fixed_pin: Option<String>, timeout_min: f64) -> Access {
        let data = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok());
        Access {
            file,
            fixed_pin: fixed_pin.filter(|p| !p.is_empty()),
            open: false,
            timeout_ms: timeout_min.max(1.0) * 60_000.0,
            data: Mutex::new(data),
            sessions: Mutex::new(HashMap::new()),
            bad_pins: Mutex::new(HashMap::new()),
            totp_used: Mutex::new(HashMap::new()),
            totp_pending: Mutex::new(HashMap::new()),
        }
    }

    /// No PIN (`QLX_DEMO=1` only).
    pub fn open_to_all(mut self, on: bool) -> Access {
        self.open = on;
        self
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn pin_set(&self) -> bool {
        self.fixed_pin.is_some() || self.data.lock().unwrap().as_ref().map_or(false, |d| d.get("hash").is_some())
    }

    fn pin_ok(&self, pin: &str) -> bool {
        if let Some(f) = &self.fixed_pin {
            return same(pin, f);
        }
        let d = self.data.lock().unwrap();
        let Some(d) = d.as_ref() else { return false };
        let (Some(salt), Some(iter), Some(hash)) = (d["salt"].as_str(), d["iter"].as_u64(), d["hash"].as_str()) else { return false };
        same(&hex(&pbkdf2_sha1(pin.as_bytes(), salt.as_bytes(), iter as u32)), hash)
    }

    /// The role and account behind a session key, or `None` when the key is unknown, ended, or its account is gone or
    /// disabled. `touch` pushes the idle timeout out. A role change or a disabled account takes effect on the next
    /// request, because the role is read from the account each time.
    pub fn session(&self, token: Option<&str>, touch: bool) -> Option<(Role, Option<String>)> {
        if self.open { return Some((Role::Admin, None)); }
        let t = token?;
        let mut s = self.sessions.lock().unwrap();
        let now = now_ms();
        let sess = s.get_mut(t)?;
        if sess.exp < now {
            s.remove(t);
            return None;
        }
        let user = sess.user.clone();
        let role = match &user {
            None => Role::Admin,
            Some(u) => match self.user_role(u) {
                Some(r) => r,
                None => {
                    s.remove(t);
                    return None;
                }
            },
        };
        if touch {
            let timeout = if user.is_some() { self.session_ms() } else { self.timeout_ms };
            s.get_mut(t).unwrap().exp = now + timeout;
        }
        Some((role, user))
    }

    /// Is this session allowed to change SETUP (Engineer or Admin, or the Setup PIN)?
    pub fn is_setup(&self, token: Option<&str>, touch: bool) -> bool {
        self.session(token, touch).map_or(false, |(r, _)| r >= Role::Engineer)
    }

    /// The kiosk ids that have a key.
    pub fn kiosk_ids(&self) -> Vec<String> {
        self.data.lock().unwrap().as_ref().and_then(|d| d["kiosks"].as_object().map(|m| m.keys().cloned().collect())).unwrap_or_default()
    }

    /// Is `key` the kiosk's key (compared by its SHA-256, in equal time)?
    pub fn kiosk_key_ok(&self, id: &str, key: &str) -> bool {
        if key.is_empty() { return false; }
        let d = self.data.lock().unwrap();
        let Some(h) = d.as_ref().and_then(|d| d["kiosks"][id]["hash"].as_str()) else { return false };
        same(&super::kiosk::sha256_hex(key.as_bytes()), h)
    }

    fn write_data(&self, d: &mut Option<Value>, v: Value) -> bool {
        let Ok(t) = serde_json::to_string_pretty(&v) else { return false };
        let tmp = self.file.with_extension("tmp");
        if std::fs::write(&tmp, t + "\n").and_then(|_| std::fs::rename(&tmp, &self.file)).is_err() { return false; }
        *d = Some(v);
        true
    }

    /// A new key for a kiosk (the old link stops working). `None` when the file can't be written.
    pub fn kiosk_new_key(&self, id: &str) -> Option<String> {
        let mut b = [0u8; 18];
        getrandom::getrandom(&mut b).ok()?;
        let key = crate::util::b64_encode(&b).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string();
        let mut d = self.data.lock().unwrap();
        let mut v = d.clone().unwrap_or_else(|| json!({}));
        v["kiosks"][id] = json!({ "hash": super::kiosk::sha256_hex(key.as_bytes()) });
        self.write_data(&mut d, v).then_some(key)
    }

    /// Lock a kiosk out. False when it had no key.
    pub fn kiosk_revoke(&self, id: &str) -> bool {
        let mut d = self.data.lock().unwrap();
        let Some(mut v) = d.clone().filter(|v| v["kiosks"][id].is_object()) else { return false };
        v["kiosks"].as_object_mut().unwrap().shift_remove(id);
        self.write_data(&mut d, v)
    }

    pub fn whoami(&self, token: Option<&str>) -> Value {
        let setup = self.is_setup(token, false);
        let mut out = json!({ "setup": setup, "pinSet": self.pin_set() });
        if setup && self.override_set() { out["override"] = json!(true); } // only SETUP is told there is one
        if self.open { out["open"] = json!(true); }
        out
    }

    // ---- the override PIN ----
    // A second way into SETUP for when the Setup PIN is lost, chosen while the show is being set up. Nothing is built
    // in: there is one only if someone set it here. Kept like the PIN, as a salted hash in `<show>.access.json`
    // ("override"), never in the show.

    pub fn override_set(&self) -> bool {
        self.data.lock().unwrap().as_ref().map_or(false, |d| d["override"]["hash"].is_string())
    }

    fn override_ok(&self, pin: &str) -> bool {
        self.data.lock().unwrap().as_ref().map_or(false, |d| Self::pw_ok(&d["override"], pin))
    }

    /// Set the override PIN, or remove it with "". The caller has checked that the session is an Admin one.
    pub fn set_override(&self, pin: &str) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        let remove = pin.is_empty();
        if !remove {
            if !self.pin_set() { return bad("SET THE SETUP PIN FIRST"); }
            if !valid_pin(pin) { return bad("OVERRIDE PIN: 4 TO 12 CHARACTERS, NO SPACES"); }
            if self.pin_ok(pin) { return bad("SAME AS THE SETUP PIN"); }
        }
        let hashed = (!remove).then(|| Self::hash_pw(pin));
        match self.save_with(|v| {
            match &hashed {
                Some((salt, hash)) => v["override"] = json!({ "salt": salt, "iter": PIN_ITER, "hash": hash }),
                None => { if let Some(o) = v.as_object_mut() { o.shift_remove("override"); } }
            }
            Ok(json!(true))
        }) {
            Ok(_) => json!({ "ok": true, "message": if remove { "OVERRIDE PIN REMOVED" } else { "OVERRIDE PIN SET" } }),
            Err(m) => bad(&m),
        }
    }

    pub fn unlock(&self, pin: &Value, addr: &str) -> Value {
        // an older page may still ask: say yes, and never make a PIN out of what was typed
        if self.open { return json!({ "ok": true, "key": "demo", "message": "NO PIN IN THE DEMO" }); }
        let now = now_ms();
        let mut bad = self.bad_pins.lock().unwrap();
        let tries: Vec<f64> = bad.get(addr).map(|v| v.iter().copied().filter(|t| now - t < 60_000.0).collect()).unwrap_or_default();
        if tries.len() >= 5 {
            return json!({ "ok": false, "message": "TOO MANY TRIES, WAIT A MINUTE" });
        }
        let pin_s = pin.as_str();
        if !self.pin_set() {
            let ok = pin_s.map_or(false, valid_pin);
            if !ok {
                return json!({ "ok": false, "needPin": true, "message": "SET A SETUP PIN: 4 TO 12 CHARACTERS" });
            }
            let salt = random_hex(16);
            let hash = hex(&pbkdf2_sha1(pin_s.unwrap().as_bytes(), salt.as_bytes(), PIN_ITER));
            let mut d = self.data.lock().unwrap();
            let mut o: Map<String, Value> = d.as_ref().and_then(|v| v.as_object().cloned()).unwrap_or_default(); // kiosk keys stay
            o.insert("salt".into(), json!(salt));
            o.insert("iter".into(), json!(PIN_ITER));
            o.insert("hash".into(), json!(hash));
            let v = Value::Object(o);
            if let Ok(t) = serde_json::to_string_pretty(&v) {
                let tmp = self.file.with_extension("tmp");
                if std::fs::write(&tmp, t + "\n").and_then(|_| std::fs::rename(&tmp, &self.file)).is_err() {
                    return json!({ "ok": false, "message": "PIN NOT SAVED" });
                }
            }
            *d = Some(v);
        }
        let by_override = !pin_s.map_or(false, |p| self.pin_ok(p));
        if by_override && !pin_s.map_or(false, |p| self.override_ok(p)) {
            let mut t = tries;
            t.push(now);
            bad.insert(addr.to_string(), t);
            return json!({ "ok": false, "message": "WRONG PIN" });
        }
        let key = random_hex(24);
        self.sessions.lock().unwrap().insert(key.clone(), Sess { exp: now + self.timeout_ms, user: None });
        if by_override { return json!({ "ok": true, "key": key, "override": true, "message": "SETUP UNLOCKED WITH THE OVERRIDE PIN" }); }
        json!({ "ok": true, "key": key, "message": "SETUP UNLOCKED" })
    }

    /// Change the Setup PIN: needs the current PIN. A `--setup-pin` start option can't be changed here.
    pub fn pin_change(&self, old: &str, new: &str) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        if self.fixed_pin.is_some() { return bad("PIN SET BY START OPTION"); }
        if !self.take_try(&["pin"]) { return bad("TOO MANY TRIES, WAIT A MINUTE"); }
        if !self.pin_ok(old) { return bad("WRONG PIN"); }
        self.good_try(&["pin"]);
        if !(4..=12).contains(&new.chars().count()) || new.chars().any(|c| c.is_whitespace()) { return bad("NEW PIN: 4 TO 12 CHARACTERS"); }
        let (salt, hash) = Self::hash_pw(new);
        match self.save_with(|v| { v["salt"] = json!(salt); v["iter"] = json!(PIN_ITER); v["hash"] = json!(hash); Ok(json!(true)) }) {
            Ok(_) => json!({ "ok": true, "message": "PIN CHANGED" }),
            Err(m) => bad(&m),
        }
    }

    pub fn lock(&self, token: Option<&str>) -> Value {
        if let Some(t) = token {
            self.sessions.lock().unwrap().remove(t);
        }
        json!({ "ok": true, "message": "LOCKED" })
    }
}

// ---- accounts ----
//
// `<show>.access.json` keeps, beside the Setup PIN (`salt`, `iter`, `hash`) and kiosk keys:
//   "users":  { "<name>": { "salt", "iter", "hash", "role", "disabled"?, "totp"?: "<base32>", "recovery"?: ["<sha256>"] } }
//   "policy": { "anonymous": "operator", "trusted": ["10.1.0.0/24"], "totp": "remote"|"all"|"off", "sessionMin": 480 }
// With no users the panel runs as it always has: anyone may run and edit, SETUP wants the PIN.

const PW_MIN: usize = 6;

fn valid_name(n: &str) -> bool {
    (1..=24).contains(&n.chars().count()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

impl Access {
    fn session_ms(&self) -> f64 {
        self.policy()["sessionMin"].as_f64().filter(|m| *m >= 1.0).unwrap_or(480.0) * 60_000.0
    }

    pub fn policy(&self) -> Value {
        self.data.lock().unwrap().as_ref().map(|d| d["policy"].clone()).filter(|p| p.is_object()).unwrap_or_else(|| json!({}))
    }

    fn user_rec(&self, name: &str) -> Option<Value> {
        self.data.lock().unwrap().as_ref().map(|d| d["users"][name].clone()).filter(|u| u.is_object())
    }

    /// The role of an enabled account.
    fn user_role(&self, name: &str) -> Option<Role> {
        let u = self.user_rec(name)?;
        if u["disabled"] == true {
            return None;
        }
        Role::parse(u["role"].as_str()?)
    }

    pub fn has_users(&self) -> bool {
        self.data.lock().unwrap().as_ref().and_then(|d| d["users"].as_object().map(|m| !m.is_empty())).unwrap_or(false)
    }

    /// Is `addr` on a trusted network (the control room)? No list means every address is: one room, no zones.
    /// A request a proxy forwarded counts as untrusted when there is a list, because its address is the proxy's.
    pub fn trusted(&self, addr: &str, forwarded: bool) -> bool {
        let p = self.policy();
        let nets: Vec<&str> = p["trusted"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        if nets.is_empty() {
            return true;
        }
        let a = addr.trim_start_matches("::ffff:");
        if !forwarded && (a == "127.0.0.1" || a == "::1") {
            return true;
        }
        !forwarded && nets.iter().any(|n| accounts::in_net(a, n))
    }

    /// What a caller with no session may do. No accounts: Programmer (the open behaviour from before accounts).
    /// With accounts: the policy's `anonymous` role (default Operator) on a trusted network, View elsewhere.
    pub fn anonymous_role(&self, addr: &str, forwarded: bool) -> Role {
        if !self.has_users() {
            return Role::Programmer;
        }
        if !self.trusted(addr, forwarded) {
            return Role::View;
        }
        let r = self.policy()["anonymous"].as_str().and_then(Role::parse).unwrap_or(Role::Operator);
        r.min(Role::Programmer) // a session is how anyone gets SETUP
    }

    /// The role, account name and whether it came from a session, for one request.
    pub fn who(&self, token: Option<&str>, addr: &str, forwarded: bool, touch: bool) -> (Role, Option<String>) {
        match self.session(token, touch) {
            Some((r, u)) => (r, u), // a PIN session has no name: the panel's own "by" stays
            None => (self.anonymous_role(addr, forwarded), None),
        }
    }

    fn save_with(&self, f: impl FnOnce(&mut Value) -> Result<Value, String>) -> Result<Value, String> {
        let mut d = self.data.lock().unwrap();
        let mut v = d.clone().unwrap_or_else(|| json!({}));
        let out = f(&mut v)?;
        if self.write_data(&mut d, v) { Ok(out) } else { Err("NOT SAVED".into()) }
    }

    fn hash_pw(pw: &str) -> (String, String) {
        let salt = random_hex(16);
        let hash = hex(&pbkdf2_sha1(pw.as_bytes(), salt.as_bytes(), PIN_ITER));
        (salt, hash)
    }

    fn pw_ok(u: &Value, pw: &str) -> bool {
        let (Some(salt), Some(iter), Some(hash)) = (u["salt"].as_str(), u["iter"].as_u64(), u["hash"].as_str()) else { return false };
        same(&hex(&pbkdf2_sha1(pw.as_bytes(), salt.as_bytes(), iter as u32)), hash)
    }

    /// Count a try against each key before it is checked, so tries sent all at once can't slip past the limit.
    /// False when any of them has had five in the last minute. A try that turns out good is given back (`good_try`).
    fn take_try(&self, keys: &[&str]) -> bool {
        let now = now_ms();
        let mut bad = self.bad_pins.lock().unwrap();
        bad.retain(|_, t| { t.retain(|x| now - x < 60_000.0); !t.is_empty() });
        if keys.iter().any(|k| bad.get(*k).map_or(false, |t| t.len() >= 5)) { return false; }
        for k in keys { bad.entry(k.to_string()).or_default().push(now); }
        true
    }

    fn good_try(&self, keys: &[&str]) {
        let mut bad = self.bad_pins.lock().unwrap();
        for k in keys { if let Some(t) = bad.get_mut(*k) { t.pop(); } }
    }

    /// Sign in. `code` is a TOTP code or one of the account's recovery codes. An account with an authenticator always
    /// needs the code; one without needs it only when the policy says so for where the caller is.
    pub fn login(&self, user: &str, pw: &str, code: Option<&str>, addr: &str, trusted: bool) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        let (ka, ku) = (format!("ip:{addr}"), format!("user:{}", user.to_lowercase()));
        let tries = [ka.as_str(), ku.as_str()];
        if !self.take_try(&tries) {
            return bad("TOO MANY TRIES, WAIT A MINUTE");
        }
        let rec = self.user_rec(user).filter(|u| u["disabled"] != true);
        // hash even for an unknown name, so timing doesn't say which names exist
        let pw_good = match &rec {
            Some(u) => Self::pw_ok(u, pw),
            None => {
                let _ = pbkdf2_sha1(pw.as_bytes(), b"0000000000000000", PIN_ITER);
                false
            }
        };
        let Some(u) = rec.filter(|_| pw_good) else {
            return bad("WRONG NAME OR PASSWORD");
        };
        let secret = u["totp"].as_str().and_then(accounts::base32_decode);
        let pol = self.policy()["totp"].as_str().unwrap_or("remote").to_string();
        let required = pol == "all" || (pol == "remote" && !trusted);
        if secret.is_none() && required {
            self.good_try(&tries);
            return bad("THIS NETWORK NEEDS AN AUTHENTICATOR CODE: SET ONE UP FROM THE CONTROL ROOM");
        }
        if let Some(secret) = secret {
            let Some(code) = code.map(|c| c.trim()).filter(|c| !c.is_empty()) else {
                self.good_try(&tries);
                return json!({ "ok": false, "needCode": true, "message": "AUTHENTICATOR CODE" });
            };
            let step = accounts::totp_match(&secret, code, (now_ms() / 1000.0) as u64);
            let fresh = step.map_or(false, |s| {
                let mut used = self.totp_used.lock().unwrap();
                let last = used.get(&user.to_string()).copied().unwrap_or(0);
                if s > last { used.insert(user.to_string(), s); true } else { false }
            });
            if !fresh && !self.use_recovery(user, code) {
                return bad("WRONG CODE");
            }
        }
        self.good_try(&tries);
        let key = random_hex(24);
        self.sessions.lock().unwrap().insert(key.clone(), Sess { exp: now_ms() + self.session_ms(), user: Some(user.to_string()) });
        json!({ "ok": true, "key": key, "user": user, "role": u["role"], "message": format!("SIGNED IN AS {}", user.to_uppercase()) })
    }

    /// One recovery code, once.
    fn use_recovery(&self, user: &str, code: &str) -> bool {
        let h = super::kiosk::sha256_hex(code.trim().to_lowercase().replace([' ', '-'], "").as_bytes());
        let found = self.user_rec(user).map_or(false, |u| u["recovery"].as_array().map_or(false, |a| a.iter().any(|r| r.as_str().map_or(false, |r| same(r, &h)))));
        found && self.save_with(|v| {
            if let Some(a) = v["users"][user]["recovery"].as_array_mut() { a.retain(|r| r.as_str() != Some(&h)); }
            Ok(json!(true))
        }).is_ok()
    }

    pub fn users_list(&self) -> Value {
        let d = self.data.lock().unwrap();
        let users = d.as_ref().and_then(|d| d["users"].as_object().cloned()).unwrap_or_default();
        Value::Array(users.iter().map(|(n, u)| json!({
            "name": n, "role": u["role"], "disabled": u["disabled"] == true, "totp": u["totp"].is_string(),
            "recovery": u["recovery"].as_array().map_or(0, |a| a.len()),
        })).collect())
    }

    pub fn user_create(&self, name: &str, pw: &str, role: &str) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        if !valid_name(name) { return bad("NAME: 1 TO 24 LETTERS, DIGITS, . _ -"); }
        if pw.chars().count() < PW_MIN { return bad("PASSWORD: AT LEAST 6 CHARACTERS"); }
        let Some(r) = Role::parse(role) else { return bad("ROLE: VIEW, OPERATOR, PROGRAMMER, ENGINEER OR ADMIN") };
        if self.user_rec(name).is_some() { return bad("THAT NAME IS TAKEN"); }
        let (salt, hash) = Self::hash_pw(pw);
        match self.save_with(|v| { v["users"][name] = json!({ "salt": salt, "iter": PIN_ITER, "hash": hash, "role": r.name() }); Ok(json!(true)) }) {
            Ok(_) => json!({ "ok": true, "message": format!("ADDED {}", name.to_uppercase()) }),
            Err(m) => bad(&m),
        }
    }

    /// Change another account: any of `role`, `disabled`, `password` (a temporary one), `totpOff` (lost phone).
    /// The last enabled Admin can't be demoted, disabled or deleted, so accounts can't lock themselves out.
    pub fn user_set(&self, name: &str, patch: &Value) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        let Some(cur) = self.user_rec(name) else { return bad("NO SUCH ACCOUNT") };
        let was_admin = cur["role"] == "admin" && cur["disabled"] != true;
        let role = match patch["role"].as_str() { Some(r) => match Role::parse(r) { Some(r) => Some(r), None => return bad("ROLE: VIEW, OPERATOR, PROGRAMMER, ENGINEER OR ADMIN") }, None => None };
        let off = patch["disabled"] == true;
        if was_admin && (off || role.map_or(false, |r| r != Role::Admin)) && self.admin_count() < 2 {
            return bad("THE LAST ADMIN CAN'T BE DISABLED OR DEMOTED");
        }
        let pw = patch["password"].as_str();
        if let Some(p) = pw { if p.chars().count() < PW_MIN { return bad("PASSWORD: AT LEAST 6 CHARACTERS"); } }
        let hp = pw.map(Self::hash_pw);
        let r = self.save_with(|v| {
            let u = &mut v["users"][name];
            if let Some(r) = role { u["role"] = json!(r.name()); }
            if let Some(b) = patch["disabled"].as_bool() { if b { u["disabled"] = json!(true) } else if let Some(o) = u.as_object_mut() { o.shift_remove("disabled"); } }
            if let Some((salt, hash)) = &hp { u["salt"] = json!(salt); u["iter"] = json!(PIN_ITER); u["hash"] = json!(hash); }
            if patch["totpOff"] == true { if let Some(o) = u.as_object_mut() { o.shift_remove("totp"); o.shift_remove("recovery"); } }
            Ok(json!(true))
        });
        if r.is_ok() && (off || hp.is_some() || patch["totpOff"] == true) { self.end_sessions_of(name); }
        match r { Ok(_) => json!({ "ok": true, "message": format!("SAVED {}", name.to_uppercase()) }), Err(m) => bad(&m) }
    }

    pub fn user_delete(&self, name: &str) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        let Some(cur) = self.user_rec(name) else { return bad("NO SUCH ACCOUNT") };
        if cur["role"] == "admin" && cur["disabled"] != true && self.admin_count() < 2 { return bad("THE LAST ADMIN CAN'T BE DELETED"); }
        match self.save_with(|v| { if let Some(o) = v["users"].as_object_mut() { o.shift_remove(name); } Ok(json!(true)) }) {
            Ok(_) => { self.end_sessions_of(name); json!({ "ok": true, "message": format!("DELETED {}", name.to_uppercase()) }) }
            Err(m) => bad(&m),
        }
    }

    fn admin_count(&self) -> usize {
        self.data.lock().unwrap().as_ref().and_then(|d| d["users"].as_object().map(|m| m.values().filter(|u| u["role"] == "admin" && u["disabled"] != true).count())).unwrap_or(0)
    }

    fn end_sessions_of(&self, name: &str) {
        self.sessions.lock().unwrap().retain(|_, s| s.user.as_deref() != Some(name));
    }

    /// Change your own password (the old one is asked for). Your other sessions end.
    pub fn password_change(&self, user: &str, old: &str, new: &str, keep: Option<&str>) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        let Some(u) = self.user_rec(user) else { return bad("NO SUCH ACCOUNT") };
        let ku = format!("user:{}", user.to_lowercase());
        if !self.take_try(&[&ku]) { return bad("TOO MANY TRIES, WAIT A MINUTE"); }
        if !Self::pw_ok(&u, old) { return bad("WRONG PASSWORD"); }
        self.good_try(&[&ku]);
        if new.chars().count() < PW_MIN { return bad("PASSWORD: AT LEAST 6 CHARACTERS"); }
        let (salt, hash) = Self::hash_pw(new);
        match self.save_with(|v| { v["users"][user]["salt"] = json!(salt); v["users"][user]["iter"] = json!(PIN_ITER); v["users"][user]["hash"] = json!(hash); Ok(json!(true)) }) {
            Ok(_) => {
                self.sessions.lock().unwrap().retain(|k, s| s.user.as_deref() != Some(user) || Some(k.as_str()) == keep);
                json!({ "ok": true, "message": "PASSWORD CHANGED" })
            }
            Err(m) => bad(&m),
        }
    }

    /// Start authenticator setup: a new secret the account must confirm with a code before it counts.
    pub fn totp_begin(&self, user: &str) -> Value {
        let mut b = [0u8; 20];
        getrandom::getrandom(&mut b).expect("system random");
        let secret = accounts::base32_encode(&b);
        self.totp_pending.lock().unwrap().insert(user.to_string(), secret.clone());
        let uri = format!("otpauth://totp/Q-LX:{user}?secret={secret}&issuer=Q-LX&algorithm=SHA1&digits=6&period=30");
        json!({ "ok": true, "secret": secret, "uri": uri })
    }

    /// Confirm with a code from the app. Turns the authenticator on and returns 8 one-time recovery codes (shown once).
    pub fn totp_confirm(&self, user: &str, code: &str) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        let Some(secret) = self.totp_pending.lock().unwrap().get(user).cloned() else { return bad("START AUTHENTICATOR SETUP FIRST") };
        let Some(raw) = accounts::base32_decode(&secret) else { return bad("BAD SECRET") };
        let Some(step) = accounts::totp_match(&raw, code, (now_ms() / 1000.0) as u64) else { return bad("WRONG CODE") };
        let codes: Vec<String> = (0..8).map(|_| { let h = random_hex(5); format!("{}-{}", &h[..5], &h[5..]) }).collect();
        let hashes: Vec<Value> = codes.iter().map(|c| json!(super::kiosk::sha256_hex(c.replace('-', "").as_bytes()))).collect();
        match self.save_with(|v| { v["users"][user]["totp"] = json!(secret); v["users"][user]["recovery"] = Value::Array(hashes); Ok(json!(true)) }) {
            Ok(_) => {
                self.totp_pending.lock().unwrap().remove(user);
                self.totp_used.lock().unwrap().insert(user.to_string(), step);
                json!({ "ok": true, "recovery": codes, "message": "AUTHENTICATOR ON: SAVE THE RECOVERY CODES" })
            }
            Err(m) => bad(&m),
        }
    }

    pub fn policy_set(&self, p: &Value) -> Value {
        let bad = |m: &str| json!({ "ok": false, "message": m });
        let mut out = self.policy();
        if let Some(a) = p["anonymous"].as_str() {
            match Role::parse(a) { Some(r) if r <= Role::Programmer => out["anonymous"] = json!(r.name()), _ => return bad("ANONYMOUS: VIEW, OPERATOR OR PROGRAMMER") }
        }
        if let Some(t) = p["totp"].as_str() {
            if !["off", "remote", "all"].contains(&t) { return bad("AUTHENTICATOR: OFF, REMOTE OR ALL"); }
            out["totp"] = json!(t);
        }
        if let Some(m) = p["sessionMin"].as_f64() {
            if !(1.0..=1440.0).contains(&m) { return bad("SESSION: 1 TO 1440 MINUTES"); }
            out["sessionMin"] = json!(m);
        }
        if let Some(t) = p["trusted"].as_array() {
            let nets: Vec<String> = t.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect();
            if nets.iter().any(|n| !accounts::valid_net(n)) { return bad("TRUSTED: ADDRESSES OR NETWORKS LIKE 10.1.2.0/24"); }
            out["trusted"] = json!(nets);
        }
        match self.save_with(|v| { v["policy"] = out.clone(); Ok(json!(true)) }) {
            Ok(_) => json!({ "ok": true, "policy": out, "message": "SAVED" }),
            Err(m) => bad(&m),
        }
    }

    /// For `studio-lx --recover-access NAME`, run on the controller itself: a new temporary password, authenticator
    /// off, account enabled and an Admin. Creates the account when it doesn't exist. Returns the password.
    pub fn recover(&self, name: &str) -> Result<String, String> {
        if !valid_name(name) { return Err("NAME: 1 TO 24 LETTERS, DIGITS, . _ -".into()); }
        let pw = random_hex(5);
        let (salt, hash) = Self::hash_pw(&pw);
        self.save_with(|v| {
            v["users"][name] = json!({ "salt": salt, "iter": PIN_ITER, "hash": hash, "role": "admin" });
            Ok(json!(true))
        })?;
        Ok(pw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_matches_rfc6070() {
        // RFC 6070 test vector 1 and 2 (PBKDF2-HMAC-SHA1)
        assert_eq!(hex(&pbkdf2_sha1(b"password", b"salt", 1)), "0c60c80f961f0e71f3a9b524af6012062fe037a6");
        assert_eq!(hex(&pbkdf2_sha1(b"password", b"salt", 2)), "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957");
    }

    #[test]
    fn first_unlock_sets_pin_then_checks_it() {
        let dir = std::env::temp_dir().join(format!("qlx-access-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = Access::new(dir.join("x.access.json"), None, 30.0);
        assert_eq!(a.unlock(&json!("12"), "1.1.1.1")["needPin"], true);
        let r = a.unlock(&json!("4321"), "1.1.1.1");
        assert_eq!(r["ok"], true);
        let key = r["key"].as_str().unwrap().to_string();
        assert!(a.is_setup(Some(&key), true));
        a.lock(Some(&key));
        assert!(!a.is_setup(Some(&key), false));
        // a second copy reading the file knows the PIN
        let b = Access::new(dir.join("x.access.json"), None, 30.0);
        assert_eq!(b.unlock(&json!("0000"), "2.2.2.2")["message"], "WRONG PIN");
        assert_eq!(b.unlock(&json!("4321"), "2.2.2.2")["ok"], true);
    }

    #[test]
    fn five_wrong_pins_lock_the_address_out() {
        let a = Access::new(std::env::temp_dir().join("never.access.json"), Some("9999".into()), 30.0);
        for _ in 0..5 {
            assert_eq!(a.unlock(&json!("1"), "9.9.9.9")["message"], "WRONG PIN");
        }
        assert_eq!(a.unlock(&json!("9999"), "9.9.9.9")["ok"], false);
        assert_eq!(a.unlock(&json!("9999"), "8.8.8.8")["ok"], true);
    }
}
