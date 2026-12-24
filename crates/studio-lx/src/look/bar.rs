//! The command bar: what a panel's command line remembers between lines (the sticky selection, the bar's space, the open
//! look, history, a pending question) and how a parsed line runs (port of `src/look/cli/commandline.js`).
//!
//! Rules (AC, 12-06): EDIT types into the PROGRAMMER, RUN into MANUAL, and the bar says which. The selection stays until
//! CLEAR, a new selection, or a line that starts with + or -. Enter on an empty line recalls the last line; it never
//! runs it. A question comes back with the lines that answer it; typing one, or answer(n), runs it; a line ending in !
//! takes the first answer. A level line touching more than 50 fixtures asks first; once answered, the same selection
//! takes more level lines for 30 s. `confirmed` skips the question (saved deck keys, RossTalk and OSC lines).

use serde_json::{json, Value};
use std::sync::Arc;

use super::engine::ExecResult;
use qlx_cli::parse::{parse, Ctx};

const BIG_OK_MS: f64 = 30_000.0;

/// What the bar needs from the server.
pub trait BarHost {
    /// The compiled show as the parser reads it.
    fn view(&self) -> Arc<Value>;
    /// Run one command (playback, layer or show edit), logged with this input and sender.
    fn exec(&self, cmd: &Value, input: &str, by: &str, setup: bool) -> ExecResult;
    fn show_seq(&self) -> u64;
    fn now(&self) -> f64;
    /// (programmer has entries, space is on air)
    fn space_state(&self, space: &str) -> (bool, bool);
}

#[derive(Clone)]
struct Answer {
    label: String,
    cmd: Value,
    line: String,
    /// The show document the question was asked about (channel answers refuse a changed show).
    show_seq: u64,
    /// For channel answers: the open-item revision to match (None = no check).
    open_revision: Option<u64>,
    channel: bool,
}

#[derive(Clone)]
struct Pending {
    answers: Vec<Answer>,
}

pub struct Bar {
    space: String,
    mode: String,
    pub ui: Option<String>,
    pub by: String,
    history_size: usize,
    pub selection: Vec<String>,
    pub open: Option<Value>,
    /// The item the operator opened: what a RECORD of another look or overlay builds on. RECORD opens what it
    /// recorded (UPDATE goes there) without changing this.
    base: Option<Value>,
    pub open_revision: u64,
    pub history: Vec<String>,
    pending: Option<Pending>,
    big_ok: Option<(String, f64)>,
}

#[derive(Default)]
pub struct EnterOpts {
    pub expected_open: Option<u64>,
    pub expected_item: Option<Value>,
    pub setup: bool,
    pub confirmed: bool,
}

fn big_key(cmd: &Value) -> Option<String> {
    (cmd["op"] == "set").then(|| json!([cmd["layer"], cmd["targets"]]).to_string())
}
/// { kind, id } in the show as the parser reads it (effects are "fx" there).
fn item_of<'a>(view: &'a Value, o: &Value) -> &'a Value {
    let kind = o["kind"].as_str().unwrap_or("");
    &view[if kind == "fx" { "fx" } else { super::program::section_of(kind) }][o["id"].as_str().unwrap_or("")]
}
fn up(s: &str) -> String { s.to_uppercase() }
fn strings(v: &Value) -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() }

