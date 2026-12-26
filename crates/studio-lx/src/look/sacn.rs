//! sACN (ANSI E1.31) output for the look engine: the packets of `src/sacn.js` and the frame loop of
//! `SacnOutput` in `src/look/output.js` (multicast or unicast targets, per-universe priority, sync packets, universe
//! discovery, stream terminated on stop). Art-Net, per-NIC OUTPUTS targets, pair offsets and KILL plug in here next.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use socket2::{Domain, Protocol, Socket, Type};

use super::sacn_monitor::DISCOVERY_ADDRESS;
use super::usbdmx::{self, UsbOut};
use super::show::Show;
use crate::util::now_ms;

pub const SACN_PORT: u16 = 5568;
const ACN_ID: [u8; 12] = [0x41, 0x53, 0x43, 0x2d, 0x45, 0x31, 0x2e, 0x31, 0x37, 0x00, 0x00, 0x00];

pub fn multicast_address(universe: u16) -> Ipv4Addr {
    Ipv4Addr::new(239, 255, (universe >> 8) as u8, (universe & 0xff) as u8)
}

pub struct Data<'a> {
    pub cid: &'a [u8; 16],
    pub source_name: &'a str,
    pub priority: i64,
    pub sequence: u8,
    pub universe: u16,
    pub data: &'a [u8],
    pub terminated: bool,
    pub sync_address: u16,
}

/// The source name as it goes in the 64-byte field.
fn name_field(source_name: &str) -> Vec<u8> {
    // Node writes String(name).slice(0, 63) as utf8; truncate on a character boundary so it never splits one
    let mut name: Vec<u8> = Vec::new();
    for c in source_name.chars().take(63) {
        let mut buf = [0u8; 4];
        let enc = c.encode_utf8(&mut buf).as_bytes();
        if name.len() + enc.len() > 64 {
            break;
        }
        name.extend_from_slice(enc);
    }
    name
}

pub fn build_packet(p: &Data) -> Vec<u8> {
    let mut b = vec![0u8; 638];
    let put16 = |b: &mut Vec<u8>, at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_be_bytes());
    put16(&mut b, 0, 0x0010);
    put16(&mut b, 2, 0x0000);
    b[4..16].copy_from_slice(&ACN_ID);
    put16(&mut b, 16, 0x7000 | (638 - 16));
    b[18..22].copy_from_slice(&4u32.to_be_bytes());
    b[22..38].copy_from_slice(p.cid);
    put16(&mut b, 38, 0x7000 | (638 - 38));
    b[40..44].copy_from_slice(&2u32.to_be_bytes());
    let name = name_field(p.source_name);
    b[44..44 + name.len()].copy_from_slice(&name);
    b[108] = p.priority.clamp(0, 200) as u8;
    put16(&mut b, 109, p.sync_address);
    b[111] = p.sequence;
    b[112] = if p.terminated { 0x40 } else { 0x00 };
    put16(&mut b, 113, p.universe);
    put16(&mut b, 115, 0x7000 | (638 - 115));
    b[117] = 0x02;
    b[118] = 0xa1;
    put16(&mut b, 119, 0);
    put16(&mut b, 121, 1);
    put16(&mut b, 123, 513);
    b[125] = 0;
    let m = p.data.len().min(512);
    b[126..126 + m].copy_from_slice(&p.data[..m]);
    b
}

/// E1.31 universe synchronization packet.
pub fn build_sync_packet(cid: &[u8; 16], sequence: u8, sync_address: u16) -> Vec<u8> {
    let mut b = vec![0u8; 49];
    b[0..2].copy_from_slice(&0x0010u16.to_be_bytes());
    b[4..16].copy_from_slice(&ACN_ID);
    b[16..18].copy_from_slice(&(0x7000u16 | (49 - 16)).to_be_bytes());
    b[18..22].copy_from_slice(&8u32.to_be_bytes());
    b[22..38].copy_from_slice(cid);
    b[38..40].copy_from_slice(&(0x7000u16 | (49 - 38)).to_be_bytes());
    b[40..44].copy_from_slice(&1u32.to_be_bytes());
    b[44] = sequence;
    b[45..47].copy_from_slice(&sync_address.to_be_bytes());
    b
}

/// E1.31-2018 universe discovery: sent every 10 s to 239.255.250.214, at most 512 universes a page.
pub const DISCOVERY_INTERVAL: Duration = Duration::from_secs(10);
const DISCOVERY_PAGE: usize = 512;

/// The pages that list `universes` (ascending, no repeats). No universes, no packets.
pub fn build_discovery_packets(cid: &[u8; 16], source_name: &str, universes: &BTreeSet<u16>) -> Vec<Vec<u8>> {
    let all: Vec<u16> = universes.iter().copied().collect();
    let last_page = all.len().saturating_sub(1) / DISCOVERY_PAGE;
    let name = name_field(source_name);
    all.chunks(DISCOVERY_PAGE).enumerate().map(|(page, list)| {
        let len = 120 + 2 * list.len();
        let mut b = vec![0u8; len];
        let flags = |at: usize| (0x7000u16 | (len - at) as u16).to_be_bytes();
        b[0..2].copy_from_slice(&0x0010u16.to_be_bytes());
        b[4..16].copy_from_slice(&ACN_ID);
        b[16..18].copy_from_slice(&flags(16));
        b[18..22].copy_from_slice(&8u32.to_be_bytes()); // VECTOR_ROOT_E131_EXTENDED
        b[22..38].copy_from_slice(cid);
        b[38..40].copy_from_slice(&flags(38));
        b[40..44].copy_from_slice(&2u32.to_be_bytes()); // VECTOR_E131_EXTENDED_DISCOVERY
        b[44..44 + name.len()].copy_from_slice(&name);
        b[112..114].copy_from_slice(&flags(112));
        b[114..118].copy_from_slice(&1u32.to_be_bytes()); // VECTOR_UNIVERSE_DISCOVERY_UNIVERSE_LIST
        b[118] = page as u8;
        b[119] = last_page as u8;
        for (i, u) in list.iter().enumerate() {
            b[120 + 2 * i..122 + 2 * i].copy_from_slice(&u.to_be_bytes());
        }
        b
    }).collect()
}

