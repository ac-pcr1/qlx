// SHOW page: RESTORE PART. Chosen parts of a HISTORY copy, a BACKUP or a show file go into the live show
// (docs/design/part-restore.md). The server reads, checks and applies (/api/part/*); this draws what it answers and
// sends the picks. The picks live here, so a page change or a redraw keeps them until APPLY or CANCEL.
//
// Command line, the same actions:
//   RESTORE <PART>[,<PART>] FROM <HISTORY n|BACKUP n|FILE [name]> [MERGE|REPLACE] [KEEP|SOURCE|RENAME] [NODEPS]
//   then RESTORE ADD|DROP|MERGE|REPLACE <PART> · RESTORE KEEP|SOURCE|RENAME <PART> [id] · RESTORE DEPS ON|OFF
//   APPLY (APPLY! skips the question) · CANCEL · PAGE RESTORE · EXPORT PART [<PART>[,<PART>]]
//
// EXPORT PART writes chosen parts of the live show, and what they point at, to a show file this panel reads.
(() => {
  const Q = window.QLX;
  if (!Q) return;
  const { h } = Q;
  const U = s => String(s ?? '').toUpperCase();
  const PARTS = [['spaces', 'SPACES'], ['profiles', 'PROFILES'], ['fixtures', 'PATCH'], ['groups', 'GROUPS'], ['presets', 'PALETTES'],
    ['looks', 'LOOKS'], ['overlays', 'OVERLAYS'], ['effects', 'FX'], ['triggers', 'TRIGGERS'], ['kiosks', 'KIOSKS'], ['decks', 'DECKS']];
  const ALSO = { FIXTURES: 'fixtures', PRESETS: 'presets', EFFECTS: 'effects' };
  const partId = w => PARTS.find(p => p[1] === U(w))?.[0] || ALSO[U(w)] || null;
  const word = id => PARTS.find(p => p[0] === id)?.[1] || U(id);
  const NO_RENAME = ['spaces', 'triggers'];
  const CLASH = { source: 'SOURCE WINS', live: 'LIVE WINS', rename: 'RENAME' };
  const when = t => (t ? new Date(t).toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' }) : '—');

  let src = null;    // { token, label, show, sections }
  let picks = {};    // part -> { on, mode, conflict }
  let items = {};    // part -> { id: choice }
  let deps = true;
  let view = null;   // the server's review of the picks
  let done = '';     // what the last APPLY said
  let busy = false;
  let sources = null; // { history: [..], backup: [..] }
  let el = null;
  let asked = 0;

  const pick = id => (picks[id] ||= { on: false, mode: 'merge', conflict: 'source' });
  const ticked = () => PARTS.map(p => p[0]).filter(id => picks[id]?.on);
  const body = () => ({
    sections: Object.fromEntries(ticked().map(id => [id, { mode: picks[id].mode, conflict: picks[id].conflict }])),
    items: Object.fromEntries(Object.entries(items).filter(([id]) => picks[id]?.on)),
    deps,
  });

  async function loadSources() {
    const [hist, backup] = await Promise.all([Q.call('GET', '/api/show/history'), Q.call('GET', '/api/backup')]);
    sources = {
      history: [...(hist.items || [])].sort((a, b) => (b.at || 0) - (a.at || 0)).map(x => ({ file: x.file, text: `${when(x.at)} · ${U(x.why)}${x.show ? ` · ${U(x.show)}` : ''}` })),
      backup: (backup.items || []).map(x => ({ file: x.file, text: `${when(x.at)} · ${U(x.why)}` })),
    };
  }

  function clear() { src = null; picks = {}; items = {}; deps = true; view = null; asked++; }

  // Read a source. Nothing in the live show changes.
  async function read(request) {
    busy = true; done = ''; draw();
    if (!sources && request.from !== 'file') await loadSources();
    const r = await Q.call('POST', '/api/part/read', request);
    busy = false;
    Q.actionResult('READ RESTORE SOURCE', r);
    if (!r.ok) { Q.toast(r.message || 'CAN\'T READ THAT', true); draw(); return r; }
    clear();
    // the header and the question name a copy by its time and reason, not by its file name
    const named = sources?.[request.from]?.find(x => x.file === request.file)?.text;
    src = { ...r, title: named ? `${U(request.from)} · ${named}` : U(r.label) };
    // a part file starts with what it was written for ticked
    for (const id of r.part || []) pick(id).on = true;
    draw();
    if (ticked().length) review();
    el?.scrollIntoView?.({ block: 'nearest' });
    return r;
  }

  async function review() {
    const n = ++asked;
    if (!src || !ticked().length) { view = null; draw(); return null; }
    const r = await Q.call('POST', '/api/part/review', { token: src.token, parts: body() });
    if (n !== asked) return null; // a later pick is on its way
    if (!r.ok) {
      Q.toast(r.message || 'REFUSED', true);
      if (/EXPIRED/.test(r.message || '')) clear(); else view = null;
    } else view = r;
    draw();
    return r;
  }

  // "LOOKS +2 ~1 · PATCH +4"
  const counts = v => PARTS.map(([id, name]) => {
    const c = v?.review?.sections?.[id]?.counts;
    if (!c) return null;
    const t = [c.added && `+${c.added}`, c.changed && `~${c.changed}`, c.removed && `-${c.removed}`].filter(Boolean).join(' ');
    return t ? `${name} ${t}` : null;
  }).filter(Boolean).join(' · ') || 'NO CHANGES';

  const outputLines = v => [
    ...(v.review.liveChanged || []).map(x => `${U(x.name || x.id)} IS UP AND CHANGES`),
    ...(v.review.output || []).map(o => (o.stops != null ? `U${o.universe} ${o.stops ? 'STOPS' : 'STARTS'} SENDING` : `U${o.universe} ${o.channels} CH CHANGE NOW`)),
  ];

  async function apply({ skip = false } = {}) {
    if (!src) return { ok: false, message: 'NOTHING STAGED' };
    const v = await review();
    if (!v?.ok) return v || { ok: false, message: 'PICK PARTS FIRST' };
    if (v.blocked) { Q.toast(v.blocked, true); return { ok: false, message: v.blocked }; }
    if (!v.changes) return { ok: false, message: 'NOTHING WOULD CHANGE' };
    if (!skip) {
      const move = v.needsConfirm ? ` ${outputLines(v).join(' · ')}.` : '';
      const ok = await Q.confirm(`PART RESTORE FROM ${src.title}: ${counts(v)}.${move} CURRENT SHOW COPIED TO HISTORY.`,
        v.needsConfirm ? 'APPLY · OUTPUT CHANGES' : 'APPLY', v.needsConfirm);
      if (!ok) return { ok: false, message: 'NOT APPLIED' };
    }
    busy = true; draw();
    const r = await Q.call('POST', '/api/part/apply', { token: src.token, parts: body(), confirmOutput: v.needsConfirm, expectedShow: v.expectedShow });
    busy = false;
    Q.actionResult('PART RESTORE', r);
    if (!r.ok) { Q.toast(r.message, true); await review(); return r; }
    Q.toast(r.message);
    clear(); done = r.message; sources = null; Q.doc = null;
    Q.render(true);
    return r;
  }

  function cancel() {
    if (!src) return;
    clear(); Q.feedback('PART RESTORE · CANCELLED'); draw();
  }

  function fromFile() {
    const chooser = h('input', { type: 'file', accept: '.json', style: { display: 'none' }, onchange: e => {
      const f = e.target.files?.[0];
      chooser.remove();
      if (!f) return;
      if (f.size > 55e6) return void Q.toast('FILE TOO BIG (55 MB MAX)', true);
      const rd = new FileReader();
      rd.onload = () => read({ from: 'file', name: f.name, data: String(rd.result).replace(/^data:[^,]*,/, '') });
      rd.onerror = () => Q.toast('CAN\'T READ THAT FILE', true);
      rd.readAsDataURL(f);
    } });
    document.body.append(chooser);
    chooser.click();
  }

  // ---------- export ----------
  const write = parts => Q.files.save({ what: 'EXPORT PART', name: '', url: `/api/part/export?parts=${parts.join(',')}` });

  async function exportDialog() {
    const doc = await Q.call('GET', '/api/show');
    const size = id => Object.entries(doc?.[id] || {}).filter(([k]) => !k.startsWith('_'))
      .reduce((n, [, v]) => n + (id === 'triggers' ? Object.keys(v || {}).filter(k => !k.startsWith('_')).length : 1), 0);
    const on = new Set();
    const go = h('button', { type: 'button', class: 'act on', disabled: true, onclick: () => { d.close(); write(PARTS.map(p => p[0]).filter(id => on.has(id))); } }, 'EXPORT');
    const d = h('dialog', { class: 'show-io part-export', 'aria-label': 'Export part' },
      h('div', { class: 'hd' }, 'EXPORT PART'),
      h('p', { class: 'dim m' }, 'PARTS OF THE LIVE SHOW AS A SHOW FILE, WITH WHAT THEY POINT AT. RESTORE PART LOADS IT.'),
      PARTS.filter(([id]) => size(id)).map(([id, name]) => h('label', { class: 'chk' },
        h('input', { type: 'checkbox', onchange: e => { e.target.checked ? on.add(id) : on.delete(id); go.disabled = !on.size; } }), ` ${name} · ${size(id)}`)),
      h('menu', {}, go, h('button', { type: 'button', onclick: () => d.close() }, 'CANCEL')));
    d.onclose = () => d.remove();
    document.body.append(d);
    d.showModal();
  }

  // ---------- drawing ----------
  const select = (value, options, onchange, label) => h('select', { class: 'm', 'aria-label': label, onchange: e => onchange(e.target.value) },
    options.map(([v, t]) => h('option', { value: v, selected: v === value }, t)));

  function sourceRow() {
    const list = kind => {
      const rows = sources?.[kind] || [];
      const name = kind === 'history' ? 'HISTORY' : 'BACKUP';
      return select('', [['', `FROM ${name}…`], ...rows.map((x, i) => [x.file, `${name} ${i + 1} · ${x.text}`])], file => { if (file) read({ from: kind, file }); }, `Restore parts from ${name}`);
    };
    return h('div', { class: 'row', style: { gap: '8px', flexWrap: 'wrap', alignItems: 'center' } },
      list('history'), list('backup'), h('button', { class: 'act', disabled: busy, onclick: fromFile }, 'PART FROM FILE…'),
      h('button', { class: 'act', title: 'Parts of the live show to a file', onclick: exportDialog }, 'EXPORT PART…'));
  }

  function partsTable() {
    const rows = src.sections.filter(s => s.source || s.live);
    const c = id => view?.review?.sections?.[id]?.counts;
    const num = (id, k) => (picks[id]?.on && c(id) ? String(c(id)[k] || '·') : '·');
    return h('table', { class: 't imptab parttab' },
      h('tr', {}, ['', 'PART', 'IN SOURCE', 'IN LIVE', 'HOW', 'SAME ID, DIFFERENT', 'NEW', 'CHANGED', 'REMOVED'].map(t => h('th', {}, t))),
      rows.map(s => {
        const p = pick(s.id);
        const clash = Object.entries(CLASH).filter(([k]) => k !== 'rename' || !NO_RENAME.includes(s.id));
        return h('tr', { class: p.on ? '' : 'off' },
          h('td', {}, h('input', { type: 'checkbox', class: 'pick', 'aria-label': `Restore ${s.name}`, checked: p.on, onchange: e => { p.on = e.target.checked; review(); } })),
          h('td', { class: 'rowname' }, s.name, s.neededOnly && s.source ? h('span', { class: 'dim m' }, ' · NEEDED ONLY') : s.differs ? null : h('span', { class: 'dim m' }, ' · SAME')),
          h('td', { class: 'm' }, String(s.source)), h('td', { class: 'm' }, String(s.live)),
          h('td', {}, h('div', { class: 'seg' }, [['merge', 'MERGE', 'Add and update; keep what only the live show has'], ['replace', 'REPLACE', 'The part becomes the source\'s; live-only items are removed']]
            .map(([m, t, tip]) => h('button', { class: p.mode === m ? 'sel' : '', disabled: m === 'replace' && s.neededOnly, title: m === 'replace' && s.neededOnly ? 'This file holds only what its parts need' : tip,
              onclick: () => { p.mode = m; p.on = true; review(); } }, t)))),
          h('td', {}, select(p.conflict, clash, v => { p.conflict = v; p.on = true; review(); }, `${s.name}: same id, different content`)),
          h('td', { class: 'add' }, num(s.id, 'added')), h('td', { class: 'chg' }, num(s.id, 'changed')), h('td', { class: 'del' }, num(s.id, 'removed')));
      }));
  }

  function clashTable() {
    const list = view?.review?.collisions || [];
    if (!list.length) return null;
    return h('div', { class: 'histlist partclash' }, h('table', { class: 't' },
      h('tr', {}, ['PART', 'ID', 'NAME', 'DO', 'AS'].map(t => h('th', {}, t))),
      list.slice(0, 200).map(x => h('tr', {},
        h('td', {}, word(x.section)), h('td', { class: 'm' }, x.id), h('td', {}, U(x.name || '')),
        h('td', {}, select(x.choice, Object.entries(CLASH).filter(([k]) => k !== 'rename' || x.canRename), v => { (items[x.section] ||= {})[x.id] = v; review(); }, `${word(x.section)} ${x.id}`)),
        h('td', { class: 'm dim' }, x.newId || ''))),
      list.length > 200 ? h('tr', {}, h('td', { class: 'dim m', colspan: 5 }, `+${list.length - 200} MORE FOLLOW THE PART'S CHOICE`)) : null));
  }

  function notes() {
    const R = view.review;
    const line = (title, list, text, cls = 'dim m') => (list?.length
      ? h('div', { class: cls }, h('b', {}, `${title} `), list.slice(0, 8).map(text).join(' · ') + (list.length > 8 ? ` · +${list.length - 8}` : '')) : null);
    return [
      view.blocked ? h('div', { class: 'imperr' }, h('b', {}, view.blocked)) : null,
      view.needsConfirm ? h('div', { class: 'impwarn' }, outputLines(view).join(' · ')) : null,
      line('PATCH OVERLAP', R.overlaps, o => `${U(o.id)} ON ${U(o.with)} AT ${o.at}, ${o.free ? `FIRST FREE ${o.free}` : 'NO ROOM'}`, 'imperr m'),
      line('MISSING', R.missing, m => `${word(m.section)} ${U(m.id)} NEEDS ${word(m.needs)} ${U(m.ref)}${m.inSource ? ' (IN SOURCE)' : ''}`, 'impwarn m'),
      line('BROUGHT ALONG', R.included, x => `${word(x.section)} ${U(x.id)} FOR ${U(x.neededBy)}`),
      line('USES LIVE VERSION', R.liveUsed, x => `${word(x.section)} ${U(x.id)} (DIFFERS IN SOURCE)`),
      line('RENAMED', R.renamed, x => `${word(x.section)} ${U(x.from)} AS ${U(x.to)}`),
      line('NEW NUMBER', R.renumbered, x => `${word(x.section)} ${U(x.id)} ${x.from} AS ${x.to}`),
      line('KEPT LIVE (NO RENAME)', R.keptNames, x => `${word(x.section)} ${U(x.id)}`),
      line('NOT IN SOURCE, REPLACE EMPTIES IT', R.absent, x => word(x), 'impwarn m'),
      R.errorCount ? h('div', { class: 'imperr' }, (R.errors || []).slice(0, 6).map(e => h('div', { class: 'm' }, e))) : null,
      R.warningCount ? h('div', { class: 'dim m' }, `${R.warningCount} WARNING${R.warningCount > 1 ? 'S' : ''} (THE SHOW LOADS): ${(R.warnings || []).slice(0, 3).join(' · ')}`) : null,
    ];
  }

  function draw() {
    if (!el) return;
    const head = h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'RESTORE PART'),
      src ? h('span', { class: 'count' }, src.title) : null,
      busy ? h('span', { class: 'dim m' }, 'WORKING…') : null);
    if (!src) {
      el.replaceChildren(head, sourceRow(), done ? h('div', { class: 'row', style: { gap: '8px', alignItems: 'center', flexWrap: 'wrap' } },
        h('span', { class: 'm' }, done),
        h('button', { title: 'Undo the last show edit', onclick: async () => { const r = await Q.send({ op: 'undo' }); if (r.ok) { done = ''; Q.doc = null; Q.render(true); } } }, 'UNDO'),
        h('button', { onclick: () => { done = ''; draw(); } }, 'CLOSE')) : '');
      return;
    }
    const can = view && !view.blocked && view.changes > 0 && !busy;
    el.replaceChildren(head, partsTable(),
      h('label', { class: 'chk' }, h('input', { type: 'checkbox', checked: deps, onchange: e => { deps = e.target.checked; review(); } }), ' BRING WHAT RESTORED ITEMS NEED'),
      ...[...(view ? notes() : []), clashTable()].filter(Boolean),
      h('div', { class: 'row impgo' },
        h('button', { class: 'on', disabled: !can, onclick: () => apply() }, view?.needsConfirm ? 'APPLY · OUTPUT CHANGES' : 'APPLY'),
        h('button', { onclick: cancel }, 'CANCEL'),
        h('span', { class: 'dim m' }, !ticked().length ? 'TICK THE PARTS TO BRING IN' : view ? counts(view) : 'CHECKING…')));
  }

  Q.partPanel = () => {
    el = h('div', { class: 'panel showpart' });
    draw();
    // the live show may have changed since the picks were last checked
    if (src) review(); else loadSources().then(draw);
    return el;
  };

  // ---------- command line ----------
  const GRAMMAR = 'RESTORE <PART>[,<PART>] FROM HISTORY n | BACKUP n | FILE [name]  [MERGE|REPLACE] [KEEP|SOURCE|RENAME] [NODEPS]';
  const VERB = { ADD: 1, DROP: 1, MERGE: 1, REPLACE: 1, KEEP: 1, SOURCE: 1, RENAME: 1, DEPS: 1 };
  const OPTION = { MERGE: 1, REPLACE: 1, KEEP: 1, SOURCE: 1, RENAME: 1, NODEPS: 1 };
  const CHOICE = { KEEP: 'live', SOURCE: 'source', RENAME: 'rename' };

  // What a line means, or null when it is not a restore line (RESTORE PROGRAMMER belongs to the server's parser).
  function parse(text) {
    const t = String(text || '').trim().replace(/\s+/g, ' ');
    const w = t.split(' '), W = w.map(U);
    if (W.join(' ') === 'PAGE RESTORE') return { kind: 'page' };
    if (W[0] === 'EXPORT' && W[1] === 'PART') {
      const names = w.slice(2).join(' ').split(/[\s,]+/).filter(Boolean);
      const parts = names.map(partId);
      if (parts.includes(null)) return { kind: 'bad', message: `NO PART ${U(names[parts.indexOf(null)])}` };
      return { kind: 'export', parts };
    }
    if (src && W.length === 1 && (W[0] === 'APPLY' || W[0] === 'APPLY!')) return { kind: 'apply', skip: W[0] === 'APPLY!' };
    if (src && t.toUpperCase() === 'CANCEL') return { kind: 'cancel' };
    if (W[0] !== 'RESTORE' || W.length < 2) return null;
    const from = W.indexOf('FROM');
    if (from > 0) {
      const names = w.slice(1, from).join(' ').split(/[\s,]+/).filter(Boolean);
      if (!names.length) return { kind: 'bad', message: 'WHICH PART' };
      const parts = names.map(partId);
      if (parts.includes(null)) return { kind: 'bad', message: `NO PART ${U(names[parts.indexOf(null)])}` };
      const rest = w.slice(from + 1);
      const source = U(rest[0]);
      if (!['HISTORY', 'BACKUP', 'FILE'].includes(source)) return { kind: 'more', message: 'HISTORY n, BACKUP n OR FILE [name]' };
      let end = 1;
      while (end < rest.length && !OPTION[U(rest[end])]) end++;
      const ref = rest.slice(1, end).join(' ');
      if (source !== 'FILE' && !ref) return { kind: 'more', message: `${source} NUMBER (1 = NEWEST)` };
      const opts = rest.slice(end).map(U);
      if (opts.some(o => !OPTION[o])) return { kind: 'bad', message: GRAMMAR };
      return { kind: 'stage', parts, source: source.toLowerCase(), ref,
        mode: opts.includes('REPLACE') ? 'replace' : 'merge',
        conflict: CHOICE[opts.find(o => CHOICE[o])] || 'source', deps: !opts.includes('NODEPS') };
    }
    if (!VERB[W[1]]) {
      // RESTORE LOOKS … with no FROM yet
      return W.slice(1).join(' ').split(/[\s,]+/).filter(Boolean).some(partId) ? { kind: 'more', message: GRAMMAR } : null;
    }
    if (!src) return { kind: 'bad', message: GRAMMAR };
    if (W[1] === 'DEPS') return ['ON', 'OFF'].includes(W[2]) ? { kind: 'deps', on: W[2] === 'ON' } : { kind: 'more', message: 'ON OR OFF' };
    const part = partId(w[2]);
    if (!part) return { kind: w[2] ? 'bad' : 'more', message: w[2] ? `NO PART ${W[2]}` : 'WHICH PART' };
    const id = w.slice(3).join(' ');
    if (W[1] === 'ADD' || W[1] === 'DROP') return { kind: 'tick', part, on: W[1] === 'ADD' };
    if (W[1] === 'MERGE' || (W[1] === 'REPLACE' && !id)) return { kind: 'mode', part, mode: W[1].toLowerCase() };
    const choice = W[1] === 'REPLACE' ? 'source' : CHOICE[W[1]];
    if (choice === 'rename' && NO_RENAME.includes(part)) return { kind: 'bad', message: `${word(part)} CAN'T BE RENAMED` };
    return { kind: 'choice', part, choice, id };
  }

  // The live check as the line is typed: null leaves it to the server's parser.
  function check(text) {
    const p = parse(text);
    if (!p) return null;
    if (p.kind === 'bad') return { state: 'error', message: p.message };
    if (p.kind === 'more') return { state: 'incomplete', message: p.message };
    return { state: 'ok', echo: U(String(text).trim()) };
  }

  const show = async () => { if (Q.page !== 'show') await Q.go('show'); };
  async function run(p) {
    if (p.kind === 'page') { await show(); setTimeout(() => el?.scrollIntoView?.({ block: 'start' }), 100); return { ok: true }; }
    if (p.kind === 'bad' || p.kind === 'more') return { ok: false, message: p.message };
    if (p.kind === 'cancel') { cancel(); return { ok: true, message: 'CANCELLED' }; }
    if (p.kind === 'apply') return apply({ skip: p.skip });
    if (p.kind === 'export') {
      if (!p.parts.length) { exportDialog(); return { ok: true, message: 'TICK THE PARTS' }; }
      const r = await write([...new Set(p.parts)]);
      return { ok: r.ok, message: r.ok ? 'PART EXPORTED' : r.cancelled ? 'CANCELLED' : 'NOT EXPORTED' };
    }
    await show();
    if (p.kind === 'stage') {
      let request;
      if (p.source === 'file') {
        if (!p.ref) { fromFile(); return { ok: true, message: 'PICK THE FILE, THEN TICK PARTS' }; }
        request = { from: 'file', file: p.ref };
      } else {
        await loadSources();
        const list = sources[p.source];
        const x = /^\d+$/.test(p.ref) ? list[Number(p.ref) - 1] : list.find(r => U(r.file) === U(p.ref));
        if (!x) return { ok: false, message: `NO ${U(p.source)} ${U(p.ref)}` };
        request = { from: p.source, file: x.file };
      }
      const r = await read(request);
      if (!r.ok) return r;
      picks = {}; // the line says which parts, whatever the file was written for
      for (const id of p.parts) picks[id] = { on: true, mode: p.mode, conflict: p.conflict === 'rename' && NO_RENAME.includes(id) ? 'live' : p.conflict };
      deps = p.deps;
    }
    if (p.kind === 'deps') deps = p.on;
    if (p.kind === 'tick') pick(p.part).on = p.on;
    if (p.kind === 'mode') Object.assign(pick(p.part), { mode: p.mode, on: true });
    if (p.kind === 'choice') {
      if (p.id) {
        const hit = (view?.review?.collisions || []).find(x => x.section === p.part && U(x.id) === U(p.id));
        if (!hit) return { ok: false, message: `${word(p.part)} ${U(p.id)} HAS NO CLASH` };
        (items[p.part] ||= {})[hit.id] = p.choice;
      } else { Object.assign(pick(p.part), { conflict: p.choice, on: true }); delete items[p.part]; }
    }
    const v = await review();
    if (!v) return { ok: true, message: 'NOTHING TICKED' };
    if (!v.ok) return v;
    return { ok: true, message: `PREVIEW · ${counts(v)} · ${v.blocked || (v.needsConfirm ? 'OUTPUT CHANGES · APPLY OR CANCEL' : 'APPLY OR CANCEL')}` };
  }

  async function line(text) {
    const p = parse(text);
    if (!p) return null;
    const r = await run(p);
    const echo = U(String(text).trim());
    Q.showResult(echo, { ok: r.ok !== false, message: r.message || '' });
    return { ...r, echo, shown: true };
  }

  Q.part = { line, check, exportDialog, from: (from, file) => read({ from, file }) };
})();
