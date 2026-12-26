// Smoke test: the panel must render (not sit on CONNECTING…) on a fresh start with no show, and with the sample show.
// Needs a built engine (cargo build -p studio-lx) and playwright (NODE_PATH). Run: node tools/panel-smoke.mjs
import { spawn } from 'node:child_process';
import { copyFileSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');
const root = resolve(import.meta.dirname, '..');
const bin = join(root, 'target', 'debug', process.platform === 'win32' ? 'studio-lx.exe' : 'studio-lx');

async function check(label, extra, port) {
  const data = mkdtempSync(join(tmpdir(), 'qlx-smoke-'));
  const srv = spawn(bin, [`--data=${data}`, `--port=${port}`, ...extra], { stdio: 'ignore' });
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    const url = `http://127.0.0.1:${port}/`;
    for (let i = 0; i < 40; i++) { try { if ((await fetch(url)).ok) break; } catch {} await new Promise(r => setTimeout(r, 500)); }
    await page.goto(url);
    await page.waitForSelector('#cmdline', { timeout: 15000 }).catch(() => {});
    const text = await page.evaluate(() => document.body.innerText);
    if (errors.length || !/PLAYBACK/.test(text) || /CONNECTING…/.test(text)) {
      throw new Error(`${label}: panel did not render. errors=${JSON.stringify(errors)} text=${JSON.stringify(text.slice(0, 200))}`);
    }
    console.log(`ok  ${label}`);
  } finally { await browser.close(); srv.kill(); }
}
await check('fresh start, no show', [], 18181);
await check('sample show', [`--show=${join(root, 'test/fixtures/sample-show.qlx.json')}`], 18182);

// Phone CONTROL: pick a look, then TAKE must fire it. The handlers are kept across repaints, so they once read a stale NEXT
// and answered "PICK A LOOK FIRST" with the look highlighted.
async function phoneTake(port) {
  const data = mkdtempSync(join(tmpdir(), 'qlx-smoke-'));
  const srv = spawn(bin, [`--data=${data}`, `--port=${port}`, `--show=${join(root, 'test/fixtures/sample-show.qlx.json')}`], { stdio: 'ignore' });
  const browser = await chromium.launch();
  try {
    const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/120 Mobile Safari/537.36' });
    const page = await ctx.newPage();
    const url = `http://127.0.0.1:${port}/`;
    for (let i = 0; i < 40; i++) { try { if ((await fetch(url)).ok) break; } catch {} await new Promise(r => setTimeout(r, 500)); }
    await page.addInitScript(() => sessionStorage.setItem('qlx.phone.tab', 'control'));
    await page.goto(url);
    await page.waitForSelector('.phlooks button[data-shot]:not(.home)', { timeout: 15000 });
    const btn = page.locator('.phlooks button[data-shot]:not(.home)').first();
    const id = await btn.getAttribute('data-shot');
    await btn.click();
    await page.waitForSelector('.phlooks button.nx');
    await page.locator('.phgo .take').click();
    const ok = await page.waitForFunction(i => document.querySelector(`.phlooks button[data-shot="${i}"]`)?.classList.contains('cur'), id, { timeout: 8000 }).then(() => true, () => false);
    if (!ok) throw new Error(`phone TAKE: look ${id} did not go live. toast=${JSON.stringify(await page.evaluate(() => document.body.innerText.slice(-200)))}`);
    console.log('ok  phone pick then TAKE');
  } finally { await browser.close(); srv.kill(); }
}
await phoneTake(18183);

