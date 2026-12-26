// Panel tests against a live engine with more than one operator: what a control does when the state ticks twice a
// second, another station edits the show, or the link drops while it is being used. Runs the panel's own scripts in
// Node (tools/minidom.mjs), so it needs no browser: only a built engine (cargo build -p studio-lx, or QLX_BIN).
// Run: node tools/panel-live.mjs [name filter]. Ten ports from PORT (default 18310), loopback only, no sACN.
import { spawn, spawnSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { minidom, install, sleep, press, drag, type, key, fill, pickOption } from './minidom.mjs';

const root = resolve(import.meta.dirname, '..');
const bin = process.env.QLX_BIN || join(root, 'target', 'debug', process.platform === 'win32' ? 'studio-lx.exe' : 'studio-lx');
const sample = join(root, 'test/fixtures/sample-show.qlx.json');
const TESTS = [];
const test = (name, fn, opts = {}) => TESTS.push({ name, fn, opts });
const must = (ok, msg) => { if (!ok) throw new Error(msg); };
const $ = s => document.querySelector(s), $$ = s => document.querySelectorAll(s);
const button = (label, scope = document) => scope.querySelectorAll('button').find(b => !b.hidden && b.innerText.includes(label));
const dialog = () => $$('dialog[open]').at(-1);
const answer = async label => { must(dialog(), `no question to answer ${label}`); await press(button(label, dialog())); await sleep(60); };
const until = async (f, ms = 6000) => { for (const end = Date.now() + ms; Date.now() < end; await sleep(50)) { const v = await f(); if (v) return v; } return null; };

async function run({ name, fn, opts }, port) {
  const data = mkdtempSync(join(tmpdir(), 'qlx-live-')), show = join(data, 'show.qlx.json'), url = `http://127.0.0.1:${port}/`;
  copyFileSync(sample, show);
  if (opts.edit) { const d = JSON.parse(readFileSync(show)); opts.edit(d); writeFileSync(show, JSON.stringify(d)); }
  let srv;
  const net = globalThis.fetch;
  const start = async () => {
    srv = spawn(bin, [`--data=${data}`, `--port=${port}`, '--host=127.0.0.1', `--show=${show}`, '--no-sacn', '--no-https', '--osc=0', '--rosstalk=0', '--closures=0'], { stdio: 'ignore', env: { ...process.env, ...opts.env } });
    for (let i = 0; i < 100; i++) { try { if ((await net(url)).ok) return; } catch { /* starting */ } await sleep(100); }
    throw new Error('the engine did not start');
  };
  const post = async (path, body, headers = {}) => (await net(url + path, { method: 'POST', headers: { 'content-type': 'application/json', ...headers }, body: JSON.stringify(body) })).json();
  const get = async path => (await net(url + path)).json();
  const T = {
    post, get, start, signal: s => srv.kill(s), stop: async () => { srv.kill(); await sleep(300); },
    // Another station.
    cmd: async (...cmds) => { const r = await post('api/command', { cmds, by: 'other', mode: 'edit' }, window.QLX?.setupKey ? { 'x-qlx-setup': window.QLX.setupKey } : {}); must(r.ok, `other station: ${r.message}`); return r; },
    doc: () => get('api/show'), state: async () => (await get('api/look')).state,
    // Open the panel on a page.
    open: async (mode = 'run', id = null, space = 'interview') => {
      if (!window.QLX) {
        const page = readFileSync(join(root, 'public/look/index.html'), 'utf8');
        for (const [, attrs, src] of page.matchAll(/<script([^>]*?)src="([^"?]+)[^"]*"/g)) {
          const file = join(root, 'public', src);
          if (/module/.test(attrs) || /src="[^"]*"[^>]*type="module"/.test(page.slice(page.indexOf(src) - 60, page.indexOf(src) + 60))) await import(file);
          else vm.runInThisContext(readFileSync(file, 'utf8'), { filename: file, importModuleDynamically: vm.constants.USE_MAIN_CONTEXT_DEFAULT_LOADER });
        }
      }
      if (opts.noWait) return;
      must(await until(() => window.QLX.show && $('#page')?.dataset.p), `the panel did not start: ${minidom.errors.map(e => e.stack).slice(0, 3)}`);
      await sleep(150);
      if (mode === 'setup') must((await QLX.unlock('1234')).ok, 'no unlock');
      if (!opts.phone) { QLX.setSpace(space); await QLX.setMode(mode); if (id) await QLX.go(id); }
      await sleep(500);
    },
    // Loses the network without the socket noticing or every request failing.
    net, offline: re => { const was = minidom.fetch; minidom.fetch = (u, o) => (re.test(u) ? Promise.reject(new TypeError('Failed to fetch')) : was(u, o)); return () => { minidom.fetch = was; }; },
    answerWith: (re, status, body) => { const was = minidom.fetch; minidom.fetch = async (u, o) => (re.test(u) ? new Response(body, { status }) : was(u, o)); return () => { minidom.fetch = was; }; },
  };
  try {
    await start();
    install({ url, publicDir: join(root, 'public'), phone: opts.phone, session: opts.session });
    await fn(T);
    must(!minidom.errors.length, `script errors: ${minidom.errors.map(e => e.stack || e).slice(0, 2).join(' | ')}`);
    return null;
  } catch (e) { return process.env.VERBOSE ? e.stack : e.message; }
  finally { srv?.kill('SIGKILL'); rmSync(data, { recursive: true, force: true }); }
}

