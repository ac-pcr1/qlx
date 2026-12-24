// Room editor page: plan view of one space at a time. Drag positions, set pieces, talent marks and fixtures; edit
// fields in the inspector. Writes the same room spec tools/room/room-pack.js reads, and builds rig.json + model.glb
// in the page. Not part of the controller.
import { roomProblems, POSITION_TYPES, SET_TYPES, ROOM_MATS } from '../room.js';
import {
  blankSpec, normalize, spaceOf, shapeOf, itemOf, unitOf, addSpace, addPosition, addSet, addMark, addFixture, placed,
  dragItem, dropFixture, dropAim, removeItem, setField, retype, packFiles, LINE_TYPES, POINT_TYPES,
  eosSheets, roomFromEosText, underlayFromEos, underlayFromSvg, fitUnderlay, clearUnderlay, elevationOf, setHeight,
} from './model.js';

const $ = s => document.querySelector(s);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const N = v => (v === '' || v == null ? null : Number.isFinite(+v) ? +v : null);
const r2 = v => Math.round(v * 100) / 100;
// Served by a QLX look server (/viewer/room/editor/): opens the show's room and SAVE TO QLX rebuilds its viewer pack.
const QLX = location.pathname.startsWith('/viewer/room/');
const STORE = QLX ? 'qlx-room-editor:qlx' : 'qlx-room-editor';
const KIND_COL = { spot: '#f0a030', fresnel: '#e8cf60', panel: '#8fd0ff' };
const POS_COL = { pipe: '#8a929e', truss: '#b0b4bc', catwalk: '#6a707a', boom: '#c8ccd4', stand: '#c8ccd4', grid: '#5c636e' };
const rgb = m => { const c = ROOM_MATS[m] || ROOM_MATS.set; return `rgb(${c.map(v => Math.round(v * 255)).join(',')})`; };
const SET_MAT = { box: 'set', wall: 'flat', screen: 'screen', green: 'green' };

