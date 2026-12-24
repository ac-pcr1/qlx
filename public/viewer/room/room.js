// Room builder: a viewer pack (src/look/viewer-pack.js) for any space from numbers, with no 3D model of it.
// Separate from the controller: the look server and panel never load this folder. Its only tie to QLX is the pack
// format (rig.json + model.glb) that the VIEWER page reads.
//
// A room spec (qlxRoom 1) gives each space's size, walls, cyc, set pieces and its hanging positions; fixtures hang
// on a position. tools/room-pack.js turns it into rig.json plus a box model.glb. A supplied GLB (SketchUp,
// Vectorworks, Blender export) replaces the box model without touching rig.json.
//
// {
//   "qlxRoom": 1, "name": "Studio", "units": "ft" | "m",
//   "camera": { "pos": [x, y, z], "target": [x, y, z] },                                    optional
//   "spaces": [ {
//     "id": "studio-b", "name": "Studio B", "width": 60, "depth": 45,                         x across, z depth
//     "height": 20,                    ceiling, for walls and columns                         optional
//     "gridHeight": 14.9,              trim for fixtures placed by x/z only                   optional
//     "offset": [x, z],                where the space sits in the pack (default side by side)  optional
//     "walls": true | { "height": 16, "sides": ["back", "left", "right", "front"], "thickness": 0.5 },  optional
//     "cyc": { "side": "back", "width": 40, "height": 14, "at": 0, "cove": 2 },               optional
//     "positions": [                   hanging positions (survey "pipes" are read as type pipe)
//       { "id": "P1", "type": "pipe", "axis": "x", "at": -18, "height": 14.9, "from": -29, "to": 29 },
//       { "id": "SL1", "type": "pipe", "axis": "z", "at": -28, "height": 12 },              side pipe on a wall
//       { "id": "G", "type": "grid", "height": 14.9, "spacing": [5, 5], "from": [-29, -20], "to": [29, 20] },
//       { "id": "B1", "type": "boom", "x": -25, "z": 10, "height": 10 },             "stand": a light stand, same fields
//       { "id": "T1", "type": "truss", "axis": "x", "at": 0, "height": 18, "legs": true },   legs: a tower each end
//       { "id": "C1", "type": "catwalk", "axis": "x", "at": 20, "height": 22, "width": 3 },
//       { "id": "FL", "type": "floor" } ],
//     "areas": [ { "id": "desk", "name": "Anchor desk", "x": 3, "y": 5.2, "z": 7 } ],         aim points
//     "set": [ { "name": "Anchor desk", "type": "desk", "x": 3, "z": 5, "w": 12, "d": 3.5, "h": 3, "rot": 0 } ]
//   } ],
//   "fixtures": [ {
//     "id": "101", "space": "studio-b", "position": "P1", "at": 4.5,   along the position (pipe axis, boom height)
//     "pos": [x, y, z],                space coordinates; wins over position/at where given
//     "aim": { "area": "desk" } | [x, y, z],        default: nearest area, else across the space
//     "kind": "spot" | "fresnel" | "panel", "type": "...", "label": "..." } ]
// }
//
// Only what the light falls on needs modelling: the stage or set, props, talent marks (areas) and the positions.
// Walls and cyc are optional stand-ins; with neither, the space is open (a remote or outdoor stage).
// Space coordinates: origin at the centre of the floor, y up, -z upstage (back wall), +z toward the cameras.
// A site survey export (qlxSurvey 1) is read as a room spec: its spaces, pipes, areas, set and fixtures carry over.
// Node names in the model: ROOM_floor_*, ROOM_wall_*, ROOM_cyc_*, POS_<space>_<position>, SET_<type>_<space>_*.

export const POSITION_TYPES = ['pipe', 'grid', 'boom', 'stand', 'truss', 'catwalk', 'floor'];
const VERTICAL = ['boom', 'stand'];
export const SET_TYPES = ['box', 'desk', 'riser', 'flat', 'wall', 'screen', 'column', 'green'];
const SIDES = ['back', 'front', 'left', 'right'];
const KINDS = ['spot', 'fresnel', 'panel'];
// Distances in feet; scaled for metre specs.
const HANG = 1.0, HANG_PANEL = 1.1, HANG_TRUSS = 1.6, RAIL = 3.0, TALENT = 5.2, GAP = 15;

export const ROOM_MATS = {
  floor: [0.18, 0.18, 0.2], wall: [0.32, 0.32, 0.35], cyc: [0.92, 0.92, 0.92], pipe: [0.4, 0.4, 0.42], truss: [0.55, 0.56, 0.6],
  catwalk: [0.3, 0.3, 0.32], set: [0.55, 0.55, 0.58], desk: [0.8, 0.85, 0.9], riser: [0.3, 0.3, 0.32], flat: [0.45, 0.47, 0.52],
  screen: [0.05, 0.15, 0.35], led: [0.05, 0.15, 0.35], column: [0.6, 0.58, 0.55], green: [0.1, 0.6, 0.2],
};

const num = v => typeof v === 'number' && Number.isFinite(v);
const N = v => (v === '' || v == null ? null : Number.isFinite(+v) ? +v : null);
const r2 = v => Math.round(v * 100) / 100;
const slug = s => String(s ?? '').toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
const vec3 = v => Array.isArray(v) && v.length === 3 && v.every(num);

