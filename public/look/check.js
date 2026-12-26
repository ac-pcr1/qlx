// QLX web UI: live check of the command line and the help panel (F1).
//
// The check runs the same parser as the server (the Rust crate qlx-cli, built to WebAssembly: /lib/cli/wasm.js) on a
// copy of the show compiled with the same compiler, so the bar knows a line is wrong before it is sent (AC, Dec 6):
//   - a wrong line (GROUP KEYS AT 120 -> BAD LEVEL 120) turns the bar red, marks the bad word and Enter won't send it;
//   - an unfinished line (TAKE LOOK, COPY LOOK DAY, or a name still being typed) stays neutral and Enter won't send
//     it; what it still needs shows only when Enter is pressed (AC, Dec 6: no running suggestions while typing);
//   - a line that takes fixtures out of a layer (GROUP KEYS AT, GROUP KEYS AT TIME 3) needs Enter twice: the first
//     only arms it and says what the second will do, so an Enter pressed before the level can't drop the fixtures;
//   - the empty line shows one faint example for the page (app.js), and F1 opens help.
// The server parses again on Enter, so a stale copy of the show can never run a wrong command, only miss a warning.
//
// Help comes from the same crate (crates/qlx-cli/data/cli.json), the same text as the terminal's HELP <topic> and the printed cheat sheet (/help).
import { migrateShow, compileShow } from '/lib/show.js';
import { cli } from '/lib/cli/wasm.js';
import { expandTargets, recipeTargetsFromSelection } from '/lib/targets.js';

const { TOPICS, KEYS, SHORT, ALIAS, findTopic, commandCatalog, pageChoices, normalizeTargetExpression } = cli;

const Q = window.QLX;
const { h, $ } = Q;
let compiled = null, compiledSeq = null, loading = null;

async function showFor() {
  const seq = Q.show?.seq;
  if (compiled && compiledSeq === seq) return compiled;
  if (!loading) loading = (async () => {
    try {
      const doc = await Q.call('GET', '/api/show');
      if (doc.ok === false) throw new Error(doc.message);
      const { show } = compileShow(migrateShow(doc).doc);
      cli.setShow(show); compiled = show; compiledSeq = seq;
    } catch { compiled = null; }
    finally { loading = null; }
    return compiled;
  })();
  return loading;
}

// Check one line as the server would parse it on this tab's command line. Returns
// { state: 'empty' | 'ok' | 'incomplete' | 'error', message, echo, at, confirm }.
Q.check = line => {
  if (!String(line).trim()) return { state: 'empty' };
  // The panel's own: RESTORE … FROM, APPLY, CANCEL (part.js), and the open effect's channels (fx-picker.js).
  const local = Q.part?.check(line) || Q.fxPicker?.check(line);
  if (local) return local;
  if (!compiled || compiledSeq !== Q.show?.seq) { showFor(); if (!compiled) return { state: 'unknown' }; }
  const ctx = { space: Q.bar?.space || Q.space, mode: Q.mode === 'run' ? 'run' : 'edit', ui: Q.mode, selection: Q.bar?.targets || [], open: Q.bar?.open || null };
  let r;
  try { r = cli.check(line, ctx); } catch { return { state: 'unknown' }; }
  const p = r.p;
  if (p.ok) return { state: 'ok', echo: p.echo, help: p.help, topic: p.topic, preview: r.preview, confirm: r.confirm };
  return { state: p.incomplete ? 'incomplete' : 'error', message: p.message, at: p.at };
};
showFor();

// The grammar for the command word being typed (the last word that names a help topic; a bare number is a channel;
// an object word after a command, the LOOK in TAKE LOOK, belongs to that command).
// It sits in the bar's NEXT panel only, never beside the line: no running suggestions at the line (AC, Dec 6).
const OBJECT_WORDS = new Set(['LOOK', 'OVERLAY', 'FX', 'EFFECT', 'EFFECTS', 'PALETTE', 'PRESET', 'CP', 'IP', 'PR']);
Q.nextSyntax = line => {
  const words = String(line || '').trim().split(/\s+/).filter(Boolean);
  if (!words.length) return '';
  let topic = null;
  for (let i = words.length - 1; i >= 0 && !topic; i--) {
    const w = words[i].toUpperCase();
    if (/^\d/.test(w) || (i > 0 && OBJECT_WORDS.has(w))) continue;
    topic = findTopic(ALIAS[w] || w);
  }
  topic ||= /^[\d+\-]/.test(words[0]) ? findTopic('CH') : null;
  if (!topic) return '';
  return topic.syntax.filter(s => !/^\w+:\s/.test(s)).slice(0, 3).map(s => s.split(/\s{2,}/)[0]).join(' · ');
};