/// One list per network adapter: rows that leave by the same adapter are one list (two lists from one sender would
/// overwrite each other at the receiver). `targets`: (output row, adapter, its universe filter). Returns the row to
/// send from and the universes.
fn discovery_lists(targets: &[(usize, Option<Ipv4Addr>, Option<&HashSet<u16>>)], universes: &BTreeSet<u16>) -> Vec<(usize, BTreeSet<u16>)> {
    let mut by: Vec<(Option<Ipv4Addr>, usize, BTreeSet<u16>)> = vec![];
    for (idx, via, only) in targets {
        let list: BTreeSet<u16> = universes.iter().copied().filter(|u| only.map_or(true, |s| s.contains(u))).collect();
        if list.is_empty() {
            continue;
        }
        match by.iter_mut().find(|b| b.0 == *via) {
            Some(b) => b.2.extend(list),
            None => by.push((*via, *idx, list)),
        }
    }
    by.into_iter().map(|(_, idx, list)| (idx, list)).collect()
}

/// The adapter address the OS route would use for multicast (nothing is sent).
fn route_address() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((DISCOVERY_ADDRESS, SACN_PORT)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// One unicast target: an address, and the universes it takes (`None` = all).
#[derive(Clone, Debug, PartialEq)]
pub struct Unicast {
    pub ip: Ipv4Addr,
    pub universes: Option<HashSet<u16>>,
}

/// `10.0.0.5,10.0.0.6@3,10.0.0.7@4-6+9` → targets. Errors name the bad entry, so a typo stops the start instead of
/// quietly sending a universe nowhere.
pub fn parse_unicast(spec: &str) -> Result<Option<Vec<Unicast>>, String> {
    let mut out = Vec::new();
    for raw in spec.split(',') {
        let e = raw.trim();
        if e.is_empty() {
            continue;
        }
        let parts: Vec<&str> = e.split('@').collect();
        let bad = || format!("--unicast: \"{e}\" is not an IPv4 address (optionally @universes, e.g. 10.0.0.7@4-6+9)");
        if parts.len() > 2 {
            return Err(bad());
        }
        let octets: Vec<&str> = parts[0].split('.').collect();
        if octets.len() != 4 || !octets.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|c| c.is_ascii_digit()) && p.parse::<u16>().map_or(false, |n| n <= 255)) {
            return Err(bad());
        }
        let ip: Ipv4Addr = parts[0].parse().map_err(|_| bad())?;
        let mut universes = None;
        if let Some(us) = parts.get(1) {
            let mut set = HashSet::new();
            for r in us.split('+') {
                let r = r.trim();
                let (a, b) = r.split_once('-').map_or((r, r), |(a, b)| (a, b));
                let (a, b): (u32, u32) = match (a.parse(), b.parse()) {
                    (Ok(a), Ok(b)) if a >= 1 && b <= 63999 && b >= a && !r.is_empty() => (a, b),
                    _ => return Err(format!("--unicast: bad universe \"{r}\" in \"{e}\"")),
                };
                set.extend((a..=b).map(|u| u as u16));
            }
            universes = Some(set);
        }
        out.push(Unicast { ip, universes });
    }
    Ok(if out.is_empty() { None } else { Some(out) })
}

#[derive(Clone, Default, Debug)]
pub struct SacnConfig {
    pub unicast: Option<Vec<Unicast>>,
    /// The adapter multicast leaves by (`--iface`); `None` is the OS route.
    pub iface: Option<Ipv4Addr>,
    /// Destination port (5568; tests use another).
    pub port: Option<u16>,
    /// Art-Net destination port (6454; tests use another).
    pub art_port: Option<u16>,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub frames: u64,
    pub packets: u64,
    pub errors: u64,
    pub last_error: Option<String>,
}

pub const ARTNET_PORT: u16 = 6454;

/// Art-Net 4 ArtDmx. Port-Address = universe - 1 (sACN universe 1 is Art-Net 0:0:0). No priority in Art-Net.
pub fn build_art_dmx(universe: u16, data: &[u8], sequence: u8) -> Vec<u8> {
    let pa = universe.wrapping_sub(1) & 0x7fff;
    let mut b = vec![0u8; 18 + 512];
    b[..8].copy_from_slice(b"Art-Net\0");
    b[8..10].copy_from_slice(&0x5000u16.to_le_bytes());
    b[10..12].copy_from_slice(&14u16.to_be_bytes());
    b[12] = sequence;
    b[14] = (pa & 0xff) as u8;
    b[15] = ((pa >> 8) & 0x7f) as u8;
    b[16..18].copy_from_slice(&512u16.to_be_bytes());
    let m = data.len().min(512);
    b[18..18 + m].copy_from_slice(&data[..m]);
    b
}