// ---------------------------------------------------------------- spec
const mergePipes = ({ pipes, ...sp }) => ({ ...sp, positions: [...(sp.positions || []), ...(pipes || []).map(p => ({ type: 'pipe', ...p }))] });
// A qlxRoom or qlxSurvey document as a room spec. Survey fields map over: pipes -> positions (type pipe),
// fixture.pipe -> fixture.position, fixture.type (survey type id) -> type label from survey.types.
export function roomSpec(doc) {
  if (doc?.qlxRoom === 1) return { ...doc, spaces: (doc.spaces || []).map(mergePipes) };
  if (doc?.qlxSurvey === 1) {
    const types = doc.types || {};
    const typeOf = id => { const t = Array.isArray(types) ? types.find(x => x.id === id) : types[id]; return t || null; };
    return {
      qlxRoom: 1, name: doc.site || doc.title || 'Site', units: doc.units === 'm' ? 'm' : 'ft', fromSurvey: true,
      spaces: (doc.spaces || []).map(mergePipes),
      fixtures: (doc.fixtures || []).filter(f => f && !f.deleted).map(f => {
        const t = typeOf(f.type);
        const pos = Array.isArray(f.pos) ? f.pos.map(N) : null;
        return { id: f.id, space: f.space, position: f.position ?? (f.pipe !== '' ? f.pipe : null) ?? null, at: N(f.at),
          pos: pos && pos.some(v => v != null) ? pos : null, aim: f.aim?.area ? { area: f.aim.area } : Array.isArray(f.aim?.pos) ? f.aim.pos.map(N) : null,
          kind: kindOf(t?.kind || t?.model || ''), type: t?.label || [t?.make, t?.model].filter(Boolean).join(' ') || (typeof f.type === 'string' ? f.type : ''), label: f.label || '' };
      }),
    };
  }
  return null;
}

// Fixture kind from a profile name, survey kind or type text.
export function kindOf(s) {
  const t = String(s || '').toLowerCase();
  if (KINDS.includes(t)) return t;
  if (/panel|soft|strip|cyc|batten|tube|practical|matrix|skypanel|brightline|cineo/.test(t)) return 'panel';
  if (/fresnel|par\b|par[-_ ]|wash|dimmer|ecl/.test(t)) return 'fresnel';
  return 'spot';
}

// Problems with a room spec ([] = fine). Takes the document or roomSpec() of it.
export function roomProblems(doc) {
  const spec = doc?.qlxRoom === 1 || doc?.qlxSurvey === 1 ? roomSpec(doc) : null;
  if (!spec) return ['room: not a qlxRoom 1 or qlxSurvey 1 document'];
  const p = [];
  if (spec.units != null && !['ft', 'm'].includes(spec.units)) p.push('room: units ft or m');
  if (!Array.isArray(spec.spaces) || !spec.spaces.length) p.push('room: no spaces');
  const ids = new Set();
  for (const sp of spec.spaces || []) {
    const w = `space ${sp?.id ?? '(no id)'}`;
    if (!sp?.id) { p.push('space: no id'); continue; }
    if (ids.has(sp.id)) p.push(`${w}: id used twice`); ids.add(sp.id);
    if (!(N(sp.width) > 0 && N(sp.depth) > 0)) p.push(`${w}: width and depth above 0`);
    if (sp.offset != null && !(Array.isArray(sp.offset) && sp.offset.length === 2 && sp.offset.every(v => N(v) != null))) p.push(`${w}: offset [x, z]`);
    if (sp.walls != null && sp.walls !== true && sp.walls !== false) {
      if (typeof sp.walls !== 'object') p.push(`${w}: walls true or { height, sides, thickness }`);
      else for (const s of sp.walls.sides || []) if (!SIDES.includes(s)) p.push(`${w}: wall side ${s} (back, front, left, right)`);
    }
    if (sp.cyc && !SIDES.includes(sp.cyc.side || 'back')) p.push(`${w}: cyc side back, front, left or right`);
    const pids = new Set();
    for (const q of sp.positions || []) {
      const pw = `${w} position ${q?.id ?? '(no id)'}`;
      if (q?.id == null || q.id === '') { p.push(`${w}: position with no id`); continue; }
      if (pids.has(String(q.id))) p.push(`${pw}: id used twice`); pids.add(String(q.id));
      const t = q.type || 'pipe';
      if (!POSITION_TYPES.includes(t)) { p.push(`${pw}: type ${POSITION_TYPES.join(', ')}`); continue; }
      if (['pipe', 'truss', 'catwalk'].includes(t)) {
        const ax = q.axis || 'x';
        if (!['x', 'z', 'y'].includes(ax) || (ax === 'y' && t !== 'pipe')) p.push(`${pw}: axis x or z${t === 'pipe' ? ' (y for a vertical pipe)' : ''}`);
        if (ax === 'y' ? N(q.x) == null || N(q.z) == null : N(q.at) == null) p.push(ax === 'y' ? `${pw}: x and z` : `${pw}: at (the ${ax === 'x' ? 'z' : 'x'} it runs at)`);
        if (ax !== 'y' && N(q.height ?? sp.gridHeight) == null) p.push(`${pw}: height`);
      }
      if (VERTICAL.includes(t) && (N(q.x) == null || N(q.z) == null)) p.push(`${pw}: x and z`);
      if (t === 'grid' && N(q.height ?? sp.gridHeight) == null) p.push(`${pw}: height`);
    }
    for (const s of sp.set || []) {
      const t = s.type || 'box';
      if (!SET_TYPES.includes(t)) p.push(`${w} set ${s.name ?? ''}: type ${SET_TYPES.join(', ')}`);
      else if (t !== 'column' && !(N(s.w) > 0 && N(s.d) > 0 && N(s.h) > 0)) p.push(`${w} set ${s.name ?? ''}: w, d and h above 0`);
    }
    for (const a of sp.areas || []) if (a?.id == null || N(a.x) == null || N(a.z) == null) p.push(`${w}: area ${a?.id ?? '(no id)'} needs id, x and z`);
  }
  const fids = new Set();
  for (const f of spec.fixtures || []) {
    const fw = `fixture ${f?.id ?? '(no id)'}`;
    if (f?.id == null || f.id === '') { p.push('fixture: no id'); continue; }
    if (fids.has(String(f.id))) p.push(`${fw}: id used twice`); fids.add(String(f.id));
    if (f.kind != null && f.kind !== '' && !KINDS.includes(f.kind)) p.push(`${fw}: kind spot, fresnel or panel`);
    if (f.aim != null && !(f.aim.area != null || (Array.isArray(f.aim) && f.aim.length === 3))) p.push(`${fw}: aim { area } or [x, y, z]`);
  }
  return p;
}

