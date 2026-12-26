// Viewer editing: pick lights with the mouse or a finger, then move and aim them with XYZ handles or typed feet.
// Changes stay in this page until SAVE, which posts them all at once (Setup PIN, one UNDO step in the show).
// The page owns the scene and the rig; this module owns the tool, the selection, the pending positions and their undo.
import * as THREE from 'three';
import { TransformControls } from 'three/addons/controls/TransformControls.js';
import { place, moveTo, aimAt, limitShift, sameMap, patchOf, angles, TALENT } from './positions.js';

const TOOLS = ['select', 'box', 'move', 'aim', 'pin'];
const TAP_PX = 5, TAP_TOUCH_PX = 12, NEAR_PX = 12, NEAR_TOUCH_PX = 26, KEEP = 100;

export function createEditor({ S, $, scene, camera, controls, dom, canEdit, small, setupKey, refresh, hitFloor, onPin, onTool, onClean }) {
  const sel = new Set();             // last one in is the one the handles sit on
  const edits = new Map();           // id -> map, or null for "no position"
  const past = [], ahead = [];       // each { id -> [before, after] }
  let tool = 'select', adding = false, snap = 0, aimHit = 'face', saving = false;

  // ---- positions ----
  const saved = id => S.show.fixtures[id]?.map ?? null;
  const base = id => saved(id) ?? S.hung.get(id) ?? null;     // the show's position, else where the model hangs it
  const mapOf = id => (edits.has(id) ? edits.get(id) ?? S.hung.get(id) ?? null : base(id));
  const placeOf = id => place(mapOf(id), S.plan, S.slots.get(id));
  const primary = () => [...sel].at(-1);
  function put(id, map) { if (sameMap(map, base(id))) edits.delete(id); else edits.set(id, map); }
  function commit(before) {
    const step = new Map();
    for (const [id, was] of before) if (!sameMap(was, mapOf(id))) step.set(id, [was, mapOf(id)]);
    if (!step.size) return;
    past.push(step); if (past.length > KEEP) past.shift();
    ahead.length = 0; say('');
  }
  function change(ids, f) {
    if (!canEdit() || !ids.length) return;
    const before = new Map(ids.map(id => [id, mapOf(id)]));
    for (const id of ids) put(id, f(id));
    commit(before); refresh(ids); sync();
  }
  function step(from, to, side) {
    const s = from.pop(); if (!s) return;
    for (const [id, pair] of s) if (S.show.fixtures[id]) put(id, pair[side]);
    to.push(s); refresh([...s.keys()]); sync();
  }
  const undo = () => step(past, ahead, 0), redo = () => step(ahead, past, 1);
  function discard() {
    const ids = [...edits.keys()]; if (!ids.length) return;
    const before = new Map(ids.map(id => [id, mapOf(id)]));
    edits.clear(); commit(before); refresh(ids); sync(); onClean();
  }
  const say = (t, bad) => { const el = $('#editsay'); el.textContent = t; el.classList.toggle('bad', !!bad); };

  async function save() {
    if (!edits.size || saving) return;
    const key = await setupKey(); if (!key) return;
    const sent = new Map(edits);
    saving = true; say('SAVING…'); sync();
    const r = await fetch('/api/viewer/map', { method: 'POST', headers: { 'content-type': 'application/json', 'x-qlx-setup': key },
      body: JSON.stringify({ fixtures: Object.fromEntries([...sent].map(([id, m]) => [id, patchOf(m, saved(id))])) }) })
      .then(x => x.json()).catch(e => ({ ok: false, message: e.message }));
    saving = false;
    if (!r.ok) { say((r.message || 'NOT SAVED').toUpperCase(), true); sync(); return; }
    for (const [id, m] of sent) {
      const F = S.show.fixtures[id]; if (!F) continue;
      if (m) F.map = r.fixtures?.[id] || m; else delete F.map;
      if (edits.has(id) && sameMap(edits.get(id), m)) edits.delete(id);
    }
    say(`SAVED ${sent.size}`); refresh([...sent.keys()]); sync(); if (!edits.size) onClean();
  }

  // ---- selection ----
  const inRig = id => S.fx.get(id)?.g.visible;
  function pick(ids, mode) {         // mode: set, add, toggle
    if (mode === 'set') sel.clear();
    for (const id of ids) { if (mode === 'toggle' && sel.has(id)) sel.delete(id); else { sel.delete(id); sel.add(id); } }
    sync();
  }
  const visible = () => S.order.filter(inRig);
  const v = new THREE.Vector3();
  function screen(p) { v.copy(p).project(camera); return v.z > 1 ? null : [(v.x + 1) / 2 * innerWidth, (1 - v.y) / 2 * innerHeight]; }
  function nearest(x, y, within) {
    let best = null, d = within;
    for (const id of visible()) { const q = screen(S.fx.get(id).pos); if (!q) continue; const e = Math.hypot(q[0] - x, q[1] - y); if (e < d) { d = e; best = id; } }
    return best;
  }

  // ---- marks: a ring on each picked light, a cross at its aim point and the line between ----
  const sprite = draw => { const c = document.createElement('canvas'); c.width = c.height = 64; const g = c.getContext('2d'); g.strokeStyle = '#fff'; g.lineWidth = 7; draw(g); return new THREE.CanvasTexture(c); };
  const pts = (size, color, map) => { const p = new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ size, color, map, sizeAttenuation: false, transparent: true, depthTest: false, toneMapped: false })); p.frustumCulled = false; p.renderOrder = 8; scene.add(p); return p; };
  const heads = pts(24, 0x2d8cff, sprite(g => { g.beginPath(); g.arc(32, 32, 25, 0, 7); g.stroke(); }));
  const crosses = pts(16, 0xf0b429, sprite(g => { g.beginPath(); g.moveTo(8, 8); g.lineTo(56, 56); g.moveTo(56, 8); g.lineTo(8, 56); g.stroke(); }));
  const throws = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0xf0b429, transparent: true, opacity: 0.55, depthTest: false, toneMapped: false }));
  throws.frustumCulled = false; throws.renderOrder = 7; scene.add(throws);
  function marks() {
    const fx = [...sel].map(id => S.fx.get(id)).filter(Boolean);
    const fill = (o, a) => { o.geometry.dispose(); o.geometry = new THREE.BufferGeometry().setFromPoints(a); o.visible = a.length > 0; };
    fill(heads, fx.map(f => f.pos)); fill(crosses, fx.map(f => f.target)); fill(throws, fx.flatMap(f => [f.pos, f.target]));
  }

  // ---- XYZ handles ----
  const handle = new THREE.Object3D(); scene.add(handle);
  const tc = new TransformControls(camera, dom);
  tc.setSize(matchMedia('(pointer:coarse)').matches ? 1.15 : 0.85);
  // The scene has Y up; the fields and the drawings have Z up. Colour the handles as Z up: X red, Y (depth) green, Z (trim) blue.
  tc.traverse(o => { if (o.material?.color && !o.material.userData.zup) { const m = o.material, c = m.color.getHex(); m.userData.zup = true; if (c === 0x00ff00) m.color.setHex(0x2d8cff); else if (c === 0x0000ff) m.color.setHex(0x00ff00); } });
  scene.add(tc);
  let drag = null, dragged = false;
  tc.addEventListener('dragging-changed', e => {
    controls.enabled = !e.value;
    if (e.value) { dragged = true; const ids = [...sel]; drag = { ids, at: handle.position.clone(), was: new Map(ids.map(id => [id, mapOf(id)])), from: new Map(ids.map(id => [id, placeOf(id)])) }; }
    else if (drag) { const d = drag; drag = null; commit(d.was); sync(); }
  });
  tc.addEventListener('objectChange', () => {
    if (!drag) return;
    let d = handle.position.clone().sub(drag.at).toArray();
    if (tool === 'move') d = limitShift([...drag.from.values()].map(p => p.pos), S.plan, d);
    for (const id of drag.ids) {
      const p = drag.from.get(id), to = (tool === 'move' ? p.pos : p.target).map((n, i) => n + d[i]);
      if (tool === 'aim') to[1] = Math.max(0, to[1]);
      put(id, (tool === 'move' ? moveTo : aimAt)(drag.was.get(id), S.plan, S.slots.get(id), to));
    }
    refresh(drag.ids); marks(); card();
  });
  function handles() {
    const id = primary(), f = id != null && S.fx.get(id), on = canEdit() && f && (tool === 'move' || tool === 'aim');
    if (!on) { if (tc.object) tc.detach(); return; }
    if (!drag) handle.position.copy(tool === 'move' ? f.pos : f.target);
    if (!tc.object) tc.attach(handle);
  }

  // ---- mouse and touch ----
  const marq = $('#marq');
  let down = null, fingers = 0;
  const adds = e => adding || e.shiftKey || e.ctrlKey || e.metaKey;
  const wrap = dom.parentElement;
  wrap.addEventListener('pointerdown', e => {   // before the orbit and the handles see it
    if (e.target !== dom) return;
    fingers++; dragged = false;
    if (tc.object) { camera.updateMatrixWorld(); tc.updateMatrixWorld(); }   // the handles as they are now: a slow machine may not have drawn them yet
    down = e.button === 0 && fingers === 1 ? { x: e.clientX, y: e.clientY, id: e.pointerId, box: tool === 'box' || (tool === 'select' && e.shiftKey) } : null;
    if (down?.box) { controls.enabled = false; dom.setPointerCapture(e.pointerId); }
    else if (fingers > 1) { marq.hidden = true; if (!drag) controls.enabled = true; }
  }, true);
  dom.addEventListener('pointermove', e => {
    if (!down?.box || e.pointerId !== down.id) return;
    const l = Math.min(e.clientX, down.x), t = Math.min(e.clientY, down.y);
    Object.assign(marq.style, { left: `${l}px`, top: `${t}px`, width: `${Math.abs(e.clientX - down.x)}px`, height: `${Math.abs(e.clientY - down.y)}px` });
    marq.hidden = false;
  });
  const lift = () => { fingers = Math.max(0, fingers - 1); };
  addEventListener('pointercancel', () => { fingers = 0; down = null; marq.hidden = true; if (!drag) controls.enabled = true; });
  dom.addEventListener('pointerup', e => {
    lift();
    const d = down; down = null;
    if (!d || e.pointerId !== d.id) return;
    marq.hidden = true; if (d.box) controls.enabled = true;
    const touch = e.pointerType === 'touch', still = Math.hypot(e.clientX - d.x, e.clientY - d.y) <= (touch ? TAP_TOUCH_PX : TAP_PX);
    if (d.box && !still) {
      const [l, r] = [d.x, e.clientX].sort((a, b) => a - b), [t, b] = [d.y, e.clientY].sort((a, b) => a - b);
      pick(visible().filter(id => { const q = screen(S.fx.get(id).pos); return q && q[0] >= l && q[0] <= r && q[1] >= t && q[1] <= b; }), adds(e) ? 'add' : 'set');
      return;
    }
    if (still && !dragged) tap(e, touch);
  });
  function tap(e, touch) {
    if (tool === 'pin') return onPin(e);
    if (tool === 'aim' && sel.size && canEdit()) {
      const q = hitFloor(e, aimHit === 'face' ? TALENT + 0.5 : Infinity);
      if (!q) return say('OFF THE FLOOR', true);
      const to = [q.x, aimHit === 'face' ? TALENT : q.y, q.z];
      return change([...sel], id => aimAt(mapOf(id), S.plan, S.slots.get(id), to));
    }
    const id = S.pickFx(e) ?? nearest(e.clientX, e.clientY, touch ? NEAR_TOUCH_PX : NEAR_PX);
    if (id != null) pick([id], adds(e) ? 'toggle' : 'set');
    else if (tool !== 'move' && !adds(e)) pick([], 'set');
  }

  // ---- the selection card: feet from the model's zero, X across, Y up the plan, Z height ----
  const FIELDS = { px: ['pos', 0, 1], py: ['pos', 2, -1], trim: ['pos', 1, 1], ax: ['target', 0, 1], ay: ['target', 2, -1], az: ['target', 1, 1] };
  function card() {
    const ids = [...sel].filter(id => S.fx.has(id)), el = $('#edit');
    el.hidden = !ids.length; if (!ids.length) return;
    const F = S.show.fixtures[ids.at(-1)] || {}, edit = canEdit();
    $('#editid').textContent = ids.length === 1 ? `${ids[0]} · ${F.label || ''}`.toUpperCase() : `${ids.length} LIGHTS`;
    const none = ids.filter(id => edit && !mapOf(id)).length;
    $('#editnote').textContent = !edit ? 'POSITIONS FROM PACK · READ ONLY' : none ? (ids.length === 1 ? 'NOT PLACED' : `${none} NOT PLACED`) : '';
    const at = ids.map(id => { const f = S.fx.get(id); return { pos: f.pos.toArray(), target: f.target.toArray() }; });
    for (const [k, [what, axis, sign]] of Object.entries(FIELDS)) {
      const inp = $(`#${k}`); if (document.activeElement === inp) continue;
      const vals = at.map(p => p[what][axis] * sign), same = vals.every(n => Math.abs(n - vals[0]) < 0.05);
      inp.value = same ? String(Math.round(vals[0] * 100) / 100 + 0) : ''; inp.placeholder = same ? '' : 'MIXED'; inp.disabled = !edit;
    }
    const a = angles(at.at(-1));
    $('#editang').textContent = ids.length > 1 ? '' : `PAN ${a.pan == null ? '—' : `${a.pan.toFixed(0)}°`} · TILT ${a.tilt.toFixed(0)}° · THROW ${a.throw.toFixed(1)} FT`;
    $('#aimrow').hidden = !(edit && tool === 'aim'); $('#snaprow').hidden = !(edit && (tool === 'aim' || tool === 'move'));
  }
  for (const [k, [what, axis, sign]] of Object.entries(FIELDS)) {
    const inp = $(`#${k}`);
    inp.onchange = () => {
      const n = parseFloat(inp.value);
      if (!Number.isFinite(n) || (k === 'trim' && !(n > 0 && n < 150))) { say(k === 'trim' ? 'TRIM IS 0 TO 150 FT' : 'FEET', true); inp.blur(); card(); return; }
      change([...sel], id => { const to = [...placeOf(id)[what]]; to[axis] = n * sign; return (what === 'pos' ? moveTo : aimAt)(mapOf(id), S.plan, S.slots.get(id), to); });
    };
    inp.onkeydown = e => { if (e.key === 'Enter') inp.blur(); };
  }

  function foldCard(on) { $('#edit').classList.toggle('fold', on); $('#editfold').textContent = on ? 'NUMBERS' : 'HIDE'; $('#editfold').setAttribute('aria-expanded', !on); }
  foldCard(small); $('#editfold').onclick = () => foldCard(!$('#edit').classList.contains('fold'));

  // ---- buttons ----
  function setTool(t) {
    if (!TOOLS.includes(t)) return;
    tool = t;
    for (const b of $('#tools').querySelectorAll('[data-tool]')) { b.classList.toggle('sel', b.dataset.tool === t); b.setAttribute('aria-pressed', b.dataset.tool === t); }
    dom.style.cursor = t === 'pin' || t === 'box' ? 'crosshair' : '';
    say(''); onTool(t); sync();
  }
  for (const b of $('#tools').querySelectorAll('[data-tool]')) b.onclick = () => setTool(b.dataset.tool);
  $('#add').onclick = () => { adding = !adding; sync(); };
  $('#undo').onclick = undo; $('#redo').onclick = redo; $('#savepos').onclick = save; $('#discard').onclick = discard;
  $('#selall').onclick = () => pick(visible(), 'set');
  $('#seltype').onclick = () => { const t = S.show.fixtures[primary()]?.profile; pick(visible().filter(id => S.show.fixtures[id]?.profile === t), 'set'); };
  $('#selnone').onclick = () => pick([], 'set');
  for (const b of $('#aimhit').children) b.onclick = () => { aimHit = b.dataset.v; sync(); };
  for (const b of $('#snap').children) b.onclick = () => { snap = +b.dataset.v; tc.setTranslationSnap(snap || null); sync(); };
  function sync() {
    for (const id of sel) if (!S.fx.has(id)) sel.delete(id);
    $('#add').classList.toggle('on', adding); $('#add').setAttribute('aria-pressed', adding);
    $('#undo').disabled = !past.length; $('#redo').disabled = !ahead.length;
    $('#pending').hidden = !edits.size; $('#savepos').textContent = `SAVE ${edits.size}`; $('#savepos').disabled = saving;
    for (const b of $('#aimhit').children) b.classList.toggle('sel', b.dataset.v === aimHit);
    for (const b of $('#snap').children) b.classList.toggle('sel', +b.dataset.v === snap);
    for (const t of ['move', 'aim']) $(`#tools [data-tool=${t}]`).disabled = !canEdit();
    marks(); handles(); card();
  }
  addEventListener('keydown', e => {
    if (e.target.closest('input,select')) return;
    const k = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && (k === 'z' || k === 'y')) { e.preventDefault(); (k === 'y' || e.shiftKey ? redo : undo)(); return; }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (k === 'escape') { if (tool !== 'select') setTool('select'); else pick([], 'set'); } else {
      const t = { q: 'select', r: 'box', w: 'move', e: 'aim', d: 'pin' }[k];
      if (t && !$(`#tools [data-tool=${t}]`).disabled) setTool(t);
    }
  });
  addEventListener('beforeunload', e => { if (edits.size) { e.preventDefault(); e.returnValue = ''; } });

  return { mapOf, setTool, say, pick, change, sync,
    get tool() { return tool; }, get dirty() { return edits.size > 0; }, get selection() { return [...sel]; }, get dragging() { return !!drag; },
    // After the rig is drawn again (another station's edit, a new space): keep what is still pending, drop what was saved.
    rebuilt() {
      for (const id of [...edits.keys()]) if (!S.show.fixtures[id] || sameMap(edits.get(id), base(id))) edits.delete(id);
      if ((tool === 'move' || tool === 'aim') && !canEdit()) return setTool('select');
      sync();
    } };
}
