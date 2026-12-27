// Viewer editing in a real browser: pick, move, aim, trim, save, footcandle pins, a dropped-in model, small screens.
// Needs a built engine (cargo build -p studio-lx) and playwright (NODE_PATH). Pictures go to $VIEWER_SHOTS (default: none).
// Run: node tools/viewer-smoke.mjs
import { spawn } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';
const { chromium } = createRequire(import.meta.url)('playwright');
const root = resolve(import.meta.dirname, '..'), PIN = '2468', PORT = 18187, url = `http://127.0.0.1:${PORT}`;
const bin = join(root, 'target', 'debug', process.platform === 'win32' ? 'studio-lx.exe' : 'studio-lx');
const shots = process.env.VIEWER_SHOTS; if (shots) mkdirSync(shots, { recursive: true });
const data = mkdtempSync(join(tmpdir(), 'qlx-viewer-')), show = join(data, 'show.qlx.json');
copyFileSync(join(root, 'crates/studio-lx/demo-show.json'), show);

// A made-up 60 x 45 ft studio that says where two lights hang.
function studioGlb(name, lights) {
  const P = [], I = [], box = (a, b) => { const k = P.length / 3; for (const x of [a[0], b[0]]) for (const y of [a[1], b[1]]) for (const z of [a[2], b[2]]) P.push(x, y, z); for (const t of [0, 1, 3, 0, 3, 2, 4, 6, 7, 4, 7, 5, 0, 4, 5, 0, 5, 1, 2, 3, 7, 2, 7, 6, 0, 2, 6, 0, 6, 4, 1, 5, 7, 1, 7, 3]) I.push(k % 8 + t); };
  box([0, -0.2, -45], [60, 0, 0]); box([0, 0, -45], [60, 14, -44.5]); box([0, 0, -45], [0.5, 14, 0]); box([22, 0, -24], [36, 3, -20]);
  const names = ['FLOOR', 'BACK', 'LEFT', 'DESK'], per = I.length / names.length;   // no part is called a wall: X-RAY has to find them
  const pos = Buffer.from(new Float32Array(P).buffer), idx = Buffer.from(new Uint32Array(I).buffer);
  const doc = { asset: { version: '2.0' }, scene: 0, scenes: [{ nodes: names.map((_, k) => k), extras: { qlx: { units: 'ft', name, plan: { min: [0, -45], max: [60, 0], trim: 15 }, lights } } }], nodes: names.map((name, mesh) => ({ name, mesh })),
    meshes: names.map((_, k) => ({ primitives: [{ attributes: { POSITION: 2 * k }, indices: 2 * k + 1, material: 0 }] })), materials: [{ doubleSided: true, pbrMetallicRoughness: { baseColorFactor: [0.4, 0.42, 0.45, 1], metallicFactor: 0 } }],
    accessors: names.flatMap((_, k) => { const v = P.slice(k * 24, k * 24 + 24), c = a => v.filter((_, n) => n % 3 === a); return [{ bufferView: 0, byteOffset: k * 96, componentType: 5126, count: 8, type: 'VEC3', min: [0, 1, 2].map(a => Math.fround(Math.min(...c(a)))), max: [0, 1, 2].map(a => Math.fround(Math.max(...c(a)))) }, { bufferView: 1, byteOffset: k * per * 4, componentType: 5125, count: per, type: 'SCALAR' }]; }),
    bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: pos.length }, { buffer: 0, byteOffset: pos.length, byteLength: idx.length }], buffers: [{ byteLength: pos.length + idx.length }] };
  let js = JSON.stringify(doc); js += ' '.repeat(-js.length & 3);
  const head = Buffer.alloc(20), mid = Buffer.alloc(8), len = 28 + js.length + pos.length + idx.length;
  head.write('glTF', 0); head.writeUInt32LE(2, 4); head.writeUInt32LE(len, 8); head.writeUInt32LE(js.length, 12); head.write('JSON', 16); mid.writeUInt32LE(pos.length + idx.length, 0); mid.write('BIN\0', 4);
  return Buffer.concat([head, Buffer.from(js), mid, pos, idx]);
}