// The fixtures a selection means, by label, for the bar's SEL panel. Null until the show copy is compiled.
Q.selectionFixtures = targets => {
  if (!compiled || !targets?.length) return compiled ? [] : null;
  try { return expandTargets(compiled, null, targets).fixtures.map(id => ({ id, label: compiled.fixtures[id]?.label || id })); }
  catch { return null; }
};

// Target field / recipe editor: same parser as the command line (compact unions and natural language).
Q.parseTargetExpression = (text, space) => {
  const raw = String(text ?? '').trim();
  if (!raw) return { ok: true, selection: [], targets: [], fixtures: [], echo: '' };
  if (!compiled || compiledSeq !== Q.show?.seq) { showFor(); if (!compiled) return { ok: false, message: 'SHOW NOT READY' }; }
  const line = normalizeTargetExpression(raw);
  const sp = space ?? Q.bar?.space ?? Q.space;
  const ctx = { space: sp, mode: 'edit', selection: [], open: null };
  let p;
  try { p = cli.parse(line, ctx); } catch (e) { return { ok: false, message: String(e.message || e) }; }
  if (!p.ok) return { ok: false, message: p.message, at: p.at };
  if (!p.selection?.length) return { ok: false, message: 'NO TARGETS' };
  const { fixtures, errors } = expandTargets(compiled, sp, p.selection);
  if (errors.length) return { ok: false, message: errors[0] };
  return {
    ok: true,
    selection: p.selection,
    targets: recipeTargetsFromSelection(compiled, sp, p.selection),
    fixtures,
    echo: p.echo,
    line,
  };
};

// A line that is a selection and nothing else, for the FX page's channel picker: what each part of it means, in order.
// `selection` is what + and - are added to. Null when the line does something else, or does not parse.
Q.parseSelection = (text, selection, space) => {
  if (!compiled || compiledSeq !== Q.show?.seq) { showFor(); if (!compiled) return null; }
  let p;
  try { p = cli.parse(String(text), { space, mode: 'edit', selection, open: null }); } catch { return null; }
  if (!p.ok || !p.selection?.length || p.commands?.length || p.go || p.help || p.recall) return p.ok === false ? { ok: false, message: p.message } : null;
  const items = p.selection.map(s => {
    const out = String(s).startsWith('-'), ref = out ? s.slice(1) : s;
    return { out, group: ref.match(/^group:(.+)$/)?.[1], fixtures: expandTargets(compiled, null, [ref]).fixtures };
  });
  return { ok: true, echo: p.echo, items };
};