impl Bar {
    pub fn new(space: String, mode: &str, by: &str) -> Self {
        Bar { space, mode: mode.into(), ui: None, by: by.into(), history_size: 100, selection: vec![], open: None, base: None, open_revision: 0, history: vec![], pending: None, big_ok: None }
    }
    pub fn space(&self) -> &str { &self.space }
    pub fn mode(&self) -> &str { &self.mode }
    pub fn set_space(&mut self, space: &str) {
        if space != self.space { self.space = space.to_string(); self.set_open(None); }
    }
    pub fn set_mode(&mut self, mode: &str) {
        let next = if mode == "run" { "run" } else { "edit" };
        if next != self.mode { self.mode = next.into(); self.open_revision += 1; }
    }
    pub fn set_open(&mut self, open: Option<Value>) {
        let same = match (&open, &self.open) { (Some(a), Some(b)) => a["kind"] == b["kind"] && a["id"] == b["id"], (None, None) => true, _ => false };
        if !same || open.is_none() { self.open_revision += 1; }
        self.base = open.clone();
        self.open = open;
    }
    /// An item deleted, undone or converted from under the bar is no longer open: back to the one it was recorded from.
    fn drop_missing(&mut self, view: &Value) {
        let gone = |o: &Option<Value>| o.as_ref().is_some_and(|o| item_of(view, o).is_null());
        if gone(&self.base) { self.base = None; }
        if gone(&self.open) { self.set_open(self.base.clone()); }
    }
    pub fn clear_selection(&mut self) { self.selection.clear(); }

    fn ctx(&self) -> Ctx {
        Ctx {
            space: self.space.clone(), mode: self.mode.clone(), selection: self.selection.clone(),
            open: self.open.as_ref().map(|o| (o["kind"].as_str().unwrap_or("").to_string(), o["id"].as_str().unwrap_or("").to_string())),
            ui: self.ui.clone(),
        }
    }
    fn print(&self, host: &dyn BarHost, cmd: &Value) -> String {
        super::server::print_line(&host.view(), cmd, Some(&self.space), &self.mode)
    }

    /// What the bar shows: PROGRAMMER · INTERVIEW · LOOK DAY · ON STAGE, or MANUAL · INTERVIEW.
    pub fn bar(&self, host: &dyn BarHost) -> Value {
        let (has_programmer, on_air) = host.space_state(&self.space);
        let layer = if self.mode == "run" { "MANUAL" } else { "PROGRAMMER" };
        let on_stage = self.mode == "edit" && has_programmer && !on_air;
        let view = host.view();
        let mut parts = vec![layer.to_string(), up(&self.space)];
        if let (Some(o), "edit") = (&self.open, self.mode.as_str()) {
            parts.push(up(&qlx_cli::print::object_text(&view, o["kind"].as_str().unwrap_or(""), o["id"].as_str().unwrap_or(""), None, None)));
        }
        if self.mode == "edit" && on_air { parts.push("ON AIR".into()); } else if on_stage { parts.push("ON STAGE".into()); }
        let (selection, selection_input) = qlx_cli::print::selection_text(&view, &self.selection);
        json!({ "layer": layer, "space": self.space, "open": self.open, "openRevision": self.open_revision, "onAir": on_air, "onStage": on_stage,
            "selection": selection, "selectionInput": selection_input, "targets": self.selection, "text": parts.join(" · ") })
    }

    fn remember(&mut self, echo: &str) {
        if echo.is_empty() { return; }
        if self.history.first().map(|s| s.as_str()) != Some(echo) { self.history.insert(0, echo.to_string()); }
        self.history.truncate(self.history_size);
    }

    fn stale_channel(&mut self) -> Value {
        self.pending = None;
        json!({ "ok": false, "message": "CHANNEL EDIT TARGET CHANGED · REVIEW AND RE-ENTER" })
    }

