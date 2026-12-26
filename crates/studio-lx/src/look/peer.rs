//! Redundancy: two copies of the controller back each other up. Port of `src/peer.js` (`PeerNode`) and the runtime
//! half of `src/look/pair.js` (`LookPair`).
//!
//! Roles: `syncing` (just started: sends nothing until it has the peer's state, or knows the peer is gone), `leader`
//! (runs every command, sends at the show's priority), `follower` (copies the leader's state every poll, sends the
//! same levels at a lower priority). Both copies receive every RossTalk line and closure; the leader runs it, the
//! follower holds it as pending until the leader's next answer shows the same input was run, else forwards it, and on
//! takeover runs anything still pending. Commands sent to the follower are passed to the leader. A copy that starts
//! never leads while the peer is leading. When both start together the newer state of the same show leads, else the lower rank. If both end up leading, the higher term wins, then the lower rank (A). The
//! follower takes over when the leader has not answered for `failoverMs`. Nothing hands the lead back automatically.
//!
//! Locks: the engine's `exec` hook runs with the engine locked, so it only touches `Queues`, `Pub` and atomics
//! (leaf locks). The node core is locked by the poll threads and the peer routes, and calls into the engine.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::pair::link_error;

pub const ROLE_SYNCING: u8 = 0;
pub const ROLE_LEADER: u8 = 1;
pub const ROLE_FOLLOWER: u8 = 2;
pub fn role_name(r: u8) -> &'static str { match r { ROLE_LEADER => "leader", ROLE_FOLLOWER => "follower", _ => "syncing" } }

/// What a copy needs from the server around it.
pub trait Env: Send + Sync {
    fn now(&self) -> f64;
    fn log(&self, typ: &str, data: Value);
    fn looks_tag(&self) -> String;
    fn export_state(&self, with_looks: bool) -> Value;
    fn import_state(&self, snap: &Value);
    /// Run a command envelope `{cmd, input, by, setup}` here, with no forwarding.
    fn exec(&self, env: &Value) -> Value;
    fn on_role(&self, role: &str, prev: Option<&str>, reason: &str);
    fn on_self(&self);
    /// How new this copy's state is: the engine's change counter, kept in the state file and copied with the state.
    fn state_seq(&self) -> i64 { 0 }
    /// The show's name. The counters of two different shows say nothing about which is newer.
    fn show_name(&self) -> String { String::new() }
    /// The second heartbeat: is the other copy (`peer_node`, a letter) seen on the lighting network, sending
    /// sACN at the leader's priority? Lets a copy that lost the control link tell "peer dead" from "link down".
    fn wire_peer_leading(&self, _peer_node: &str) -> bool { false }
}

/// The calls to the other copy.
pub trait Link: Send + Sync {
    fn sync(&self, body: &Value) -> Result<Value, String>;
    fn apply(&self, body: &Value) -> Result<Value, String>;
    fn promote(&self, body: &Value) -> Result<Value, String>;
    fn post(&self, path: &str, body: &Value, ms: u64) -> Result<Value, String>;
}

#[derive(Clone)]
pub struct Settings { pub poll_ms: f64, pub failover_ms: f64, pub startup_grace_ms: f64, pub forward_after_ms: f64, pub replay_max_age_ms: f64, pub dedupe_ms: f64, pub match_window_ms: f64, pub recent_keep_ms: f64 }
impl Settings {
    pub fn new(poll_ms: f64, failover_ms: f64) -> Self {
        Settings { poll_ms, failover_ms, startup_grace_ms: 3000.0, forward_after_ms: 800.0, replay_max_age_ms: 3000.0, dedupe_ms: 2000.0, match_window_ms: 1500.0, recent_keep_ms: 5000.0 }
    }
}

#[derive(Clone, Default)]
pub struct Peer { pub node: Option<String>, pub rank: Option<i64>, pub role: Option<String>, pub term: Option<i64>, pub ok: bool, pub last_ok: Option<f64>, pub rtt_ms: Option<i64>, pub error: Option<String> }

#[derive(Clone)]
struct Pending { id: u64, key: Option<String>, env: Value, at: f64, forwarding: bool }
struct Recent { seq: u64, key: String, at: f64, claimed: bool }

#[derive(Default)]
pub struct Queues {
    pending: Vec<Pending>,
    recent: Vec<Recent>,
    seq: u64,
    pid: u64,
    matched: HashSet<u64>,
    to_report: Vec<u64>,
    /// Non-broadcast commands waiting to go to the leader, and when each came in.
    outbox: Vec<(Value, f64)>,
    /// Leader: the `once` ids of commands the other copy sent, so one it sends again after a lost answer runs once.
    ran: std::collections::VecDeque<String>,
}

/// What the engine hook and the readers see, with no core lock.
#[derive(Default)]
pub struct Pub {
    pub status: Mutex<Value>,
    pub leader_letter: Mutex<Option<String>>,
}

pub fn input_key(env: &Value) -> String {
    env.get("key").and_then(|k| k.as_str()).map(String::from).unwrap_or_else(|| format!("{}|{}", env["cmd"]["op"].as_str().unwrap_or(""), env["cmd"]))
}

struct Core {
    node: String,
    rank: i64,
    station: String,
    instance: String,
    s: Settings,
    term: i64,
    /// Times in `PairRun::mono` milliseconds, so a wall-clock step (NTP) is not mistaken for a silent leader.
    started_at: f64,
    last_peer_ok: Option<f64>,
    last_eval: f64,
    /// The peer's last call to this copy as leader. A one-way link (a firewall on the peer) still proves it is alive.
    heard_leading: Option<f64>,
    peer: Peer,
    polling: bool,
    /// Counts role changes: an answer to a call made before the last one says nothing about now.
    role_gen: u64,
    takeovers: u64,
    self_seen: bool,
    forward_due: bool,
    start_as_leader: bool,
    role_init: bool,
    /// The control link is silent but the peer is still on the wire: we hold off taking over.
    wire_hold: bool,
}

pub struct PairRun {
    core: Mutex<Core>,
    q: Arc<Mutex<Queues>>,
    pub public: Arc<Pub>,
    role: Arc<AtomicU8>,
    env: Arc<dyn Env>,
    link: Arc<dyn Link>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    born: std::time::Instant,
    pub cfg: Value,
    pub copy_error: Mutex<Option<String>>,
}

fn rank_of(node: &str) -> i64 { node.bytes().next().map_or(1, |b| b as i64 - 64) }

