//! Tokens: the typed line split into words, with the Eos keypad shorthand opened up (port of `tokenize` in parse.js).
use crate::aliases::{alias, keypad, Keypad};
use crate::util::{is_num, is_signed_percent, range};

pub struct Tokens { pub tokens: Vec<String>, pub force: bool, pub bangs: usize, pub spans: Vec<(usize, Option<usize>)>, pub text: String }

/// Index of a char position in UTF-16 units, to match what the browser's string indexes mean.
fn u16len(s: &str) -> usize { s.encode_utf16().count() }

const NAME_BEFORE: [&str; 12] = ["POSITION", "FROM", "LOOK", "OVERLAY", "FX", "PALETTE", "PRESET", "TO", "TAG", "SPACE", "CHANNEL", "TALENT"];

fn is_label_word(w: &str) -> bool { w.eq_ignore_ascii_case("LABEL") || w.eq_ignore_ascii_case("L") }

fn union_seg(s: &str) -> bool {
    let num = |t: &str| is_num(t) && !t.starts_with('.') && !t.ends_with('.');
    if range(s).is_some() || num(s) { return true; }
    if let Some(r) = s.strip_prefix(['G', 'g']) { if num(r) { return true; } }
    if let Some(r) = s.strip_prefix('g') {
        let mut c = r.chars();
        if matches!(c.next(), Some(x) if x.is_ascii_alphanumeric()) && c.all(|x| x.is_ascii_alphanumeric() || "_.-".contains(x)) { return true; }
    }
    false
}
fn is_union_selection(w: &str) -> bool {
    if !w.contains('+') { return false; }
    let parts: Vec<&str> = w.split('+').filter(|p| !p.is_empty()).collect();
    parts.len() > 1 && parts.iter().all(|p| union_seg(p))
}

type Push<'a> = &'a mut dyn FnMut(&str, usize, Option<usize>);

fn push_union_segment(seg: &str, a: usize, push: Push) {
    let b = a + u16len(seg);
    let num = is_num(seg) && !seg.starts_with('.') && !seg.ends_with('.');
    if range(seg).is_some() || num { push(seg, a, Some(b)); return; }
    if let Some(r) = seg.strip_prefix(['G', 'g']) {
        if is_num(r) && !r.starts_with('.') && !r.ends_with('.') {
            push("GROUP", a, Some(a + 1));
            push(r, a + u16len(r), None);
            return;
        }
    }
    if seg.starts_with('g') && seg[1..].starts_with(|c: char| c.is_ascii_alphanumeric()) { push("GROUP", a, Some(a + 1)); push(seg, a, Some(b)); return; }
    push(seg, a, Some(b));
}
fn push_union_word(w: &str, a: usize, push: Push) {
    let parts: Vec<&str> = w.split('+').filter(|p| !p.is_empty()).collect();
    let mut at = a;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 { push("+", at, Some(at + 1)); at += 1; }
        push_union_segment(p, at, push);
        at += u16len(p);
    }
}

/// `/\d+(?:\.\d+)?|[A-Za-z]+|@|\+|-(?=[A-Za-z])/g` over a word: (text, start in UTF-16 units).
fn keypad_pieces(w: &str) -> Vec<(String, usize)> {
    let c: Vec<char> = w.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_ascii_digit() {
            let s = i;
            while i < c.len() && c[i].is_ascii_digit() { i += 1; }
            if i + 1 < c.len() && c[i] == '.' && c[i + 1].is_ascii_digit() { i += 1; while i < c.len() && c[i].is_ascii_digit() { i += 1; } }
            out.push((c[s..i].iter().collect(), s));
        } else if ch.is_ascii_alphabetic() {
            let s = i;
            while i < c.len() && c[i].is_ascii_alphabetic() { i += 1; }
            out.push((c[s..i].iter().collect(), s));
        } else if ch == '@' || ch == '+' || (ch == '-' && i + 1 < c.len() && c[i + 1].is_ascii_alphabetic()) {
            out.push((ch.to_string(), i)); i += 1;
        } else { i += 1; }
    }
    out
}

/// `/^((?:@|a)|AT)\/(num)$/i` → (length of the first group, the number)
fn slash_level_tail(w: &str) -> Option<(usize, String)> {
    let (head, rest) = w.split_once('/')?;
    if !(head == "@" || head.eq_ignore_ascii_case("a") || head.eq_ignore_ascii_case("at")) { return None; }
    if !is_num(rest) { return None; }
    Some((head.len(), rest.to_string()))
}