/// What one universe went out as in the last frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sent {
    Pri(i64),
    Art,
}

/// When the last frame went out, each universe's priorities (and Art-Net), and the standby offset it carried.
#[derive(Clone, Debug)]
pub struct LastSend {
    pub at: f64,
    pub universes: BTreeMap<u16, Vec<Sent>>,
    pub offset: i64,
}

/// One thing this copy sends to: an adapter address (or the OS route), a protocol, the universes it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct SendTarget {
    pub id: String,
    pub ip: Option<Ipv4Addr>,
    pub protocol: String,
    pub universes: Option<HashSet<u16>>,
    pub priority: Option<i64>,
    pub dest: Option<Ipv4Addr>,
    /// USB DMX (`usbpro` / `usbopen`): the serial port name. No socket; the universe is the one in `universes`.
    pub serial: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TargetStats {
    pub packets: u64,
    pub errors: u64,
    pub last_error: Option<String>,
    pub ready: bool,
}

struct Out {
    t: SendTarget,
    sock: Option<UdpSocket>,
    st: TargetStats,
    usb: Option<UsbOut>,
}

pub struct SacnOut {
    cfg: SacnConfig,
    /// The public demo: frames reach the monitor (`tap`) only. No socket and no serial port is ever opened.
    local: bool,
    cid: [u8; 16],
    seq: HashMap<u16, u8>,
    sync_seq: HashMap<u16, u8>,
    art_seq: HashMap<u16, u8>,
    outs: Vec<Out>,
    pub stats: Stats,
    pub last_send: Option<LastSend>,
    /// The engine's last frames (SETUP > OUTPUTS > LIVE).
    pub last: HashMap<String, HashMap<u16, Vec<u8>>>,
    /// Nothing is sent while held (a copy still syncing) or killed.
    pub hold: bool,
    pub killed: bool,
    /// The kill in force has ended the streams.
    terminated: bool,
    /// OUTPUTS mode BACKUP: sACN at `backup_offset` below the show's priority, Art-Net held.
    pub backup: bool,
    pub backup_offset: i64,
    /// Pair follower: priority offset below the show's.
    pub priority_offset: i64,
    /// Pair node letter: the source name is `<show source name> <node>` (63 characters at most).
    pub source_suffix: Option<String>,
    /// The sACN monitor's view of this box's own output (one packet per universe per frame, the highest priority).
    pub tap: Option<std::sync::Arc<dyn Fn(&[u8]) + Send + Sync>>,
    /// How serial ports are opened (the real one, or a fake in tests).
    pub usb_opener: usbdmx::Opener,
    /// USB targets lent to an RDM session: they stay silent (and are not reopened) until given back.
    rdm_hold: HashSet<String>,
    /// When universe discovery last went out.
    discovery_at: Option<Instant>,
}

/// A new CID: a version 4 UUID.
fn random_cid() -> [u8; 16] {
    let mut c = [0u8; 16];
    getrandom::getrandom(&mut c).expect("system random");
    c[6] = (c[6] & 0x0f) | 0x40;
    c[8] = (c[8] & 0x3f) | 0x80;
    c
}

/// This machine's sender ID file, in the data folder. Never in the show, never sent to the pair peer or the store.
pub const CID_FILE: &str = "sacn-cid.json";

fn parse_cid(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut c = [0u8; 16];
    for (i, b) in c.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    (c != [0u8; 16]).then_some(c)
}

/// The sender ID this machine keeps for pair node `node`, made and saved the first time. A file written on another
/// machine (a copied data folder) is not reused: two senders must never share an ID. The error is why it couldn't be
/// saved; the ID still works for this run.
pub fn stored_cid(dir: &Path, node: &str, host: &str) -> ([u8; 16], Option<String>) {
    let file = dir.join(CID_FILE);
    let mut doc = std::fs::read_to_string(&file).ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|v| v["host"] == host)
        .unwrap_or_else(|| json!({ "host": host }));
    if let Some(c) = doc[node].as_str().and_then(parse_cid) {
        return (c, None);
    }
    let c = random_cid();
    doc[node] = json!(c.iter().map(|b| format!("{b:02x}")).collect::<String>());
    (c, super::files::write_json_atomic(&file, &doc).err())
}

impl SacnOut {
    /// One default target (the OS route, or `--iface`); `set_targets` replaces it with the OUTPUTS list.
    pub fn new(cfg: SacnConfig) -> std::io::Result<SacnOut> {
        SacnOut::make(cfg, false)
    }

    /// Output that goes nowhere but the monitor (see `local`): no target, however it is set up, can send.
    pub fn local_only() -> std::io::Result<SacnOut> {
        SacnOut::make(SacnConfig::default(), true)
    }

