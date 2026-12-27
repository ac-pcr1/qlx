// QLX viewer: the studio rig in 3D, following the look server's live levels. Taken from the KGO 3D studios viewer
// (src/studios/build/viewer_app.js there): the fixture heads, lens glow and soft additive beam, the perceptual
// brightness curve (level^0.55) with a per-type gain. The set is lit by real spot lights: lit fixtures are banked by
// where they aim and where from, and each bank becomes one shadowed spot light (see light()). Everything else
// in that viewer (building, cable, cameras, jib, green screen, cue player) stays in KGO 3D.
//
// Where the rig hangs: a viewer pack (/viewer/pack/…) when the server has one that matches the station/show;
// otherwise (or with PLAIN) from the show fixtures.<id>.map on a floor/grid. map.trim / map.target / map.aim set head
// height and aim on that path (positions.js). Pack stays on disk: PLAIN does not rename ~/QLX/viewer.
// Picking, moving and aiming lights is edit.js.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { typeFor, prepare, fcAt, rampRGB, autoTop, holdBack, STOPS } from './fc.js';
import { planOf, slotOf, place, mapFrom } from './positions.js';
import { createEditor } from './edit.js';

// Hot links (ROOM EDITOR, SACN, STATUS, PANEL): one named window each. First click opens it; later clicks bring
// that window forward, no reload and no second copy. Ctrl/middle click keeps the browser's own behaviour.
function openWin(href, name) {
  const w = window.open('', name);
  if (!w) { location.href = href; return; }
  let blank = true;
  try { blank = w.location.href === 'about:blank'; } catch { blank = false; }
  if (blank) w.location.href = href;
  w.focus();
}
document.addEventListener('click', e => {
  const a = e.target.closest?.('a[data-win]');
  if (!a || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
  e.preventDefault(); openWin(a.getAttribute('href'), a.dataset.win);
});

const $ = s => document.querySelector(s);
const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const store = { get: k => { try { return localStorage.getItem(k); } catch { return null; } }, set: (k, v) => { try { localStorage.setItem(k, v); } catch {} } };
const qs = new URLSearchParams(location.search);
const FT = 1;                          // scene units are feet (the KGO 3D models are in feet); metre packs are scaled
const TRIM = 15, TALENT = 5.2, LIGHTS = 24, SHADOWS = 4, CELL = 6;   // CELL: bank size at the target, ft

// ---- renderer, scene, camera ----
const renderer = new THREE.WebGLRenderer({ antialias: true });
renderer.setPixelRatio(Math.min(2, devicePixelRatio));
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.toneMapping = THREE.ACESFilmicToneMapping;
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = THREE.PCFSoftShadowMap;
renderer.shadowMap.autoUpdate = false;   // nothing that casts one moves by itself: redrawn when the lights or the model change (shadows())
$('#c').append(renderer.domElement);
const scene = new THREE.Scene();
scene.background = new THREE.Color(0x07090b);
const camera = new THREE.PerspectiveCamera(50, 1, 0.5, 4000);
const controls = new OrbitControls(camera, renderer.domElement);
controls.enableDamping = true;
const hemi = new THREE.HemisphereLight(0xdfe7f0, 0x1a1c20, 0.6); scene.add(hemi);
const sun = new THREE.DirectionalLight(0xffffff, 0.4); sun.position.set(40, 120, 60); scene.add(sun);
const world = new THREE.Group(); scene.add(world);   // model + floor
const rigG = new THREE.Group(); scene.add(rigG);
function resize() { renderer.setSize(innerWidth, innerHeight); camera.aspect = innerWidth / innerHeight; camera.updateProjectionMatrix(); }
addEventListener('resize', resize); resize();

// ---- fixture models (from the KGO 3D studios viewer) ----
const bodyM = new THREE.MeshStandardMaterial({ color: 0x2b2f36, roughness: 0.55, metalness: 0.4, emissive: 0x2b2f36, emissiveIntensity: 0.3 });
const yokeM = new THREE.MeshStandardMaterial({ color: 0x1b1e23, roughness: 0.6, metalness: 0.5 });
const GEO = {
  clamp: new THREE.CylinderGeometry(0.08, 0.08, 0.6, 6),
  panel: new THREE.BoxGeometry(2.1, 1.2, 0.35), panelLens: new THREE.PlaneGeometry(1.9, 1.0),
  spot: new THREE.CylinderGeometry(0.32 * 0.85, 0.32, 1.7, 12), spotLens: new THREE.CircleGeometry(0.32 * 0.8, 16),
  fresnel: new THREE.CylinderGeometry(0.55 * 0.85, 0.55, 1.3, 12), fresnelLens: new THREE.CircleGeometry(0.55 * 0.8, 16),
};
const BEAM = { spot: [11, 2.2], fresnel: [9, 3.2], panel: [8, 3.6] };   // length, end radius (ft)
const beamGeo = {};
for (const [k, [len, r]] of Object.entries(BEAM)) { const g = new THREE.CylinderGeometry(0.05, r, len, 16, 1, true); g.translate(0, -len / 2, 0); g.rotateX(-Math.PI / 2); beamGeo[k] = g; }
const beamShader = {
  vertexShader: 'varying vec3 vN;varying vec3 vV;varying float vT;uniform float L;void main(){vec4 mv=modelViewMatrix*vec4(position,1.);vN=normalMatrix*normal;vV=-mv.xyz;vT=position.z/L;gl_Position=projectionMatrix*mv;}',
  fragmentShader: 'uniform vec3 c;uniform float k;uniform float p;varying vec3 vN;varying vec3 vV;varying float vT;void main(){float d=abs(dot(normalize(vN),normalize(vV)));float a=pow(d,p)*pow(clamp(1.-vT,0.,1.),1.7)*smoothstep(0.,.06,vT);gl_FragColor=vec4(c*k*a,1.);}',
};
// Big LED engines read brighter than their level; KGO 3D's gains by type, matched on the profile or type name.
const gainOf = t => (/mav|maverick/i.test(t) ? 1.5 : /force/i.test(t) ? 1.35 : /cineo/i.test(t) ? 1.1 : 1);
const kindOf = t => (/cineo|area|miro|skypanel|nova|panel|1x1|tube|litemat|batten/i.test(t || '') ? 'panel' : /fresnel|force|pl_?1|ls[-_ ]?\d|cob|storm|par/i.test(t || '') ? 'fresnel' : 'spot');

function makeFixture(id, { pos, target, kind, type }) {
  const g = new THREE.Group(); g.position.copy(pos);
  const stem = new THREE.Mesh(GEO.clamp, yokeM); stem.position.y = 0.8; g.add(stem);
  const head = new THREE.Group(); g.add(head);
  head.quaternion.setFromUnitVectors(new THREE.Vector3(0, 0, 1), target.clone().sub(pos).normalize());
  const lensM = new THREE.MeshBasicMaterial({ color: 0x111111 });
  let lens;
  if (kind === 'panel') { head.add(new THREE.Mesh(GEO.panel, bodyM)); lens = new THREE.Mesh(GEO.panelLens, lensM); lens.position.z = 0.18; }
  else { const c = new THREE.Mesh(GEO[kind], bodyM); c.rotation.x = Math.PI / 2; head.add(c); lens = new THREE.Mesh(GEO[kind + 'Lens'], lensM); lens.position.z = (kind === 'fresnel' ? 1.3 : 1.7) / 2 + 0.01; }
  head.add(lens);
  const [len] = BEAM[kind];
  const bm = new THREE.ShaderMaterial({ ...beamShader, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending, side: THREE.DoubleSide,
    uniforms: { c: { value: new THREE.Color(1, 1, 1) }, k: { value: 0 }, p: { value: 2.4 }, L: { value: len } } });
  const beam = new THREE.Mesh(beamGeo[kind], bm); beam.position.z = lens.position.z; beam.visible = false; head.add(beam);
  g.userData.fx = id;
  for (const o of [stem, lens]) o.userData.fx = id;
  head.traverse(o => { o.userData.fx = id; });
  rigG.add(g);
  return { id, g, head, lens, beam, kind, type, ptype: typeFor(type), pos: pos.clone(), target: target.clone(), gain: gainOf(type), level: 0, colour: '#ffffff', k: 0 };
}

// Set light: a fixed set of spot lights (a changing light count recompiles every material). The first SHADOWS
// cast shadows and take the strongest banks. Intensity is level x throw^2, so a fixture at full gives the same
// light on its target whatever its trim; EXP sets the exposure.
const pools = [];
for (let n = 0; n < LIGHTS; n++) {
  const L = new THREE.SpotLight(0xffffff, 0, 0, 0.5, 0.5, 2);
  if (n < SHADOWS) { L.castShadow = true; L.shadow.mapSize.set(1024, 1024); L.shadow.bias = -0.0005; L.shadow.normalBias = 0.05; L.shadow.radius = 3; L.shadow.camera.near = 3; L.shadow.camera.far = 200; }
  scene.add(L, L.target); pools.push(L);
}
const HALF = { spot: 0.2, fresnel: 0.38, panel: 0.6 };   // beam half angle by kind, rad
const LUX = 15;                                          // light on the target from one fixture at full

// ---- state ----
const session = { get: k => { try { return sessionStorage.getItem(k); } catch { return null; } }, set: (k, v) => { try { v == null ? sessionStorage.removeItem(k) : sessionStorage.setItem(k, v); } catch {} } };
const S = { show: null, space: null, pack: null, packOk: false, rig: null, packRig: null, fx: new Map(), order: [], unplaced: 0, linked: false,
  src: store.get('qlx.viewer.src') || 'live', mode: store.get('qlx.viewer.mode') || 'pack',
  beams: store.get('qlx.viewer.beams') !== '0', pools: store.get('qlx.viewer.light') !== '0', fps: 0, levelsAt: 0, model: null, plan: null, slots: new Map(), hung: new Map(),
  loose: store.get('qlx.viewer.unplaced'), hide: new Set(), hideKey: null };

const usePack = () => !!(S.packOk && S.mode !== 'plain' && S.packRig);
// A dropped-in model (rig.plan): fixtures stay on the show's plan map, over the model's floor rectangle, so position edits work.
// rig.area is the same rectangle for a pack that also says where its lights hang (rig.fixtures): those are the starting
// positions, and one saved in the show wins.
const roomRect = () => S.packRig?.plan || S.packRig?.area;
const planned = () => usePack() && !!roomRect();

function info() {
  const noPos = S.plan ? S.order.filter(id => !edit.mapOf(id)).length : 0;
  const placed = S.fx.size - noPos, n = S.order.length;
  const lit = [...S.fx.values()].filter(f => f.level > 0 && f.g.visible).length, hid = [...S.fx.values()].filter(f => !f.g.visible).length;
  const lines = [
    S.packOk
      ? (usePack() ? `PACK ${S.pack.name}${S.pack.model ? '' : ' (NO MODEL)'}` : `PLAIN · PACK ${S.pack.name} AVAILABLE`)
      : S.skipped ? `RIG FROM SHOW · PACK ${S.pack.name} HAS NONE OF THESE FIXTURES` : 'NO PACK · RIG FROM SHOW',
    `${placed}/${n} PLACED${S.unplaced ? ` · ${S.unplaced} UNPLACED` : ''} · ${lit} LIT`,
    S.levelsAt ? `LEVELS ${Math.max(0, Date.now() - S.levelsAt)} MS` : 'LEVELS —',
    ...(S.pack?.problems || []).slice(0, 3).map(p => `! ${p}`),
    ...(hid ? [`${hid} HIDDEN`] : []),
  ];
  $('#info').textContent = lines.join('\n');
}

// ---- build the rig for one space ----
// Which lights are drawn. FILTER hides by universe and type; UNPLACED off hides the ones with no position, unless that is
// all of them. A hidden light gives no light and no footcandles here. Nothing here touches the output.
// Dimmers with a name (a practical, a work light) are one group, those with only their number (a hot circuit) another.
const typeKey = id => { const F = S.show.fixtures[id] || {}, t = F.type || F.profile || ''; return `${F.universe}|${t}${/dimmer\s*$/i.test(t) && F.label && String(F.label) !== id ? '|named' : ''}`; };
const looseOn = () => (S.loose == null ? !S.hung.size : S.loose === '1');
const shown = id => !S.hide.has(typeKey(id)) && (looseOn() || !!edit.mapOf(id) || !S.order.some(edit.mapOf));
function clearRig() { for (const f of S.fx.values()) rigG.remove(f.g); S.fx.clear(); }
function setModelVisible(on) {
  if (S.model) S.model.visible = !!on;
  shadows();
  if (on) for (const o of [...world.children]) if (o.userData.floor) world.remove(o);
}
function floorFor(box) {
  for (const o of [...world.children]) if (o.userData.floor) world.remove(o);
  if (usePack() && S.model?.visible) return;
  const size = box.getSize(new THREE.Vector3()), c = box.getCenter(new THREE.Vector3());
  const w = Math.max(40, size.x + 20), d = Math.max(30, size.z + 20);
  const floor = new THREE.Mesh(new THREE.PlaneGeometry(w, d), new THREE.MeshStandardMaterial({ color: 0x2a2d33, roughness: 0.9 })); floor.receiveShadow = true;
  floor.rotation.x = -Math.PI / 2; floor.position.set(c.x, 0, c.z); floor.userData.floor = true; world.add(floor);
  const grid = new THREE.GridHelper(Math.max(w, d), Math.round(Math.max(w, d) / 4), 0x3a404a, 0x2e333b); grid.position.set(c.x, 0.02, c.z); grid.userData.floor = true; world.add(grid);
  // Pipe grid near default trim (16 ft, as the KGO studio rigging grid).
  const pipes = new THREE.Group(); pipes.userData.floor = true;
  const pm = new THREE.LineBasicMaterial({ color: 0x505866 });
  const x0 = c.x - w / 2 + 10, x1 = c.x + w / 2 - 10, z0 = c.z - d / 2 + 10, z1 = c.z + d / 2 - 10, y = TRIM + 0.9;
  for (let z = z0; z <= z1 + 0.1; z += 16) pipes.add(new THREE.Line(new THREE.BufferGeometry().setFromPoints([new THREE.Vector3(x0, y, z), new THREE.Vector3(x1, y, z)]), pm));
  for (let x = x0; x <= x1 + 0.1; x += 16) pipes.add(new THREE.Line(new THREE.BufferGeometry().setFromPoints([new THREE.Vector3(x, y, z0), new THREE.Vector3(x, y, z1)]), pm));
  world.add(pipes);
}
function buildRig() {
  clearRig();
  const sp = S.show.spaces.find(x => x.id === S.space); if (!sp) return;
  S.order = sp.fixtures; S.unplaced = 0;
  // A pack that hangs none of this space's fixtures (another room's, left in ~/QLX/viewer) would draw a dark set:
  // use the show's map instead. A model-only pack with a floor plan (rig.plan) still applies.
  const fits = !!S.packRig?.plan || sp.fixtures.some(id => S.packRig?.fixtures?.[id]?.pos);
  if (S.packOk !== (S.packLoaded && fits)) S.framed = false;
  S.packOk = S.packLoaded && fits; S.skipped = S.packLoaded && !fits;
  modeSeg();
  S.rig = usePack() ? S.packRig : null;
  setModelVisible(!!usePack() && !!S.model);
  const F = S.show.fixtures, scale = S.rig?.units === 'm' ? 3.28084 : 1, v = a => new THREE.Vector3(a[0] * scale, a[1] * scale, a[2] * scale);
  S.plan = null; S.hung = new Map();
  if (S.rig && !planned()) {
    filterLoad();
    for (const id of sp.fixtures) {
      const r = S.rig.fixtures?.[id];
      if (!r?.pos) { S.unplaced++; continue; }
      const pos = v(r.pos), target = r.target ? v(r.target) : pos.clone().setY(TALENT);
      if (target.distanceTo(pos) < 0.01) target.y -= 1;
      S.fx.set(id, makeFixture(id, { pos, target, kind: r.kind || kindOf(r.type || F[id]?.profile), type: r.type || F[id]?.profile || '' }));
      S.fx.get(id).g.visible = shown(id);
    }
  } else {
    // From the show: map {x, y} in % of the plan, with trim and aim (positions.js). No map: a place in the waiting grid.
    const n = sp.fixtures.length;
    S.plan = planOf(n, planned() ? roomRect() : null, scale, TRIM - 1);
    if (S.rig) for (const id of sp.fixtures) { const r = S.rig.fixtures?.[id]; if (r?.pos) { const p = v(r.pos), t = r.target ? v(r.target) : p.clone().setY(TALENT); S.hung.set(id, mapFrom(p.toArray(), t.toArray(), S.plan)); } }
    S.slots = new Map(sp.fixtures.map((id, k) => [id, slotOf(k, n, S.hung.size > 0)]));
    filterLoad();
    for (const id of sp.fixtures) {
      const at = place(edit.mapOf(id), S.plan, S.slots.get(id));
      const f = makeFixture(id, { pos: new THREE.Vector3(...at.pos), target: new THREE.Vector3(...at.target), kind: S.rig?.fixtures?.[id]?.kind || kindOf(F[id]?.type || F[id]?.profile || F[id]?.label), type: F[id]?.type || F[id]?.profile || '' });
      f.g.visible = shown(id);
      S.fx.set(id, f);
    }
  }
  const box = new THREE.Box3(); for (const f of S.fx.values()) if (f.g.visible) { box.expandByPoint(f.pos); box.expandByPoint(f.target); }
  if (box.isEmpty() && S.rig?.clip) { const k = S.rig.units === 'm' ? 3.28084 : 1; box.set(new THREE.Vector3().fromArray(S.rig.clip.min).multiplyScalar(k), new THREE.Vector3().fromArray(S.rig.clip.max).multiplyScalar(k)); }
  if (box.isEmpty()) box.set(new THREE.Vector3(-20, 0, -15), new THREE.Vector3(20, TRIM, 15));
  floorFor(box);
  S.box = box;
  $('#layers').hidden = !usePack();
  frame(!!S.framed); S.framed = true;
  subscribe(); info(); edit.rebuilt(); roomRow(); pinsLoad(); fcDirty(true);
}
// Lights whose position changed in this page: hang them there, then relight.
const FWD = new THREE.Vector3(0, 0, 1);
function rehang(ids) {
  for (const id of ids) {
    const f = S.fx.get(id); if (!f || !S.plan) continue;
    const at = place(edit.mapOf(id), S.plan, S.slots.get(id));
    f.pos.set(...at.pos); f.target.set(...at.target);
    f.g.position.copy(f.pos); f.g.visible = shown(id);
    f.head.quaternion.setFromUnitVectors(FWD, f.target.clone().sub(f.pos).normalize());
  }
  light(); fcDirty(); roomRow();
}
function frame(keep) {
  if (keep) return;
  const cam = usePack() ? S.rig?.camera : null, scale = S.rig?.units === 'm' ? 3.28084 : 1;
  if (cam) { camera.position.fromArray(cam.pos.map(n => n * scale)); controls.target.fromArray(cam.target.map(n => n * scale)); }
  else {
    const c = S.box.getCenter(new THREE.Vector3()), size = S.box.getSize(new THREE.Vector3()), r = Math.max(size.x, size.z, 30);
    controls.target.set(c.x, TALENT, c.z); camera.position.set(c.x + r * 0.15, r * 0.75 + 10, c.z + r * 1.0);
  }
  controls.update();
}
// Square on: TOP for X and Y, FRONT and SIDE for trim.
function viewFrom(side) {
  const b = S.box.clone(), p = planned() && S.plan;
  if (p) b.expandByPoint(new THREE.Vector3(p.cx - p.W / 2, 0, p.cz - p.D / 2)).expandByPoint(new THREE.Vector3(p.cx + p.W / 2, 0, p.cz + p.D / 2));
  b.expandByScalar(4);
  const c = b.getCenter(new THREE.Vector3()), s = b.getSize(new THREE.Vector3());
  const t = Math.tan(camera.fov * Math.PI / 360), fit = (w, h) => Math.max(h / 2 / t, w / 2 / t / camera.aspect) * 1.08;
  if (side === 'top') camera.position.set(c.x, b.max.y + fit(s.x, s.z), c.z + 0.01);
  else if (side === 'front') camera.position.set(c.x, c.y, b.max.z + fit(s.x, s.y));
  else camera.position.set(b.max.x + fit(s.z, s.y), c.y, c.z);
  controls.target.copy(c); controls.update();
}

// ---- levels ----
const tmpC = new THREE.Color();
function applyLevels(sw) {
  if (!sw) return;
  S.order.forEach((id, k) => {
    const f = S.fx.get(id); if (!f) return;
    f.level = sw.i[k] ?? 0; f.colour = sw.c[k] || '#ffffff';
    f.k = Math.pow(f.level / 100, 0.55) * f.gain;
    tmpC.set(f.colour);
    f.lens.material.color.copy(f.level > 0 ? tmpC.clone().multiplyScalar(0.18 + 0.82 * Math.min(1, f.k)) : new THREE.Color(0x111111));
    f.beam.material.uniforms.c.value.copy(tmpC);
    f.beam.material.uniforms.k.value = Math.min(1.4, f.k) * 0.55;
    f.beam.visible = S.beams && f.level > 0;
  });
  light();
  S.levelsAt = Date.now();
  fcDirty();
}
// Bank the lit fixtures: same CELL at the target and the same side it comes from (or straight down), weighted by
// linear level. The strongest LIGHTS banks become lights; the rest add their level to the nearest of those.
const lin = new THREE.Color();
function light() {
  const banks = new Map();
  if (S.pools) for (const f of S.fx.values()) {
    if (!(f.level > 0) || !f.g.visible) continue;
    const w = (f.level / 100) * f.gain, dx = f.pos.x - f.target.x, dz = f.pos.z - f.target.z, h = Math.hypot(dx, dz);
    const side = h < Math.abs(f.pos.y - f.target.y) * 0.35 ? 'T' : Math.abs(dx) > Math.abs(dz) ? (dx > 0 ? 'E' : 'W') : (dz > 0 ? 'S' : 'N');
    const key = `${Math.floor(f.target.x / CELL)},${Math.floor(f.target.z / CELL)},${side}`;
    let b = banks.get(key);
    if (!b) banks.set(key, b = { w: 0, p: new THREE.Vector3(), t: new THREE.Vector3(), c: new THREE.Color(0, 0, 0), half: 0, lo: f.target.clone(), hi: f.target.clone() });
    lin.set(f.colour);
    b.w += w; b.p.addScaledVector(f.pos, w); b.t.addScaledVector(f.target, w); b.c.add(lin.multiplyScalar(w)); b.half += HALF[f.kind] * w;
    b.lo.min(f.target); b.hi.max(f.target);
  }
  const all = [...banks.values()].sort((a, b) => b.w - a.w), top = all.slice(0, LIGHTS);
  for (const b of top) { b.e = b.w; b.p.divideScalar(b.w); b.t.divideScalar(b.w); }
  for (const b of all.slice(LIGHTS)) { const t = b.t.clone().divideScalar(b.w); let n = top[0], d = Infinity; for (const x of top) { const dd = x.t.distanceTo(t); if (dd < d) { d = dd; n = x; } } n.e += b.w; }
  // What lands on each bank's target from all of them, then one step down for the whole picture (holdBack), so colours
  // and the balance between banks stay as they are.
  let sum = 0, tot = 0;
  for (const b of top) { b.d = Math.max(4, b.p.distanceTo(b.t)); b.a = Math.min(1.25, b.half / b.w + Math.atan(b.hi.distanceTo(b.lo) / 2 / b.d)); b.dir = b.t.clone().sub(b.p).normalize(); }
  for (const q of top) {
    let e = 0;
    for (const b of top) { const to = q.t.clone().sub(b.p), l = Math.max(4, to.length()); if (to.normalize().dot(b.dir) >= Math.cos(b.a)) e += b.e * (b.d / l) ** 2; }
    sum += e * q.e; tot += q.e;
  }
  S.hold = tot > 0 ? holdBack(sum / tot) : 1;
  pools.forEach((L, n) => {
    const b = top[n];
    if (!b) { L.intensity = 0; return; }
    L.position.copy(b.p); L.target.position.copy(b.t);
    L.color.copy(b.c.multiplyScalar(1 / b.w)); const m = Math.max(L.color.r, L.color.g, L.color.b); if (m > 0) L.color.multiplyScalar(1 / m);
    L.angle = b.a; L.penumbra = 0.55;
    L.intensity = LUX * S.hold * b.e * b.d * b.d;
  });
  const key = pools.slice(0, SHADOWS).map(L => (L.intensity ? [...L.position.toArray(), ...L.target.position.toArray(), L.angle].map(n => n.toFixed(2)) : 0)).join();
  if (key !== shadowKey) { shadowKey = key; shadows(); }
}
let shadowKey = '';
const shadows = () => { renderer.shadowMap.needsUpdate = true; };

// ---- feed ----
let ws = null, dropped = false;
function subscribe() { if (ws?.readyState === 1 && S.space) ws.send(JSON.stringify({ type: 'levels', spaces: [S.space], stage: S.src === 'stage' })); }
function connect() {
  ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`);
  ws.onopen = () => { S.linked = true; $('#link').innerHTML = '<span class="ok">LINKED</span>'; subscribe();
    if (dropped) ws.send('{"type":"show"}'); // levels come in show order: a show changed meanwhile would light the wrong fixtures
  };
  ws.onmessage = e => {
    const m = JSON.parse(e.data);
    if (m.type === 'levels') applyLevels(m.spaces?.[S.space]);
    else if (m.type === 'show') { S.show = m.show; spaces(); buildRig(); }
    else if (m.type === 'viewer') { // the pack was rebuilt (import or room editor SAVE TO QLX)
      if (edit.dirty) { S.stale = true; edit.say('ROOM CHANGED: SAVE OR DISCARD TO LOAD IT', true); } else location.reload();
    }
  };
  ws.onclose = () => { S.linked = false; dropped = true; $('#link').innerHTML = '<span class="bad">NO SERVER</span>'; setTimeout(connect, 1500); };
}

// ---- HUD ----
function spaces() {
  const sel = $('#space');
  sel.innerHTML = S.show.spaces.map(x => `<option value="${esc(x.id)}">${esc(String(x.name).toUpperCase())} · ${x.fixtures.length}</option>`).join('');
  if (!S.show.spaces.some(x => x.id === S.space)) S.space = S.show.spaces[0]?.id || null;
  sel.value = S.space || '';
}
$('#space').onchange = e => { S.space = e.target.value; store.set('qlx.viewer.space', S.space); S.framed = false; buildRig(); };
function seg() { for (const b of $('#src').children) b.classList.toggle('sel', b.dataset.v === S.src); }
for (const b of $('#src').children) b.onclick = () => { S.src = b.dataset.v; store.set('qlx.viewer.src', S.src); seg(); subscribe(); };
function modeSeg() {
  $('#viewmode').hidden = !S.packOk;
  for (const b of $('#mode').children) b.classList.toggle('sel', b.dataset.v === (S.packOk ? S.mode : 'plain'));
}
for (const b of $('#mode').children) b.onclick = () => {
  if (!S.packOk) return;
  S.mode = b.dataset.v; store.set('qlx.viewer.mode', S.mode); modeSeg(); S.framed = false; buildRig();
};
const toggles = () => { $('#beams').classList.toggle('on', S.beams); $('#pools').classList.toggle('on', S.pools); for (const f of S.fx.values()) f.beam.visible = S.beams && f.level > 0; light(); };
$('#beams').onclick = () => { S.beams = !S.beams; store.set('qlx.viewer.beams', S.beams ? '1' : '0'); toggles(); };
$('#pools').onclick = () => { S.pools = !S.pools; store.set('qlx.viewer.light', S.pools ? '1' : '0'); toggles(); };
$('#frame').onclick = () => frame(false);
for (const b of document.querySelectorAll('[data-from]')) b.onclick = () => viewFrom(b.dataset.from);
const amb = () => { const a = +$('#amb').value / 100; hemi.intensity = 0.05 + 1.4 * a; sun.intensity = 0.05 + 1.0 * a; store.set('qlx.viewer.amb', $('#amb').value); };
$('#amb').value = store.get('qlx.viewer.amb') || 35; $('#amb').oninput = amb; amb();
const exp = () => { renderer.toneMappingExposure = Math.pow(2, (+$('#exp').value - 50) / 20); store.set('qlx.viewer.exp', $('#exp').value); };
$('#exp').value = store.get('qlx.viewer.exp') || 50; $('#exp').oninput = exp; exp();
// ---- the options panel: folds to its title bar; its sections fold one by one ----
function fold(on) {
  $('#hud').classList.toggle('fold', on);
  const b = $('#fold'); b.textContent = on ? 'OPTIONS' : 'HIDE'; b.setAttribute('aria-expanded', !on);
}
const small = () => innerWidth <= 820 || innerHeight <= 640;
fold(store.get('qlx.viewer.fold') ? store.get('qlx.viewer.fold') === '1' : small());
$('#fold').onclick = () => { const on = !$('#hud').classList.contains('fold'); fold(on); store.set('qlx.viewer.fold', on ? '1' : '0'); };
const shut = new Set((store.get('qlx.viewer.shut') ?? 'fc').split(',').filter(Boolean));
function sections() {
  for (const b of document.querySelectorAll('#hud .sec')) {
    const k = b.dataset.sec, open = !shut.has(k);
    b.setAttribute('aria-expanded', open);
    for (const el of document.querySelectorAll(`#hud [data-in=${k}]`)) el.classList.toggle('shut', !open);
  }
}
for (const b of document.querySelectorAll('#hud .sec')) b.onclick = () => { const k = b.dataset.sec; shut.has(k) ? shut.delete(k) : shut.add(k); store.set('qlx.viewer.shut', [...shut].join(',')); sections(); };
sections();
new ResizeObserver(() => document.body.style.setProperty('--tools-h', `${$('#tools').offsetHeight + 18}px`)).observe($('#tools'));

