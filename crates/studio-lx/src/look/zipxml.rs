//! QLX importers: a small zip reader and XML reader, enough for GDTF (a zip holding description.xml) and MVR (a zip
//! holding GeneralSceneDescription.xml and the GDTF files). Port of `src/look/zipxml.js`.

use std::collections::HashMap;

pub const MAX_FILE: usize = 200 * 1024 * 1024;
/// Tags nested deeper than this are kept side by side, so a file of unclosed tags can't overflow the stack.
const MAX_DEPTH: usize = 256;

fn le16(b: &[u8], i: usize) -> Option<usize> { b.get(i..i + 2).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize) }
fn le32(b: &[u8], i: usize) -> Option<usize> { b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize) }

pub struct ZipEntry { pub name: String, method: usize, csize: usize, usize_: usize, lho: usize }
pub struct Zip<'a> { buf: &'a [u8], pub entries: Vec<ZipEntry> }

/// Entries from the zip's central directory. Stored (0) and deflate (8) only.
pub fn unzip(buf: &[u8]) -> Result<Zip<'_>, String> {
    if buf.len() < 22 { return Err("not a zip file".into()); }
    let mut e = buf.len() as isize - 22;
    while e >= 0 && le32(buf, e as usize) != Some(0x06054b50) { e -= 1; }
    if e < 0 { return Err("not a zip file".into()); }
    let e = e as usize;
    let n = le16(buf, e + 10).ok_or("not a zip file")?;
    let mut p = le32(buf, e + 16).ok_or("not a zip file")?;
    let mut entries = vec![];
    for _ in 0..n {
        if p + 46 > buf.len() || le32(buf, p) != Some(0x02014b50) { return Err("damaged zip directory".into()); }
        let (method, csize, usize_) = (le16(buf, p + 10).unwrap(), le32(buf, p + 20).unwrap(), le32(buf, p + 24).unwrap());
        let (name_len, extra_len, comm_len, lho) = (le16(buf, p + 28).unwrap(), le16(buf, p + 30).unwrap(), le16(buf, p + 32).unwrap(), le32(buf, p + 42).unwrap());
        let name = String::from_utf8_lossy(buf.get(p + 46..p + 46 + name_len).ok_or("damaged zip directory")?).into_owned();
        entries.push(ZipEntry { name, method, csize, usize_, lho });
        p += 46 + name_len + extra_len + comm_len;
    }
    Ok(Zip { buf, entries })
}