impl PairRun {
    pub fn start(cfg: Value, instance: String, start_as_leader: bool, env: Arc<dyn Env>, link: Arc<dyn Link>) -> Arc<PairRun> {
        let node = cfg["node"].as_str().unwrap_or("A").to_uppercase();
        let s = Settings::new(cfg["pollMs"].as_f64().unwrap_or(200.0), cfg["failoverMs"].as_f64().unwrap_or(1500.0));
        let p = Arc::new(PairRun {
            core: Mutex::new(Core { rank: rank_of(&node), node, station: "qlx".into(), instance, s, term: 0, started_at: 0.0, last_peer_ok: None, last_eval: 0.0, heard_leading: None, peer: Peer::default(),
                polling: false, role_gen: 0, takeovers: 0, self_seen: false, forward_due: false, start_as_leader, role_init: false, wire_hold: false }),
            q: Arc::new(Mutex::new(Queues::default())), public: Arc::new(Pub::default()),
            role: Arc::new(AtomicU8::new(ROLE_SYNCING)), env, link, stop: Arc::new(Default::default()), born: std::time::Instant::now(), cfg, copy_error: Mutex::new(None),
        });
        {
            let mut c = p.core.lock().unwrap();
            if c.start_as_leader { c.term = c.term.max(1); p.set_role(&mut c, ROLE_LEADER, "paired while running", false); }
            else { p.set_role(&mut c, ROLE_SYNCING, "starting", false); }
            p.publish(&c);
        }
        for kind in 0..3 {
            let me = Arc::clone(&p);
            std::thread::spawn(move || me.thread(kind));
        }
        p
    }

    fn mono(&self) -> f64 { self.born.elapsed().as_secs_f64() * 1000.0 }
    pub fn close(&self) { self.stop.store(true, Ordering::SeqCst); }
    pub fn role(&self) -> u8 { self.role.load(Ordering::SeqCst) }
    pub fn leading(&self) -> bool { self.role() == ROLE_LEADER }
    pub fn role_handle(&self) -> Arc<AtomicU8> { Arc::clone(&self.role) }
    pub fn queues(&self) -> Arc<Mutex<Queues>> { Arc::clone(&self.q) }
    pub fn leader_letter(&self) -> Option<String> { self.public.leader_letter.lock().unwrap().clone() }
    pub fn status(&self) -> Value { self.public.status.lock().unwrap().clone() }
    /// A call to the other copy (HAND OVER pressed on the follower, KILL).
    pub fn post_peer(&self, path: &str, body: &Value, ms: u64) -> Result<Value, String> { self.link.post(path, body, ms) }

    fn thread(self: Arc<Self>, kind: u8) {
        while !self.stop.load(Ordering::SeqCst) {
            match kind {
                // The guard must drop before the sleep, or the pair stays locked against the other copy's calls.
                0 => { self.poll(); let ms = self.core.lock().unwrap().s.poll_ms as u64; std::thread::sleep(Duration::from_millis(ms)); }
                1 => { self.evaluate(); std::thread::sleep(Duration::from_millis(100)); }
                _ => { self.pump_outbox(); std::thread::sleep(Duration::from_millis(25)); }
            }
        }
    }

    fn set_role(&self, c: &mut Core, role: u8, reason: &str, log: bool) {
        let prev = self.role.swap(role, Ordering::SeqCst);
        let had_prev = c.role_init;
        c.role_init = true;
        c.role_gen += 1;
        let (pn, nn) = (role_name(prev), role_name(role));
        if log && prev != role {
            self.env.log(if role == ROLE_LEADER { "takeover" } else { "role" }, json!({ "node": c.node, "term": c.term, "from": pn, "to": nn, "reason": reason }));
        }
        if role == ROLE_LEADER && had_prev && prev != ROLE_LEADER { c.takeovers += 1; }
        self.publish(c);
        self.env.on_role(nn, if had_prev { Some(pn) } else { None }, reason);
    }

    fn publish(&self, c: &Core) {
        let role = self.role();
        let now = self.mono();
        let leader = if role == ROLE_LEADER { Some(c.node.clone()) } else if c.peer.role.as_deref() == Some("leader") { c.peer.node.clone() } else { None };
        *self.public.leader_letter.lock().unwrap() = leader.clone();
        let pending = self.q.lock().unwrap().pending.len();
        let peer = json!({ "node": c.peer.node, "role": c.peer.role, "term": c.peer.term, "ok": c.peer.ok,
            "lastOkMsAgo": c.peer.last_ok.map(|t| (now - t) as i64), "rttMs": c.peer.rtt_ms, "error": c.peer.error.as_deref().and_then(link_error) });
        let mut st = json!({
            "paired": true, "node": c.node, "role": role_name(role), "term": c.term, "takeovers": c.takeovers, "pending": pending,
            "peerUrl": self.cfg["peer"], "failoverMs": self.cfg["failoverMs"], "pollMs": self.cfg["pollMs"], "priorityOffset": self.cfg["priorityOffset"],
            "leader": leader, "wireHold": c.wire_hold, "copyError": *self.copy_error.lock().unwrap(), "peer": peer,
        });
        if c.peer.node.is_none() && c.peer.error.is_none() && !c.peer.ok { st["peer"] = json!({ "node": null, "role": null, "term": null, "ok": false, "lastOkMsAgo": null, "rttMs": null, "error": null }); }
        *self.public.status.lock().unwrap() = st;
    }