// The graph's marker while an effect runs: its dot has the colour the engine is putting out at that moment.
async function waveforms(page, redrawn) {
  const shot = name => process.env.SHOTS && page.screenshot({ path: join(process.env.SHOTS, `${name}.png`) });
  await page.evaluate(() => window.QLX.send({ op: 'fire', space: 'interview', look: 'day', fade: 0 }));
  for (const [id, lanes] of [['team-wave', ['colour']], ['bg-rainbow', ['hue']], ['win', ['colour', 'intensity']], ['back-pulse', ['intensity']]]) {
    await page.click(`.busitem[data-effect="${id}"]`);
    await redrawn();
    await page.waitForSelector('svg.fxgraph .fxtrack', { timeout: 8000 });
    const drawn = await page.locator('svg.fxgraph .fxtrack').first().locator('path.fxline').evaluateAll(l => l.map(p => p.dataset.param));
    if (drawn.join() !== lanes.join()) throw new Error(`graph ${id}: draws ${drawn}, not ${lanes}`);
    // In sight, inside the page, and no label over another.
    const wrong = await page.evaluate(() => {
      const svg = document.querySelector('svg.fxgraph'), box = svg.getBoundingClientRect(), labels = [...svg.querySelectorAll('text:not(.fxhit)')].map(t => [t.textContent, t.getBoundingClientRect()]);
      if (box.width < 400 || box.height < 100 || box.right > innerWidth + 1) return `drawn at ${Math.round(box.width)} x ${Math.round(box.height)}`;
      for (const [a, p] of labels) for (const [b, q] of labels) if (p !== q && Math.min(p.right, q.right) - Math.max(p.left, q.left) > 1 && Math.min(p.bottom, q.bottom) - Math.max(p.top, q.top) > (p.height + q.height) / 5) return `"${a}" lies over "${b}"`;
      return null;
    });
    if (wrong) throw new Error(`graph ${id}: ${wrong}`);
    if (id !== 'team-wave') { await page.waitForTimeout(300); await shot(`fx-${id}`); continue; }
    await page.evaluate(() => window.QLX.send({ op: 'fx', space: 'interview', fx: 'team-wave', on: true }));
    await page.waitForSelector('svg.fxgraph.live', { timeout: 8000 });
    await page.waitForTimeout(1200); // its fade in
    const seen = new Set();
    for (let i = 0; i < 12; i++) {
      const at = await page.evaluate(async () => {
        const levels = await (await fetch('/api/levels?space=interview')).json();
        const dot = document.querySelector('svg.fxgraph .fxdot.colour');
        const bg1 = Object.entries((await window.QLX.loadDoc()).fixtures).filter(([, F]) => F.space === 'interview').findIndex(([id]) => id === 'bg-1');
        return { live: levels.spaces.interview.c[bg1], dot: dot.getAttribute('fill').match(/\d+/g).map(Number), x: dot.getAttribute('cx') };
      });
      const off = Math.max(...at.dot.map((v, j) => Math.abs(v - parseInt(at.live.slice(1 + 2 * j, 3 + 2 * j), 16))));
      if (off > 30) throw new Error(`graph: the marker shows ${at.dot}, the output is ${at.live}`);
      seen.add(at.x);
      await page.waitForTimeout(450);
    }
    if (seen.size < 10) throw new Error(`graph: the marker stood still (${[...seen]})`);
    await shot('fx-colour-wave-live');
    await page.evaluate(() => window.QLX.send({ op: 'fx', space: 'interview', fx: 'team-wave', on: false }));
  }
  // No targets: drawn all the same, and said to be an example.
  await page.click('[data-template="rainbow-chase"]');
  await redrawn();
  await page.waitForSelector('.fxexample', { timeout: 8000 });
  if (await page.locator('svg.fxgraph .fxtrack').count() !== 4) throw new Error('graph: a chase with no targets is not drawn');
  await shot('fx-no-targets');
  await page.evaluate(() => document.querySelector('.bushead button.danger').click());
}