// ---- model layers: rig.layers toggles (KGO pack: WALLS, GRID), X-RAY makes rig.xray nodes see-through ----
S.off = new Set((() => { try { return JSON.parse(store.get('qlx.viewer.off') || '[]'); } catch { return []; } })());
S.xray = store.get('qlx.viewer.xray') === '1';
const startsAny = (name, list) => (list || []).some(p => name.startsWith(p));
const topOf = o => { while (o.parent && o.parent !== S.model) o = o.parent; return o; };
function modelVis() {
  if (!S.model) return;
  const L = Object.entries(S.packRig?.layers || {});
  for (const o of S.model.children) o.visible = o.userData.base !== false && !L.some(([k, ps]) => S.off.has(k) && startsAny(o.name, ps));
  shadows();
  for (const b of $('#layers').querySelectorAll('[data-layer]')) b.classList.toggle('on', !S.off.has(b.dataset.layer));
}
// X-RAY without a list from the model: the parts named as the shell of the room, else the tall thin parts on its outline.
// A model that is all one part has nothing to tell apart, so all of it fades.
function shell() {
  let parts = S.model.children;
  while (parts.length === 1 && parts[0].children.length && !parts[0].isMesh) parts = parts[0].children;
  const named = parts.filter(o => /wall|ceiling|roof|door|shell/i.test(o.name) && !/^set[^a-z]/i.test(o.name));
  if (named.length) return new Set(named);
  const room = new THREE.Box3().setFromObject(S.model), out = new Set(), b = new THREE.Box3(), size = new THREE.Vector3(), all = room.getSize(new THREE.Vector3());
  for (const o of parts) {
    if (b.setFromObject(o).isEmpty()) continue;
    b.getSize(size);
    const edge = Math.min(b.min.x - room.min.x, room.max.x - b.max.x, b.min.z - room.min.z, room.max.z - b.max.z) < 1;
    if (edge && size.y > all.y * 0.4 && Math.min(size.x, size.z) < 2.5 && Math.max(size.x, size.z) > Math.min(all.x, all.z) * 0.3) out.add(o);
  }
  return out.size ? out : new Set(parts);
}
const within = (o, set) => { for (; o && o !== S.model; o = o.parent) if (set.has(o)) return true; return false; };
function xray() {
  $('#xray').classList.toggle('on', S.xray);
  if (!S.model) return;
  const list = S.packRig?.xray, walls = S.xray && !list ? shell() : null;
  S.model.traverse(o => {
    if (!o.isMesh) return;
    const on = S.xray && (walls ? within(o, walls) : startsAny(topOf(o).name, list));
    if (on && !o.userData.xmat) {
      o.userData.xmat = o.material;
      const see = m => { const c = m.clone(); c.transparent = true; c.opacity = 0.12; c.depthWrite = false; return c; };
      o.material = Array.isArray(o.material) ? o.material.map(see) : see(o.material);
    } else if (!on && o.userData.xmat) {
      [].concat(o.material).forEach(m => m.dispose()); o.material = o.userData.xmat; delete o.userData.xmat;
    }
  });
}
function layerButtons() {
  const row = $('#layers'); row.hidden = !usePack();
  for (const b of row.querySelectorAll('[data-layer]')) b.remove();
  for (const k of Object.keys(S.packRig?.layers || {})) {
    const b = document.createElement('button'); b.dataset.layer = k; b.textContent = k.toUpperCase(); b.title = `Show or hide ${k.toLowerCase()}`;
    b.onclick = () => { S.off.has(k) ? S.off.delete(k) : S.off.add(k); store.set('qlx.viewer.off', JSON.stringify([...S.off])); modelVis(); };
    row.insertBefore(b, $('#xray'));
  }
}
$('#xray').onclick = () => { S.xray = !S.xray; store.set('qlx.viewer.xray', S.xray ? '1' : '0'); xray(); };