// ---------- RUN ----------
const board = '.board[data-space="interview"] ';
test('overlay: a second tap takes it out', async T => {
  await T.open();
  await press($(`${board}[data-run="ov:interview:bg-red"]`)); await sleep(900);
  must((await T.state()).spaces.interview.overlays.length === 1, 'it did not go in');
  await press($(`${board}[data-run="ov:interview:bg-red"]`)); await sleep(2000);
  must((await T.state()).spaces.interview.overlays.length === 0, 'still in after the second tap');
});
test('KILL OUTPUT: a press across a state tick lands', async T => {
  await T.open();
  QLX.feedback('X');
  await press($('#pfilter .killout'), 700); await sleep(300);
  must(dialog() || $('#cmdres').innerText !== 'X', 'the press did nothing');
});
test('CLEAR PROGRAMMER chip: a press across a state tick lands', async T => {
  await T.cmd({ op: 'set', space: 'interview', layer: 'programmer', targets: ['fix:fill'], values: { intensity: 40 } });
  await T.open();
  await press($('#stat .px'), 700); await sleep(500);
  must(!(await T.state()).spaces.interview.programmer, 'the press did nothing');
});
test('BLACKOUT: usable after the link drops with its question open', async T => {
  await T.open();
  await press($(`${board}.blackout`)); must(dialog(), 'no question');
  await T.stop(); await T.start(); must(await until(() => QLX.connected), 'no reconnect'); await sleep(700);
  if (!dialog()) { must(!$(`${board}.blackout`).disabled, 'the button is stuck disabled'); await press($(`${board}.blackout`)); }
  await answer('CONFIRM'); await sleep(400);
  must((await T.state()).spaces.interview.blackout, 'BLACKOUT cannot be used');
});
test('OUTPUT panel: opens again after the link drops with it open', async T => {
  await T.open();
  await press($('#sbstate')); await sleep(200); must($('dialog.outputpanel[open]'), 'did not open');
  await T.stop(); await T.start(); must(await until(() => QLX.connected), 'no reconnect'); await sleep(700);
  if (!$('dialog.outputpanel[open]')) await press($('#sbstate'));
  must($('dialog.outputpanel[open]'), 'the OUTPUT panel does not open');
});
test('OUTPUT panel: a failed request does not leave it dead', async T => {
  await T.open('setup', 'settings');
  await press($('#sbstate')); await sleep(300);
  const on = T.offline(/api\/(command|outputs)/);
  await press(button('OFF', $('dialog.outputpanel'))); await sleep(500); on();
  if (dialog() !== $('dialog.outputpanel')) await answer('CANCEL');
  await sleep(2500);
  must(!button('KILL OUTPUT', $('dialog.outputpanel')).disabled, 'KILL OUTPUT stays disabled');
});
test('command line: a typed line survives a reconnect', async T => {
  await T.open();
  fill($('#cmdline'), 'TAKE LOOK NIGHT');
  await T.stop(); await T.start(); must(await until(() => QLX.connected), 'no reconnect'); await sleep(700);
  must($('#cmdline').value === 'TAKE LOOK NIGHT', 'the typed line is gone');
});
test('no link: the state bar does not go on reading LIVE', async T => {
  await T.open();
  const was = $('#sbstate').innerText;
  await T.stop(); await sleep(400);
  must(/NO LINK/.test($('#sbstate').innerText), `the bar said ${was}, and with no link ${$('#sbstate').innerText}`);
  await T.start(); must(await until(() => QLX.connected && $('#sbstate').innerText === was), 'the bar does not come back');
});
test('no link: a button and a typed line say so', async T => {
  await T.open();
  T.offline(/api\/(command|cmd)/);
  QLX.feedback('X');
  await press($(`${board}.safebtn`)); await sleep(200);
  must(/NO LINK/.test($('#cmdres').innerText), 'WORK LIGHTS gave no answer');
  QLX.feedback('X');
  fill($('#cmdline'), 'TAKE LOOK NIGHT'); await key('Enter'); await sleep(300);
  must(/NO LINK/.test($('#cmdres').innerText), 'the typed line gave no answer');
});
test('a feed that goes silent reads NO LINK', async T => {
  await T.open();
  T.signal('SIGSTOP'); await sleep(7000);
  const shown = QLX.connected;
  T.signal('SIGCONT');
  must(!shown, 'the engine is frozen and the panel still reads as linked');
  must(await until(() => QLX.connected), 'does not link again');
});
// A socket or a request that is never answered (the PC slept, Wi-Fi dropped): no error and no close ever arrives.
const never = (u, o) => new Promise((_, no) => o?.signal?.addEventListener('abort', () => no(new DOMException('aborted', 'AbortError'))));
test('left running: a connection attempt that is never answered is given up and tried again', async T => {
  await T.open();
  const Real = globalThis.WebSocket;
  let dials = 0;
  globalThis.WebSocket = class { constructor() { dials++; this.readyState = 0; } send() {} close() { this.readyState = 3; } };
  await T.stop(); await T.start(); await sleep(3000);
  must(dials > 0, 'the panel did not dial');
  globalThis.WebSocket = Real;
  must(await until(() => QLX.connected, 15000), 'the engine is back and the panel still waits on the dead attempt: NO LINK until a reload');
});
test('left running: a command that gets no answer ends, and the line behind it is not sent late', async T => {
  await T.open();
  if (QLX.waitMs) QLX.waitMs.short = 1500;
  const was = minidom.fetch;
  let sent = 0;
  minidom.fetch = (u, o) => (/api\/cmd/.test(u) && !sent++ ? never(u, o) : was(u, o));
  fill($('#cmdline'), 'TAKE LOOK NIGHT'); await key('Enter');
  fill($('#cmdline'), 'TAKE LOOK DAY'); await key('Enter');
  must(await until(() => /NO ANSWER/.test($('#cmdres').innerText), 5000), `the command line waits for ever: ${$('#cmdres').innerText}`);
  await sleep(800); minidom.fetch = was;
  must(sent === 1, `${sent - 1} queued line(s) went out after the stall`);
  fill($('#cmdline'), 'TAKE LOOK NIGHT'); await key('Enter');
  must(await until(async () => (await T.state()).spaces.interview.look === 'night'), 'a new line does not go out');
});
test('left running: a reload of the show that gets no answer is asked again', async T => {
  await T.open();
  if (QLX.waitMs) QLX.waitMs.short = 1500;
  const was = minidom.fetch;
  let asked = 0;
  minidom.fetch = (u, o) => (/api\/look/.test(u) && !asked++ ? never(u, o) : was(u, o));
  // The show changes while the panel is off the engine, so only its own reload can bring it.
  await T.stop(); await T.start();
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' });
  must(await until(() => QLX.show.looks.night.name === 'Late', 8000), 'the screen keeps the old show');
  minidom.fetch = was;
});
test('a load that fails on reconnect recovers', async T => {
  await T.open();
  const ok = T.answerWith(/api\/look/, 502, 'bad gateway');
  await T.stop(); await T.start(); await sleep(2500);
  ok(); await sleep(3000);
  must($('#sbstate'), 'the panel stays on the error');
});
test('phone: CONTROL stays live after the space list is dismissed', async T => {
  await T.open(); must(await until(() => $('#phspace')), 'no space list');
  $('#phspace').focus();
  await T.cmd({ op: 'panic', space: $('#phspace').value, on: true }); await sleep(900);
  must(/OFF/.test($('.phgo .safe').innerText), 'WORK LIGHTS still reads as off');
}, { phone: true, session: { 'qlx.phone.tab': 'control' } });
test('a removed space is not left as the home space', async T => {
  await T.open('run', null, 'spare');
  await T.post('api/setup/unlock', { pin: '1234' }).then(r => T.post('api/command', { cmds: [{ op: 'config', section: 'spaces', key: 'spare', value: null }], mode: 'setup' }, { 'x-qlx-setup': r.key }));
  await sleep(900);
  must(QLX.show.spaces.some(s => s.id === QLX.space), `commands still go to ${QLX.space}`);
}, { edit: d => { d.spaces.spare = { name: 'Spare', universes: { 9: {} } }; } });

