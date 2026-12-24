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
    srv = spawn(bin, [`--data=${data}`, `--port=${port}`, '--host=127.0.0.1', `--show=${show}`, '--no-sacn', '--no-https', '--osc=0', '--rosstalk=0', '--closures=0'], { stdio: 'ignore' });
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
test("GM: after a move the board still follows the show and another station's GM", async T => {
  await T.open();
  const fader = () => $(`${board}.gm:not(.fxgm) input`);
  await drag(fader(), [90, 80, 70]); fader().focus(); await sleep(300);
  must((await T.state()).spaces.interview.gm === 70, 'the move did not land');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }, { op: 'gm', space: 'interview', level: 40 }); await sleep(1500);
  must(button('LATE', $(board.trim())), `the look buttons read ${$(`${board}.lk`).innerText}`);
  must(fader().value === '40', `GM is at 40 and the fader sits at ${fader().value}`);
  const move = drag(fader(), [45, 50, 55, 60, 65, 70, 75], 200); await sleep(500);
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Later' }); await move; await sleep(900);
  must((await T.state()).spaces.interview.gm === 75, 'an edit from another station took the fader out of the hand');
  must(button('LATER', $(board.trim())), 'the board was not redrawn after the drag');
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
test('talent: an assigned trim is counted once', async T => {
  await T.cmd({ op: 'fire', space: 'interview', look: 'day', fade: 0 });
  await T.open('edit', 'talent');
  await press(button('JANE', $('#tallist')));
  const seen = async () => { await sleep(1500); return `${$$('.taldeltarow .vals').map(v => v.innerText).join(' ')} CH ${$$('.talch .val').map(v => v.innerText).join(' ')}`; };
  const free = await seen();
  await T.cmd({ op: 'talent', space: 'interview', position: 'desk_a', person: 'jane' });
  const there = await seen(), out = (await T.get('api/levels?space=interview')).spaces.interview.i[QLX.spaceOf().fixtures.indexOf('key-l')];
  must(new RegExp(`→ ${Math.round(out)}\\b.* CH ${Math.round(out)}%`).test(there), `KEY L is at ${out}, the page reads ${there}`);
  must(there === free, `before the assignment ${free}, with it ${there}`);
});
const seats = async T => (await T.doc()).spaces.interview.talentPositions;
const openSeats = async T => { await T.open('edit', 'talent'); await press(button('POSITIONS', $('.talviews'))); await sleep(200); must($('#seatlist'), 'no positions view'); };
test('positions: add one, give it a role, rename and delete it', async T => {
  await openSeats(T);
  await press($('[data-action="new-position"]')); fill($('dialog[open] input'), 'Weather Wall'); await key('Enter'); await sleep(900);
  const added = await until(() => $('.seatname')?.value === 'Weather Wall');
  must(added && (await seats(T)).weather_wall, `not added: ${Object.keys(await seats(T))}`);
  pickOption($('[aria-label="key group"]'), 'keys'); await sleep(900);
  must((await seats(T)).weather_wall.key === 'keys', 'the KEY group was not saved');
  must(/KEY L · KEY R/.test($$('.seatrole')[0].innerText), `KEY shows no channels: ${$$('.seatrole')[0].innerText}`);
  pickOption($('[aria-label="key group"]'), ''); await sleep(900);
  must((await seats(T)).weather_wall.key === null, 'NONE did not clear KEY');
  pickOption($('.seatname'), 'Wx'); await sleep(900);
  must((await seats(T)).weather_wall.name === 'Wx', `not renamed: ${(await seats(T)).weather_wall.name}`);
  await press($('[data-action="delete-position"]')); await answer('DELETE'); await sleep(900);
  must(!(await seats(T)).weather_wall, 'not deleted');
});
test('positions: a seat with someone on it is not deleted', async T => {
  await T.cmd({ op: 'talent', space: 'interview', position: 'desk_a', person: 'jane' });
  await openSeats(T);
  await press($('[data-seat="desk_a"]')); await press($('[data-action="delete-position"]')); await answer('DELETE'); await sleep(900);
  must((await seats(T)).desk_a, 'the position went from under the person');
});
test('positions: the command line makes, renames, deletes and opens them', async T => {
  await T.open('edit', 'programmer');
  await QLX.line('POSITION Sofa KEY keys FILL fill'); await sleep(700);
  must((await seats(T)).sofa?.fill === 'fill', `POSITION did not make it: ${JSON.stringify((await seats(T)).sofa)}`);
  await QLX.line('LABEL POSITION Sofa Couch Two'); await sleep(700);
  must((await seats(T)).sofa.name === 'Couch Two', 'LABEL POSITION did not rename it');
  await QLX.line('DELETE POSITION Couch Two'); await sleep(700);
  must(!(await seats(T)).sofa, 'DELETE POSITION left it');
  await QLX.line('UNDO'); await sleep(700);
  must((await seats(T)).sofa, 'UNDO did not bring it back');
  await QLX.line('PAGE POSITIONS'); await sleep(700);
  must(QLX.page === 'talent' && $('#seatlist'), `PAGE POSITIONS opened ${QLX.page}`);
  await QLX.line('PAGE TALENT'); await sleep(700);
  must(QLX.page === 'talent' && $('#tallist'), 'PAGE TALENT did not show the people');
});
// A second studio's show: the same room name, KEYS under another id, and a group this show does not have.
const otherShow = () => ({ spaces: { interview: { name: 'Interview', talentPositions: { desk_a: { name: 'Desk A', key: 'g5', back: 'g6' }, riser: { name: 'Riser', key: 'g5' } } } },
  groups: { g5: { name: 'Keys' }, g6: { name: 'Riser Back' } } });
