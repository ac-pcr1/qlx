// QLX EDIT · RECORDINGS (docs/superpowers/specs/2026-12-22-recordings-design.md).
// A recording's settings live in the show file under `recordings`; the engine holds its levels. Settings are saved
// whole with { op: 'recording', id, recording } (one UNDO step). New ones come from the sACN page's REC.
(() => {
  const Q = window.QLX, { h, $ } = Q;
  const up = s => String(s ?? '').toUpperCase();
  let selected = null, draft = null, dirty = false, message = null, loading = false, sig = '';
  let base = null; // the draft as copied from the show: a field put back to what it was is not a change
  const edited = () => dirty && !!draft && Q.stable(draft) !== base;
  let lastDoc = null;    // the page goes on with this while a changed show is fetched, so nothing being typed is taken down
  let copiedFrom = null;

  const spaceId = () => Q.spaceOf()?.id;
  const saved = () => { const R = (Q.doc || lastDoc)?.recordings; return R && typeof R === 'object' ? R : {}; };
  const mine = () => Object.entries(saved()).filter(([id, R]) => !id.startsWith('_') && R?.space === spaceId())
    .sort(([, a], [, b]) => (a.number ?? 1e9) - (b.number ?? 1e9) || String(a.name || '').localeCompare(String(b.name || '')));
  const playing = id => { const r = Q.spaceState(spaceId()).rec; return r && r.rec === id && !r.out ? r : null; };

  const loadDoc = async () => {
    if (loading) return;
    loading = true;
    try { lastDoc = await Q.loadDoc(); } catch { Q.doc = null; } finally { loading = false; }
    sig = '';
    Q.render();
  };
  const remount = () => { sig = ''; Q.render(); };
  const pick = id => { selected = id; draft = null; dirty = false; message = null; remount(); };
  const touch = () => { dirty = true; paintHead(); };

  async function send(recording) {
    const r = await Q.send({ op: 'recording', id: selected, recording, space: spaceId() });
    if (!r?.ok) { message = r?.message || 'NOT SAVED'; return false; }
    message = null;
    Q.doc = null;
    return true;
  }
  async function save() {
    if (draft.out !== undefined && draft.out <= (draft.in ?? 0)) { message = 'OUT MUST BE AFTER IN'; remount(); return { ok: false }; }
    if (!String(draft.name || '').trim()) { message = 'IT NEEDS A NAME'; remount(); return { ok: false }; }
    const ok = await send(draft);
    if (ok) { dirty = false; draft = null; await loadDoc(); } else remount();
    return { ok }; // Q.watchForm reads .ok
  }
  async function remove() {
    if (!await Q.confirm(`Delete recording ${up(saved()[selected]?.name || selected)}? (UNDO brings it back)`, 'DELETE', true)) return;
    if (await send(null)) { selected = null; draft = null; dirty = false; await loadDoc(); } else remount();
  }

  function paintHead() {
    const box = $('#rechead');
    if (!box || !draft) return;
    const live = playing(selected);
    box.replaceChildren(...[
      h('b', {}, up(draft.name || selected)),
      live ? h('span', { class: 'tag hit' }, `LIVE ${(live.ms / 1000).toFixed(1)} S`) : null,
      edited() ? h('span', { class: 'tag live' }, 'UNSAVED') : null,
      h('span', { class: 'sp1' }),
      h('button', { type: 'button', class: 'mini', title: edited() ? 'Runs the saved version' : 'Run it in this space', onclick: () => Q.send({ op: 'rec', space: spaceId(), rec: selected, on: !live }) }, live ? 'STOP TEST' : 'TEST'),
      h('button', { type: 'button', class: 'mini danger', onclick: remove }, 'DELETE'),
      h('button', { type: 'button', class: 'act', 'data-action': 'save-recording', disabled: !edited(), onclick: save }, 'SAVE'),
    ].filter(Boolean));
  }

  const field = (label, control, hint) => h('label', { class: 'busfield' }, h('span', { class: 'k' }, label), control,
    hint ? h('span', { class: 'dim busfield-hint' }, hint) : null);
  const number = (key, label, placeholder, hint) => {
    const inp = h('input', { class: 'm', type: 'number', step: 'any', min: 0, value: draft[key] ?? '', placeholder, 'aria-label': label.toLowerCase().replace(/ s$/, '') });
    inp.addEventListener('input', () => { if (inp.value === '') delete draft[key]; else draft[key] = Number(inp.value); touch(); });
    return field(label, inp, hint);
  };

  function editor() {
    if (!draft) return h('section', { class: 'busedit' }, h('div', { class: 'dim m pad' }, 'PICK A RECORDING. NEW ONES COME FROM THE sACN PAGE: REC, THEN SAVE AS RECORDING.'));
    const name = h('input', { class: 'm', type: 'text', value: draft.name ?? '', 'aria-label': 'name' });
    name.addEventListener('input', () => { draft.name = name.value; touch(); });
    const loop = h('input', { type: 'checkbox', checked: !!draft.loop, 'aria-label': 'loop' });
    loop.addEventListener('change', () => { draft.loop = loop.checked; touch(); });
    const section = h('section', { class: 'busedit' },
      h('div', { class: 'bushead', id: 'rechead' }),
      message ? h('div', { class: 'busmsg bad m', id: 'recmsg', role: 'alert' }, message) : null,
      h('div', { class: 'busgrid' },
        field('NAME', name),
        number('number', 'NUMBER', Q.show.recordings?.[selected]?.number ?? '—', 'TAKE REC n'),
        number('in', 'IN s', '0', draft.length ? `recorded ${draft.length.toFixed(1)} s` : null),
        number('out', 'OUT s', draft.length ? draft.length.toFixed(1) : 'end', 'blank plays to the end'),
        field('LOOP', loop, 'off: plays once, then releases'),
        number('fadeIn', 'FADE IN s', '0'),
        number('fadeOut', 'FADE OUT s', '0')),
      h('div', { class: 'busfoot' }, h('span', { class: 'dim m' }, `ID ${selected} · ${up(draft.space)}`)));
    Q.watchForm({ id: 'recording', label: `RECORDING ${up(draft.name || selected)}`, scope: section, bar: section.querySelector('#rechead'), compact: true, perSpace: true,
      save, dirty: edited, discard: () => { dirty = false; message = null; draft = null; sig = ''; } });
    return section;
  }

  function library() {
    const list = mine();
    return h('aside', { class: 'buslib', 'data-asks': '' }, // its own clicks ask (Q.leaving)
      h('div', { class: 'k' }, `RECORDINGS · ${up(Q.spaceOf()?.name)}`),
      h('div', { class: 'buslist' },
        ...list.map(([id, R]) => h('button', { type: 'button', class: 'busitem' + (id === selected ? ' sel' : ''), 'data-recording': id,
          onclick: () => { if (id !== selected) Q.leaving(() => pick(id)); } },
          h('span', { class: 'name' }, up(R.name || id)), h('span', { class: 'tag' }, R.loop ? 'LOOP' : 'ONCE'), h('span', {}, Q.show.recordings?.[id]?.number ?? ''))),
        ...(list.length ? [] : [h('div', { class: 'dim m' }, 'NONE YET')])),
      h('a', { class: 'btn', href: '/sacn/' }, 'OPEN SACN TO RECORD'));
  }

  Q.addPage('recordings', {
    mount(root) {
      root.append(h('div', { class: 'buspage', id: 'recpage' }));
      sig = ''; if (!Q.doc) loadDoc();
    },
    leave() { sig = ''; },
    render() {
      const box = $('#recpage'); if (!box) return;
      if (!Q.doc) { if (!loading) loadDoc(); if (!box.childElementCount) box.replaceChildren(h('div', { class: 'dim m pad' }, 'LOADING…')); return; }
      if (selected && !saved()[selected]) { selected = null; draft = null; dirty = false; }
      if (draft && draft.space !== spaceId()) { selected = null; draft = null; dirty = false; }
      // UNDO or another station changed the show: with nothing unsaved, show what is saved now.
      if (selected && !edited() && draft && copiedFrom !== Q.doc) { draft = null; dirty = false; sig = ''; }
      if (selected && !draft) { draft = structuredClone(saved()[selected]); draft.loop = !!draft.loop; base = Q.stable(draft); copiedFrom = Q.doc; }
      const want = `${Q.show.seq}|${spaceId()}|${selected}|${!!draft}|${mine().map(([id, R]) => `${id}:${R.name}:${R.loop}:${R.number}`).join(',')}`;
      if (want !== sig) {
        sig = want;
        const f = document.activeElement, label = f && box.contains(f) ? f.getAttribute('aria-label') : null;
        box.replaceChildren(library(), editor());
        if (label) box.querySelector(`.busedit [aria-label="${label}"]`)?.focus({ preventScroll: true });
      }
      paintHead();
    },
  });
})();