test('WORK LIGHTS: a board can release SAFE in a space with no work lights set', async T => {
  await T.open();
  must(!$(`${board}.safebtn`), 'the space has work lights');
  await T.cmd({ op: 'panic', space: 'interview', on: true }); await sleep(900);
  must($(`${board}.safebtn`), 'SAFE is on and the board has no button for it');
  await press($(`${board}.safebtn`)); await sleep(500);
  must(!(await T.state()).spaces.interview.safe, 'still on');
}, { edit: d => { delete d.spaces.interview.safe; } });
test('HELP opens again after a mode change', async T => {
  await T.open();
  QLX.help(); must($('dialog#help[open]'), 'did not open'); await press(button('CLOSE', $('#help'))); await sleep(50);
  await QLX.setMode('edit'); await sleep(300);
  QLX.help(); must($('dialog#help[open]'), 'does not open again');
});
test('the show chip follows a renamed show', async T => {
  await T.open('setup', 'settings');
  await T.cmd({ op: 'config', section: 'show', key: 'name', value: 'Other show' }); await sleep(900);
  must(/OTHER SHOW/.test($('#showchip').innerText), `the chip still reads ${$('#showchip').innerText}`);
});

// ---------- EDIT ----------
test('talent: FIND keeps the keys', async T => {
  await T.open('edit', 'talent');
  $('.talfind input').focus(); await type('mike', 170); await sleep(100);
  must($('.talfind input').value === 'mike' && !$('#cmdline').value, `FIND holds "${$('.talfind input').value}", the command line "${$('#cmdline').value}"`);
  must($$('.talrow').length === 1, 'FIND does not narrow the list');
});
test('talent: FIND matches names, not the open person', async T => {
  await T.open('edit', 'talent');
  await press(button('JANE', $('#tallist'))); fill($('.talfind input'), 'jane'); await sleep(200);
  must($$('.talrow').length === 1, `jane finds ${$$('.talrow').map(r => r.innerText).join(' | ')}`);
});
test('talent: a trim drag is kept', async T => {
  await T.open('edit', 'talent');
  await press(button('MIKE', $('#tallist')));
  await drag($('input[aria-label="fill trim"]'), [2, 5, 8, 11, 14, 17, 20, 23]); await sleep(900);
  const saved = (await T.doc()).talent.mike.trims.fill;
  must(saved === 23 && Number($('input[aria-label="fill trim"]').value) === 23, `dragged to 23, saved ${saved}, shows ${$('input[aria-label="fill trim"]').value}`);
});
test('talent: + NEW TALENT lands across a tick and never replaces a person', async T => {
  await T.open('edit', 'talent');
  await press($('.talnew'), 700); must(dialog(), 'the press did nothing');
  fill($('dialog[open] input'), 'Mike'); await key('Enter'); await sleep(700);
  const t = (await T.doc()).talent;
  must(t.mike.name === 'Mike Chen', 'Mike Chen was replaced');
  must(Object.values(t).some(p => p.name === 'Mike'), 'Mike was not added');
});
test('talent: levels show', async T => {
  await T.cmd({ op: 'fire', space: 'interview', look: 'day', fade: 0 });
  await T.open('edit', 'talent'); await sleep(1500);
  must(/\d+ → \d+/.test($('.taldeltarow .vals').innerText), `KEY reads "${$('.taldeltarow .vals').innerText}"`);
});
test('recordings: SAVE from the leave question saves and leaves', async T => {
  await T.open('edit', 'recordings');
  await press($('[data-recording="r1"]')); await sleep(100);
  fill($('#recpage input[aria-label="name"]'), 'Renamed');
  QLX.go('groups'); await sleep(50); await answer('SAVE'); await sleep(900);
  must((await T.doc()).recordings.r1.name === 'Renamed', 'not saved');
  must(QLX.page === 'groups', `saved, then stayed with "${$('#cmdres').innerText}"`);
}, { edit: d => { d.recordings = { r1: { name: 'Clip', space: 'interview', number: 1 } }; } });
test('effect editor: another space asks about unsaved edits', async T => {
  await T.open('edit', 'bus');
  await press($('.busitem[data-effect="bg-wipe"]')); await sleep(200);
  fill($('.busgrid input[aria-label="name"]'), 'Half done');
  pickOption($('#cmdspace'), 'flash1'); await sleep(400);
  must(dialog(), 'the edit was dropped without a question');
  await answer('KEEP'); await sleep(300);
  must($('.busgrid input[aria-label="name"]')?.value === 'Half done' && $('#cmdspace').value === 'interview', 'KEEP EDITING did not keep it');
  pickOption($('#cmdspace'), 'flash1'); await sleep(200); await answer('DISCARD'); await sleep(500);
  must(QLX.space === 'flash1', 'DISCARD did not go on');
});
test('effect graph: the marker stands where the live output is, for a wave and for one that never repeats', async T => {
  await T.open('edit', 'bus');
  await T.cmd({ op: 'fire', space: 'interview', look: 'day', fade: 0 });
  const bg1 = Object.entries((await T.doc()).fixtures).filter(([, F]) => F.space === 'interview').findIndex(([id]) => id === 'bg-1');
  for (const id of ['team-wave', 'hues']) {
    await press($(`.busitem[data-effect="${id}"]`));
    await T.cmd({ op: 'fx', space: 'interview', fx: id, on: true });
    must(await until(() => $('svg.fxgraph')?.classList.contains('live')), `${id}: the graph does not follow the running effect`);
    await sleep(1500);
    const seen = new Set();
    let far = 0;
    for (let i = 0; i < 12; i++) {
      const live = (await T.get('api/levels?space=interview')).spaces.interview.c[bg1];
      const dot = $('svg.fxgraph .fxdot.colour'), rgb = dot.getAttribute('fill').match(/\d+/g).map(Number);
      if (Math.max(...rgb.map((v, j) => Math.abs(v - parseInt(live.slice(1 + 2 * j, 3 + 2 * j), 16)))) > 30) { far++; T.note = `${rgb} for ${live}`; }
      seen.add(dot.getAttribute('cx'));
      await sleep(330);
    }
    // One reading may straddle a scene's cut.
    must(far <= (id === 'hues' ? 2 : 0), `${id}: the marker was not on the output ${far} times of 12 (${T.note})`);
    must(seen.size > 9, `${id}: the marker stood still`);
    await T.cmd({ op: 'fx', space: 'interview', fx: id, on: false });
  }
}, { edit: d => { d.effects.hues = { name: 'Hues', space: 'interview', generator: 'tv', targets: ['bg'], settings: { scene: 0.8, colour: 90, amount: 20 } }; } });
test('command line: a colour wave takes SHAPE by the names an intensity wave uses', async T => {
  await T.open('edit', 'bus');
  for (const [word, kept] of [['RAMP', 'ramp'], ['TRIANGLE', 'linear'], ['SQUARE', 'step'], ['SINE', 'smooth']]) {
    const r = await QLX.line(`FX team-wave SHAPE ${word}`); must(r?.ok !== false, `${word}: ${r?.message}`);
    must((await T.doc()).effects['team-wave'].settings.shape === kept, `${word}: saved ${(await T.doc()).effects['team-wave'].settings.shape}`);
  }
});
test('effect graph: every template draws with no targets, and says it puts out nothing', async T => {
  await T.open('edit', 'bus');
  const ids = await until(() => { const l = $$('#fxtemplates [data-template]').map(b => b.dataset.template); return l.length > 5 && l; });
  for (const id of ids) {
    await press($(`[data-template="${id}"]`));
    must(await until(() => $$('svg.fxgraph .fxtrack').length === 4), `${id}: not drawn`);
    must($('.fxexample')?.innerText.includes('PUTS OUT NOTHING'), `${id}: not marked as an example`);
    await press($('.bushead button.danger')); await sleep(60);
  }
});
// 130 channels on the interview space: 201 to 300 colour (groups CYC 201-250 and SIDES 251-260), 301 to 330 white.
const bigRig = d => {
  Object.assign(d.spaces.interview.universes, { 21: { priority: 150 }, 22: { priority: 150 } });
  const add = (id, like, u, a, x) => { d.fixtures[id] = { ...structuredClone(d.fixtures[like]), label: `L${id}`, universe: u, address: a, map: { x, y: id % 7 * 12 + 10 } }; };
  for (let i = 0; i < 100; i++) add(String(201 + i), 'bg-1', 21, 1 + i * 5, 99 - i * 0.9);
  for (let i = 0; i < 30; i++) add(String(301 + i), 'back-l', 22, 1 + i * 5, 5 + i * 3);
  const run = (a, b) => Array.from({ length: b - a + 1 }, (_, i) => String(a + i));
  Object.assign(d.groups, { cyc: { name: 'Cyc', number: 7, members: run(201, 250) }, sides: { name: 'Sides', number: 8, members: run(251, 260) } });
  d.effects.old = { name: 'Old', space: 'interview', generator: 'colour_wave', period: 4, targets: ['201', '301', '202', '203'], settings: { colours: [{ hue: 0, sat: 100 }, { hue: 240, sat: 100 }] } };
};
const ch = id => $(`#fxpicker [data-ch="${id}"]`);
const picked = () => $$('#fxpicker .fxch.on').map(e => e.dataset.ch);
const badge = id => ch(id)?.querySelector('i').textContent;
const newEffect = async () => { await press($('[data-action="new-effect"]')); await sleep(300); };
test('channel picker: icons by type, only what can do the effect, a tap in and a tap out', async T => {
  await T.open('edit', 'bus');
  await newEffect();
  must(ch('bg-1') && !ch('back-l'), 'a colour effect should offer colour fixtures only');
  must($('.fxcannot').innerText.includes('NO COLOUR'), 'what is left out is not named');
  must(!$('#fxtargets'), 'the target field is still there');
  await press(ch('bg-2')); await press(ch('bg-1'));
  must(await until(() => badge('bg-1') === '2' && badge('bg-2') === '1'), 'the order is not on the icons');
  must($$('svg.fxgraph .fxtrack').length === 2 && !$('.fxmap'), 'two channels should be two waveforms');
  must(await until(() => /^rgb/.test(ch('bg-1').querySelector('.lit').getAttribute('fill') || '')), 'the icon does not show its colour');
  await press(ch('bg-2')); must(picked().join() === 'bg-1', `a second tap left ${picked()}`);
  await press($('[data-action="undo-pick"]')); must(picked().length === 2, 'UNDO PICK did not put it back');
  await press($('#fxgenerator [data-key="pulse"]')); await sleep(200);
  must(ch('back-l') && picked().length === 2, 'a level effect should offer the white ones too and keep the picks');
  await press($('[data-action="save-effect"]')); await sleep(400);
  const E = Object.values((await T.doc()).effects).find(e => e.name === 'New effect');
  must(E.targets.join() === 'bg-2,bg-1' && E.gaps === false, `saved ${JSON.stringify(E)}`);
});
test('channel picker: a hundred channels, each in the map, one open as a waveform', async T => {
  await T.open('edit', 'bus');
  await newEffect();
  must(ch('201') && ch('300'), 'a hundred icons should all show');
  await press($('#fxpicker .fxtype .fxall')); // the whole type
  const map = await until(() => $('.fxmap')); must(map, 'no map');
  must(map.dataset.rows === '103', `${map.dataset.rows} rows for 103 channels`);
  must($$('svg.fxgraph .fxtrack').length === 1, 'more than the open channel is drawn as a waveform');
  must($('.fxmaplabels').innerText.includes('CYC'), `the map does not name its groups: ${$('.fxmaplabels').innerText}`);
  const was = $('#fxopen').innerText;
  await press($('[data-action="open-next"]'));
  must(await until(() => $('#fxopen').innerText !== was), 'the next channel did not open');
  must((await QLX.line('SHOW 250')).ok, 'SHOW 250 refused');
  must(await until(() => $('#fxopen').innerText === 'CH 250' && $('svg.fxgraph .fxtrack').dataset.fixture === '250'), 'SHOW did not open 250');
  // Groups go in by name, and come apart when one channel is taken out.
  await press($('[data-action="clear-picks"]')); await press($('#fxpicker [data-key="groups"]'));
  await press($('#fxpicker [data-all="G:sides"]')); await sleep(50);
  must(!$('#fxpicker [data-group="backs"]') && $('.fxcannot').innerText.includes('BACKS'), 'a group that cannot do the effect is offered');
  must($('.fxpicked').innerText.includes('GROUP 8 SIDES'), `the readout says ${$('.fxpicked').innerText}`);
  if (!ch('255')) await press($('#fxpicker [data-fold="G:sides"]'));
  must(await until(() => badge('260') === '10'), 'group members are not numbered');
  await press(ch('255'));
  must($('.fxpicked').innerText.includes('CH 251 THRU 254 + CH 256 THRU 260'), `after one is out: ${$('.fxpicked').innerText}`);
  // THRU: two taps, everything between.
  await press($('[data-action="clear-picks"]')); await press($('#fxpicker [data-key="thru"]'));
  await press(ch('252')); must($('.fxpicked').innerText.includes('THRU …'), 'THRU does not ask for the second channel');
  await press(ch('258')); must(picked().join() === '252,253,254,255,256,257,258', `THRU picked ${picked()}`);
  await press($('#fxpicker [data-key="plan"]')); await sleep(50);
  must($$('.fxplan .fxch').length === 130, `${$$('.fxplan .fxch').length} on the plan`);
}, { edit: bigRig });
test('channel picker: an effect saved before keeps its gaps until they are closed', async T => {
  await T.open('edit', 'bus');
  await press($('.busitem[data-effect="old"]')); await sleep(400);
  must($('.fxskip').innerText.includes('1 SKIPPED') && $('.fxskip').innerText.includes('GAP'), 'the skipped channel is not named');
  must($('[data-action="save-effect"]').disabled, 'opening it changed it');
  await press($('[data-action="close-gaps"]')); await sleep(300);
  must(!$('[data-action="close-gaps"]') && $('.fxskip'), 'CLOSE GAPS is still offered');
  await press($('[data-action="take-out-skipped"]')); await sleep(300);
  must(!$('.fxskip'), 'still skipped after TAKE OUT');
  await press($('[data-action="save-effect"]')); await sleep(400);
  const E = (await T.doc()).effects.old;
  must(E.targets.join() === '201,202,203' && E.gaps === false, `saved ${JSON.stringify(E)}`);
}, { edit: bigRig });
test('channel picker: the command line picks for the open effect and leaves MANUAL alone', async T => {
  await T.open('edit', 'bus');
  await newEffect();
  must(await until(() => QLX.check('CH 201').state === 'ok'), 'the line check is not ready');
  const says = async (line, want) => { const r = await QLX.line(line); await sleep(30); const got = $('.fxpicked b').innerText; must(r?.ok && got === want, `${line}: ${r?.message}, ${got}`); };
  must(QLX.check('CH 201 THRU 224').echo.startsWith('EFFECT CHANNELS'), 'the check does not say where it goes');
  await says('CH 201 THRU 224', '24 CHANNELS');
  await says('+ GROUP 8 - CH 255', '33 CHANNELS');
  await says('- 201 THRU 210', '23 CHANNELS');
  await says('+ CH 301', '24 CHANNELS'); must($('.fxskip'), 'a white one is not marked as skipped');
  await says('- SKIPPED', '23 CHANNELS');
  await says('UNDO PICK', '24 CHANNELS');
  await says('CLEAR CHANNELS', 'NONE PICKED · NO OUTPUT');
  await says('TYPE RGBW', '103 CHANNELS');
  await says('CH 260 + CH 205 + CH 230', '3 CHANNELS');
  must((await QLX.line('VIEW PLAN')).ok && (await QLX.line('SORT STAGE')).ok, 'VIEW PLAN or SORT STAGE refused');
  must(await until(() => badge('260') === '1' && badge('230') === '2' && badge('205') === '3'), 'SORT STAGE is not left to right');
  must(QLX.check('SHOW 299').state === 'error' && QLX.check('TYPE NOPE').state === 'error', 'a wrong line is not refused');
  must(!QLX.bar?.targets?.length, `the selection on the line changed: ${QLX.bar?.targets}`);
  await press($('[data-action="save-effect"]')); await sleep(400);
  must(Object.values((await T.doc()).effects).some(e => e.sort === 'stage' && e.targets.join() === '260,205,230'), 'not saved with its sort');
  // With a level it is MANUAL's, and off this page a selection is the line's own again.
  must((await QLX.line('CH 201 @ 50')).ok !== false && $('.fxpicked b').innerText === '3 CHANNELS', 'a level line changed the effect');
  await QLX.go('groups'); await sleep(200);
  await QLX.line('CH 202'); must(QLX.bar.targets.join().includes('202'), 'the line does not select away from the FX page');
  await QLX.go('bus'); await sleep(300); await newEffect();
  must($('.fxpicked b').innerText === '1 CHANNEL', 'a new effect does not start on what is selected');
}, { edit: bigRig });
test('channel picker: a pick is asked about before it is dropped, one put back is not', async T => {
  await T.open('edit', 'bus');
  await press($('.busitem[data-effect="team-wave"]')); await sleep(300);
  await press(ch('bg-2')); must(!$('[data-action="save-effect"]').disabled, 'a pick cannot be saved');
  await press($('.busitem[data-effect="bg-wipe"]')); await sleep(150);
  must(dialog(), 'a pick was dropped without a question'); await answer('KEEP'); await sleep(200);
  await press($('[data-action="undo-pick"]')); await sleep(100);
  must($('[data-action="save-effect"]').disabled, 'put back, it still reads as changed');
  await press($('.busitem[data-effect="bg-wipe"]')); await sleep(300);
  must(!dialog() && $('#bushead').innerText.includes('BG WIPE'), `asked, or did not go on: ${$('#bushead').innerText}`);
});
test('channel picker: a line typed on the bar and sent with Enter picks too', async T => {
  await T.open('edit', 'bus');
  await newEffect();
  must(await until(() => QLX.check('CH 201').state === 'ok'), 'the line check is not ready');
  fill($('#cmdline'), 'GROUP 7 + GROUP 8 + CH 301 THRU 304'); await key('Enter', $('#cmdline'));
  must(await until(() => $('.fxmap')?.dataset.rows === '60'), `picked ${$('.fxpicked').innerText}, map ${$('.fxmap')?.dataset.rows}, result ${$('#cmdres').innerText}`);
}, { edit: bigRig });
test('effect editor: a number field never holds or sends one the engine refuses', async T => {
  await T.open('edit', 'bus');
  must(await until(() => $('.busitem[data-effect="back-pulse"]')), 'no effect list');
  const sent = [], was = QLX.call;
  QLX.call = (m, p, b) => { if (p === '/api/fx/preview') sent.push(structuredClone(b.effect)); return was(m, p, b); };
  const { limits } = await T.get('api/fx/templates');
  const start = async id => { await press($(`.busitem[data-effect="${id}"]`)); await sleep(300); };
  const input = label => $(`.busgrid input[type=number][aria-label="${label}"]`);
  const leave = () => $('.busgrid input[aria-label="name"]').focus();
  const typed = async (label, text) => { const b = input(label); b.focus(); b.value = ''; b.dispatchEvent(new Event('input')); await type(text, 5); return b; };
  // SPREAD 100 with 10 typed on its end (what AC's screen showed as 0..100 refused).
  await start('back-pulse');
  let box = input('SPREAD %');
  must(box.value === '100', `SPREAD starts at ${box.value}`);
  box.focus(); await type('10', 5);
  must(box.value === '100' && $$('.fxlimit').some(n => n.innerText === '0 TO 100'), `SPREAD holds ${box.value}`);
  box = await typed('SPREAD %', '10'); must(box.value === '10', `typed 10, holds ${box.value}`);
  await type('5', 5); must(box.value === '10', `10 then 5 holds ${box.value}`);
  // Emptied and left: the last good one is back.
  box.value = ''; box.dispatchEvent(new Event('input')); await sleep(250); leave();
  must(box.value === '10', `left empty, SPREAD holds "${box.value}"`);
  // On the way to a good number: held back, then taken; left short, put back.
  box = await typed('SPEED', '0'); await sleep(250); must(box.value === '0', 'a leading 0 was refused');
  await type('.5', 5); must(box.value === '0.5', `SPEED holds ${box.value}`);
  box = await typed('SPEED', '0'); leave(); must(box.value === '0.5', `SPEED left at 0 holds ${box.value}`);
  for (const [label, text, want] of [['priority', '1001', '100'], ['in', '9999', '999'], ['duration', '864001', '86400'], ['number', '0', '']]) {
    box = await typed(label, text); leave(); must(box.value === want, `${label} ${text} holds "${box.value}", not "${want}"`);
  }
  // White temperature starts at 1000: 3 and 32 are not sent.
  const param = $('.busgrid select[aria-label="parameter"]');
  param.dispatchEvent(new minidom.Ev('pointerdown', { bubbles: true })); pickOption(param, 'cct'); await sleep(300);
  box = await typed('LOW', '3200'); must(box.value === '3200', `LOW holds ${box.value}`);
  await press($('.busitem[data-effect="team-punch"]'));
  must(await until(() => dialog(), 2000), 'left with an unsaved edit and no question');
  await answer('DISCARD'); must(await until(() => input('GAP s'), 3000), `no punch fields: ${$('.bushead')?.innerText}`);
  // The four times of a punch may each be 0, but not all.
  for (const label of ['ATTACK s', 'HOLD s', 'DECAY s']) { box = await typed(label, '0'); leave(); must(box.value === '0', `${label} holds ${box.value}`); }
  box = await typed('GAP s', '0'); leave(); must(box.value === '0.15', `all four at 0: GAP holds ${box.value}`);
  $('.busgrid input[aria-label="GAP s slider"]').value = '0'; $('.busgrid input[aria-label="GAP s slider"]').dispatchEvent(new Event('input'));
  must(input('GAP s').value === '0.15', 'the slider took all four to 0');
  box = await typed('HITS', '1.5'); leave(); must(Number.isInteger(Number(box.value)), `HITS holds ${box.value}`);
  await sleep(400);
  for (const e of sent) {
    const r = await T.post('api/fx/preview', { effect: e }); must(r.ok, `sent ${JSON.stringify(e)}: ${r.message}`);
  }
  must(sent.length > 5 && limits.common.spread.max === 100, `${sent.length} drafts sent`);
  must(!$('.busmsg.bad'), `an error shows: ${$('.busmsg.bad')?.innerText}`);
});
test('effect editor: browsing templates, effects and types asks nothing', async T => {
  await T.open('edit', 'bus'); must(await until(() => $$('[data-template]').length > 1), 'no templates');
  const tpl = n => $$('[data-template]')[n], head = () => $('#bushead').innerText, saveOff = () => $('[data-action="save-effect"]').disabled;
  const go = async (el, what) => { await press(el()); await sleep(250); must(!dialog(), `${what}: asked "${dialog()?.innerText}"`); };
  await go(() => tpl(0), 'first template');
  must(head().includes('UNSAVED') && !saveOff(), `a template copy cannot be saved: "${head()}"`);
  await go(() => tpl(1), 'template after template');
  await go(() => $('.busitem[data-effect="bg-wipe"]'), 'saved effect after a template');
  await go(() => $('[data-action="new-effect"]'), 'new after a saved effect');
  await go(() => button('PULSE', $('#fxgenerator')), 'another type on a new effect');
  await go(() => button('CHASE', $('#fxgenerator')), 'a third type on a new effect');
  must(!saveOff(), 'the new effect cannot be saved');
  await go(() => tpl(2), 'template after changing type on a new effect');
  await go(() => $('.busitem[data-effect="bg-wipe"]'), 'back to the saved effect');
  fill($('.busgrid input[aria-label="name"]'), 'Changed'); fill($('.busgrid input[aria-label="name"]'), 'BG wipe');
  const stored = (await T.doc()).effects['bg-wipe'].name; fill($('.busgrid input[aria-label="name"]'), stored);
  await go(() => tpl(0), 'a name typed back to what it was');
});
test('effect editor: trying types on a saved effect and going back asks nothing', async T => {
  await T.open('edit', 'bus'); must(await until(() => $$('[data-template]').length > 1), 'no templates');
  await press($('.busitem[data-effect="bg-wipe"]')); await sleep(250);
  const stored = (await T.doc()).effects['bg-wipe'].generator, type = key => $(`#fxgenerator [data-key="${key}"]`);
  await press(type(stored === 'fire' ? 'tv' : 'fire')); await sleep(150);
  await press(type(stored)); await sleep(150);
  must($('[data-action="save-effect"]').disabled, 'back on its own type, it still reads as changed');
  await press($$('[data-template]')[0]); await sleep(200);
  must(!dialog(), `asked "${dialog()?.innerText}"`);
});
test('effect editor: a real change still asks', async T => {
  await T.open('edit', 'bus'); must(await until(() => $$('[data-template]').length > 1), 'no templates');
  await press($$('[data-template]')[0]); await sleep(250);
  fill($('.busgrid input[aria-label="name"]'), 'Mine'); await press($$('[data-template]')[1]); await sleep(150);
  must(document.querySelectorAll('dialog[open]').length === 1, `a renamed template copy: ${document.querySelectorAll('dialog[open]').length} questions, want one`); await answer('DISCARD'); await sleep(300);
  must(!$('#bushead').innerText.includes('MINE'), 'DISCARD did not go on to the template picked');
  await press($('.busitem[data-effect="bg-wipe"]')); await sleep(250);
  await press(button('PULSE', $('#fxgenerator')) || button('CHASE', $('#fxgenerator'))); await sleep(150);
  await press($$('[data-template]')[0]); await sleep(150);
  must(dialog(), 'a type change to a saved effect was dropped without a question'); await answer('KEEP'); await sleep(200);
});
test('setup pages: looking around asks nothing', async T => {
  await T.open('setup', 'show');
  const seen = [];
  for (const id of ['show', 'config', 'triggers', 'tsl', 'patch', 'kiosks', 'decks']) {
    await QLX.go(id); await sleep(900);
    must(!dialog(), `arriving on ${id}: "${dialog()?.innerText}"`);
    must(!QLX.unsaved().length, `${id} reads as changed before anything is touched: ${QLX.unsaved().map(g => g.label)}`);
    const fields = [...$('#page').querySelectorAll('input, select, textarea')].filter(f => !f.disabled && f.type !== 'hidden' && f.type !== 'file');
    for (const f of fields.slice(0, 12)) { if (!f.isConnected) continue; f.focus(); f.blur?.(); document._active?.blur(); await sleep(20); must(!dialog(), `${id}: clicking off an untouched field asked "${dialog()?.innerText}"`); }
    seen.push(`${id}:${fields.length}`);
  }
  if (process.env.VERBOSE) console.log(seen.join(' '));
});
test('recordings: a tick put back asks nothing', async T => {
  await T.open('edit', 'recordings');
  await press($('[data-recording="r1"]')); await sleep(150);
  const loop = () => $('#recpage input[aria-label="loop"]');
  await press(loop()); await press(loop()); await sleep(100);
  must($('[data-action="save-recording"]').disabled, 'SAVE is on with nothing changed');
  await press($('[data-recording="r2"]')); await sleep(200);
  must(!dialog(), `asked "${dialog()?.innerText}"`);
}, { edit: d => { d.recordings = { r1: { name: 'Clip', space: 'interview', number: 1 }, r2: { name: 'Two', space: 'interview', number: 2 } }; } });
for (const [page, pickIt] of [['bus', '.busitem[data-effect="bg-wipe"]'], ['recordings', '[data-recording="r1"]']]) test(`${page} editor: typing goes on through another station's edit`, async T => {
  await T.open('edit', page);
  await press($(pickIt)); await sleep(200);
  const name = () => $('.busgrid input[aria-label="name"]');
  name().focus(); name().value = ''; await type('Slow ');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  await type('burn');
  must(name()?.value === 'Slow burn' && !$('#cmdline').value, `NAME holds "${name()?.value}", the command line "${$('#cmdline').value}"`);
}, { edit: d => { d.recordings = { r1: { name: 'Clip', space: 'interview', number: 1 } }; } });
test("a half-typed field survives another station's edit", async T => {
  await T.open('edit', 'palettes');
  await press(button('HOME PALETTE', $('#palacts'))); must(await until(() => $('#phome input')), 'no home palette');
  $('#phome input').focus(); $('#phome input').value = ''; await type('54');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  await type('00');
  must($('#phome input').value === '5400', `the field holds "${$('#phome input').value}", the command line "${$('#cmdline').value}"`);
  await key('Enter'); await sleep(900);
  must(JSON.stringify((await T.doc()).presets['home-white']).includes('5400'), 'not saved');
});
test("FIND text survives another station's edit", async T => {
  await T.open('edit', 'groups');
  $('#gq').focus(); await type('ke');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  await type('y');
  must($('#gq').value === 'key', `FIND holds "${$('#gq').value}", the command line "${$('#cmdline').value}"`);
});
test('DELETE: a renumber while the question is open deletes nothing else', async T => {
  await T.open('edit', 'library'); await sleep(300);
  const { looks } = (await T.get('api/look')).show;
  const row = $$('#liblist tr').find(r => r.innerText.includes('NIGHT'));
  await press(row.querySelector('button.more')); await press(button('DELETE', $('.rowmenu'))); must(dialog(), 'no question');
  await T.cmd({ op: 'move', kind: 'look', id: 'night', number: 77 });
  await T.cmd({ op: 'move', kind: 'look', id: 'day', number: looks.night.number }); await sleep(700);
  await answer('DELETE'); await sleep(700);
  const left = (await T.doc()).looks;
  must(left.day, 'DELETE NIGHT deleted DAY'); must(!left.night, 'NIGHT is still there');
}, { edit: d => { d.triggers = {}; } });