    // ---------- the poll ----------
    fn poll(&self) {
        let (body, t0, gen) = {
            let mut c = self.core.lock().unwrap();
            if c.polling { return; }
            c.polling = true;
            let report: Vec<u64> = std::mem::take(&mut self.q.lock().unwrap().to_report);
            (json!({ "station": c.station, "node": c.node, "rank": c.rank, "term": c.term, "role": role_name(self.role()), "looksTag": self.env.looks_tag(), "matched": report, "instance": c.instance }),
             self.mono(), c.role_gen)
        };
        let reported: Vec<u64> = body["matched"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64()).collect()).unwrap_or_default();
        let r = self.link.sync(&body);
        let mut c = self.core.lock().unwrap();
        c.polling = false;
        if self.stop.load(Ordering::SeqCst) { return; }
        match r {
            Ok(_) if c.role_gen != gen => { c.last_peer_ok = Some(self.mono()); }
            Ok(resp) => { let rtt = (self.mono() - t0) as i64; self.on_answer(&mut c, &resp, rtt); }
            Err(e) => { c.peer.ok = false; c.peer.error = Some(e); let mut q = self.q.lock().unwrap(); let mut back = reported; back.append(&mut q.to_report); q.to_report = back; }
        }
        self.evaluate_locked(&mut c);
        self.publish(&c);
    }

    fn on_answer(&self, c: &mut Core, resp: &Value, rtt: i64) {
        let now = self.mono();
        if resp.get("station").and_then(|s| s.as_str()).map_or(false, |s| s != c.station) {
            c.peer.ok = false;
            c.peer.error = Some(format!("The other copy runs the {} station file, not {}. Check --peer.", resp["station"].as_str().unwrap_or(""), c.station));
            return;
        }
        let rnode = resp.get("node").and_then(|v| v.as_str()).map(String::from);
        let rrank = resp.get("rank").and_then(|v| v.as_i64());
        if resp.get("instance").and_then(|v| v.as_str()) == Some(c.instance.as_str()) {
            c.peer = Peer { node: rnode, rank: rrank, role: None, term: None, ok: false, last_ok: c.peer.last_ok, rtt_ms: Some(rtt), error: Some("The peer address is this copy. Point --peer at the other machine.".into()) };
            if !c.self_seen { c.self_seen = true; self.env.on_self(); }
            return;
        }
        let rrole = resp.get("role").and_then(|v| v.as_str()).map(String::from);
        let rterm = resp.get("term").and_then(|v| v.as_i64());
        if rrank == Some(c.rank) {
            c.peer = Peer { node: rnode, rank: rrank, role: rrole, term: rterm, ok: false, last_ok: c.peer.last_ok, rtt_ms: Some(rtt), error: Some(format!("Both copies are set as node {}; give them different --node letters.", c.node)) };
            return;
        }
        c.peer = Peer { node: rnode.clone(), rank: rrank, role: rrole.clone(), term: rterm, ok: true, last_ok: Some(now), rtt_ms: Some(rtt), error: None };
        c.last_peer_ok = Some(now);
        c.wire_hold = false;
        let role = self.role();
        let peer_rank = rrank.unwrap_or(0);
        let pn = rnode.unwrap_or_default();
        match role {
            ROLE_LEADER => { if rrole.as_deref() == Some("leader") { self.resolve_two_leaders(c, resp); } }
            ROLE_SYNCING => {
                if rrole.as_deref() == Some("leader") { self.follow(c, resp); self.set_role(c, ROLE_FOLLOWER, &format!("copied state from leader {pn}"), true); }
                else if rrole.as_deref() == Some("syncing") {
                    // Both starting: the newer state leads (one copy may have been off for days), the lower letter on a tie.
                    let mine = self.env.state_seq();
                    let same = resp.get("show").and_then(|s| s.as_str()).map_or(true, |n| n == self.env.show_name());
                    let theirs = resp.get("stateSeq").and_then(|s| s.as_i64()).filter(|_| same).unwrap_or(mine);
                    if mine > theirs || (mine == theirs && c.rank < peer_rank) { self.lead(c, &format!("both copies starting; {} leads", c.node)); }
                }
            }
            _ => {
                if rrole.as_deref() == Some("leader") {
                    self.follow(c, resp);
                    self.reconcile(resp.get("recent").and_then(|r| r.as_array()).cloned().unwrap_or_default(), self.env.now(), c);
                    c.forward_due = true;
                } else if rrole.as_deref() == Some("syncing") { self.lead(c, &format!("leader {pn} restarted and is syncing")); }
                else if rrole.as_deref() == Some("follower") && c.rank < peer_rank { self.lead(c, "both copies following"); }
            }
        }
    }

    fn evaluate(&self) {
        let mut c = self.core.lock().unwrap();
        self.evaluate_locked(&mut c);
    }

    fn evaluate_locked(&self, c: &mut Core) {
        let now = self.mono();
        // This runs every 100 ms. A longer gap is this copy standing still (a slow show copy, a busy or paused machine),
        // not the leader: it doesn't count as the leader's silence.
        let gap = now - c.last_eval;
        c.last_eval = now;
        if gap > c.s.failover_ms / 2.0 {
            for t in [&mut c.last_peer_ok, &mut c.heard_leading].into_iter().flatten() { *t = (*t + gap).min(now); }
        }
        // Half the time, so a leader that dies right after a call is still replaced on time.
        let leader_calls = c.heard_leading.map_or(false, |t| now - t < c.s.failover_ms / 2.0);
        match self.role() {
            ROLE_SYNCING => {
                let quiet = c.last_peer_ok.map_or(true, |t| now - t >= c.s.failover_ms);
                if now - c.started_at >= c.s.startup_grace_ms && quiet && !leader_calls {
                    if self.wire_alive(c) { return; }
                    c.wire_hold = false;
                    self.lead(c, "peer not answering at startup");
                } else if !quiet { c.wire_hold = false; }
            }
            ROLE_FOLLOWER => {
                if !leader_calls && c.last_peer_ok.map_or(true, |t| now - t >= c.s.failover_ms) {
                    if self.wire_alive(c) { return; }
                    c.wire_hold = false;
                    let ago = c.last_peer_ok.map_or("?".to_string(), |t| ((now - t) as i64).to_string());
                    let r = format!("leader {} not answering for {} ms", c.peer.node.clone().unwrap_or_default(), ago).replace("  ", " ");
                    self.lead(c, &r);
                }
            }
            _ => {
                // Both copies lead because the control link broke while both still reach the fixtures: the higher
                // letter yields when it sees the other leading on the wire. The lower letter never yields.
                let silent = c.last_peer_ok.map_or(true, |t| now - t >= c.s.failover_ms);
                let peer_rank = c.peer.rank.unwrap_or(if c.rank == 1 { 2 } else { 1 });
                if silent && c.rank > peer_rank && now - c.started_at >= c.s.startup_grace_ms && self.wire_alive(c) {
                    let pn = c.peer.node.clone().unwrap_or_default();
                    self.set_role(c, ROLE_FOLLOWER, &format!("{pn} is leading on the wire and the link is down; {} yields", c.node), true);
                }
            }
        }
    }

    /// Link silent: is the peer still sending at leader priority on the wire? Then it is alive and we do not lead
    /// (two leaders would both send at the show priority). Costs nothing when the monitor is off (always false).
    fn wire_alive(&self, c: &mut Core) -> bool {
        let peer = match c.peer.node.clone() { Some(n) => n, None => (if c.node == "A" { "B" } else { "A" }).to_string() };
        let alive = self.env.wire_peer_leading(&peer);
        if alive != c.wire_hold {
            c.wire_hold = alive;
            self.env.log(if alive { "wire" } else { "role" }, json!({ "node": c.node, "reason": if alive { format!("link to {peer} is down but {peer} is sending sACN; not taking over") } else { format!("{peer} no longer on the wire") } }));
            self.publish(c);
        }
        alive
    }

    fn follow(&self, c: &mut Core, resp: &Value) {
        if let Some(t) = resp.get("term").and_then(|t| t.as_i64()) { if t > c.term { c.term = t; } }
        if let Some(snap) = resp.get("snapshot").filter(|s| s.is_object()) { self.env.import_state(snap); }
    }

    fn lead(&self, c: &mut Core, reason: &str) {
        c.term = c.term.max(c.peer.term.unwrap_or(0)) + 1;
        self.set_role(c, ROLE_LEADER, reason, true);
        self.replay_pending(c);
    }

    fn replay_pending(&self, c: &mut Core) {
        let now = self.env.now();
        let list: Vec<Pending> = std::mem::take(&mut self.q.lock().unwrap().pending);
        for p in list {
            let age = now - p.at;
            let what = p.key.clone().unwrap_or_else(|| p.env["cmd"]["op"].as_str().unwrap_or("").to_string());
            if age > c.s.replay_max_age_ms { self.env.log("dropped", json!({ "input": what, "ageMs": age as i64, "reason": "too old to run after takeover" })); continue; }
            self.exec_local(&p.env);
            self.env.log("replay", json!({ "input": what, "ageMs": age as i64 }));
        }
    }

    fn exec_local(&self, env: &Value) -> Value {
        let r = self.env.exec(env);
        if env.get("broadcast") == Some(&json!(true)) {
            let now = self.env.now();
            let mut q = self.q.lock().unwrap();
            q.seq += 1;
            let seq = q.seq;
            q.recent.push(Recent { seq, key: input_key(env), at: now, claimed: false });
            let keep = self.core_keep();
            q.recent.retain(|r| now - r.at <= keep);
        }
        r
    }
    fn core_keep(&self) -> f64 { 5000.0 }

    fn resolve_two_leaders(&self, c: &mut Core, other: &Value) {
        let (ot, orank) = (other.get("term").and_then(|t| t.as_i64()).unwrap_or(0), other.get("rank").and_then(|t| t.as_i64()).unwrap_or(0));
        let i_win = c.term > ot || (c.term == ot && c.rank < orank);
        if !i_win {
            let on = other.get("node").and_then(|n| n.as_str()).unwrap_or("").to_string();
            self.set_role(c, ROLE_SYNCING, &format!("{on} is also leading (term {ot} vs {}); {on} keeps the lead", c.term), true);
        }
    }

    fn reconcile(&self, recent: Vec<Value>, now: f64, c: &Core) {
        let mut q = self.q.lock().unwrap();
        for r in recent {
            let seq = r["seq"].as_u64().unwrap_or(0);
            if q.matched.contains(&seq) { continue; }
            let at = now - r["ageMs"].as_f64().unwrap_or(0.0);
            let key = r["key"].as_str().unwrap_or("");
            let w = c.s.match_window_ms;
            if let Some(i) = q.pending.iter().position(|p| p.key.as_deref() == Some(key) && at >= p.at - w && at <= p.at + w) {
                q.pending.remove(i);
                q.matched.insert(seq);
                q.to_report.push(seq);
            }
        }
        if q.matched.len() > 500 { let keep: Vec<u64> = { let mut v: Vec<u64> = q.matched.iter().copied().collect(); v.sort(); v.split_off(v.len() - 200) }; q.matched = keep.into_iter().collect(); }
    }

    /// Follower: forward what the leader did not run, and anything queued for it.
    fn pump_outbox(&self) {
        // non-broadcast commands for the leader
        let out: Vec<(Value, f64)> = std::mem::take(&mut self.q.lock().unwrap().outbox);
        let (node, station) = { let c = self.core.lock().unwrap(); (c.node.clone(), c.station.clone()) };
        for (env, at) in out {
            let ok = match self.link.apply(&json!({ "station": station, "from": node, "cmd": env })) { Ok(r) => r.get("notLeader") != Some(&json!(true)), Err(_) => false };
            if !ok {
                {
                    let mut q = self.q.lock().unwrap();
                    q.pid += 1;
                    let id = q.pid;
                    q.pending.push(Pending { id, key: None, env, at, forwarding: false });
                }
                // This copy took over while the call was out: run it now, or it would sit here until the next handover.
                if self.role() == ROLE_LEADER { let mut c = self.core.lock().unwrap(); self.replay_pending(&mut c); }
            }
        }
        // pending after the leader's answer
        let due: Vec<Pending> = {
            let mut c = self.core.lock().unwrap();
            if !c.forward_due || self.role() != ROLE_FOLLOWER { return; }
            c.forward_due = false;
            let now = self.env.now();
            let fa = c.s.forward_after_ms;
            let mut q = self.q.lock().unwrap();
            // Too old to run after a takeover is too old to run on the leader: a link back after minutes brings no old looks.
            let max = c.s.replay_max_age_ms;
            let (old, live): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut q.pending).into_iter().partition(|p| !p.forwarding && now - p.at > max);
            q.pending = live;
            let mut v = vec![];
            for p in q.pending.iter_mut() {
                if p.forwarding || (p.key.is_some() && now - p.at < fa) { if p.key.is_some() && !p.forwarding { c.forward_due = true; } continue; }
                p.forwarding = true;
                v.push(p.clone());
            }
            drop(q);
            for p in old {
                let what = p.key.clone().unwrap_or_else(|| p.env["cmd"]["op"].as_str().unwrap_or("").to_string());
                self.env.log("dropped", json!({ "input": what, "ageMs": (now - p.at) as i64, "reason": format!("{what}: too old to forward") }));
            }
            v
        };
        for p in due {
            let now = self.env.now();
            let r = self.link.apply(&json!({ "station": station, "from": node, "cmd": p.env, "dedupeKey": p.key, "ageMs": (now - p.at) as i64 }));
            let mut q = self.q.lock().unwrap();
            match r {
                Ok(v) if v.get("notLeader") == Some(&json!(true)) => { if let Some(x) = q.pending.iter_mut().find(|x| x.id == p.id) { x.forwarding = false; } }
                Ok(v) => {
                    if let Some(i) = q.pending.iter().position(|x| x.id == p.id) { q.pending.remove(i); }
                    drop(q);
                    if v.get("deduped") != Some(&json!(true)) { self.env.log("forwarded", json!({ "input": p.key.clone().unwrap_or_else(|| p.env["cmd"]["op"].as_str().unwrap_or("").to_string()), "ageMs": (now - p.at) as i64 })); }
                }
                Err(_) => { if let Some(x) = q.pending.iter_mut().find(|x| x.id == p.id) { x.forwarding = false; } }
            }
        }
        // keep forwarding while keyed items wait out their delay
        let mut c = self.core.lock().unwrap();
        if self.q.lock().unwrap().pending.iter().any(|p| !p.forwarding) && self.role() == ROLE_FOLLOWER { c.forward_due = true; }
    }

    // ---------- handlers for the peer's requests ----------
    pub fn handle_sync(&self, body: &Value) -> Value {
        let mut c = self.core.lock().unwrap();
        let now = self.env.now();
        if body.get("station").and_then(|s| s.as_str()).map_or(false, |s| s != c.station) {
            return json!({ "station": c.station, "node": c.node, "rank": c.rank, "wrongStation": true });
        }
        if body.get("instance").and_then(|i| i.as_str()) == Some(c.instance.as_str()) || body.get("rank").and_then(|r| r.as_i64()) == Some(c.rank) {
            return json!({ "station": c.station, "node": c.node, "rank": c.rank, "instance": c.instance, "role": null });
        }
        if let Some(n) = body.get("node").and_then(|n| n.as_str()) { c.peer.node = Some(n.into()); c.peer.rank = body.get("rank").and_then(|r| r.as_i64()); }
        c.heard_leading = (body.get("role").and_then(|r| r.as_str()) == Some("leader")).then(|| self.mono());
        if self.role() == ROLE_LEADER {
            {
                let mut q = self.q.lock().unwrap();
                for seq in body.get("matched").and_then(|m| m.as_array()).cloned().unwrap_or_default() {
                    if let Some(r) = q.recent.iter_mut().find(|x| Some(x.seq) == seq.as_u64()) { r.claimed = true; }
                }
            }
            if body.get("role").and_then(|r| r.as_str()) == Some("leader") { self.resolve_two_leaders(&mut c, body); }
        }
        let mut out = json!({ "station": c.station, "node": c.node, "rank": c.rank, "term": c.term, "role": role_name(self.role()), "instance": c.instance, "stateSeq": self.env.state_seq() });
        // Only a copy that is starting needs the name, and reading it locks the show: not on every call.
        if self.role() == ROLE_SYNCING { out["show"] = json!(self.env.show_name()); }
        if self.role() == ROLE_LEADER {
            let keep = c.s.recent_keep_ms;
            let mut q = self.q.lock().unwrap();
            q.recent.retain(|r| now - r.at <= keep);
            out["recent"] = json!(q.recent.iter().map(|r| json!({ "seq": r.seq, "key": r.key, "ageMs": (now - r.at) as i64 })).collect::<Vec<_>>());
            drop(q);
            out["snapshot"] = self.env.export_state(body.get("looksTag").and_then(|t| t.as_str()) != Some(self.env.looks_tag().as_str()));
        }
        self.publish(&c);
        out
    }

    pub fn handle_apply(&self, body: &Value) -> Value {
        let c = self.core.lock().unwrap();
        if body.get("station").and_then(|s| s.as_str()).map_or(false, |s| s != c.station) { return json!({ "ok": false, "message": format!("Wrong station: this copy runs {}", c.station) }); }
        if self.role() != ROLE_LEADER { return json!({ "ok": false, "notLeader": true, "role": role_name(self.role()) }); }
        let env = body.get("cmd").cloned().unwrap_or(json!({}));
        if let Some(k) = body.get("dedupeKey").and_then(|k| k.as_str()) {
            let now = self.env.now();
            let mut q = self.q.lock().unwrap();
            if let Some(r) = q.recent.iter_mut().find(|r| !r.claimed && r.key == k && r.at >= now - c.s.dedupe_ms) { r.claimed = true; return json!({ "ok": true, "deduped": true }); }
        }
        if let Some(id) = env.get("once").and_then(|k| k.as_str()) {
            let mut q = self.q.lock().unwrap();
            if q.ran.iter().any(|x| x == id) { return json!({ "ok": true, "deduped": true }); }
            q.ran.push_back(id.to_string());
            if q.ran.len() > 200 { q.ran.pop_front(); }
        }
        self.exec_local(&env)
    }

    pub fn handle_promote(&self, body: &Value) -> Value {
        let mut c = self.core.lock().unwrap();
        if body.get("station").and_then(|s| s.as_str()).map_or(false, |s| s != c.station) { return json!({ "ok": false, "message": format!("Wrong station: this copy runs {}", c.station) }); }
        if let Some(snap) = body.get("snapshot").filter(|s| s.is_object()) { self.env.import_state(snap); }
        c.term = c.term.max(body.get("term").and_then(|t| t.as_i64()).unwrap_or(0));
        self.q.lock().unwrap().pending.clear();
        let from = body.get("from").and_then(|f| f.as_str()).unwrap_or("peer").to_string();
        self.set_role(&mut c, ROLE_LEADER, &format!("handed over by {from}"), true);
        json!({ "ok": true, "node": c.node, "term": c.term })
    }

    /// Hand the lead to the peer on purpose.
    pub fn handover(&self, by: &str) -> Value {
        let (term, body) = {
            let c = self.core.lock().unwrap();
            if self.role() != ROLE_LEADER { return json!({ "ok": false, "message": format!("Copy {} is not leading.", c.node) }); }
            if !c.peer.ok { return json!({ "ok": false, "message": "The other copy is not answering." }); }
            let term = c.term + 1;
            (term, json!({ "station": c.station, "from": c.node, "term": term, "snapshot": self.env.export_state(true) }))
        };
        match self.link.promote(&body) {
            Ok(r) if r.get("ok") == Some(&json!(true)) => {
                let mut c = self.core.lock().unwrap();
                c.term = term;
                let pn = c.peer.node.clone().unwrap_or_default();
                self.set_role(&mut c, ROLE_FOLLOWER, &format!("handed over to {pn} by {by}"), true);
                c.last_peer_ok = Some(self.mono());
                json!({ "ok": true, "leader": pn, "term": term })
            }
            Ok(_) => json!({ "ok": false, "message": "The other copy refused the handover." }),
            Err(e) => json!({ "ok": false, "message": e }),
        }
    }

    /// The engine hook. Called with the engine locked: leaf locks only. `None` = run it here.
    pub fn submit(q: &Arc<Mutex<Queues>>, public: &Pub, role: u8, now: f64, env: &Value) -> Option<Value> {
        if role == ROLE_LEADER {
            if env.get("broadcast") == Some(&json!(true)) {
                let mut g = q.lock().unwrap();
                g.seq += 1;
                let seq = g.seq;
                g.recent.push(Recent { seq, key: input_key(env), at: now, claimed: false });
                g.recent.retain(|r| now - r.at <= 5000.0);
            }
            return None;
        }
        let leader = public.leader_letter.lock().unwrap().clone();
        let broadcast = env.get("broadcast") == Some(&json!(true));
        if !broadcast && leader.is_none() { return Some(json!({ "ok": false, "message": "NO LEADER \u{b7} NOT RUN" })); }
        let to = leader.unwrap_or_else(|| "LEADER".into());
        let mut g = q.lock().unwrap();
        if broadcast {
            g.pid += 1;
            let id = g.pid;
            g.pending.push(Pending { id, key: Some(input_key(env)), env: env.clone(), at: now, forwarding: false });
            Some(json!({ "ok": true, "forwarded": true, "message": format!("HELD FOR {to}") }))
        } else {
            g.pid += 1;
            let mut env = env.clone();
            env["once"] = json!(format!("{:x}-{}", now as u64, g.pid)); // an edit (UNDO, COPY) sent twice is two edits
            g.outbox.push((env, now));
            Some(json!({ "ok": true, "forwarded": true, "message": format!("SENT TO {to}") }))
        }
    }
}

