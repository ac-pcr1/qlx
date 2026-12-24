// QLX look engine: the resolver. A pure function from (compiled show, runtime state, time) to every fixture's
// parameters, per space. Nothing here keeps state, so a test, the standby copy and the live output all get
// the same answer from the same record.
//
// Order per space, bottom to top (reference design, AC 2026-12-06; GM under safe because nothing may dim the
// work light; live effects bus SPEC 2026-12-10):
//   1. home          the space's rest state (profile slot homes, the home palette, then the space's "home" block)
//   2. base look     absolute against home, faded from the state it started from
//   3. overlays      by priority, then start time; LTP crossfade or HTP intensity; hits run in, hold, out
//   4. effects and live bus: drawn by the engine, not here
//   5. talent        people-library trims on assigned positions (relative to look+overlays+FX)
//   7. manual        live operator fixes typed on RUN pages (cleared on TAKE unless the space keeps them)
//   8. programmer    typed on EDIT pages; reaches the stage only while the space is off air (AC, 12-06), but
//                    always shows in the preview (the stage map)
//   9. grand master  intensity only (bus rides under main GM)
//  10. safe          work light values, snap, nothing above them
// Then output.js applies trim and the profile and writes DMX.
import { classOf, lerpParam, progress, classTime, delayOf, isStrobe } from './params.js';
import { slotHome } from './profile.js';
import { nativeXy } from './colour.js';
import { applyTalentToState } from './talent.js';
import { EMITTERS } from './params.js';

const HS = new Set(['hue', 'sat']), CT = new Set(['cct', 'tint']), EM = new Set(EMITTERS), XY = new Set(['x', 'y']);
const cmOf = p => (HS.has(p) ? 'hs' : CT.has(p) ? 'cct' : EM.has(p) ? 'emit' : XY.has(p) ? 'xy' : null);

export function entryValue(show, e) {
  if (typeof e.v === 'number') return e.v;
  return show.presets[e.v.preset]?.values[e.f]?.[e.p];
}

// Write entries into a state { fixture: { param: value, _cm } }, absolute (LTP).
function applyEntries(show, state, entries) {
  for (const e of entries) {
    const v = entryValue(show, e);
    if (v == null) continue;
    const st = state[e.f] ||= {};
    st[e.p] = v;
    const cm = cmOf(e.p);
    if (cm) st._cm = cm;
  }
  return state;
}

// Home: every parameter of every fixture in the space at its rest value.
export function homeState(show, S) {
  const st = {};
  const pal = S.homePalette ? show.presets[S.homePalette]?.values : null;
  for (const id of S.fixtures) {
    const F = show.fixtures[id], o = st[id] = {}, hp = pal?.[id];
    for (const p of F.params) {
      if (p === 'x' || p === 'y') { if (hp?.[p] != null) { o[p] = hp[p]; o._cm = 'xy'; } continue; }   // xy only where the home palette sets it
      o[p] = hp?.[p] ?? slotHome(F.mode, p);
    }
  }
  return applyEntries(show, st, S.home);
}

const copy = st => Object.fromEntries(Object.entries(st).map(([k, v]) => [k, { ...v }]));

// The absolute state a base look asks for (null look = home).
export function lookTarget(show, S, lookId) {
  const st = homeState(show, S);
  const L = lookId ? show.looks[lookId] : null;
  return L ? applyEntries(show, st, L.entries) : st;
}