impl<'a> Zip<'a> {
    pub fn has_ext(&self, f: impl Fn(&str) -> bool) -> bool { self.entries.iter().any(|e| f(&e.name)) }
    /// The entry whose name ends with `want` (case-insensitive).
    pub fn entry(&self, want: &str) -> Option<&ZipEntry> {
        let w = want.to_lowercase();
        self.entries.iter().find(|e| { let n = e.name.to_lowercase(); n == w || n.ends_with(&format!("/{w}")) })
    }
    pub fn read(&self, e: &ZipEntry) -> Result<Vec<u8>, String> {
        if e.usize_ > MAX_FILE { return Err(format!("{} is too big to unpack", e.name)); }
        let b = self.buf;
        let start = e.lho + 30 + le16(b, e.lho + 26).ok_or("damaged zip")? + le16(b, e.lho + 28).ok_or("damaged zip")?;
        let raw = b.get(start..start + e.csize).ok_or("damaged zip")?;
        match e.method {
            0 => Ok(raw.to_vec()),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, MAX_FILE).map_err(|e| format!("zip: {e:?}")),
            m => Err(format!("{}: zip compression {m} not supported", e.name)),
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct Node { pub name: String, pub attrs: HashMap<String, String>, pub children: Vec<Node>, pub text: String }

fn entity(t: &str) -> String {
    if !t.contains('&') { return t.to_string(); }
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let rep = tail.find(';').filter(|e| *e <= 10).and_then(|e| {
            let name = &tail[1..e];
            let r = match name.to_lowercase().as_str() {
                "lt" => Some('<'), "gt" => Some('>'), "amp" => Some('&'), "quot" => Some('"'), "apos" => Some('\''),
                n if n.starts_with("#x") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
                n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            r.map(|c| (c, e))
        });
        match rep { Some((c, e)) => { out.push(c); rest = &tail[e + 1..]; } None => { out.push('&'); rest = &tail[1..]; } }
    }
    out.push_str(rest);
    out
}

fn tag_end(s: &str, from: usize) -> Option<usize> {
    let mut q: Option<u8> = None;
    for (k, &c) in s.as_bytes().iter().enumerate().skip(from) {
        match q { Some(x) => { if c == x { q = None; } } None => { if c == b'"' || c == b'\'' { q = Some(c); } else if c == b'>' { return Some(k); } } }
    }
    None
}

fn attrs_of(body: &str) -> HashMap<String, String> {
    let b = body.as_bytes();
    let mut out = HashMap::new();
    let mut i = 0;
    let ws = |c: u8| c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == 0x0b || c == 0x0c;
    while i < b.len() {
        let st = i;
        let mut j = st;
        while j < b.len() && !ws(b[j]) && b[j] != b'=' && b[j] != b'/' { j += 1; }
        if j > st {
            let mut k = j;
            while k < b.len() && ws(b[k]) { k += 1; }
            if k < b.len() && b[k] == b'=' {
                k += 1;
                while k < b.len() && ws(b[k]) { k += 1; }
                if k < b.len() && (b[k] == b'"' || b[k] == b'\'') {
                    let q = b[k];
                    if let Some(end) = b[k + 1..].iter().position(|&c| c == q) {
                        out.insert(body[st..j].to_string(), entity(&body[k + 1..k + 1 + end]));
                        i = k + 1 + end + 1;
                        continue;
                    }
                }
            }
        }
        i = st + 1;
        while i < b.len() && (b[i] & 0xC0) == 0x80 { i += 1; }
    }
    out
}

/// A tree of nodes: declarations, comments, CDATA, self-closing tags, quoted attributes and the standard entities.
pub fn parse_xml(s: &str) -> Node {
    let mut stack: Vec<Node> = vec![Node { name: "#root".into(), ..Default::default() }];
    let mut i = 0;
    let mut too_deep = 0usize;
    let close = |stack: &mut Vec<Node>| { let n = stack.pop().unwrap(); stack.last_mut().unwrap().children.push(n); };
    while i < s.len() {
        let Some(lt) = s[i..].find('<').map(|x| x + i) else { break };
        if lt > i { stack.last_mut().unwrap().text.push_str(&entity(&s[i..lt])); }
        if s[lt..].starts_with("<!--") { match s[lt..].find("-->") { Some(e) => { i = lt + e + 3; continue; } None => break } }
        if s[lt..].starts_with("<![CDATA[") {
            match s[lt..].find("]]>") { Some(e) => { stack.last_mut().unwrap().text.push_str(&s[lt + 9..lt + e]); i = lt + e + 3; continue; } None => break }
        }
        let Some(gt) = tag_end(s, lt + 1) else { break };
        let body = &s[lt + 1..gt];
        i = gt + 1;
        if body.starts_with('?') || body.starts_with('!') { continue; }
        if body.starts_with('/') { if too_deep > 0 { too_deep -= 1; } else if stack.len() > 1 { close(&mut stack); } continue; }
        let name_len = body.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(body.len());
        if name_len == 0 { continue; }
        let node = Node { name: body[..name_len].to_string(), attrs: attrs_of(&body[name_len..]), ..Default::default() };
        if body.ends_with('/') || stack.len() > MAX_DEPTH { if !body.ends_with('/') { too_deep += 1; } stack.last_mut().unwrap().children.push(node); } else { stack.push(node); }
    }
    while stack.len() > 1 { close(&mut stack); }
    stack.pop().unwrap()
}

fn local(n: &str) -> &str { n.rsplit(':').next().unwrap_or(n) }
impl Node {
    pub fn kids<'a>(&'a self, name: &str) -> Vec<&'a Node> { self.children.iter().filter(|c| local(&c.name) == name).collect() }
    pub fn kid(&self, name: &str) -> Option<&Node> { self.children.iter().find(|c| local(&c.name) == name) }
    pub fn find_all<'a>(&'a self, name: &str) -> Vec<&'a Node> { let mut o = vec![]; self.collect(name, &mut o); o }
    fn collect<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) { for c in &self.children { if local(&c.name) == name { out.push(c); } c.collect(name, out); } }
    pub fn find(&self, name: &str) -> Option<&Node> { self.find_all(name).into_iter().next() }
    pub fn attr(&self, k: &str) -> &str { self.attrs.get(k).map(|s| s.as_str()).unwrap_or("") }
}