    fn make(cfg: SacnConfig, local: bool) -> std::io::Result<SacnOut> {
        let mut o = SacnOut {
            local, cid: random_cid(), seq: HashMap::new(), sync_seq: HashMap::new(), art_seq: HashMap::new(), outs: vec![], stats: Stats::default(),
            last_send: None, last: HashMap::new(), hold: false, killed: false, terminated: false, backup: false, backup_offset: 10, priority_offset: 0, source_suffix: None, tap: None, usb_opener: usbdmx::real_opener(), rdm_hold: HashSet::new(), discovery_at: None, cfg,
        };
        let t = SendTarget { id: String::new(), ip: None, protocol: "sacn".into(), universes: None, priority: None, dest: None, serial: None };
        let out = o.open(t);
        if let Some(e) = &out.st.last_error {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, e.clone()));
        }
        o.outs.push(out);
        Ok(o)
    }

    pub fn cid(&self) -> [u8; 16] { self.cid }
    /// The stored sender ID, set before the first frame goes out.
    pub fn set_cid(&mut self, cid: [u8; 16]) { self.cid = cid; }

    fn open(&self, t: SendTarget) -> Out {
        let mut st = TargetStats::default();
        if self.local {
            st.ready = true;
            return Out { t, sock: None, st, usb: None };
        }
        if let Some(kind) = usbdmx::Kind::from_protocol(&t.protocol) {
            if self.rdm_hold.contains(&t.id) { st.last_error = Some("RDM SESSION".into()); return Out { t, sock: None, st, usb: None }; }
            let usb = match t.serial.as_deref() {
                None => { st.last_error = Some("NO PORT".into()); None }
                Some(p) => match UsbOut::start(p, kind, &self.usb_opener) {
                    Ok(u) => { st.ready = true; Some(u) }
                    Err(e) => { st.errors += 1; st.last_error = Some(e); None }
                },
            };
            return Out { t, sock: None, st, usb };
        }
        let mk = || -> std::io::Result<UdpSocket> {
            let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            s.set_reuse_address(true)?;
            s.bind(&SocketAddr::V4(SocketAddrV4::new(t.ip.unwrap_or(Ipv4Addr::UNSPECIFIED), 0)).into())?;
            if t.protocol == "artnet" {
                s.set_broadcast(true)?;
            } else {
                s.set_multicast_ttl_v4(8)?;
                if let Some(i) = t.ip.or(self.cfg.iface) {
                    s.set_multicast_if_v4(&i)?;
                }
            }
            Ok(s.into())
        };
        let sock = match mk() {
            Ok(s) => { st.ready = true; Some(s) }
            Err(e) => { st.errors += 1; st.last_error = Some(e.to_string()); None }
        };
        Out { t, sock, st, usb: None }
    }

    /// Rebind to this list; a target whose address, protocol and destination are unchanged keeps its socket and counters.
    pub fn set_targets(&mut self, list: Vec<SendTarget>) {
        let mut old: Vec<Out> = std::mem::take(&mut self.outs);
        let kept: Vec<(SendTarget, Option<Out>)> = list.into_iter().map(|t| {
            let i = old.iter().position(|o| o.t.id == t.id && o.t.ip == t.ip && o.t.protocol == t.protocol && o.t.dest == t.dest && o.t.serial == t.serial);
            let o = i.map(|i| old.remove(i));
            (t, o)
        }).collect();
        // A target that went away just stops (receivers apply their own timeout); its socket closes with it. Before the
        // new ones open: a serial port opens once, and a new row or protocol may want the same one.
        drop(old);
        self.outs = kept.into_iter().map(|(t, o)| match o {
            Some(mut o) => {
                o.t.universes = t.universes;
                o.t.priority = t.priority;
                o
            }
            None => self.open(t),
        }).collect();
    }

    pub fn target_stats(&self) -> Vec<(String, TargetStats)> {
        self.outs.iter().map(|o| {
            let mut st = o.st.clone();
            if let Some(u) = &o.usb { let s = u.stats(); st.packets = s.frames; st.errors += s.errors; if s.last_error.is_some() { st.last_error = s.last_error; } }
            (o.t.id.clone(), st)
        }).collect()
    }
    /// Lend a USB PRO target's port to an RDM session: the line is blanked, the worker stops and the open port is returned.
    pub fn rdm_take(&mut self, id: &str) -> Result<(usbdmx::Kind, String, Box<dyn usbdmx::SerialLink>), String> {
        let o = self.outs.iter_mut().find(|o| o.t.id == id).ok_or_else(|| "NO SUCH TARGET".to_string())?;
        let Some(kind) = usbdmx::Kind::from_protocol(&o.t.protocol) else { return Err("NOT A USB TARGET".into()) };
        if kind != usbdmx::Kind::Pro { return Err("RDM NEEDS USB PRO".into()); }
        let port = o.t.serial.clone().unwrap_or_default();
        let Some(usb) = o.usb.take() else { return Err(o.st.last_error.clone().unwrap_or_else(|| "PORT NOT OPEN".into())) };
        let link = usb.take().ok_or_else(|| "PORT LOST".to_string())?;
        o.st.ready = false;
        o.st.last_error = Some("RDM SESSION".into());
        self.rdm_hold.insert(id.to_string());
        Ok((kind, port, link))
    }

    /// The session is over: the output worker takes the port back and sends the current frame at once.
    pub fn rdm_give(&mut self, id: &str, kind: usbdmx::Kind, port: &str, link: Box<dyn usbdmx::SerialLink>) {
        self.rdm_hold.remove(id);
        let standby = self.offset();
        let Some(o) = self.outs.iter_mut().find(|o| o.t.id == id && o.t.serial.as_deref() == Some(port)) else { return };
        match UsbOut::from_link(port, kind, link) {
            Ok(u) => {
                // Killed or on standby the line stays dark, as it does for every other frame.
                let live = !self.hold && !self.killed && standby == 0;
                if let Some(f) = self.last.values().find_map(|fr| o.t.universes.as_ref().and_then(|s| s.iter().find_map(|u| fr.get(u)))).filter(|_| live) { u.push(f); }
                o.usb = Some(u); o.st.ready = true; o.st.last_error = None;
            }
            Err(e) => { o.st.last_error = Some(e); }
        }
    }
    pub fn rdm_held(&self, id: &str) -> bool { self.rdm_hold.contains(id) }
    pub fn target_ids(&self) -> Vec<String> { self.outs.iter().map(|o| o.t.id.clone()).collect() }

    fn port(&self) -> u16 {
        self.cfg.port.unwrap_or(SACN_PORT)
    }

    /// The priority one target sends for a universe: its own (SETUP > OUTPUTS) or the show's, less the standby offset
    /// (pair follower or mode BACKUP: the larger of the two, never both).
    pub fn offset(&self) -> i64 {
        self.priority_offset.max(if self.backup { self.backup_offset } else { 0 })
    }

    fn source_name(&self, show: &Show) -> String {
        match &self.source_suffix { Some(n) => format!("{} {n}", show.output.source_name).chars().take(63).collect(), None => show.output.source_name.clone() }
    }

    fn send_priority(&self, o: &Out, show_pri: i64) -> i64 {
        let p = o.t.priority.unwrap_or(show_pri);
        let off = self.offset();
        if off != 0 { (p - off).max(0) } else { p }
    }

    /// Show universes no unicast target receives: they go out multicast (empty without --unicast).
    fn unsent(&self, all: &[u16]) -> HashSet<u16> {
        match &self.cfg.unicast {
            None => HashSet::new(),
            Some(t) => all.iter().copied().filter(|x| !t.iter().any(|t| t.universes.as_ref().map_or(true, |s| s.contains(x)))).collect(),
        }
    }

    fn dests(&self, u: u16, universes: &[u16], mc: &HashSet<u16>) -> Vec<Ipv4Addr> {
        let Some(targets) = &self.cfg.unicast else { return vec![multicast_address(u)] };
        let mut to: Vec<Ipv4Addr> = targets.iter().filter(|t| t.universes.as_ref().map_or(true, |s| universes.iter().any(|x| s.contains(x)))).map(|t| t.ip).collect();
        if universes.iter().any(|x| mc.contains(x)) {
            to.push(multicast_address(u));
        }
        to
    }

    /// One packet out of one target (all its destinations).
    fn send_on(&mut self, idx: usize, buf: &[u8], u: u16, universes: &[u16], mc: &HashSet<u16>) {
        let to = self.dests(u, universes, mc);
        let port = self.port();
        let o = &mut self.outs[idx];
        let Some(sock) = &o.sock else { return };
        for ip in to {
            match sock.send_to(buf, SocketAddrV4::new(ip, port)) {
                Ok(_) => { o.st.packets += 1; self.stats.packets += 1; }
                Err(e) => { o.st.errors += 1; o.st.last_error = Some(e.to_string()); self.stats.errors += 1; self.stats.last_error = Some(e.to_string()); }
            }
        }
    }

    fn send_art(&mut self, idx: usize, u: u16, data: &[u8]) {
        let n = self.art_seq.get(&u).map_or(0, |s| *s) % 255 + 1; // 1..255 (0 = no sequencing)
        self.art_seq.insert(u, n);
        let pkt = build_art_dmx(u, data, n);
        let port = self.cfg.art_port.unwrap_or(ARTNET_PORT);
        let o = &mut self.outs[idx];
        let Some(sock) = &o.sock else { return };
        let dest = o.t.dest.unwrap_or(Ipv4Addr::BROADCAST);
        match sock.send_to(&pkt, SocketAddrV4::new(dest, port)) {
            Ok(_) => { o.st.packets += 1; self.stats.packets += 1; }
            Err(e) => { o.st.errors += 1; o.st.last_error = Some(e.to_string()); self.stats.errors += 1; self.stats.last_error = Some(e.to_string()); }
        }
    }

    /// One output frame: every universe of every space, then sync packets (Node `SacnOutput.tick`). Targets with
    /// different priorities get their own packet.
    pub fn tick(&mut self, show: &Show, frames: &HashMap<String, HashMap<u16, Vec<u8>>>) {
        self.last = frames.clone();
        if self.hold || self.killed {
            return;
        }
        let all: Vec<u16> = {
            let mut v: Vec<u16> = show.spaces.values().flat_map(|s| s.universes.keys().copied()).collect();
            v.sort();
            v.dedup();
            v
        };
        let mc = self.unsent(&all);
        self.stats.frames += 1;
        let off = self.offset();
        let mut sent: BTreeMap<u16, Vec<Sent>> = BTreeMap::new();
        let source = self.source_name(show);
        let n = self.outs.len();
        for sp_ in show.spaces.values() {
            let sync = sp_.sync.unwrap_or(0);
            let empty = HashMap::new();
            let fr = frames.get(&sp_.id).unwrap_or(&empty);
            let mut us: Vec<u16> = fr.keys().copied().collect();
            us.sort();
            for u in &us {
                let seq = self.seq.get(u).map_or(0, |s| s.wrapping_add(1));
                self.seq.insert(*u, seq);
                let show_pri = sp_.universes.get(u).map_or(100, |m| m.priority);
                // priority groups, highest first
                let mut groups: Vec<(i64, Vec<usize>)> = vec![];
                for i in 0..n {
                    let o = &self.outs[i];
                    if o.t.protocol != "sacn" || o.t.universes.as_ref().map_or(false, |s| !s.contains(u)) { continue; }
                    let p = self.send_priority(o, show_pri);
                    match groups.iter_mut().find(|g| g.0 == p) { Some(g) => g.1.push(i), None => groups.push((p, vec![i])) }
                }
                groups.sort_by(|a, b| b.0.cmp(&a.0));
                let mut first = true;
                for (p, idxs) in groups {
                    let pkt = build_packet(&Data { cid: &self.cid, source_name: &source, priority: p, sequence: seq, universe: *u, data: &fr[u], terminated: false, sync_address: sync });
                    if first { if let Some(t) = &self.tap { t(&pkt); } first = false; }
                    let mut any = false;
                    for i in idxs {
                        any |= self.local || self.outs[i].sock.is_some();
                        self.send_on(i, &pkt, *u, &[*u], &mc);
                    }
                    if any { sent.entry(*u).or_default().push(Sent::Pri(p)); }
                }
                if off == 0 {
                    let mut arts = false;
                    for i in 0..n {
                        let o = &self.outs[i];
                        if o.t.protocol != "artnet" || o.sock.is_none() || o.t.universes.as_ref().map_or(false, |s| !s.contains(u)) { continue; }
                        self.send_art(i, *u, &fr[u]);
                        arts = true;
                    }
                    if arts { sent.entry(*u).or_default().push(Sent::Art); }
                    // USB DMX follows Art-Net: no priority on the wire, so a standby copy keeps its hands off the line.
                    for o in &self.outs {
                        if let Some(usb) = &o.usb { if o.t.universes.as_ref().map_or(false, |s| s.contains(u)) { usb.push(&fr[u]); } }
                    }
                }
            }
            if sync != 0 {
                let s = self.sync_seq.get(&sync).map_or(0, |s| s.wrapping_add(1));
                self.sync_seq.insert(sync, s);
                let pkt = build_sync_packet(&self.cid, s, sync);
                if let Some(t) = &self.tap { t(&pkt); }
                for i in 0..n {
                    let o = &self.outs[i];
                    if o.t.protocol != "sacn" || o.t.universes.as_ref().map_or(false, |set| !us.iter().any(|x| set.contains(x))) { continue; }
                    self.send_on(i, &pkt, sync, &us, &mc);
                }
            }
        }
        if !sent.is_empty() {
            self.last_send = Some(LastSend { at: now_ms(), universes: sent, offset: off });
        }
        let on_wire: BTreeSet<u16> = show.spaces.values().filter_map(|s| frames.get(&s.id)).flat_map(|fr| fr.keys().copied()).collect();
        self.send_discovery(&source, &on_wire);
    }

    /// Universe discovery, when it is due. It is not counted with the frames, and a send that fails is not an error of
    /// its own: the data sends on the same adapter already show one.
    fn send_discovery(&mut self, source: &str, universes: &BTreeSet<u16>) {
        if self.discovery_at.map_or(false, |t| t.elapsed() < DISCOVERY_INTERVAL) {
            return;
        }
        let route = if self.cfg.iface.is_none() && self.outs.iter().any(|o| o.t.protocol == "sacn" && o.t.ip.is_none()) { route_address() } else { None };
        let rows: Vec<(usize, Option<Ipv4Addr>, Option<&HashSet<u16>>)> = self.outs.iter().enumerate()
            .filter(|(_, o)| o.t.protocol == "sacn" && o.sock.is_some())
            .map(|(i, o)| (i, o.t.ip.or(self.cfg.iface).or(route), o.t.universes.as_ref()))
            .collect();
        let lists = discovery_lists(&rows, universes);
        if lists.is_empty() {
            return;
        }
        self.discovery_at = Some(Instant::now());
        if let Some(t) = &self.tap {
            let all: BTreeSet<u16> = lists.iter().flat_map(|l| l.1.iter().copied()).collect();
            for pkt in build_discovery_packets(&self.cid, source, &all) { t(&pkt); }
        }
        let to = SocketAddrV4::new(DISCOVERY_ADDRESS, self.port());
        for (idx, list) in lists {
            let Some(sock) = &self.outs[idx].sock else { continue };
            for pkt in build_discovery_packets(&self.cid, source, &list) {
                let _ = sock.send_to(&pkt, to);
            }
        }
    }

    fn terminate_one(&mut self, idx: usize, show: &Show, force: bool) {
        if self.outs[idx].t.protocol != "sacn" || (!force && (self.hold || self.killed)) { return; }
        let all: Vec<u16> = show.spaces.values().flat_map(|s| s.universes.keys().copied()).collect();
        let mc = self.unsent(&all);
        let source = self.source_name(show);
        for sp_ in show.spaces.values() {
            for (u, meta) in &sp_.universes {
                if self.outs[idx].t.universes.as_ref().map_or(false, |s| !s.contains(u)) { continue; }
                let seq = self.seq.get(u).map_or(0, |s| s.wrapping_add(1));
                let p = self.outs[idx].t.priority.unwrap_or(meta.priority);
                let pkt = build_packet(&Data { cid: &self.cid, source_name: &source, priority: p, sequence: seq, universe: *u, data: &[0u8; 512], terminated: true, sync_address: 0 });
                for _ in 0..3 {
                    self.send_on(idx, &pkt, *u, &[*u], &mc);
                }
            }
        }
    }

    /// Stream terminated (E1.31 option bit 6), three packets per universe, on every sACN target (KILL, and stop).
    pub fn terminate_all(&mut self, show: &Show) {
        // A USB widget keeps its last frame, so a stop that must drop the look blanks the line.
        for o in &self.outs { if let Some(u) = &o.usb { u.blackout(); } }
        for i in 0..self.outs.len() { self.terminate_one(i, show, true); }
    }

    /// KILL (`how`: "stop" or "terminate") or release (None). TERMINATE ends the streams once, also after a STOP.
    pub fn set_kill(&mut self, how: Option<&str>, show: &Show) {
        self.killed = how.is_some();
        let end = how == Some("terminate");
        if end && !self.terminated { self.terminate_all(show); }
        self.terminated = end;
    }

    /// Stream terminated, three times (E1.31 6.2.6), so a backup takes over at once. Not after a KILL.
    pub fn terminate(&mut self, show: &Show) {
        if self.killed {
            return;
        }
        self.terminate_all(show);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicast_specs() {
        let t = parse_unicast("10.0.0.5,10.0.0.6@3,10.0.0.7@4-6+9").unwrap().unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].universes, None);
        assert_eq!(t[1].universes, Some([3].into()));
        assert_eq!(t[2].universes, Some([4, 5, 6, 9].into()));
        assert!(parse_unicast("10.0.0").is_err());
        assert!(parse_unicast("10.0.0.1@0").is_err());
        assert!(parse_unicast("10.0.0.1@5-3").is_err());
        assert_eq!(parse_unicast("").unwrap(), None);
    }

    #[test]
    fn discovery_layout_and_pages() {
        use super::super::sacn_monitor::{parse_e131, Kind};
        let cid = [7u8; 16];
        let p = build_discovery_packets(&cid, "QLX A", &[300, 1, 2].into());
        assert_eq!(p.len(), 1);
        let b = &p[0];
        assert_eq!(b.len(), 126);
        assert_eq!(&b[16..22], &[0x70, 110, 0, 0, 0, 8]); // root flags+length, vector
        assert_eq!(&b[38..44], &[0x70, 88, 0, 0, 0, 2]); // framing
        assert_eq!(&b[108..112], &[0, 0, 0, 0]); // reserved
        assert_eq!(&b[112..120], &[0x70, 14, 0, 0, 0, 1, 0, 0]); // discovery layer, page 0 of 0
        assert_eq!(&b[120..], &[0, 1, 0, 2, 1, 44]); // ascending
        let Some(Kind::Discovery { source_name, page, last_page, universes }) = parse_e131(b).map(|p| p.kind) else { panic!("not discovery") };
        assert_eq!((source_name.as_str(), page, last_page, universes), ("QLX A", 0, 0, vec![1, 2, 300]));
        let many: BTreeSet<u16> = (1..=600).collect();
        let p = build_discovery_packets(&cid, "QLX", &many);
        assert_eq!(p.iter().map(|b| (b.len(), b[118], b[119])).collect::<Vec<_>>(), vec![(1144, 0, 1), (296, 1, 1)]);
        assert!(build_discovery_packets(&cid, "QLX", &BTreeSet::new()).is_empty());
    }

    #[test]
    fn discovery_lists_are_per_adapter() {
        let (nic1, nic2) = (Some(Ipv4Addr::new(10, 0, 0, 1)), Some(Ipv4Addr::new(10, 0, 1, 1)));
        let (a, b, none): (HashSet<u16>, HashSet<u16>, HashSet<u16>) = ([1].into(), [2, 3].into(), [99].into());
        let us: BTreeSet<u16> = [1, 2, 3].into();
        let lists = discovery_lists(&[(0, nic1, Some(&a)), (1, nic2, None), (2, nic1, Some(&b)), (3, Some(Ipv4Addr::LOCALHOST), Some(&none))], &us);
        assert_eq!(lists, vec![(0, [1, 2, 3].into()), (1, [1, 2, 3].into())]);
        assert_eq!(discovery_lists(&[(0, nic1, Some(&b))], &us), vec![(0, [2, 3].into())]);
    }

    #[test]
    fn discovery_every_ten_seconds() {
        use super::super::engine::LookEngine;
        use super::super::sacn_monitor::{parse_e131, Kind};
        use std::sync::{Arc, Mutex};
        let show = super::super::load_show_file(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test/fixtures/sample-show.qlx.json"))).unwrap().show;
        let eng = LookEngine::new(show);
        let frames = eng.frames();
        let want: BTreeSet<u16> = eng.show.spaces.values().flat_map(|s| s.universes.keys().copied()).collect();
        let seen: Arc<Mutex<Vec<Vec<u16>>>> = Arc::default();
        let mut out = SacnOut::new(SacnConfig { unicast: parse_unicast("127.0.0.1").unwrap(), iface: None, port: Some(9), art_port: Some(9) }).unwrap();
        let s = seen.clone();
        out.tap = Some(Arc::new(move |b: &[u8]| if let Some(Kind::Discovery { universes, .. }) = parse_e131(b).map(|p| p.kind) { s.lock().unwrap().push(universes) }));
        out.hold = true;
        out.tick(&eng.show, &frames);
        assert!(seen.lock().unwrap().is_empty(), "nothing while held");
        out.hold = false;
        out.tick(&eng.show, &frames);
        out.tick(&eng.show, &frames);
        assert_eq!(*seen.lock().unwrap(), vec![want.iter().copied().collect::<Vec<_>>()], "one in the interval");
        out.discovery_at = Instant::now().checked_sub(DISCOVERY_INTERVAL);
        out.tick(&eng.show, &frames);
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn stored_cid_is_kept_per_machine_and_node() {
        let dir = std::env::temp_dir().join(format!("qlx-cid-{}-{:?}", std::process::id(), random_cid()));
        let (a, e) = stored_cid(&dir, "A", "desk");
        assert_eq!(e, None);
        assert_eq!((a[6] >> 4, a[8] >> 6), (4, 2), "version 4 UUID");
        assert_eq!(stored_cid(&dir, "A", "desk"), (a, None), "same after a restart");
        let (b, _) = stored_cid(&dir, "B", "desk");
        assert_ne!(a, b);
        assert_eq!(stored_cid(&dir, "A", "desk").0, a);
        assert_ne!(stored_cid(&dir, "A", "other-desk").0, a, "a copied data folder gets its own ID");
        std::fs::write(dir.join(CID_FILE), "not json").unwrap();
        let (c, _) = stored_cid(&dir, "A", "desk");
        assert_eq!(stored_cid(&dir, "A", "desk").0, c);
        let _ = std::fs::remove_dir_all(&dir);
        // can't be saved: still a usable ID, and why
        let file = std::env::temp_dir().join(format!("qlx-cid-file-{}", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let (d, e) = stored_cid(&file, "A", "desk");
        assert!(d != [0u8; 16] && e.is_some());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn packet_layout() {
        let cid = [7u8; 16];
        let p = build_packet(&Data { cid: &cid, source_name: "QLX", priority: 250, sequence: 9, universe: 258, data: &[1, 2, 3], terminated: true, sync_address: 6 });
        assert_eq!(p.len(), 638);
        assert_eq!(&p[44..47], b"QLX");
        assert_eq!((p[108], p[111], p[112]), (200, 9, 0x40)); // priority clamps to 200
        assert_eq!(u16::from_be_bytes([p[109], p[110]]), 6);
        assert_eq!(u16::from_be_bytes([p[113], p[114]]), 258);
        assert_eq!(&p[126..129], &[1, 2, 3]);
        assert_eq!(multicast_address(258), Ipv4Addr::new(239, 255, 1, 2));
        assert_eq!(build_sync_packet(&cid, 3, 6).len(), 49);
    }

    #[test]
    fn multi_target_sender_art_net_priority_and_backup() {
        use super::super::engine::LookEngine;
        let show = super::super::load_show_file(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test/fixtures/sample-show.qlx.json"))).unwrap().show;
        let eng = LookEngine::new(show);
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let art = UdpSocket::bind("127.0.0.1:0").unwrap();
        for s in [&rx, &art] { s.set_read_timeout(Some(std::time::Duration::from_millis(500))).unwrap(); }
        let cfg = SacnConfig { unicast: parse_unicast("127.0.0.1").unwrap(), iface: None, port: Some(rx.local_addr().unwrap().port()), art_port: Some(art.local_addr().unwrap().port()) };
        let mut out = SacnOut::new(cfg).unwrap();
        out.set_targets(vec![
            SendTarget { id: "a".into(), ip: None, protocol: "sacn".into(), universes: None, priority: Some(77), dest: None, serial: None },
            SendTarget { id: "b".into(), ip: None, protocol: "artnet".into(), universes: Some([6].into()), priority: None, dest: Some(Ipv4Addr::LOCALHOST), serial: None },
        ]);
        let frames = eng.frames();
        out.tick(&eng.show, &frames);
        let mut buf = [0u8; 1024];
        let mut pris = vec![];
        while let Ok((n, _)) = rx.recv_from(&mut buf) { if n == 638 { pris.push(buf[108]); } }
        assert!(!pris.is_empty() && pris.iter().all(|p| *p == 77), "target priority overrides the show's: {pris:?}");
        let (n, _) = art.recv_from(&mut buf).unwrap();
        assert_eq!(n, 530);
        assert_eq!(&buf[..8], b"Art-Net\0");
        assert_eq!(u16::from_le_bytes([buf[8], buf[9]]), 0x5000);
        assert_eq!(buf[14], 5); // universe 6 -> port-address 5
        assert!(out.target_stats().iter().all(|(_, s)| s.packets > 0));
        // BACKUP: sACN 10 below, Art-Net held
        out.backup = true;
        while rx.recv_from(&mut buf).is_ok() {}
        out.tick(&eng.show, &frames);
        let (n, _) = rx.recv_from(&mut buf).unwrap();
        assert_eq!((n, buf[108]), (638, 67));
        assert_eq!(out.last_send.as_ref().unwrap().offset, 10);
        assert!(out.last_send.as_ref().unwrap().universes.values().flatten().all(|s| *s != Sent::Art));
    }
}