// The base layer now. base = { look, at, from, fade? } where from is the base-layer state when it was fired
// (a snapshot, so the fade is a pure function of the record) and fade overrides every class time.
export function baseState(show, S, base, now) {
  const target = lookTarget(show, S, base?.look ?? null);
  if (!base || !base.from) return target;
  const L = base.look ? show.looks[base.look] : null;
  const timing = base.fade != null ? { intensity: base.fade, color: base.fade, other: base.fade, delay: L?.timing?.delay ?? 0 } : L?.timing;
  const delay = delayOf(timing, S.fade);
  const out = {};
  for (const [f, tv] of Object.entries(target)) {
    const fv = base.from[f] || {};
    const o = out[f] = {};
    let moved = false;
    for (const [p, b] of Object.entries(tv)) {
      if (p === '_cm') continue;
      let a = fv[p] ?? b;
      // Into an xy colour from CCT or hue/sat: start from the xy the fixture showed.
      if (fv[p] == null && (p === 'x' || p === 'y')) { const n = nativeXy(fv); if (n) a = n[p === 'x' ? 0 : 1]; }
      const t = classTime(timing, S.fade, classOf(p), b > a);
      const k = progress(now, base.at, t, delay);
      if (k > 0) moved = true;
      o[p] = lerpParam(p, a, b, k);
    }
    const cm = moved ? tv._cm : fv._cm ?? tv._cm;
    if (cm) o._cm = cm;
  }
  return out;
}

// How long a base fade runs in all, delay included (seconds): the slowest class, up or down. For progress on
// the buttons (AC, Dec 6), not for levels, which go parameter by parameter.
export function baseDuration(show, S, base) {
  if (!base || !base.from) return 0;
  const L = base.look ? show.looks[base.look] : null;
  const timing = base.fade != null ? { intensity: base.fade, color: base.fade, other: base.fade, delay: L?.timing?.delay ?? 0 } : L?.timing;
  let t = 0;
  for (const cls of ['intensity', 'color', 'other']) for (const up of [true, false]) t = Math.max(t, classTime(timing, S.fade, cls, up) || 0);
  return (delayOf(timing, S.fade) || 0) + t;
}

// An overlay instance: { overlay, at, p0, rel }. p0 = level it started from (re-fired while still visible),
// rel = when it was released. A hit releases itself after in + hold.
export function overlayReleaseAt(O, inst) {
  if (inst.rel != null) return inst.rel;
  if (O.hit) return inst.at + ((1 - (inst.p0 || 0)) * O.in + O.hit.hold) * 1000;
  return null;
}
export function overlayLevel(O, inst, now) {
  const p0 = inst.p0 || 0;
  const pin = t => p0 + (1 - p0) * progress(t, inst.at, (1 - p0) * O.in);
  const r = overlayReleaseAt(O, inst);
  if (r == null || now < r) return pin(now);
  return pin(r) * (1 - progress(now, r, O.out));
}
export function overlayDone(O, inst, now) {
  const r = overlayReleaseAt(O, inst);
  return r != null && now >= r && progress(now, r, O.out) >= 1;
}

export const overlayOrder = (show, list) => [...list].sort((a, b) =>
  (show.overlays[a.overlay]?.priority ?? 0) - (show.overlays[b.overlay]?.priority ?? 0) || a.at - b.at);

function applyOverlays(show, state, insts, now) {
  for (const inst of overlayOrder(show, insts)) {
    const O = show.overlays[inst.overlay];
    if (!O) continue;
    const k = overlayLevel(O, inst, now);
    if (k <= 0) continue;
    for (const e of O.entries) {
      const v = entryValue(show, e);
      if (v == null) continue;
      const st = state[e.f] ||= {};
      const u = st[e.p] ?? 0;
      st[e.p] = O.merge === 'htp' && e.p === 'intensity' ? Math.max(u, v * k) : lerpParam(e.p, u, v, k);
      const cm = cmOf(e.p);
      if (cm) st._cm = cm;
    }
  }
}

// Grand master level now: gm = { level, from, at, time } (0..100), blackout forces 0.
export function gmLevel(rt, now) {
  if (rt?.blackout) return 0;
  const g = rt?.gm;
  if (!g) return 100;
  return lerpParam('intensity', g.from ?? g.level, g.level, progress(now, g.at ?? 0, g.time ?? 0));
}