    /// Run one line. Returns { ok, message, echo, ask?, recall?, help? }.
    pub fn enter(&mut self, host: &dyn BarHost, line: &str, o: &EnterOpts) -> Value {
        let text = line.trim();
        if text.is_empty() { return json!({ "ok": true, "recall": self.history.first().cloned().unwrap_or_default() }); }
        if let Some(a) = self.pending.as_ref().and_then(|p| p.answers.iter().find(|a| a.cmd["op"] == "lookchannels" && a.line.to_uppercase() == text.to_uppercase()).cloned()) {
            self.pending = None;
            return self.answer_run(host, a, o);
        }
        let view = host.view();
        self.drop_missing(&view);
        let p = parse(line, &self.ctx(), &view);
        if p["ok"] != true { return json!({ "ok": false, "message": p["message"], "echo": p["echo"], "incomplete": p["incomplete"], "at": p["at"] }); }
        if p["contextualDelete"] == true && o.expected_open.map_or(false, |e| e != self.open_revision) { return self.stale_channel(); }
        let mut cmds = p["commands"].as_array().cloned().unwrap_or_default();
        for c in cmds.iter_mut().filter(|c| c["op"] == "record" && c["mode"] == "record") { self.set_base(&view, c); }
        if let (Some(item), Some(cmd)) = (&o.expected_item, cmds.first()) {
            if cmd["op"] == "lookchannel" && (cmd["kind"] != item["kind"] || cmd["id"] != item["id"]) { return self.stale_channel(); }
        }
        if !p["help"].is_null() && p["help"].as_str().is_some() {
            let topic = if p["topic"].is_null() || p["topic"] == "" { json!("") } else { p["topic"].clone() };
            return json!({ "ok": true, "echo": p["echo"], "message": p["help"], "help": p["help"], "topic": topic });
        }
        // A typed answer to the pending question.
        if let Some(pending) = self.pending.take() {
            if let Some(hit) = pending.answers.iter().find(|a| json!(a.line) == p["echo"]).cloned() { return self.answer_run(host, hit, o); }
        }
        if !p["selection"].is_null() { self.selection = strings(&p["selection"]); }
        if !p["open"].is_null() {
            if let Some(sp) = p["space"].as_str() { self.set_space(sp); }
            self.set_open(Some(p["open"].clone()));
        } else if p["space"].as_str().is_some() && cmds.is_empty() { self.set_space(p["space"].as_str().unwrap()); }
        let echo = p["echo"].as_str().unwrap_or("").to_string();
        if cmds.is_empty() {
            self.remember(&echo);
            let mut r = json!({ "ok": true, "echo": echo, "message": echo });
            if !p["open"].is_null() { r["opened"] = p["open"].clone(); }
            if !p["go"].is_null() { r["go"] = p["go"].clone(); }
            return r;
        }
        self.run(host, &cmds, &echo, p["force"] == true, p["contextualDelete"] == true, o.setup, o.confirmed)
    }

    /// What a RECORD builds on is the item the operator opened, not the one the last RECORD left open.
    fn set_base(&self, view: &Value, cmd: &mut Value) {
        let Some(o) = cmd.as_object_mut() else { return };
        o.remove("base");
        let look = |k: &Value| k == "look" || k == "overlay";
        let Some(b) = self.base.as_ref().filter(|b| look(&b["kind"]) && look(&o["kind"]) && o.get("stage").is_none() && b["id"] != o["id"]) else { return };
        if item_of(view, b)["space"] == o["space"] { o.insert("base".into(), b["id"].clone()); }
    }

    fn library_context(&self, host: &dyn BarHost, kind: &str, id: &str, space: &str, expected_open: Option<u64>, show_matches: bool) -> bool {
        let _ = host;
        show_matches && expected_open == Some(self.open_revision) && self.mode == "edit" && space == self.space
            && self.open.as_ref().map_or(false, |o| o["kind"] == kind && o["id"] == id)
    }