const srv = spawn(bin, [`--show=${show}`, `--data=${data}`, `--port=${PORT}`, `--setup-pin=${PIN}`, '--no-sacn', '--no-tsl', '--no-https'], { stdio: 'ignore', env: { ...process.env, HOME: data, USERPROFILE: data } });
const browser = await chromium.launch({ args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] });
let failed = 0;
const step = async (name, f) => { try { await f(); console.log(`ok   ${name}`); } catch (e) { failed++; console.log(`FAIL ${name}\n     ${String(e.stack || e).split('\n').slice(0, 5).join('\n     ')}`); } };
try {
  for (let i = 0; i < 40; i++) { try { if ((await fetch(url)).ok) break; } catch {} await new Promise(r => setTimeout(r, 250)); }
  const errors = [];
  async function open(opts, init) {
    const ctx = await browser.newContext(opts), page = await ctx.newPage();
    page.on('pageerror', e => errors.push(e.message)); page.on('dialog', d => d.accept(PIN));
    if (init) await page.addInitScript(init);
    await page.goto(`${url}/viewer?test=1`); await ready(page); return page;
  }
  const ready = async page => { await page.waitForFunction(() => window.viewerTest?.S.fx.size > 0 && document.querySelector('#link').textContent === 'LINKED', null, { timeout: 20000 });
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))); };   // and drawn once: until then nothing has a place on the screen
  const at = (page, id, what = 'pos') => page.evaluate(([id, what]) => { const { S, camera, THREE } = window.viewerTest, v = new THREE.Vector3().copy(S.fx.get(id)[what]).project(camera); return [(v.x + 1) / 2 * innerWidth, (1 - v.y) / 2 * innerHeight]; }, [id, what]);
  const feet = (page, id, what = 'pos') => page.evaluate(([id, what]) => window.viewerTest.S.fx.get(id)[what].toArray(), [id, what]);
  const picked = page => page.evaluate(() => window.viewerTest.edit.selection);
  const pins = page => page.evaluate(() => window.viewerTest.FCS.pins.length);
  const shot = async (page, name) => { if (shots) { await page.waitForTimeout(700); await page.screenshot({ path: join(shots, `${name}.png`) }); } };
  const near = (a, b, e = 0.1) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < e, `${a.map(n => n.toFixed(2))} is not ${b.map(n => n.toFixed(2))}`));
  // A light clear of the panels and of its neighbours on screen.
  const clear = page => page.evaluate(() => { const { S, camera, THREE } = window.viewerTest, at = id => { const v = new THREE.Vector3().copy(S.fx.get(id).pos).project(camera); return [(v.x + 1) / 2 * innerWidth, (1 - v.y) / 2 * innerHeight]; };
    const c = document.querySelector('#c canvas'); return S.order.filter(id => { const [x, y] = at(id); return document.elementFromPoint(x, y) === c && S.order.every(o => o === id || Math.hypot(at(o)[0] - x, at(o)[1] - y) > 34); }); });

  // As in the report: footcandles left on from before, with the old one-list-for-everything pins in storage.
  const page = await open({ viewport: { width: 1440, height: 900 } }, () => { if (!localStorage.getItem('seeded')) { localStorage.setItem('seeded', '1'); localStorage.setItem('qlx.viewer.fc', '1'); localStorage.setItem('qlx.viewer.pins', JSON.stringify([{ x: 900, y: 5.2, z: 900, nx: 1, nz: 0 }])); } });
  await fetch(`${url}/api/command`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ cmd: { op: 'fire', space: 'studio-a', look: Object.keys(JSON.parse(readFileSync(show)).looks)[0] } }) }).catch(() => {});
  let a, b, other;
  await step('nothing picked: no trim or aim block', async () => assert.equal(await page.isVisible('#edit'), false));
  await step('a click picks a light with footcandles on, and drops no pin', async () => {
    [a, b, other] = await clear(page); assert.ok(a && b, 'two lights clear of the panels');
    await page.mouse.click(...await at(page, a)); assert.deepEqual(await picked(page), [a]); assert.equal(await pins(page), 0); assert.ok(await page.isVisible('#edit'));
  });
  await step('Shift adds, ALL and SAME TYPE pick many', async () => {
    await page.keyboard.down('Shift'); await page.mouse.click(...await at(page, b)); await page.keyboard.up('Shift'); assert.deepEqual(await picked(page), [a, b]);
    await page.click('#seltype'); assert.ok((await picked(page)).length >= 1);
  });
  await step('BOX picks what it covers', async () => {
    await page.click('#selnone').catch(() => {}); await page.click('[data-tool=box]');
    const [x, y] = await at(page, a); await page.mouse.move(x - 18, y - 18); await page.mouse.down(); await page.mouse.move(x + 18, y + 18, { steps: 4 }); await page.mouse.up();
    assert.deepEqual(await picked(page), [a]);
  });
  await step('typed trim goes to every picked light', async () => {
    await page.click('[data-tool=select]'); await page.mouse.click(...await at(page, a)); await page.click('#selall'); const n = (await picked(page)).length;
    await page.fill('#trim', '13.5'); await page.press('#trim', 'Enter');
    for (const id of await picked(page)) assert.equal((await feet(page, id))[1], 13.5);
    assert.equal(await page.textContent('#savepos'), `SAVE ${n}`);
  });
  await step('SAVE holds after a reload', async () => {
    await page.click('#savepos'); await page.waitForFunction(() => /^SAVED/.test(document.querySelector('#editsay').textContent), null, { timeout: 10000 });
    await page.reload(); await ready(page); assert.equal((await feet(page, a))[1], 13.5);
    assert.equal(JSON.parse(readFileSync(show)).fixtures[a].map.trim, 13.5);
  });
  await step('MOVE: dragging the X handle moves X only, UNDO puts it back, REDO moves it again', async () => {
    await page.mouse.click(...await at(page, a)); await page.click('[data-tool=move]'); await page.waitForTimeout(300);
    const was = await feet(page, a), aim = await feet(page, a, 'target');
    const h = await page.evaluate(id => { const { S, camera, THREE } = window.viewerTest, p = S.fx.get(id).pos, px = q => { const v = q.clone().project(camera); return [(v.x + 1) / 2 * innerWidth, (1 - v.y) / 2 * innerHeight]; };
      const d = camera.position.distanceTo(p) * Math.min(1.9 * Math.tan(Math.PI * camera.fov / 360), 7) * 0.85 / 4; return [px(p.clone().add(new THREE.Vector3(d * 0.42, 0, 0))), px(p.clone().add(new THREE.Vector3(d * 0.42 + 6, 0, 0)))]; }, a);
    await page.mouse.move(...h[0]); await page.waitForTimeout(150); await page.mouse.down(); await page.mouse.move(...h[1], { steps: 8 }); await shot(page, 'move'); await page.mouse.up();
    const now = await feet(page, a); assert.ok(Math.abs(now[0] - was[0]) > 2, `X went ${was[0]} to ${now[0]}`); near([now[1], now[2]], [was[1], was[2]], 0.05);
    near(await feet(page, a, 'target'), aim, 0.05);
    await page.keyboard.press('Control+z'); near(await feet(page, a), was, 0.02); await page.click('#redo'); near(await feet(page, a), now, 0.02);
  });
  await step('AIM: a click on the floor points the light there at face height', async () => {
    await page.click('[data-tool=aim]');
    const goal = await page.evaluate(() => { const { S, camera, THREE } = window.viewerTest, g = new THREE.Vector3(S.plan.cx + 4, 0, S.plan.cz + 6), v = g.clone().project(camera); return { g: g.toArray(), p: [(v.x + 1) / 2 * innerWidth, (1 - v.y) / 2 * innerHeight] }; });
    await page.mouse.click(...goal.p); const t = await feet(page, a, 'target'); near([t[0], t[2]], [goal.g[0], goal.g[2]], 0.6); near([t[1]], [5.2], 0.01); assert.deepEqual(await picked(page), [a]);
    await shot(page, 'aim');
  });
  await step('DISCARD goes back to what was saved', async () => { await page.click('#discard'); assert.equal(await page.isVisible('#pending'), false); });
  await step('pins drop only with DROP PIN, and not past the floor', async () => {
    await page.click('[data-tool=pin]');
    const spot = (dx, dz) => page.evaluate(([dx, dz]) => { const { S, camera, THREE } = window.viewerTest, v = new THREE.Vector3(S.plan.cx + dx, 0, S.plan.cz + dz).project(camera); return [(v.x + 1) / 2 * innerWidth, (1 - v.y) / 2 * innerHeight]; }, [dx, dz]);
    await page.mouse.click(...await spot(-4, 4)); await page.mouse.click(...await spot(6, 2)); assert.equal(await pins(page), 2);
    await page.mouse.click(...await spot(6, 2)); assert.equal(await pins(page), 2, 'same mark: no second pin');
    await page.evaluate(() => { const { camera, controls } = window.viewerTest; window.back = [camera.position.clone(), controls.target.clone()]; camera.position.set(0, 6, 60); controls.target.set(0, 20, 0); controls.update(); });
    await page.mouse.click(1000, 200); assert.equal(await pins(page), 2, 'a click on the sky'); assert.match(await page.textContent('#editsay'), /OFF THE FLOOR/);
    await page.evaluate(() => { const { camera, controls } = window.viewerTest; camera.position.copy(window.back[0]); controls.target.copy(window.back[1]); controls.update(); });
    await page.click('[data-sec=fc]'); assert.match(await page.textContent('.pin .v'), /V [\d.]+ · H [\d.]+ FC/); await shot(page, 'pins');
    await page.click('[data-tool=select]'); await page.mouse.click(...await spot(0, 9)); assert.equal(await pins(page), 2);
    await page.click('#fc'); assert.equal(await page.isVisible('#pins'), false); await page.click('#fc');
    await page.click('#pinlist [data-a=x]'); assert.equal(await pins(page), 1);
  });
  await step('a model loads by itself, pins stay with the old room, and PLACE hangs its lights', async () => {
    await page.click('[data-sec=fc]');
    const lights = { [a]: [12, 13, -30, 28, 5, -22], [b]: [44, 13, -12, 28, 5, -22] };
    const wait = page.waitForNavigation({ timeout: 20000 });
    await page.setInputFiles('#modelfile', { name: 'studio.glb', mimeType: 'model/gltf-binary', buffer: studioGlb('SMOKE STUDIO', lights) }); await wait; await ready(page);
    await page.waitForFunction(() => window.viewerTest.S.model, null, { timeout: 10000 });
    assert.equal(await pins(page), 0, 'pins of the plain floor'); assert.match(await page.textContent('#info'), /SMOKE STUDIO/);
    assert.equal(await page.textContent('#fromroom'), 'MODEL POSITIONS 2'); await page.click('#fromroom');
    near(await feet(page, a), [12, 13, -30]); near(await feet(page, b, 'target'), [28, 5, -22]); assert.equal((await picked(page)).length, 2);
    await page.click('#savepos'); await page.waitForFunction(() => /^SAVED 2/.test(document.querySelector('#editsay').textContent)); await shot(page, 'wide');
  });
  await step('X-RAY fades the outside walls and leaves the floor and the desk', async () => {
    await page.click('#xray'); const faded = await page.evaluate(() => { const out = []; window.viewerTest.S.model.traverse(o => { if (o.userData.xmat) out.push(o.name); }); return out.sort(); });
    assert.deepEqual(faded, ['BACK', 'LEFT']); await page.click('#xray');
  });
  await step('the map keeps the set in view: AUTO scale, a fixed scale, see through', async () => {
    await page.click('[data-sec=fc]'); await page.click('#map [data-v=floor]');
    const top = () => page.evaluate(() => { const { FCS } = window.viewerTest; return [FCS.top, FCS.mapMax]; }), [auto, max] = await top();
    assert.ok(auto >= 50 && max > 0, `top ${auto}, max ${max}`); assert.match(await page.textContent('#fcticks'), new RegExp(`${auto} FC`)); await shot(page, 'map');
    await page.click('#fcscale [data-v="1000"]'); assert.equal((await top())[0], 1000); await page.click('#fcscale [data-v=auto]'); assert.equal((await top())[0], auto);
    await page.fill('#mapclear', '80'); assert.ok(await page.evaluate(() => { let o = null; window.viewerTest.scene.traverse(x => { if (x.userData.fcmap) o = x.material.opacity; }); return Math.abs(o - 0.2) < 1e-6; }));
    await page.fill('#mapclear', '45'); await page.click('#map [data-v=off]'); await page.click('[data-sec=fc]');
  });
  await step('FILTER hides a universe and type here and nowhere else, and stays off after a reload', async () => {
    const k = await page.evaluate(id => { const F = window.viewerTest.S.show.fixtures[id]; return `${F.universe}|${F.type}`; }, a), off = () => page.evaluate(id => window.viewerTest.S.fx.get(id).g.visible, a);
    await page.click(`#types [data-k="${k}"]`); assert.equal(await off(), false); assert.match(await page.textContent('#info'), /HIDDEN/); assert.deepEqual(await picked(page), [], 'a hidden light stays picked'); await shot(page, 'filter');
    await page.reload(); await ready(page); assert.equal(await off(), false); 
    await page.click(`#types [data-k="${k}"]`); assert.equal(await off(), true);
  });
  await step('lights with no show position hang where the model has them, the rest wait aside', async () => {
    await fetch(`${url}/api/command`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ cmd: { op: 'place', positions: { [a]: null, [b]: null, [other]: null } } }) });
    await page.waitForFunction(id => !window.viewerTest.S.show.fixtures[id].map, other); near(await feet(page, a), [12, 13, -30]); near(await feet(page, b, 'target'), [28, 5, -22]);
    assert.equal(await page.evaluate(id => window.viewerTest.S.fx.get(id).g.visible, other), false); assert.match(await page.textContent('#loose'), /UNPLACED 1/);
    await page.click('#loose'); assert.ok((await feet(page, other))[2] > 0, 'past the front edge');
    await page.evaluate(id => window.viewerTest.edit.pick([id], 'set'), a); await page.fill('#px', '20'); await page.press('#px', 'Enter'); near(await feet(page, a), [20, 13, -30]);
    await page.click('#savepos'); await page.waitForFunction(() => /^SAVED 1/.test(document.querySelector('#editsay').textContent)); near(await feet(page, a), [20, 13, -30]);
  });
  await step('STAGE moves a light on the plan and keeps its trim and aim', async () => {
    await fetch(`${url}/api/command`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ cmd: { op: 'place', positions: { [a]: { x: 40, y: 40 } } } }) });
    const m = JSON.parse(readFileSync(show)).fixtures[a].map; assert.equal(m.x, 40); assert.equal(m.trim, 13); assert.equal(m.target.length, 3);
  });
  await page.context().close();   // one 3D page at a time: the runner draws in software
  const phone = await open({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 });
  await step('phone: options start folded, a tap picks a light, the card fits', async () => {
    assert.ok(await phone.evaluate(() => document.querySelector('#hud').classList.contains('fold'))); await shot(phone, 'phone-folded');
    const id = (await clear(phone))[0]; assert.ok(id); await phone.touchscreen.tap(...await at(phone, id)); assert.deepEqual(await picked(phone), [id]);
    await phone.tap('[data-tool=aim]'); await shot(phone, 'phone-picked');
    const over = await phone.evaluate(() => { const r = q => document.querySelector(q).getBoundingClientRect(), e = r('#edit'), t = r('#tools'); return { gap: t.top - e.bottom, right: innerWidth - Math.max(e.right, t.right), bottom: innerHeight - t.bottom }; });
    assert.ok(over.gap >= 0 && over.right >= 0 && over.bottom >= 0, JSON.stringify(over));
    await phone.tap('#editfold'); assert.ok(await phone.isVisible('#trim')); await shot(phone, 'phone-numbers'); await phone.tap('#editfold');
    await phone.tap('#fold'); assert.ok(await phone.isVisible('#space')); await shot(phone, 'phone-options');
  });
  await phone.context().close();
  const elo = await open({ viewport: { width: 1024, height: 600 }, hasTouch: true });
  await step('small touch screen: the options scroll inside the screen and fold', async () => {
    await shot(elo, 'small'); await elo.click('#fold');
    const h = await elo.evaluate(() => document.querySelector('#hud').getBoundingClientRect().bottom); const t = await elo.evaluate(() => document.querySelector('#tools').getBoundingClientRect().top); assert.ok(h <= t, `options end at ${h}, tools start at ${t}`); await shot(elo, 'small-other');
  });
  await step('no page errors', async () => assert.deepEqual(errors, []));
} finally { await browser.close(); srv.kill(); }
if (failed) { console.log(`${failed} failed`); process.exit(1); }