#[cfg(test)]
mod wire_tests {
    //! Split brain: both copies lose the control link but both reach the fixtures. Two `PairRun`s joined by direct
    //! calls that can be cut, and a "wire" flag per copy that stands for the sACN monitor seeing the other copy.
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::{OnceLock, RwLock};

    /// The link: a call holds the read lock for its whole length, so cutting (write lock) waits for calls in flight
    /// and none can land on the other copy after the cut, however slow the machine running the tests is.
    #[derive(Clone, Default)]
    struct Cut(Arc<RwLock<bool>>);
    impl Cut { fn set(&self, v: bool) { *self.0.write().unwrap() = v; } }

    struct E { wire_sees_peer: Arc<AtomicBool> }
    impl Env for E {
        fn now(&self) -> f64 { crate::util::now_ms() }
        fn log(&self, _t: &str, _d: Value) {}
        fn looks_tag(&self) -> String { "t".into() }
        fn export_state(&self, _w: bool) -> Value { json!({}) }
        fn import_state(&self, _s: &Value) {}
        fn exec(&self, _e: &Value) -> Value { json!({ "ok": true }) }
        fn on_role(&self, _r: &str, _p: Option<&str>, _w: &str) {}
        fn on_self(&self) {}
        fn wire_peer_leading(&self, _n: &str) -> bool { self.wire_sees_peer.load(SeqCst) }
    }
    struct L { other: Arc<OnceLock<Arc<PairRun>>>, cut: Cut }
    impl Link for L {
        fn sync(&self, b: &Value) -> Result<Value, String> {
            let g = self.cut.0.read().unwrap();
            if *g { return Err("cut".into()); }
            self.other.get().map(|p| p.handle_sync(b)).ok_or_else(|| "none".to_string())
        }
        fn apply(&self, _b: &Value) -> Result<Value, String> { Err("n/a".into()) }
        fn promote(&self, _b: &Value) -> Result<Value, String> { Err("n/a".into()) }
        fn post(&self, _p: &str, _b: &Value, _ms: u64) -> Result<Value, String> { Err("n/a".into()) }
    }