addEventListener('keydown', e => {
  if (e.target.closest('input,select') || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.key === 'x' || e.key === 'X') { $('#xray').click(); return; }
  if (e.key === 'm' || e.key === 'M') {
    if (!S.packOk) return;
    S.mode = S.mode === 'plain' ? 'pack' : 'plain'; store.set('qlx.viewer.mode', S.mode); modeSeg(); S.framed = false; buildRig();
    return;
  }
  if (e.key === 'c' || e.key === 'C') { $('#fc').click(); return; }
  if (e.key === 'h' || e.key === 'H') { setMap(MAPS[(MAPS.indexOf(FCS.map) + 1) % MAPS.length]); return; }
  if (e.key === 't' || e.key === 'T') { $('#fold').click(); return; }
  if (e.key === 'b' || e.key === 'B') $('#beams').click();
  else if (e.key === 'l' || e.key === 'L' || e.key === 'p' || e.key === 'P') $('#pools').click();
  else if (e.key === 'f' || e.key === 'F') frame(false);
});

async function setupKey() {
  let key = session.get('qlx.setup');
  const w = await fetch('/api/setup/whoami', key ? { headers: { 'x-qlx-setup': key } } : {}).then(r => r.json()).catch(() => ({}));
  if (w.setup) return key || 'demo'; // no key and SETUP all the same: the demo, which has no PIN
  session.set('qlx.setup', null);
  const pin = prompt('SETUP PIN');
  if (pin == null || pin === '') return null;
  const r = await fetch('/api/setup/unlock', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ pin }) }).then(x => x.json()).catch(e => ({ ok: false, message: e.message }));
  if (!r.ok) { edit.say((r.message || 'SETUP').toUpperCase(), true); return null; }
  session.set('qlx.setup', r.key); return r.key;
}
// MODEL: drop in a studio GLB as the room. The browser reads it, takes its floor rectangle, and the server keeps it as the pack.
let munits = store.get('qlx.viewer.munits') === 'm' ? 'm' : 'ft';
function munitSeg() { for (const b of document.querySelectorAll('#munits button')) b.classList.toggle('sel', b.dataset.v === munits); }
for (const b of document.querySelectorAll('#munits button')) b.onclick = () => { munits = b.dataset.v; store.set('qlx.viewer.munits', munits); munitSeg(); };
munitSeg();
$('#model').onclick = () => { if (edit.dirty) { edit.say('SAVE OR DISCARD FIRST', true); return; } $('#modelfile').click(); };
$('#modelfile').onchange = async e => {
  const file = e.target.files[0]; e.target.value = ''; if (!file) return;
  const say = t => { $('#modelsay').textContent = t; };
  if (file.size > 50 << 20) { say('OVER 50 MB'); return; }
  say('READING…');
  const buf = await file.arrayBuffer();
  if (new TextDecoder().decode(buf.slice(0, 4)) !== 'glTF') { say('NOT A GLB'); return; }
  let gltf;
  try { gltf = await new Promise((ok, no) => new GLTFLoader().parse(buf, '', ok, no)); } catch (x) { say(`GLB: ${x.message || x}`.toUpperCase().slice(0, 60)); return; }
  const box = new THREE.Box3().setFromObject(gltf.scene);
  if (box.isEmpty()) { say('MODEL IS EMPTY'); return; }
  // A model can say what it is: scene.extras.qlx { units, name, plan, camera, layers, xray, lights } (docs/design/viewer-3d.md).
  const own = gltf.scene.userData?.qlx || {}, units = own.units === 'ft' || own.units === 'm' ? own.units : munits;
  const k = units === 'm' ? 3.28084 : 1, r = n => Math.round(n * 100) / 100, h = (box.max.y - box.min.y) * k;
  const rig = { qlxViewerPack: 1, units, name: typeof own.name === 'string' && own.name ? own.name : file.name.replace(/\.[^.]+$/, ''),
    [own.lights ? 'area' : 'plan']: own.plan || { min: [r(box.min.x), r(box.min.z)], max: [r(box.max.x), r(box.max.z)], trim: r(Math.min(15, Math.max(8, h * 0.7)) / k) }, fixtures: {} };
  for (const x of ['camera', 'layers', 'xray']) if (own[x]) rig[x] = own[x];
  for (const [id, l] of Object.entries(own.lights || {})) if (Array.isArray(l) && l.length === 6 && l.every(Number.isFinite)) rig.fixtures[id] = { pos: l.slice(0, 3), target: l.slice(3) };
  const key = await setupKey(); if (!key) { say('SETUP PIN'); return; }
  say('SENDING…');
  const glb = await new Promise(ok => { const fr = new FileReader(); fr.onload = () => ok(String(fr.result).split(',')[1] || ''); fr.readAsDataURL(file); });
  const res = await fetch('/api/viewer/model', { method: 'POST', headers: { 'content-type': 'application/json', 'x-qlx-setup': key }, body: JSON.stringify({ rig, glb }) })
    .then(x => x.json()).catch(x => ({ ok: false, message: x.message }));
  say(res.ok ? 'MODEL SET' : (res.message || 'FAILED').toUpperCase().slice(0, 60));
};
// FILTER: a button for each universe and type in this space. On = drawn. Kept in this browser, by show.
function filterLoad() {
  const k = `qlx.viewer.hide.${S.show.name || ''}`; if (k === S.hideKey) return;
  S.hideKey = k; try { S.hide = new Set(JSON.parse(store.get(k) || '[]')); } catch { S.hide = new Set(); }
}
function redraw() {
  for (const [id, f] of S.fx) f.g.visible = shown(id);
  if (!edit.selection.every(shown)) edit.pick(edit.selection.filter(shown), 'set');
  light(); fcDirty(true); edit.sync(); roomRow(); info();
}
function roomRow() {
  const n = new Map(); for (const id of S.order) { const k = typeKey(id); n.set(k, (n.get(k) || 0) + 1); }
  const box = $('#types'), keys = [...n.keys()].sort((a, b) => parseInt(a) - parseInt(b) || n.get(b) - n.get(a)), sig = keys.map(k => k + n.get(k)).join();
  if (box.dataset.sig !== sig) {
    box.dataset.sig = sig; box.textContent = '';
    for (const k of keys) {
      const b = document.createElement('button'), [u, type, named] = k.split('|'), both = named ? n.has(`${u}|${type}`) : n.has(`${k}|named`), t = type + (!both ? '' : named ? ' · NAMED' : ' · NO NAME');
      b.dataset.k = k; b.title = `Universe ${u}, ${t}: draw or hide`; b.innerHTML = `<span>U${esc(u)} ${esc(t.replace(/_/g, ' ').trim().toUpperCase())}</span><i>${n.get(k)}</i>`;
      b.onclick = () => { S.hide.has(k) ? S.hide.delete(k) : S.hide.add(k); store.set(S.hideKey, JSON.stringify([...S.hide])); redraw(); };
      box.append(b);
    }
  }
  for (const b of box.children) { b.classList.toggle('on', !S.hide.has(b.dataset.k)); b.setAttribute('aria-pressed', !S.hide.has(b.dataset.k)); }
  const none = S.plan ? S.order.filter(id => !edit.mapOf(id)).length : 0, u = $('#loose');
  u.hidden = !none; u.textContent = `UNPLACED ${none}`; u.classList.toggle('on', looseOn());
  const own = S.order.filter(id => S.hung.has(id) && S.show.fixtures[id]?.map).length, b = $('#fromroom');
  b.hidden = !own; b.textContent = `MODEL POSITIONS ${own}`;
}
$('#loose').onclick = () => { S.loose = looseOn() ? '0' : '1'; store.set('qlx.viewer.unplaced', S.loose); redraw(); };
$('#fromroom').onclick = () => { const ids = S.order.filter(id => S.hung.has(id) && S.show.fixtures[id]?.map); edit.change(ids, () => null); edit.pick(ids, 'set'); };