// ---------------------------------------------------------------- build
// Spaces laid out in the pack: offset given, or side by side along x, GAP apart.
function layout(spec, u) {
  let nextX = 0, prevHalf = null;
  return (spec.spaces || []).map(sp => {
    const W = N(sp.width), D = N(sp.depth);
    let off = Array.isArray(sp.offset) && sp.offset.every(v => N(v) != null) ? sp.offset.map(Number) : null;
    if (!off) { if (prevHalf != null) nextX += prevHalf + GAP * u + W / 2; off = [nextX, 0]; } else nextX = off[0];
    prevHalf = W / 2;
    const walls = sp.walls === true ? {} : sp.walls && typeof sp.walls === 'object' ? sp.walls : null;
    const H = N(sp.height) ?? N(walls?.height) ?? (N(sp.gridHeight) != null ? N(sp.gridHeight) + 3 * u : 16 * u);
    const positions = Object.fromEntries((sp.positions || []).filter(q => q?.id != null && q.id !== '').map(q => [String(q.id), { type: 'pipe', ...q }]));
    const areas = (sp.areas || []).filter(a => a?.id != null && N(a.x) != null && N(a.z) != null).map(a => ({ id: String(a.id), name: a.name || String(a.id), p: [N(a.x), N(a.y) ?? TALENT * u, N(a.z)] }));
    return { id: String(sp.id), name: sp.name || String(sp.id), src: sp, W, D, H, grid: N(sp.gridHeight), off, walls, cyc: sp.cyc || null, positions, areas };
  });
}

// A horizontal run's ends along its axis (default: the room, 1 unit in from each wall).
function span(sp, q, u) {
  const half = (q.axis || 'x') === 'x' ? sp.W / 2 : sp.D / 2;
  return [N(q.from) ?? -half + u, N(q.to) ?? half - u];
}