test('positions: import from a show file asks before replacing and never guesses a group', async T => {
  await openSeats(T);
  await press($('[data-action="import-positions"]')); await sleep(400);
  const chooser = $('dialog[open] input'); must(chooser, 'no file chooser');
  chooser.files = [{ text: async () => JSON.stringify(otherShow()) }];
  pickOption(chooser, ''); await sleep(900);
  must(/REPLACE DESK A/.test(dialog()?.innerText || ''), `no question: ${dialog()?.innerText}`);
  await answer('NEW ONLY'); await sleep(900);
  const at = await seats(T);
  must(at.riser?.key === 'keys' && at.desk_a.key === 'keys' && at.desk_a.back === 'backs', `after NEW ONLY: ${JSON.stringify([at.riser, at.desk_a])}`);
  await QLX.line('UNDO'); await sleep(700);
  must(!(await seats(T)).riser, 'UNDO left the import');
});
test('positions: import from a show of the shows folder', async T => {
  const saved = await T.post('api/show/saveas', { name: 'studio-b' }); must(saved.ok, saved.message);
  await T.cmd({ op: 'position', space: 'interview', position: 'couch', remove: true });
  await openSeats(T);
  await press($('[data-action="import-positions"]')); await sleep(400);
  await press(button('STUDIO-B', dialog())); await sleep(900);
  await answer('NEW ONLY'); await sleep(900);
  must((await seats(T)).couch, 'couch did not come back');
  const r = await T.post('api/command', { cmds: [{ op: 'positionimport', space: 'interview', from: 'nope' }], by: 'other', mode: 'edit' });
  must(!r.ok && /NO SHOW NOPE/.test(r.message), r.message);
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
for (const [page, target] of [['groups', '#gtab button.more'], ['palettes', '#ptab .palcard'], ['programmer', '#pglist .grp'], ['groups', '#gchips .chip']]) test(`${page}: ${target} keeps the focus through ticks and other edits`, async T => {
  await T.open('edit', page); await until(() => $(target));
  if (page === 'palettes') await press(button('PRESET', $('#palkinds')));
  await sleep(1500); // the page's own loads settle
  const el = $$(target)[1], row = el.closest('[data-row]')?.dataset.row, words = el.innerText;
  el.focus(); await sleep(1300);
  must(document.activeElement === el, 'a tick took the focus');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  must(document.activeElement === el, 'an edit elsewhere in the show took the focus');
  await T.cmd({ op: 'label', kind: page === 'palettes' ? 'preset' : 'group', id: page === 'palettes' ? $$(target)[0].dataset.row : row === 'keys' ? 'backs' : 'keys', name: 'Zed' }); await sleep(900);
  const now = document.activeElement;
  must(now !== document.body && now.closest('[data-row]').dataset.row === row && now.innerText === words, `another row's new name moved the focus from ${row} to ${now.closest('[data-row]')?.dataset.row}`);
});
test('RUN: a look button keeps the focus through ticks and other edits, and new names show', async T => {
  await T.open();
  const at = () => document.activeElement.dataset.shot;
  $(`${board}[data-shot="day"]`).focus(); await sleep(1300);
  const first = $(board.trim());
  await T.cmd({ op: 'label', kind: 'group', id: 'backs', name: 'Rims' }); await sleep(900);
  must($(board.trim()) === first && at() === 'day', 'a group rename redrew the board');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  must(button('LATE', $(board.trim())), 'the new name does not show');
  must(at() === 'day', 'a renamed look took the focus');
  $('#pfilter .killout').focus(); await sleep(1300);
  must(document.activeElement.innerText.includes('KILL'), 'a tick took the focus from KILL OUTPUT');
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

// EDIT > LOOKS' editor, with enough channels for a second page.
const manyChannels = d => {
  d.spaces.interview.universes[60] = {};
  for (let i = 0; i < 40; i++) d.fixtures[String(900 + i)] = { ...d.fixtures.fill, label: `Extra ${i}`, universe: 60, address: 1 + i * 12 };
};
const openLook = async (T, name) => {
  await T.open('edit', 'library');
  await press($$('#liblist .lib-item').find(b => b.innerText.includes(name))); must(await until(() => $('.lib-head') && $('#libobj .ch-val')), 'no editor');
  await sleep(700);
};
const pageText = () => $('#libobj .ch-pagination span').innerText;
test("LOOKS editor: another station's edit elsewhere leaves a half-typed level, MORE FIELDS and the page alone", async T => {
  await openLook(T, 'DAY');
  await press($$('#libobj .ch-pagination button')[1]); const at = pageText(); must(/^2/.test(at), `page ${at}`);
  $('.lib-fields').open = true; fill($('.lib-fields input'), 'TIME 5');
  await press($('#libobj .ch-val')); $('#libobj .ch input').value = ''; await type('4');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  await type('5');
  must($('#libobj .ch input')?.value === '45' && !$('#cmdline').value, `the cell holds "${$('#libobj .ch input')?.value}", the command line "${$('#cmdline').value}"`);
  must($('.lib-fields input').value === 'TIME 5' && $('.lib-fields').open, 'MORE FIELDS was erased');
  must(pageText() === at, `the grid went to ${pageText()}`);
  await key('Enter'); await sleep(200);
  must(/1 STAGED/.test($('.lib-draft-actions').innerText), 'the level was not staged');
}, { edit: manyChannels });
test('LOOKS editor: a change to the open item waits for a half-typed level, then shows, and the draft says so', async T => {
  await openLook(T, 'DAY');
  await press($$('#libobj .ch-pagination button')[1]); const at = pageText();
  $('.lib-fields').open = true; fill($('.lib-fields input'), 'TIME 5');
  await press($('#libobj .ch-val')); $('#libobj .ch input').value = ''; await type('4');
  await T.cmd({ op: 'label', kind: 'look', id: 'day', name: 'Noon' }); await sleep(900);
  await type('5');
  must($('#libobj .ch input')?.value === '45', `the cell holds "${$('#libobj .ch input')?.value}", the command line "${$('#cmdline').value}"`);
  await key('Enter'); await sleep(1200);
  must($('.lib-head h2').innerText === 'Noon', `the editor still reads ${$('.lib-head h2').innerText}`);
  must(/1 STAGED/.test($('.lib-draft-actions').innerText) && /CHANGED/.test($('.lib-draft-status').innerText), `draft: ${$('.lib-draft-actions').innerText} ${$('.lib-draft-status').innerText}`);
  must($('.lib-fields input').value === 'TIME 5' && pageText() === at, 'MORE FIELDS or the page was lost');
  $('.lib-fields input').focus();
  await T.cmd({ op: 'label', kind: 'look', id: 'day', name: 'Dusk' }); await sleep(900);
  must($('.lib-head h2').innerText === 'Dusk' && document.activeElement === $('.lib-fields input'), 'a redraw took the focus from MORE FIELDS');
}, { edit: manyChannels });
test('LOOKS editor: a draft goes out on the revision of the show as it is now', async T => {
  // An engine that sends no revision with the item gets one from its seq here: this tests the panel's side.
  const real = minidom.fetch; let sent = null;
  minidom.fetch = async (u, o) => {
    if (/api\/command/.test(u) && /lookchannel/.test(o?.body)) sent = JSON.parse(o.body);
    const r = await real(u, o); if (!/api\/library/.test(u)) return r;
    const d = await r.json(); d.revision ??= `test:${d.seq}`; return new Response(JSON.stringify(d), { headers: { 'content-type': 'application/json' } });
  };
  await openLook(T, 'DAY');
  await press($('#libobj .ch-val')); fill($('#libobj .ch input'), '45'); await key('Enter'); await sleep(200);
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  must(!/CHANGED/.test($('.lib-draft-status').innerText), 'an edit elsewhere marks the draft as behind');
  await press(button('RE-RECORD', $('.lib-draft-actions')));
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Later' }); await sleep(900); // with the question open
  const seq = QLX.show.seq;
  await answer('CONFIRM'); await sleep(500);
  const c = sent?.cmds?.[0] || sent?.cmd;
  must(c, 'CONFIRM sent nothing');
  must(c.revision.endsWith(`:${seq}`), `sent ${c.revision}, the show was at ${seq}`);
});
test('overlay: SURVIVE LOOK CHANGE has a button', async T => {
  await T.open('edit', 'library');
  await press(button('OVERLAYS', $('#libtabs'))); await press($('#liblist .lib-item')); must(await until(() => $('.lib-head')), 'no editor');
  const id = Object.keys((await T.doc()).overlays)[0], b = button('SURVIVE', $('.lib-head'));
  must(b, 'right-click only'); await press(b); await sleep(600);
  must((await T.doc()).overlays[id].survive === true, 'not set');
  await until(() => button('SURVIVE', $('.lib-head'))); await press(button('SURVIVE', $('.lib-head'))); await sleep(600);
  must(!(await T.doc()).overlays[id].survive, 'not taken off');
});

test('one open item: PLAYBACK, RECORD and UPDATE agree on it', async T => {
  const look = async id => (await T.doc()).looks[id].set.fill, barOpen = () => QLX.bar.open?.id;
  await T.open('edit', 'programmer');
  must($('#pupdate')?.disabled, 'UPDATE is offered with nothing open');
  await QLX.line('LOOK night'); await QLX.go('library'); await sleep(400);
  must(/LOOK \d+ · night/.test($('#libobj').innerText), `NIGHT is open and PLAYBACK shows ${$('#libobj').innerText.slice(0, 40)}`);
  await press($$('#liblist .lib-item').find(b => /DAY/.test(b.innerText))); await sleep(500);
  must(barOpen() === 'day', `PLAYBACK shows DAY, the command bar has ${barOpen()}`);
  await QLX.line('FIX fill AT 23'); await QLX.go('programmer'); await sleep(500);
  must(/^UPDATE LOOK \d+ DAY$/.test($('#pupdate').innerText), `the button reads ${$('#pupdate').innerText}`);
  await press($('#pupdate')); await sleep(400);
  must((await look('day')).intensity === 23 && (await look('night')).intensity === 30, 'UPDATE did not go to DAY alone');
  await QLX.line('RECORD LOOK Third'); await sleep(400);
  must(/THIRD$/.test($('#pupdate').innerText), `after RECORD the button reads ${$('#pupdate').innerText}`);
  await QLX.setMode('run'); await sleep(200);
  await QLX.openLibrary('overlay', 'bg-red'); await sleep(600);
  must(QLX.page === 'library' && barOpen() === 'bg-red' && $('#libtabs .sel').innerText === 'OVERLAYS', 'RUN > EDIT did not open the overlay in the bar');
  await T.cmd({ op: 'delete', kind: 'overlay', id: 'bg-red' }); await QLX.go('programmer'); await sleep(900);
  must($('#pupdate').disabled, 'UPDATE is offered for a deleted overlay');
}, { edit: d => { d.triggers = {}; } });

test('RUN > PLAYBACK: FIND narrows the buttons and never hides what is on program, queued or up', async T => {
  await T.open('run', 'playback');
  await QLX.line('TAKE LOOK night'); await QLX.line('TAKE OVERLAY bg-red'); await sleep(900);
  const shown = sel => $$(sel).filter(b => !b.hidden).map(b => b.dataset.shot ?? b.dataset.run.split(':')[2]);
  const looks = () => shown('.board[data-space="interview"] .lk button[data-shot]'), ovs = () => shown('.board[data-space="interview"] .overlay-controls button[data-run^="ov:"]');
  const all = looks().length;
  fill($('#pfind'), 'day'); await sleep(200);
  must(looks().includes('day') && looks().includes('night') && looks().includes(''), `looks shown: ${looks()}`);
  must(ovs().join() === 'bg-red', `overlays shown: ${ovs()}`);
  must(/1 LOOK\b/.test($('#pfindn').innerText), `the count reads ${$('#pfindn').innerText}`);
  await sleep(1200); must($('#pfind').value === 'day' && ovs().join() === 'bg-red', 'a tick lost the filter');
  fill($('#pfind'), 'zzz'); await sleep(200); must($('#pfindn').innerText === 'NO MATCH', `no match reads ${$('#pfindn').innerText}`);
  fill($('#pfind'), ''); await sleep(200); must(looks().length === all, 'clearing FIND does not bring the looks back');
});

test('a channel number that repeats in another universe shows as U/A, which the command line takes', async T => {
  await T.open('edit', 'programmer');
  must(QLX.chNo('fill') === '9/1' && QLX.chNo('key-l') === '6/1', `fill ${QLX.chNo('fill')}, key-l ${QLX.chNo('key-l')}`);
  const r = await QLX.line('9/1 AT 40'); await sleep(400);
  must(r?.ok && /1 FIXTURE/.test(r.message), `9/1 AT 40: ${r?.message}`);
  await QLX.go('groups'); await sleep(500);
  must($('#gchips .chip.on')?.dataset.row === 'fill', `the lit channel is ${$('#gchips .chip.on')?.dataset.row}`);
}, { edit: d => { d.spaces.interview.universes['9'] = { priority: 100 }; Object.assign(d.fixtures.fill, { universe: 9, address: 1 }); } });

test('LOOKS: a channel edit re-records, and a stale one does not', async T => {
  const level = async () => (await T.doc()).looks.day.set.fill.intensity, rerecord = () => button('RE-RECORD…', $('#libobj'));
  const stage = async v => {
    await press($('#libobj .ch[data-id="fill"] .ch-level .ch-val')); fill($('#libobj .ch[data-id="fill"] input'), v); await key('Enter'); await sleep(100);
    must(!rerecord().disabled, `no draft: ${$('.lib-draft-status').innerText}`); await press(rerecord()); must(dialog(), 'no review');
  };
  await T.open('edit', 'library'); await QLX.line('LOOK day'); must(await until(() => rerecord()), 'no editor');
  await stage('44'); await answer('CONFIRM'); await sleep(900);
  must(await level() === 44, `FILL is ${await level()}: ${$('.lib-draft-status')?.innerText}`);
  // Another station's change elsewhere does not hold the draft back; a change to this look does.
  await until(() => rerecord()); await stage('50');
  await T.cmd({ op: 'label', kind: 'look', id: 'night', name: 'Late' }); await sleep(900);
  await answer('CONFIRM'); await sleep(900);
  must(await level() === 50, `after an edit elsewhere FILL is ${await level()}: ${$('.lib-draft-status')?.innerText}`);
  await until(() => rerecord()); await stage('55');
  await T.cmd({ op: 'label', kind: 'look', id: 'day', name: 'Noon' }); await sleep(900);
  await answer('CONFIRM'); await sleep(900);
  must(await level() === 50, 'a draft from before another station\'s change to this look was stored');
  must(/CHANGED/.test($('.lib-draft-status').innerText) && !rerecord().disabled, 'the draft is gone, or does not say why it was not stored');
});

test('FX has one home: RUN > EDIT, the list and a typed line open the same effect on EDIT > FX', async T => {
  const open = () => QLX.bar.open?.id, title = () => $('#bushead b')?.innerText, menu = l => press(button(l, $('.rowmenu')));
  await T.open('edit', 'library');
  must(/LOOKS$/.test($('#nav button[data-p="library"]').innerText), `the tab reads ${$('#nav button[data-p="library"]').innerText}`);
  await press(button('FX', $('#libtabs'))); await sleep(600);
  must(QLX.page === 'bus' && $('#libtabs .sel').innerText === 'FX', 'FX on the LOOKS switch does not open EDIT > FX');
  await press(button('OVERLAYS', $('#libtabs'))); await sleep(600);
  must(QLX.page === 'library' && $('#libtabs .sel').innerText === 'OVERLAYS', `from FX, OVERLAYS gave ${$('#libtabs .sel')?.innerText}`);
  for (const l of ['PAGE PLAYBACK', 'PAGE LOOKS', 'TAB 22']) { await QLX.go('programmer'); await QLX.line(l); await sleep(500); must(QLX.page === 'library', `${l} went to ${QLX.page}`); }
  await QLX.line('LOOK day');
  await QLX.setMode('run'); await sleep(300);
  await QLX.openLibrary('fx', 'back-pulse'); await sleep(800);
  must(QLX.page === 'bus' && title() === 'BACK PULSE' && open() === 'back-pulse', `EDIT opened ${QLX.page} on ${title()}, the bar has ${open()}`);
  await press($('.busitem[data-effect="bg-wipe"]')); await sleep(500);
  must(title() === 'BG WIPE' && open() === 'bg-wipe', `the page has ${title()}, the bar ${open()}`);
  await QLX.go('library'); await QLX.line('FX back-pulse'); await sleep(800);
  must(QLX.page === 'bus' && title() === 'BACK PULSE', 'FX n on LOOKS does not go to the FX page');
  // What the old tab did: TAKE / RELEASE, FIND, rename, copy to a number, fields, delete.
  const up = async () => (await T.state()).spaces.interview.fx.map(x => x.fx).join();
  await press(button('TAKE', $('#bushead'))); await sleep(700); must(await up() === 'back-pulse', `up: ${await up()}`);
  await press(button('RELEASE', $('#bushead'))); await sleep(1800); must(await up() === '', `still up: ${await up()}`);
  fill($('#busq'), 'wipe'); await sleep(200);
  must($$('#buslist .busitem').filter(b => !b.hidden).length === 1, 'FIND does not narrow the list'); fill($('#busq'), ''); await sleep(100);
  await press($('#bushead .more')); await menu('LABEL…'); fill($('dialog[open] input'), 'Pulse two'); await key('Enter'); await sleep(900);
  must(title() === 'PULSE TWO', `renamed, the page reads ${title()}`);
  await press($('#bushead .more')); await menu('COPY…'); fill($('dialog[open] input'), '70'); await key('Enter'); await sleep(900);
  must(Object.values((await T.doc()).effects).some(e => e.number === 70), 'not copied to 70');
  fill($('.busfoot input'), 'SIZE 35'); await press(button('SET FIELDS', $('.busfoot'))); $('.busfoot form').onsubmit?.(new Event('submit')); await sleep(900);
  must((await T.doc()).effects['back-pulse'].settings.size === 35, 'SET FIELDS did nothing');
  must(Number($('.busgrid input[aria-label="SIZE"]')?.value) === 35, 'SIZE is not shown');
  document.activeElement.blur?.(); await key('Delete'); await sleep(100); await answer('DELETE'); await sleep(900);
  must(!(await T.doc()).effects['back-pulse'] && !QLX.openItem(), 'the Delete key did not delete the open effect');
}, { edit: d => { d.triggers = {}; } });
test('effect editor: a typed FX line asks about unsaved edits, and the page and the bar stay together', async T => {
  const title = () => $('#bushead b')?.innerText, barOpen = () => QLX.bar.open?.id;
  await T.open('edit', 'bus');
  await press($('.busitem[data-effect="bg-wipe"]')); await sleep(400);
  fill($('.busgrid input[aria-label="name"]'), 'Half done');
  await QLX.line('FX back-pulse'); await sleep(300); must(dialog(), 'no question');
  await answer('KEEP'); await sleep(500);
  must(title() === 'HALF DONE' && barOpen() === 'bg-wipe', `KEEP: the page has ${title()}, the bar ${barOpen()}`);
  await QLX.line('FX back-pulse'); await sleep(300); await answer('SAVE'); await sleep(900);
  must((await T.doc()).effects['bg-wipe'].name === 'Half done', 'SAVE did not save');
  must(barOpen() === 'back-pulse' && title() === 'BACK PULSE', `SAVE: the page has ${title()}, the bar ${barOpen()}`);
  await press($('[data-action="new-effect"]')); await sleep(200);
  fill($('.busgrid input[aria-label="name"]'), 'Fresh'); fill($('#fxtargets'), 'bg'); $('#fxtargets').dispatchEvent(new Event('change'));
  await press($('[data-action="save-effect"]')); await sleep(900);
  must(barOpen() === 'fresh' && title() === 'FRESH', `a new effect: the page has ${title()}, the bar ${barOpen()}`);
});

for (const page of ['stage', 'groups']) test(`${page.toUpperCase()}: what is selected can be set and recorded there`, async T => {
  const once = () => ['#pinprog', '#ppal', '#pother', '#pupdate', '#pdock', '.pwhl'].filter(x => $$(x).length !== 1);
  await T.open('edit', page);
  must(!once().length, `not there once: ${once()}`);
  must($(page === 'stage' ? '#smap .fx' : '#gchips .chip'), 'the page lost its fixtures');
  await press(page === 'stage' ? $$('#smap .fx').find(x => /Fill/.test(x.innerText)) : $$('#gchips .chip').find(x => /Fill/.test(x.innerText))); await sleep(400);
  must(QLX.bar.targets.join() === 'fix:fill', `selected ${QLX.bar.targets}`);
  await press(button('FULL', $('#pdock'))); await sleep(1200);
  must((await T.state()).spaces.interview.programmerFixtures === 1 && /FILL/i.test($('#pinprog').innerText), `IN PROGRAMMER reads ${$('#pinprog').innerText}`);
  must($('.pwhl .wv b').innerText === '100%', `the wheel reads ${$('.pwhl .wv b').innerText}`);
  // The palette list stays open across a state tick.
  $('#ppal').focus(); const list = $('#ppal'); await T.cmd({ op: 'fire', space: 'interview', look: 'day', fade: 0 }); await sleep(900);
  must($('#ppal') === list && document.activeElement === list, 'a tick closed the palette list'); list.blur();
  await press(button('RECORD LOOK…', $('#pdock'))); fill($('dialog[open] input'), 'From here'); await key('Enter'); await sleep(900);
  must((await T.doc()).looks['from-here']?.set.fill, 'not recorded');
  must(/FROM HERE$/.test($('#pupdate').innerText), `UPDATE reads ${$('#pupdate').innerText}`);
  // Folded, it is a rail: nothing on it can change a level.
  await press($('#docktog')); must(!$('.pwhl') && $('#docktog'), 'HIDE does not fold it');
  must(!QLX.levelNudge(1), 'the arrows change levels with the dock folded');
  await QLX.go('programmer'); await sleep(400); must($$('.pwhl').length === 1 && !$('#pdock'), 'PROGRAMMER does not have its column once');
  await QLX.go(page); await sleep(300); must(!$('.pwhl'), 'not remembered folded');
  await press($('#docktog')); await sleep(300); must(!once().length && /FILL/i.test($('#pinprog').innerText), 'does not open again');
});
test('RUN > STAGE stays read-only: no dock', async T => {
  await T.open('edit', 'stage'); must($('#pdock'), 'no dock in EDIT');
  await QLX.setMode('run'); await QLX.go('stage'); await sleep(400);
  must($('#smap .fx') && !$('#pdock') && !$('.precord'), 'RUN > STAGE has editing controls');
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