// Hover: fixture id, label, level and colour.
const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
function pickFx(e) {
  ptr.set(e.clientX / innerWidth * 2 - 1, -(e.clientY / innerHeight) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObjects(rigG.children.filter(g => g.visible), true).find(h => h.object.userData.fx != null && !(h.object.material instanceof THREE.ShaderMaterial));
  return hit?.object.userData.fx ?? null;
}
renderer.domElement.addEventListener('pointermove', e => {
  const id = e.buttons || e.pointerType === 'touch' ? null : pickFx(e), tip = $('#tip');
  if (id == null) { tip.hidden = true; return; }
  const f = S.fx.get(id), F = S.show.fixtures[id] || {}, r = S.rig?.fixtures?.[id] || {};
  tip.innerHTML = `<span class="sw" style="background:${esc(f.colour)}"></span>${esc(id)} · ${esc(r.label || F.label || '')} · ${f.level}% · U${F.universe}/${F.address}`;
  tip.style.left = `${e.clientX + 14}px`; tip.style.top = `${e.clientY + 12}px`; tip.hidden = false;
});
S.pickFx = pickFx;
// Where a click lands in the room: the first solid surface no higher than `top`, else the floor. Null outside the room, so
// a click past the floor's edge does nothing (it used to land hundreds of feet away).
const visibleUp = o => { for (; o; o = o.parent) if (!o.visible) return false; return true; };
function hitFloor(e, top) {
  ptr.set(e.clientX / innerWidth * 2 - 1, -(e.clientY / innerHeight) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const p = S.plan, m = 6, b = p ? { x0: p.cx - p.W / 2 - m, x1: p.cx + p.W / 2 + m, z0: p.cz - p.D / 2 - m, z1: p.cz + p.D / 2 + m }
    : { x0: S.box.min.x - 12, x1: S.box.max.x + 12, z0: S.box.min.z - 12, z1: S.box.max.z + 12 };
  const inside = q => q.x >= b.x0 && q.x <= b.x1 && q.z >= b.z0 && q.z <= b.z1;
  const hit = ray.intersectObjects(world.children, true).find(h => h.object.isMesh && !h.object.userData.xmat && visibleUp(h.object) && h.point.y <= top && h.point.y > -1 && inside(h.point));
  if (hit) return hit.point;
  const t = -ray.ray.origin.y / ray.ray.direction.y; if (!(t > 0)) return null;
  const q = ray.ray.at(t, new THREE.Vector3());
  return inside(q) ? q : null;
}

// ---- FC: footcandle pins and map (fc.js). Direct light from the live levels; no bounce, no shadows. ----
// Pins: PIN is a tool. While it is picked, a click on the set drops a numbered pin at face height (STAND 5.2 ft, SIT 4.0 ft)
// facing where the view is from, as a meter held on the mark toward that camera. Each reads V (that vertical plane) and
// H (horizontal) in footcandles. PINS shows or hides them. They belong to one show, space and room, in this browser.
// MAP: OFF, FACE (face height, each point facing the view position) or FLOOR (horizontal at the floor).
const FCS = { on: store.get('qlx.viewer.fc') === '1', map: store.get('qlx.viewer.map') || 'off', curve: store.get('qlx.viewer.curve') || 'linear',
  h: +(store.get('qlx.viewer.pinh') || 5.2), cal: +(store.get('qlx.viewer.cal') || 1) || 1,
  pins: [], key: null, moving: null, lit: [], dirty: true, mapAt: 0, mapMax: 0,
  scale: store.get('qlx.viewer.fcscale') || 'auto', top: 200, clear: +(store.get('qlx.viewer.mapclear') ?? 45) };
const MAPS = ['off', 'face', 'floor'];
const litNow = () => (FCS.lit = prepare([...S.fx.values()].filter(f => f.g.visible), { curve: FCS.curve, cal: FCS.cal }));
let fcTimer = null;
function fcDirty(now) {
  if (!FCS.on && FCS.map === 'off') return;
  FCS.dirty = true;
  if (now) { clearTimeout(fcTimer); fcTimer = null; fcRun(); return; }
  if (!fcTimer) fcTimer = setTimeout(() => { fcTimer = null; fcRun(); }, Math.max(0, 250 - (Date.now() - FCS.mapAt)));
}
function fcRun() { if (!FCS.dirty) return; FCS.dirty = false; FCS.mapAt = Date.now(); litNow(); pinsRead(); mapRun(); }

// pins
const pinEls = new Map();
try { localStorage.removeItem('qlx.viewer.pins'); } catch {} // one list for every show and room, before pins had a home
const pinsKey = () => `qlx.viewer.pins.${JSON.stringify([S.show.name || '', S.space, usePack() ? S.pack.name : ''])}`;
function pinsLoad() {
  const k = pinsKey(); if (k === FCS.key) return;
  FCS.key = k; FCS.moving = null;
  let a; try { a = JSON.parse(store.get(k) || '[]'); } catch { a = []; }
  FCS.pins = (Array.isArray(a) ? a : []).filter(p => p && ['x', 'y', 'z', 'nx', 'nz'].every(n => Number.isFinite(p[n])));
  litNow(); pinsRead();
}
function savePins() { store.set(FCS.key, JSON.stringify(FCS.pins)); }
const stems = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0x2d8cff, transparent: true, opacity: 0.8, toneMapped: false }));
stems.frustumCulled = false; scene.add(stems);
function dropPin(e) {
  const q = hitFloor(e, FCS.h + 0.3);
  if (!q) { edit.say('OFF THE FLOOR', true); return; }
  const nx = camera.position.x - q.x, nz = camera.position.z - q.z, nl = Math.hypot(nx, nz) || 1, r = n => Math.round(n * 100) / 100;
  const at = { x: r(q.x), y: FCS.h, z: r(q.z), nx: r(nx / nl), nz: r(nz / nl) };
  // MOVE, or a second click on the same mark: that pin goes there, not one more on top of it.
  const p = FCS.moving || FCS.pins.find(p => Math.hypot(p.x - at.x, p.z - at.z) < 1);
  if (p) { Object.assign(p, at); if (FCS.moving) { FCS.moving = null; edit.setTool('select'); } }
  else if (FCS.pins.length >= 24) { edit.say('24 PINS AT MOST', true); return; }
  else FCS.pins.push({ n: Math.max(0, ...FCS.pins.map(p => p.n || 0)) + 1, ...at });
  edit.say(''); savePins(); litNow(); pinsRead(); placePins();
}
function pinGone(p) { FCS.pins = FCS.pins.filter(q => q !== p); if (FCS.moving === p) FCS.moving = null; savePins(); pinsRead(); }
let clearAt = 0;
function pinHud() {
  const n = FCS.pins.length;
  $('#fc').textContent = n ? `PINS ${n}` : 'PINS'; $('#fc').classList.toggle('on', FCS.on);
  $('#clrpins').disabled = !n; $('#clrpins').textContent = clearAt ? `CLEAR ${n}?` : 'CLEAR ALL';
  const list = $('#pinlist');
  list.hidden = !FCS.on || !n;
  if (list.childElementCount !== n || [...list.children].some((el, k) => el.pin !== FCS.pins[k])) {
    list.textContent = '';
    for (const p of FCS.pins) {
      const el = document.createElement('div'); el.className = 'row'; el.pin = p;
      el.innerHTML = '<span class="v"></span><button data-a="go" title="Bring this pin to the middle of the view">GO TO</button><button data-a="move" title="Next click on the set puts it there">MOVE</button><button data-a="x" title="Remove this pin" aria-label="Remove pin">×</button>';
      el.querySelector('[data-a=go]').onclick = () => { const d = new THREE.Vector3(p.x, p.y, p.z).sub(controls.target); controls.target.add(d); camera.position.add(d); };
      el.querySelector('[data-a=move]').onclick = () => { if (FCS.moving === p) edit.setTool('select'); else { edit.setTool('pin'); FCS.moving = p; edit.say(`CLICK WHERE PIN ${p.n} GOES`); pinHud(); } };
      el.querySelector('[data-a=x]').onclick = () => pinGone(p);
      list.append(el);
    }
  }
  for (const el of list.children) { el.querySelector('.v').textContent = `${el.pin.n} · ${el.pin.say || ''}`; el.querySelector('[data-a=move]').classList.toggle('on', FCS.moving === el.pin); }
}
function pinsRead() {
  const box = $('#pins');
  box.hidden = !FCS.on; stems.visible = FCS.on && FCS.pins.length > 0;
  for (const [n, el] of pinEls) if (!FCS.pins.includes(n)) { el.remove(); pinEls.delete(n); }
  if (!FCS.on) { pinHud(); return; }
  const seg = [];
  for (const p of FCS.pins) {
    for (const [dx, dz] of [[0.6, 0], [0, 0.6]]) seg.push(new THREE.Vector3(p.x - dx, 0.05, p.z - dz), new THREE.Vector3(p.x + dx, 0.05, p.z + dz));
    seg.push(new THREE.Vector3(p.x, 0, p.z), new THREE.Vector3(p.x, p.y, p.z));
    let el = pinEls.get(p);
    if (!el) { el = document.createElement('div'); el.className = 'pin m'; el.innerHTML = '<b></b><span class="v"></span><button title="Remove pin" aria-label="Remove pin">×</button>';
      el.querySelector('button').onclick = () => pinGone(p); box.append(el); pinEls.set(p, el); }
    const by = new Map();
    const v = fcAt(FCS.lit, p.x, p.y, p.z, p.nx, 0, p.nz, (id, e) => by.set(id, e));
    const h = fcAt(FCS.lit, p.x, p.y, p.z, 0, 1, 0);
    p.n ||= Math.max(0, ...FCS.pins.map(q => q.n || 0)) + 1;
    Object.defineProperty(p, 'say', { value: `V ${fmtFc(v)} · H ${fmtFc(h)} FC`, writable: true, configurable: true, enumerable: false });
    el.querySelector('b').textContent = p.n; el.querySelector('.v').textContent = p.say;
    el.title = [`FOOTCANDLES AT ${p.y.toFixed(1)} FT`, `V: UPRIGHT, FACING ${Math.round((Math.atan2(p.nx, p.nz) * 180 / Math.PI + 360) % 360)}°`, 'H: FACING UP',
      ...[...by].sort((a, b) => b[1] - a[1]).slice(0, 5).map(([id, e]) => { const f = S.fx.get(id); return `${id} ${f?.ptype?.name || ''} ${f?.level ?? 0}% · ${fmtFc(e)}`; })].join('\n');
  }
  stems.geometry.dispose(); stems.geometry = new THREE.BufferGeometry().setFromPoints(seg);
  pinHud();
}
const fmtFc = x => (x >= 100 ? Math.round(x) : x >= 10 ? x.toFixed(0) : x.toFixed(1));
const pv = new THREE.Vector3();
function placePins() {
  if (!FCS.on) return;
  const w = innerWidth, h = innerHeight;
  for (const p of FCS.pins) {
    const el = pinEls.get(p); if (!el) continue;
    pv.set(p.x, p.y, p.z).project(camera);
    const off = pv.z > 1 || pv.x < -1.1 || pv.x > 1.1 || pv.y < -1.1 || pv.y > 1.1;
    el.style.display = off ? 'none' : '';
    if (!off) el.style.transform = `translate(${((pv.x + 1) / 2 * w).toFixed(0)}px, ${((1 - pv.y) / 2 * h).toFixed(0)}px)`;
  }
}
// map: a canvas texture on a plane just above the floor, over the rig's footprint
let mapMesh = null, mapCv = null, mapGrid = null;
function mapGeom() {
  const b = S.box; if (!b) return null;
  const x0 = Math.floor(b.min.x - 6), x1 = Math.ceil(b.max.x + 6), z0 = Math.floor(b.min.z - 6), z1 = Math.ceil(b.max.z + 6);
  const W = x1 - x0, D = z1 - z0, cell = Math.max(1, Math.sqrt(W * D / 9000));
  return { x0, z0, W, D, cell, nx: Math.max(2, Math.round(W / cell)), nz: Math.max(2, Math.round(D / cell)) };
}
function mapRun() {
  const on = FCS.map !== 'off';
  if (!on) { if (mapMesh) mapMesh.visible = false; legend(); return; }
  const G = mapGeom(); if (!G) return;
  const key = `${G.x0},${G.z0},${G.nx},${G.nz}`;
  if (!mapMesh || mapGrid !== key) {
    if (mapMesh) { scene.remove(mapMesh); mapMesh.geometry.dispose(); mapMesh.material.map.dispose(); mapMesh.material.dispose(); }
    mapCv = document.createElement('canvas'); mapCv.width = G.nx; mapCv.height = G.nz;
    const tex = new THREE.CanvasTexture(mapCv); tex.colorSpace = THREE.SRGBColorSpace; tex.magFilter = THREE.LinearFilter; tex.minFilter = THREE.LinearFilter;
    mapMesh = new THREE.Mesh(new THREE.PlaneGeometry(G.W, G.D), new THREE.MeshBasicMaterial({ map: tex, transparent: true, depthWrite: false, toneMapped: false, polygonOffset: true, polygonOffsetFactor: -2 }));
    mapMesh.rotation.x = -Math.PI / 2; mapMesh.position.set(G.x0 + G.W / 2, 0.15, G.z0 + G.D / 2); mapMesh.renderOrder = 2; mapMesh.userData.fcmap = true;
    scene.add(mapMesh); mapGrid = key;
  }
  mapMesh.visible = true;
  const ctx = mapCv.getContext('2d'), img = ctx.createImageData(G.nx, G.nz), face = FCS.map === 'face', y = face ? FCS.h : 0.05;
  const cx = camera.position.x, cz = camera.position.z, lit = FCS.lit;
  let mx = 0; const val = new Float32Array(G.nx * G.nz);
  for (let j = 0; j < G.nz; j++) for (let i = 0; i < G.nx; i++) {
    const x = G.x0 + (i + 0.5) * G.W / G.nx, z = G.z0 + (j + 0.5) * G.D / G.nz;
    let e;
    if (face) { const nx = cx - x, nz = cz - z, nl = Math.hypot(nx, nz) || 1; e = fcAt(lit, x, y, z, nx / nl, 0, nz / nl); }
    else e = fcAt(lit, x, y, z, 0, 1, 0);
    if (e > mx) mx = e;
    val[j * G.nx + i] = e;
  }
  FCS.top = FCS.scale === 'auto' ? autoTop(val) : +FCS.scale;
  for (let k = 0; k < val.length; k++) {
    const e = val[k], o = k * 4, c = rampRGB(e, FCS.top);
    img.data[o] = c[0]; img.data[o + 1] = c[1]; img.data[o + 2] = c[2]; img.data[o + 3] = e < 0.5 ? 0 : 255;
  }
  mapMesh.material.opacity = 1 - FCS.clear / 100;
  ctx.putImageData(img, 0, 0); mapMesh.material.map.needsUpdate = true;
  FCS.mapMax = mx; legend();
}
// FACE reads toward the view, so it follows the camera (throttled like the levels).
controls.addEventListener('change', () => { if (FCS.map === 'face') fcDirty(); });