// Geometry of one hanging position, in space coordinates.
function positionBoxes(sp, q, u) {
  const t = q.type || 'pipe', ax = q.axis || 'x', out = [];
  const h = N(q.height) ?? sp.grid ?? 14 * u;
  const run = (mat, y, thick, tall, extra = {}) => {
    const [lo, hi] = span(sp, q, u), at = N(q.at) ?? 0, len = Math.abs(hi - lo), mid = (lo + hi) / 2;
    out.push(ax === 'x' ? { mat, c: [mid, y, at], s: [len, tall, thick], ...extra } : { mat, c: [at, y, mid], s: [thick, tall, len], ...extra });
  };
  if (t === 'pipe' && ax === 'y') {
    const lo = N(q.from) ?? 0, hi = N(q.to) ?? N(q.height) ?? sp.grid ?? 12 * u;
    out.push({ mat: 'pipe', c: [N(q.x), (lo + hi) / 2, N(q.z)], s: [0.15 * u, hi - lo, 0.15 * u] });
  } else if (t === 'pipe') run('pipe', h, 0.15 * u, 0.15 * u);
  else if (t === 'truss') {
    run('truss', h, 1 * u, 1 * u);
    // Ground-supported: a tower at each end.
    if (q.legs) for (const e of span(sp, q, u)) out.push({ mat: 'truss', c: ax === 'x' ? [e, h / 2, N(q.at) ?? 0] : [N(q.at) ?? 0, h / 2, e], s: [1 * u, h, 1 * u] });
  }
  else if (t === 'catwalk') { const wd = N(q.width) ?? 3 * u; run('catwalk', h, wd, 0.25 * u); run('pipe', h + RAIL * u, 0.15 * u, 0.15 * u, { side: wd / 2 }); }
  else if (VERTICAL.includes(t)) {
    const top = N(q.height) ?? 10 * u, base = N(q.base) ?? 0;
    out.push({ mat: 'pipe', c: [N(q.x), (base + top) / 2, N(q.z)], s: [0.15 * u, top - base, 0.15 * u] });
    if (!base) out.push({ mat: 'pipe', c: [N(q.x), 0.05 * u, N(q.z)], s: t === 'stand' ? [3 * u, 0.1 * u, 3 * u] : [1.5 * u, 0.1 * u, 1.5 * u] });
  } else if (t === 'grid') {
    const sx = Math.abs(N(q.spacing?.[0]) || 5 * u), sz = Math.abs(N(q.spacing?.[1]) || 5 * u), MAX = 500; // as grid_lines in room.rs
    const [x0, z0] = [N(q.from?.[0]) ?? -sp.W / 2 + u, N(q.from?.[1]) ?? -sp.D / 2 + u], [x1, z1] = [N(q.to?.[0]) ?? sp.W / 2 - u, N(q.to?.[1]) ?? sp.D / 2 - u];
    for (let z = z0, n = 0; z <= z1 + 1e-6 && n < MAX; z += sz, n++) out.push({ mat: 'pipe', c: [(x0 + x1) / 2, h, z], s: [x1 - x0, 0.15 * u, 0.15 * u] });
    for (let x = x0, n = 0; x <= x1 + 1e-6 && n < MAX; x += sx, n++) out.push({ mat: 'pipe', c: [x, h - 0.15 * u, (z0 + z1) / 2], s: [0.15 * u, 0.15 * u, z1 - z0] });
  }
  // A catwalk's rail is on the edge facing the room centre.
  for (const b of out) if (b.side) { const k = ax === 'x' ? 2 : 0; b.c[k] -= Math.sign(b.c[k] || 1) * b.side; delete b.side; }
  return out;
}

function setBoxes(sp, s, u) {
  const t = s.type || 'box';
  if (t === 'column') {
    const w = N(s.w) ?? 1.5 * u, d = N(s.d) ?? w, h = N(s.h) ?? sp.H, y = N(s.y) ?? 0;
    return [{ mat: s.mat || 'column', c: [N(s.x) ?? 0, y + h / 2, N(s.z) ?? 0], s: [w, h, d], rot: N(s.rot) || 0 }];
  }
  const w = N(s.w), d = N(s.d), h = N(s.h), y = N(s.y) ?? 0;
  const mat = s.mat && ROOM_MATS[s.mat] ? s.mat : { box: 'set', wall: 'flat', screen: 'screen', green: 'green' }[t] || t;
  return [{ mat, c: [N(s.x) ?? 0, y + h / 2, N(s.z) ?? 0], s: [w, h, d], rot: N(s.rot) || 0 }];
}

function wallBoxes(sp, u) {
  const out = [];
  if (sp.walls) {
    const th = N(sp.walls.thickness) ?? 0.5 * u, h = N(sp.walls.height) ?? sp.H;
    const sides = sp.walls.sides || ['back', 'left', 'right'];
    for (const side of sides) {
      const b = { back: [[0, h / 2, -sp.D / 2 - th / 2], [sp.W + 2 * th, h, th]], front: [[0, h / 2, sp.D / 2 + th / 2], [sp.W + 2 * th, h, th]],
        left: [[-sp.W / 2 - th / 2, h / 2, 0], [th, h, sp.D]], right: [[sp.W / 2 + th / 2, h / 2, 0], [th, h, sp.D]] }[side];
      out.push({ name: `ROOM_wall_${sp.id}_${side}`, mat: 'wall', c: b[0], s: b[1] });
    }
  }
  if (sp.cyc) {
    const side = sp.cyc.side || 'back', along = side === 'back' || side === 'front';
    const len = N(sp.cyc.width) ?? (along ? sp.W : sp.D) - 2 * u, h = N(sp.cyc.height) ?? Math.min(sp.H, 14 * u), at = N(sp.cyc.at) ?? 0;
    const cove = N(sp.cyc.cove) ?? 0, th = 0.4 * u, inset = 0.5 * u + cove;
    const sgn = side === 'back' || side === 'left' ? -1 : 1, edge = (along ? sp.D : sp.W) / 2 - inset;
    const pos = (n, y) => (along ? [at, y, sgn * n] : [sgn * n, y, at]), size = (a, b) => (along ? [len, a, b] : [b, a, len]);
    out.push({ name: `ROOM_cyc_${sp.id}`, mat: 'cyc', c: pos(edge + inset - 0.5 * u + th / 2, cove + (h - cove) / 2), s: size(h - cove, th) });
    if (cove > 0) {
      // The cove: a 45 degree board from the floor to the foot of the flat.
      const k = cove * Math.SQRT2, ang = 45 * (along ? -sgn : sgn);
      out.push({ name: `ROOM_cyc_${sp.id}_cove`, mat: 'cyc', c: pos(edge + cove / 2, cove / 2), s: size(th, k), rot: [along ? ang : 0, 0, along ? 0 : ang] });
    }
  }
  return out;
}