// ---------- the bar ----------
function wire() {
  const inp = $('#cmdline');
  if (!inp || inp.dataset.checked) return;
  inp.dataset.checked = '1';
  const wrap = inp.parentElement;
  const mark = h('div', { id: 'cmdmark', 'aria-hidden': 'true' });
  const hint = h('span', { id: 'cmdhint', class: 'm' });
  // The live check sits in the bar's info row (full width) when it has one, so it never squeezes the line.
  inp.before(mark);
  const slot = $('#cmdhintslot'); if (slot) slot.replaceWith(hint); else wrap.after(hint);
  let held = false; // a blocked Enter: keep its message up until the line changes
  let armed = null; // the take-out line the first Enter armed; any change to the line disarms it
  const paint = () => {
    const line = inp.value;
    if (armed !== line) armed = null;
    const r = { ...Q.check(line), armed: armed != null };
    inp.dataset.state = r.armed ? 'armed' : r.state;
    (inp.closest('#cmd') || wrap.parentElement).dataset.state = inp.dataset.state;
    mark.replaceChildren();
    if (r.at && r.state === 'error') {
      mark.append(h('span', { class: 'pre' }, line.slice(0, r.at[0])), h('span', { class: 'bad' }, line.slice(r.at[0], r.at[1])));
    }
    hint.className = 'm ' + (r.armed ? 'armed' : r.state);
    hint.textContent = r.state === 'error' ? r.message : r.armed ? 'ENTER AGAIN TO SEND' : '';
    hint.title = hint.textContent;
    mark.scrollLeft = inp.scrollLeft;
    fillAc();
    Q.paintCmdPanel?.({ ...r, line });
  };
  // #cmdac is a body-level fixed host so PLAYBACK boards / chrome never clip or cover chips.
  const acEl = () => {
    let el = $('#cmdac');
    if (el && el.parentElement === document.body) return el;
    if (el) el.remove();
    el = h('div', { id: 'cmdac', hidden: true, role: 'listbox', 'aria-label': 'Command suggestions' });
    document.body.append(el);
    return el;
  };
  let acIndex = -1;
  let acArrowed = false;   // Tab / Up / Down (or the mouse) put the highlight on a chip; only then does Enter take it
  const asItem = s => {
    if (s && typeof s === 'object' && s.line) return s;
    const line = String(s || '');
    const m = line.match(/^((?:TAKE(?:\s+LOOK|\s+OVERLAY|\s+FX)?|RELEASE(?:\s+OVERLAY|\s+FX)?|RECORD(?:\s+LOOK)?|CP|IP|PR|PRESET|PALETTE|GROUP|SPACE|TALENT|OVERLAY|FX|TRIGGER|ROSSTALK)\s+)(.+)$/i);
    return m ? { line, prefix: m[1], sug: m[2] } : { line, prefix: '', sug: line };
  };
  // Help syntax is a grammar (RELEASE FX [name], TAKE FX name). Chips must only fill runnable text —
  // strip optionals / cut at placeholders so we never put `[name]` or the word `name` on the line.
  const syntaxChip = s => {
    let one = String(s || '').split('\n')[0].split(/\s{2,}\(/)[0].split('|')[0].trim();
    one = one.replace(/\s*\[[^\]]*\]/g, '').replace(/\s{2,}/g, ' ').trim();
    one = one.replace(/\s+(?:name|level|text|param|field\.\.\.|word\.\.\.|n|t|id)(?:\s+.*)?$/i, '').trim();
    if (!one || /[\[\]…]|\.\.\./.test(one)) return null;
    // Reject leftover lowercase grammar tokens (e.g. still ending in `name`).
    if (/\b(name|level|text|param)\b/i.test(one)) return null;
    return one;
  };
  const suggestions = line => {
    if (Q.cmdChipsOn && !Q.cmdChipsOn()) return [];
    // Empty line: no chips — Up/Down belong to command history (placeholder is the page hint).
    const q = String(line || '').trim().toUpperCase();
    if (!q) return [];
    // TAB / PAGE: the pages the words could still mean, one chip each (Tab / Up / Down highlight, Enter fills, Enter again jumps).
    const pm = /^(TAB|PAGE)(?:\s+(.*))?$/i.exec(String(line).trim());
    if (pm && (pm[2] || /\s$/.test(line) || q === 'TAB' || q === 'PAGE')) {
      const cap = (typeof innerWidth === 'number' && (innerWidth < 700 || innerHeight < 700)) ? 5 : 8;
      return pageChoices((pm[2] || '').split(/\s+/).filter(Boolean), { ui: Q.mode }).slice(0, cap)
        .map(i => ({ line: i.line, prefix: '', sug: `${i.num} ${i.text}`, page: true }));
    }
    // History browse (app.js ArrowUp/Down): keep chips closed so arrows keep walking hist.
    if (Q.cmdHistNav) return [];
    let names = [];
    try { names = Q.nameHints?.(line) || []; } catch { names = []; }
    const page = Q.hints?.(line) || [];
    const syn = [];
    for (const t of TOPICS) for (const s of t.syntax) {
      const one = syntaxChip(s);
      if (one && one.toUpperCase().startsWith(q)) syn.push(one);
    }
    const seen = new Set(), out = [];
    const cap = (typeof innerWidth === 'number' && (innerWidth < 700 || innerHeight < 700)) ? 5 : 8;
    // Prefer show names/looks, then page examples, then syntax forms.
    for (const raw of [...names, ...page, ...syn]) {
      const it = asItem(raw);
      const k = it.line.toUpperCase();
      if (seen.has(k) || (q && k === q)) continue;
      // Never put grammar templates on the line (RELEASE FX [name], TAKE LOOK name).
      if (/[\[\]]/.test(it.line) || /(^|\s)NAME(\s|$)/.test(k)) continue;
      seen.add(k); out.push(it);
      if (out.length >= cap) break;
    }
    return out;
  };
  const acButtons = () => { const ac = acEl(); return ac ? [...ac.querySelectorAll('button')] : []; };
  const paintAcSel = () => {
    const buttons = acButtons();
    buttons.forEach((b, i) => b.setAttribute('aria-selected', String(i === acIndex)));
    buttons[acIndex]?.scrollIntoView?.({ block: 'nearest' });
  };
  const acceptAc = i => {
    const ac = acEl();
    const buttons = acButtons();
    const pick = buttons[i] ?? buttons[0];
    if (!pick || ac?.hidden) return false;
    // data-line holds the CLI-safe realname (Afternoon2); label may show "Afternoon 2".
    inp.value = pick.dataset.line || pick.textContent;
    acIndex = -1; acArrowed = false;
    inp.dispatchEvent(new Event('input'));
    inp.focus();
    return true;
  };
  const fillAc = () => {
    const ac = acEl();
    if (!ac) return;
    Q.applyCmdChipStyle?.();
    const focused = document.activeElement === inp || inp.contains(document.activeElement);
    const items = focused ? suggestions(inp.value) : [];
    ac.hidden = !items.length;
    acIndex = items.length ? Math.min(Math.max(acIndex, 0), items.length - 1) : -1;
    if (!items.length || !acArrowed) acIndex = -1;
    ac.replaceChildren(...items.map((it, i) => h('button', {
      type: 'button', 'aria-selected': String(i === acIndex), 'data-line': it.line, title: it.line, ...(it.page ? { 'data-page': '1' } : {}),
      onmousedown: e => { e.preventDefault(); acceptAc(i); },
      onmousemove: () => { if (acIndex !== i || !acArrowed) { acIndex = i; acArrowed = true; paintAcSel(); } },
    }, it.prefix ? [h('span', { class: 'ac-prefix' }, it.prefix), h('span', { class: 'ac-sug' }, it.sug)] : it.sug)));
  };
  inp.addEventListener('focus', () => { acIndex = -1; acArrowed = false; fillAc(); });
  inp.addEventListener('blur', () => { const ac = acEl(); if (ac) ac.hidden = true; acIndex = -1; acArrowed = false; });
  inp.addEventListener('input', () => { acIndex = -1; acArrowed = false; paint(); });
  inp.addEventListener('scroll', () => { mark.scrollLeft = inp.scrollLeft; });
  document.addEventListener('qlx-cmdchips', () => { acIndex = -1; acArrowed = false; fillAc(); });
  // Dismiss chips on a board/press outside the bar so the list cannot sit on WORK LIGHTS / BLACKOUT.
  document.addEventListener('pointerdown', e => {
    const ac = $('#cmdac');
    if (!ac || ac.hidden) return;
    if (e.target.closest?.('#cmdac, #cmd, #cmdline')) return;
    ac.hidden = true; acIndex = -1;
  }, true);
  // The line is "engaged" once the operator clicks or types in it. Until then (a tile click filled and focused it)
  // Up/Down change the selected level (Q.levelNudge, edit.js); after, they walk the history (app.js).
  Q.cmdEngaged = false;
  inp.addEventListener('pointerdown', () => { Q.cmdEngaged = true; });
  inp.addEventListener('blur', () => { Q.cmdEngaged = false; });
  // Runs before app.js (capture): level arrows, chips, help, and blocked Enter.
  inp.addEventListener('keydown', e => {
    const arrow = e.key === 'ArrowUp' ? 1 : e.key === 'ArrowDown' ? -1 : 0;
    if (arrow && !Q.cmdEngaged && !e.ctrlKey && !e.metaKey && !e.altKey && Q.levelNudge?.(arrow)) {
      e.preventDefault(); e.stopImmediatePropagation();
      return;
    }
    if (!arrow && !['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) Q.cmdEngaged = true;
    if (e.key === 'F1') { e.preventDefault(); e.stopImmediatePropagation(); openHelp(); return; }
    if (e.key === '?') {
      e.preventDefault(); e.stopImmediatePropagation();
      const words = inp.value.trim().split(/\s+/).filter(Boolean);
      const known = w => { const u = w.toUpperCase(), m = ALIAS[u] || u; return findTopic(m) ? m : (findTopic(u) ? u : null); };
      openHelp(words.map(known).find(Boolean) || '');
      return;
    }
    const ac = acEl();
    const chipsOpen = ac && !ac.hidden && acButtons().length;
    // Empty line or history browse: never steal Up/Down from app.js command history.
    const histArrows = Q.cmdHistNav || !String(inp.value || '').trim();
    if (chipsOpen && !histArrows && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      e.preventDefault(); e.stopImmediatePropagation();
      const n = acButtons().length;
      const down = e.key === 'ArrowDown';
      acIndex = !acArrowed || acIndex < 0 ? (down ? 0 : n - 1) : down ? (acIndex + 1) % n : (acIndex <= 0 ? n - 1 : acIndex - 1);
      acArrowed = true;
      paintAcSel();
      return;
    }
    // Tab walks the highlight down the open list (Shift+Tab up), like the arrows. It never fills or runs;
    // Enter fills the highlighted chip, a second Enter runs the line.
    if (chipsOpen && e.key === 'Tab' && !e.altKey && !e.metaKey && !e.ctrlKey) {
      e.preventDefault(); e.stopImmediatePropagation();
      const n = acButtons().length, down = !e.shiftKey;
      acIndex = !acArrowed || acIndex < 0 ? (down ? 0 : n - 1) : down ? (acIndex + 1) % n : (acIndex <= 0 ? n - 1 : acIndex - 1);
      acArrowed = true;
      paintAcSel();
      return;
    }
    // Tab on an empty line types TAB (as on Eos: Tab, a number, Enter). With text on the line it is left alone.
    if (e.key === 'Tab' && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey && !inp.value) {
      e.preventDefault(); e.stopImmediatePropagation();
      inp.value = 'TAB '; inp.dispatchEvent(new Event('input'));
      return;
    }
    if (e.key === 'Escape' && armed != null) { armed = null; paint(); }
    if (e.key !== 'Enter') return;
    // A chip highlighted with Tab / arrows: Enter puts it on the line and stops (page chips too: TAB n).
    // The next Enter, with nothing highlighted, sends the line.
    const hot = chipsOpen && acArrowed && acIndex >= 0 ? acButtons()[acIndex] : null;
    if (hot) { e.preventDefault(); e.stopImmediatePropagation(); acceptAc(acIndex); return; }
    const r = Q.check(inp.value);
    if (r.state === 'error' || r.state === 'incomplete') {
      e.preventDefault(); e.stopImmediatePropagation();
      inp.classList.remove('shake'); void inp.offsetWidth; inp.classList.add('shake');
      held = true;
      if (r.state === 'incomplete') { hint.className = 'm incomplete'; hint.textContent = `… ${r.message}`; hint.title = r.message; }
      return;
    }
    if (r.state === 'ok' && r.help != null) { e.preventDefault(); e.stopImmediatePropagation(); openHelp(r.topic || ''); inp.value = ''; paint(); }
    if (r.state === 'ok' && r.confirm && armed !== inp.value) {
      e.preventDefault(); e.stopImmediatePropagation();
      armed = inp.value; held = true;
      paint();
      return;
    }
    armed = null;
  }, true);
  // After app.js clears or recalls the line.
  inp.addEventListener('keyup', e => { if (e.key === 'Enter' && held) { held = false; return; } if (['Enter', 'ArrowUp', 'ArrowDown', 'Escape', 'Backspace'].includes(e.key)) paint(); });
  paint();
}
new MutationObserver(wire).observe(document.body, { childList: true, subtree: true });
wire();

// Typing from anywhere on a page goes to the command line (v2 panel rule).
document.addEventListener('keydown', e => {
  if (e.key === 'F1') { e.preventDefault(); openHelp(); return; }
  if (e.defaultPrevented) return;
  const t = e.target;
  const inField = t && t.closest?.('input, textarea, select, [contenteditable], dialog');
  // Ctrl+Alt+F FULL SCREEN, Ctrl+Alt+= / Ctrl+Alt+- SIZE larger / smaller, Ctrl+Alt+0 SIZE DEFAULT (HELP > KEYS).
  // Matched on e.code so the keyboard layout does not matter.
  if (e.ctrlKey && e.altKey && !e.metaKey && !inField) {
    const c = e.code;
    if (c === 'KeyF' && !Q.phone) { e.preventDefault(); Q.setFull?.(!Q.full); return; }
    const dir = { Equal: 1, NumpadAdd: 1, Minus: -1, NumpadSubtract: -1 }[c];
    if (dir) { e.preventDefault(); Q.stepDensity?.(dir); return; }
    if (c === 'Digit0' || c === 'Numpad0') { e.preventDefault(); Q.setDensity?.(null); return; }
  }
  // Ctrl+Z undo, Ctrl+Y / Ctrl+Shift+Z redo (show edits only). Fields keep their own undo.
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !inField) {
    const k = e.key.toLowerCase();
    if (k === 'z' || k === 'y') { e.preventDefault(); Q.send({ op: k === 'y' || e.shiftKey ? 'redo' : 'undo' }); }
    return;
  }
  if (e.ctrlKey || e.metaKey || e.altKey || inField) return;
  if (e.key === 'Delete') { const pg = Q.pages[Q.page]; if (pg?.del) { e.preventDefault(); pg.del(); } return; }
  if (e.key === 'Escape') { closeHelp(); return; }
  // Tab with nothing focused: TAB n on the command line (same as Tab on its empty line).
  if (e.key === 'Tab' && !e.shiftKey && (t === document.body || !t)) {
    const inp = $('#cmdline');
    if (inp && !inp.value && !document.querySelector('dialog[open]')) { e.preventDefault(); inp.focus(); inp.value = 'TAB '; inp.dispatchEvent(new Event('input')); Q.cmdEngaged = true; }
    return;
  }
  if (e.key.length !== 1 || e.key === ' ') return;
  const inp = $('#cmdline');
  if (!inp) return;
  if (e.key === '?' && !inp.value) { e.preventDefault(); openHelp(); return; }
  inp.focus();
  Q.cmdEngaged = true;
});

// ---------- TAB as a modifier (Eos): hold TAB, type the page number, release = jump ----------
// Hold TAB and type 22: jumps to page 22 on release, nothing is posted to the command line. TAB pressed and
// released alone still types "TAB " on the line. Only on an empty line or with nothing focused.
{
  let held = false, digits = '';
  const idle = e => {
    if (document.querySelector('dialog[open]')) return false;
    const t = e.target, inp = $('#cmdline');
    return t === document.body || !t || t === document.documentElement || (t === inp && !inp.value);
  };
  addEventListener('keydown', e => {
    if (e.key === 'Tab' && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey && (held || idle(e))) {
      e.preventDefault(); e.stopImmediatePropagation();
      if (!held) { held = true; digits = ''; }
      return;
    }
    if (held && /^[0-9]$/.test(e.key) && !e.altKey && !e.metaKey && !e.ctrlKey) {
      e.preventDefault(); e.stopImmediatePropagation();
      if (digits.length < 4) digits += e.key;
    }
  }, true);
  addEventListener('keyup', e => {
    if (e.key !== 'Tab' || !held) return;
    held = false;
    const n = digits; digits = '';
    if (n) { Q.line(`TAB ${n}`, {}, { quiet: true }); return; }
    const inp = $('#cmdline');
    if (inp && !inp.value && !document.querySelector('dialog[open]')) { inp.focus(); inp.value = 'TAB '; inp.dispatchEvent(new Event('input')); Q.cmdEngaged = true; }
  }, true);
  addEventListener('blur', () => { held = false; digits = ''; });
}

// ---------- help panel ----------
let panel = null;
function closeHelp() { panel?.close(); }
function openHelp(word = '') {
  if (!panel) {
    panel = h('dialog', { id: 'help' });
    panel.addEventListener('click', e => { if (e.target === panel) panel.close(); });
    document.body.append(panel);
  }
  const find = h('input', { class: 'm', placeholder: 'TOPIC OR WORD: TAKE, FX, AT, SAFE…', value: word, autocomplete: 'off', spellcheck: 'false' });
  const body = h('div', { class: 'helpbody' });
  const topic = t => h('section', { 'data-t': t.id },
    h('h3', {}, t.title.toUpperCase()),
    h('pre', { class: 'm' }, t.syntax.join('\n')),
    h('table', { class: 't' }, t.examples.map(([l, d]) => h('tr', {},
      h('td', {}, h('button', { class: 'ex m', title: 'Copy to command line', onclick: () => { const i = $('#cmdline'); panel.close(); if (i) { i.value = l; i.dispatchEvent(new Event('input')); i.focus(); } } }, l)),
      h('td', { class: 'dim' }, d)))),
    t.notes ? h('p', { class: 'dim' }, t.notes) : null);
  const catalogSection = (rows) => h('section', { class: 'helpcatalog' },
    h('h3', {}, 'ALL COMMANDS'),
    h('p', { class: 'dim m' }, 'Spreadsheet of every syntax line. Tap a command to put it on the line.'),
    h('div', { class: 'helpsheet-wrap' },
      h('table', { class: 't helpsheet' },
        h('thead', {}, h('tr', {}, h('th', {}, 'COMMAND'), h('th', {}, 'TOPIC'), h('th', {}, 'EXAMPLE'), h('th', {}, 'MEANING'))),
        h('tbody', {}, rows.map(r => h('tr', {},
          h('td', {}, h('button', { class: 'ex m', title: r.example ? `Copy example: ${r.example}` : r.command, onclick: () => {
            const i = $('#cmdline'); panel.close(); if (!i) return;
            i.value = r.example || r.command; i.dispatchEvent(new Event('input')); i.focus();
          } }, r.command)),
          h('td', { class: 'dim' }, r.topic),
          h('td', { class: 'm' }, r.example || '—'),
          h('td', { class: 'dim' }, r.meaning || '')))))));
  const show = () => {
    const w = find.value.trim();
    const hit = w ? findTopic(w) : null;
    const all = [...TOPICS, ...(Q.helpTopics || [])], own = w && (Q.helpTopics || []).filter(t => t.words.includes(w.toUpperCase()));
    const list = hit ? [hit, ...own] : w ? all.filter(t => (t.title + ' ' + t.words.join(' ') + ' ' + t.syntax.join(' ')).toUpperCase().includes(w.toUpperCase())) : all;
    const catalog = commandCatalog().filter(r => r.kind === 'command');
    const filteredCatalog = !w ? catalog : catalog.filter(r => `${r.command} ${r.topic} ${r.example} ${r.meaning}`.toUpperCase().includes(w.toUpperCase()));
    Q.put(body,
      filteredCatalog.length ? catalogSection(filteredCatalog) : null,
      ...(list.length ? list.map(topic) : filteredCatalog.length ? [] : [h('p', { class: 'dim m' }, `NO HELP FOR ${w.toUpperCase()}`)]),
      !w ? h('section', {}, h('h3', {}, 'SHORT FORMS'), h('table', { class: 't' }, SHORT.map(([a, b]) => h('tr', {}, h('td', { class: 'm' }, a), h('td', { class: 'dim' }, b))))) : null,
      !w ? h('section', {}, h('h3', {}, 'KEYS'), h('table', { class: 't' }, KEYS.map(([a, b]) => h('tr', {}, h('td', { class: 'm' }, a), h('td', { class: 'dim' }, b))))) : null);
  };
  find.addEventListener('input', show);
  find.addEventListener('keydown', e => { if (e.key === 'Escape' && find.value) { e.preventDefault(); find.value = ''; show(); } });
  panel.replaceChildren(
    h('div', { class: 'helphd' }, h('b', {}, 'HELP'), find,
      h('a', { href: '/help', target: '_blank', class: 'navlink' }, 'PRINT CHEAT SHEET'),
      h('a', { href: '/help.csv', download: 'qlx-commands.csv', class: 'navlink' }, 'DOWNLOAD CSV'),
      h('button', { onclick: () => panel.close() }, 'CLOSE')),
    body);
  show();
  if (!panel.open) panel.showModal();
  if (!Q.touch) find.focus();   // on a tablet the keyboard would cover the help; tap the box to search
}
Q.help = openHelp;
