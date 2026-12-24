// SHOW page: RESTORE PART. Bring chosen sections of another show (HISTORY copy, BACKUP, file) into the live one.
// Read the source, tick sections, MERGE or REPLACE per section, untick single items, review, APPLY. A copy of the live
// show goes to HISTORY first; UNDO steps back one apply. Calls: /api/part/read, /api/part/review, /api/part/apply.
// Command line: RESTORE <parts|ALL> [FROM HISTORY n|BACKUP n|FILE] [MERGE|REPLACE] [SOURCE|LIVE|RENAME] [WITH DEPS], then APPLY
// or CANCEL. EXPORT PART <parts> writes the live show's parts to a file.
// RENAME (MERGE of LOOKS, OVERLAYS, FX, PALETTES): the live item stays, the source copy comes in under a free id.
(() => {
  const Q = window.QLX;
  if (!Q) return;
  const { h } = Q;
  const U = s => String(s ?? '').toUpperCase();
  const SECT = [['spaces', 'SPACES'], ['profiles', 'FIXTURE TYPES'], ['fixtures', 'PATCH'], ['groups', 'GROUPS'], ['presets', 'PALETTES'], ['looks', 'LOOKS'],
    ['overlays', 'OVERLAYS'], ['effects', 'FX'], ['triggers', 'TRIGGERS'], ['kiosks', 'KIOSKS'], ['decks', 'DECKS']];
  const WORD = { SPACES: 'spaces', TYPES: 'profiles', PROFILES: 'profiles', PATCH: 'fixtures', FIXTURES: 'fixtures', GROUPS: 'groups', PALETTES: 'presets', PRESETS: 'presets',
    LOOKS: 'looks', CUES: 'looks', OVERLAYS: 'overlays', FX: 'effects', EFFECTS: 'effects', TRIGGERS: 'triggers', KIOSKS: 'kiosks', DECKS: 'decks' };
  const RENAMEABLE = ['looks', 'overlays', 'effects', 'presets'];
  let live = null; // the open dialog's controller, for APPLY / CANCEL from the command line

  const readFile = file => new Promise((ok, bad) => { const r = new FileReader(); r.onload = () => ok(String(r.result).replace(/^data:[^,]*,/, '')); r.onerror = () => bad(r.error); r.readAsDataURL(file); });
  const pickFile = () => new Promise(res => {
    const i = h('input', { type: 'file', accept: '.json,.qlx.json,application/json', hidden: true });
    i.onchange = () => res(i.files[0] || null); i.oncancel = () => res(null);
    document.body.append(i); i.click(); setTimeout(() => i.remove(), 60000);
  });

  // src: { from: 'history'|'backup', file } or { from: 'file' } (opens the file picker) or { from:'file', data, name }.
  // pre: { sections: [ids], mode, conflict } from the command line.
  async function open(src, pre = {}) {
    const body = { ...src };
    if (src.from === 'file' && !src.data) {
      const f = await pickFile();
      if (!f) return null;
      body.name = f.name; body.data = await readFile(f);
    }
    const r = await Q.call('POST', '/api/part/read', body);
    Q.actionResult?.('READ SOURCE', r);
    if (!r.ok) { Q.toast(r.message || 'CAN\'T READ THAT SOURCE', true); return null; }
    const st = {}; // per section: { on, replace, liveWins, skip:Set }
    for (const [id] of SECT) st[id] = { on: (pre.sections || []).includes(id), replace: pre.mode === 'replace', liveWins: pre.conflict === 'live', rename: pre.conflict === 'rename' && RENAMEABLE.includes(id) && pre.mode !== 'replace', skip: new Set(), open: false };
    let review = null, busy = false, seq = 0;
    const d = h('dialog', { class: 'show-io part-io', 'aria-label': 'Restore part' });
    const parts = () => SECT.filter(([id]) => st[id].on).map(([id]) => ({ section: id, mode: st[id].replace ? 'replace' : 'merge', conflict: st[id].rename && !st[id].replace ? 'rename' : st[id].liveWins ? 'live' : 'source', skip: [...st[id].skip] }));
    const refresh = async () => {
      const mine = ++seq;
      if (!parts().length) { review = null; draw(); return; }
      const v = await Q.call('POST', '/api/part/review', { id: r.id, parts: parts() });
      if (mine !== seq) return;
      review = v.ok ? v.review : { errorCount: 1, errors: [v.message || 'REFUSED'], sections: {} };
      draw();
    };
    const changes = () => Object.values(review?.sections || {}).reduce((a, x) => a + x.counts.added + x.counts.changed + x.counts.removed, 0);
    const apply = async () => {
      if (busy || !parts().length) return;
      if (review?.errorCount) return Q.toast(review.errors?.[0] || 'THE SHOW WOULDN\'T LOAD', true);
      if (!changes()) return Q.toast('NOTHING WOULD CHANGE', true);
      const n = changes();
      if (!await Q.confirm(`RESTORE ${parts().map(p => U(SECT.find(s => s[0] === p.section)[1])).join(', ')} FROM ${U(r.name)}: ${n} CHANGE${n === 1 ? '' : 'S'}. CURRENT SHOW SAVED TO HISTORY. UNDO STEPS BACK.`, 'APPLY', parts().some(p => p.mode === 'replace'))) return;
      busy = true; draw();
      const a = await Q.call('POST', '/api/part/apply', { id: r.id, parts: parts() });
      busy = false;
      Q.actionResult?.('RESTORE PART', a);
      if (!a.ok) { Q.toast(a.message || 'REFUSED', true); if (a.review) review = a.review; draw(); return; }
      Q.toast(a.message || 'RESTORED'); Q.doc = null; close();
      Q.go?.(Q.page);
    };
    const close = () => { live = null; d.close(); };
    const itemList = (id, o) => {
      const s = st[id];
      const ids = [...(o.added || []).map(x => [x, 'NEW']), ...(o.changed || []).map(x => [x, 'CHG']), ...(s.replace ? (o.liveOnly || []).map(x => [x, 'DEL']) : [])];
      return h('tr', {}, h('td', { colspan: 6 }, h('div', { class: 'histlist', style: { maxHeight: '180px', overflow: 'auto' } }, ids.length ? ids.map(([x, k]) =>
        h('label', { class: 'm', style: { display: 'block' } }, h('input', { type: 'checkbox', checked: !s.skip.has(x), onchange: e => { e.target.checked ? s.skip.delete(x) : s.skip.add(x); refresh(); } }),
          ` ${k} ${U(x)}`)) : h('span', { class: 'dim m' }, 'NOTHING TO PICK'))));
    };
    function draw() {
      const secs = r.sections || {};
      const rows = SECT.filter(([id]) => secs[id]).flatMap(([id, label]) => {
        const o = secs[id], s = st[id], c = review?.sections?.[id]?.counts;
        const main = h('tr', { class: s.on ? 'named' : '' },
          h('td', {}, h('input', { type: 'checkbox', class: 'pick', 'aria-label': label, checked: s.on, onchange: e => { s.on = e.target.checked; refresh(); } })),
          h('td', { class: 'rowname' }, label),
          h('td', { class: 'dim m' }, `${o.source} IN SOURCE · ${o.live} LIVE`),
          h('td', { class: 'm' }, `NEW ${o.added.length} · CHG ${o.changed.length} · LIVE ONLY ${o.liveOnly.length}`),
          h('td', {}, s.on ? [
            h('select', { 'aria-label': `${label} mode`, onchange: e => { s.replace = e.target.value === 'replace'; refresh(); } }, h('option', { value: 'merge', selected: !s.replace }, 'MERGE'), h('option', { value: 'replace', selected: s.replace }, 'REPLACE')),
            h('select', { 'aria-label': `${label} on collision`, onchange: e => { s.liveWins = e.target.value === 'live'; s.rename = e.target.value === 'rename'; refresh(); } },
              h('option', { value: 'source', selected: !s.liveWins && !s.rename }, 'SOURCE WINS'), h('option', { value: 'live', selected: s.liveWins && !s.rename }, 'LIVE WINS'),
              RENAMEABLE.includes(id) && !s.replace ? h('option', { value: 'rename', selected: s.rename && !s.replace, title: 'Keep the live item; the source copy comes in under a free id' }, 'KEEP BOTH (RENAME)') : null)] : null),
          h('td', {}, s.on ? h('button', { onclick: () => { s.open = !s.open; draw(); } }, s.open ? 'HIDE' : 'ITEMS') : null));
        const after = s.on && c ? h('tr', {}, h('td', {}), h('td', { colspan: 5, class: 'm' }, `RESULT: +${c.added} ~${c.changed} −${c.removed}`)) : null;
        return [main, after, s.on && s.open ? itemList(id, o) : null].filter(Boolean);
      });
      const needs = (review?.needs || []).filter(x => !st[x].on);
      const needBtn = review?.errorCount && needs.length ? h('button', { type: 'button', onclick: () => { for (const x of needs) { Object.assign(st[x], { on: true, replace: false, liveWins: true, rename: false }); } refresh(); } }, `ADD NEEDED: ${needs.map(x => U(SECT.find(y => y[0] === x)[1])).join(', ')}`) : null;
      const hints = review?.hints?.length ? h('div', { class: 'dim m' }, ...review.hints.slice(0, 5).map(x => h('div', {}, U(x)))) : null;
      const errs = review?.errorCount ? h('div', { class: 'warn m', role: 'alert' }, ...(review.errors || []).slice(0, 5).map(e => h('div', {}, U(e)))) : null;
      const warns = review?.warningCount ? h('div', { class: 'dim m' }, ...(review.warnings || []).slice(0, 3).map(e => h('div', {}, U(e)))) : null;
      d.replaceChildren(
        h('div', { class: 'hd' }, 'RESTORE PART'),
        h('p', { class: 'm' }, `SOURCE ${U(r.name)}${r.show ? ` · ${U(r.show)}` : ''}`),
        h('p', { class: 'dim m' }, 'TICK PARTS. MERGE ADDS AND UPDATES. REPLACE MAKES THE PART MATCH THE SOURCE. KEEP BOTH: LIVE ITEM STAYS, SOURCE COPY GETS A NEW ID. UNTICKED PARTS STAY AS THEY ARE.'),
        h('table', { class: 't ioexp' }, rows.length ? rows : h('tr', {}, h('td', { class: 'dim m' }, 'SOURCE HAS NO PARTS'))),
        ...[errs, hints, needBtn, warns].filter(Boolean),
        h('menu', {},
          h('button', { type: 'button', class: 'act on', disabled: busy || !parts().length || !!review?.errorCount || !changes(), onclick: apply }, busy ? 'WORKING…' : 'APPLY'),
          h('button', { type: 'button', onclick: close }, 'CANCEL')));
    }
    d.onclose = () => { live = null; d.remove(); };
    document.body.append(d); draw(); d.showModal();
    live = { apply, close, summary: () => (review ? `${changes()} CHANGE${changes() === 1 ? '' : 'S'}${review.errorCount ? ` · ${U(review.errors?.[0] || 'REFUSED')}` : ''}` : 'NO PARTS PICKED') };
    if (parts().length) await refresh();
    if (pre.deps && review?.needs?.length) { for (const x of review.needs) Object.assign(st[x], { on: true, replace: false, liveWins: true, rename: false }); await refresh(); }
    return live;
  }

  // RESTORE PATCH, LOOKS FROM HISTORY 2 REPLACE LIVE · APPLY · CANCEL
  async function line(text) {
    const w = String(text || '').trim().toUpperCase().replace(/\s+/g, ' ');
    if (live && (w === 'APPLY' || w === 'CANCEL')) { const l = live; if (w === 'APPLY') await l.apply(); else l.close(); return { ok: true, echo: w }; }
    const ex = /^EXPORT PART(?: (.*))?$/.exec(w);
    if (ex) {
      const words = (ex[1] || '').split(/[\s,]+/).filter(Boolean);
      const sel = words.includes('ALL') ? SECT.map(x => x[0]) : words.map(x => WORD[x]);
      if (!words.length) { exportPart(); return { ok: true, echo: w }; }
      if (sel.some(x => !x)) return { ok: false, echo: w, message: `UNKNOWN PART ${words.find(x => !WORD[x])}` };
      exportPart(sel);
      return { ok: true, echo: w };
    }
    const m = /^RESTORE(?: PART)? ?(.*)$/.exec(w);
    if (!m) return null;
    const echo = w;
    let rest = m[1], from = 'history', n = 1, mode = 'merge', conflict = 'source';
    const f = /\bFROM (HISTORY|BACKUP|FILE)(?: (\d+))?\b/.exec(rest);
    if (f) { from = f[1].toLowerCase(); n = f[2] ? Number(f[2]) : 1; rest = rest.replace(f[0], ' '); }
    if (/\bREPLACE\b/.test(rest)) { mode = 'replace'; rest = rest.replace(/\bREPLACE\b/, ' '); }
    rest = rest.replace(/\bMERGE\b/, ' ');
    if (/\bLIVE\b/.test(rest)) { conflict = 'live'; rest = rest.replace(/\bLIVE\b/, ' '); }
    if (/\bRENAME\b/.test(rest)) { conflict = 'rename'; rest = rest.replace(/\bRENAME\b/, ' '); }
    let deps = false;
    if (/\bWITH DEPS\b/.test(rest)) { deps = true; rest = rest.replace(/\bWITH DEPS\b/, ' '); }
    rest = rest.replace(/\bSOURCE\b/, ' ');
    const words = rest.split(/[\s,]+/).filter(Boolean);
    const sections = words.includes('ALL') ? SECT.map(s => s[0]) : words.map(x => WORD[x]);
    if (!f && !words.length) { if (Q.page !== 'show') await Q.go('show'); return { ok: true, echo, message: 'RESTORE <PARTS> FROM HISTORY n | BACKUP n | FILE' }; }
    if (sections.some(x => !x)) return { ok: false, echo, message: `UNKNOWN PART ${words.find(x => !WORD[x]) || ''}. PARTS: PATCH GROUPS PALETTES LOOKS OVERLAYS FX TRIGGERS KIOSKS DECKS SPACES TYPES ALL` };
    if (Q.page !== 'show') await Q.go('show');
    let src = { from };
    if (from !== 'file') {
      const list = from === 'history' ? (await Q.call('GET', '/api/show/history')).items : (await Q.call('GET', '/api/backup')).items;
      const x = (list || [])[n - 1];
      if (!x) return { ok: false, echo, message: `NO ${U(from)} ${n}` };
      src = { from, file: x.file };
    }
    const l = await open(src, { sections, mode, conflict, deps });
    return l ? { ok: true, echo, message: `${l.summary()} · APPLY OR CANCEL` } : { ok: false, echo, message: 'NO SOURCE' };
  }

  // EXPORT PART: the live show's chosen sections alone, as a show file RESTORE PART reads.
  function exportPart(pre) {
    const on = new Set(pre || []);
    const d = h('dialog', { class: 'show-io', 'aria-label': 'Export part' });
    const boxes = SECT.map(([id, label]) => h('label', { class: 'm', style: { display: 'block' } }, h('input', { type: 'checkbox', checked: on.has(id), onchange: e => { e.target.checked ? on.add(id) : on.delete(id); } }), ` ${label}`));
    const go = () => {
      if (!on.size) return Q.toast('PICK PARTS TO EXPORT', true);
      const parts = SECT.map(x => x[0]).filter(x => on.has(x)).join(',');
      d.close();
      Q.files.save({ what: 'EXPORT PART', name: `part-${parts.replace(/,/g, '-')}.qlx.json`, url: `/api/part/export?parts=${parts}`, copied: true });
    };
    d.append(h('div', { class: 'hd' }, 'EXPORT PART'), h('p', { class: 'dim m' }, 'THE LIVE SHOW\'S CHOSEN PARTS AS A SHOW FILE. RESTORE PART READS IT.'), ...boxes,
      h('menu', {}, h('button', { type: 'button', class: 'act on', onclick: go }, 'EXPORT'), h('button', { type: 'button', onclick: () => d.close() }, 'CANCEL')));
    d.onclose = () => d.remove(); document.body.append(d); d.showModal();
  }

  Q.part = { open, line, exportPart };
})();