// Where a fixture hangs and what it points at, in space coordinates. { pos, target } or { problem }.
function placeFixture(sp, f, u) {
  const q = f.position != null && f.position !== '' ? sp.positions[String(f.position)] : null;
  if (f.position != null && f.position !== '' && !q) return { problem: `position ${f.position} not in space ${sp.id}` };
  const P = Array.isArray(f.pos) ? f.pos.map(N) : [null, null, null];
  const at = N(f.at), kind = f.kind && KINDS.includes(f.kind) ? f.kind : 'spot';
  const drop = (q?.type === 'truss' ? HANG_TRUSS : kind === 'panel' ? HANG_PANEL : HANG) * u;
  let x = P[0], y = P[1], z = P[2], note = null;
  if (q) {
    const t = q.type || 'pipe', ax = q.axis || 'x', h = N(q.height) ?? sp.grid ?? 14 * u;
    if ((t === 'pipe' && ax === 'y') || VERTICAL.includes(t)) {
      x ??= N(q.x); z ??= N(q.z);
      const v = VERTICAL.includes(t), lo = v ? N(q.base) ?? 0 : N(q.from) ?? 0, hi = v ? N(q.height) ?? 10 * u : N(q.to) ?? N(q.height) ?? sp.grid ?? 12 * u;
      y ??= at ?? hi;
      if (y < lo - 0.01 || y > hi + 0.01) note = `at ${r2(y)} is off the ${t} (${r2(lo)} to ${r2(hi)})`;
    } else if (t === 'grid') {
      y ??= h - drop;
    } else if (t === 'floor') {
      y ??= N(q.height) ?? 1 * u;
    } else {
      const [lo, hi] = span(sp, q, u), along = at;
      // On a catwalk the fixture clamps to the rail on the room side.
      const line = t === 'catwalk' ? N(q.at) - Math.sign(N(q.at) || 1) * (N(q.width) ?? 3 * u) / 2 : N(q.at);
      if (ax === 'x') { x ??= along ?? 0; z ??= line; } else { z ??= along ?? 0; x ??= line; }
      y ??= t === 'catwalk' ? h + RAIL * u : h - drop;
      const a = ax === 'x' ? x : z;
      if (a < Math.min(lo, hi) - 0.01 || a > Math.max(lo, hi) + 0.01) note = `at ${r2(a)} is off the ${t} (${r2(lo)} to ${r2(hi)})`;
    }
  } else if (y == null && sp.grid != null) y = sp.grid - drop;
  if (x == null || y == null || z == null) return { problem: q ? `no ${x == null ? 'x' : y == null ? 'y' : 'z'} on ${q.type || 'pipe'} ${q.id}` : 'no position and no pos [x, y, z]' };
  const pos = [x, y, z];
  let target = null;
  if (f.aim?.area != null) {
    const a = sp.areas.find(a => a.id === String(f.aim.area));
    if (!a) return { problem: `aim area ${f.aim.area} not in space ${sp.id}` };
    target = a.p;
  } else if (Array.isArray(f.aim) && f.aim.every(v => N(v) != null)) target = f.aim.map(N);
  else target = defaultAim(sp, q, pos, u);
  return { pos, target, note };
}

// No aim given: the nearest area; with none, across the room from where it hangs.
function defaultAim(sp, q, pos, u) {
  if (sp.areas.length) return sp.areas.reduce((b, a) => (Math.hypot(a.p[0] - pos[0], a.p[2] - pos[2]) < Math.hypot(b.p[0] - pos[0], b.p[2] - pos[2]) ? a : b)).p;
  const T = Math.min(TALENT * u, pos[1] - u), t = q?.type || 'pipe', ax = q?.axis || 'x';
  if (VERTICAL.includes(t) || (t === 'pipe' && ax === 'y')) return [0, T, 0];
  if (t === 'pipe' || t === 'truss' || t === 'catwalk') {
    // Across to the room's centre line; a run on that line points straight down.
    if (ax === 'x') return Math.abs(pos[2]) < 2 * u ? [pos[0], 0, pos[2] + 0.01] : [pos[0], T, 0];
    return Math.abs(pos[0]) < 2 * u ? [pos[0] + 0.01, 0, pos[2]] : [0, T, pos[2]];
  }
  return [pos[0], 0, pos[2] + 0.01];
}