    struct Rig { a: Arc<PairRun>, b: Arc<PairRun>, cut: Cut, a_sees_b: Arc<AtomicBool>, b_sees_a: Arc<AtomicBool> }
    fn rig() -> Rig {
        let cut = Cut::default();
        let (a_sees_b, b_sees_a) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (oa, ob) = (Arc::new(OnceLock::new()), Arc::new(OnceLock::new()));
        let cfg = |n: &str| json!({ "node": n, "pollMs": 50, "failoverMs": 500, "priorityOffset": 10, "peer": "x" });
        let a = PairRun::start(cfg("A"), "ia".into(), true, Arc::new(E { wire_sees_peer: a_sees_b.clone() }), Arc::new(L { other: ob.clone(), cut: cut.clone() }));
        let b = PairRun::start(cfg("B"), "ib".into(), false, Arc::new(E { wire_sees_peer: b_sees_a.clone() }), Arc::new(L { other: oa.clone(), cut: cut.clone() }));
        oa.set(a.clone()).ok();
        ob.set(b.clone()).ok();
        Rig { a, b, cut, a_sees_b, b_sees_a }
    }
    fn wait(f: impl Fn() -> bool, ms: u64) -> bool {
        let t = std::time::Instant::now();
        while t.elapsed().as_millis() < ms as u128 { if f() { return true; } std::thread::sleep(Duration::from_millis(20)); }
        f()
    }
    fn settle(r: &Rig) { assert!(wait(|| r.a.role() == ROLE_LEADER && r.b.role() == ROLE_FOLLOWER, 3000), "pair did not form"); }

