// QLX patch fit: what a profile/mode/address change does to the patch and to what points at a channel.
// Pure functions over the show document (raw JSON, as the panel loads it). No DOM, no network. The server stays the
// authority (it refuses an overlap whole); this tells the operator why, before SAVE, and where the fixture can go.
//
//   footprintOf(doc, profile, mode)      channels the mode takes (0 = no such mode)
//   placementsOf(f)                      primary + "also" addresses, [{ universe, address }]
//   fitCheck(doc, spec, skip?)           problems for one fixture at the given placements
//   nextFree(doc, occ, ...)              first gap that fits, same universe from the address, then the space's others
//   lostParams(doc, id, profile, mode)   parameters the new mode drops, and the looks/overlays/presets/homes using them
//   planReassign(doc, ids, to, policy)   several fixtures at once: stay if they fit, else move or block
//   applyPlan(doc, plan)                 the new "fixtures" section for one atomic save
import { normMode, modeParams } from './profile.js';

const isObj = v => v && typeof v === 'object' && !Array.isArray(v);
const key = (u, a) => `${u}/${a}`;
export const sayPlace = (u, a, w) => `U${u}/${String(a).padStart(3, '0')}${w > 1 ? `–${String(a + w - 1).padStart(3, '0')}` : ''}`;

export function footprintOf(doc, profile, mode) {
  const m = doc?.profiles?.[profile]?.modes?.[mode];
  if (!m) return 0;
  if (Number.isFinite(m.footprint)) return m.footprint;
  const slots = Array.isArray(m.slots) ? m.slots : [];
  if (slots.length) return Math.max(1, ...slots.map(s => (s.bits === 16 ? Number(s.fine ?? Number(s.ch) + 1) : Number(s.ch)) || 1));
  if (Array.isArray(m.params)) return Math.max(1, ...m.params.map(([, ch, size]) => Number(ch) + (Number(size) === 2 ? 1 : 0)));
  return 1;
}

// Parameter names a mode understands. Falls back to its slot names when the profile will not normalise.
export function paramsOf(doc, profile, mode) {
  const m = doc?.profiles?.[profile]?.modes?.[mode];
  if (!m) return new Set();
  try {
    const n = normMode(m, `${profile}/${mode}`);
    if (n.mode) return modeParams(n.mode);
  } catch { /* fall through */ }
  const ps = new Set(['intensity']);
  for (const s of m.slots || []) if (s.param && s.fixed == null) ps.add(String(s.param));
  for (const p of m.params || []) ps.add(String(p[0]));
  return ps;
}

export function placementsOf(f) {
  const out = [{ universe: Number(f.universe), address: Number(f.address) }];
  for (const x of f.also || []) {
    const m = typeof x === 'string' ? /^(\d+)\/(\d+)$/.exec(x) : null;
    out.push(m ? { universe: +m[1], address: +m[2] } : { universe: Number(x?.universe), address: Number(x?.address) });
  }
  return out;
}

export const alsoText = list => list.slice(1).map(p => key(p.universe, p.address)).join(' ');
export const alsoFromText = text => String(text || '').split(/[\s,]+/).filter(Boolean).map(t => {
  const m = /^(\d+)\/(\d+)$/.exec(t);
  return m ? { universe: +m[1], address: +m[2] } : null;
});

export const spaceUniverses = (doc, spaceId) => {
  const S = doc?.spaces?.[spaceId];
  if (!S) return [];
  return (Array.isArray(S.universes) ? S.universes.map(Number) : Object.keys(S.universes || {}).map(Number)).filter(Number.isFinite).sort((a, b) => a - b);
};

// Who owns each address now: Map "u/a" -> fixture id, over every fixture not in `skip`, every placement.
export function occupancy(doc, skip = new Set()) {
  const occ = new Map();
  for (const [id, f] of Object.entries(doc?.fixtures || {})) {
    if (id.startsWith('_') || !f || skip.has(id)) continue;
    const w = footprintOf(doc, f.profile, f.mode);
    for (const p of placementsOf(f)) for (let a = p.address; a < p.address + w; a++) if (!occ.has(key(p.universe, a))) occ.set(key(p.universe, a), id);
  }
  return occ;
}

const hits = (occ, u, a, w) => {
  const by = new Map();
  for (let i = a; i < a + w; i++) {
    const o = occ.get(key(u, i));
    if (!o) continue;
    const r = by.get(o) || { id: o, from: i, to: i };
    r.to = i; by.set(o, r);
  }
  return [...by.values()];
};

// Problems for one fixture. spec = { id, profile, mode, space, placements: [{ universe, address }] }.
// Kinds: nomode, overflow (past 512 or below 1), nouniverse (not in the fixture's space), overlap, self (two of its own addresses touch).
export function fitCheck(doc, spec, occIn = null) {
  const w = footprintOf(doc, spec.profile, spec.mode);
  const problems = [];
  if (!w) return { w, problems: [{ kind: 'nomode', index: 0 }], ok: false };
  const occ = new Map(occIn || occupancy(doc, new Set([spec.id])));
  const space = spec.space != null ? spaceUniverses(doc, spec.space) : null;
  spec.placements.forEach((p, index) => {
    if (!Number.isInteger(p.universe) || !Number.isInteger(p.address)) { problems.push({ kind: 'bad', index }); return; }
    if (space && !space.includes(p.universe)) problems.push({ kind: 'nouniverse', index, universe: p.universe });
    if (p.address < 1 || p.address + w - 1 > 512) { problems.push({ kind: 'overflow', index, end: p.address + w - 1 }); return; }
    const hit = hits(occ, p.universe, p.address, w);
    if (hit.length) problems.push({ kind: 'overlap', index, universe: p.universe, address: p.address, with: hit.map(h => ({ ...h, label: doc.fixtures?.[h.id]?.label || h.id })) });
    for (let a = p.address; a < p.address + w; a++) if (!occ.has(key(p.universe, a))) occ.set(key(p.universe, a), spec.id);
    if (hit.length === 0 && spec.placements.slice(0, index).some(q => q.universe === p.universe && q.address < p.address + w && p.address < q.address + w)) problems.push({ kind: 'self', index });
  });
  return { w, problems, ok: !problems.length };
}

