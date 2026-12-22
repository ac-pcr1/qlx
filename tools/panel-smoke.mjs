// Smoke test: the panel must render (not sit on CONNECTING…) on a fresh start with no show, and with the sample show.
// Needs a built engine (cargo build -p studio-lx) and playwright (NODE_PATH). Run: node tools/panel-smoke.mjs
import { spawn } from 'node:child_process';
import { copyFileSync, mkdtempSync } from 'node:fs';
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
    await page.fill('#fxtargets', 'bg-1 bg-2 bg-3');
    await page.press('#fxtargets', 'Enter');
    await page.waitForFunction(() => document.querySelectorAll('svg.fxgraph path.fxline').length === 3, null, { timeout: 8000 });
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
      await page.fill('#fxtargets', 'bg-1 bg-2');
      await page.press('#fxtargets', 'Enter');
      await page.click(`#fxgenerator [data-key="${g}"]`);
      await redrawn();
      await page.waitForTimeout(700);
      const drawn = await page.locator('svg.fxgraph path.fxline').count();
      if (drawn !== 2) throw new Error(`effect editor ${g}: ${drawn} tracks: ${await page.locator('#fxgraphbox').innerText()}`);
      await page.evaluate(() => document.querySelector('.bushead button.danger').click());
    }
    if (process.env.FX_SHOT) await page.screenshot({ path: process.env.FX_SHOT });
    console.log('ok  effect editor');
  } finally { await browser.close(); srv.kill(); }
}
await effectEditor(18184);