// A number field takes no key, step or paste that makes a refused number, and no control lies over its neighbour.
async function numberFields(page, redrawn) {
  await page.click('.busitem[data-effect="back-pulse"]');
  await redrawn();
  const spread = page.locator('.busgrid input[type=number][aria-label="SPREAD %"]');
  const is = async (want, what) => { const v = await spread.inputValue(); if (v !== want) throw new Error(`SPREAD ${what}: holds "${v}", not "${want}"`); };
  await is('100', 'as saved');
  await spread.press('End'); await page.keyboard.type('10'); await is('100', '100 then 10');
  await spread.press('ArrowUp'); await is('100', 'stepped past the top');
  await spread.press('ControlOrMeta+a'); await page.keyboard.type('-'); await page.keyboard.type('10'); await is('10', '-10');
  await page.keyboard.type('5'); await is('10', '10 then 5');
  await spread.press('ControlOrMeta+a'); await spread.press('Delete'); await page.waitForTimeout(300);
  if (await page.locator('#fxgraphbox .busmsg.bad').count()) throw new Error('SPREAD emptied: the graph shows an error');
  await page.locator('.busgrid input[aria-label="name"]').click(); await is('10', 'left empty');
  await spread.click(); await page.keyboard.type('25'); await is('25', 'clicked and typed over');
  const speed = page.locator('.busgrid input[type=number][aria-label="SPEED"]');
  await speed.click(); await page.keyboard.type('0.75');
  if (await speed.inputValue() !== '0.75') throw new Error(`SPEED holds ${await speed.inputValue()}`);
  await page.waitForTimeout(400);
  if (await page.locator('.busmsg.bad').count()) throw new Error(`number fields: ${await page.locator('.busmsg.bad').first().innerText()}`);
  for (const width of [1900, 1400, 1180, 1000]) {
    await page.setViewportSize({ width, height: 900 });
    await redrawn();
    const over = await page.evaluate(() => [...document.querySelectorAll('.busgrid .busfield')].flatMap(f => {
      const edge = f.getBoundingClientRect().right + 1;
      return [...f.querySelectorAll('button, input, select')].filter(c => c.getBoundingClientRect().right > edge).map(c => `${f.querySelector('.k')?.textContent}: ${c.textContent || c.ariaLabel}`);
    }));
    if (over.length) throw new Error(`at ${width} px these run out of their field: ${over}`);
    if (width === 1400 && process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, 'fx-number-fields.png'), fullPage: true });
  }
  await page.setViewportSize({ width: 1400, height: 900 });
  await page.evaluate(() => window.QLX.go('groups'));
  await page.locator('dialog[open] button', { hasText: 'DISCARD' }).click({ timeout: 8000 });
  await page.waitForFunction(() => window.QLX.page === 'groups', null, { timeout: 8000 });
  await page.evaluate(() => window.QLX.go('bus'));
  await page.waitForSelector('.busitem[data-effect="team-wave"]', { timeout: 8000 });
}

