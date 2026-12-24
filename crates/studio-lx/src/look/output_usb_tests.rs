//! USB DMX targets in OUTPUTS and in the sender (fake serial device), and Art-Net on the wire (loopback receiver).
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::engine::LookEngine;
use super::outputs::{edit_outputs, normalize, outputs_view, sender_targets, Adapter, ViewOpts};
use super::sacn::{build_art_dmx, SacnConfig, SacnOut, SendTarget};
use super::usbdmx::{self, build_pro_dmx, fake, Kind};

fn nic() -> Vec<Adapter> { vec![Adapter { name: "eth0".into(), ip: "10.0.0.5".into(), netmask: Some("255.255.255.0".into()) }] }

fn eng() -> LookEngine {
    let show = super::load_show_file(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test/fixtures/sample-show.qlx.json"))).unwrap().show;
    LookEngine::new(show)
}

#[test]
fn art_dmx_packet_fields() {
    let mut d = [0u8; 512];
    d[0] = 255;
    d[511] = 9;
    let p = build_art_dmx(1, &d, 7);
    assert_eq!(p.len(), 530);
    assert_eq!(&p[..8], b"Art-Net\0");
    assert_eq!(u16::from_le_bytes([p[8], p[9]]), 0x5000, "OpCode ArtDmx, little endian");
    assert_eq!(u16::from_be_bytes([p[10], p[11]]), 14, "protocol version, big endian");
    assert_eq!((p[12], p[13]), (7, 0), "sequence, physical");
    assert_eq!((p[14], p[15]), (0, 0), "universe 1 is port-address 0");
    assert_eq!(u16::from_be_bytes([p[16], p[17]]), 512);
    assert_eq!((p[18], p[529]), (255, 9));
    // Port-address is 15 bits: net in byte 15
    let p = build_art_dmx(300, &d, 1);
    assert_eq!((p[14], p[15]), (((299) & 0xff) as u8, 1));
    // A short universe is zero padded to 512
    assert_eq!(build_art_dmx(2, &[5, 6], 1)[18..22], [5, 6, 0, 0]);
}

#[test]
fn art_net_sequence_runs_one_to_255_and_data_matches_the_engine() {
    let e = eng();
    let art = UdpSocket::bind("127.0.0.1:0").unwrap();
    art.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let cfg = SacnConfig { unicast: None, iface: None, port: Some(1), art_port: Some(art.local_addr().unwrap().port()) };
    let mut out = SacnOut::new(cfg).unwrap();
    let frames = e.frames();
    let u = *frames.values().flat_map(|f| f.keys()).min().unwrap();
    out.set_targets(vec![SendTarget { id: "a".into(), ip: None, protocol: "artnet".into(), universes: Some([u].into()), priority: None, dest: Some(Ipv4Addr::LOCALHOST), serial: None }]);
    let mut seqs = vec![];
    let mut buf = [0u8; 1024];
    for _ in 0..3 {
        out.tick(&e.show, &frames);
        let (n, _) = art.recv_from(&mut buf).unwrap();
        assert_eq!(n, 530);
        assert_eq!(u16::from_le_bytes([buf[14], buf[15]]) , u - 1);
        let want = frames.values().find_map(|f| f.get(&u)).unwrap();
        assert_eq!(&buf[18..530], &want[..512]);
        seqs.push(buf[12]);
    }
    assert_eq!(seqs, vec![1, 2, 3]);
    // Only the universes in the list go out: another universe's packets never arrive.
    out.set_targets(vec![SendTarget { id: "a".into(), ip: None, protocol: "artnet".into(), universes: Some([u + 100].into()), priority: None, dest: Some(Ipv4Addr::LOCALHOST), serial: None }]);
    out.tick(&e.show, &frames);
    assert!(art.recv_from(&mut buf).is_err());
}

#[test]
fn usb_targets_in_the_outputs_list() {
    let base = normalize(&json!({ "targets": [] }));
    let (c, m) = edit_outputs(&base, &json!({ "add": { "name": "RACK 1", "protocol": "usb pro", "port": "COM7", "universes": "5" } }), &nic()).unwrap();
    assert_eq!(m, "ADDED RACK 1");
    let t = &c.targets[0];
    assert_eq!((t.protocol.as_str(), t.port.as_deref(), t.universes.clone()), ("usbpro", Some("COM7"), Some(vec![5])));
    // survives the file round trip
    assert_eq!(normalize(&c.json()).targets[0].port.as_deref(), Some("COM7"));
    let st = sender_targets(&c, &nic());
    assert_eq!((st.len(), st[0].serial.as_deref(), st[0].ip), (1, Some("COM7"), None));
    // one universe only
    assert_eq!(edit_outputs(&c, &json!({ "id": t.id, "set": { "universes": "5,6" } }), &nic()).unwrap_err(), "USB PRO IS ONE UNIVERSE");
    assert!(edit_outputs(&base, &json!({ "add": { "name": "X", "protocol": "usbpro", "universes": "1-3" } }), &nic()).is_err());
    // no universe yet: listed, but not sending
    let (c2, _) = edit_outputs(&base, &json!({ "add": { "name": "RACK 2", "protocol": "usbopen", "port": "COM8" } }), &nic()).unwrap();
    assert!(sender_targets(&c2, &nic()).is_empty());
    let v = outputs_view(&c2, &nic(), &ViewOpts { stats: &[], show_kind: "", held: false, artnet_held: false, ports: &[("COM8".into(), "USB 0403:6001".into())] });
    assert_eq!((v["targets"][0]["state"].as_str(), v["targets"][0]["stateText"].as_str(), v["targets"][0]["kind"].as_str()), (Some("nouniverse"), Some("NEEDS 1 UNIVERSE"), Some("serial")));
    assert_eq!(v["targets"][0]["bindText"], "COM8");
    assert_eq!(v["serialPorts"][0]["usedBy"], json!(["RACK 2"]));
    // two rows on one port
    let e = edit_outputs(&c, &json!({ "add": { "name": "RACK 3", "protocol": "usbopen", "port": "COM7", "universes": "6" } }), &nic()).unwrap_err();
    assert_eq!(e, "CONFLICT: RACK 1 AND RACK 3 BOTH USE COM7");
    // no RDM, no priority, no destination, no adapter on a USB row
    assert!(edit_outputs(&c, &json!({ "id": t.id, "set": { "rdm": true } }), &nic()).is_err());
    assert!(edit_outputs(&c, &json!({ "id": t.id, "set": { "priority": 50 } }), &nic()).is_err());
    assert!(edit_outputs(&c, &json!({ "id": t.id, "set": { "dest": "10.0.0.9" } }), &nic()).is_err());
    assert!(edit_outputs(&c, &json!({ "id": t.id, "remap": { "ipv4": "10.0.0.5" } }), &nic()).is_err());
    // switching to sACN drops the port
    let (c3, _) = edit_outputs(&c, &json!({ "id": t.id, "set": { "protocol": "sacn" } }), &nic()).unwrap();
    assert_eq!(c3.targets[0].port, None);
    // a port on a network row is refused
    assert_eq!(edit_outputs(&c3, &json!({ "id": t.id, "set": { "port": "COM7" } }), &nic()).unwrap_err(), "PORT IS FOR USB DMX");
    // mode OFF sends nothing
    let (off, _) = edit_outputs(&c, &json!({ "mode": "off" }), &nic()).unwrap();
    assert!(sender_targets(&off, &nic()).is_empty());
}

fn usb(id: &str, port: &str, proto: &str, u: u16) -> SendTarget {
    SendTarget { id: id.into(), ip: None, protocol: proto.into(), universes: Some([u].into()), priority: None, dest: None, serial: Some(port.into()) }
}

#[test]
fn a_port_is_closed_before_another_row_or_protocol_opens_it() {
    // A real serial port opens once: this one refuses a second open while the first link is alive.
    struct Link(Arc<Mutex<bool>>);
    impl usbdmx::SerialLink for Link {
        fn write_all(&mut self, _: &[u8]) -> std::io::Result<()> { Ok(()) }
        fn set_break(&mut self, _: bool) -> std::io::Result<()> { Ok(()) }
    }
    impl Drop for Link { fn drop(&mut self) { *self.0.lock().unwrap() = false; } }
    let busy = Arc::new(Mutex::new(false));
    let mut out = SacnOut::new(SacnConfig { unicast: None, iface: None, port: Some(1), art_port: Some(1) }).unwrap();
    out.usb_opener = Arc::new(move |name: &str, _| {
        let mut b = busy.lock().unwrap();
        if *b { return Err(format!("{name}: Device or resource busy")); }
        *b = true;
        Ok(Box::new(Link(busy.clone())) as Box<dyn usbdmx::SerialLink>)
    });
    for (id, proto) in [("u1", "usbpro"), ("u1", "usbopen"), ("u2", "usbopen")] {
        out.set_targets(vec![usb(id, "COM7", proto, 6)]);
        let (got, st) = out.target_stats().remove(0);
        assert!(got == id && st.ready, "{id} {proto}: {:?}", st.last_error);
    }
}

#[test]
fn closing_rdm_leaves_a_killed_or_standby_line_dark() {
    for (killed, backup) in [(true, false), (false, true)] {
        let e = eng();
        let frames = e.frames();
        let u = *frames.values().flat_map(|f| f.keys()).min().unwrap();
        let (log, fail) = (fake::Log::default(), Arc::new(Mutex::new(false)));
        let mut out = SacnOut::new(SacnConfig { unicast: None, iface: None, port: Some(1), art_port: Some(1) }).unwrap();
        out.usb_opener = fake::opener(&log, &fail, &[]);
        out.set_targets(vec![usb("u1", "COM7", "usbpro", u)]);
        out.killed = killed;
        out.backup = backup;
        out.tick(&e.show, &frames);
        let (kind, port, link) = out.rdm_take("u1").unwrap();
        let n = log.writes().len();
        out.rdm_give("u1", kind, &port, link);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(log.writes().len(), n, "killed {killed}, backup {backup}: nothing goes out");
    }
}

fn wait<F: Fn() -> bool>(f: F) -> bool {
    for _ in 0..300 { if f() { return true; } std::thread::sleep(Duration::from_millis(10)); }
    false
}

#[test]
fn sender_drives_a_usb_widget_and_blanks_it() {
    let e = eng();
    let frames = e.frames();
    let u = *frames.values().flat_map(|f| f.keys()).min().unwrap();
    let want = frames.values().find_map(|f| f.get(&u)).unwrap().clone();
    let (log, fail) = (fake::Log::default(), Arc::new(Mutex::new(false)));
    let mut out = SacnOut::new(SacnConfig { unicast: None, iface: None, port: Some(1), art_port: Some(1) }).unwrap();
    out.usb_opener = fake::opener(&log, &fail, &["COM99"]);
    let t = |id: &str, port: &str, proto: &str, uni: u16| SendTarget { id: id.into(), ip: None, protocol: proto.into(), universes: Some([uni].into()), priority: None, dest: None, serial: Some(port.into()) };
    out.set_targets(vec![t("u1", "COM7", "usbpro", u), t("u2", "COM99", "usbpro", u)]);
    let stats = out.target_stats();
    assert_eq!(stats.iter().map(|(id, s)| (id.as_str(), s.ready)).collect::<Vec<_>>(), vec![("u1", true), ("u2", false)]);
    assert!(stats[1].1.last_error.as_deref().unwrap().starts_with("COM99"), "the port's own error reaches the row");
    out.tick(&e.show, &frames);
    assert!(wait(|| !log.writes().is_empty()));
    assert_eq!(log.writes()[0], build_pro_dmx(&want));
    assert!(wait(|| out.target_stats()[0].1.packets == 1));
    // standby (BACKUP) hands the line off: nothing new is sent
    out.backup = true;
    out.backup_offset = 10;
    let mut changed = frames.clone();
    for f in changed.values_mut() { if let Some(d) = f.get_mut(&u) { d[0] = d[0].wrapping_add(1); } }
    out.tick(&e.show, &changed);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(log.writes().len(), 1);
    out.backup = false;
    out.tick(&e.show, &changed);
    assert!(wait(|| log.writes().len() == 2));
    // KILL > STREAM TERMINATED blanks the line
    out.terminate_all(&e.show);
    assert!(wait(|| log.writes().last().map_or(false, |w| *w == build_pro_dmx(&[0u8; 512]))));
    // removing the row blanks and closes the port
    out.set_targets(vec![]);
    assert_eq!(*log.writes().last().unwrap(), build_pro_dmx(&[0u8; 512]));
    let _ = Kind::Pro;
    let _ = usbdmx::KEEPALIVE;
}