pub fn tokenize(line: &str) -> Tokens {
    let mut out: Vec<String> = vec![];
    let mut spans: Vec<(usize, Option<usize>)> = vec![];
    let (mut force, mut bangs) = (false, 0usize);
    let mut text = line.to_string();
    let t = text.trim_end().to_string();
    let nb = t.chars().rev().take_while(|c| *c == '!').count();
    if nb > 0 { bangs = nb; force = true; text = t.chars().take(t.chars().count() - nb).collect(); }
    let chars: Vec<char> = text.chars().collect();
    // UTF-16 offset of each char index
    let mut off = Vec::with_capacity(chars.len() + 1);
    let mut o = 0;
    for c in &chars { off.push(o); o += c.len_utf16(); }
    off.push(o);
    let mut names = false;
    let mut p = 0;
    let n = chars.len();
    while p < n {
        if chars[p].is_whitespace() { p += 1; continue; }
        // "[^"]*" or \S+
        let mut end = p;
        let mut quoted = false;
        if chars[p] == '"' {
            if let Some(q) = chars[p + 1..].iter().position(|c| *c == '"') { end = p + 1 + q + 1; quoted = true; }
        }
        if !quoted { end = p; while end < n && !chars[end].is_whitespace() { end += 1; } }
        let mut w: String = chars[p..end].iter().collect();
        let mut a = off[p];
        let b = off[end];
        p = end;

        let prev = out.last().map(|s| s.to_uppercase()).unwrap_or_default();
        let prev2 = if out.len() >= 2 { out[out.len() - 2].to_uppercase() } else { String::new() };
        let mut push = |tok: &str, a: usize, b: Option<usize>, out: &mut Vec<String>| { out.push(tok.to_string()); spans.push((a, b)); };
        if !names && prev2 == "TALENT" { push(&w, a, Some(b), &mut out); continue; }
        if !names && ["LOOK", "OVERLAY", "FX", "TAKE"].contains(&prev.as_str()) && w.starts_with('"') && w.ends_with('"') {
            let inner: String = w.chars().skip(1).take(w.chars().count().saturating_sub(2)).collect();
            push(&inner, a, Some(b), &mut out); continue;
        }
        if names || NAME_BEFORE.contains(&prev.as_str()) { if is_label_word(&w) { names = true; } push(&w, a, Some(b), &mut out); continue; }
        if is_label_word(&w) { names = true; }
        w = w.replace('=', "+");
        if !names && is_union_selection(&w) {
            let mut items: Vec<(String, usize, Option<usize>)> = vec![];
            push_union_word(&w, a, &mut |t, x, y| items.push((t.to_string(), x, y)));
            for (t, x, y) in items { push(&t, x, y, &mut out); }
            continue;
        }
        let all = keypad_pieces(&w);
        let joined: String = all.iter().map(|x| x.0.as_str()).collect();
        let last = all.last().map(|x| x.0.clone()).unwrap_or_default();
        let tail = if all.len() > 1 && last.to_lowercase().starts_with('l') && !keypad().contains_key(&last.to_uppercase()) && all[all.len() - 2].0.ends_with(|c: char| c.is_ascii_digit()) { Some(all.len() - 1) } else { None };
        let parts = if tail.is_some() { &all[..all.len() - 1] } else { &all[..] };
        let first_signed_digit = { let mut c = w.chars(); matches!(c.next(), Some('+') | Some('-')) && c.next().map_or(false, |d| d.is_ascii_digit()) };
        let glued = (parts.len() > 1 || (tail.is_some() && !parts.is_empty())) && w.chars().any(|c| c.is_ascii_digit()) && !first_signed_digit && joined == w
            && parts.iter().all(|p| p.0.starts_with(|c: char| c.is_ascii_digit() || c == '@' || c == '+' || c == '-') || keypad().contains_key(&p.0.to_uppercase()));
        if glued {
            for pc in parts {
                let at = a + pc.1;
                let to = at + u16len(&pc.0);
                match keypad().get(&pc.0.to_uppercase()) {
                    Some(Keypad::Words(ws)) => for x in ws { push(x, at, Some(to), &mut out); },
                    Some(Keypad::Word(x)) => push(x, at, Some(to), &mut out),
                    _ => push(&pc.0, at, Some(to), &mut out),
                }
            }
            if let Some(t) = tail {
                push(&all[t].0, a + all[t].1, Some(b), &mut out);
                if all[t].0.eq_ignore_ascii_case("l") { names = true; }
            }
            continue;
        }
        let starts_at = w.starts_with('@') && w.chars().count() > 1;
        let a_pct = w.starts_with(['a', 'A']) && is_signed_percent(&w[1..]);
        if starts_at || a_pct {
            let f: String = w.chars().take(1).collect();
            push(&f, a, Some(a + 1), &mut out);
            w = w.chars().skip(1).collect();
            a += 1;
        }
        if w.eq_ignore_ascii_case("AF") { push("AT", a, Some(b), &mut out); push("FULL", a, Some(b), &mut out); continue; }
        if w.eq_ignore_ascii_case("TT") { push("THRU", a, Some(b), &mut out); push("THRU", a, Some(b), &mut out); continue; }
        if let Some((hl, numtxt)) = slash_level_tail(&w) {
            push("AT", a, Some(a + 2), &mut out);
            push("/", a + hl, Some(a + hl + 1), &mut out);
            push(&numtxt, a + hl + 1, Some(b), &mut out);
            continue;
        }
        push(&w, a, Some(b), &mut out);
    }
    // Eos keypad levels: after the @ or A key, one digit is tens (A5 = 50, @0 = 0, A05 = 5). The word AT is literal.
    for k in 0..out.len().saturating_sub(1) {
        if (out[k] == "@" || out[k].eq_ignore_ascii_case("A")) && out[k + 1].len() == 1 && out[k + 1].as_bytes()[0].is_ascii_digit() {
            let d: u32 = out[k + 1].parse().unwrap_or(0);
            out[k + 1] = (d * 10).to_string();
        }
    }
    let _ = alias;
    Tokens { tokens: out, force, bangs, spans, text }
}