test('overlay: SURVIVE LOOK CHANGE has a button', async T => {
  await T.open('edit', 'library');
  await press(button('OVERLAYS', $('#libtabs'))); await press($('#liblist .lib-item')); must(await until(() => $('.lib-head')), 'no editor');
  const id = Object.keys((await T.doc()).overlays)[0], b = button('SURVIVE', $('.lib-head'));
  must(b, 'right-click only'); await press(b); await sleep(600);
  must((await T.doc()).overlays[id].survive === true, 'not set');
  await until(() => button('SURVIVE', $('.lib-head'))); await press(button('SURVIVE', $('.lib-head'))); await sleep(600);
  must(!(await T.doc()).overlays[id].survive, 'not taken off');
});

// ---------- SETUP ----------
test('patch: NEW with a used ID does not replace the channel', async T => {
  await T.open('setup', 'patch'); must(await until(() => $('#pform input')), 'no form');
  const was = (await T.doc()).fixtures.fill;
  await press(button('NEW', $('#pform'))); await sleep(400);
  fill($('#pform input'), 'fill'); await press(button('SAVE', $('#pform'))); await sleep(800);
  must(JSON.stringify((await T.doc()).fixtures.fill) === JSON.stringify(was), 'channel FILL was replaced');
});
test('config: + SPACE with a used ID does not replace the space', async T => {
  await T.open('setup', 'config'); must(await until(() => button('+ SPACE')), 'no page');
  const was = (await T.doc()).spaces.interview;
  await press(button('+ SPACE')); fill($('dialog[open] input'), 'interview'); await key('Enter'); await sleep(200);
  if (dialog()) { fill($('dialog[open] input'), '6'); await key('Enter'); } await sleep(800);
  must(JSON.stringify((await T.doc()).spaces.interview) === JSON.stringify(was), 'space INTERVIEW was replaced');
});
test('triggers: a new input with a used key does not replace it', async T => {
  await T.open('setup', 'triggers'); must(await until(() => $('#trigs tr.trow')), 'no page');
  const was = (await T.doc()).triggers.gpi, k = Object.keys(was).find(x => !x.startsWith('_'));
  const row = $('#trigs .panel').querySelectorAll('tr.trow').at(-1), [id, line] = row.querySelectorAll('input');
  fill(id, k); fill(line, 'TAKE LOOK NIGHT'); await sleep(400);
  await press(button('SAVE', row)); await sleep(800);
  must(JSON.stringify((await T.doc()).triggers.gpi[k]) === JSON.stringify(was[k]), `GPI ${k} was replaced`);
});
test("decks: another station's layout is not shown as my unsaved edit", async T => {
  await T.open('setup', 'decks'); must(await until(() => $('.dedit')), 'no editor');
  await T.cmd({ op: 'config', section: 'decks', key: 'd1', value: { ...(await T.doc()).decks.d1, name: 'Theirs' } }); await sleep(900);
  must(!/UNSAVED/.test($('.dedit').innerText) && /THEIRS/.test($('.dedit').innerText), 'the old layout is shown as UNSAVED CHANGES');
}, { edit: d => { d.decks = { d1: { name: 'Mine', model: 'mk2', pages: [{ name: 'P1', keys: {} }], dials: [] } }; } });
test("failover: typed pair settings survive another station's edit", async T => {
  const peer = () => $('#page input[placeholder="HOST[:PORT]"]');
  await T.open('setup', 'pair'); must(await until(peer), 'no form');
  fill(peer(), '10.0.0.9'); peer().blur();
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  must(peer().value === '10.0.0.9', 'the peer address is gone');
});

