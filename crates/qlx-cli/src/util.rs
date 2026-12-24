//! Small JavaScript behaviours the parser and printer depend on.
use serde_json::{json, Value};

/// A JavaScript number as JSON: whole numbers are integers (`100`, not `100.0`).
pub fn num(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 { json!(n as i64) } else { json!(n) }
}

/// `String(n)` for a JavaScript number.
pub fn js_num(n: f64) -> String {
    if n == 0.0 { return "0".into(); }
    if n.is_nan() { return "NaN".into(); }
    if n.is_infinite() { return if n > 0.0 { "Infinity".into() } else { "-Infinity".into() }; }
    let a = n.abs();
    if (1e-6..1e21).contains(&a) { return format!("{n}"); }
    // exponent form, as JavaScript writes it: 1e-7, 1.5e+21
    let s = format!("{n:e}");
    match s.split_once('e') { Some((m, e)) => format!("{m}e{}{}", if e.starts_with('-') { "" } else { "+" }, e), None => s }
}

/// `String(v)` for a JSON value (strings as they are, numbers as JavaScript prints them).
pub fn js_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => js_num(n.as_f64().unwrap_or(f64::NAN)),
        Value::Null => "undefined".into(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

/// `String(x).toLowerCase().replace(/[^a-z0-9]+/g, '')`: names compared with spaces and punctuation ignored.
pub fn norm(s: &str) -> String { s.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect() }

/// A name without case, spaces and punctuation, for finding it by what was typed. A gap between two digits stays, so
/// "Cam 1-2" is not "Cam 12"; letters of any script count.
pub fn name_key(s: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in s.to_lowercase().chars() {
        if !c.is_alphanumeric() { gap = true; continue; }
        if gap && c.is_ascii_digit() && out.ends_with(|p: char| p.is_ascii_digit()) { out.push('.'); }
        out.push(c);
        gap = false;
    }
    out
}

/// `/^(\d+(\.\d*)?|\.\d+)$/`
pub fn is_num(s: &str) -> bool {
    let (a, b) = match s.split_once('.') { Some((a, b)) => (a, Some(b)), None => (s, None) };
    let digits = |t: &str| t.bytes().all(|c| c.is_ascii_digit());
    match b {
        None => !a.is_empty() && digits(a),
        Some(b) => (!a.is_empty() && digits(a) && digits(b)) || (a.is_empty() && !b.is_empty() && digits(b)),
    }
}
/// `/^[+-](num)$/`
pub fn is_signed(s: &str) -> bool { (s.starts_with('+') || s.starts_with('-')) && is_num(&s[1..]) }
/// `/^[+-](num)%$/`
pub fn is_signed_percent(s: &str) -> bool { (s.starts_with('+') || s.starts_with('-')) && s.ends_with('%') && s.len() > 2 && is_num(&s[1..s.len() - 1]) }
/// `/^\d+$/`
pub fn is_int(s: &str) -> bool { !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) }
/// `/^(\d+)-(\d+)$/`
pub fn range(s: &str) -> Option<(&str, &str)> { let (a, b) = s.split_once('-')?; if is_int(a) && is_int(b) { Some((a, b)) } else { None } }
/// `/^(\d+)\/(\d+)$/`
pub fn addr(s: &str) -> Option<(&str, &str)> { let (a, b) = s.split_once('/')?; if is_int(a) && is_int(b) { Some((a, b)) } else { None } }
/// `/^[A-Za-z0-9][A-Za-z0-9_.-]*$/`
pub fn is_id(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(x) if x.is_ascii_alphanumeric()) && c.all(|x| x.is_ascii_alphanumeric() || "_.-".contains(x))
}
/// JavaScript `Number(s)` for the strings the parser has already checked with [`is_num`].
pub fn parse_num(s: &str) -> f64 { let t = if s.starts_with('.') { format!("0{s}") } else { s.to_string() }; t.trim_end_matches('.').parse().unwrap_or(f64::NAN) }
/// `+tok` for a signed number such as `+10` or `-5`.
pub fn parse_signed(s: &str) -> f64 { let (sg, rest) = s.split_at(1); let v = parse_num(rest); if sg == "-" { -v } else { v } }