// Fixtures from a QLX show (a patch import or a hand-made show): each with a map position (percent of the space,
// x across, y depth) lands on its space's nearest horizontal run within 3 units, else at grid height.
export function fixturesFromShow(show, spec) {
  const out = [], skipped = [];
  const spaces = spec.spaces || [], only = spaces.length === 1 ? spaces[0] : null;
  for (const [id, f] of Object.entries(show?.fixtures || {})) {
    const sp = spaces.find(s => String(s.id) === String(f.space)) || only;
    if (!sp || !f.map || N(f.map.x) == null || N(f.map.y) == null) { skipped.push(id); continue; }
    const x = (N(f.map.x) / 100 - 0.5) * N(sp.width), z = (N(f.map.y) / 100 - 0.5) * N(sp.depth);
    const prof = show.profiles?.[f.profile];
    const kind = kindOf(prof?.kind || f.profile + ' ' + (prof?.name || ''));
    let best = null, d = 3 * (spec.units === 'm' ? 0.3048 : 1);
    for (const q of [...(sp.positions || []), ...(sp.pipes || []).map(p => ({ type: 'pipe', ...p }))]) {
      const t = q.type || 'pipe', ax = q.axis || 'x';
      if (!['pipe', 'truss', 'catwalk'].includes(t) || ax === 'y' || N(q.at) == null) continue;
      const e = Math.abs((ax === 'x' ? z : x) - N(q.at));
      if (e <= d) { d = e; best = q; }
    }
    out.push(best ? { id, space: sp.id, position: best.id, at: r2((best.axis || 'x') === 'x' ? x : z), kind, type: prof?.name || f.profile || '', label: f.label || id, fromShow: true }
      : { id, space: sp.id, pos: [r2(x), null, r2(z)], kind, type: prof?.name || f.profile || '', label: f.label || id, fromShow: true });
  }
  return { fixtures: out, skipped };
}

// Room spec -> { rig, boxes, problems, notes }. rig is a viewer pack rig.json (qlxViewerPack 1).
export function buildRoom(doc, { extraFixtures = [] } = {}) {
  const spec = roomSpec(doc);
  const problems = roomProblems(spec), notes = [];
  if (problems.length) return { rig: null, boxes: [], problems, notes };
  const units = spec.units === 'm' ? 'm' : 'ft', u = units === 'm' ? 0.3048 : 1;
  const spaces = layout(spec, u), byId = Object.fromEntries(spaces.map(s => [s.id, s]));
  const boxes = [];
  const add = (sp, b, name) => {
    const rot = Array.isArray(b.rot) ? b.rot : [0, b.rot || 0, 0];
    boxes.push({ name: b.name || name, mat: b.mat, c: [r2(b.c[0] + sp.off[0]), r2(b.c[1]), r2(b.c[2] + sp.off[1])], s: b.s.map(r2), ...(rot.some(Boolean) ? { rot } : {}) });
  };
  for (const sp of spaces) {
    add(sp, { mat: 'floor', c: [0, -0.05 * u, 0], s: [sp.W, 0.1 * u, sp.D] }, `ROOM_floor_${sp.id}`);
    for (const b of wallBoxes(sp, u)) add(sp, b);
    for (const q of Object.values(sp.positions)) positionBoxes(sp, q, u).forEach((b, i, all) => add(sp, b, `POS_${sp.id}_${q.id}${all.length > 1 ? `_${i + 1}` : ''}`));
    (sp.src.set || []).forEach((s, i) => setBoxes(sp, s, u).forEach(b => add(sp, b, `SET_${s.type || 'box'}_${sp.id}_${slug(s.name) || i + 1}`)));
  }
  const fixtures = {};
  const list = [...(spec.fixtures || []), ...extraFixtures.filter(f => !(spec.fixtures || []).some(g => String(g.id) === String(f.id)))];
  const only = spaces.length === 1 ? spaces[0] : null;
  for (const f of list) {
    const sp = byId[String(f.space)] || (f.space == null ? only : null);
    if (!sp) { notes.push(`fixture ${f.id}: space ${f.space ?? '(none)'} not in the room; not placed`); continue; }
    const kind = KINDS.includes(f.kind) ? f.kind : kindOf(f.type);
    const r = placeFixture(sp, { ...f, kind }, u);
    if (r.problem) { notes.push(`fixture ${f.id}: ${r.problem}; not placed`); continue; }
    if (r.note) notes.push(`fixture ${f.id}: ${r.note}`);
    const at = p => [r2(p[0] + sp.off[0]), r2(p[1]), r2(p[2] + sp.off[1])];
    fixtures[String(f.id)] = { pos: at(r.pos), target: at(r.target), kind, ...(f.type ? { type: f.type } : {}), ...(f.label ? { label: f.label } : {}),
      space: sp.id, ...(f.position != null && f.position !== '' ? { position: String(f.position) } : {}) };
  }
  const s0 = spaces[0];
  // Default view: from the front, outside the room; inside the front wall when there is one.
  const front = (s0.walls?.sides || ['back', 'left', 'right']).includes('front') && s0.walls;
  const camera = spec.camera && vec3(spec.camera.pos) && vec3(spec.camera.target) ? spec.camera
    : front ? { pos: [r2(s0.off[0]), r2(Math.min(s0.H * 0.6, Math.max(9 * u, s0.D * 0.2))), r2(s0.off[1] + s0.D / 2 - 2 * u)], target: [r2(s0.off[0]), r2(4 * u), r2(s0.off[1] - s0.D / 4)] }
      : { pos: [r2(s0.off[0]), r2(Math.max(9 * u, s0.D * 0.2)), r2(s0.off[1] + s0.D / 2 + Math.max(16 * u, s0.D * 0.35))], target: [r2(s0.off[0]), r2(4 * u), r2(s0.off[1] - 4 * u)] };
  const rig = {
    qlxViewerPack: 1, name: spec.name || s0.name, units, camera,
    layers: { WALLS: ['ROOM_wall', 'ROOM_cyc'], GRID: ['POS_'] },
    xray: ['ROOM_wall', 'ROOM_cyc', 'POS_', 'SET_flat', 'SET_wall', 'SET_screen', 'SET_column', 'SET_green'],
    spaces: Object.fromEntries(spaces.map(sp => [sp.id, { name: sp.name, width: sp.W, depth: sp.D, height: sp.H, gridHeight: sp.grid, offset: sp.off,
      positions: Object.values(sp.positions).map(q => ({ id: String(q.id), type: q.type || 'pipe', ...(q.axis ? { axis: q.axis } : {}) })),
      areas: sp.areas.map(a => ({ id: a.id, name: a.name, pos: [r2(a.p[0] + sp.off[0]), r2(a.p[1]), r2(a.p[2] + sp.off[1])] })) }])),
    fixtures,
  };
  return { rig, boxes, problems, notes };
}