// HUD
function legend() {
  const L = $('#fcleg'), show = FCS.on || FCS.map !== 'off';
  L.hidden = !show;
  if (!show) return;
  $('#fcbar').style.background = `linear-gradient(90deg, ${STOPS.map(([v, c]) => `rgb(${c.join(',')}) ${(v * 100).toFixed(0)}%`).join(', ')})`;
  [...$('#fcticks').children].forEach((el, k) => { el.textContent = k * FCS.top / 4 + (k === 4 ? ' FC' : ''); });
  $('#fcmax').textContent = FCS.map === 'off' ? '' : `MAX ${fmtFc(FCS.mapMax)} FC ${FCS.map === 'face' ? `@ ${FCS.h} FT → VIEW` : '@ FLOOR'}`;
}
function fcHud() {
  for (const b of $('#map').children) b.classList.toggle('sel', b.dataset.v === FCS.map);
  for (const b of $('#curve').children) b.classList.toggle('sel', b.dataset.v === FCS.curve);
  for (const b of $('#fcscale').children) b.classList.toggle('sel', b.dataset.v === FCS.scale);
  $('#maprow').hidden = $('#mapsee').hidden = FCS.map === 'off'; $('#mapclear').value = FCS.clear;
  for (const b of $('#pinh').children) b.classList.toggle('sel', +b.dataset.v === FCS.h);
  $('#cal').value = FCS.cal.toFixed(2);
  legend(); pinHud();
}
function showPins(on) { FCS.on = on; store.set('qlx.viewer.fc', on ? '1' : '0'); fcHud(); fcDirty(true); pinsRead(); }
$('#fc').onclick = () => { if (FCS.on && edit.tool === 'pin') edit.setTool('select'); showPins(!FCS.on); };
function setMap(m) { FCS.map = m; store.set('qlx.viewer.map', m); fcHud(); FCS.dirty = true; fcRun(); }
for (const b of $('#map').children) b.onclick = () => setMap(b.dataset.v);
for (const b of $('#fcscale').children) b.onclick = () => { FCS.scale = b.dataset.v; store.set('qlx.viewer.fcscale', FCS.scale); fcHud(); fcDirty(true); };
$('#mapclear').oninput = e => { FCS.clear = +e.target.value; store.set('qlx.viewer.mapclear', String(FCS.clear)); if (mapMesh) mapMesh.material.opacity = 1 - FCS.clear / 100; };
for (const b of $('#curve').children) b.onclick = () => { FCS.curve = b.dataset.v; store.set('qlx.viewer.curve', FCS.curve); fcHud(); fcDirty(true); };
for (const b of $('#pinh').children) b.onclick = () => { FCS.h = +b.dataset.v; store.set('qlx.viewer.pinh', String(FCS.h)); fcHud(); fcDirty(true); };
$('#cal').onchange = e => { const v = +e.target.value; if (v > 0 && v <= 20) { FCS.cal = v; store.set('qlx.viewer.cal', String(v)); } fcHud(); fcDirty(true); };
$('#clrpins').onclick = () => {
  if (!clearAt) { clearAt = setTimeout(() => { clearAt = 0; pinHud(); }, 3000); pinHud(); return; }
  clearTimeout(clearAt); clearAt = 0; FCS.pins = []; FCS.moving = null; savePins(); pinsRead();
};
const edit = createEditor({ S, $, scene, camera, controls, dom: renderer.domElement, setupKey, hitFloor, refresh: rehang, onPin: dropPin,
  canEdit: () => !!S.plan, small: small(),
  onTool: t => { if (t !== 'pin') FCS.moving = null; if (t === 'pin' && !FCS.on) showPins(true); else pinHud(); },
  onClean: () => { if (S.stale) location.reload(); } });
