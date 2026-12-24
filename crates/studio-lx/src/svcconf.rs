//! The service settings file (deploy/lx-A.conf.example): KEY=value lines. systemd reads the same file as an
//! EnvironmentFile on Linux; on Windows the service reads it with `--conf=<file>` at every start, so an edit needs only
//! a restart.
//!
//!   LX_SHOW=C:\ProgramData\QLX\data\show.qlx.json -> --show=...
//!   LX_NODE=A                                     -> --node=A
//!   LX_PEER=http://10.0.0.12:8080                 -> --peer=...   (left out when empty: the copy runs alone)
//!   QLX_PAIR_KEY=...                              -> the QLX_PAIR_KEY environment variable (kept off the command line)
//!   LX_EXTRA=--iface=10.0.0.11                    -> passed as is, split on spaces
use std::collections::HashMap;

pub struct ConfArgs {
    /// Options to put before the command line's own.
    pub args: Vec<String>,
    pub pair_key: Option<String>,
}

/// Reads KEY=value lines. Blank lines and lines starting with # are skipped; one pair of surrounding quotes is removed.
pub fn parse(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        let v = if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) { &v[1..v.len() - 1] } else { v };
        m.insert(k.trim().to_string(), v.to_string());
    }
    m
}

pub fn to_args(conf: &HashMap<String, String>) -> ConfArgs {
    let get = |k: &str| conf.get(k).map(|s| s.trim()).filter(|s| !s.is_empty()).map(String::from);
    let mut args = vec![];
    if let Some(s) = get("LX_SHOW") { args.push(format!("--show={s}")); }
    if let Some(n) = get("LX_NODE") { args.push(format!("--node={n}")); }
    if let Some(p) = get("LX_PEER") { args.push(format!("--peer={p}")); }
    if let Some(x) = get("LX_EXTRA") { args.extend(x.split_whitespace().map(String::from)); }
    ConfArgs { args, pair_key: get("QLX_PAIR_KEY") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn example_files_parse() {
        for (f, node, peer) in [("lx-A.conf.example", "A", "http://10.0.0.12:8080"), ("lx-B.conf.example", "B", "http://10.0.0.11:8080")] {
            let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy").join(f);
            let c = parse(&std::fs::read_to_string(&p).unwrap());
            let a = to_args(&c);
            assert!(a.args.iter().any(|x| x.starts_with("--show=")), "{:?}", a.args);
            assert!(a.args.contains(&format!("--node={node}")));
            assert!(a.args.contains(&format!("--peer={peer}")));
            assert!(a.args.iter().any(|x| x.starts_with("--iface=")));
            assert_eq!(a.pair_key, None);
        }
    }

    /// systemd's sandbox must leave open what the server needs: netlink lists the network cards (without it a copy started
    /// with --iface sends nothing), /dev/tty* is USB DMX.
    #[test]
    fn the_systemd_unit_allows_network_cards_and_serial_ports() {
        let unit = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/linux/qlx.service")).unwrap();
        let families = unit.lines().find_map(|l| l.strip_prefix("RestrictAddressFamilies=")).expect("RestrictAddressFamilies");
        for f in ["AF_INET", "AF_INET6", "AF_UNIX", "AF_NETLINK"] { assert!(families.split_whitespace().any(|x| x == f), "{f}"); }
        assert!(!unit.lines().any(|l| l.trim() == "PrivateDevices=yes"));
    }

    #[test]
    fn quotes_empty_peer_and_key() {
        let c = parse("# note\nLX_SHOW=\"/d/show.qlx.json\"\nLX_NODE=b\nLX_PEER=\nQLX_PAIR_KEY='s3cret-s3cret-s3cret'\nnot a pair\n");
        let a = to_args(&c);
        assert_eq!(a.args, vec!["--show=/d/show.qlx.json".to_string(), "--node=b".into()]);
        assert_eq!(a.pair_key.as_deref(), Some("s3cret-s3cret-s3cret"));
    }
}