test('config: the work lights TEST button follows SAFE', async T => {
  await T.open('setup', 'config'); must(await until(() => button('TEST: WORK LIGHTS')), 'no page');
  await T.cmd({ op: 'panic', space: 'interview', on: true }); await sleep(900);
  must(button('TEST: WORK LIGHTS OFF'), `SAFE is on and the button reads ${button('TEST: WORK LIGHTS').innerText}`);
});

// ---------- 3D viewer: its feed only (the page needs WebGL) ----------
test('viewer: takes the show again after a lost link', async T => {
  const src = readFileSync(join(root, 'public/viewer/viewer.js'), 'utf8');
  const S = { show: (await T.get('api/look')).show, space: 'interview', src: 'live' };
  new Function('S', '$', 'spaces', 'buildRig', 'applyLevels', `${src.slice(src.indexOf('let ws = null'), src.indexOf('// ---- HUD ----'))}\nconnect();`)(S, () => ({}), () => {}, () => {}, () => {});
  await sleep(500); await T.stop(); await T.start();
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(2500);
  must(S.show.looks.night.name === 'Late', 'it draws the levels on the rig from before the link was lost');
});

// ---------- override PIN ----------
test('override PIN: set from SETTINGS, typed twice, and it opens SETUP', async T => {
  await T.open('setup', 'machine');
  await press(await until(() => button('SET OVERRIDE PIN')));
  must($('dialog[open] input').type === 'password', 'the PIN shows as it is typed');
  fill($('dialog[open] input'), '774411'); await answer('OK'); await sleep(200);
  fill($('dialog[open] input'), '774411'); await answer('OK');
  // Hashing a PIN takes a second or two in a debug engine.
  must(await until(() => button('CHANGE OVERRIDE PIN') && button('REMOVE OVERRIDE PIN'), 15000), 'the panel still reads as not set');
  const r = await T.post('api/setup/unlock', { pin: '774411' });
  must(r.ok && r.override, `it does not open SETUP: ${r.message}`);
});