fcHud();

// ---- SpaceMouse ----
// Off until SPACEMOUSE is pressed in this browser. SpaceMouse Control on the same PC reads the puck and keeps the settings;
// this only moves the camera. FRAME is the puck's home button.
if (window.SpaceMouse) {
  const SAY = { off: '', connecting: '…', waiting: 'START SPACEMOUSE CONTROL ON THIS PC', nopuck: 'PLUG IN THE PUCK', ready: 'READY' };
  const sm = window.SpaceMouse.connect({ target: 'qlx', title: 'QLX viewer', onState: s => {
    const on = s !== 'off';
    $('#smouse').classList.toggle('on', on); $('#smouse').setAttribute('aria-pressed', on);
    $('#smsay').textContent = SAY[s]; $('#smset').hidden = !(s === 'ready' || s === 'nopuck');
  } });
  window.SpaceMouse.driveCamera(sm, { camera, controls, home: () => frame() });
  $('#smouse').onclick = () => sm.toggle();
  $('#smset').onclick = () => openWin(sm.setupUrl, 'spacemouse-setup');
} else $('#smrow').hidden = true;

// ---- start ----
async function start() {
  const [look, vw] = await Promise.all([fetch('/api/look').then(r => r.json()), fetch('/api/viewer').then(r => r.json()).catch(() => ({}))]);
  S.show = look.show; S.pack = vw.pack || null;
  document.getElementById('editroom').hidden = !(vw.room && !vw.glbOnly); // room builder installed, and this pack has a room to edit
  S.packOk = !!(S.pack && !(S.pack.problems || []).length);
  if (!S.packOk) S.mode = 'plain';
  else if (S.mode !== 'pack' && S.mode !== 'plain') S.mode = 'pack';
  if (S.packOk) {
    S.packRig = await fetch('/viewer/pack/rig.json').then(r => r.json()).catch(() => null);
    if (!S.packRig) S.packOk = false;
    if (S.packOk && S.pack.model) {
      new GLTFLoader().load('/viewer/pack/model.glb', g => {
        const scale = S.packRig?.units === 'm' ? 3.28084 : 1; g.scene.scale.setScalar(scale);
        // show: name prefixes of the top-level nodes to keep (a building model holds far more than the studio);
        // hide: node names to drop; clip: the box the model is cut to.
        const keep = Array.isArray(S.packRig?.show) && S.packRig.show.length ? S.packRig.show : null, hide = new Set(S.packRig?.hide || []);
        for (const o of g.scene.children) o.userData.base = (!keep || keep.some(p => o.name.startsWith(p))) && !hide.has(o.name);
        g.scene.traverse(o => { if (o.parent !== g.scene && hide.has(o.name)) o.visible = false; });
        const cl = S.packRig?.clip;
        if (cl) {
          const mn = new THREE.Vector3().fromArray(cl.min).multiplyScalar(scale), mx = new THREE.Vector3().fromArray(cl.max).multiplyScalar(scale);
          const planes = [[1, 0, 0, -mn.x], [-1, 0, 0, mx.x], [0, 1, 0, -mn.y], [0, -1, 0, mx.y], [0, 0, 1, -mn.z], [0, 0, -1, mx.z]].map(([x, y, z, c]) => new THREE.Plane(new THREE.Vector3(x, y, z), c));
          renderer.localClippingEnabled = true;
          g.scene.traverse(o => { if (o.isMesh) for (const m of [].concat(o.material)) { m.clippingPlanes = planes; m.clipShadows = true; } });
        }
        g.scene.traverse(o => { if (o.isMesh) { o.castShadow = true; o.receiveShadow = true; } });
        S.model = g.scene; world.add(g.scene);
        layerButtons(); modelVis(); xray();
        setModelVisible(!!usePack());
        if (usePack()) { for (const o of [...world.children]) if (o.userData.floor) world.remove(o); }
        else if (S.box) floorFor(S.box);
        $('#layers').hidden = !usePack();
      }, undefined, err => { S.pack.problems = [...(S.pack.problems || []), `model.glb: ${err.message || err}`]; info(); });
    }
  }
  S.packLoaded = S.packOk;   // buildRig() turns packOk off for a space the pack does not fit
  S.space = qs.get('space') || store.get('qlx.viewer.space') || null;
  spaces(); seg(); modeSeg(); toggles(); buildRig(); edit.setTool('select'); connect();
}
if (qs.has('test')) window.viewerTest = { S, FCS, edit, scene, camera, controls, THREE }; // tools/viewer-smoke.mjs
start().catch(e => { $('#info').textContent = `! ${e.message}`; });

setInterval(info, 500);
(function loop() { requestAnimationFrame(loop); controls.update(); renderer.render(scene, camera); placePins(); })();
