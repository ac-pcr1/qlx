// Where a light hangs and what it points at, between the show file and the viewer. No three.js and no page: plain
// numbers in, plain numbers out (test/viewer-positions.test.mjs).
//
// A show keeps fixtures.<id>.map = { x, y, trim?, aim?, target? }: x and y in % of the plan, trim in ft, aim in plan
// degrees, target [x %, y %, height ft]. target wins over aim; aim is still written, for a QLX that only knows aim.
// Scene: feet, x across, y up, z down the plan.
export const TALENT = 5.2;       // ft: face height, where an aim with no height of its own points
const AIM_OUT = 8;               // ft from the head to the aim point an angle alone gives
const isNum = v => typeof v === 'number' && Number.isFinite(v);
const r3 = v => Math.round(v * 1000) / 1000;

// The plan rectangle in feet. From a dropped-in model's rig.plan (k: its units to feet), else a floor sized by the rig.
export function planOf(count, rigPlan, k = 1, head = 14) {
  if (rigPlan) {
    const { min, max, trim } = rigPlan;
    return { W: (max[0] - min[0]) * k, D: (max[1] - min[1]) * k, cx: (max[0] + min[0]) / 2 * k, cz: (max[1] + min[1]) / 2 * k, head: isNum(trim) ? trim * k : head };
  }
  const W = Math.max(40, Math.sqrt(count) * 9);
  return { W, D: W * 0.75, cx: 0, cz: 0, head };
}
// A light with no position waits in a grid. Its place there goes by its order in the space, so placing one light does not
// shift the others. aside: past the front edge of a room whose own lights are placed, so the two never mix.
export function slotOf(k, count, aside) {
  const cols = Math.max(4, Math.ceil(Math.sqrt(count * 1.8))), rows = Math.max(1, Math.ceil(count / cols));
  return { x: 6 + (88 * ((k % cols) + 0.5)) / cols, y: (aside ? 108 : 8) + (84 * (Math.floor(k / cols) + 0.5)) / rows };
}
// A place in feet as a show map: how a pack's own positions become the starting point for edits.
export function mapFrom(pos, target, plan) {
  return withTarget({ x: r3(pctX(plan, pos[0])), y: r3(pctY(plan, pos[2])), trim: r3(pos[1]) }, plan, target);
}
const toX = (p, x) => (x / 100 - 0.5) * p.W + p.cx, toZ = (p, y) => (y / 100 - 0.5) * p.D + p.cz;
const pctX = (p, x) => ((x - p.cx) / p.W + 0.5) * 100, pctY = (p, z) => ((z - p.cz) / p.D + 0.5) * 100;

// { pos: [x, y, z], target: [x, y, z] } in feet.
export function place(map, plan, slot) {
  const m = map || {}, at = map || slot;
  const x = toX(plan, at.x), z = toZ(plan, at.y), y = isNum(m.trim) ? m.trim : plan.head;
  let target;
  if (Array.isArray(m.target) && m.target.length === 3 && m.target.every(isNum)) target = [toX(plan, m.target[0]), m.target[2], toZ(plan, m.target[1])];
  else if (isNum(m.aim)) { const a = m.aim * Math.PI / 180; target = [x + AIM_OUT * Math.cos(a), TALENT, z - AIM_OUT * Math.sin(a)]; }
  else target = [plan.cx + (x - plan.cx) * 0.45, TALENT, plan.cz + (z - plan.cz) * 0.45 + plan.D * 0.08];
  return { pos: [x, y, z], target };
}
const start = (map, slot) => ({ ...(map || { x: slot.x, y: Math.min(100, slot.y) }) });   // a light set aside comes in to the edge
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
export const TRIM_MIN = 0.5, TRIM_MAX = 150;
function withTarget(m, plan, t) {
  m.target = [r3(pctX(plan, t[0])), r3(pctY(plan, t[2])), r3(t[1])];
  const dx = t[0] - toX(plan, m.x), dz = t[2] - toZ(plan, m.y);
  if (Math.hypot(dx, dz) > 0.05) m.aim = Math.round(Math.atan2(-dz, dx) * 1800 / Math.PI) / 10; else delete m.aim;
  return m;
}
// Hang it at pos. It keeps pointing at the same spot; a change of trim alone writes no aim the light did not have.
export function moveTo(map, plan, slot, pos) {
  const now = place(map, plan, slot), m = start(map, slot);
  m.trim = r3(clamp(pos[1], TRIM_MIN, TRIM_MAX));
  if (Math.hypot(pos[0] - now.pos[0], pos[2] - now.pos[2]) < 0.002) return m;
  m.x = r3(clamp(pctX(plan, pos[0]), 0, 100)); m.y = r3(clamp(pctY(plan, pos[2]), 0, 100));
  return withTarget(m, plan, now.target);
}
export function aimAt(map, plan, slot, target) {
  return withTarget(start(map, slot), plan, target);
}
// How far a group can shift and stay on the plan with its spacing kept.
export function limitShift(positions, plan, d) {
  let [x, y, z] = d;
  for (const p of positions) {
    x = clamp(x, plan.cx - plan.W / 2 - p[0], plan.cx + plan.W / 2 - p[0]);
    z = clamp(z, plan.cz - plan.D / 2 - p[2], plan.cz + plan.D / 2 - p[2]);
    y = clamp(y, TRIM_MIN - p[1], TRIM_MAX - p[1]);
  }
  return [x, y, z];
}
const norm = m => (m ? JSON.stringify([m.x, m.y, m.trim ?? null, m.target ? null : m.aim ?? null, m.target ?? null]) : 'null');
export const sameMap = (a, b) => norm(a) === norm(b);
// What to post for one light: the whole map, with null for a key the saved one has and this one does not.
export function patchOf(map, saved) {
  if (!map) return null;
  const out = { ...map };
  for (const k of ['trim', 'aim', 'target']) if (out[k] == null && saved?.[k] != null) out[k] = null;
  return out;
}
// Pan (plan degrees, 0 = +x, 90 = up the plan), tilt below level, and throw.
export function angles({ pos, target }) {
  const dx = target[0] - pos[0], dy = target[1] - pos[1], dz = target[2] - pos[2], h = Math.hypot(dx, dz);
  return { pan: h > 0.05 ? (Math.atan2(-dz, dx) * 180 / Math.PI + 360) % 360 : null, tilt: Math.atan2(-dy, h) * 180 / Math.PI, throw: Math.hypot(h, dy) };
}