// ---- natural-language target expressions (`normalizeTargetExpression`) ----

fn is_word(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }
fn at_boundary(s: &[char], i: usize) -> bool { i == 0 || !is_word(s[i - 1]) }
fn starts_ci(s: &[char], i: usize, w: &str) -> bool {
    let n = w.chars().count();
    i + n <= s.len() && s[i..i + n].iter().zip(w.chars()).all(|(a, b)| a.to_ascii_lowercase() == b)
}
fn ws_run(s: &[char], mut i: usize) -> Option<usize> { let a = i; while i < s.len() && s[i].is_whitespace() { i += 1; } if i > a { Some(i) } else { None } }
/// `\d+(?:\.\d+)?` at `i`: the end.
fn num_at(s: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    while j < s.len() && s[j].is_ascii_digit() { j += 1; }
    if j == i { return None; }
    if j + 1 < s.len() && s[j] == '.' && s[j + 1].is_ascii_digit() { j += 1; while j < s.len() && s[j].is_ascii_digit() { j += 1; } }
    Some(j)
}
/// `\b(num)\s+(word)\s+(num)` -> `a-b`, globally.
fn join_ranges(s: &[char], words: &[&str]) -> Vec<char> {
    let mut out = vec![];
    let mut i = 0;
    'outer: while i < s.len() {
        if s[i].is_ascii_digit() && at_boundary(s, i) {
            if let Some(a_end) = num_at(s, i) {
                if let Some(p) = ws_run(s, a_end) {
                    for w in words {
                        if starts_ci(s, p, w) {
                            if let Some(q) = ws_run(s, p + w.len()) {
                                if let Some(b_end) = num_at(s, q) {
                                    out.extend_from_slice(&s[i..a_end]); out.push('-'); out.extend_from_slice(&s[q..b_end]);
                                    i = b_end; continue 'outer;
                                }
                            }
                        }
                    }
                }
            }
        }
        out.push(s[i]); i += 1;
    }
    out
}

/// Natural-language spellings of a union selection ("channels 1 thru 5 plus group keys") as the compact form the parser reads.
pub fn normalize_target_expression(text: &str) -> String {
    let t = text.trim();
    let mut s: Vec<char> = t.chars().collect();
    // /^channels?\s+/i
    if starts_ci(&s, 0, "channel") {
        let mut p = 7; if p < s.len() && s[p].to_ascii_lowercase() == 's' { p += 1; }
        if let Some(q) = ws_run(&s, p) { s = s[q..].to_vec(); }
    }
    if s.is_empty() { return String::new(); }
    s = join_ranges(&s, &["through", "thru"]);
    s = join_ranges(&s, &["to"]);
    // \bgroup\s+(?=[A-Za-z0-9])  ->  G
    let mut out = vec![]; let mut i = 0;
    while i < s.len() {
        if at_boundary(&s, i) && starts_ci(&s, i, "group") {
            if let Some(q) = ws_run(&s, i + 5) { if q < s.len() && s[q].is_ascii_alphanumeric() { out.push('G'); i = q; continue; } }
        }
        out.push(s[i]); i += 1;
    }
    s = out; out = vec![]; i = 0;
    // \bplus\b -> +
    while i < s.len() {
        if at_boundary(&s, i) && starts_ci(&s, i, "plus") && (i + 4 >= s.len() || !is_word(s[i + 4])) { out.push('+'); i += 4; continue; }
        out.push(s[i]); i += 1;
    }
    // \s*\+\s* -> +
    let joined: String = out.iter().collect();
    let mut res = String::new();
    let mut pending_ws = String::new();
    let mut skip_ws = false;
    for c in joined.chars() {
        if c.is_whitespace() { if skip_ws { continue; } pending_ws.push(c); continue; }
        if c == '+' { pending_ws.clear(); res.push('+'); skip_ws = true; continue; }
        res.push_str(&pending_ws); pending_ws.clear(); skip_ws = false; res.push(c);
    }
    res.push_str(&pending_ws);
    res.split_whitespace().collect::<Vec<_>>().join(" ")
}
