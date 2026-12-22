//! Look engine runtime and playback commands (port of core of `src/look/engine.js`).

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::bus::{
    bus_done, bus_inst_level, bus_rate_hz, bus_reanchor, bus_release_at, bus_status_row, fxgm_level, BusInst,
};
use super::effects::EffectDef;
use super::fx::{
    fx_done, fx_level, fx_release_at, rate_hz, reanchor, FxAnchor, FxDef, FxInst, RateSpec,
};
use super::output::all_frames;
use super::resolve::{
    base_duration, base_state, gm_level, overlay_done, overlay_level, overlay_release_at, resolve,
    resolve_space, BaseRec, GmRec, OverlayInst, ResolveOpts, Runtime, SpaceRuntime, SpaceState,
};
use super::show::{Overlay, Show};

pub struct ExecResult {
    pub ok: bool,
    pub message: String,
    pub ignored: bool,
    /// A question the caller can answer by running one of its options' commands (`{ question, options: [{ label, cmd }] }`).
    pub ask: Option<Value>,
}

pub(super) fn fail(message: impl Into<String>) -> ExecResult {
    ExecResult {
        ok: false,
        message: message.into(),
        ignored: false,
        ask: None,
    }
}

pub(super) fn ok_msg(message: impl Into<String>) -> ExecResult {
    ExecResult {
        ok: true,
        message: message.into(),
        ignored: false,
        ask: None,
    }
}

pub(super) fn ok_ignored(message: impl Into<String>) -> ExecResult {
    ExecResult {
        ok: true,
        message: message.into(),
        ignored: true,
        ask: None,
    }
}