// A manual or programmer entry: { f, p, v, at?, from?, t? }. v is the target (a number or { preset }); with a
// time t (seconds, or { up, down }) it fades from `from`, the value showing when it was typed.
export function layerValue(show, e, now) {
  const v = entryValue(show, e);
  if (v == null || e.from == null || e.t == null) return v;
  const t = typeof e.t === 'object' ? (v > e.from ? e.t.up ?? e.t.down : e.t.down ?? e.t.up) : e.t;
  return lerpParam(e.p, e.from, v, progress(now, e.at ?? 0, t ?? 0));
}
// A timed take-out (GROUP keys AT TIME 3) leaves the entry in the layer with out: true. It fades from `from` to
// whatever is underneath it now, so a TAKE during the fade is followed, then it is gone (Engine.tick drops it).
const outTime = (e, to) => (typeof e.t === 'object' ? (to > e.from ? e.t.up ?? e.t.down : e.t.down ?? e.t.up) : e.t);
export function layerOutDone(e, now) {
  if (!e.out) return false;
  const t = typeof e.t === 'object' ? Math.max(e.t.up ?? 0, e.t.down ?? 0) : e.t;
  return progress(now, e.at ?? 0, t ?? 0) >= 1;
}
function outValue(e, under, now) {
  const to = under ?? (e.p === 'intensity' ? 0 : null);
  if (to == null) return e.from;
  return lerpParam(e.p, e.from, to, progress(now, e.at ?? 0, outTime(e, to) ?? 0));
}
function applyLayer(show, st, entries, now) {
  for (const e of entries) {
    if (e.out) {
      if (layerOutDone(e, now)) continue;
      const o = st[e.f] ||= {};
      o[e.p] = outValue(e, o[e.p], now);
      continue;
    }
    const v = layerValue(show, e, now);
    if (v == null) continue;
    const o = st[e.f] ||= {};
    o[e.p] = v;
    const cm = cmOf(e.p);
    if (cm) o._cm = cm;
  }
}

// Is the programmer reaching the stage? (the amber ON STAGE badge)
export const programmerOnStage = rt => !!rt?.programmer?.length && !rt.onAir;

// One space: { fixture: { param: value, _cm } }.
//   preview: true   the stage map: the programmer shows even on air
//   masters: false  leave out GM, blackout and safe (RECORD ... STAGE)
//   fx: false       leave out running FX (RECORD ... STAGE and relative typing work from the still picture)
//   bus: false      leave out the live effects bus
export function resolveSpace(show, S, rt = {}, now = 0, { preview = false, masters = true } = {}) {
  const st = copy(baseState(show, S, rt.base, now));
  applyOverlays(show, st, rt.overlays || [], now);
  applyTalentToState(show, S, st, rt);
  if (rt.manual?.length) applyLayer(show, st, rt.manual, now);
  if (rt.programmer?.length && (preview || !rt.onAir)) applyLayer(show, st, rt.programmer, now);
  if (!masters) return st;
  const g = gmLevel(rt, now);
  if (g < 100) for (const o of Object.values(st)) if (o.intensity != null) o.intensity *= g / 100;
  if (rt.safe) applyEntries(show, st, S.safe);
  // Strobe lock (AC, Dec 6: "the last thing I want to do is have a strobing light"): unless the show allows
  // strobe, and always under SAFE, every strobe and shutter goes back to its profile home (open).
  if (rt.safe || show.output?.strobe !== 'allow') for (const o of Object.values(st)) for (const p of Object.keys(o)) if (isStrobe(p)) delete o[p];
  return st;
}

// Every space. runtime = { spaces: { id: { base, overlays, fx, bus, fxgm, manual, programmer, onAir, gm, blackout, safe } } }
export function resolve(show, runtime, now, opts) {
  const out = {};
  for (const S of Object.values(show.spaces)) out[S.id] = resolveSpace(show, S, runtime?.spaces?.[S.id], now, opts);
  return out;
}