    pub fn pick_fixtures(&mut self, host: &dyn BarHost, pick: &Value) -> Value {
        let view = host.view();
        let bad = || json!({ "ok": false, "message": "INVALID FIXTURE SELECTION" });
        let Some(arr) = pick["fixtures"].as_array() else { return bad() };
        let fixtures: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(String::from)).collect();
        let action = pick["action"].as_str().unwrap_or("");
        let nfix = view["fixtures"].as_object().map_or(0, |o| o.len());
        let mut uniq = fixtures.clone();
        uniq.sort();
        uniq.dedup();
        if fixtures.is_empty() || fixtures.len() != arr.len() || fixtures.len() > nfix || uniq.len() != fixtures.len()
            || fixtures.iter().any(|f| view["fixtures"].get(f.as_str()).is_none())
            || !["replace", "add", "toggle"].contains(&action) || (action == "toggle" && fixtures.len() != 1) { return bad(); }
        let mut targets = qlx_cli::targets::compact_fixture_targets(&view, &fixtures);
        if action == "toggle" {
            let (have, _) = qlx_cli::targets::expand_targets(&view, Some(&self.space), &self.selection);
            if have.contains(&fixtures[0]) { targets = vec![format!("-{}", targets[0])]; }
        }
        if action == "replace" { self.selection = targets; } else { self.selection.extend(targets); }
        let echo = qlx_cli::print::selection_text(&view, &self.selection).0;
        self.pending = None;
        let line = qlx_cli::print::print_targets(&view, &self.selection);
        self.remember(&line);
        json!({ "ok": true, "echo": echo, "message": echo })
    }

    pub fn select_library_channels(&mut self, host: &dyn BarHost, p: &Value, expected_open: Option<u64>, show_matches: bool) -> Value {
        let (kind, id, space) = (p["kind"].as_str().unwrap_or(""), p["id"].as_str().unwrap_or(""), p["space"].as_str().unwrap_or(""));
        if !self.library_context(host, kind, id, space, expected_open, show_matches) { return json!({ "ok": false, "message": "CHANNEL SELECTION TARGET CHANGED" }); }
        let view = host.view();
        let section = super::program::section_of(kind);
        let item = &view[section][id];
        let entries: Option<Vec<Value>> = if kind == "fx" {
            p["step"].as_i64().filter(|n| *n >= 0).and_then(|n| item["steps"].get(n as usize)).and_then(|s| s["entries"].as_array().cloned())
        } else { item["entries"].as_array().cloned() };
        let (Some(entries), Some(fixtures)) = (entries, p["fixtures"].as_array()) else { return json!({ "ok": false, "message": "INVALID LIBRARY CHANNEL SELECTION" }) };
        let mut programmed: Vec<&str> = entries.iter().filter_map(|e| e["f"].as_str()).collect();
        programmed.sort();
        programmed.dedup();
        let fx: Vec<&str> = fixtures.iter().filter_map(|x| x.as_str()).collect();
        let mut uniq = fx.clone();
        uniq.sort();
        uniq.dedup();
        if fixtures.len() > programmed.len() || uniq.len() != fixtures.len() || fx.len() != fixtures.len()
            || fx.iter().any(|f| !programmed.contains(f) || view["fixtures"][*f]["space"] != space) {
            return json!({ "ok": false, "message": "INVALID LIBRARY CHANNEL SELECTION" });
        }
        if !fx.is_empty() { self.selection = qlx_cli::targets::compact_fixture_targets(&view, &fx.iter().map(|s| s.to_string()).collect::<Vec<_>>()); } else { self.clear_selection(); }
        json!({ "ok": true })
    }

    pub fn edit_channels(&mut self, host: &dyn BarHost, p: &Value, expected_open: Option<u64>, show_matches: bool) -> Value {
        let (kind, id, space) = (p["kind"].as_str().unwrap_or(""), p["id"].as_str().unwrap_or(""), p["space"].as_str().unwrap_or(""));
        if !self.library_context(host, kind, id, space, expected_open, show_matches) || (kind != "look" && kind != "overlay") { return self.stale_channel(); }
        self.pending = None;
        let cmd = json!({ "op": "lookchannels", "kind": kind, "id": id, "space": space, "fixtures": p["fixtures"], "level": p["level"] });
        let echo = self.print(host, &cmd);
        self.run(host, &[cmd], &echo, false, true, false, false)
    }

    pub fn answer(&mut self, host: &dyn BarHost, n: i64, o: &EnterOpts) -> Value {
        let a = self.pending.as_ref().and_then(|p| usize::try_from(n).ok().and_then(|n| p.answers.get(n).cloned()));
        self.pending = None;
        match a { None => json!({ "ok": false, "message": "NO QUESTION" }), Some(a) => self.answer_run(host, a, o) }
    }

    fn answer_run(&mut self, host: &dyn BarHost, a: Answer, o: &EnterOpts) -> Value {
        if a.channel && (a.show_seq != host.show_seq() || a.open_revision.map_or(false, |r| r != self.open_revision)) { return self.stale_channel(); }
        self.run(host, &[a.cmd.clone()], &a.line, false, false, o.setup, o.confirmed)
    }

    /// force (a line ending in !): a question is answered with its first choice and the line goes on.
    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, host: &dyn BarHost, cmds: &[Value], echo: &str, force: bool, guard_open: bool, setup: bool, confirmed: bool) -> Value {
        let mut r = ExecResult { ok: true, message: String::new(), ignored: false, ask: None };
        let mut answered: Vec<String> = vec![];
        let mut recorded: Option<Value> = None;
        let now = host.now();
        for c in cmds {
            let mut cmd = c.clone();
            let key = big_key(&cmd);
            let big = key.as_ref().map_or(false, |k| self.big_ok.as_ref().map_or(false, |(bk, at)| bk == k && now - at < BIG_OK_MS));
            if confirmed && (cmd["op"] == "set" || cmd["op"] == "parked") { cmd["confirmBig"] = json!(true); }
            else if big { cmd["confirmBig"] = json!(true); }
            r = host.exec(&cmd, &format!("CLI \"{echo}\""), &self.by, setup);
            let mut n = 0;
            while force && r.ask.is_some() && n < 3 {
                let pick = r.ask.as_ref().unwrap()["options"][0].clone();
                answered.push(pick["label"].as_str().unwrap_or("").to_string());
                cmd = pick["cmd"].clone();
                r = host.exec(&pick["cmd"], &format!("CLI \"{echo}\" ({})", pick["label"].as_str().unwrap_or("")), &self.by, setup);
                n += 1;
            }
            if r.ok && cmd["confirmBig"] == true { if let Some(k) = big_key(&cmd) { self.big_ok = Some((k, now)); } }
            if !r.ok { break; }
            if cmd["op"] == "record" && cmd["mode"] == "record" && cmd["space"] == self.space.as_str() && ["look", "overlay", "fx"].iter().any(|k| cmd["kind"] == *k) {
                recorded = Some(json!({ "kind": cmd["kind"], "id": cmd["id"] }));
            }
        }
        if !answered.is_empty() && r.ok {
            r.message = format!("{} (! {})", if r.message.is_empty() { "OK".to_string() } else { r.message.clone() }, answered.join(", "));
        }
        self.remember(echo);
        if let Some(ask) = &r.ask {
            let question = ask["question"].as_str().unwrap_or("").to_string();
            let seq = host.show_seq();
            let answers: Vec<Answer> = ask["options"].as_array().cloned().unwrap_or_default().into_iter().map(|o| {
                let channel = o["cmd"]["op"] == "lookchannel" || o["cmd"]["op"] == "lookchannels";
                Answer { label: o["label"].as_str().unwrap_or("").to_string(), line: self.print(host, &o["cmd"]), cmd: o["cmd"].clone(), show_seq: seq, channel,
                    open_revision: if channel && guard_open { Some(self.open_revision) } else { None } }
            }).collect();
            let shown: Vec<Value> = answers.iter().map(|a| json!({ "label": a.label, "line": a.line })).collect();
            self.pending = Some(Pending { answers });
            return json!({ "ok": false, "echo": echo, "message": question, "ask": { "question": question, "answers": shown } });
        }
        // The thing just recorded is the open one, so the next UPDATE goes to it.
        if recorded.is_some() { let base = self.base.take(); self.set_open(recorded.clone()); self.base = base; }
        self.drop_missing(&host.view());
        let mut out = json!({ "ok": r.ok, "echo": echo, "message": r.message });
        if let Some(o) = recorded { out["opened"] = o; }
        out
    }
}
