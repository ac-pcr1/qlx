//! gdtf-bench one <file>   : report from QLX importer and from rigger for one GDTF file
//! gdtf-bench all <files>  : one child process per file (crash = exit status), 20 s limit
use rigger::gdtf::{dmx::DmxOffset, Gdtf};
use std::{collections::BTreeSet, fs, panic, process::{Command, Stdio}, time::{Duration, Instant}};

fn qlx(bytes: &[u8]) {
    let z = match studio_lx::look::zipxml::unzip(bytes) { Ok(z) => z, Err(e) => return println!("QLX  error: {e}") };
    let Some(e) = z.entry("description.xml") else { return println!("QLX  error: no description.xml") };
    let xml = match z.read(e) { Ok(b) => String::from_utf8_lossy(&b).into_owned(), Err(e) => return println!("QLX  error: {e}") };
    match studio_lx::look::import::gdtf_profile(&xml) {
        Err(e) => println!("QLX  error: {e}"),
        Ok(g) => {
            println!("QLX  ok: {} modes", g.profile["modes"].as_object().map_or(0, |m| m.len()));
            for (k, m) in g.profile["modes"].as_object().unwrap() {
                let slots = m["slots"].as_array().unwrap();
                let fixed = slots.iter().filter(|s| s.get("fixed").is_some()).count();
                let mapped: Vec<_> = slots.iter().filter(|s| s.get("fixed").is_none()).map(|s| s["param"].as_str().unwrap().to_string()).collect();
                println!("QLX  mode {k}: footprint {} slots {} mapped {} fixed {} [{}]", m["footprint"], slots.len(), mapped.len(), fixed, mapped.join(","));
            }
            for n in g.notes { println!("QLX  note: {n}"); }
        }
    }
}

fn rig(bytes: &[u8]) {
    panic::set_hook(Box::new(|i| println!("RIG  PANIC: {}", i.to_string().replace('\n', " | "))));
    let r = panic::catch_unwind(|| Gdtf::from_archive_bytes(bytes));
    let Ok(g) = r else { return };
    println!("RIG  ok: {} / {} modes {} emitters {} gamuts {} filters {}", g.manufacturer(), g.name(), g.dmx_modes().len(), g.emitters().len(), g.gamuts().len(), g.filters().len());
    for e in g.emitters() {
        let pts: usize = e.measurements().iter().map(|m| m.points().len()).sum();
        println!("RIG  emitter {} color {:?} measurements {} spectral points {}", e.name().as_str(), e.color(), e.measurements().len(), pts);
    }
    for m in g.dmx_modes() {
        let mut breaks = BTreeSet::new(); let mut virt = 0; let mut phys = 0; let mut fine = 0;
        let mut geoms = BTreeSet::new();
        for c in m.dmx_channels() {
            breaks.insert(format!("{:?}", c.dmx_break()));
            geoms.insert(c.geometry_name().as_str().to_string());
            match c.offset() { DmxOffset::Virtual => virt += 1, DmxOffset::Physical(o) => { phys += 1; if o.len() > 1 { fine += 1; } } }
        }
        println!("RIG  mode {}: footprint {} channels {} (physical {} virtual {} multi-byte {}) breaks {:?} geometries {} relations {}",
            m.name().as_str(), m.dmx_footprint(), m.dmx_channels().len(), phys, virt, fine, breaks, geoms.len(), m.relations().len());
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(|s| s.as_str()) {
        Some("one") => { let b = fs::read(&a[1]).unwrap(); println!("== {} ({} bytes)", a[1], b.len()); qlx(&b); rig(&b); }
        Some("all") => for f in &a[1..] {
            let t = Instant::now();
            let mut c = Command::new(std::env::current_exe().unwrap()).args(["one", f]).stdout(Stdio::inherit()).stderr(Stdio::null()).spawn().unwrap();
            let st = loop {
                if let Some(s) = c.try_wait().unwrap() { break format!("exit {:?}", s.code()) }
                if t.elapsed() > Duration::from_secs(20) { let _ = c.kill(); break "TIMEOUT".into() }
                std::thread::sleep(Duration::from_millis(20));
            };
            println!("== status {st} {} ms\n", t.elapsed().as_millis());
        },
        _ => eprintln!("usage: gdtf-bench one <file> | all <files...>"),
    }
}