const S = {
  spec: null, space: null, sel: { t: 'space' }, tool: null, view: { x0: -30, z0: -20, s: 10 },
  hist: [], fut: [], drag: null, pan: null, placed: { fixtures: {}, notes: [], problems: [] }, msg: '', info: '',
  eos: null, eosSheets: [], ulUrl: { svg: null, url: '' },
};
const ulUrl = svgText => {
  if (S.ulUrl.svg !== svgText) S.ulUrl = { svg: svgText, url: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svgText)}` };
  return S.ulUrl.url;
};

// ---------------------------------------------------------------- state
function load(spec) {
  S.spec = spec; S.space = spec.spaces[0]?.id || null; S.sel = { t: 'space' }; S.hist = []; S.fut = [];
  fit(); refresh();
}
function snapshot() { S.hist.push(JSON.stringify(S.spec)); if (S.hist.length > 50) S.hist.shift(); S.fut = []; }
function commit() { try { localStorage.setItem(STORE, JSON.stringify(S.spec)); } catch {} refresh(); }
function undo() { if (!S.hist.length) return; S.fut.push(JSON.stringify(S.spec)); S.spec = JSON.parse(S.hist.pop()); fixSel(); commit(); }
function redo() { if (!S.fut.length) return; S.hist.push(JSON.stringify(S.spec)); S.spec = JSON.parse(S.fut.pop()); fixSel(); commit(); }
function fixSel() { if (!spaceOf(S.spec, S.space)) S.space = S.spec.spaces[0]?.id; if (!itemOf(S.spec, S.space, S.sel)) S.sel = { t: 'space' }; }
function refresh() { S.placed = placed(S.spec); draw(); inspector(); top(); }

const sp = () => spaceOf(S.spec, S.space);
const u = () => unitOf(S.spec);
const step = e => ($('#snap').checked && !e?.shiftKey ? 0.5 * u() : 0.01);
const snap = (v, e) => { const k = step(e); return Math.round(v / k) * k; };
const radius = () => Math.max(1 * u(), 14 / S.view.s);

// ---------------------------------------------------------------- view
const svg = $('#plan');
function size() { const r = svg.getBoundingClientRect(); return { w: r.width || 800, h: r.height || 600, left: r.left, top: r.top }; }
function toLocal(e) { const r = size(); return [S.view.x0 + (e.clientX - r.left) / S.view.s, S.view.z0 + (e.clientY - r.top) / S.view.s]; }
function fit() {
  const s = sp(); if (!s) return;
  const W = N(s.width) || 40, D = N(s.depth) || 30, r = size(), k = Math.min(r.w / (W * 1.15), r.h / (D * 1.15));
  S.view = { s: k, x0: -r.w / k / 2, z0: -r.h / k / 2 };
}
function zoom(f, at) {
  const r = size(), [cx, cz] = at || [S.view.x0 + r.w / S.view.s / 2, S.view.z0 + r.h / S.view.s / 2];
  const s = Math.min(400, Math.max(0.5, S.view.s * f));
  S.view = { s, x0: cx - (cx - S.view.x0) * (S.view.s / s), z0: cz - (cz - S.view.z0) * (S.view.s / s) };
  draw();
}

// ---------------------------------------------------------------- draw
const isSel = ref => S.sel && ref && S.sel.t === ref.t && String(S.sel.id ?? S.sel.i) === String(ref.id ?? ref.i);
const R = ref => `data-ref='${esc(JSON.stringify(ref))}'`;

function draw() {
  const s = sp(); const r = size(), k = S.view.s;
  svg.setAttribute('viewBox', `${S.view.x0} ${S.view.z0} ${r.w / k} ${r.h / k}`);
  if (!s) { svg.innerHTML = ''; return; }
  const U = u(), W = N(s.width) || 0, D = N(s.depth) || 0, px = n => n / k, fs = 11 / k;
  const out = [];
  const lbl = (x, z, t, anchor = 'start') => `<text class="lbl" x="${x}" y="${z}" font-size="${fs}" text-anchor="${anchor}">${esc(t)}</text>`;
  // Floor and a 5 ft (1 m) grid over it.
  out.push(`<rect x="${-W / 2}" y="${-D / 2}" width="${W}" height="${D}" fill="#1d2026" stroke="#3a404a" vector-effect="non-scaling-stroke"/>`);
  const g = (U === 1 ? 5 : 1) * (k < 3 ? 2 : 1), lines = [];
  for (let x = Math.ceil(-W / 2 / g) * g; x <= W / 2; x += g) lines.push(`M${x} ${-D / 2}V${D / 2}`);
  for (let z = Math.ceil(-D / 2 / g) * g; z <= D / 2; z += g) lines.push(`M${-W / 2} ${z}H${W / 2}`);
  out.push(`<path d="${lines.join('')}" stroke="#262a31" stroke-width="1" vector-effect="non-scaling-stroke" fill="none"/>`);
  out.push(`<path d="M${-px(6)} 0H${px(6)}M0 ${-px(6)}V${px(6)}" stroke="#454c57" vector-effect="non-scaling-stroke"/>`);
  // Underlay: a reference drawing (magic sheet or SVG), drawn as an image so nothing in it runs or takes clicks.
  const ul = s.underlay;
  if (ul?.svg && !ul.hide && Array.isArray(ul.viewBox)) {
    const [vx, vy, vw, vh] = ul.viewBox;
    out.push(`<g transform="translate(${N(ul.x) ?? 0} ${N(ul.z) ?? 0}) rotate(${N(ul.rot) ?? 0}) scale(${N(ul.scale) ?? 1})" opacity="${N(ul.opacity) ?? 0.45}" pointer-events="none">`
      + `<image href="${ulUrl(ul.svg)}" x="${vx}" y="${vy}" width="${vw}" height="${vh}" preserveAspectRatio="none"/></g>`);
  }
  // Walls and cyc.
  const walls = s.walls === true ? {} : s.walls && typeof s.walls === 'object' ? s.walls : null;
  out.push(lbl(-W / 2, -D / 2 - (walls ? N(walls.thickness) ?? 0.5 * U : 0) - px(5), `${s.name || s.id}  ${W} x ${D} ${S.spec.units}  UPSTAGE`));
  if (walls) {
    const th = N(walls.thickness) ?? 0.5 * U;
    for (const side of walls.sides || ['back', 'left', 'right']) {
      const b = { back: [-W / 2 - th, -D / 2 - th, W + 2 * th, th], front: [-W / 2 - th, D / 2, W + 2 * th, th], left: [-W / 2 - th, -D / 2, th, D], right: [W / 2, -D / 2, th, D] }[side];
      if (b) out.push(`<rect x="${b[0]}" y="${b[1]}" width="${b[2]}" height="${b[3]}" fill="#4a4f58"/>`);
    }
  }
  if (s.cyc) {
    const side = s.cyc.side || 'back', along = side === 'back' || side === 'front', len = N(s.cyc.width) ?? (along ? W : D) - 2 * U, at = N(s.cyc.at) ?? 0;
    const cove = N(s.cyc.cove) ?? 0, e = (along ? D : W) / 2 - 0.5 * U, sg = side === 'back' || side === 'left' ? -1 : 1;
    const a = along ? [at - len / 2, sg * e] : [sg * e, at - len / 2], b = along ? [at + len / 2, sg * e] : [sg * e, at + len / 2];
    out.push(`<path d="M${a[0]} ${a[1]}L${b[0]} ${b[1]}" stroke="#e6e6e6" stroke-width="3" vector-effect="non-scaling-stroke"/>`);
    if (cove) { const c = along ? [0, -sg * cove] : [-sg * cove, 0]; out.push(`<path d="M${a[0] + c[0]} ${a[1] + c[1]}L${b[0] + c[0]} ${b[1] + c[1]}" stroke="#e6e6e6" stroke-dasharray="4 3" vector-effect="non-scaling-stroke"/>`); }
  }
  // Set pieces.
  s.set.forEach((p, i) => {
    const ref = { t: 'set', i }, t = p.type || 'box', w = N(p.w) ?? (t === 'column' ? 1.5 * U : 1), d = N(p.d) ?? w;
    const col = rgb(p.mat && ROOM_MATS[p.mat] ? p.mat : SET_MAT[t] || t), on = isSel(ref);
    out.push(`<g transform="translate(${N(p.x) ?? 0} ${N(p.z) ?? 0}) rotate(${-(N(p.rot) || 0)})">`
      + `<rect ${R(ref)} x="${-w / 2}" y="${-d / 2}" width="${w}" height="${d}" fill="${col}" fill-opacity=".55" stroke="${on ? '#4aa3ff' : col}" stroke-width="${on ? 2 : 1}" vector-effect="non-scaling-stroke" style="cursor:move"/>`
      + (on && t !== 'column' ? `<rect ${R({ t: 'set', i, handle: 'size' })} class="hdl" x="${w / 2 - px(5)}" y="${d / 2 - px(5)}" width="${px(10)}" height="${px(10)}"/>` : '')
      + `</g>`);
    out.push(lbl((N(p.x) ?? 0), (N(p.z) ?? 0) + fs * 0.35, p.name || t, 'middle'));
  });
  // Positions.
  for (const q of s.positions) {
    const ref = { t: 'pos', id: q.id }, on = isSel(ref), sh = shapeOf(s, q, U), t = q.type || 'pipe', col = on ? '#4aa3ff' : POS_COL[t] || '#8a929e';
    if (!sh) continue;
    if (sh.kind === 'line') {
      const d = `M${sh.a[0]} ${sh.a[1]}L${sh.b[0]} ${sh.b[1]}`;
      if (t === 'catwalk') out.push(`<path d="${d}" stroke="${col}" stroke-opacity=".5" stroke-width="${N(q.width) ?? 3 * U}"/>`);
      out.push(`<path d="${d}" stroke="${col}" stroke-width="${t === 'truss' ? 6 : 3}" vector-effect="non-scaling-stroke"/>`);
      out.push(`<path ${R(ref)} d="${d}" stroke="transparent" stroke-width="16" vector-effect="non-scaling-stroke" style="cursor:move"/>`);
      if (on) { out.push(`<circle ${R({ t: 'pos', id: q.id, end: 'from' })} class="hdl" cx="${sh.a[0]}" cy="${sh.a[1]}" r="${px(6)}"/>`); out.push(`<circle ${R({ t: 'pos', id: q.id, end: 'to' })} class="hdl" cx="${sh.b[0]}" cy="${sh.b[1]}" r="${px(6)}"/>`); }
      out.push(lbl(sh.a[0] + (sh.axis === 'x' ? -px(4) : px(4)), sh.a[1] + (sh.axis === 'x' ? fs * 0.35 : -px(4)), q.id, sh.axis === 'x' ? 'end' : 'start'));
    } else if (sh.kind === 'point') {
      const [x, z] = sh.p, rr = t === 'stand' ? 1.2 * U : 0.6 * U;
      out.push(`<circle ${R(ref)} cx="${x}" cy="${z}" r="${rr}" fill="#2a2e36" stroke="${col}" stroke-width="2" vector-effect="non-scaling-stroke" style="cursor:move"/>`);
      out.push(`<circle cx="${x}" cy="${z}" r="${px(2.5)}" fill="${col}"/>`);
      out.push(lbl(x + rr + px(3), z - rr, q.id));
    } else if (sh.kind === 'rect') {
      const [a, b] = [sh.a, sh.b], x = Math.min(a[0], b[0]), z = Math.min(a[1], b[1]), w = Math.abs(b[0] - a[0]), h = Math.abs(b[1] - a[1]);
      const sx = Math.abs(N(q.spacing?.[0]) || 5 * U), sz = Math.abs(N(q.spacing?.[1]) || 5 * U), gl = [];
      for (let xx = x, n = 0; xx <= x + w + 1e-6 && n < 500; xx += sx, n++) gl.push(`M${xx} ${z}V${z + h}`);
      for (let zz = z, n = 0; zz <= z + h + 1e-6 && n < 500; zz += sz, n++) gl.push(`M${x} ${zz}H${x + w}`);
      out.push(`<path d="${gl.join('')}" stroke="${col}" stroke-opacity=".6" vector-effect="non-scaling-stroke" fill="none"/>`);
      out.push(`<rect ${R(ref)} x="${x}" y="${z}" width="${w}" height="${h}" fill="none" stroke="${col}" stroke-width="2" pointer-events="stroke" vector-effect="non-scaling-stroke" style="cursor:move"/>`);
      out.push(`<rect x="${x}" y="${z}" width="${w}" height="${h}" fill="none" stroke="transparent" stroke-width="14" pointer-events="stroke" vector-effect="non-scaling-stroke" ${R(ref)}/>`);
      if (on) { out.push(`<circle ${R({ t: 'pos', id: q.id, end: 'from' })} class="hdl" cx="${a[0]}" cy="${a[1]}" r="${px(6)}"/>`); out.push(`<circle ${R({ t: 'pos', id: q.id, end: 'to' })} class="hdl" cx="${b[0]}" cy="${b[1]}" r="${px(6)}"/>`); }
      out.push(lbl(x, z - px(4), q.id));
    }
  }
  // Talent marks.
  for (const a of s.areas) {
    const ref = { t: 'mark', id: a.id }, on = isSel(ref), x = N(a.x) ?? 0, z = N(a.z) ?? 0, rr = 0.8 * U, col = on ? '#4aa3ff' : '#3ad29f';
    out.push(`<circle ${R(ref)} cx="${x}" cy="${z}" r="${rr}" fill="#3ad29f" fill-opacity=".15" stroke="${col}" stroke-width="2" vector-effect="non-scaling-stroke" style="cursor:move"/>`);
    out.push(`<path d="M${x - rr} ${z}H${x + rr}M${x} ${z - rr}V${z + rr}" stroke="${col}" vector-effect="non-scaling-stroke" pointer-events="none"/>`);
    out.push(lbl(x, z + rr + fs, a.name || a.id, 'middle'));
  }
  // Fixtures: head, aim line, aim handle when selected.
  const dr = S.drag;
  for (const f of S.spec.fixtures) {
    if (f.space !== s.id) continue;
    const pl = S.placed.fixtures[f.id]; if (!pl) continue;
    const ref = { t: 'fix', id: f.id }, on = isSel(ref) || (S.sel?.t === 'aim' && S.sel.id === f.id);
    let p = [pl.pos[0], pl.pos[2]], tg = [pl.target[0], pl.target[2]];
    if (dr?.moved && dr.ref.t === 'fix' && dr.ref.id === f.id) p = dr.at;
    if (dr?.moved && dr.ref.t === 'aim' && dr.ref.id === f.id) tg = dr.at;
    const col = KIND_COL[pl.kind] || KIND_COL.spot, rr = 0.45 * U;
    out.push(`<path d="M${p[0]} ${p[1]}L${tg[0]} ${tg[1]}" stroke="${col}" stroke-opacity="${on ? 0.9 : 0.35}" stroke-dasharray="${on ? '' : '3 3'}" vector-effect="non-scaling-stroke" pointer-events="none"/>`);
    out.push(`<circle ${R(ref)} cx="${p[0]}" cy="${p[1]}" r="${rr}" fill="${col}" stroke="${on ? '#4aa3ff' : '#111'}" stroke-width="${on ? 2.5 : 1}" vector-effect="non-scaling-stroke" style="cursor:move"/>`);
    if (on) out.push(`<circle ${R({ t: 'aim', id: f.id })} class="hdl" cx="${tg[0]}" cy="${tg[1]}" r="${px(6)}" fill-opacity=".8"/>`);
    if (k > 6 || on) out.push(lbl(p[0] + rr + px(2), p[1] - rr, f.id));
  }
  svg.innerHTML = out.join('');
}

// ---------------------------------------------------------------- inspector
function field(label, value, key, type = 'num', opts = null) {
  const id = `f-${key}`;
  if (type === 'select') return `<label>${label}<select data-k="${esc(key)}" id="${id}">${opts.map(([v, t]) => `<option value="${esc(v)}"${String(v) === String(value ?? '') ? ' selected' : ''}>${esc(t)}</option>`).join('')}</select></label>`;
  if (type === 'check') return `<span class="chk"><input type="checkbox" data-k="${esc(key)}"${value ? ' checked' : ''}> ${label}</span>`;
  return `<label>${label}<input data-k="${esc(key)}" id="${id}" ${type === 'num' ? 'type="number" step="any"' : 'type="text"'} value="${esc(value ?? '')}"></label>`;
}

function inspector() {
  const s = sp(), it = itemOf(S.spec, S.space, S.sel), h = [];
  if (!s) { $('#insp').innerHTML = ''; return; }
  const t = S.sel?.t;
  if (!it || t === 'space') {
    h.push(`<h4>ROOM</h4>`, field('NAME', S.spec.name, 'room.name', 'text'), field('UNITS', S.spec.units, 'room.units', 'select', [['ft', 'ft'], ['m', 'm']]));
    h.push(`<h4>SPACE</h4>`, field('ID', s.id, 'id', 'text'), field('NAME', s.name, 'name', 'text'), field('WIDTH', s.width, 'width'), field('DEPTH', s.depth, 'depth'),
      field('HEIGHT', s.height, 'height'), field('GRID HT', s.gridHeight, 'gridHeight'), field('OFFSET X', s.offset?.[0], 'offset.0'), field('OFFSET Z', s.offset?.[1], 'offset.1'));
    const walls = s.walls === true ? { sides: ['back', 'left', 'right'] } : s.walls && typeof s.walls === 'object' ? s.walls : null, sides = walls ? walls.sides || ['back', 'left', 'right'] : [];
    h.push(`<h4>WALLS</h4><div class="row">${['back', 'left', 'right', 'front'].map(w => field(w.toUpperCase(), sides.includes(w), `wall.${w}`, 'check')).join('')}</div>`, field('WALL HT', walls?.height, 'wall.height'));
    h.push(`<h4>CYC</h4>`, field('SIDE', s.cyc ? s.cyc.side || 'back' : '', 'cyc.side', 'select', [['', 'NONE'], ['back', 'BACK'], ['left', 'LEFT'], ['right', 'RIGHT'], ['front', 'FRONT']]));
    if (s.cyc) h.push(field('WIDTH', s.cyc.width, 'cyc.width'), field('HEIGHT', s.cyc.height, 'cyc.height'), field('AT', s.cyc.at, 'cyc.at'), field('COVE', s.cyc.cove, 'cyc.cove'));
    const ul = s.underlay, sheets = S.eos && ul?.sheet != null && S.eosFor === ul.name.replace(/ MS .*$/, '') ? S.eosSheets : null;
    h.push(`<h4>UNDERLAY</h4>`);
    if (ul) {
      h.push(`<div class="row" style="color:var(--dim)">${esc(ul.name || 'drawing')}</div>`);
      if (sheets) h.push(field('SHEET', ul.sheet, 'ul.sheet', 'select', sheets.map(q => [q.number, `${q.number}${q.label ? ` ${q.label}` : ''}${q.symbols ? ` (${q.symbols} CH)` : ''}`])));
      h.push(field('OPACITY', ul.opacity, 'ul.opacity'), field('SCALE', ul.scale, 'ul.scale'), field('ROT', ul.rot, 'ul.rot'), field('X', ul.x, 'ul.x'), field('Z', ul.z, 'ul.z'),
        `<div class="row">${field('SHOW', !ul.hide, 'ul.show', 'check')}</div>`,
        `<div class="row"><button id="ulfit"${ul.symbols?.length ? '' : ' disabled'} title="Line the sheet up with the placed fixtures">FIT TO RIG</button><button id="ulload">LOAD</button><button id="ulclear">CLEAR</button></div>`);
    } else h.push(`<div class="row"><button id="ulload" title="Eos ASCII export (.asc) magic sheet, or an SVG">LOAD .ASC / .SVG</button></div>`);
    h.push(`<div class="row"><button id="delspace"${S.spec.spaces.length < 2 ? ' disabled' : ''}>DELETE SPACE</button></div>`);
    if (s.positions.length) h.push(`<h4>POSITIONS</h4><div class="row">${s.positions.map(q => `<button data-pick='${esc(JSON.stringify({ t: 'pos', id: q.id }))}'>${esc(q.id)}</button>`).join('')}</div>`);
  } else if (t === 'pos') {
    const ty = it.type || 'pipe', ax = it.axis || 'x', on = S.spec.fixtures.filter(f => f.space === s.id && String(f.position) === String(it.id)).length;
    h.push(`<h4>POSITION</h4>`, field('ID', it.id, 'id', 'text'), field('TYPE', ty, 'type', 'select', POSITION_TYPES.map(v => [v, v.toUpperCase()])));
    if (LINE_TYPES.includes(ty)) {
      h.push(field('AXIS', ax, 'axis', 'select', [['x', 'X (ACROSS)'], ['z', 'Z (DEPTH)'], ...(ty === 'pipe' ? [['y', 'Y (VERTICAL)']] : [])]));
      if (ax === 'y') h.push(field('X', it.x, 'x'), field('Z', it.z, 'z'), field('BOTTOM', it.from, 'from'), field('TOP', it.to, 'to'));
      else h.push(field('AT', it.at, 'at'), field('HEIGHT', it.height, 'height'), field('FROM', it.from, 'from'), field('TO', it.to, 'to'));
      if (ty === 'catwalk') h.push(field('WIDTH', it.width, 'width'));
      if (ty === 'truss') h.push(`<div class="row">${field('LEGS', it.legs, 'legs', 'check')}</div>`);
    } else if (POINT_TYPES.includes(ty)) h.push(field('X', it.x, 'x'), field('Z', it.z, 'z'), field('HEIGHT', it.height, 'height'), field('BASE', it.base, 'base'));
    else if (ty === 'grid') h.push(field('HEIGHT', it.height, 'height'), field('SPACING X', it.spacing?.[0], 'spacing.0'), field('SPACING Z', it.spacing?.[1], 'spacing.1'),
      field('FROM X', it.from?.[0], 'from.0'), field('FROM Z', it.from?.[1], 'from.1'), field('TO X', it.to?.[0], 'to.0'), field('TO Z', it.to?.[1], 'to.1'));
    else if (ty === 'floor') h.push(field('HEIGHT', it.height, 'height'));
    h.push(`<div class="row" style="color:var(--dim)">${on} FIXTURES</div>`);
  } else if (t === 'set') {
    h.push(`<h4>SET</h4>`, field('NAME', it.name, 'name', 'text'), field('TYPE', it.type || 'box', 'type', 'select', SET_TYPES.map(v => [v, v.toUpperCase()])),
      field('X', it.x, 'x'), field('Z', it.z, 'z'), field('BASE Y', it.y, 'y'), field('W', it.w, 'w'), field('D', it.d, 'd'), field('H', it.h, 'h'), field('ROT', it.rot, 'rot'),
      field('MAT', it.mat, 'mat', 'select', [['', 'BY TYPE'], ...Object.keys(ROOM_MATS).map(m => [m, m.toUpperCase()])]));
  } else if (t === 'mark') {
    h.push(`<h4>MARK</h4>`, field('ID', it.id, 'id', 'text'), field('NAME', it.name, 'name', 'text'), field('X', it.x, 'x'), field('Y', it.y, 'y'), field('Z', it.z, 'z'));
  } else if (t === 'fix' || t === 'aim') {
    const pl = S.placed.fixtures[it.id], aimKind = it.aim?.area != null ? `area:${it.aim.area}` : Array.isArray(it.aim) ? 'point' : '';
    h.push(`<h4>FIXTURE</h4>`, field('ID', it.id, 'id', 'text'), field('LABEL', it.label, 'label', 'text'), field('TYPE', it.type, 'type', 'text'),
      field('KIND', it.kind, 'kind', 'select', [['', 'BY TYPE'], ['spot', 'SPOT'], ['fresnel', 'FRESNEL'], ['panel', 'PANEL']]),
      field('POSITION', it.position, 'position', 'select', [['', 'NONE'], ...s.positions.map(q => [q.id, q.id])]), field('AT', it.at, 'at'),
      field('POS X', it.pos?.[0], 'pos.0'), field('POS Y', it.pos?.[1], 'pos.1'), field('POS Z', it.pos?.[2], 'pos.2'),
      field('AIM', aimKind, 'aim', 'select', [['', 'AUTO'], ['point', 'POINT'], ...s.areas.map(a => [`area:${a.id}`, `MARK ${a.name || a.id}`])]));
    if (Array.isArray(it.aim)) h.push(field('AIM X', it.aim[0], 'aim.0'), field('AIM Y', it.aim[1], 'aim.1'), field('AIM Z', it.aim[2], 'aim.2'));
    h.push(`<div class="row" style="color:var(--dim)">${pl ? `HEAD ${pl.pos.join(', ')}<br>AIM ${pl.target.map(r2).join(', ')}` : 'NOT PLACED'}</div>`);
  }
  if (it && t !== 'space') h.push(`<div class="row"><button id="del">DELETE</button></div>`);
  // Side view of a vertical pipe, boom or stand: the plan stacks its fixtures on one point, here they drag up and down.
  const ev = t === 'pos' ? elevationOf(S.spec, S.space, it.id) : (t === 'fix' || t === 'aim') && it?.position != null ? elevationOf(S.spec, S.space, it.position) : null;
  if (ev) h.push(`<h4>SIDE VIEW ${esc(ev.id)}</h4>`, sideView(ev, t === 'pos' ? null : String(it.id)), `<div class="row" style="color:var(--dim)">DRAG: HEIGHT (AT) · SHIFT: NO SNAP</div>`);
  const probs = roomProblems(S.spec), notes = S.placed.notes || [];
  h.push(`<div id="msgs">${probs.map(p => `<div class="bad">${esc(p)}</div>`).join('')}${notes.map(n => `<div>${esc(n)}</div>`).join('')}${S.msg ? `<div class="bad">${esc(S.msg)}</div>` : ''}${S.info ? `<div>${esc(S.info)}</div>` : ''}</div>`);
  $('#insp').innerHTML = h.join('');
}

// SVG of one vertical position from the side. Height runs up; fixtures at the same height sit side by side.
const SV = { w: 240, h: 300, top: 14, bottom: 22 };
function sideView(ev, selId) {
  const k = (SV.h - SV.top - SV.bottom) / ev.room, Y = y => r2(SV.h - SV.bottom - y * k), cx = 120, u1 = u();
  const step = (ev.room / u1 > 40 ? 10 : 5) * u1, out = [];
  for (let y = 0; y <= ev.room + 1e-6; y += step) out.push(`<line x1="34" x2="${SV.w - 4}" y1="${Y(y)}" y2="${Y(y)}" stroke="#2c313a"/><text x="30" y="${Y(y) + 4}" text-anchor="end" fill="#8a919c" font-size="10">${r2(y)}</text>`);
  out.push(`<line x1="34" x2="${SV.w - 4}" y1="${Y(0)}" y2="${Y(0)}" stroke="#5c636e" stroke-width="2"/>`);
  out.push(`<line x1="${cx}" x2="${cx}" y1="${Y(ev.lo)}" y2="${Y(ev.hi)}" stroke="#8a929e" stroke-width="4" stroke-linecap="round"/>`);
  const byAt = new Map();
  for (const f of ev.fixtures) { const key = r2(f.at); byAt.set(key, [...(byAt.get(key) || []), f]); }
  for (const [, row] of byAt) row.forEach((f, i) => {
    const x = cx + (i - (row.length - 1) / 2) * 26, y = Y(f.at), on = f.id === selId;
    out.push(`<g data-elev="${esc(f.id)}" style="cursor:ns-resize"><line x1="${cx}" x2="${x}" y1="${y}" y2="${y}" stroke="#8a929e"/>`
      + `<circle cx="${x}" cy="${y}" r="8" fill="${on ? '#4aa3ff' : '#f0a030'}" stroke="#111" fill-opacity="${f.set ? 1 : 0.5}"/>`
      + `<text x="${x + 11}" y="${y + 4}" fill="#d6dae1" font-size="10">${esc(f.id)} · ${r2(f.at)}</text></g>`);
  });
  return `<svg id="elev" width="100%" viewBox="0 0 ${SV.w} ${SV.h}" data-k="${k}" style="touch-action:none;background:#14171c;border:1px solid var(--line)">${out.join('')}</svg>`;
}
// Drag a fixture in the side view: the dot follows, the height is written on release.
let elevDrag = null;
const elevY = e => { const svgEl = $('#elev'), r = svgEl.getBoundingClientRect(), k = +svgEl.dataset.k; const py = (e.clientY - r.top) * (SV.h / r.height); return (SV.h - SV.bottom - py) / k; };
$('#insp').addEventListener('pointerdown', e => {
  const g = e.target.closest('[data-elev]'); if (!g) return;
  e.preventDefault(); g.setPointerCapture?.(e.pointerId);
  elevDrag = { id: g.dataset.elev, g, moved: false };
});
$('#insp').addEventListener('pointermove', e => {
  if (!elevDrag) return;
  const y = elevY(e), k = +$('#elev').dataset.k, sy = SV.h - SV.bottom - y * k;
  const c = elevDrag.g.querySelector('circle'), tx = elevDrag.g.querySelector('text'), ln = elevDrag.g.querySelector('line');
  c.setAttribute('cy', sy); tx.setAttribute('y', sy + 4); ln.setAttribute('y1', sy); ln.setAttribute('y2', sy);
  tx.textContent = `${elevDrag.id} · ${r2(y)}`; elevDrag.moved = true; elevDrag.y = y; elevDrag.shift = e.shiftKey;
});
const endElev = () => {
  if (!elevDrag) return;
  const d = elevDrag; elevDrag = null;
  if (!d.moved) { S.sel = { t: 'fix', id: d.id }; inspector(); draw(); return; }
  snapshot(); setHeight(S.spec, S.space, d.id, d.y, { snap: !d.shift }); S.sel = { t: 'fix', id: d.id }; commit();
};
$('#insp').addEventListener('pointerup', endElev);
$('#insp').addEventListener('pointercancel', endElev);

// One inspector field changed.
function edit(key, raw, checked) {
  const s = sp(), it = itemOf(S.spec, S.space, S.sel);
  snapshot(); S.msg = '';
  const num = v => (v === '' ? null : N(v));
  const setArr = (obj, k, i, v, len) => { const a = Array.isArray(obj[k]) ? [...obj[k]] : new Array(len).fill(null); a[i] = v; obj[k] = a.every(x => x == null) ? undefined : a; if (obj[k] === undefined) delete obj[k]; };
  S.info = '';
  if (key.startsWith('ul.') && s?.underlay) {
    const ul = s.underlay, k = key.slice(3);
    if (k === 'show') { if (checked) delete ul.hide; else ul.hide = true; }
    else if (k === 'sheet') { if (S.eos) { underlayFromEos(S.spec, S.space, S.eos, raw); fitQuiet(); } }
    else if (k === 'opacity') ul.opacity = Math.min(1, Math.max(0, num(raw) ?? 0.45));
    else if (k === 'scale') { if (num(raw) > 0) ul.scale = num(raw); else S.msg = 'scale above 0'; }
    else ul[k] = num(raw) ?? 0;
    return commit();
  }
  if (key === 'room.name') S.spec.name = raw;
  else if (key === 'room.units') S.spec.units = raw;
  else if (S.sel.t === 'space' || !it) {
    if (key === 'id') { S.msg = setField(S.spec, S.space, { t: 'space' }, 'id', raw) || ''; if (!S.msg) S.space = raw.trim(); }
    else if (key === 'name') s.name = raw;
    else if (key.startsWith('offset.')) setArr(s, 'offset', +key.slice(7), num(raw), 2);
    else if (key.startsWith('wall.')) {
      const w = key.slice(5);
      let walls = s.walls === true ? { sides: ['back', 'left', 'right'] } : s.walls && typeof s.walls === 'object' ? { ...s.walls } : { sides: [] };
      walls.sides = [...(walls.sides || ['back', 'left', 'right'])];
      if (w === 'height') { if (num(raw) == null) delete walls.height; else walls.height = num(raw); }
      else walls.sides = checked ? [...new Set([...walls.sides, w])] : walls.sides.filter(x => x !== w);
      if (walls.sides.length) s.walls = walls; else delete s.walls;
    } else if (key === 'cyc.side') { if (!raw) delete s.cyc; else s.cyc = { ...(s.cyc || {}), side: raw }; }
    else if (key.startsWith('cyc.')) { const k = key.slice(4); if (num(raw) == null) delete s.cyc[k]; else s.cyc[k] = num(raw); }
    else if (['width', 'depth'].includes(key)) { if (num(raw) > 0) s[key] = num(raw); else S.msg = `${key} above 0`; }
    else { if (num(raw) == null) delete s[key]; else s[key] = num(raw); }
  } else {
    const t = S.sel.t;
    if (key === 'id') { const e = setField(S.spec, S.space, S.sel, 'id', raw); S.msg = e || ''; if (!e) S.sel = { ...S.sel, id: raw.trim() }; }
    else if (t === 'pos' && key === 'type') retype(S.spec, S.space, it.id, raw);
    else if (['name', 'label', 'type', 'mat', 'kind', 'axis'].includes(key)) { if (raw === '') delete it[key]; else it[key] = raw; }
    else if (key === 'legs') { if (checked) it.legs = true; else delete it.legs; }
    else if (key === 'position') { if (raw) it.position = raw; else delete it.position; delete it.at; }
    else if (key === 'aim') {
      if (!raw) delete it.aim;
      else if (raw === 'point') { const pl = S.placed.fixtures[it.id]; it.aim = pl ? pl.target.map(r2) : [0, r2(5.2 * u()), 0]; }
      else it.aim = { area: raw.slice(5) };
    } else if (/^(pos|aim)\.\d$/.test(key)) { const [k, i] = key.split('.'); setArr(it, k, +i, num(raw), 3); }
    else if (/^(spacing|from|to)\.\d$/.test(key)) { const [k, i] = key.split('.'); setArr(it, k, +i, num(raw), 2); }
    else { if (num(raw) == null) delete it[key]; else it[key] = num(raw); }
  }
  commit();
}

// ---------------------------------------------------------------- pointer
function place(tool, x, z) {
  const [kind, arg] = tool.split(':');
  snapshot();
  if (kind === 'set') S.sel = { t: 'set', i: addSet(S.spec, S.space, arg, x, z) };
  else if (kind === 'mark') S.sel = { t: 'mark', id: addMark(S.spec, S.space, x, z) };
  else if (kind === 'fixture') S.sel = { t: 'fix', id: addFixture(S.spec, S.space, x, z, radius()) };
  else S.sel = { t: 'pos', id: addPosition(S.spec, S.space, kind, x, z, arg || 'x') };
  commit();
}

svg.addEventListener('pointerdown', e => {
  if (e.button > 1) return;
  const [x, z] = toLocal(e);
  if (S.tool) { place(S.tool, snap(x, e), snap(z, e)); if (!e.shiftKey) setTool(null); return; }
  const el = e.target.closest?.('[data-ref]'), ref = el ? JSON.parse(el.getAttribute('data-ref')) : null;
  if (ref && e.button === 0) {
    S.sel = ref.t === 'aim' || ref.end || ref.handle ? ref : { ...ref };
    if (ref.t === 'pos' && ref.end) S.sel = { t: 'pos', id: ref.id };
    if (ref.t === 'set' && ref.handle) S.sel = { t: 'set', i: ref.i };
    const it = itemOf(S.spec, S.space, ref);
    const pl = (ref.t === 'fix' || ref.t === 'aim') ? S.placed.fixtures[ref.id] : null;
    S.drag = { ref, start: JSON.parse(JSON.stringify(it)), p0: [x, z], moved: false, y: pl?.pos?.[1] ?? null, before: JSON.stringify(S.spec) };
    svg.setPointerCapture?.(e.pointerId);
    inspector(); draw();
    return;
  }
  S.sel = { t: 'space' }; S.pan = { cx: e.clientX, cy: e.clientY, x0: S.view.x0, z0: S.view.z0 };
  svg.setPointerCapture?.(e.pointerId);
  inspector(); draw();
});

svg.addEventListener('pointermove', e => {
  const [x, z] = toLocal(e);
  $('#cursor').textContent = `X ${r2(x)}  Z ${r2(z)}`;
  if (S.pan) { S.view.x0 = S.pan.x0 - (e.clientX - S.pan.cx) / S.view.s; S.view.z0 = S.pan.z0 - (e.clientY - S.pan.cy) / S.view.s; draw(); return; }
  const d = S.drag; if (!d) return;
  const dx = snap(x - d.p0[0], e), dz = snap(z - d.p0[1], e);
  if (!d.moved && Math.hypot(x - d.p0[0], z - d.p0[1]) * S.view.s < 3) return;
  d.moved = true;
  d.at = [snap(x, e), snap(z, e)];
  if (d.ref.t === 'fix' || d.ref.t === 'aim') { draw(); return; }
  dragItem(S.spec, S.space, d.ref, d.start, dx, dz, d.at);
  S.placed = placed(S.spec); draw();
});

function endDrag(e) {
  if (S.pan) { S.pan = null; return; }
  const d = S.drag; S.drag = null;
  if (!d) return;
  if (!d.moved) { draw(); return; }
  S.hist.push(d.before); if (S.hist.length > 50) S.hist.shift(); S.fut = [];
  if (d.ref.t === 'fix') dropFixture(S.spec, S.space, d.ref.id, d.at[0], d.at[1], radius(), d.y);
  else if (d.ref.t === 'aim') { dropAim(S.spec, S.space, d.ref.id, d.at[0], d.at[1], radius()); S.sel = { t: 'fix', id: d.ref.id }; }
  commit();
}
svg.addEventListener('pointerup', endDrag);
svg.addEventListener('pointercancel', endDrag);
svg.addEventListener('wheel', e => { e.preventDefault(); zoom(e.deltaY < 0 ? 1.15 : 1 / 1.15, toLocal(e)); }, { passive: false });

// ---------------------------------------------------------------- controls
function setTool(t) {
  S.tool = t;
  for (const b of document.querySelectorAll('[data-tool]')) b.classList.toggle('on', b.dataset.tool === t);
  $('#tool').textContent = t ? `PLACE ${t.replace(':', ' ').toUpperCase()}` : 'SELECT';
  svg.style.cursor = t ? 'crosshair' : '';
}
function top() {
  $('#space').innerHTML = S.spec.spaces.map(s => `<option value="${esc(s.id)}"${s.id === S.space ? ' selected' : ''}>${esc(s.name || s.id)}</option>`).join('');
  $('#undo').disabled = !S.hist.length; $('#redo').disabled = !S.fut.length;
}
function download(name, data, type) {
  const a = document.createElement('a'), url = URL.createObjectURL(new Blob([data], { type }));
  a.href = url; a.download = name; document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 2000);
}
const fileStem = () => (S.spec.name || 'room').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '') || 'room';

document.addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return;
  if (b.dataset.tool) return setTool(S.tool === b.dataset.tool ? null : b.dataset.tool);
  if (b.dataset.pick) { S.sel = JSON.parse(b.dataset.pick); inspector(); draw(); return; }
  switch (b.id) {
    case 'new': if (confirm('Discard this room?')) { load(blankSpec()); commit(); } break;
    case 'open': $('#file').click(); break;
    case 'save': download(`${fileStem()}.room.json`, JSON.stringify(S.spec, null, 1), 'application/json'); break;
    case 'pack': {
      const p = packFiles(S.spec);
      if (!p.rig) { S.msg = 'PACK: fix the problems listed'; inspector(); break; }
      download('rig.json', p.rig, 'application/json');
      setTimeout(() => download('model.glb', p.glb, 'model/gltf-binary'), 400);
      break;
    }
    case 'toqlx': saveToQlx(); break;
    case 'undo': undo(); break;
    case 'redo': redo(); break;
    case 'addspace': snapshot(); S.space = addSpace(S.spec); S.sel = { t: 'space' }; fit(); commit(); break;
    case 'delspace': snapshot(); removeItem(S.spec, S.space, { t: 'space' }); S.space = S.spec.spaces[0].id; S.sel = { t: 'space' }; fit(); commit(); break;
    case 'del': snapshot(); removeItem(S.spec, S.space, S.sel); S.sel = { t: 'space' }; commit(); break;
    case 'ulload': $('#ulfile').click(); break;
    case 'ulclear': snapshot(); clearUnderlay(S.spec, S.space); S.info = ''; commit(); break;
    case 'ulfit': { snapshot(); const f = fitUnderlay(S.spec, S.space, S.placed.fixtures); if (typeof f === 'string') { S.msg = `FIT: ${f}`; S.hist.pop(); inspector(); } else { S.info = fitText(f); commit(); } break; }
    case 'zin': zoom(1.25); break;
    case 'zout': zoom(0.8); break;
    case 'fit': fit(); draw(); break;
  }
});
$('#space').addEventListener('change', e => { S.space = e.target.value; S.sel = { t: 'space' }; fit(); refresh(); });
$('#insp').addEventListener('change', e => { const k = e.target.dataset?.k; if (k) edit(k, e.target.value, e.target.checked); });
$('#file').addEventListener('change', async e => {
  const f = e.target.files?.[0]; e.target.value = '';
  if (!f) return;
  try {
    const text = await f.text();
    if (/^\s*[{[]/.test(text)) { load(normalize(JSON.parse(text))); commit(); return; }
    const r = roomFromEosText(text);
    load(r.spec); S.eos = r.eos; S.eosSheets = r.sheets; S.eosFor = r.eos.title || 'show'; S.info = r.notes.join('\n'); commit();
  }
  catch (err) { S.msg = `OPEN: ${err.message}`; inspector(); }
});
const fitText = f => `FIT ${f.used} OF ${f.pairs} POINTS, ${r2(f.rms)} ${S.spec.units} RMS${f.dropped.length ? `, IGNORED ${f.dropped.join(' ')}` : ''}`;
function fitQuiet() { const f = fitUnderlay(S.spec, S.space, S.placed.fixtures); S.info = typeof f === 'string' ? '' : fitText(f); }
$('#ulfile').addEventListener('change', async e => {
  const f = e.target.files?.[0]; e.target.value = '';
  if (!f) return;
  S.msg = ''; S.info = '';
  try {
    const text = await f.text();
    snapshot();
    if (/\.svg$/i.test(f.name) || /^\s*(<\?xml[^>]*>\s*)?<svg\b/i.test(text)) {
      if (!underlayFromSvg(S.spec, S.space, f.name, text)) throw new Error('no <svg> element');
    } else {
      const { eos, sheets, best } = eosSheets(text);
      if (!sheets.length) throw new Error('no magic sheets in this file');
      S.eos = eos; S.eosSheets = sheets; S.eosFor = eos.title || 'show';
      underlayFromEos(S.spec, S.space, eos, best);
      fitQuiet();
    }
    commit();
  } catch (err) { S.msg = `UNDERLAY: ${err.message}`; inspector(); }
});
document.addEventListener('keydown', e => {
  if (e.target.closest?.('input, select, textarea')) return;
  const k = e.key.toLowerCase();
  if ((e.ctrlKey || e.metaKey) && k === 'z') { e.preventDefault(); e.shiftKey ? redo() : undo(); return; }
  if ((e.ctrlKey || e.metaKey) && k === 'y') { e.preventDefault(); redo(); return; }
  if (k === 'escape') { setTool(null); S.sel = { t: 'space' }; refresh(); return; }
  if (k === 'f') { fit(); draw(); return; }
  if ((k === 'delete' || k === 'backspace') && S.sel?.t && S.sel.t !== 'space') { snapshot(); removeItem(S.spec, S.space, S.sel); S.sel = { t: 'space' }; commit(); return; }
  const it = itemOf(S.spec, S.space, S.sel);
  if (k === 'r' && S.sel?.t === 'set' && it) { snapshot(); it.rot = r2(((N(it.rot) || 0) + (e.shiftKey ? -15 : 15) + 540) % 360 - 180); if (!it.rot) delete it.rot; commit(); return; }
  const arrows = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, -1], arrowdown: [0, 1] }[k];
  if (arrows && it && ['set', 'mark', 'pos'].includes(S.sel.t)) {
    e.preventDefault(); snapshot();
    const st = 0.5 * u() * (e.shiftKey ? 4 : 1);
    dragItem(S.spec, S.space, S.sel, JSON.parse(JSON.stringify(it)), arrows[0] * st, arrows[1] * st, null);
    commit();
  }
});
new ResizeObserver(() => draw()).observe($('#planwrap'));

// ---------------------------------------------------------------- QLX
// The setup key is the panel's (sessionStorage 'qlx.setup', same origin); without one the PIN is asked here.
async function qlxPost(url, body) {
  const key = sessionStorage.getItem('qlx.setup') || '';
  const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json', ...(key ? { 'x-qlx-setup': key } : {}) }, body: JSON.stringify(body) });
  return r.json();
}
async function saveToQlx() {
  const probs = roomProblems(S.spec);
  if (probs.length) { S.msg = `SAVE TO QLX: ${probs[0]}`; inspector(); return; }
  S.msg = 'SAVING'; inspector();
  let r = await qlxPost('/api/viewer/room', { room: S.spec }).catch(e => ({ ok: false, message: e.message }));
  if (r.setup === false) {
    const pin = prompt('Setup PIN');
    if (pin == null) { S.msg = 'SAVE TO QLX: SETUP LOCKED'; inspector(); return; }
    const u = await qlxPost('/api/setup/unlock', { pin }).catch(e => ({ ok: false, message: e.message }));
    if (!u.ok) { S.msg = `SAVE TO QLX: ${u.message || 'WRONG PIN'}`; inspector(); return; }
    if (u.key) sessionStorage.setItem('qlx.setup', u.key);
    r = await qlxPost('/api/viewer/room', { room: S.spec }).catch(e => ({ ok: false, message: e.message }));
  }
  if (r.ok) { S.msg = ''; S.info = `SAVED TO QLX: ${r.fixtures} FIXTURES IN THE VIEWER`; } else S.msg = `SAVE TO QLX: ${r.message || 'FAILED'}`;
  inspector();
}

// ---------------------------------------------------------------- start
let start = null;
if (QLX) {
  $('#toqlx').hidden = false; $('#toviewer').hidden = false;
  try { const r = await fetch('/api/viewer/room').then(x => x.json()); if (r.ok && r.room) start = r.room; } catch {}
}
if (!start) try { start = JSON.parse(localStorage.getItem(STORE) || 'null'); } catch {}
const ex = new URLSearchParams(location.search).get('example');
if (ex && /^[a-z0-9-]+$/.test(ex)) {
  try { start = await fetch(`../examples/${ex}.room.json`).then(r => r.json()); } catch {}
}
try { load(start ? normalize(start) : blankSpec()); } catch { load(blankSpec()); }