// ---------------------------------------------------------------- GLB
// Named boxes as a binary glTF: one unit cube per material, one node per box (translation, rotation, scale).
export function boxesToGlb(boxes, mats = ROOM_MATS) {
  const used = [...new Set(boxes.map(b => b.mat))].map(m => (mats[m] ? m : 'set'));
  const matNames = [...new Set(used)];
  const gltf = { asset: { version: '2.0', generator: 'QLX room-pack' }, scene: 0, scenes: [{ nodes: [] }], nodes: [], meshes: [],
    accessors: [], bufferViews: [], buffers: [],
    materials: matNames.map(m => ({ name: m, pbrMetallicRoughness: { baseColorFactor: [...(mats[m] || ROOM_MATS.set), 1], metallicFactor: 0, roughnessFactor: 0.85 } })) };
  const pos = [], nrm = [], idx = [];
  for (const n of [[0, 1, 0], [0, -1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]]) {
    const [a, b] = n[0] ? [[0, n[0], 0], [0, 0, 1]] : n[1] ? [[0, 0, n[1]], [1, 0, 0]] : [[n[2], 0, 0], [0, 1, 0]];
    const base = pos.length / 3;
    for (const [sa, sb] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) { for (let k = 0; k < 3; k++) pos.push((n[k] + sa * a[k] + sb * b[k]) / 2); nrm.push(...n); }
    idx.push(base, base + 1, base + 2, base, base + 2, base + 3);
  }
  const P = bytes(new Float32Array(pos)), Nn = bytes(new Float32Array(nrm)), I = bytes(new Uint16Array(idx));
  gltf.bufferViews.push({ buffer: 0, byteOffset: 0, byteLength: P.length, target: 34962 }, { buffer: 0, byteOffset: P.length, byteLength: Nn.length, target: 34962 },
    { buffer: 0, byteOffset: P.length + Nn.length, byteLength: I.length, target: 34963 });
  gltf.accessors.push({ bufferView: 0, componentType: 5126, count: 24, type: 'VEC3', min: [-0.5, -0.5, -0.5], max: [0.5, 0.5, 0.5] },
    { bufferView: 1, componentType: 5126, count: 24, type: 'VEC3' }, { bufferView: 2, componentType: 5123, count: 36, type: 'SCALAR' });
  for (const m of matNames) gltf.meshes.push({ name: `cube_${m}`, primitives: [{ attributes: { POSITION: 0, NORMAL: 1 }, indices: 2, material: matNames.indexOf(m) }] });
  for (const b of boxes) {
    const node = { name: b.name, mesh: matNames.indexOf(mats[b.mat] ? b.mat : 'set'), translation: b.c, scale: b.s.map(v => Math.max(Math.abs(v), 1e-4)) };
    if (b.rot) node.rotation = quatFromEuler(b.rot);
    gltf.scenes[0].nodes.push(gltf.nodes.length);
    gltf.nodes.push(node);
  }
  const bin = concat([P, Nn, I]);
  gltf.buffers.push({ byteLength: bin.length });
  return packGlb(gltf, bin);
}

function quatFromEuler(deg) {
  const [x, y, z] = deg.map(d => (d * Math.PI) / 360);
  const [cx, cy, cz, sx, sy, sz] = [Math.cos(x), Math.cos(y), Math.cos(z), Math.sin(x), Math.sin(y), Math.sin(z)];
  // XYZ order, as three.js Euler default.
  return [sx * cy * cz + cx * sy * sz, cx * sy * cz - sx * cy * sz, cx * cy * sz + sx * sy * cz, cx * cy * cz - sx * sy * sz].map(v => Math.round(v * 1e6) / 1e6);
}

// Bytes without Node's Buffer, so the editor page can build a pack in the browser.
const bytes = a => new Uint8Array(a.buffer, a.byteOffset, a.byteLength);
const concat = list => { const o = new Uint8Array(list.reduce((n, b) => n + b.length, 0)); let k = 0; for (const b of list) { o.set(b, k); k += b.length; } return o; };
const u32 = (b, o) => new DataView(b.buffer, b.byteOffset, b.byteLength).getUint32(o, true);