// First gap of w addresses: from `from` to the end of its universe, then back to 1, then the space's other universes.
export function nextFree(doc, occ, space, w, from) {
  const unis = spaceUniverses(doc, space);
  if (!unis.length || !w || w > 512) return null;
  const start = unis.includes(from?.universe) ? unis.indexOf(from.universe) : 0;
  const order = [...unis.slice(start), ...unis.slice(0, start)];
  const free = (u, a) => { for (let i = a; i < a + w; i++) if (occ.has(key(u, i))) return false; return true; };
  for (const [n, u] of order.entries()) {
    const first = n === 0 && from ? Math.max(1, from.address) : 1;
    for (let a = first; a + w - 1 <= 512; a++) if (free(u, a)) return { universe: u, address: a };
    if (n === 0 && first > 1) for (let a = 1; a < first && a + w - 1 <= 512; a++) if (free(u, a)) return { universe: u, address: a };
  }
  return null;
}

// What the new mode drops, and what in the show still sets it on this channel. Looks, overlays, presets and home/safe
// blocks keep the value; the engine ignores a parameter the fixture does not have.
export function lostParams(doc, id, profile, mode) {
  const f = doc?.fixtures?.[id];
  const was = f ? paramsOf(doc, f.profile, f.mode) : new Set();
  const now = paramsOf(doc, profile, mode);
  // x / y (colour as CIE xy) follow the emitters; they are not shown as parameters of their own.
  const shown = p => p !== 'x' && p !== 'y';
  const lost = [...was].filter(p => !now.has(p) && shown(p)), gained = [...now].filter(p => !was.has(p) && shown(p));
  const used = { looks: [], overlays: [], presets: [], homes: [] };
  if (!lost.length) return { lost, gained, used, count: 0 };
  const touches = block => isObj(block) && isObj(block[id]) && lost.some(p => p in block[id]);
  for (const [k, L] of Object.entries(doc.looks || {})) if (touches(L?.set)) used.looks.push(k);
  for (const [k, O] of Object.entries(doc.overlays || {})) if (touches(O?.set)) used.overlays.push(k);
  for (const [k, P] of Object.entries(doc.presets || {})) if (touches(P?.values)) used.presets.push(k);
  for (const [k, S] of Object.entries(doc.spaces || {})) if (touches(S?.home) || touches(S?.safe)) used.homes.push(k);
  return { lost, gained, used, count: used.looks.length + used.overlays.length + used.presets.length + used.homes.length };
}

// Several fixtures to one profile and mode. They are lifted off the map, then put back in address order: a fixture
// stays where it is if it still fits, otherwise (policy "next") it takes the next free gap, or (policy "keep") the row
// is blocked. A row with no gap anywhere in its space is blocked either way.
export function planReassign(doc, ids, to, policy = 'next') {
  const sel = ids.filter(id => doc.fixtures?.[id]).sort((a, b) => {
    const A = doc.fixtures[a], B = doc.fixtures[b];
    return Number(A.universe) - Number(B.universe) || Number(A.address) - Number(B.address);
  });
  const occ = occupancy(doc, new Set(sel));
  const w = footprintOf(doc, to.profile, to.mode);
  const rows = sel.map(id => {
    const f = doc.fixtures[id];
    const from = placementsOf(f), placed = [];
    let status = 'KEEP', block = null;
    for (const p of from) {
      let q = p;
      const bad = !w || p.address < 1 || p.address + w - 1 > 512 || hits(occ, p.universe, p.address, w).length > 0;
      if (bad) {
        q = policy === 'next' && w ? nextFree(doc, occ, f.space, w, p) : null;
        if (q) status = 'MOVED';
        else { block = !w ? 'NO MODE' : policy === 'next' ? 'NO ROOM' : p.address + w - 1 > 512 ? 'PAST 512' : 'OVERLAP'; q = p; }
      }
      placed.push(q);
      if (!block) for (let a = q.address; a < q.address + w; a++) occ.set(key(q.universe, a), id);
    }
    return { id, label: f.label || id, from, to: placed, w, status: block || status, blocked: !!block, drops: lostParams(doc, id, to.profile, to.mode) };
  });
  return { rows, w, ok: rows.length > 0 && rows.every(r => !r.blocked), moved: rows.filter(r => r.status === 'MOVED').length, blocked: rows.filter(r => r.blocked).length };
}

export function applyPlan(doc, plan, to) {
  const all = { ...(doc.fixtures || {}) };
  for (const r of plan.rows) {
    const f = { ...all[r.id], profile: to.profile, mode: to.mode, universe: r.to[0].universe, address: r.to[0].address };
    if (r.to.length > 1) f.also = r.to.slice(1).map(p => key(p.universe, p.address)); else delete f.also;
    all[r.id] = f;
  }
  return all;
}