// EDIT · FX: build a two-colour punch, see it graphed, save it, and find it again after a reload.
async function effectEditor(port) {
  const data = mkdtempSync(join(tmpdir(), 'qlx-smoke-'));
  const show = join(data, 'show.qlx.json');
  copyFileSync(join(root, 'test/fixtures/sample-show.qlx.json'), show);
  const srv = spawn(bin, [`--data=${data}`, `--port=${port}`, `--show=${show}`, '--no-sacn', '--osc=0', '--rosstalk=0', '--closures=0'], { stdio: 'ignore' });
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
    const errors = [];
    // The page redraws on the next frame: wait for it, so typing never lands in a form about to be replaced.
    const redrawn = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    page.on('pageerror', e => errors.push(e.message));
    page.on('console', m => { if (m.type() === 'error') errors.push(m.text()); });
    const url = `http://127.0.0.1:${port}/`;
    for (let i = 0; i < 40; i++) { try { if ((await fetch(url)).ok) break; } catch {} await new Promise(r => setTimeout(r, 500)); }
    await page.goto(url);
    await page.waitForSelector('#cmdline', { timeout: 15000 });
    await page.evaluate(async () => { await window.QLX.setMode('edit'); window.QLX.go('bus'); });
    await page.click('[data-action="new-effect"]');
    await redrawn();
    await page.fill('input[aria-label="name"]', 'Goal Punch');
    await page.click('#fxgenerator [data-key="colour_punch"]');
    await redrawn();
    await page.click('[data-action="add-colour"]');
    await redrawn();
    for (const id of ['bg-1', 'bg-2', 'bg-3']) await page.click(`#fxpicker [data-ch="${id}"]`);
    await page.waitForFunction(() => document.querySelectorAll('svg.fxgraph .fxtrack').length === 3, null, { timeout: 8000 });
    await page.click('[data-action="save-effect"]');
    await page.waitForSelector('.busitem[data-effect="goal-punch"]', { timeout: 8000 });
    await page.reload();
    await page.waitForSelector('#cmdline', { timeout: 15000 });
    await page.evaluate(async () => { await window.QLX.setMode('edit'); window.QLX.go('bus'); });
    await page.click('.busitem[data-effect="goal-punch"]');
    await page.waitForSelector('svg.fxgraph path.fxline', { timeout: 8000 });
    const colours = await page.locator('.fxcolour').count();
    if (errors.length || colours !== 3) throw new Error(`effect editor: colours=${colours} errors=${JSON.stringify(errors)}`);
    // Each colour has a level and can come from a saved palette; a dark pick stays dark.
    const level = page.locator('.fxcolour input[type=number][aria-label="colour 1 level"]');
    await page.locator('.fxcolour input[type=color]').first().evaluate(el => { el.value = '#000000'; el.dispatchEvent(new Event('input', { bubbles: true })); });
    if (await level.inputValue() !== '0') throw new Error(`effect editor: black gave level ${await level.inputValue()}`);
    await page.selectOption('.fxcolour select[aria-label="colour 2 source"]', 'bg-blue');
    await redrawn();
    await page.click('[data-action="save-effect"]');
    await page.waitForFunction(() => document.querySelector('[data-action="save-effect"]')?.disabled, null, { timeout: 8000 });
    const stored = await page.evaluate(async () => (await (await fetch('/api/show')).json()));
    const saved = JSON.stringify((stored.show || stored).effects['goal-punch'].settings.colours);
    if (!saved.includes('"preset":"bg-blue"') || !saved.includes('"intensity":0')) throw new Error(`effect editor saved ${saved}`);
    // One FX list on RUN: nothing called a bus.
    await page.evaluate(async () => { await window.QLX.setMode('run'); window.QLX.go('playback'); });
    await redrawn();
    await page.waitForSelector('.layer-tab[data-layer="fx"]', { timeout: 8000 });
    const tabs = await page.locator('.layer-tab .lt').allInnerTexts();
    if (tabs.some(x => /BUS/i.test(x)) || await page.locator('[data-run^="bus:"]').count()) throw new Error(`RUN still has a bus list: ${tabs}`);
    await page.evaluate(async () => { await window.QLX.setMode('edit'); window.QLX.go('bus'); });
    await page.click('.busitem[data-effect="goal-punch"]');
    await redrawn();
    for (const f of ['number', 'duration', 'exclusive', 'merge']) {
      if (!await page.locator(`.busgrid [aria-label="${f}"]`).count()) throw new Error(`effect editor: no ${f} field`);
    }
    // UNDO (here or on another station) shows in an editor with nothing unsaved.
    const hits = page.locator('input[type=number][aria-label="HITS"]');
    await hits.fill('7');
    await page.click('[data-action="save-effect"]');
    await page.waitForFunction(() => document.querySelector('[data-action="save-effect"]')?.disabled, null, { timeout: 8000 });
    await page.evaluate(() => window.QLX.send({ op: 'undo' }));
    await page.waitForTimeout(1200);
    if (await hits.inputValue() !== '3') throw new Error(`effect editor: after UNDO, HITS still shows ${await hits.inputValue()}`);
    // Every other generator draws a graph on real targets, with nothing refused.
    for (const g of ['pulse', 'chase', 'random', 'fire', 'flicker', 'lightning', 'tv', 'colour_wave']) {
      await page.click('[data-action="new-effect"]');
      await redrawn();
      for (const id of ['bg-1', 'bg-2']) await page.click(`#fxpicker [data-ch="${id}"]`);
      await page.click(`#fxgenerator [data-key="${g}"]`);
      await redrawn();
      await page.waitForTimeout(700);
      const drawn = await page.locator('svg.fxgraph .fxtrack').count();
      if (drawn !== 2) throw new Error(`effect editor ${g}: ${drawn} tracks: ${await page.locator('#fxgraphbox').innerText()}`);
      await page.evaluate(() => document.querySelector('.bushead button.danger').click());
    }
    await numberFields(page, redrawn);
    await waveforms(page, redrawn);
    if (errors.length) throw new Error(`effect editor: ${JSON.stringify(errors)}`);
    console.log('ok  effect editor');
  } finally { await browser.close(); srv.kill(); }
}
await effectEditor(18184);