function packGlb(gltf, bin) {
  const pad = (b, c) => { const n = (4 - (b.length % 4)) % 4; return n ? concat([b, new Uint8Array(n).fill(c)]) : b; };
  const J = pad(new TextEncoder().encode(JSON.stringify(gltf)), 0x20), B = bin ? pad(bin, 0) : null;
  const head = (...v) => { const b = new Uint8Array(v.length * 4), d = new DataView(b.buffer); v.forEach((x, i) => d.setUint32(i * 4, x, true)); return b; };
  const parts = [head(J.length, 0x4e4f534a), J, ...(B ? [head(B.length, 0x004e4942), B] : [])];
  return concat([head(0x46546c67, 2, 12 + parts.reduce((n, p) => n + p.length, 0)), ...parts]);
}

export function readGlb(buf) {
  buf = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
  if (buf.length < 20 || u32(buf, 0) !== 0x46546c67 || u32(buf, 4) !== 2) throw new Error('not a glTF 2.0 binary (.glb)');
  const jl = u32(buf, 12);
  if (u32(buf, 16) !== 0x4e4f534a) throw new Error('glb: first chunk is not JSON');
  const json = JSON.parse(new TextDecoder().decode(buf.subarray(20, 20 + jl)).replace(/[\s\0]+$/, ''));
  let bin = null;
  const o = 20 + jl;
  if (buf.length >= o + 8 && u32(buf, o + 4) === 0x004e4942) bin = buf.subarray(o + 8, o + 8 + u32(buf, o));
  return { json, bin };
}

// ---- 4x4 matrices, column-major as glTF
const I4 = () => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
function mul(a, b) { const o = new Array(16).fill(0); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) for (let k = 0; k < 4; k++) o[c * 4 + r] += a[k * 4 + r] * b[c * 4 + k]; return o; }
function trs(t = [0, 0, 0], q = [0, 0, 0, 1], s = [1, 1, 1]) {
  const [x, y, z, w] = q;
  return [(1 - 2 * (y * y + z * z)) * s[0], 2 * (x * y + z * w) * s[0], 2 * (x * z - y * w) * s[0], 0,
    2 * (x * y - z * w) * s[1], (1 - 2 * (x * x + z * z)) * s[1], 2 * (y * z + x * w) * s[1], 0,
    2 * (x * z + y * w) * s[2], 2 * (y * z - x * w) * s[2], (1 - 2 * (x * x + y * y)) * s[2], 0, t[0], t[1], t[2], 1];
}
const nodeMatrix = n => (Array.isArray(n.matrix) ? n.matrix : trs(n.translation, n.rotation, n.scale));
const apply = (m, p) => [0, 1, 2].map(r => m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);

const UNIT_TO_FT = { ft: 1, m: 3.28084, cm: 0.0328084, mm: 0.00328084, in: 1 / 12 };
// Scale from a model's units to the pack's.
export function unitScale(from, to = 'ft') {
  if (!UNIT_TO_FT[from] || !UNIT_TO_FT[to]) throw new Error(`units ${from} -> ${to}: use ft, m, cm, mm or in`);
  return UNIT_TO_FT[from] / UNIT_TO_FT[to];
}

// A supplied model moved into the pack's frame: scale, then turn about y (degrees), then offset. Each top-level node
// takes the transform, so rig.json show / hide / layers still match the model's own node names.
export function transformGlb(buf, { scale = 1, rotateY = 0, offset = [0, 0, 0] } = {}) {
  const { json, bin } = readGlb(buf);
  if (scale === 1 && !rotateY && offset.every(v => !v)) return { glb: buf, bounds: glbBounds(json) };
  const a = (rotateY * Math.PI) / 360;
  const M = trs(offset, [0, Math.sin(a), 0, Math.cos(a)], [scale, scale, scale]);
  const scene = json.scenes?.[json.scene ?? 0];
  for (const i of scene?.nodes || []) {
    const n = json.nodes[i];
    n.matrix = mul(M, nodeMatrix(n)).map(v => Math.round(v * 1e9) / 1e9);
    delete n.translation; delete n.rotation; delete n.scale;
  }
  return { glb: packGlb(json, bin), bounds: glbBounds(json) };
}

// World-space bounds of a model's meshes (from accessor min/max), or null.
export function glbBounds(json) {
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  const walk = (i, parent) => {
    const n = json.nodes?.[i]; if (!n) return;
    const m = mul(parent, nodeMatrix(n));
    for (const pr of json.meshes?.[n.mesh]?.primitives || []) {
      const acc = json.accessors?.[pr.attributes?.POSITION];
      if (!acc?.min || !acc?.max) continue;
      for (let c = 0; c < 8; c++) {
        const p = apply(m, [c & 1 ? acc.max[0] : acc.min[0], c & 2 ? acc.max[1] : acc.min[1], c & 4 ? acc.max[2] : acc.min[2]]);
        for (let k = 0; k < 3; k++) { lo[k] = Math.min(lo[k], p[k]); hi[k] = Math.max(hi[k], p[k]); }
      }
    }
    for (const c of n.children || []) walk(c, m);
  };
  for (const i of json.scenes?.[json.scene ?? 0]?.nodes || []) walk(i, I4());
  return lo[0] === Infinity ? null : { min: lo.map(r2), max: hi.map(r2) };
}