// ---------- public demo ----------
test('demo: SETTINGS opens with no PIN, and offers none to set or lock', async T => {
  await T.open();
  must(await until(() => QLX.setupOk), 'the panel still reads as locked');
  await QLX.setMode('setup'); await QLX.go('machine'); await sleep(900);
  must(/NONE IN THE DEMO/.test($('#page').innerText), `the machine page reads ${$('#page').innerText.slice(0, 200)}`);
  must(!button('UNLOCK') && !button('CHANGE PIN') && !button('OVERRIDE PIN') && !button('LOCK', $('#page')), 'a PIN control is shown');
}, { env: { QLX_DEMO: '1' } });

// ---------- every page ----------
const BAD = '<img src=x onerror=alert(1)>';
test('every page draws with no script error, and names are never markup', async T => {
  await T.open();
  for (const id of ['playback', 'stage']) { await QLX.go(id); await sleep(300); }
  await QLX.setMode('edit');
  for (const id of ['programmer', 'library', 'stage', 'talent', 'groups', 'palettes', 'bus', 'recordings']) { await QLX.go(id); await sleep(500); must($('#page').childElementCount, `${id} is empty`); }
  await QLX.unlock('1234'); await QLX.setMode('setup');
  for (const id of ['show', 'config', 'triggers', 'patch', 'kiosks', 'decks', 'machine', 'outputs', 'pair', 'locations', 'settings', 'labs']) { await QLX.go(id); await sleep(700); must($('#page').innerText.length > 20, `${id} is empty`); }
  for (const id of ['about', 'diagnostics', 'redundancy']) { await QLX.go(id); await sleep(400); }
  must(!minidom.html.some(x => x.includes('onerror')), `a name went in as markup: ${minidom.html.find(x => x.includes('onerror'))}`);
}, { edit: d => {
  d.name = BAD;
  for (const s of ['looks', 'overlays', 'effects', 'groups', 'presets', 'talent', 'spaces']) for (const x of Object.values(d[s])) if (x && typeof x === 'object') x.name = BAD;
  for (const f of Object.values(d.fixtures)) f.label = BAD;
} });

// ---------- runner: one process per test (the panel keeps its state in globals) ----------
const i = process.argv.indexOf('--one');
if (i > 0) {
  const err = await run(TESTS[Number(process.argv[i + 1])], Number(process.argv[i + 2]));
  if (err) console.log(err);
  process.exit(err ? 1 : 0);
}
const base = Number(process.env.PORT || 18310);
let bad = 0;
for (const [n, t] of TESTS.entries()) {
  if (process.argv[2] && !t.name.includes(process.argv[2])) continue;
  const r = spawnSync(process.execPath, ["--no-warnings", fileURLToPath(import.meta.url), '--one', String(n), String(base + n % 10)], { encoding: 'utf8', timeout: 90000 });
  if (r.status) bad++;
  console.log(r.status ? `FAIL  ${t.name}: ${(r.stdout + r.stderr).trim().slice(0, 900)}` : `ok    ${t.name}`);
}
process.exit(bad ? 1 : 0);