    #[test]
    fn link_cut_and_peer_dead_on_the_wire_follower_takes_over() {
        let r = rig();
        settle(&r);
        r.cut.set(true); // wire flag stays false: A is really gone
        assert!(wait(|| r.b.role() == ROLE_LEADER, 3000), "B should lead");
        r.a.close(); r.b.close();
    }

    #[test]
    fn link_cut_but_leader_on_the_wire_follower_waits_then_takes_over_when_wire_goes() {
        let r = rig();
        settle(&r);
        r.cut.set(true);
        r.b_sees_a.store(true, SeqCst); // B's monitor sees A at leader priority
        std::thread::sleep(Duration::from_millis(1500)); // 3x failoverMs
        assert_eq!(r.b.role(), ROLE_FOLLOWER, "B must not lead while A is on the wire");
        assert_eq!(r.b.status()["wireHold"], json!(true));
        assert_eq!(r.a.role(), ROLE_LEADER);
        r.b_sees_a.store(false, SeqCst); // A really dies now
        assert!(wait(|| r.b.role() == ROLE_LEADER, 3000), "B should lead once A leaves the wire");
        assert_eq!(r.b.status()["wireHold"], json!(false));
        r.a.close(); r.b.close();
    }

    #[test]
    fn both_lead_after_a_cut_and_the_higher_letter_yields_on_the_wire() {
        let r = rig();
        settle(&r);
        r.cut.set(true); // monitor blind at first: B takes over
        assert!(wait(|| r.b.role() == ROLE_LEADER, 3000));
        assert_eq!(r.a.role(), ROLE_LEADER, "split brain: two leaders");
        // the monitors now see each other's full-priority streams
        r.a_sees_b.store(true, SeqCst);
        r.b_sees_a.store(true, SeqCst);
        assert!(wait(|| r.b.role() == ROLE_FOLLOWER, 3000), "B (higher letter) yields");
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(r.a.role(), ROLE_LEADER, "A (lower letter) never yields");
        r.a.close(); r.b.close();
    }

    #[test]
    fn startup_with_peer_on_the_wire_but_no_link_does_not_lead() {
        let r = rig();
        r.cut.set(true);
        r.a.close();
        r.b_sees_a.store(true, SeqCst);
        std::thread::sleep(Duration::from_millis(4500)); // startup grace 3 s
        assert_ne!(r.b.role(), ROLE_LEADER);
        r.b_sees_a.store(false, SeqCst);
        assert!(wait(|| r.b.role() == ROLE_LEADER, 3000));
        r.b.close();
    }
}