// EDIT · FX on a rig of 130: the picker, the map and the open waveform fit and line up at every width.
async function bigPicker(port) {
  const data = mkdtempSync(join(tmpdir(), 'qlx-smoke-')), show = join(data, 'show.qlx.json');
  const d = JSON.parse(readFileSync(join(root, 'test/fixtures/sample-show.qlx.json'), 'utf8'));
  Object.assign(d.spaces.interview.universes, { 21: { priority: 150 }, 22: { priority: 150 } });
  for (let i = 0; i < 130; i++) {
    const colour = i < 100;
    d.fixtures[201 + i] = { ...structuredClone(d.fixtures[colour ? 'bg-1' : 'back-l']), label: `L${201 + i}`, universe: colour ? 21 : 22, address: 1 + (i % 100) * 5, map: { x: 4 + (i % 13) * 7.6, y: 8 + Math.floor(i / 13) * 9 } };
  }
  const run = (a, b) => Array.from({ length: b - a + 1 }, (_, i) => String(a + i));
  Object.assign(d.groups, { cyc: { name: 'Cyc', number: 7, members: run(201, 250) }, sides: { name: 'Sides', number: 8, members: run(251, 280) }, set: { name: 'Set', number: 9, members: run(281, 300) } });
  writeFileSync(show, JSON.stringify(d));
  const srv = spawn(bin, [`--data=${data}`, `--port=${port}`, `--show=${show}`, '--no-sacn', '--osc=0', '--rosstalk=0', '--closures=0'], { stdio: 'ignore' });
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    page.on('console', m => { if (m.type() === 'error') errors.push(m.text()); });
    const url = `http://127.0.0.1:${port}/`;
    for (let i = 0; i < 40; i++) { try { if ((await fetch(url)).ok) break; } catch {} await new Promise(r => setTimeout(r, 500)); }
    await page.goto(url);
    await page.waitForSelector('#cmdline', { timeout: 15000 });
    await page.evaluate(async () => { await window.QLX.setMode('edit'); window.QLX.go('bus'); });
    await page.click('[data-action="new-effect"]');
    await page.waitForSelector('#fxpicker', { timeout: 8000 }); // drawn on the next frame; the line is MANUAL's until then
    const type = async line => { await page.fill('#cmdline', line); await page.press('#cmdline', 'Enter'); await page.waitForTimeout(400); };
    await page.waitForFunction(() => window.QLX.check('CH 201').state === 'ok', null, { timeout: 8000 });
    await type('GROUP 7 + GROUP 8 + CH 301 THRU 304');
    await page.waitForSelector('.fxmap[data-rows="80"]', { timeout: 8000 });
    await type('SHOW 230');
    if (await page.locator('#fxopen').innerText() !== 'CH 230') throw new Error(`picker: open is ${await page.locator('#fxopen').innerText()}`);
    // A tap on a row of the map opens that channel.
    const box = await page.locator('.fxmapplot').boundingBox();
    await page.mouse.click(box.x + box.width / 2, box.y + box.height * 10.5 / 80);
    await page.waitForFunction(() => document.querySelector('#fxopen')?.textContent === 'CH 211', null, { timeout: 8000 });
    const shot = async name => { if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, name), fullPage: true }); };
    for (const width of [1920, 1400, 1180, 1000]) {
      await page.setViewportSize({ width, height: 900 });
      for (const layout of ['TYPES', 'GROUPS', 'PLAN']) {
        await type(`VIEW ${layout}`);
        const bad = await page.evaluate(() => {
          const out = [], r = s => document.querySelector(s).getBoundingClientRect(), pick = r('#fxpicker');
          for (const el of document.querySelectorAll('#fxpicker button')) { const b = el.getBoundingClientRect(); if (b.right > pick.right + 1 || b.left < pick.left - 1) out.push(`${el.textContent} runs out of the picker`); }
          const wave = r('svg.fxgraph .fxplot'), map = r('.fxmapplot');
          if (Math.abs(wave.left - map.left) > 4 || Math.abs(wave.right - map.right) > 4) out.push(`waveform ${wave.left}..${wave.right}, map ${map.left}..${map.right}`);
          // Icons, headings and bars do not lie over each other (but on the plan, where the rig decides).
          const seen = [...document.querySelectorAll(pick.width && document.querySelector('.fxplan') ? '#fxpicker > *' : '#fxpicker > *, #fxpicker .fxch, #fxpicker .fxhead')].map(el => [el, el.getBoundingClientRect()]).filter(([, b]) => b.width && b.height);
          for (let i = 0; i < seen.length; i++) for (let j = i + 1; j < seen.length; j++) {
            const [a, A] = seen[i], [b, B] = seen[j];
            if (!a.contains(b) && Math.min(A.right, B.right) - Math.max(A.left, B.left) > 1 && Math.min(A.bottom, B.bottom) - Math.max(A.top, B.top) > 1) out.push(`${a.className} ${a.textContent.slice(0, 20)} lies over ${b.className} ${b.textContent.slice(0, 20)}`);
          }
          // Names are not cut to nothing, and the map shows its picture.
          for (const b of document.querySelectorAll('#fxpicker .fxall b')) if (b.getBoundingClientRect().width < Math.min(40, b.scrollWidth)) out.push(`${b.textContent} has no room`);
          for (const b of document.querySelectorAll('#fxpicker .fxch b')) if (b.scrollWidth > b.clientWidth + 1) out.push(`channel ${b.textContent} is cut`);
          // In each icon: the fixture, its number under it, its place in the spread at the top right.
          for (const el of document.querySelectorAll('#fxpicker .fxch')) {
            const t = el.getBoundingClientRect(), [pic, num, at] = [...el.children].map(x => x.getBoundingClientRect());
            if (num.top < pic.top + pic.height / 2 || num.bottom > t.bottom + 1 || pic.left < t.left || pic.right > t.right || (at.width && (at.top > t.top + 6 || at.right < t.right - 6))) { out.push(`${el.dataset.ch}: number or place out of position`); break; }
          }
          const c = document.querySelector('.fxmapplot canvas'), px = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
          if (new Set(Array.from({ length: c.height }, (_, y) => px.slice(y * c.width * 4, y * c.width * 4 + 3).join())).size < 10) out.push('the map is one colour from top to bottom');
          const lit = [...document.querySelectorAll('#fxpicker .fxch.on .lit')];
          if (lit.length && new Set(lit.map(x => getComputedStyle(x).fill)).size < 2 && lit.length > 20) out.push(`picked icons do not show the effect: ${getComputedStyle(lit[0]).fill}`);
          // Beside the waveform where there is room, under it where there is not.
          const g = r('#fxgraphbox'), beside = g.left >= pick.right;
          if (beside !== innerWidth >= 1500) out.push(`graph ${beside ? 'beside' : 'under'} the picker`);
          if (document.documentElement.scrollWidth > innerWidth + 1) out.push('the page scrolls sideways');
          return out.slice(0, 3);
        });
        if (bad.length) throw new Error(`picker at ${width} px, ${layout}: ${bad}`);
        if (width >= 1400) await shot(`fx-picker-${layout.toLowerCase()}-${width}.png`);
      }
    }
    if (errors.length) throw new Error(`picker: ${JSON.stringify(errors)}`);
    console.log('ok  fx channel picker');
  } finally { await browser.close(); srv.kill(); }
}
await bigPicker(18187);

