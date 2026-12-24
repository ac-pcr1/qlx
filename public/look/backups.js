// SHOW page: BACKUPS. Scheduled copies of the live show in their own folder, with retention and an optional second
// folder. A backup is a plain .qlx.json; RESTORE keeps the live show in HISTORY first. Calls: /api/backup*.
(() => {
  const Q = window.QLX;
  if (!Q) return;
  const { h } = Q;
  const U = s => String(s ?? '').toUpperCase();
  const fmtSize = n => (n > 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round((n || 0) / 1e3))} KB`);
  const when = t => (t ? new Date(t).toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' }) : '—');

  Q.backupsPanel = () => {
    const el = h('div', { class: 'panel showbackups' });
    let info = null, draft = null, busy = false;
    const load = async () => {
      info = await Q.call('GET', '/api/backup');
      const c = info.config || {};
      draft = { enabled: c.enabled !== false, intervalMin: c.intervalMin, keep: c.keep, keepDays: c.keepDays, dir: c.dir || '', copyTo: c.copyTo || '' };
      draw();
    };
    const num = (k, lim, step) => {
      const i = h('input', { class: 'm', type: 'number', min: lim?.[0], max: lim?.[1], value: draft[k] ?? '', style: { width: '9ch' } });
      i.oninput = () => { draft[k] = i.value === '' ? null : Number(i.value); };
      Q.dragNum?.(i, { min: lim?.[0], max: lim?.[1], step });
      return i;
    };
    const txt = (k, ph) => {
      const i = h('input', { class: 'm', value: draft[k] ?? '', placeholder: ph, style: { width: '36ch' } });
      i.oninput = () => { draft[k] = i.value.trim(); };
      return i;
    };
    const row = (label, input, note) => h('div', { class: 'row', style: { gap: '8px', alignItems: 'center', margin: '6px 0', flexWrap: 'wrap' } },
      h('span', { class: 'hd', style: { minWidth: '14ch' } }, label), input, note ? h('span', { class: 'dim m' }, note) : null);
    const save = async () => {
      busy = true; draw();
      const r = await Q.call('POST', '/api/backup', { set: draft });
      busy = false;
      Q.toast(r.message || (r.ok ? 'SAVED' : 'REFUSED'), !r.ok);
      if (r.ok) info = r;
      draw();
    };
    const now = async () => {
      busy = true; draw();
      const r = await Q.call('POST', '/api/backup/now', {});
      busy = false;
      Q.toast(r.message || 'DONE', !r.ok);
      if (r.items) info = r;
      draw();
    };
    const restore = async x => {
      if (!await Q.confirm(`Restore the show from the backup of ${when(x.at)}? The current show is saved to HISTORY first.`, 'RESTORE', true)) return;
      const r = await Q.call('POST', '/api/backup/restore', { file: x.file });
      Q.actionResult?.('RESTORE BACKUP', r);
      if (!r.ok) return Q.toast(r.message, true);
      Q.toast(r.message); Q.doc = null; load();
    };
    function draw() {
      if (!info) { el.replaceChildren(h('div', { class: 'dim m' }, 'BACKUPS…')); return; }
      const L = info.limits || {}, last = info.last;
      const items = info.items || [];
      const lastLine = last ? h('span', { class: 'm ' + (last.ok ? 'dim' : 'warn') }, `LAST ${when(last.at)} · ${U(last.message)}`) : h('span', { class: 'dim m' }, 'NONE YET THIS RUN. THE FIRST ONE IS A MINUTE AFTER START.');
      el.replaceChildren(
        h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'BACKUPS'), h('span', { class: 'count' }, `${items.length} COPIES`),
          h('button', { class: 'on', disabled: busy, onclick: now }, 'BACK UP NOW')),
        h('p', { class: 'dim m' }, 'A COPY OF THE LIVE SHOW ON A CLOCK, NOT WRITTEN WHEN THE SHOW IS UNCHANGED. EACH ONE IS A SHOW FILE: OPEN SHOW OR RESTORE. THIS MACHINE ONLY.'),
        row('ENABLED', h('button', { class: draft.enabled ? 'sel' : '', onclick: () => { draft.enabled = !draft.enabled; draw(); } }, draft.enabled ? 'ON' : 'OFF')),
        row('EVERY', num('intervalMin', L.intervalMin, 5), `MIN · DEFAULT ${info.defaults?.intervalMin}`),
        row('KEEP', num('keep', L.keep, 1), `COPIES · DEFAULT ${info.defaults?.keep}`),
        row('KEEP DAYS', num('keepDays', L.keepDays, 1), '0 = NO AGE LIMIT. THE NEWEST COPY IS ALWAYS KEPT'),
        row('FOLDER', txt('dir', info.defaultDir), 'BLANK = BESIDE THE SHOW FILE'),
        row('ALSO COPY TO', txt('copyTo', 'FULL PATH: NETWORK SHARE OR SYNC FOLDER'), 'BLANK = OFF'),
        h('div', { class: 'row', style: { gap: '8px', margin: '8px 0', alignItems: 'center', flexWrap: 'wrap' } }, h('button', { disabled: busy, onclick: save }, 'SAVE'), lastLine),
        h('p', { class: 'dim m' }, `FOLDER ${info.dir}`),
        h('div', { class: 'histlist' }, h('table', { class: 't' }, items.length ? [
          h('tr', {}, h('th', {}, 'TIME'), h('th', {}, 'TYPE'), h('th', {}, 'FILE'), h('th', {}, 'SIZE'), h('th', {})),
          ...items.slice(0, 60).map(x => h('tr', {},
            h('td', { class: 'm' }, when(x.at)), h('td', {}, U(x.why)), h('td', { class: 'hfile m' }, x.file), h('td', { class: 'dim m' }, fmtSize(x.size)),
            h('td', { class: 'acts' }, Q.more(x.file, [
              { label: 'DOWNLOAD', run: () => Q.files.save({ what: 'EXPORT BACKUP', name: x.file, url: `/api/backup/file?file=${encodeURIComponent(x.file)}` }) },
              { label: 'RESTORE PART…', run: () => Q.part?.open({ from: 'backup', file: x.file }) },
              { label: 'RESTORE…', danger: true, run: () => restore(x) }]))))]
          : [h('tr', {}, h('td', { class: 'dim m' }, 'NO BACKUPS YET'))])));
    }
    load();
    return el;
  };
})();