#[cfg(test)]
mod order_tests {
    //! One copy against a scripted peer: late answers, stalls, one-way links and commands caught by a takeover.
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::SeqCst};

    type Peer = Box<dyn Fn(&Value) -> Result<Value, String> + Send + Sync>;
    #[derive(Default)]
    struct T { jump: AtomicI64, import_ms: AtomicU64, seq: AtomicI64, ran: Mutex<Vec<String>>, logged: Mutex<Vec<String>> }
    struct E(Arc<T>);
    impl Env for E {
        fn now(&self) -> f64 { crate::util::now_ms() + self.0.jump.load(SeqCst) as f64 }
        fn log(&self, t: &str, _d: Value) { self.0.logged.lock().unwrap().push(t.into()); }
        fn looks_tag(&self) -> String { "t".into() }
        fn state_seq(&self) -> i64 { self.0.seq.load(SeqCst) }
        fn export_state(&self, _w: bool) -> Value { json!({}) }
        fn import_state(&self, _s: &Value) { std::thread::sleep(Duration::from_millis(self.0.import_ms.swap(0, SeqCst))); }
        fn exec(&self, e: &Value) -> Value { self.0.ran.lock().unwrap().push(e["input"].as_str().unwrap_or("").into()); json!({ "ok": true }) }
        fn on_role(&self, _r: &str, _p: Option<&str>, _w: &str) {}
        fn on_self(&self) {}
    }
    struct L { sync: Peer, apply: Peer, promote: Peer }
    impl Link for L {
        fn sync(&self, b: &Value) -> Result<Value, String> { (self.sync)(b) }
        fn apply(&self, b: &Value) -> Result<Value, String> { (self.apply)(b) }
        fn promote(&self, b: &Value) -> Result<Value, String> { (self.promote)(b) }
        fn post(&self, _p: &str, _b: &Value, _ms: u64) -> Result<Value, String> { Err("n/a".into()) }
    }
    fn none() -> Peer { Box::new(|_| Err("down".into())) }
    fn start(node: &str, lead: bool, t: &Arc<T>, l: L) -> Arc<PairRun> {
        PairRun::start(json!({ "node": node, "pollMs": 50, "failoverMs": 500, "priorityOffset": 10, "peer": "x" }), format!("i{node}"), lead, Arc::new(E(t.clone())), Arc::new(l))
    }
    fn says(node: &str, role: &str, term: i64) -> Value {
        json!({ "station": "qlx", "node": node, "rank": rank_of(node), "role": role, "term": term, "instance": format!("i{node}"), "snapshot": {} })
    }
    fn wait(f: impl Fn() -> bool, ms: u64) -> bool {
        let t = std::time::Instant::now();
        while t.elapsed().as_millis() < ms as u128 { if f() { return true; } std::thread::sleep(Duration::from_millis(5)); }
        f()
    }
    fn follower(t: &Arc<T>) -> Arc<PairRun> {
        let b = start("B", false, t, L { sync: Box::new(|_| Ok(says("A", "leader", 1))), apply: none(), promote: none() });
        assert!(wait(|| b.role() == ROLE_FOLLOWER, 3000));
        b
    }

    #[test]
    fn a_slow_show_copy_does_not_take_the_lead() {
        let t = Arc::new(T::default());
        let b = follower(&t);
        t.import_ms.store(900, SeqCst); // the copy takes longer than failoverMs; the leader answers all along
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!((b.role(), b.status()["takeovers"].as_u64()), (ROLE_FOLLOWER, Some(0)));
        b.close();
    }

    #[test]
    fn a_stalled_follower_does_not_take_the_lead() {
        let t = Arc::new(T::default());
        let b = follower(&t);
        for _ in 0..6 {
            { let _c = b.core.lock().unwrap(); std::thread::sleep(Duration::from_millis(700)); }
            std::thread::sleep(Duration::from_millis(150));
            assert_eq!(b.role(), ROLE_FOLLOWER);
        }
        b.close();
    }

    #[test]
    fn a_clock_step_does_not_take_the_lead() {
        let t = Arc::new(T::default());
        let b = follower(&t);
        for _ in 0..10 {
            t.jump.fetch_add(5000, SeqCst);
            std::thread::sleep(Duration::from_millis(130));
            assert_eq!(b.role(), ROLE_FOLLOWER);
        }
        b.close();
    }

    #[test]
    fn a_leader_that_still_calls_is_not_replaced() {
        // one-way link: this copy's calls to A fail (a firewall on A), A's calls to this copy arrive
        let t = Arc::new(T::default());
        let b = start("B", false, &t, L { sync: none(), apply: none(), promote: none() });
        let a_calls = AtomicBool::new(true);
        let end = std::time::Instant::now() + Duration::from_millis(4500); // startup grace 3 s
        while std::time::Instant::now() < end {
            if a_calls.load(SeqCst) { b.handle_sync(&says("A", "leader", 1)); }
            assert_ne!(b.role(), ROLE_LEADER);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(wait(|| b.role() == ROLE_LEADER, 1500), "leads once A stops calling");
        b.close();
    }

    #[test]
    fn a_command_caught_by_the_takeover_runs_once_and_never_later() {
        let t = Arc::new(T::default());
        let (up, term) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicI64::new(1)));
        let sent = Arc::new(Mutex::new(Vec::<String>::new()));
        let (u, s) = (up.clone(), sent.clone());
        let b = start("B", false, &t, L {
            sync: { let (u, n) = (up.clone(), term.clone()); Box::new(move |_| if u.load(SeqCst) { Ok(says("A", "leader", n.load(SeqCst))) } else { Err("down".into()) }) },
            apply: Box::new(move |b| {
                if u.load(SeqCst) { s.lock().unwrap().push(b["cmd"]["input"].as_str().unwrap_or("").into()); return Ok(json!({ "ok": true })); }
                std::thread::sleep(Duration::from_millis(900)); // times out after the takeover
                Err("timeout".into())
            }),
            promote: Box::new(|_| Ok(json!({ "ok": true }))),
        });
        assert!(wait(|| b.role() == ROLE_FOLLOWER, 3000));
        up.store(false, SeqCst);
        std::thread::sleep(Duration::from_millis(200));
        let r = PairRun::submit(&b.queues(), &b.public, b.role(), crate::util::now_ms(), &json!({ "cmd": { "op": "fire" }, "input": "DAY" })).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert!(wait(|| b.role() == ROLE_LEADER, 2000));
        assert!(wait(|| !t.ran.lock().unwrap().is_empty(), 2000), "the new leader runs it");
        // hours later the other copy leads again: nothing old may reach it
        term.store(9, SeqCst);
        up.store(true, SeqCst);
        assert!(wait(|| b.role() == ROLE_FOLLOWER, 2000));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!((t.ran.lock().unwrap().clone(), sent.lock().unwrap().clone()), (vec!["DAY".to_string()], vec![]));
        b.close();
    }

    #[test]
    fn inputs_held_through_a_long_link_loss_are_dropped() {
        let t = Arc::new(T::default());
        let sent = Arc::new(Mutex::new(Vec::<String>::new()));
        let s = sent.clone();
        let b = start("B", false, &t, L { sync: Box::new(|_| Ok(says("A", "leader", 1))), apply: Box::new(move |b| { s.lock().unwrap().push(b["cmd"]["input"].as_str().unwrap_or("").into()); Ok(json!({ "ok": true })) }), promote: none() });
        assert!(wait(|| b.role() == ROLE_FOLLOWER, 3000));
        let now = crate::util::now_ms();
        for (input, at) in [("OLD", now - 60_000.0), ("NEW", now)] {
            PairRun::submit(&b.queues(), &b.public, ROLE_FOLLOWER, at, &json!({ "cmd": { "op": "fire" }, "input": input, "key": input, "broadcast": true }));
        }
        assert!(wait(|| !sent.lock().unwrap().is_empty() && b.q.lock().unwrap().pending.is_empty(), 3000));
        assert_eq!(*sent.lock().unwrap(), vec!["NEW".to_string()]);
        assert!(t.logged.lock().unwrap().contains(&"dropped".to_string()));
        b.close();
    }

    /// The leader runs the command but its answer is late or lost (a slow disk, a dropped packet).
    #[test]
    fn a_command_whose_answer_is_lost_runs_once() {
        let (ta, tb) = (Arc::new(T::default()), Arc::new(T::default()));
        let a = start("A", true, &ta, L { sync: none(), apply: none(), promote: none() });
        let (a1, a2, lost) = (a.clone(), a.clone(), AtomicBool::new(false));
        let b = start("B", false, &tb, L { sync: Box::new(move |x| Ok(a1.handle_sync(x))),
            apply: Box::new(move |x| { let r = a2.handle_apply(x); if lost.swap(true, SeqCst) { Ok(r) } else { Err("timeout".into()) } }), promote: none() });
        // The leader's name is out a moment after the role is; a command before it is refused, not sent.
        assert!(wait(|| b.role() == ROLE_FOLLOWER && b.leader_letter().is_some(), 3000));
        for input in ["UNDO", "COPY"] {
            let r = PairRun::submit(&b.queues(), &b.public, ROLE_FOLLOWER, crate::util::now_ms(), &json!({ "cmd": { "op": "undo" }, "input": input })).unwrap();
            assert_eq!(r["ok"], true, "{r}");
        }
        assert!(wait(|| ta.ran.lock().unwrap().len() >= 2, 2000));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(*ta.ran.lock().unwrap(), vec!["UNDO".to_string(), "COPY".to_string()]);
        a.close(); b.close();
    }

    /// The engine of the leader hangs (its answers stop): its own calls must not keep the standby from taking over.
    #[test]
    fn a_leader_whose_engine_hangs_is_replaced() {
        struct Hung(Arc<Mutex<()>>);
        impl Env for Hung {
            fn now(&self) -> f64 { crate::util::now_ms() }
            fn log(&self, _t: &str, _d: Value) {}
            fn looks_tag(&self) -> String { "t".into() }
            fn state_seq(&self) -> i64 { let _e = self.0.lock().unwrap(); 0 }
            fn export_state(&self, _w: bool) -> Value { let _e = self.0.lock().unwrap(); json!({}) }
            fn import_state(&self, _s: &Value) {}
            fn exec(&self, _e: &Value) -> Value { json!({ "ok": true }) }
            fn on_role(&self, _r: &str, _p: Option<&str>, _w: &str) {}
            fn on_self(&self) {}
        }
        /// A call with the time limit the real link has.
        fn call(p: &Arc<PairRun>, x: &Value) -> Result<Value, String> {
            let (tx, rx) = std::sync::mpsc::channel();
            let (p, x) = (p.clone(), x.clone());
            std::thread::spawn(move || { let _ = tx.send(p.handle_sync(&x)); });
            rx.recv_timeout(Duration::from_millis(300)).map_err(|e| e.to_string())
        }
        let (engine, bs) = (Arc::new(Mutex::new(())), Arc::new(Mutex::new(None::<Arc<PairRun>>)));
        let to_b = bs.clone();
        let a = PairRun::start(json!({ "node": "A", "pollMs": 50, "failoverMs": 500, "priorityOffset": 10, "peer": "x" }), "iA".into(), true,
            Arc::new(Hung(engine.clone())),
            Arc::new(L { sync: Box::new(move |x| { let b = to_b.lock().unwrap().clone(); b.map_or(Err("down".into()), |b| call(&b, x)) }), apply: none(), promote: none() }));
        let to_a = a.clone();
        let b = start("B", false, &Arc::new(T::default()), L { sync: Box::new(move |x| call(&to_a, x)), apply: none(), promote: none() });
        *bs.lock().unwrap() = Some(b.clone());
        assert!(wait(|| b.role() == ROLE_FOLLOWER, 3000));
        std::thread::sleep(Duration::from_millis(300));
        let _hang = engine.lock().unwrap();
        assert!(wait(|| b.role() == ROLE_LEADER, 2500), "the standby takes over");
        b.close(); a.close();
    }

    #[test]
    fn an_answer_from_before_a_handover_does_not_take_the_lead_back() {
        let t = Arc::new(T::default());
        let slow = Arc::new(AtomicBool::new(false));
        let handed = Arc::new(AtomicBool::new(false));
        let (s, h) = (slow.clone(), handed.clone());
        let a = start("A", true, &t, L {
            sync: Box::new(move |_| {
                let r = if h.load(SeqCst) { says("B", "leader", 2) } else { says("B", "follower", 1) };
                if s.swap(false, SeqCst) { std::thread::sleep(Duration::from_millis(300)); }
                Ok(r)
            }),
            apply: none(), promote: { let h = handed.clone(); Box::new(move |_| { h.store(true, SeqCst); Ok(json!({ "ok": true })) }) },
        });
        assert!(wait(|| a.status()["peer"]["ok"] == true, 2000));
        slow.store(true, SeqCst);
        assert!(wait(|| !slow.load(SeqCst), 1000)); // an answer is on its way
        assert_eq!(a.handover("test")["ok"], true);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!((a.role(), a.status()["takeovers"].as_u64()), (ROLE_FOLLOWER, Some(0)));
        a.close();
    }

    #[test]
    fn both_starting_the_newer_state_leads() {
        // A was off while B ran the show; then both start together
        let t = Arc::new(T::default());
        t.seq.store(40, SeqCst);
        let mut b_says = says("B", "syncing", 0);
        b_says["stateSeq"] = json!(90);
        let a = start("A", false, &t, L { sync: Box::new(move |_| Ok(b_says.clone())), apply: none(), promote: none() });
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(a.role(), ROLE_SYNCING, "A waits for B's newer state");
        a.close();
        let t2 = Arc::new(T::default());
        t2.seq.store(90, SeqCst);
        let mut a_says = says("A", "syncing", 0);
        a_says["stateSeq"] = json!(40);
        let b = start("B", false, &t2, L { sync: Box::new(move |_| Ok(a_says.clone())), apply: none(), promote: none() });
        assert!(wait(|| b.role() == ROLE_LEADER, 1000));
        b.close();
        // another show on B, a spare used for something else: its count means nothing, A leads
        let t4 = Arc::new(T::default());
        let mut other = says("B", "syncing", 0);
        other["stateSeq"] = json!(900);
        other["show"] = json!("OLD SPARE");
        let a = start("A", false, &t4, L { sync: Box::new(move |_| Ok(other.clone())), apply: none(), promote: none() });
        assert!(wait(|| a.role() == ROLE_LEADER, 1000));
        a.close();
        // the same state on both: A
        let t3 = Arc::new(T::default());
        let a = start("A", false, &t3, L { sync: Box::new(|_| Ok(says("B", "syncing", 0))), apply: none(), promote: none() });
        assert!(wait(|| a.role() == ROLE_LEADER, 1000));
        a.close();
    }
}