// Recordings: save a capture, run it, set it up, take a snapshot, and save another from the sACN page.
async function recordings(port) {
  const data = mkdtempSync(join(tmpdir(), 'qlx-smoke-'));
  const show = join(data, 'show.qlx.json');
  copyFileSync(join(root, 'test/fixtures/sample-show.qlx.json'), show);
  const frame = Buffer.alloc(512, 9).toString('base64');
  writeFileSync(join(data, 'show.captures.json'), JSON.stringify({ captures: [{ id: 'c1', name: 'Wipe', mode: 'snapshot', universes: [6], cues: [{ levels: { 6: frame } }] }] }));
  const srv = spawn(bin, [`--data=${data}`, `--port=${port}`, `--show=${show}`, '--osc=0', '--rosstalk=0', '--closures=0'], { stdio: 'ignore' });
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
    const errors = [];
    const redrawn = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    page.on('pageerror', e => errors.push(e.message));
    const url = `http://127.0.0.1:${port}/`;
    for (let i = 0; i < 40; i++) { try { if ((await fetch(url)).ok) break; } catch {} await new Promise(r => setTimeout(r, 500)); }
    const doc = async () => (await (await fetch(url + 'api/show')).json());
    const saved = await (await fetch(url + 'api/capture', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ op: 'save', id: 'c1', name: 'Intro', space: 'interview' }) })).json();
    if (!saved.ok) throw new Error(`recordings: save ${saved.message}`);
    await page.goto(url);
    await page.waitForSelector('#cmdline', { timeout: 15000 });
    await page.evaluate(async () => { await window.QLX.setMode('run'); window.QLX.setSpace('interview'); window.QLX.go('playback'); });
    await page.click('.layer-tab[data-layer="rec"]', { timeout: 8000 });
    const fire = '.board[data-space="interview"] [data-run="rec:interview:rec1"]';
    await page.click(fire);
    await page.waitForSelector(fire + '.on', { timeout: 8000 });
    if (process.env.REC_SHOT) await page.screenshot({ path: process.env.REC_SHOT + '-run.png' });
    await page.click('.board[data-space="interview"] .rec-controls button.kill');
    await page.waitForSelector(fire + ':not(.on)', { timeout: 8000 });
    // SNAPSHOT: what is on stage becomes a look.
    await page.evaluate(() => window.QLX.send({ op: 'fire', space: 'interview', look: 'day', fade: 0 }));
    await page.waitForTimeout(500);
    await page.click('.board[data-space="interview"] [data-action="snapshot"]');
    await page.fill('dialog input', 'Half Time');
    await page.press('dialog input', 'Enter');
    await page.waitForTimeout(800);
    if (!Object.values((await doc()).looks).some(l => l.name === 'Half Time')) throw new Error('recordings: SNAPSHOT made no look');
    // EDIT: change the settings, then a bad OUT is refused.
    await page.evaluate(async () => { await window.QLX.setMode('edit'); window.QLX.go('recordings'); });
    await page.click('[data-recording="rec1"]', { timeout: 8000 });
    await redrawn();
    await page.check('input[aria-label="loop"]');
    await page.fill('input[aria-label="fade in"]', '2');
    await page.click('[data-action="save-recording"]');
    await page.waitForTimeout(800);
    let r = (await doc()).recordings.rec1;
    if (r.loop !== true || r.fadeIn !== 2) throw new Error(`recordings: saved ${JSON.stringify(r)}`);
    await page.fill('input[aria-label="in"]', '5');
    await page.fill('input[aria-label="out"]', '3');
    await page.click('[data-action="save-recording"]');
    await page.waitForSelector('#recmsg.bad', { timeout: 8000 });
    if ((await doc()).recordings.rec1.in === 5) throw new Error('recordings: saved OUT before IN');
    if (process.env.REC_SHOT) await page.screenshot({ path: process.env.REC_SHOT + '-edit.png' });
    // The sACN page saves a capture as a recording.
    await page.goto(url + 'sacn/');
    page.once('dialog', d => d.accept('Outro'));
    await page.click('#reclist [data-save="c1"]', { timeout: 8000 });
    await page.waitForFunction(() => /RECORDED/.test(document.querySelector('#recmsg')?.textContent || ''), null, { timeout: 8000 });
    if (!Object.values((await doc()).recordings).some(x => x.name === 'Outro')) throw new Error('recordings: sACN save made nothing');
    if (errors.length) throw new Error(`recordings: ${JSON.stringify(errors)}`);
    console.log('ok  recordings');
  } finally { await browser.close(); srv.kill(); }
}
await recordings(18185);