fn blank_space() -> SpaceRuntime {
    SpaceRuntime::default()
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn up(s: &str) -> String {
    s.to_uppercase()
}

fn rate_to_json(r: &RateSpec) -> Value {
    if let Some(hz) = r.hz {
        return json!({ "hz": hz });
    }
    if let Some(bpm) = r.bpm {
        return json!({ "bpm": bpm });
    }
    if let Some(period) = r.period {
        return json!({ "period": period });
    }
    json!({})
}

fn running(start: f64, ms: f64, now: f64, dir: &str) -> Option<Value> {
    let left = (start + ms - now).round() as i64;
    if ms > 0.0 && left > 0 {
        Some(json!({ "ms": ms.round() as i64, "left": left, "dir": dir }))
    } else {
        None
    }
}

fn overlay_run(ov_: &Overlay, inst: &OverlayInst, now: f64) -> Option<Value> {
    let p0 = inst.p0;
    let r = overlay_release_at(ov_, inst);
    let in_ms = (1.0 - p0) * ov_.inn * 1000.0;
    if ov_.hit.is_some() && inst.rel.is_none() {
        let hold = ov_.hit.as_ref().map(|h| h.hold).unwrap_or(0.0);
        return running(
            inst.at,
            in_ms + hold * 1000.0 + ov_.out * 1000.0,
            now,
            "hit",
        );
    }
    match r {
        None => running(inst.at, in_ms, now, "in"),
        Some(r) if now < r => running(inst.at, in_ms, now, "in"),
        Some(r) => running(r, ov_.out * 1000.0, now, "out"),
    }
}

fn fx_run(fx_def: &FxDef, inst: &FxInst, now: f64) -> Option<Value> {
    let p0 = inst.p0;
    let r = fx_release_at(fx_def, inst);
    let in_ms = (1.0 - p0) * fx_def.inn * 1000.0;
    match r {
        None => running(inst.at, in_ms, now, "in"),
        Some(r) if now < r => running(inst.at, in_ms, now, "in"),
        Some(r) => running(r, fx_def.out * 1000.0, now, "out"),
    }
}

fn bus_run(rec_: &EffectDef, inst: &BusInst, now: f64) -> Option<Value> {
    let p0 = inst.p0;
    let r = bus_release_at(rec_, inst);
    let in_ms = (1.0 - p0) * rec_.inn * 1000.0;
    match r {
        None => running(inst.at, in_ms, now, "in"),
        Some(r) if now < r => running(inst.at, in_ms, now, "in"),
        Some(r) => running(r, rec_.out * 1000.0, now, "out"),
    }
}

thread_local! {
    /// Who sent the request being served on this thread (DIAGNOSTICS > TRIGGER LOG > DETAIL); kept on each entry as `who`.
    pub static WHO: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
}

pub struct LookEngine {
    pub show: Show,
    now_fn: Box<dyn Fn() -> f64 + Send>,
    pub runtime: Runtime,
    pub log: Vec<Value>,
    /// Entries ever logged (the log itself is capped, so a reader follows this count).
    pub log_total: u64,
    /// A paired copy: commands go through here first (leader runs them, follower forwards).
    pub pair_hook: Option<PairHook>,
    /// TEST FAILOVER (op pairtest): runs on the copy it was typed on, with the engine locked (the server's hook).
    pub on_pairtest: Option<std::sync::Arc<dyn Fn(&mut LookEngine, &Value, &str, &str) -> ExecResult + Send + Sync>>,
    /// OUTPUT ON | BACKUP | OFF | KILL | RELEASE (op output): the server's hook (acts on its own thread; the engine is locked when it is called).
    pub on_output: Option<std::sync::Arc<dyn Fn(&str, &str, &str) -> Result<String, String> + Send + Sync>>,
    /// A wire input (RossTalk line, closure, OSC packet) both copies receive: its key and how many commands it has run.
    pub wire: Option<(String, usize)>,
    /// UNDO / REDO: the show document before each edit (never playback).
    pub undo: Vec<UndoStep>,
    pub redo: Vec<UndoStep>,
    /// Every logged entry goes here too (the trigger log file).
    /// The caller has checked the Setup PIN for the command being run.
    pub setup: bool,
    /// RESET STATE keeps a copy of the state first: Ok(file name) or Err(message). No hook, no copy.
    pub on_reset: Option<std::sync::Arc<dyn Fn(&Value) -> Result<String, String> + Send + Sync>>,
    pub log_sink: Option<std::sync::Arc<dyn Fn(&Value) + Send + Sync>>,
    /// MANUAL AFTER AUTO (system setting, default on): a surface hit within 2 s after an automation take is kept through
    /// automation look changes.
    pub manual_after_auto: bool,
    /// TALENT TIMEOUT in minutes (user setting, default 60, 0 = off).
    pub talent_timeout_min: f64,
    /// The command being run came in over RossTalk or a closure.
    cur_auto: bool,
}

/// One step of UNDO or REDO: the show document as it was, what the edit was called, and whether it was a Setup edit.
#[derive(Clone)]
pub struct UndoStep {
    pub doc: Value,
    pub label: String,
    pub setup: bool,
}

#[derive(Clone)]
pub struct PairHook {
    pub q: std::sync::Arc<std::sync::Mutex<super::peer::Queues>>,
    pub public: std::sync::Arc<super::peer::Pub>,
    pub role: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

impl LookEngine {
    pub fn new(show: Show) -> Self {
        Self::with_now(show, Box::new(now_ms))
    }

    pub fn with_now(show: Show, now_fn: Box<dyn Fn() -> f64 + Send>) -> Self {
        let mut runtime = Runtime {
            seq: 0,
            spaces: HashMap::new(),
        };
        for id in show.spaces.keys() {
            runtime.spaces.insert(id.clone(), blank_space());
        }
        Self {
            show,
            now_fn,
            runtime,
            log: vec![],
            log_total: 0,
            pair_hook: None,
            on_pairtest: None,
            on_output: None,
            wire: None,
            undo: vec![],
            redo: vec![],
            log_sink: None,
            manual_after_auto: true,
            talent_timeout_min: 60.0,
            cur_auto: false,
            setup: false,
            on_reset: None,
        }
    }

    /// RESET STATE: every space home as RELEASE ALL takes it (with its fades), the effects bus off, the parked programmer
    /// dropped, BACK forgotten. Masters, SAFE, BLACKOUT, ON AIR and talent stay. A copy of the state is kept first.
    fn _reset(&mut self, cmd: &Value, now: f64) -> ExecResult {
        if cmd.get("confirm").map_or(true, |c| !crate::util::truthy(c)) {
            let question = "RESET STATE \u{b7} PROGRAMMER, MANUAL, OVERLAYS, FX, BUS TO HOME?".to_string();
            let mut c2 = cmd.clone();
            c2["confirm"] = json!(true);
            return ExecResult { ok: false, message: question.clone(), ignored: false, ask: Some(json!({ "question": question, "options": [{ "label": "RESET", "cmd": c2 }] })) };
        }
        let kept = match &self.on_reset { Some(h) => match h(&self.state_json()) { Ok(f) => Some(f), Err(m) => return fail(m) }, None => None };
        let spaces: Vec<String> = self.runtime.spaces.keys().cloned().collect();
        for s in spaces {
            self.release(&s, now);
            let rt = self.rt(&s);
            rt.parked.clear();
            rt.prev = None;
        }
        ok_msg(format!("STATE RESET \u{b7} HOME{}", kept.map_or(String::new(), |f| format!(" \u{b7} OLD STATE {f}"))))
    }

    /// Assign or clear a talent person on a named position. person null or NONE clears.
    fn _talent(&mut self, cmd: &Value) -> ExecResult {
        let now = self.now();
        let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some(sp_) = self.show.spaces.get(&space) else { return fail(format!("NO SPACE {}", up(&space))) };
        let pref = cmd.get("position").and_then(|v| v.as_str()).unwrap_or("");
        let Some(pos) = super::talent::find_position(sp_, pref) else { return fail(format!("NO POSITION {}", up(pref))) };
        let (pos_id, pos_name) = (pos.id.clone(), pos.name.clone());
        let person = cmd.get("person").and_then(|v| v.as_str()).filter(|p| !p.is_empty() && up(p) != "NONE");
        let who = match person {
            None => None,
            Some(p) => match super::talent::find_talent(&self.show, p) { Some((id, t)) => Some((id.to_string(), t.name.clone())), None => return fail(format!("NO TALENT {}", up(p))) },
        };
        let rt = self.rt(&space);
        let Some((id, name)) = who else {
            rt.talent_assign.shift_remove(&pos_id);
            rt.talent_at.shift_remove(&pos_id);
            return ok_msg(format!("TALENT {} NONE", up(&pos_name)));
        };
        rt.talent_assign.insert(pos_id.clone(), id.clone());
        rt.talent_at.insert(pos_id.clone(), now);
        let mut recent: Vec<String> = rt.talent_recent.get(&pos_id).cloned().unwrap_or_default().into_iter().filter(|x| *x != id).collect();
        recent.insert(0, id.clone());
        recent.truncate(8);
        rt.talent_recent.insert(pos_id, recent);
        ok_msg(format!("TALENT {} {}", up(&pos_name), up(&name)))
    }

    pub fn log_push(&mut self, mut entry: Value) {
        if entry.get("who").is_none() {
            WHO.with(|w| if let Some(x) = w.borrow().as_ref() { entry["who"] = x.clone(); });
        }
        if let Some(s) = &self.log_sink { s(&entry); }
        self.log.push(entry);
        self.log_total += 1;
        if self.log.len() > 500 {
            let n = self.log.len() - 500;
            self.log.drain(..n);
        }
    }

    /// When paired and not leading, the command goes to the leader (or is held for it) instead of running here.
    pub fn forward(&mut self, cmd: &Value, input: &str, by: &str) -> Option<ExecResult> {
        let hook = self.pair_hook.clone()?;
        let mut env = json!({ "cmd": cmd, "input": input, "by": by, "setup": false });
        if let Some((key, n)) = self.wire.as_mut() {
            env["broadcast"] = json!(true);
            env["key"] = json!(format!("{key}#{n}"));
            *n += 1;
        }
        let at = self.now();
        let role = hook.role.load(std::sync::atomic::Ordering::SeqCst);
        let r = super::peer::PairRun::submit(&hook.q, &hook.public, role, at, &env)?;
        let res = ExecResult { ok: r["ok"] == true, message: r["message"].as_str().unwrap_or("").to_string(), ignored: false, ask: r.get("ask").cloned() };
        self.log_push(json!({ "at": at, "input": input, "by": by, "cmd": cmd, "ok": res.ok, "message": res.message }));
        Some(res)
    }

    /// Run a command and log it like Node's `exec` (`input` is what came in, `by` who sent it). Paired: forwarded.
    pub fn exec_logged(&mut self, cmd: &Value, input: &str, by: &str) -> ExecResult {
        if let Some(r) = self.forward(cmd, input, by) { return r; }
        self.exec_raw_logged(cmd, input, by)
    }

    /// The same, here, with no forwarding (the leader running what the follower sent).
    pub fn exec_raw_logged(&mut self, cmd: &Value, input: &str, by: &str) -> ExecResult {
        let at = self.now();
        let auto = by.starts_with("rosstalk") || by.starts_with("closure");
        self.cur_auto = auto;
        let r = self.exec(cmd);
        if !auto { self.keep_surface_hits(at); }
        self.cur_auto = false;
        let src = if auto { "AUTO" } else { "SURFACE" };
        self.log_push(json!({ "at": at, "input": input, "by": by, "src": src, "cmd": cmd, "ok": r.ok, "message": r.message }));
        r
    }

    /// A failure with no command (unmapped input, bad packet).
    pub fn log_fail(&mut self, input: &str, by: &str, message: &str) {
        let at = self.now();
        self.log_push(json!({ "at": at, "input": input, "by": by, "cmd": null, "ok": false, "message": message }));
    }

    /// Swap in a recompiled show (an edit, RESTORE, OPEN): what is up stays up where it still exists (Node `setShow`).
    pub fn set_show(&mut self, show: Show) {
        self.show = show;
        for id in self.show.spaces.keys() {
            self.runtime.spaces.entry(id.clone()).or_insert_with(blank_space);
        }
        let show = &self.show;
        self.runtime.spaces.retain(|id, _| show.spaces.contains_key(id));
        for (sid, rt) in self.runtime.spaces.iter_mut() {
            if let Some(b) = rt.base.as_mut() {
                if b.look.as_ref().map_or(false, |l| !show.looks.contains_key(l)) {
                    b.look = None;
                }
            }
            if let Some(Some(l)) = rt.prev.clone() {
                if !show.looks.contains_key(&l) {
                    rt.prev = None;
                }
            }
            rt.overlays.retain(|i| show.overlays.contains_key(&i.overlay));
            rt.fx.retain(|i| show.fx.get(&i.fx).map_or(false, |x| &x.space == sid));
            rt.bus.retain(|i| show.effects.get(&i.recipe).map_or(false, |d| &d.space == sid));
            let ok = |e: &super::resolve::LayerEntry| {
                show.fixtures.get(&e.f).map_or(false, |f| f.params.contains(&e.p))
                    && match &e.v {
                        super::show::EntryVal::Num(_) => true,
                        super::show::EntryVal::Preset(p) => show.presets.get(p).map_or(false, |p| p.values.get(&e.f).map_or(false, |v| v.contains_key(&e.p))),
                    }
            };
            rt.manual.retain(|e| ok(e));
            rt.programmer.retain(|e| ok(e));
            rt.parked.retain(|e| ok(e));
        }
        self.runtime.seq += 1;
    }

    pub fn now(&self) -> f64 {
        (self.now_fn)()
    }

    pub fn rt(&mut self, space: &str) -> &mut SpaceRuntime {
        self.runtime
            .spaces
            .entry(space.to_string())
            .or_insert_with(blank_space)
    }

    pub fn rt_ref(&self, space: &str) -> Option<&SpaceRuntime> {
        self.runtime.spaces.get(space)
    }

    pub fn resolved(&self, now: Option<f64>) -> HashMap<String, SpaceState> {
        let now = now.unwrap_or_else(|| self.now());
        resolve(&self.show, &self.runtime, now, &ResolveOpts::default())
    }

    pub fn space(&self, space: &str) -> SpaceState {
        let sp_ = match self.show.spaces.get(space) {
            Some(s) => s,
            None => return SpaceState::new(),
        };
        let rt = self.runtime.spaces.get(space).cloned().unwrap_or_default();
        resolve_space(&self.show, sp_, &rt, self.now(), &ResolveOpts::default())
    }

    pub fn frames(&self) -> HashMap<String, HashMap<u16, Vec<u8>>> {
        all_frames(&self.show, &self.resolved(None))
    }

    pub fn tick(&mut self, now: Option<f64>) -> bool {
        let now = now.unwrap_or_else(|| self.now());
        let mut changed = false;
        let tmo = self.talent_timeout_min * 60000.0;
        for rt in self.runtime.spaces.values_mut() {
            if tmo > 0.0 {
                for k in rt.talent_assign.keys() { rt.talent_at.entry(k.clone()).or_insert(now); }
                let old: Vec<String> = rt.talent_at.iter().filter(|(_, at)| now - **at >= tmo).map(|(k, _)| k.clone()).collect();
                for k in old { rt.talent_assign.shift_remove(&k); rt.talent_at.shift_remove(&k); changed = true; }
            }
            for layer in [&mut rt.manual, &mut rt.programmer] {
                let n = layer.len();
                layer.retain(|e| !super::resolve::layer_out_done(e, now));
                if layer.len() != n { changed = true; }
            }
            let keep: Vec<_> = rt
                .overlays
                .iter()
                .filter(|i| {
                    self.show
                        .overlays
                        .get(&i.overlay)
                        .map(|ov_| !overlay_done(ov_, i, now))
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            if keep.len() != rt.overlays.len() {
                rt.overlays = keep;
                changed = true;
            }
            let keep_fx: Vec<_> = rt
                .fx
                .iter()
                .filter(|i| !fx_done(self.show.fx.get(&i.fx), i, now))
                .cloned()
                .collect();
            if keep_fx.len() != rt.fx.len() {
                rt.fx = keep_fx;
                changed = true;
            }
            let keep_bus: Vec<_> = rt
                .bus
                .iter()
                .filter(|i| !bus_done(self.show.effects.get(&i.recipe), i, now))
                .cloned()
                .collect();
            if keep_bus.len() != rt.bus.len() {
                rt.bus = keep_bus;
                changed = true;
            }
        }
        if changed {
            self.runtime.seq += 1;
        }
        changed
    }

    /// Per-space status for the panel / tests (`e.status().interview.fx`, …).
    pub fn status(&self, now: Option<f64>) -> HashMap<String, Value> {
        let now = now.unwrap_or_else(|| self.now());
        let mut out = HashMap::new();
        for (id, rt) in &self.runtime.spaces {
            let overlays: Vec<Value> = rt
                .overlays
                .iter()
                .filter_map(|i| {
                    let ov_ = self.show.overlays.get(&i.overlay)?;
                    let level = (overlay_level(ov_, i, now) * 100.0).round() as i64;
                    let run = overlay_run(ov_, i, now);
                    let keep = level > 0
                        || run
                            .as_ref()
                            .and_then(|r| r.get("dir"))
                            .and_then(|d| d.as_str())
                            .map(|d| d == "in" || d == "hit")
                            .unwrap_or(false);
                    if !keep {
                        return None;
                    }
                    let mut o = json!({ "overlay": i.overlay, "level": level });
                    if let Some(run) = run {
                        o.as_object_mut().unwrap().insert("run".into(), run);
                    }
                    Some(o)
                })
                .collect();
            let fx: Vec<Value> = rt
                .fx
                .iter()
                .filter_map(|i| {
                    let fx_def = self.show.fx.get(&i.fx)?;
                    let level = (fx_level(fx_def, i, now) * 100.0).round() as i64;
                    let hz = (i.anchor.hz * 1000.0).round() / 1000.0;
                    let run = fx_run(fx_def, i, now);
                    let keep = level > 0
                        || run
                            .as_ref()
                            .and_then(|r| r.get("dir"))
                            .and_then(|d| d.as_str())
                            == Some("in");
                    if !keep {
                        return None;
                    }
                    let mut o = json!({ "fx": i.fx, "level": level, "hz": hz });
                    let obj = o.as_object_mut().unwrap();
                    if let Some(rate) = &i.rate {
                        obj.insert("rate".into(), rate_to_json(rate));
                    }
                    if let Some(run) = run {
                        obj.insert("run".into(), run);
                    }
                    Some(o)
                })
                .collect();
            let fade = rt.base.as_ref().and_then(|b| {
                let sp_ = self.show.spaces.get(id)?;
                let ms = base_duration(&self.show, sp_, Some(b)) * 1000.0;
                let left = (b.at + ms - now).round() as i64;
                if ms > 0.0 && left > 0 {
                    Some(json!({
                        "ms": ms.round() as i64,
                        "left": left,
                        "look": b.look,
                        "via": if b.via.is_empty() { "take" } else { &b.via },
                    }))
                } else {
                    None
                }
            });
            let programmer_fixtures: usize = {
                let mut set = std::collections::HashSet::new();
                for e in rt.programmer.iter().filter(|e| !e.out) {
                    set.insert(e.f.as_str());
                }
                set.len()
            };
            let fxgm = fxgm_level(rt, now);
            let bus: Vec<Value> = rt
                .bus
                .iter()
                .filter_map(|i| {
                    let rec_ = self.show.effects.get(&i.recipe)?;
                    let mut o = bus_status_row(rec_, i, now, fxgm);
                    let run = bus_run(rec_, i, now);
                    let level = o.get("level").and_then(|v| v.as_i64()).unwrap_or(0);
                    let keep = level > 0
                        || run
                            .as_ref()
                            .and_then(|r| r.get("dir"))
                            .and_then(|d| d.as_str())
                            == Some("in");
                    if !keep {
                        return None;
                    }
                    if let Some(run) = run {
                        o.as_object_mut().unwrap().insert("run".into(), run);
                    }
                    Some(o)
                })
                .collect();
            // New effects also show under FX, where the FX keys and the CLI look for them.
            let mut fx = fx;
            fx.extend(bus.iter().filter(|o| {
                o["recipe"].as_str().and_then(|id| self.show.effects.get(id)).is_some_and(|d| !d.is_legacy())
            }).map(|o| {
                let mut row = json!({ "fx": o["recipe"], "level": o["level"], "hz": o["hz"] });
                for k in ["rate", "run"] {
                    if let Some(v) = o.get(k) {
                        row[k] = v.clone();
                    }
                }
                row
            }));
            let mut st = json!({
                "look": rt.base.as_ref().and_then(|b| b.look.clone()),
                "overlays": overlays,
                "fx": fx,
                "bus": bus,
                "fxgm": fxgm.round() as i64,
                "gm": gm_level(rt, now).round() as i64,
                "blackout": rt.blackout,
                "safe": rt.safe,
                "onAir": rt.on_air,
                "manual": rt.manual.iter().filter(|e| !e.out).count(),
                "programmer": rt.programmer.iter().filter(|e| !e.out).count(),
                "programmerFixtures": programmer_fixtures,
                "onStage": !rt.programmer.is_empty() && !rt.on_air,
                "parked": rt.parked.iter().map(|e| e.f.as_str()).collect::<std::collections::HashSet<_>>().len(),
                "talentAssign": rt.talent_assign.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<String, Value>>(),
                "talentRecent": rt.talent_recent.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<String, Value>>(),
            });
            if let Some(fade) = fade {
                st.as_object_mut().unwrap().insert("fade".into(), fade);
            }
            out.insert(id.clone(), st);
        }
        out
    }

    pub(super) fn spaces_of(&self, space: &str) -> Vec<String> {
        if space == "all" {
            // The show's order (Node walks its runtime object, which is built in that order).
            let mut v: Vec<String> = self.show.spaces.keys().filter(|k| self.runtime.spaces.contains_key(*k)).cloned().collect();
            v.extend(self.runtime.spaces.keys().filter(|k| !self.show.spaces.contains_key(*k)).cloned());
            v
        } else {
            vec![space.to_string()]
        }
    }

    fn snapshot(&self, space: &str, now: f64) -> SpaceState {
        let sp_ = &self.show.spaces[space];
        let rt = self.runtime.spaces.get(space).cloned().unwrap_or_default();
        base_state(&self.show, sp_, rt.base.as_ref(), now)
    }

    /// Execute a playback command (`op` in JSON).
    pub fn exec(&mut self, cmd: &Value) -> ExecResult {
        let at = self.now();
        let op = cmd.get("op").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(problem) = super::layers::check_layers(&self.show, cmd).or_else(|| check_playback(&self.show, cmd)) {
            return fail(problem.to_uppercase());
        }
        let r = match op {
            "fire" => {
                let look = cmd.get("look").and_then(|v| v.as_str()).unwrap_or("");
                let fade = cmd.get("fade").and_then(|v| v.as_f64());
                self.fire(look, at, fade)
            }
            "overlay" => {
                let on = cmd.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
                let overlay = cmd.get("overlay").and_then(|v| v.as_str()).unwrap_or("");
                if on {
                    self.overlay_on(overlay, at)
                } else {
                    self.overlay_off(overlay, at)
                }
            }
            "release" => {
                let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("");
                for s in self.spaces_of(space) {
                    self.release(&s, at);
                }
                ok_msg(format!("RELEASED {}", space.to_uppercase()))
            }
            "back" => self.back(cmd, at),
            "panic" => {
                let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
                let on = cmd.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
                for s in self.spaces_of(space) {
                    let rt = self.rt(&s);
                    rt.safe = on;
                    if on { rt.talent_assign.clear(); rt.talent_at.clear(); }
                }
                ok_msg(format!(
                    "SAFE {} {}",
                    if on { "ON" } else { "OFF" },
                    space.to_uppercase()
                ))
            }
            "gm" => {
                let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
                let level = cmd.get("level").and_then(|v| v.as_f64()).unwrap_or(100.0);
                let time = cmd.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0);
                for s in self.spaces_of(space) {
                    let from = {
                        let rt = self.runtime.spaces.get(&s).cloned().unwrap_or_default();
                        gm_level(&rt, at)
                    };
                    let rt = self.rt(&s);
                    rt.gm = Some(GmRec {
                        from,
                        level,
                        at,
                        time,
                    });
                }
                ok_msg(format!("GM {level} {}", space.to_uppercase()))
            }
            "blackout" => {
                let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
                let on = cmd.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
                for s in self.spaces_of(space) {
                    self.rt(&s).blackout = on;
                }
                ok_msg(format!(
                    "BLACKOUT {} {}",
                    if on { "ON" } else { "OFF" },
                    space.to_uppercase()
                ))
            }
            "onair" => {
                let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
                let on = cmd.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
                for s in self.spaces_of(space) {
                    let rt = self.rt(&s);
                    rt.on_air = on;
                    if !on { rt.talent_assign.clear(); rt.talent_at.clear(); }
                }
                ok_msg(format!(
                    "{} {}",
                    if on { "ON AIR" } else { "OFF AIR" },
                    space.to_uppercase()
                ))
            }
            "fx" => {
                let on = cmd.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
                let id = cmd.get("fx").and_then(|v| v.as_str()).unwrap_or("");
                if on {
                    if !self.show.fx.contains_key(id) && self.show.effects.contains_key(id) {
                        self._bus_on(&json!({ "recipe": id }), "FX", at)
                    } else {
                        self._fx_on(id, at)
                    }
                } else if id == "all" {
                    let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
                    let what = format!("FX {}", up(space));
                    let fx = self._fx_off(&json!({ "fx": "all", "space": space }), at);
                    let bus = self._bus_off(&json!({ "recipe": "all", "space": space }), "FX", at);
                    if fx.ok && !fx.ignored || bus.ok && !bus.ignored {
                        ok_msg(format!("{what} OFF"))
                    } else {
                        ok_ignored(format!("{what} NOT RUNNING"))
                    }
                } else if !self.show.fx.contains_key(id) && self.show.effects.contains_key(id) {
                    self._bus_off(&json!({ "recipe": id }), "FX", at)
                } else {
                    self._fx_off(cmd, at)
                }
            }
            "fxrate" => self._fx_rate(cmd, at),
            "bus" => {
                let on = cmd.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
                if on {
                    self._bus_on(cmd, "BUS", at)
                } else {
                    self._bus_off(cmd, "BUS", at)
                }
            }
            "fxgm" => {
                let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
                let level = cmd.get("level").and_then(|v| v.as_f64()).unwrap_or(100.0);
                let time = cmd.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0);
                for s in self.spaces_of(space) {
                    let from = {
                        let rt = self.runtime.spaces.get(&s).cloned().unwrap_or_default();
                        fxgm_level(&rt, at)
                    };
                    let rt = self.rt(&s);
                    rt.fxgm = Some(GmRec {
                        from,
                        level,
                        at,
                        time,
                    });
                }
                ok_msg(format!("FXGM {level} {}", space.to_uppercase()))
            }
            "buskill" => self._bus_kill(cmd, at),
            "set" => self.op_set(cmd, at),
            "clear" => self.op_clear(cmd, at),
            "parked" => self.op_parked(cmd),
            "talent" => self._talent(cmd),
            "reset" => self._reset(cmd, at),
            other => fail(format!("UNKNOWN OP {}", other.to_uppercase())),
        };
        if r.ok && !r.ignored {
            self.runtime.seq += 1;
        }
        r
    }

    fn fire(&mut self, look_id: &str, now: f64, fade: Option<f64>) -> ExecResult {
        let Some(lk_) = self.show.looks.get(look_id).cloned() else {
            return fail(format!("NO LOOK {look_id}"));
        };
        let snap = self.snapshot(&lk_.space, now);
        let clear_manual = self
            .show
            .spaces
            .get(&lk_.space)
            .map(|s| s.manual_on_take != "keep")
            .unwrap_or(true);
        // A look change releases overlays, FX and talent from the first frame of its fade. Re-taking the live look
        // releases everything, flagged or not.
        let retake = self.rt_ref(&lk_.space).and_then(|rt| rt.base.as_ref()).and_then(|b| b.look.as_deref()) == Some(look_id);
        let auto = self.cur_auto;
        let fade_len = self.look_fade(&lk_, fade);
        let (n_ov, n_fx, n_tal) = self.release_layers(&lk_.space, now, retake, auto, fade_len);
        // A new look leaves effects running; re-taking the live one stops them.
        let n_fx = n_fx + self.release_effects(&lk_.space, now, retake);
        let rt = self.rt(&lk_.space);
        rt.prev = Some(rt.base.as_ref().and_then(|b| b.look.clone()));
        rt.base = Some(BaseRec {
            look: Some(look_id.into()),
            at: now,
            from: Some(snap),
            fade,
            via: "take".into(),
        });
        if clear_manual {
            rt.manual.clear();
        }
        rt.auto_take_at = auto.then_some(now);
        let rel = if n_ov + n_fx + n_tal > 0 { format!(" \u{b7} RELEASED {n_ov} OVL {n_fx} FX {n_tal} TALENT") } else { String::new() };
        ok_msg(format!("TAKE {}{rel}", lk_.name.to_uppercase()))
    }

    /// Seconds a look change fades over: the command's, else the look's intensity time, else the space's (down time).
    fn look_fade(&self, lk_: &super::show::Look, cmd_fade: Option<f64>) -> f64 {
        use super::params::TimingVal;
        if let Some(f) = cmd_fade { return f.max(0.0); }
        let val = |t: &TimingVal| match t { TimingVal::Sec(v) => Some(*v), TimingVal::Split { up, down } => down.or(*up), TimingVal::Missing => None };
        lk_.timing.as_ref().and_then(|t| val(&t.intensity))
            .or_else(|| self.show.spaces.get(&lk_.space).and_then(|s| val(&s.fade.intensity)))
            .unwrap_or(0.0).max(0.0)
    }

    /// What a look change lets go of: overlays and FX (not `survive`, and not kept surface hits when automation did the
    /// take), and every talent assignment. `all` ignores both exceptions. Returns (overlays, FX, talent) released.
    fn release_layers(&mut self, space: &str, now: f64, all: bool, auto: bool, fade: f64) -> (usize, usize, usize) {
        let keep_hits = auto && self.manual_after_auto && !all;
        let (ovs, fxs): (Vec<(usize, f64)>, Vec<(usize, f64)>) = {
            let Some(rt) = self.runtime.spaces.get(space) else { return (0, 0, 0) };
            let kept = |is_fx: bool, id: &str, at: f64| keep_hits && rt.kept.iter().any(|(f, i, a)| *f == is_fx && i == id && *a == at as u64);
            let ovs = rt.overlays.iter().enumerate()
                .filter(|(_, i)| i.rel.is_none())
                .filter(|(_, i)| match self.show.overlays.get(&i.overlay) { Some(o) => (all || !o.survive) && !kept(false, &i.overlay, i.at), None => true })
                .map(|(idx, i)| (idx, self.show.overlays.get(&i.overlay).and_then(|o| overlay_release_at(o, i)).unwrap_or(now).min(now)))
                .collect();
            let fxs = rt.fx.iter().enumerate()
                .filter(|(_, i)| i.rel.is_none())
                .filter(|(_, i)| match self.show.fx.get(&i.fx) { Some(x) => (all || !x.survive) && !kept(true, &i.fx, i.at), None => true })
                .map(|(idx, i)| (idx, self.show.fx.get(&i.fx).and_then(|x| fx_release_at(x, i)).unwrap_or(now).min(now)))
                .collect();
            (ovs, fxs)
        };
        let rt = self.rt(space);
        for (idx, r) in &ovs { if let Some(i) = rt.overlays.get_mut(*idx) { i.rel = Some(*r); i.out = Some(fade); } }
        for (idx, r) in &fxs { if let Some(i) = rt.fx.get_mut(*idx) { i.rel = Some(*r); i.out = Some(fade); } }
        let tal = rt.talent_assign.len();
        rt.talent_assign.clear();
        rt.talent_at.clear();
        if !auto { rt.kept.clear(); }
        (ovs.len(), fxs.len(), tal)
    }

    /// After a surface command: overlays and FX it started within 2 s of an automation take stay through automation
    /// look changes (MANUAL AFTER AUTO).
    fn keep_surface_hits(&mut self, now: f64) {
        if !self.manual_after_auto { return; }
        for rt in self.runtime.spaces.values_mut() {
            let Some(t) = rt.auto_take_at else { continue };
            if now - t > 2000.0 { continue; }
            let mut add: Vec<(bool, String, u64)> = rt.overlays.iter().filter(|i| i.at >= t && i.rel.is_none()).map(|i| (false, i.overlay.clone(), i.at as u64))
                .chain(rt.fx.iter().filter(|i| i.at >= t && i.rel.is_none()).map(|i| (true, i.fx.clone(), i.at as u64))).collect();
            add.retain(|k| !rt.kept.contains(k));
            rt.kept.extend(add);
        }
    }

    fn release(&mut self, space: &str, now: f64) {
        let snap = self.snapshot(space, now);
        let (rel_overlays, rel_fx): (Vec<(usize, f64)>, Vec<(usize, f64)>) = {
            let rt = self.runtime.spaces.get(space);
            let Some(rt) = rt else {
                return;
            };
            let overlays = rt
                .overlays
                .iter()
                .enumerate()
                .filter(|(_, i)| i.rel.is_none())
                .map(|(idx, i)| {
                    let r = self
                        .show
                        .overlays
                        .get(&i.overlay)
                        .and_then(|ov_| overlay_release_at(ov_, i))
                        .unwrap_or(now);
                    (idx, r.min(now))
                })
                .collect();
            let fx = rt
                .fx
                .iter()
                .enumerate()
                .filter(|(_, i)| i.rel.is_none())
                .map(|(idx, i)| {
                    let r = self
                        .show
                        .fx
                        .get(&i.fx)
                        .and_then(|fx_def| fx_release_at(fx_def, i))
                        .unwrap_or(now);
                    (idx, r.min(now))
                })
                .collect();
            (overlays, fx)
        };
        let rt = self.rt(space);
        rt.prev = Some(rt.base.as_ref().and_then(|b| b.look.clone()));
        rt.base = Some(BaseRec {
            look: None,
            at: now,
            from: Some(snap),
            fade: None,
            via: "release".into(),
        });
        for (idx, r) in rel_overlays {
            if let Some(i) = rt.overlays.get_mut(idx) {
                i.rel = Some(r);
            }
        }
        for (idx, r) in rel_fx {
            if let Some(i) = rt.fx.get_mut(idx) {
                i.rel = Some(r);
            }
        }
        rt.manual.clear();
        rt.programmer.clear();
        rt.talent_assign.clear();
        rt.talent_at.clear();
        rt.kept.clear();
        self.release_effects(space, now, true);
    }

    fn back(&mut self, cmd: &Value, now: f64) -> ExecResult {
        let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
        let spaces: Vec<_> = self
            .spaces_of(space)
            .into_iter()
            .filter(|s| self.runtime.spaces.get(s).and_then(|rt| rt.prev.as_ref()).is_some())
            .collect();
        if spaces.is_empty() {
            return fail("NOTHING TO GO BACK TO");
        }
        let fade_cmd = cmd.get("fade").and_then(|v| v.as_f64());
        let mut names = Vec::new();
        for s in spaces {
            let snap = self.snapshot(&s, now);
            let to = self.runtime.spaces.get(&s).and_then(|rt| rt.prev.clone()).flatten();
            let back_fade = self
                .show
                .spaces
                .get(&s)
                .map(|sp| sp.back_fade)
                .unwrap_or(2.0);
            let name = match &to {
                Some(id) => self
                    .show
                    .looks
                    .get(id)
                    .map(|lk_| lk_.name.to_uppercase())
                    .unwrap_or_else(|| id.to_uppercase()),
                None => format!("HOME {}", s.to_uppercase()),
            };
            let auto = self.cur_auto;
            self.release_layers(&s, now, false, auto, fade_cmd.unwrap_or(back_fade));
            // Back to an empty stage releases the look, so effects go with it.
            self.release_effects(&s, now, to.is_none());
            let rt = self.rt(&s);
            rt.prev = Some(rt.base.as_ref().and_then(|b| b.look.clone()));
            rt.base = Some(BaseRec {
                look: to,
                at: now,
                from: Some(snap),
                fade: Some(fade_cmd.unwrap_or(back_fade)),
                via: "back".into(),
            });
            names.push(name);
        }
        ok_msg(format!("BACK TO {}", names.join(", ")))
    }

    fn overlay_on(&mut self, overlay_id: &str, now: f64) -> ExecResult {
        let Some(ov_) = self.show.overlays.get(overlay_id).cloned() else {
            return fail(format!("NO OVERLAY {overlay_id}"));
        };
        // exclusive group: release others with same exclusive name
        if let Some(ex) = &ov_.exclusive {
            let space = ov_.space.clone();
            let to_release: Vec<String> = self
                .rt_ref(&space)
                .map(|rt| {
                    rt.overlays
                        .iter()
                        .filter(|i| {
                            i.overlay != overlay_id
                                && self
                                    .show
                                    .overlays
                                    .get(&i.overlay)
                                    .and_then(|o| o.exclusive.as_ref())
                                    == Some(ex)
                        })
                        .map(|i| i.overlay.clone())
                        .collect()
                })
                .unwrap_or_default();
            for id in to_release {
                self.overlay_off(&id, now);
            }
        }
        let up = ov_.name.to_uppercase();
        let rt = self.rt(&ov_.space);
        let live: Vec<OverlayInst> = rt.overlays.iter().filter(|i| i.overlay == overlay_id && !overlay_done(&ov_, i, now)).cloned().collect();
        let max_level = |l: &[OverlayInst]| l.iter().map(|i| overlay_level(&ov_, i, now)).fold(0.0, f64::max);
        let same = |i: &OverlayInst| i.overlay == overlay_id && !overlay_done(&ov_, i, now);
        if let Some(hit) = &ov_.hit {
            if !live.is_empty() && hit.retrigger == "ignore" {
                return ExecResult { ok: true, message: format!("{up} ALREADY RUNNING"), ignored: true, ask: None };
            }
            let restart = !live.is_empty() && hit.retrigger == "restart";
            let p0 = if restart { max_level(&live) } else { 0.0 };
            if restart {
                rt.overlays.retain(|i| !same(i));
            }
            rt.overlays.push(OverlayInst { overlay: overlay_id.into(), at: now, p0, rel: None, out: None });
            return ok_msg(format!("HIT {up}"));
        }
        if live.iter().any(|i| i.rel.is_none()) {
            return ExecResult { ok: true, message: format!("{up} ALREADY IN"), ignored: true, ask: None };
        }
        let p0 = max_level(&live);
        rt.overlays.retain(|i| !same(i));
        rt.overlays.push(OverlayInst { overlay: overlay_id.into(), at: now, p0, rel: None, out: None });
        ok_msg(format!("OVERLAY {up} IN"))
    }

    fn overlay_off(&mut self, overlay_id: &str, now: f64) -> ExecResult {
        let Some(ov_) = self.show.overlays.get(overlay_id).cloned() else {
            return fail(format!("NO OVERLAY {overlay_id}"));
        };
        let up = ov_.name.to_uppercase();
        let rt = self.rt(&ov_.space);
        let mut found = false;
        for i in &mut rt.overlays {
            if i.overlay == overlay_id && i.rel.is_none() && !overlay_release_at(&ov_, i).map_or(false, |r| r <= now) {
                i.rel = Some(overlay_release_at(&ov_, i).unwrap_or(now).min(now));
                found = true;
            }
        }
        if found {
            ok_msg(format!("OVERLAY {up} OUT"))
        } else {
            ExecResult { ok: true, message: format!("{up} NOT IN"), ignored: true, ask: None }
        }
    }

    // ---- FX ----

    fn _fx_live(&self, id: &str, now: f64) -> Vec<FxInst> {
        let Some(fx_def) = self.show.fx.get(id) else {
            return vec![];
        };
        let Some(rt) = self.rt_ref(&fx_def.space) else {
            return vec![];
        };
        rt.fx
            .iter()
            .filter(|i| i.fx == id && !fx_done(Some(fx_def), i, now))
            .cloned()
            .collect()
    }

    fn _fx_on(&mut self, id: &str, now: f64) -> ExecResult {
        let Some(fx_def) = self.show.fx.get(id).cloned() else {
            return fail(format!("NO FX {id}"));
        };
        // Exclusive group: release others with the same exclusive name.
        if let Some(ex) = &fx_def.exclusive {
            let space = fx_def.space.clone();
            let id_owned = id.to_string();
            let to_rel: Vec<(usize, f64)> = self
                .rt_ref(&space)
                .map(|rt| {
                    rt.fx
                        .iter()
                        .enumerate()
                        .filter(|(_, i)| {
                            i.fx != id_owned
                                && i.rel.is_none()
                                && self
                                    .show
                                    .fx
                                    .get(&i.fx)
                                    .and_then(|o| o.exclusive.as_ref())
                                    == Some(ex)
                        })
                        .map(|(idx, i)| {
                            let r = self
                                .show
                                .fx
                                .get(&i.fx)
                                .and_then(|o| fx_release_at(o, i))
                                .unwrap_or(now);
                            (idx, r.min(now))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let rt = self.rt(&space);
            for (idx, r) in to_rel {
                if let Some(i) = rt.fx.get_mut(idx) {
                    if i.rel.is_none() {
                        i.rel = Some(r);
                    }
                }
            }
        }

        let live = self._fx_live(id, now);
        let run = live.iter().find(|i| {
            i.rel.is_none()
                && !(fx_release_at(&fx_def, i).is_some_and(|r| r <= now))
        });
        if run.is_some() {
            return ok_ignored(format!("FX {} ALREADY RUNNING", up(&fx_def.name)));
        }
        // Started again while fading out: come back from current level, same phase.
        let old = live.last();
        let p0 = old.map(|o| fx_level(&fx_def, o, now)).unwrap_or(0.0);
        let old_anchor = old.map(|o| o.anchor.clone());
        let old_rate = old.and_then(|o| o.rate.clone());

        // Drop finished-or-live instances of this id (Node: filter out `live`), then push new.
        let space = fx_def.space.clone();
        let id_owned = id.to_string();
        let x_for_done = fx_def.clone();
        let rt = self.rt(&space);
        rt.fx.retain(|i| {
            if i.fx != id_owned {
                return true;
            }
            fx_done(Some(&x_for_done), i, now)
        });
        let mut inst = FxInst {
            fx: id_owned,
            at: now,
            p0,
            rel: None,
            out: None,
            anchor: old_anchor.unwrap_or_else(|| FxAnchor {
                at: now,
                cycles: 0.0,
                hz: rate_hz(&fx_def, None),
            }),
            rate: None,
        };
        if let Some(rate) = old_rate {
            inst.rate = Some(rate);
        }
        rt.fx.push(inst);
        ok_msg(format!("FX {} ON", up(&fx_def.name)))
    }

    fn _fx_off(&mut self, cmd: &Value, now: f64) -> ExecResult {
        let fx_id = cmd.get("fx").and_then(|v| v.as_str()).unwrap_or("");
        let (space, what) = if fx_id == "all" {
            let space = cmd
                .get("space")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            (space.clone(), format!("FX {}", up(&space)))
        } else {
            let Some(fx_def) = self.show.fx.get(fx_id) else {
                return fail(format!("NO FX {fx_id}"));
            };
            (fx_def.space.clone(), format!("FX {}", up(&fx_def.name)))
        };

        let live_idxs: Vec<(usize, f64)> = self
            .rt_ref(&space)
            .map(|rt| {
                rt.fx
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| (fx_id == "all" || i.fx == fx_id) && i.rel.is_none())
                    .filter(|(_, i)| {
                        !self
                            .show
                            .fx
                            .get(&i.fx)
                            .and_then(|fx_def| fx_release_at(fx_def, i))
                            .is_some_and(|r| r <= now)
                    })
                    .map(|(idx, i)| {
                        let r = self
                            .show
                            .fx
                            .get(&i.fx)
                            .and_then(|fx_def| fx_release_at(fx_def, i))
                            .unwrap_or(now);
                        (idx, r.min(now))
                    })
                    .collect()
            })
            .unwrap_or_default();

        if live_idxs.is_empty() {
            return ok_ignored(format!("{what} NOT RUNNING"));
        }
        let rt = self.rt(&space);
        for (idx, r) in live_idxs {
            if let Some(i) = rt.fx.get_mut(idx) {
                if i.rel.is_none() {
                    i.rel = Some(r);
                }
            }
        }
        ok_msg(format!("{what} OFF"))
    }

    fn _fx_rate(&mut self, cmd: &Value, now: f64) -> ExecResult {
        let fx_id = cmd.get("fx").and_then(|v| v.as_str()).unwrap_or("");
        let Some(fx_def) = self.show.fx.get(fx_id).cloned() else {
            return self._effect_rate(cmd, fx_id, now);
        };
        let live = self._fx_live(fx_id, now);
        if live.is_empty() {
            return fail(format!("FX {} NOT RUNNING", up(&fx_def.name)));
        }

        let rate_v = cmd.get("rate");
        let clear = rate_v.is_none() || rate_v.map(|v| v.is_null()).unwrap_or(false);
        let override_rate = if clear {
            None
        } else {
            let Some(spec) = rate_v.and_then(RateSpec::from_json) else {
                return fail("RATE MUST BE { HZ }, { BPM } OR { PERIOD }");
            };
            Some(spec)
        };

        let hz = rate_hz(&fx_def, override_rate.as_ref());
        if hz <= 0.0 {
            return fail("HZ MUST BE ABOVE 0");
        }
        if let Some(r) = &override_rate {
            let bad = r.hz.map(|n| n <= 0.0).unwrap_or(false)
                || r.bpm.map(|n| n <= 0.0).unwrap_or(false)
                || r.period.map(|n| n <= 0.0).unwrap_or(false);
            if bad {
                return fail("RATE MUST BE ABOVE 0");
            }
        }

        let space = fx_def.space.clone();
        let live_ats: Vec<f64> = live.iter().map(|i| i.at).collect();
        let rt = self.rt(&space);
        for i in &mut rt.fx {
            if i.fx != fx_id {
                continue;
            }
            if !live_ats.iter().any(|at| (*at - i.at).abs() < 1e-9) {
                continue;
            }
            i.anchor = reanchor(i, now, hz);
            if clear {
                i.rate = None;
            } else {
                i.rate = override_rate.clone();
            }
        }

        let msg = if clear {
            format!("FX {} RATE FROM SHOW", up(&fx_def.name))
        } else {
            let rounded = (hz * 1000.0).round() / 1000.0;
            format!("FX {} RATE {rounded} HZ", up(&fx_def.name))
        };
        ok_msg(msg)
    }

    // ---- live effects bus ----
    fn _bus_live(&self, recipe: &str, now: f64) -> Vec<BusInst> {
        let Some(rec_) = self.show.effects.get(recipe) else {
            return vec![];
        };
        let Some(rt) = self.rt_ref(&rec_.space) else {
            return vec![];
        };
        rt.bus
            .iter()
            .filter(|i| i.recipe == recipe && !bus_done(Some(rec_), i, now))
            .cloned()
            .collect()
    }

    fn _bus_on(&mut self, cmd: &Value, word: &str, now: f64) -> ExecResult {
        let recipe = cmd.get("recipe").and_then(|v| v.as_str()).unwrap_or("");
        let Some(rec_) = self.show.effects.get(recipe).cloned() else {
            return fail(format!("NO {} {recipe}", if word == "FX" { "FX" } else { "BUS RECIPE" }));
        };
        let level_opt = cmd.get("level").and_then(|v| v.as_f64());
        let exclusive = rec_.exclusive.clone();
        let space = rec_.space.clone();
        let name = rec_.name.clone();

        if let Some(ex) = &exclusive {
            let idxs: Vec<(usize, f64)> = self
                .rt_ref(&space)
                .map(|rt| {
                    rt.bus
                        .iter()
                        .enumerate()
                        .filter(|(_, i)| {
                            i.recipe != recipe
                                && self
                                    .show
                                    .effects
                                    .get(&i.recipe)
                                    .and_then(|o| o.exclusive.as_ref())
                                    == Some(ex)
                        })
                        .map(|(idx, i)| {
                            let r = self
                                .show
                                .effects
                                .get(&i.recipe)
                                .and_then(|o| bus_release_at(o, i))
                                .unwrap_or(now);
                            (idx, r.min(now))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let rt = self.rt(&space);
            for (idx, r) in idxs {
                if let Some(i) = rt.bus.get_mut(idx) {
                    if i.rel.is_none() {
                        i.rel = Some(r);
                    }
                }
            }
        }

        let restart = rec_.is_one_shot();
        let live = self._bus_live(recipe, now);
        if let Some(run) = live.iter().find(|i| {
            !restart && i.rel.is_none() && !bus_release_at(&rec_, i).is_some_and(|r| r <= now)
        }) {
            if let Some(level) = level_opt {
                let id = run.id.clone();
                let rt = self.rt(&space);
                if let Some(i) = rt.bus.iter_mut().find(|i| i.id == id) {
                    i.level = level;
                }
                return ok_msg(format!("{word} {} LEVEL {level}", up(&name)));
            }
            return ok_ignored(format!("{word} {} ALREADY RUNNING", up(&name)));
        }

        let old = if restart { None } else { live.last().cloned() };
        let p0 = old
            .as_ref()
            .map(|o| bus_inst_level(&rec_, o, now))
            .unwrap_or(0.0);
        let live_ids: Vec<String> = live.iter().map(|i| i.id.clone()).collect();
        let rt = self.rt(&space);
        rt.bus.retain(|i| !live_ids.contains(&i.id));
        rt.bus_seq += 1;
        let inst = BusInst {
            id: rt.bus_seq.to_string(),
            recipe: recipe.to_string(),
            at: now,
            p0,
            rel: None,
            anchor: old
                .as_ref()
                .map(|o| o.anchor.clone())
                .unwrap_or_else(|| FxAnchor {
                    at: now,
                    cycles: 0.0,
                    hz: bus_rate_hz(&rec_, None),
                }),
            rate: old.as_ref().and_then(|o| o.rate.clone()),
            level: level_opt.unwrap_or(rec_.level),
        };
        rt.bus.push(inst);
        ok_msg(format!("{word} {} ON", up(&name)))
    }

    fn _bus_off(&mut self, cmd: &Value, word: &str, now: f64) -> ExecResult {
        let recipe = cmd.get("recipe").and_then(|v| v.as_str()).unwrap_or("");
        let cut = cmd.get("cut").and_then(|v| v.as_bool()).unwrap_or(false);
        let (spaces, what): (Vec<String>, String) = if recipe == "all" {
            let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("all");
            (self.spaces_of(space), format!("{word} {}", up(space)))
        } else {
            let Some(rec_) = self.show.effects.get(recipe) else {
                return fail(format!("NO {} {recipe}", if word == "FX" { "FX" } else { "BUS RECIPE" }));
            };
            (
                vec![rec_.space.clone()],
                format!("{word} {}", up(&rec_.name)),
            )
        };

        let mut hit = 0;
        for space in spaces {
            let live_idxs: Vec<(usize, f64)> = self
                .rt_ref(&space)
                .map(|rt| {
                    rt.bus
                        .iter()
                        .enumerate()
                        .filter(|(_, i)| (recipe == "all" || i.recipe == recipe) && i.rel.is_none())
                        .filter(|(_, i)| {
                            !self
                                .show
                                .effects
                                .get(&i.recipe)
                                .and_then(|rec_| bus_release_at(rec_, i))
                                .is_some_and(|r| r <= now)
                        })
                        .map(|(idx, i)| {
                            let r = self
                                .show
                                .effects
                                .get(&i.recipe)
                                .and_then(|rec_| bus_release_at(rec_, i))
                                .unwrap_or(now);
                            (idx, r.min(now))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if live_idxs.is_empty() {
                continue;
            }
            hit += 1;
            let rt = self.rt(&space);
            if cut {
                let drop: std::collections::HashSet<usize> =
                    live_idxs.iter().map(|(idx, _)| *idx).collect();
                let mut kept = Vec::new();
                for (idx, i) in rt.bus.iter().enumerate() {
                    if !drop.contains(&idx) {
                        kept.push(i.clone());
                    }
                }
                rt.bus = kept;
            } else {
                for (idx, r) in live_idxs {
                    if let Some(i) = rt.bus.get_mut(idx) {
                        if i.rel.is_none() {
                            i.rel = Some(r);
                        }
                    }
                }
            }
        }
        if hit == 0 {
            return ok_ignored(format!("{what} NOT RUNNING"));
        }
        ok_msg(format!("{what} {}", if cut { "CUT" } else { "OFF" }))
    }

    /// RATE FX on an effect: re-anchor what is running so it does not jump.
    fn _effect_rate(&mut self, cmd: &Value, id: &str, now: f64) -> ExecResult {
        let Some(def) = self.show.effects.get(id).cloned() else {
            return fail(format!("NO FX {id}"));
        };
        let live = self._bus_live(id, now);
        if live.is_empty() {
            return fail(format!("FX {} NOT RUNNING", up(&def.name)));
        }
        let new_rate = match cmd.get("rate").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => match RateSpec::from_json(v) {
                Some(spec) => Some(spec),
                None => return fail("RATE MUST BE { HZ }, { BPM } OR { PERIOD }"),
            },
        };
        let hz = bus_rate_hz(&def, new_rate.as_ref());
        if !(hz > 0.0 && hz.is_finite()) {
            return fail("RATE MUST BE ABOVE 0");
        }
        let ids: Vec<String> = live.iter().map(|i| i.id.clone()).collect();
        let rt = self.rt(&def.space);
        for i in rt.bus.iter_mut().filter(|i| ids.contains(&i.id)) {
            i.anchor = bus_reanchor(i, now, hz);
            i.rate = new_rate.clone();
        }
        if new_rate.is_none() {
            ok_msg(format!("FX {} RATE FROM SHOW", up(&def.name)))
        } else {
            ok_msg(format!("FX {} RATE {} HZ", up(&def.name), (hz * 1000.0).round() / 1000.0))
        }
    }

    /// Release running effects in a space; `every` false takes only those marked stopOnTake.
    fn release_effects(&mut self, space: &str, now: f64, every: bool) -> usize {
        let show = &self.show;
        let Some(rt) = self.runtime.spaces.get_mut(space) else { return 0 };
        let mut n = 0;
        for i in rt.bus.iter_mut().filter(|i| i.rel.is_none()) {
            let Some(def) = show.effects.get(&i.recipe) else { continue };
            if !(every || def.stop_on_take) {
                continue;
            }
            i.rel = Some(bus_release_at(def, i).unwrap_or(now).min(now));
            n += 1;
        }
        n
    }

    fn _bus_kill(&mut self, cmd: &Value, _now: f64) -> ExecResult {
        let id = cmd.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() {
            return fail("BUSKILL NEEDS AN INSTANCE OR RECIPE ID");
        }
        let spaces = match cmd.get("space").and_then(|v| v.as_str()) {
            Some(sp) => self.spaces_of(sp),
            None => self.runtime.spaces.keys().cloned().collect(),
        };
        let mut hit = 0;
        for space in spaces {
            let rt = self.rt(&space);
            let before = rt.bus.len();
            rt.bus.retain(|i| i.id != id && i.recipe != id);
            if rt.bus.len() != before {
                hit += 1;
            }
        }
        if hit == 0 {
            return ok_ignored(format!("BUS {} NOT RUNNING", up(id)));
        }
        ok_msg(format!("KILL BUS {}", up(id)))
    }
}

const PLAYBACK_OPS_ALL: [&str; 14] = ["fire", "overlay", "release", "back", "fx", "fxrate", "bus", "fxgm", "buskill", "panic", "gm", "blackout", "onair", "talent"];
const OTHER_OPS: [&str; 21] = ["effect", "set", "clear", "parked", "reset", "record", "delete", "copy", "move", "label", "fields", "convert", "lookchannel", "lookchannels", "config", "home", "palvalue", "place", "recipe", "undo", "redo"];

/// What is wrong with a trigger's command (a RossTalk line, a GPI, a closure), if anything: playback commands only.
pub fn check_trigger(show: &Show, cmd: &Value) -> Option<String> {
    let Some(_) = cmd.as_object() else { return Some("command is not an object".into()) };
    let op = cmd.get("op");
    let name = op.and_then(|o| o.as_str());
    match name {
        Some(n) if PLAYBACK_OPS_ALL.contains(&n) => check_playback(show, cmd),
        Some(n) if OTHER_OPS.contains(&n) => Some(format!("\"{n}\" is not a playback command")),
        Some(n) => Some(format!("unknown op \"{n}\"")),
        None => Some(format!("unknown op \"{}\"", match op { None | Some(Value::Null) => "undefined".to_string(), Some(o) => o.to_string() })),
    }
}

/// Node `checkCommand` for the playback ops: what is wrong with a command before it runs, if anything.
fn check_playback(show: &Show, cmd: &Value) -> Option<String> {
    let op = cmd.get("op").and_then(|v| v.as_str()).unwrap_or("");
    let text = |k: &str| cmd.get(k).and_then(|v| v.as_str()).map(String::from).or_else(|| cmd.get(k).filter(|v| !v.is_null()).map(|v| v.to_string()));
    let sp = cmd.get("space").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    let space = |allow_all: bool| -> Option<String> {
        let s = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("");
        if allow_all && s == "all" { None } else if show.spaces.contains_key(s) { None } else { Some(format!("no space \"{s}\"")) }
    };
    let num01 = |k: &str, lo: f64, hi: f64, msg: &str| -> Option<String> {
        match cmd.get(k) { None | Some(Value::Null) => None, Some(v) => match v.as_f64() { Some(n) if n >= lo && n <= hi => None, _ => Some(msg.into()) } }
    };
    let in_space = |kind: &str, id: &str, owner: &str| -> Option<String> {
        match sp { Some(s) if s != owner => Some(format!("{kind} \"{id}\" is in space {owner}, not {s}")), _ => None }
    };
    let secs = |k: &str, msg: &str| -> Option<String> {
        match cmd.get(k) { None | Some(Value::Null) => None, Some(v) => match v.as_f64() { Some(n) if n >= 0.0 => None, _ => Some(msg.into()) } }
    };
    match op {
        "fire" => {
            let id = text("look").unwrap_or_default();
            let Some(lk_) = show.looks.get(&id) else { return Some(format!("no look \"{id}\"")) };
            in_space("look", &id, &lk_.space).or_else(|| secs("fade", "fade must be seconds, 0 or more"))
        }
        "overlay" => {
            let id = text("overlay").unwrap_or_default();
            let Some(ov_) = show.overlays.get(&id) else { return Some(format!("no overlay \"{id}\"")) };
            in_space("overlay", &id, &ov_.space)
        }
        "release" | "panic" | "blackout" => space(true),
        "fx" => {
            let id = text("fx").unwrap_or_default();
            if id == "all" {
                return if cmd.get("on").and_then(|v| v.as_bool()) == Some(false) { space(true) } else { Some("only a stop can name all FX".into()) };
            }
            let Some(owner) = show.fx.get(&id).map(|x| &x.space).or_else(|| show.effects.get(&id).map(|e| &e.space)) else { return Some(format!("no FX \"{id}\"")) };
            in_space("FX", &id, owner)
        }
        "fxrate" => {
            let id = text("fx").unwrap_or_default();
            let Some(owner) = show.fx.get(&id).map(|x| &x.space).or_else(|| show.effects.get(&id).map(|e| &e.space)) else { return Some(format!("no FX \"{id}\"")) };
            in_space("FX", &id, owner)
        }
        "bus" => {
            let id = text("recipe").unwrap_or_default();
            if id == "all" {
                return if cmd.get("on").and_then(|v| v.as_bool()) == Some(false) { space(true) } else { Some("only a stop can name all bus recipes".into()) };
            }
            let Some(def) = show.effects.get(&id) else { return Some(format!("no bus recipe \"{id}\"")) };
            in_space("bus recipe", &id, &def.space).or_else(|| num01("level", 0.0, 1.0, "bus level must be 0..1"))
        }
        "fxgm" => space(true)
            .or_else(|| num01("level", 0.0, 100.0, "fxgm level must be 0..100").or_else(|| cmd.get("level").filter(|v| v.is_number()).is_none().then(|| "fxgm level must be 0..100".to_string())))
            .or_else(|| secs("time", "time must be seconds")),
        "gm" => space(true)
            .or_else(|| num01("level", 0.0, 100.0, "gm level must be 0..100").or_else(|| cmd.get("level").filter(|v| v.is_number()).is_none().then(|| "gm level must be 0..100".to_string())))
            .or_else(|| secs("time", "time must be seconds")),
        "back" => space(true).or_else(|| secs("fade", "fade must be seconds, 0 or more")),
        "onair" => space(true).or_else(|| cmd.get("on").and_then(|v| v.as_bool()).is_none().then(|| "onair needs on: true or false".to_string())),
        "talent" => space(false).or_else(|| {
            if cmd.get("position").and_then(|v| v.as_str()).map_or(true, |p| p.trim().is_empty()) { return Some("talent needs a position".into()); }
            match cmd.get("person") { None | Some(Value::Null) | Some(Value::String(_)) => None, _ => Some("talent person must be a name or NONE".into()) }
        }),
        _ => None,
    }
}
