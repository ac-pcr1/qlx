// QLX web UI: EDIT pages. Everything here is a typed line on this tab's command line (the bar shows it and the
// trigger log records it), so a button teaches the line and the line does what the button does.
//   PROGRAMMER: select groups and fixtures, set levels, colour and palettes, record and update looks and overlays.
//   The dock (Q.dock) is PROGRAMMER's side column: set, check, record. EDIT STAGE and GROUPS carry the same one.
//   EDIT LOOKS: stored looks and overlays, with a staged channel draft for the open one (effects: recipes.js).
//   GROUPS and PALETTES: select or apply, record from the selection, label, delete. No Setup PIN (AC, Dec 6).
(() => {
  const Q = window.QLX, { h, $ } = Q;
  const U = s => String(s).toUpperCase();
  const groupRef = id => { const G = Q.show.groups[id]; return `GROUP ${G?.number ?? id}`; };
  // A palette's typed form (CP 5, IP 5, PR 5, PALETTE name) and its label (CP 5, IP 5, PRESET 5, name). No kind = preset.
  const palRef = id => { const P = Q.show.presets[id]; const k = { color: 'CP', intensity: 'IP', all: 'PR' }[P?.palette ?? 'all']; return P && P.number != null ? `${k} ${P.number}` : `PALETTE ${id}`; };
  const palLabel = id => { const P = Q.show.presets[id]; return P?.number != null && (P.palette ?? 'all') === 'all' ? `PRESET ${P.number}` : P?.number != null ? palRef(id) : U(P?.name ?? id); };
  // The one open item, kept by the command bar: LOOK 2, OVERLAY 3, FX 1 or CP 5. PLAYBACK and FX show it, bare UPDATE,
  // LABEL and DELETE CHANNEL act on it. { kind, id, item, ref }, or null when it is gone or in another space.
  const ITEM_SECTION = { look: 'looks', overlay: 'overlays', fx: 'fx', preset: 'presets' };
  const itemRef = (kind, id) => (kind === 'preset' ? palRef(id) : `${U(kind)} ${libNumber(Q.show[ITEM_SECTION[kind]][id].number)}`);
  Q.openItem = () => {
    const { kind, id } = Q.bar?.open || {}, item = Q.show?.[ITEM_SECTION[kind]]?.[id];
    return item && (kind === 'preset' || item.space === Q.spaceOf()?.id) ? { kind, id, item, ref: itemRef(kind, id) } : null;
  };
  const groupsOf = S => Object.entries(Q.show.groups).filter(([, G]) => G.members.some(f => Q.show.fixtures[f]?.space === S.id));
  const programName = state => U([Q.name('look', state.look), ...new Set((state.overlays || []).map(o => Q.name('overlay', o.overlay)))].join(' + '));
  const ask = async (text, line, value = '') => { const v = await Q.prompt(text, value); if (v) Q.line(line(v)); };
  // The bar's selection as fixture ids (groups expanded, "-" items taken out), to light what's selected.
  const selectedFixtures = () => {
    const out = new Set();
    for (const t of Q.bar?.targets || []) {
      const minus = t.startsWith('-'), [kind, ref] = t.replace(/^-/, '').split(/:(.*)/s);
      let ids = [];
      if (kind === 'group') ids = Q.show.groups[ref]?.members || [];
      else if (kind === 'fix') ids = [ref];
      else if (kind === 'range') { const [a, b] = ref.split('-').map(Number); for (let n = Math.min(a, b); n <= Math.max(a, b); n++) ids.push(String(n)); }
      else if (kind === 'addr') ids = Q.atAddress(ref);
      for (const id of ids) minus ? out.delete(id) : out.add(id);
    }
    return out;
  };

  // ---------- PROGRAMMER ----------
  let layers = null, layersKey = '', layersRequest = 0, programmerGrid;
  async function loadLayers(space) {
    const request = ++layersRequest;
    const result = await Q.call('GET', `/api/layers?space=${encodeURIComponent(space)}`).catch(() => null);
    if (request !== layersRequest || Q.spaceOf()?.id !== space || !$('#pinprog')) return;
    if (result?.ok) layers = result;
    const t = $('#ltab'); if (t) drawLayers(t);
    paintChannels();
    inProgrammer(Q.spaceState(space), progFix());
  }
  function drawLayers(t) {
    const rows = [...(layers?.programmer || []).map(e => ['PROG', e]), ...(layers?.manual || []).map(e => ['MANUAL', e])];
    t.replaceChildren(h('tr', {}, ['LAYER', 'FIXTURE', 'PARAM', 'VALUE', 'FROM'].map(x => h('th', {}, x))),
      ...(rows.length ? rows.map(([l, e]) => h('tr', {}, h('td', { class: l === 'MANUAL' ? 'manual' : '' }, l), h('td', {}, `${Q.chNo(e.f)} ${Q.show.fixtures[e.f]?.label || ''}`.trim()), h('td', {}, U(e.p)), h('td', {}, String(e.v)), h('td', { class: 'dim' }, e.preset ? palRef(e.preset) : '')))
        : [h('tr', {}, h('td', { colspan: 5, class: 'dim' }, 'EMPTY: SELECT, THEN AT 70 OR A PALETTE'))]));
  }
  let chView = Q.store.get('qlx.prog.view') || 'all';
  const CH_VIEWS = [['all', 'ALL'], ['sel', 'SELECTED'], ['prog', 'PROGRAMMER'], ['lit', 'LIT']];
  const chOrder = ids => [...ids].sort((a, b) => {
    const na = Q.chKey(a), nb = Q.chKey(b);
    if (Number.isFinite(na) && Number.isFinite(nb) && na !== nb) return na - nb;
    return String(a).localeCompare(String(b), undefined, { numeric: true });
  });
  const progFix = () => new Set((layers?.programmer || []).map(e => e.f));
  const manFix = () => new Set((layers?.manual || []).map(e => e.f));
  const previewValues = space => Q.programmerLevels?.seq === Q.show.seq ? Q.programmerLevels.spaces[space] : null;
  const attrPriority = ['cct', 'hue', 'sat', 'tint', 'zoom', 'focus'];
  const byAttribute = (a, b) => (attrPriority.indexOf(a) + 1 || Infinity) - (attrPriority.indexOf(b) + 1 || Infinity) || a.localeCompare(b);
  function programmerRange(fixture, param, space) {
    if (!fixture?.params.includes(param) || param === 'x' || param === 'y') return;
    if (isStrobeP(param) && (Q.show.strobe !== 'allow' || Q.spaceState(space).safe)) return;
    const range = fixture.ranges?.[param] || Q.paramRange(param);
    if (range[0] <= range[1]) return range;
  }
  function paintChannels() {
    const S = Q.spaceOf(); if (!S || !programmerGrid?.root.isConnected) return;
    const values = previewValues(S.id), selected = selectedFixtures(), programmed = progFix(), manual = manFix();
    const entries = new Map((layers?.programmer || []).map(e => [`${e.f}:${e.p}`, e]));
    const tiles = chOrder(S.fixtures).filter(id => chView === 'sel' ? selected.has(id)
      : chView === 'prog' ? programmed.has(id) || manual.has(id) : chView === 'lit' ? values?.[id]?.intensity > 0 : true).map(id => {
      const fixture = Q.show.fixtures[id], shown = values?.[id];
      const fields = [...fixture.params].sort((a, b) => Number(shown?.[b] != null) - Number(shown?.[a] != null) || byAttribute(a, b)).map(param => {
        const entry = entries.get(`${id}:${param}`);
        return { param, value: shown?.[param] ?? null, ref: entry?.preset && palLabel(entry.preset), range: programmerRange(fixture, param, S.id) };
      });
      return { id, number: Q.chNo(id), label: fixture.label, fields, selected: selected.has(id),
        mark: [programmed.has(id) && 'P', manual.has(id) && 'M'].filter(Boolean).join(' '),
        source: programmed.has(id) ? 'Programmer + preview context' : 'Preview context' };
    });
    programmerGrid.set({
      key: S.id, tiles, total: S.fixtures.length, localSelection: false,
      editHint: 'Enter applies to Programmer · Esc cancels',
      onSelect: (event, id, order) => Q.pick(event, id, order),
      onEdit: async (id, param, value) => {
        const fixture = Q.show.fixtures[id], range = programmerRange(fixture, param, S.id);
        if (Q.spaceOf()?.id !== S.id || fixture?.space !== S.id || !range || value < range[0] || value > range[1]) {
          return { ok: false, message: 'Fixture or edit permissions changed' };
        }
        const result = await Q.send({ op: 'set', space: S.id, layer: 'programmer', targets: [`fix:${id}`], values: { [param]: value } });
        if (result.ok) await loadLayers(S.id);
        return result;
      },
    });
  }
  // RECORD actions: under the programmer's contents (what gets recorded), stuck to the bottom of the column so they
  // stay in view. CLEAR PROG is on the IN PROGRAMMER card.
  const recordBar = () => h('div', { class: 'precord' },
    h('button', { class: 'on', onclick: () => ask('Record programmer as look. Name:', v => `RECORD LOOK ${v}`) }, 'RECORD LOOK…'),
    h('button', { onclick: () => ask('Record stage output as look. Name:', v => `RECORD LOOK ${v} STAGE`) }, 'RECORD STAGE…'),
    h('button', { onclick: () => ask('Record programmer as overlay. Name:', v => `RECORD OVERLAY ${v}`) }, 'RECORD OVERLAY…'),
    h('button', { id: 'pupdate', class: 'pupdate', disabled: true }, 'UPDATE'),
    h('button', { class: 'danger', title: 'Drop manual levels (CLEAR MANUAL)', onclick: () => Q.line('CLEAR MANUAL') }, 'CLEAR MANUAL'));
  // UPDATE names what it will write. The typed line names it too, so another station's renumber can't move it.
  function paintUpdate() {
    const b = $('#pupdate'); if (!b) return;
    const o = Q.openItem(), text = o && o.kind !== 'fx' ? `UPDATE ${o.ref} ${U(o.item.name)}` : 'UPDATE';
    b.textContent = text;
    b.disabled = !o || o.kind === 'fx';
    b.title = !o ? 'NOTHING OPEN · LOOK n OPENS ONE' : o.kind === 'fx' ? 'AN EFFECT IS EDITED ON EDIT > FX' : `Write the programmer into ${o.ref} · ${U(o.item.name)}`;
    b.onclick = () => Q.line(`UPDATE ${o.ref}`);
  }
  // What the programmer holds, on the page itself (the PROG chip in the status rail says the same).
  const PINPROG_SHOWN = 12;
  const fixWord = id => (/^\d+$/.test(id) ? `CH ${id}` : `FIX ${id}`);
  function inProgrammer(st, prog) {
    const box = $('#pinprog'); if (!box) return;
    const ids = [...prog], F = Q.show.fixtures;
    // Programmer channels in other spaces (a line puts each channel in its own space): CLEAR here leaves them.
    const elsewhere = Object.entries(Q.state?.spaces || {}).filter(([id, s]) => id !== Q.spaceOf()?.id && s.programmerFixtures)
      .map(([id, s]) => `${s.programmerFixtures} ${U(Q.show.spaces.find(S => S.id === id)?.name || id)}`);
    const sig = [ids.join(','), !!st.onStage, !!st.onAir, elsewhere.join(',')].join('|');
    if (box.dataset.sig === sig) return;
    box.dataset.sig = sig;
    box.classList.toggle('empty', !ids.length);
    Q.put(box,
      h('div', { class: 'hd' }, 'IN PROGRAMMER',
        h('span', { class: 'r' }, ids.length ? `${ids.length} CH` : 'EMPTY',
          h('span', { class: 'tag prev' + (ids.length && st.onStage ? '' : ' ghost') }, st.onAir ? 'HELD' : 'LIVE'))),
      ids.length
        ? h('div', { class: 'pinlist' }, ids.slice(0, PINPROG_SHOWN).map(id => h('span', { class: 'pinfix', title: `${Q.chNo(id)} ${F[id]?.label || id}` },
            h('b', {}, Q.chNo(id)), ` ${F[id]?.label || id}`)),
          ids.length > PINPROG_SHOWN ? h('span', { class: 'dim m' }, `+${ids.length - PINPROG_SHOWN} MORE`) : null)
        : h('div', { class: 'dim m' }, 'SELECT, THEN AT 70 OR A PALETTE'),
      h('div', { class: 'row' },
        h('button', { class: 'mini', disabled: !ids.length, title: 'Select every fixture in the programmer', onclick: () => Q.select(ids.map(fixWord).join(' + ')) }, 'SELECT THESE'),
        h('button', { class: 'mini danger', disabled: !ids.length, title: 'Empty the programmer in this space (CLEAR PROGRAMMER)', onclick: () => Q.line('CLEAR PROGRAMMER') }, 'CLEAR PROG'),
        elsewhere.length ? h('button', { class: 'mini danger', title: `Also in: ${elsewhere.join(', ')} (CLEAR PROGRAMMER ALL)`, onclick: () => Q.line('CLEAR PROGRAMMER ALL') }, 'CLEAR ALL SPACES') : null),
      elsewhere.length ? h('div', { class: 'dim m' }, `ALSO IN ${elsewhere.join(' · ')}`) : null);
  }
  // Level wheel, as on the Dec 5 panel: press anywhere on it and drag left/right (or up/down), or scroll. Each click
  // is the step (FINE 1% / COARSE 5%); moves are sent as AT +n / AT -n on the selection, a few times a second.
  let palSig = '', wheel = null, wAcc = 0, wTimer = null, wOff = null, wRot = 0, wSum = 0, wq = Promise.resolve();
  const wStep = () => (Q.progFine() ? 1 : 5);
  const hasSel = () => (Q.bar?.targets || []).length > 0;
  const selLevel = () => {
    const S = Q.spaceOf(), values = S && previewValues(S.id);
    // STAGE takes the plan's levels, by fixture position.
    const frame = S && !values && Q.levelsHaveProgrammer() ? Q.levels[S.id] : null, at = frame && new Map(S.fixtures.map((id, k) => [id, k]));
    const v = [...selectedFixtures()].map(id => (values ? values[id]?.intensity : frame?.i[at.get(id)])).filter(x => x != null);
    return v.length ? Math.round(v.reduce((a, x) => a + x, 0) / v.length) : null;
  };
  function wheelReadout() {
    if (!wheel?.isConnected) return;
    const on = hasSel(), lv = selLevel();
    wheel.classList.toggle('off', !on);
    wheel.querySelector('.wv b').textContent = on ? (lv == null ? '—' : `${lv}%`) : 'SELECT';
    wheel.querySelector('.wv small').textContent = wSum ? `${wSum > 0 ? '+' : ''}${wSum}` : `${wStep()}% / CLICK`;
  }
  const flushWheel = () => { wTimer = null; const d = wAcc; wAcc = 0; if (d) wq = wq.then(() => Q.line(`AT ${d > 0 ? '+' : '-'}${Math.abs(d)}`)).catch(() => {}); };
  function turn(n) {
    if (!n || !hasSel()) return;
    const d = n * wStep(); wAcc += d; wSum += d; wRot = (wRot + n * 15) % 360;
    wheel.querySelector('.knob').style.transform = `rotate(${wRot}deg)`;
    wheel.classList.add('turn'); wheelReadout();
    if (!wTimer) wTimer = setTimeout(flushWheel, 150);
    clearTimeout(wOff); wOff = setTimeout(() => { wSum = 0; wheel.classList.remove('turn'); wheelReadout(); }, 900);
  }
  // Up/Down nudge the selected level, as the wheel does, unless a text field has the keys. The command line counts
  // only once the operator clicks or types in it (check.js): a tile click fills and focuses it, and the arrows still
  // change the level until then. Returns whether it took the key.
  // GROUPS is a long list that the arrows scroll: there only the focused wheel takes them.
  const nudgePage = () => Q.page !== 'groups';
  Q.levelNudge = n => {
    if (!nudgePage() || !wheel?.isConnected || !hasSel()) return false;
    turn(n);
    return true;
  };
  const TEXT_FIELD = 'input, textarea, select, [contenteditable], dialog';
  const LEVEL_KEYS = { ArrowUp: 1, ArrowDown: -1 };
  document.addEventListener('keydown', e => {
    const n = LEVEL_KEYS[e.key];
    if (!n || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    if (document.activeElement?.closest?.(TEXT_FIELD) || document.querySelector('dialog[open]')) return;
    if (Q.levelNudge(n)) e.preventDefault();
  });
  function levelBox() {
    let wx = null;
    wheel = h('div', { class: 'pwhl off', tabindex: '0', title: `Drag or scroll to change the selected level.${nudgePage() ? ' Up/Down arrows work anywhere on this page except in a text box or the command line.' : ''}`,
      onpointerdown: e => { if (!hasSel()) return; wx = e.clientX - e.clientY; e.currentTarget.setPointerCapture?.(e.pointerId); },
      onpointermove: e => { if (wx == null || !e.buttons) return; const p = e.clientX - e.clientY, n = Math.trunc((p - wx) / 8); if (n) { wx += n * 8; turn(n); } },
      onpointerup: () => { wx = null; }, onpointercancel: () => { wx = null; },
      onwheel: e => { e.preventDefault(); turn(e.deltaY < 0 ? 1 : -1); },
      onkeydown: e => { const n = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key]; if (n) { e.preventDefault(); turn(n); } } },
      h('div', { class: 'knob' }), h('span', { class: 'wv' }, h('b', {}, 'SELECT'), h('small', {}, '')));
    const fc = (fine, l) => h('button', { class: Q.progFine() === fine ? 'sel' : '', onclick: e => {
      if (Q.progFine() === fine) return;
      Q.store.set('qlx.prog.fine', fine ? '1' : '0');
      for (const b of e.currentTarget.parentNode.children) b.classList.toggle('sel', b === e.currentTarget);
      Q.feedback(`INTENSITY WHEEL STEP · ${l}`); wheelReadout();
    } }, l);
    return h('div', { class: 'plevel' }, wheel,
      h('div', { class: 'pbtns' }, h('button', { onclick: () => Q.line('FULL') }, 'FULL'), h('button', { onclick: () => Q.line('OUT') }, 'OUT'),
        h('div', { class: 'seg' }, fc(true, '1%'), fc(false, '5%'))));
  }
  // Colour: the studio's CCT (remembered per browser, typed once) and the palettes as one dropdown.
  function colourRow() {
    // While dragging, the CCT goes to the rig live (at most ten times a second); Enter or release sends the last.
    let cctT = null;
    const cct = Q.dragNum(h('input', { class: 'm', type: 'text', inputmode: 'decimal', 'aria-label': 'CCT in kelvin', value: Q.store.get('qlx.prog.cct') || 5600,
      onkeydown: e => { if (e.key === 'Enter') go(); },
      oninput: e => { if (e.target.classList.contains('dragging') && !cctT) cctT = setTimeout(() => { cctT = null; if (cct.classList.contains('dragging')) go(); }, 100); } }),
      { p: 'cct', done: () => { clearTimeout(cctT); cctT = null; go(); } });
    const go = () => { const v = Math.round(Number(cct.value)); if (!(v >= 1000 && v <= 20000)) return Q.toast('CCT 1000-20000 K', true); Q.store.set('qlx.prog.cct', String(v)); Q.line(`CCT ${v}`); };
    const pal = h('select', { id: 'ppal', class: 'm', onchange: e => { const id = e.target.value; e.target.value = ''; if (id) Q.line(palRef(id)); } });
    // COLOUR…: the picker for the selection; APPLY types XY x y.
    const pickBtn = h('button', { title: 'Colour picker for the selected fixtures', onclick: async () => {
      const fs = [...selectedFixtures()]; if (!fs.length) return Q.toast('SELECT FIXTURES FIRST', true);
      const profiles = {}; for (const f of fs) { const p = Q.show.fixtures[f]?.profile; if (p) profiles[p] = (profiles[p] || 0) + 1; }
      Q.picker({ title: `${fs.length} FIXTURE${fs.length > 1 ? 'S' : ''}`, profiles, apply: ({ x, y }) => Q.line(`XY ${x} ${y}`), live: ({ x, y }) => Q.line(`XY ${x} ${y}`) });
    } }, 'COLOUR…');
    return h('div', { class: 'pcolour' }, h('button', { onclick: go }, 'CCT'), cct, h('span', { class: 'dim m' }, 'K'), pickBtn, pal);
  }
  // OTHER: the selection's parameters that are neither intensity nor colour (zoom, strobe, shutter, raw slots…).
  // Each sends "ZOOM 40" style lines to the selection. Strobe and shutter show LOCKED while the show's strobe lock is on.
  const NOT_OTHER = new Set(['intensity', 'cct', 'tint', 'hue', 'sat', 'x', 'y', 'red', 'green', 'blue', 'white', 'amber', 'lime']);
  const isStrobeP = p => /^(strobe|shutter)/.test(p);
  let otherSig = '';
  function otherBox(force = false) {
    const box = $('#pother'); if (!box) return;
    const sel = [...selectedFixtures()], locked = Q.show.strobe !== 'allow';
    const ps = [...new Set(sel.flatMap(f => Q.show.fixtures[f]?.params || []))].filter(p => !NOT_OTHER.has(p)).sort();
    const sig = [Q.show.seq, locked, ps.join(',')].join('|');
    if (!force && sig === otherSig) return;
    if (!force && box.contains(document.activeElement) && document.activeElement.tagName === 'INPUT') return;
    otherSig = sig;
    box.hidden = !ps.length;
    box.replaceChildren(h('div', { class: 'hd' }, 'OTHER', h('span', { class: 'r dim' }, locked && ps.some(isStrobeP) ? 'STROBE LOCKED' : '')),
      h('div', { class: 'pogrid' }, ps.map(p => {
        const lock = locked && isStrobeP(p);
        const inp = Q.dragNum(h('input', { class: 'm', type: 'text', inputmode: 'decimal', disabled: lock, placeholder: lock ? 'OPEN' : '',
          title: lock ? `${U(p)} held open: strobe lock (SETUP > CONFIG)` : `${U(p)} on the selection` }), { p, done: () => go() });
        const go = () => { const v = inp.value.trim(); if (v === '') return; if (!/^-?\d+(\.\d+)?$/.test(v)) return Q.toast('A NUMBER', true); Q.line(`${U(p)} ${v}`); };
        inp.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); go(); } });
        return h('label', { class: 'po' + (lock ? ' lock' : '') }, h('span', {}, U(p)), inp, h('i', { class: lock ? '' : 'ghost' }, 'LOCKED'));
      })));
  }
  // ---------- DOCK: the selection's level, colour and other parameters, what the programmer holds, RECORD and UPDATE ----------
  // One at a time: PROGRAMMER's side column, or the panel beside STAGE and GROUPS (Q.dock.mount), which folds to a rail.
  function dockBody() {
    layers = null; layersKey = ''; palSig = ''; otherSig = '';
    // Task order: set values, check what the programmer holds, record it.
    return [levelBox(), colourRow(), h('div', { class: 'pother', id: 'pother', hidden: true }), h('div', { class: 'pinprog', id: 'pinprog' }), recordBar()];
  }
  function paintDock() {
    const S = Q.spaceOf(); if (!S || !$('#pinprog')) return;
    const layerKey = `${S.id}:${Q.state.seq}`;
    if (layerKey !== layersKey) { layersKey = layerKey; loadLayers(S.id); }
    inProgrammer(Q.spaceState(S.id), progFix());
    // Palettes: one dropdown, rebuilt only when the show changes.
    if (String(Q.show.seq) !== palSig) {
      palSig = String(Q.show.seq);
      const KINDS = [['color', 'COLOUR'], ['intensity', 'INTENSITY'], ['all', 'PRESETS']];
      const pals = Object.entries(Q.show.presets);
      $('#ppal').replaceChildren(h('option', { value: '' }, pals.length ? 'PALETTE…' : 'NO PALETTES'),
        ...KINDS.map(([k, l]) => { const list = pals.filter(([, P]) => (P.palette || 'all') === k); return list.length ? h('optgroup', { label: l }, list.map(([id, P]) => h('option', { value: id }, `${palLabel(id)} · ${U(P.name)}`))) : null; }).filter(Boolean));
    }
    wheelReadout();
    otherBox();
    paintUpdate();
  }
  Q.dock = {
    mount(root) {
      const shut = () => Q.store.get('qlx.dock') === 'shut';
      const box = h('aside', { id: 'pdock', 'aria-label': 'Set and record' });
      const draw = () => {
        const isShut = shut();
        box.className = isShut ? 'dockrail' : 'pside';
        const flip = h('button', { class: 'mini', id: 'docktog', 'aria-expanded': String(!isShut), title: isShut ? 'Level, colour, programmer, RECORD and UPDATE' : 'Fold to the edge',
          onclick: () => { Q.store.set('qlx.dock', isShut ? 'open' : 'shut'); draw(); paintDock(); } }, isShut ? '◂ SET + RECORD' : 'HIDE ▸');
        box.replaceChildren(...(isShut ? [flip] : [h('div', { class: 'hd' }, 'SET + RECORD', flip), ...dockBody()]));
      };
      draw();
      root.append(box);
    },
    paint: paintDock,
    levels: wheelReadout,
  };
  Q.addPage('programmer', {
    keepsSelects: true,
    mount(root) {
      // Right-click / long press on a channel: command lines (CH n, CH n AT FULL, CH n AT OUT), all typeable on the bar.
      const chMenu = id => {
        const n = Q.chNo(id);
        return [
          { label: 'SELECT', run: () => Q.line(`CH ${n}`) },
          { label: 'AT FULL', run: () => Q.line(`CH ${n} AT FULL`) },
          { label: 'AT 50', run: () => Q.line(`CH ${n} AT 50`) },
          { label: 'AT OUT', run: () => Q.line(`CH ${n} AT OUT`) },
        ];
      };
      programmerGrid = Q.channelGrid({ title: 'CHANNELS', note: 'P Programmer · M Manual (separate) · Untouched values from preview', menu: chMenu });
      root.append(h('div', { class: 'prog2' },
        h('div', { class: 'pstrips', id: 'pstrips' }),
        h('div', { class: 'col chcol' },
          h('div', { class: 'row findrow' }, h('div', { class: 'seg', id: 'chview' }), h('div', { id: 'selmode' }),
            h('button', { class: 'mini', id: 'chclearsel', title: 'Deselect everything (the programmer keeps its values)', onclick: () => Q.clearSelection() }, 'CLEAR SELECTION')),
          programmerGrid.root,
          h('details', { class: 'pgroups', open: Q.store.get('qlx.prog.groups') === '1', ontoggle: e => Q.store.set('qlx.prog.groups', e.target.open ? '1' : '0') },
            h('summary', { class: 'hd' }, 'GROUPS', h('span', { class: 'r', id: 'pgcount' })),
            h('div', { class: 'row findrow' }, Q.findBox('pgq', 'FIND A GROUP')),
            h('div', { class: 'glist', id: 'pglist' }))),
        h('div', { class: 'col pside' },
          dockBody(),
          h('details', { class: 'pvals' }, h('summary', { class: 'hd' }, 'PROGRAMMER AND MANUAL VALUES', h('span', { class: 'r', id: 'pstage' })), h('table', { class: 't', id: 'ltab' })))));
    },
    onLevels() { paintChannels(); wheelReadout(); },
    render() {
      const S = Q.spaceOf(); if (!S) return;
      const st = Q.spaceState(S.id);
      const strips = $('#pstrips');
      if (strips) strips.replaceChildren(
        h('div', { class: 'pstrip program' }, h('span', { class: 'k live' }, 'PROGRAM'), h('b', { title: programName(st) }, programName(st)), h('span', { class: 'tag air' + (st.onAir ? '' : ' ghost') }, 'ON AIR')),
        h('div', { class: 'pstrip edit-source' }, h('span', { class: 'k' }, 'EDIT SOURCE'), h('b', {}, `PROGRAMMER · ${U(S.name)}`),
          h('span', { class: 'chg' }, st.onAir ? 'HELD OFF STAGE' : 'CAN REACH STAGE')));
      Q.wantLevels([S.id], false, true);
      $('#pstage').textContent = st.onAir ? 'ON AIR: HELD OFF STAGE' : st.programmer ? 'ON STAGE' : '';
      const targets = Q.bar?.targets || [];
      const clearSelBtn = $('#chclearsel'); if (clearSelBtn) clearSelBtn.disabled = !targets.length;
      // Groups: numbered list, sorted by number, filtered by the find box.
      const pickedGroups = new Set(targets.filter(t => t.startsWith('group:')).map(t => t.slice(6)));
      const gq = Q.findText('pgq');
      const groups = groupsOf(S).filter(([, G]) => !gq || String(G.number ?? '').startsWith(gq) || G.name.toLowerCase().includes(gq))
        .sort(([, a], [, b]) => (a.number ?? Infinity) - (b.number ?? Infinity));
      $('#pgcount').textContent = String(groups.length);
      Q.region($('#pglist'), JSON.stringify(groups.map(([id, G]) => [id, G.number, G.name, G.members.length, pickedGroups.has(id)])), () => groups.map(([id, G]) => h('button', { 'data-row': id, class: 'grp' + (pickedGroups.has(id) ? ' sel' : ''),
        title: `${G.name}: ${G.members.length} channels. Click selects, Ctrl toggles, Shift selects through.`,
        onclick: e => Q.pick(e, id, groups.map(([gid]) => gid), groupRef, gid => pickedGroups.has(gid)) }, h('b', {}, G.number ?? ''), h('span', {}, U(G.name)), h('i', {}, G.members.length))));
      // Channels: rebuilt only when what they show changes; levels paint in place.
      $('#chview').replaceChildren(...CH_VIEWS.map(([v, l]) => h('button', {
        class: chView === v ? 'sel' : '', 'aria-pressed': String(chView === v),
        onclick: () => { chView = v; Q.store.set('qlx.prog.view', v); Q.render(); },
      }, l)));
      const mode = $('#selmode'); if (mode) mode.replaceChildren(Q.selModes());
      paintChannels();
      paintDock();
    },
  });

  const sayNum = n => String(Math.round(n * 10) / 10);
  const sayTime = t => {
    if (t == null) return null;
    if (typeof t === 'number') return `${sayNum(t)}s`;
    const up = t.up ?? t.time, down = t.down;
    if (up != null && down != null && up !== down) return `${sayNum(up)}s UP · ${sayNum(down)}s DOWN`;
    if (up != null) return `${sayNum(up)}s`;
    return null;
  };
  const sayTiming = t => {
    if (!t) return 'SHOW DEFAULT';
    const bits = [['INTENSITY', t.intensity], ['COLOUR', t.color], ['OTHER', t.other]].map(([k, v]) => { const s = sayTime(v); return s ? `${k} ${s}` : null; }).filter(Boolean);
    if (t.delay) bits.push(`DELAY ${sayNum(t.delay)}s`);
    return bits.join(' · ') || 'SHOW DEFAULT';
  };
  const factRows = pairs => {
    const rows = pairs.filter(([, v]) => v != null && v !== '');
    return h('div', { class: 'libfacts', tabindex: rows.length ? '0' : null, 'aria-label': 'Stored settings', role: 'region' },
      ...rows.flatMap(([k, v]) => [h('span', { class: 'k' }, k), h('span', { title: v }, v)]));
  };
  // Show stored settings alongside the fixture-level channel editor.
  function libraryFacts(kind, raw) {
    if (!raw) return factRows([]);
    return factRows([
      ['TIME', sayTiming(raw.timing)],
      ['TAGS', (raw.tags || []).map(U).join(' · ')],
      ['PLAYBACK', kind === 'look' && raw.archived ? 'ARCHIVED' : null],
      ['NUMBER', raw.number != null ? String(raw.number) : null],
      ['PRIORITY', raw.priority != null ? String(raw.priority) : null],
      ['MERGE', raw.merge ? U(raw.merge) : null],
      ['IN', raw.in != null ? `${sayNum(raw.in)}s` : null],
      ['OUT', raw.out != null ? `${sayNum(raw.out)}s` : null],
      ['EXCLUSIVE', raw.exclusive ? U(raw.exclusive) : null],
      ['LOOK CHANGE', raw.survive ? 'SURVIVES' : null],
      ['HIT', raw.hit ? `${raw.hit.hold != null ? `${sayNum(raw.hit.hold)}s HOLD` : 'HIT'}${raw.hit.retrigger ? ` · ${U(raw.hit.retrigger)}` : ''}` : null],
    ]);
  }

  // ---------- LIBRARY: looks and overlays ----------
  // `tab` is only which list is shown. The item in the editor is the command bar's open one (Q.openItem).
  let tab = Q.store.get('qlx.lib.tab') === 'overlay' ? 'overlay' : 'look';
  const showTab = kind => { tab = kind; Q.store.set('qlx.lib.tab', kind); };
  const openHere = () => { const o = Q.openItem(); return o && KIND[o.kind] ? o : null; };
  const isOpen = (kind, id) => { const o = openHere(); return o?.kind === kind && o.id === id; };
  // Looks, overlays and effects are kinds of look: one switch on EDIT > LOOKS and EDIT > FX. Effects keep their editor.
  let picked = false;
  Q.kindSwitch = active => h('div', { class: 'seg kinds', id: 'libtabs', role: 'group', 'aria-label': 'Kind of look' },
    [['look', 'LOOKS'], ['overlay', 'OVERLAYS'], ['fx', 'FX']].map(([k, w]) => h('button', { type: 'button', 'data-k': k, class: k === active ? 'sel' : '', 'aria-pressed': String(k === active), onclick: () => {
      if (k === 'fx') { if (Q.page !== 'bus') Q.go('bus'); return; }
      showTab(k); picked = true;
      if (Q.page === 'library') Q.render(); else Q.go('library');
    } }, w)));
  // ARCHIVED looks (AC, Dec 13): kept in the show, off PLAYBACK buttons. The list hides them until SHOW ARCHIVED.
  let showArchived = Q.store.get('qlx.lib.archived') === 'on';
  // EDIT from a PLAYBACK menu: that look / overlay on this page, or that effect on the FX page, open in its space.
  Q.openLibrary = async (kind, id) => {
    const o = Q.show[ITEM_SECTION[kind]]?.[id]; if (!o) return;
    if (Q.mode !== 'edit' && !await Q.setMode('edit')) return;
    if (Q.space !== o.space) { await Q.setSpace(o.space); if (Q.space !== o.space) return; }
    if ((await Q.line(itemRef(kind, id)))?.ok) Q.go(kind === 'fx' ? 'bus' : 'library');
  };
  Q.openLook = id => Q.openLibrary('look', id);
  // LOOK n AS OVERLAY / OVERLAY n AS LOOK (AC, Dec 13): same id, name and levels; EDIT follows it to its new tab.
  const TYPE_TIP = 'LOOK: absolute, channels it leaves out go home. OVERLAY: on top, moves only its channels. Triggers, deck keys and kiosk items follow. Not while up or in.';
  Q.convertLibrary = async (kind, id) => {
    const to = kind === 'look' ? 'overlay' : 'look';
    const r = await Q.send({ op: 'convert', kind, id, to });
    if (r.ok && Q.page === 'library') await Q.line(`${KIND[to][1]} ${id}`);
    return r;
  };
  const ARCHIVED_TIP = 'ARCHIVED: off PLAYBACK look buttons, deck auto fill and dials. Still runs by command, deck key, Companion, RossTalk, closures and triggers.';
  const KIND = { look: ['looks', 'LOOK'], overlay: ['overlays', 'OVERLAY'] };
  const FIELD_HINT = {
    look: 'TIME 3/5 · DELAY 1 · TAG day 2shot · LABEL Day two shot',
    overlay: 'PRIORITY 3 · LTP | HTP · IN 0.5 · OUT 1 · EXCLUSIVE bg · HIT 2 · RETRIGGER RESTART|IGNORE|STACK · LABEL …',
  };
  const libSort = Q.sorter('library', { num: Q.byNum(([, o]) => o.number), name: Q.byText(([, o]) => o.name), id: Q.byText(([id]) => id) }, { key: 'num', dir: 1 });
  const libNumber = n => n.toLocaleString('en-US', { useGrouping: false, maximumSignificantDigits: 17 });
  const channelTitle = fixture => Q.show.fixtures[fixture]?.label || fixture;
  const channelNumber = (label, value, attrs = {}) => h('input', { class: 'm', type: 'number', step: 'any', required: true,
    'aria-label': label, value, ...attrs });
  const libraryDrafts = new Map();
  const storedParams = params => params.map(p => ({ param: p.name, value: p.value, ref: p.palette }));
  const asTile = (id, fields, info = {}) => ({ id, number: Q.chNo(id), label: channelTitle(id), fields, ...info });

  // detail.base: what the editor showed when the draft began. The show's revision moves with every edit anywhere in it, so
  // a draft is behind only when the item itself has changed; a save still sends the revision last read.
  function storedChannels(detail, S, target, isCurrent, onAir, reload, kept) {
    const stored = new Map(detail.channels.map(({ fixture, params }) => [fixture, storedParams(params)]));
    const { id, kind, name, reference } = target;
    const key = JSON.stringify([S.id, kind, id]);
    const focus = { id: null };
    const grid = kept || Q.channelGrid({ title: 'CHANNELS', note: '◆ Draft · — Not stored · 0% Stored zero' });
    const changesCount = h('span', { class: 'm', role: 'status' });
    const status = h('p', { class: 'lib-draft-status m dim', role: 'status' });
    const editHint = 'Enter stages in the selected target · Esc cancels';
    const savedLevel = id => stored.get(id)?.find(f => f.param === 'intensity')?.value ?? null;
    const drafts = () => libraryDrafts.get(key);
    const gridArea = h('div', { class: 'lib-grid-area' });
    const stage = (fixture, level) => {
      if (!gridArea.isConnected || !isCurrent() || drafts()?.busy) return { ok: false, message: 'Target changed or is saving' };
      const current = drafts() || { values: new Map(), base: detail.base };
      if (!current.values.size) current.base = detail.base;
      if (level !== null && level === savedLevel(fixture)) current.values.delete(fixture);
      else current.values.set(fixture, level);
      current.message = '';
      libraryDrafts.set(key, current);
      draw();
      return { ok: true, message: current.values.has(fixture) ? 'Draft staged · nothing saved' : 'Back to stored value' };
    };
    const remove = h('button', { type: 'button', onclick: () => { if (focus.id && stored.has(focus.id)) stage(focus.id, null); } }, 'STAGE CHANNEL REMOVAL');
    const unstage = h('button', { type: 'button', onclick: () => { drafts()?.values.delete(focus.id); draw(); } }, 'UNSTAGE CHANNEL');
    const discard = h('button', { type: 'button', onclick: async () => {
      const current = drafts();
      if (!current?.values.size || !await Q.confirm(`Discard the channel draft for ${name}? The stored target stays unchanged.`, 'DISCARD')) return;
      if (drafts() !== current || current.busy) return;
      libraryDrafts.delete(key); draw();
    } }, 'DISCARD');
    const review = h('button', { class: 'on', type: 'button', onclick: () => {
      const current = drafts();
      if (!current?.values.size || current.busy || !isCurrent()) return;
      const stale = current.base !== detail.base;
      const air = onAir() || current.confirmOnAir === true;
      const changes = [...current.values].map(([fixture, level]) => ({ fixture, level }));
      const dialog = h('dialog', { class: 'lib-review', 'aria-label': `Review re-record for ${name}` },
        h('h2', {}, `Re-record ${reference} · ${name}?`),
        stale ? h('p', {}, 'This item changed since this draft was started. Compare the draft with the current stored values below before confirming.') : null,
        h('p', {}, air ? 'This target is active on air. Re-recording can affect output.' : 'Only this stored target changes. No TAKE or Programmer write.'),
        h('ul', {}, changes.map(({ fixture, level }) => h('li', {}, `CH ${Q.chNo(fixture)} · ${channelTitle(fixture)} · ${Q.channelValue('intensity', savedLevel(fixture))} → ${level === null ? 'remove entire channel' : Q.channelValue('intensity', level)}`))),
        h('menu', {},
          h('button', { type: 'button', autofocus: true, onclick: () => dialog.close() }, 'CANCEL'),
          h('button', { type: 'button', class: 'on', onclick: async () => {
            dialog.close();
            if (!isCurrent() || drafts() !== current || current.busy) return;
            current.busy = true; current.message = 'RE-RECORDING…'; draw();
            let result;
            try {
              result = await Q.send({ op: 'lookchannel', kind, id, space: S.id, changes, revision: detail.revision, confirmedOnAir: air });
              if (result.offline) throw new Error(result.message);
            } catch { result = { ok: false, message: 'Not acknowledged · review current stored values before retrying', conflict: 'revision' }; }
            current.busy = false;
            current.confirmOnAir = result.conflict === 'onAir';
            if (result.ok) current.values.clear();
            current.message = result.message;
            if (result.ok || result.conflict) reload();
            else draw();
          } }, air ? 'RE-RECORD ON AIR' : 'CONFIRM RE-RECORD')));
      dialog.onclose = () => dialog.remove();
      document.body.append(dialog);
      dialog.showModal();
    } }, 'RE-RECORD…');
    function draw() {
      const draft = drafts(), values = draft?.values || new Map();
      const tiles = chOrder(S.fixtures).map(fixture => {
        const F = Q.show.fixtures[fixture], before = savedLevel(fixture), dirty = values.has(fixture);
        const level = dirty ? values.get(fixture) : before;
        const fields = dirty && level === null ? [] : (stored.get(fixture) || []).filter(f => f.param !== 'intensity');
        fields.unshift({ param: 'intensity', value: level, ref: !dirty && stored.get(fixture)?.find(f => f.param === 'intensity')?.ref,
          range: F.params.includes('intensity') ? [0, 100] : undefined });
        return asTile(fixture, fields, { mark: dirty ? '◆ DRAFT' : '', dirty,
          source: dirty ? `Draft · stored ${Q.channelValue('intensity', before)}${level === null ? ' · channel removal' : ''}` : 'Selected target · stored' });
      });
      changesCount.textContent = values.size ? `${values.size} STAGED` : 'NO DRAFT';
      status.textContent = draft?.message || (values.size && draft.base !== detail.base ? 'ITEM CHANGED · REVIEW AGAINST CURRENT STORED VALUES' : '');
      review.disabled = discard.disabled = !values.size || !!draft?.busy;
      grid.set({ key, tiles, editHint, onEdit: (fixture, param, value) => stage(fixture, value), onInspect: () => {
        focus.id = grid.inspected;
        remove.disabled = !stored.has(focus.id) || values.get(focus.id) === null || !!draft?.busy;
        unstage.disabled = !values.has(focus.id) || !!draft?.busy;
      } });
    }
    // The draft's buttons sit together under the channels they act on.
    gridArea.append(grid.root, h('div', { class: 'lib-draft-actions' }, remove, unstage, changesCount, review, discard), status);
    draw();
    return { node: gridArea, grid, refresh: draw };
  }

  // The open item's editor: { box, item, content, detail, grid, more, refresh }. A show change reads the item again; the
  // editor is drawn again only when what it shows changed, and then keeps its grid (page, search) and MORE FIELDS.
  let editor = null, fresh = null;
  // A value half typed into a channel or the number, or an open list: a redraw waits for it.
  const typingIn = (box, o) => {
    const f = document.activeElement;
    return box.contains(f) && (f.tagName === 'SELECT' || (f.tagName === 'INPUT' && (!!f.closest('.ch') || (f.type === 'number' && f.valueAsNumber !== o.number))));
  };
  const shownIn = (detail, o, raw, facts, S) => JSON.stringify([o, raw, facts.textContent, { ...detail, seq: 0, revision: 0 },
    S.fixtures.map(f => [f, Q.chNo(f), channelTitle(f), Q.show.fixtures[f].params.includes('intensity')])],
  (k, v) => (k === 'params' && Array.isArray(v) ? [...v].sort((a, b) => a.name.localeCompare(b.name)) : v));

  Q.addPage('library', {
    // A command line that opens a look or overlay (LOOK 5) opens it here too; an effect has its own page.
    onOpen({ kind }) { if (KIND[kind]) showTab(kind); else if (kind === 'fx' && Q.page === 'library') Q.go('bus'); },
    // The open look or overlay in this space, which DELETE CHANNEL edits.
    channelTarget() { return openHere()?.id ?? null; },
    // Delete key: the open look or overlay (asks first).
    async del() {
      const o = openHere();
      if (!o) return false;
      if (await Q.confirm(`DELETE ${KIND[o.kind][1]} ${U(o.item.name)}?`, 'DELETE', true)) Q.send({ op: 'delete', kind: o.kind, id: o.id });
      return true;
    },
    mount(root) {
      // The list follows the open item, unless the operator just picked a kind on the switch.
      if (openHere() && !picked) showTab(openHere().kind);
      picked = false;
      const tabs = Q.kindSwitch(tab);
      root.append(h('div', { class: 'pad' },
        h('div', { class: 'pstrips lib-strips', id: 'libstrips' }),
        Q.toolbar('libtitle', Q.findBox('libq', 'FIND: NUMBER, NAME, ID OR TAG'), 'libqcount', [
          h('button', { id: 'libarch', 'aria-pressed': String(showArchived), class: showArchived ? 'sel' : '', title: `Show archived looks in this list. ${ARCHIVED_TIP}`,
            onclick: () => { showArchived = !showArchived; Q.store.set('qlx.lib.archived', showArchived ? 'on' : 'off'); Q.render(); } }, 'SHOW ARCHIVED'),
          h('button', { class: 'act', title: 'Record programmer as new item', onclick: () => { const w = KIND[tab][1]; ask(`Record programmer as ${w.toLowerCase()}. Name:`, v => `RECORD ${w} ${v}`); } }, 'RECORD…')], tabs),
        h('div', { class: 'lib' }, h('div', { id: 'liblist' }), h('section', { id: 'libobj', class: 'panel', 'aria-label': 'Library item editor' }))));
    },
    async render() {
      const S = Q.spaceOf(); if (!S) return;
      const [sect, word] = KIND[tab];
      const st = Q.spaceState(S.id);
      $('#libtitle').textContent = U(S.name);
      for (const b of document.querySelectorAll('#libtabs button')) { b.classList.toggle('sel', b.dataset.k === tab); b.setAttribute('aria-pressed', String(b.dataset.k === tab)); }
      const inSpace = Object.entries(Q.show[sect]).filter(([, o]) => o.space === S.id);
      const archivedCount = tab === 'look' ? inSpace.filter(([, o]) => o.archived).length : 0;
      const all = tab === 'look' && !showArchived ? inSpace.filter(([, o]) => !o.archived) : inSpace;
      const arch = $('#libarch');
      if (arch) {
        arch.hidden = tab !== 'look';
        arch.classList.toggle('sel', showArchived);
        arch.setAttribute('aria-pressed', String(showArchived));
        arch.textContent = archivedCount ? `SHOW ARCHIVED · ${archivedCount}` : 'SHOW ARCHIVED';
      }
      const live = (id, state = st, kind = tab) => kind === 'look' ? state.look === id : !!state.overlays?.some(o => o.overlay === id);
      const q = Q.findText('libq');
      const items = libSort.apply(all.filter(([id, o]) => !q || String(o.number ?? '').startsWith(q) || o.name.toLowerCase().includes(q) || id.toLowerCase().includes(q) || (o.tags || []).some(t => t.toLowerCase().includes(q)) || (o.archived && 'archived'.startsWith(q))));
      $('#libqcount').textContent = (q ? `${items.length} OF ${all.length}` : `${all.length} ${word}${all.length === 1 ? '' : 'S'}`)
        + (archivedCount && !showArchived ? ` · ${archivedCount} ARCHIVED` : '');
      const select = (id, kind = tab) => Q.line(itemRef(kind, id));
      const archiveLine = (id, o) => `${itemRef('look', id)} ${o.archived ? 'UNARCHIVE' : 'ARCHIVE'}`;
      // DELETE goes by id: its question can wait while another station renumbers, and the number would be another item.
      const menu = (id, o, kind = tab, ref = itemRef(kind, id)) => [
        { label: 'OPEN', run: () => select(id, kind) },
        { label: 'UPDATE FROM PROGRAMMER', run: () => Q.line(`UPDATE ${ref}`) },
        ...(kind === 'look' ? [{ label: o.archived ? 'UNARCHIVE' : 'ARCHIVE', run: () => Q.line(archiveLine(id, o)) }] : []),
        { label: kind === 'look' ? 'AS OVERLAY' : 'AS LOOK', title: TYPE_TIP, run: () => Q.convertLibrary(kind, id) },
        { label: 'COPY…', run: () => ask('Copy to (new ID or number):', v => `COPY ${ref} TO ${v}`) },
        { label: 'LABEL…', run: () => ask(`Label for ${ref}:`, v => `LABEL ${ref} ${v}`, o.name) },
        { label: 'DELETE…', danger: true, run: async () => { if (await Q.confirm(`DELETE ${ref} · ${U(o.name)}?`, 'DELETE', true)) Q.send({ op: 'delete', kind, id }); } },
      ];
      const opened = openHere();
      const list = $('#liblist');
      const listKey = JSON.stringify([Q.show.seq, tab, S.id, q, opened?.kind, opened?.id, showArchived, Q.store.get('qlx.sort.library'), items.map(([id]) => !!live(id))]);
      if (list.dataset.key !== listKey) {
        list.dataset.key = listKey;
        list.replaceChildren(h('table', { class: 't' },
          h('tr', {}, libSort.head('num', '#', 'bignum'), libSort.head('name', 'NAME'), h('th', { 'aria-label': 'Actions' })),
          items.map(([id, o]) => h('tr', { class: 'rowtap' + (isOpen(tab, id) ? ' sel' : '') + (o.archived ? ' archived' : ''), onclick: () => select(id),
            ...Q.contextMenu(() => menu(id, o)) },
            h('td', { class: 'bignum' }, libNumber(o.number)),
            h('td', {}, h('button', { class: 'lib-item', 'aria-current': isOpen(tab, id) ? 'true' : null,
              onclick: e => { e.stopPropagation(); select(id); } },
            h('span', { class: 'rowname' }, U(o.name)),
            live(id) ? h('span', { class: 'tag ' + (tab === 'look' ? 'air' : 'live') }, tab === 'look' ? 'PROGRAM' : 'UP') : null,
            o.archived ? h('span', { class: 'tag arch', title: ARCHIVED_TIP }, 'ARCHIVED') : null,
            h('small', { class: 'dim' }, id + (o.hit ? ' · hit' : '') + (o.tags?.length ? ` · ${o.tags.join(' ')}` : '')))),
            h('td', { class: 'acts', onclick: e => e.stopPropagation() },
              h('button', { class: 'take', onclick: () => Q.line(`${live(id) && tab !== 'look' ? 'RELEASE' : 'TAKE'} ${itemRef(tab, id)}`) }, live(id) && tab !== 'look' ? 'RELEASE' : 'TAKE'),
              Q.more(o.name, () => menu(id, o))))),
          items.length ? null : h('tr', {}, h('td', { colspan: 3, class: 'dim' }, q ? 'NOTHING MATCHES' : archivedCount ? `${archivedCount} ARCHIVED · SHOW ARCHIVED TO LIST` : `NO ${word}S IN ${U(S.name)}`))));
      }
      const box = $('#libobj');
      // The editor stays on the open item while another list is looked at.
      const kind = opened?.kind, id = opened?.id, o = opened?.item, selected = !!opened;
      const item = JSON.stringify([S.id, kind, id]), key = `${Q.show.seq} ${item}`;
      const strip = $('#libstrips');
      const buses = [programName(st), st.onAir, opened?.ref || '', o?.name || '', selected && !!live(id, st, kind)];
      const busKey = JSON.stringify(buses);
      if (strip.dataset.key !== busKey) {
        strip.dataset.key = busKey;
        strip.replaceChildren(
          h('div', { class: 'pstrip program' }, h('span', { class: 'k live' }, 'PROGRAM'), h('b', { title: buses[0] }, buses[0]), h('span', { class: 'tag air' + (st.onAir ? '' : ' ghost') }, 'ON AIR')),
          h('div', { class: 'pstrip edit-source' }, h('span', { class: 'k' }, 'SELECTED TARGET'), h('b', {}, selected ? `${opened.ref} · ${U(o.name)}` : '—'),
            h('span', { class: 'chg' }, buses[4] ? 'STORED · ACTIVE' : 'STORED')));
      }
      const liveLabel = $('.lib-live', box);
      if (liveLabel) liveLabel.hidden = !live(id, st, kind);
      const drawn = () => editor?.box === box && editor.item === item;
      if (box.dataset.key !== key) {
        box.dataset.key = key; fresh = null;
        if (!selected) { editor = null; Q.region(box, 'none', () => h('p', { class: 'dim m lib-empty lib-none' }, 'SELECT AN ITEM TO EDIT')); return; }
        const seq = Q.show.seq;
        if (!drawn()) { editor = null; Q.region(box, `loading ${item}`, () => h('p', { class: 'dim m lib-empty', role: 'status' }, 'LOADING CHANNELS…')); }
        const query = new URLSearchParams({ kind, id });
        const [detail, doc] = await Promise.all([
          Q.call('GET', `/api/library?${query}`).catch(() => ({ ok: false, message: 'COULD NOT LOAD CHANNELS' })),
          Q.loadDoc().catch(() => null),
        ]);
        if (!box.isConnected || box.dataset.key !== key || seq !== Q.show.seq) return;
        if (!detail.ok) {
          if (drawn()) { delete box.dataset.key; return; } // the next tick asks again
          Q.region(box, `error ${item}`, () => h('p', { class: 'dim m lib-empty', role: 'status' }, detail.message, ' ', h('button', { onclick: () => { delete box.dataset.key; Q.render(); } }, 'RETRY')));
          return;
        }
        if (detail.seq !== seq) return; // the show event will refresh the editor with the matching revision
        fresh = { detail, raw: doc?.[KIND[kind][0]]?.[id] };
      }
      if (!fresh) return;
      const { detail, raw } = fresh, facts = libraryFacts(kind, raw), content = shownIn(detail, o, raw, facts, S);
      if (drawn() && editor.content === content) {
        fresh = null;
        editor.detail.revision = detail.revision;
        editor.refresh?.();
        return;
      }
      if (drawn() && typingIn(box, o)) return;
      fresh = null;
      detail.base = content;
      const kept = drawn() ? editor : null, me = editor = { box, item, content, detail };
      // Read when pressed: a renumber can come in while a redraw waits, and the old number would be another item.
      const now = () => Q.show[KIND[kind][0]][id] || o;
      const ref = opened.ref, actions = () => menu(id, now(), kind).slice(1);
      const fields = h('input', { class: 'm', 'aria-label': 'Additional item fields', placeholder: FIELD_HINT[kind] });
      const number = channelNumber('Item number', o.number, { min: 0, max: Number.MAX_SAFE_INTEGER });
      const message = h('p', { class: 'lib-message m', role: 'status' });
      let busy = false;
      const send = async cmd => {
        if (busy) return;
        busy = true;
        message.textContent = 'SAVING…';
        try {
          const r = await Q.send(cmd);
          message.textContent = r.ok ? 'SAVED' : r.message || 'NOT SAVED';
        } catch { message.textContent = 'COULD NOT SAVE — CHECK CONNECTION'; }
        finally { busy = false; }
      };
      const isCurrent = () => box.isConnected && editor === me && isOpen(kind, id) && Q.page === 'library' && Q.spaceOf()?.id === S.id;
      const onAir = () => {
        const state = Q.spaceState(S.id);
        return !!(state.onAir && live(id, state, kind));
      };
      const reload = () => {
        const currentBox = $('#libobj');
        if (currentBox && isOpen(kind, id) && Q.spaceOf()?.id === S.id) { delete currentBox.dataset.key; Q.render(); }
      };
      const renumber = event => {
        event.preventDefault();
        if (number.valueAsNumber === now().number) return;
        if (number.valueAsNumber <= 0) { message.textContent = 'NUMBER MUST BE ABOVE 0'; return; }
        send({ op: 'move', kind, id, number: number.valueAsNumber });
      };
      const channels = () => {
        const { node, ...stored } = storedChannels(detail, S, { kind, id, name: o.name, reference: ref }, isCurrent, onAir, reload, kept?.grid);
        Object.assign(me, stored);
        return node;
      };
      me.more = kept?.more || h('details', { class: 'lib-fields' }, h('summary', { class: 'm dim' }, 'MORE FIELDS'),
        h('form', { class: 'row', onsubmit: e => { e.preventDefault(); if (fields.value.trim()) { Q.line(`${itemRef(kind, id)} ${fields.value}`); fields.value = ''; } } },
          fields, h('button', { type: 'submit' }, 'SET FIELDS')));
      Q.region(box, content, () => [
        h('div', { class: 'lib-head' },
          h('div', {}, h('div', { class: 'k' }, `${ref} · ${id}`), h('h2', {}, o.name)),
          h('form', { class: 'lib-number', onsubmit: renumber }, h('label', { class: 'k' }, 'NUMBER', number), h('button', { type: 'submit' }, 'ASSIGN')),
          kind === 'look' ? h('button', { type: 'button', class: 'lib-arch' + (o.archived ? ' sel' : ''), 'aria-pressed': String(!!o.archived), title: ARCHIVED_TIP,
            onclick: () => Q.line(archiveLine(id, now())) }, 'ARCHIVED') : null,
          kind === 'overlay' ? h('button', { type: 'button', class: 'lib-arch' + (o.survive ? ' sel' : ''), 'aria-pressed': String(!!o.survive), title: 'A look change releases overlays. SURVIVE keeps this one up.',
            onclick: () => Q.send({ op: 'fields', kind, id, set: { survive: !now().survive }, space: o.space }) }, 'SURVIVE LOOK CHANGE') : null,
          h('div', { class: 'seg lib-type', role: 'group', 'aria-label': 'Type', title: TYPE_TIP },
            ['look', 'overlay'].map(k => h('button', { type: 'button', class: k === kind ? 'sel' : '', 'aria-pressed': String(k === kind),
              onclick: () => { if (k !== kind) Q.convertLibrary(kind, id); } }, k.toUpperCase()))),
          Q.more(o.name, actions)),
        h('p', { class: 'lib-live m', hidden: !live(id, st, kind) }, 'UP · SAVING CHANGES CAN AFFECT OUTPUT'),
        facts,
        channels(),
        message,
        me.more]);
    },
  });

  // ---------- GROUPS ----------
  const gsort = Q.sorter('groups', { num: Q.byNum(([, G]) => G.number), name: Q.byText(([, G]) => G.name), size: Q.byNum(([, G]) => G.members.length) }, { key: 'num', dir: 1 });
  Q.addPage('groups', {
    keepsSelects: true,
    // Delete key: the one selected group (asks first).
    async del() {
      const ids = (Q.bar?.targets || []).filter(t => t.startsWith('group:')).map(t => t.slice(6)).filter(id => Q.show.groups[id]);
      if (ids.length !== 1) return false;
      const id = ids[0];
      if (await Q.confirm(`DELETE GROUP ${U(Q.show.groups[id].name)}?`, 'DELETE', true)) Q.send({ op: 'delete', kind: 'group', id });
      return true;
    },
    // Left: the space's groups; tap a row to select it (shift-tap adds). Right: the space's channels; tap one to add
    // it to the selection or take it out (a group's members light up and can be taken out one by one). Then
    // RECORD GROUP records exactly what is lit. Every tap is a typed line, shown in the bar.
    mount(root) {
      const find = h('input', { type: 'search', class: 'm', id: 'gfind', placeholder: 'FIND A CHANNEL', autocomplete: 'off', oninput: () => Q.render() });
      // Built once (never redrawn by the live tick), so typing in it is never wiped.
      const gq = Q.findBox('gq', 'FIND A GROUP: NUMBER, NAME OR CHANNEL');
      root.append(h('div', { class: 'pad' },
        Q.toolbar('gtitle', gq, 'gqcount', h('button', { class: 'act', title: 'Record selection as group (number or name)',
          onclick: () => ask('Record selection as group. Number or name:', v => `RECORD GROUP ${v}`) }, 'RECORD GROUP…')),
        h('div', { class: 'docked' }, h('div', { class: 'gsplit' },
          h('div', { class: 'gtabwrap' }, h('table', { class: 't', id: 'gtab' })),
            h('div', { class: 'panel gpick' }, h('div', { class: 'hd' }, 'CHANNELS', h('span', { class: 'r', id: 'gpcount' }, '')), h('div', { id: 'gselmode' }),
            h('div', { class: 'row' }, find), h('div', { class: 'gchips', id: 'gchips' }))))));
      Q.dock.mount(root.querySelector('.docked'));
    },
    onLevels() { Q.dock.levels(); },
    render() {
      const S = Q.spaceOf(); if (!S) return;
      Q.wantLevels([S.id], false, true);
      Q.dock.paint();
      const sel = selectedFixtures(), targets = Q.bar?.targets || [];
      const pickedGroups = new Set(targets.filter(t => t.startsWith('group:')).map(t => t.slice(6)));
      $('#gtitle').textContent = `GROUPS · ${U(S.name)}`;
      // Find: a number ("60" finds 60, 60.1, 60.2), a word of the name, or a channel number or label in it.
      const gq = Q.findText('gq');
      const hit = G => !gq || String(G.number ?? '').startsWith(gq) || G.name.toLowerCase().includes(gq)
        || G.members.some(f => f.toLowerCase() === gq || (gq.length > 2 && (Q.show.fixtures[f]?.label || '').toLowerCase().includes(gq)));
      const all = groupsOf(S), groups = gsort.apply(all.filter(([, G]) => hit(G)));
      // One list for the row's ⋯ button and its right-click menu. SELECT is the row tap; the rest are ⋯ items.
      const groupMenu = (id, G) => [
        { label: 'SELECT', run: () => Q.line(groupRef(id)) },
        { label: 'UPDATE FROM SELECTION', run: () => Q.line(`UPDATE ${groupRef(id)}`) },
        { label: 'LABEL…', run: () => ask(`Label for ${groupRef(id)}:`, v => `LABEL ${groupRef(id)} ${v}`, G.name) },
        { label: 'DELETE…', danger: true, run: async () => { if (await Q.confirm(`DELETE GROUP ${U(G.name)}?`, 'DELETE', true)) Q.send({ op: 'delete', kind: 'group', id }); } },
      ];
      $('#gqcount').textContent = gq ? `${groups.length} OF ${all.length}` : `${all.length} GROUPS`;
      const membersText = G => G.members.map(f => `${Q.chNo(f)} ${Q.show.fixtures[f]?.label || ''}`.trim()).join(', ').slice(0, 160);
      const rowsKey = JSON.stringify([Q.store.get('qlx.sort.groups'), groups.map(([id, G]) => [id, G.number, G.name, G.members.length, membersText(G), pickedGroups.has(id)])]);
      Q.region($('#gtab'), rowsKey, () => [h('tr', {}, gsort.head('num', '#', 'bignum'), gsort.head('name', 'NAME'), gsort.head('size', 'MEMBERS'), h('th', {})),
        ...groups.map(([id, G]) => h('tr', { 'data-row': id, class: 'rowtap' + (pickedGroups.has(id) ? ' sel' : ''), title: 'Click selects. Ctrl toggles. Shift selects through.', onclick: e => Q.pick(e, id, groups.map(([gid]) => gid), groupRef, gid => pickedGroups.has(gid)),
          ...Q.contextMenu(() => groupMenu(id, G)) },
          h('td', { class: 'bignum' }, G.number ?? ''), h('td', { class: 'rowname' }, U(G.name)), h('td', { class: 'dim' }, h('b', { class: 'count' }, G.members.length), ` ${membersText(G)}`),
          h('td', { class: 'acts', onclick: e => e.stopPropagation() }, Q.more(G.name, () => groupMenu(id, G)))))]);
      const q = ($('#gfind')?.value || '').trim().toLowerCase();
      $('#gpcount').textContent = `${sel.size} SELECTED`;
      Q.region($('#gselmode'), Q.selMode, Q.selModes);
      const fx = chOrder(S.fixtures).filter(id => !q || `${id} ${Q.chNo(id)} ${Q.show.fixtures[id].label}`.toLowerCase().includes(q));
      const chipsKey = JSON.stringify(fx.map(id => { const F = Q.show.fixtures[id]; return [id, Q.chNo(id), F.label, F.universe, F.address, sel.has(id)]; }));
      Q.region($('#gchips'), chipsKey, () => fx.map(id => h('button', { 'data-row': id, class: 'chip' + (sel.has(id) ? ' on' : ''), title: `${Q.chNo(id)} ${Q.show.fixtures[id].label} · ${Q.show.fixtures[id].universe}/${Q.show.fixtures[id].address}`,
        onclick: e => Q.pick(e, id, fx) },
        h('b', {}, Q.chNo(id)), h('span', {}, Q.show.fixtures[id].label))));
    },
  });

  // ---------- HOME PALETTE (on PALETTES) ----------
  // The colour every fixture rests at (AC, Dec 6): a measured setpoint per fixture type, entered by the operator,
  // plus per-fixture tweaks, like Eos's home palette. A user setting, so no Setup PIN. Each change is one typed
  // line: HOME PROFILE <type> CCT 5400, HOME FIX <id> CCT 5520, ... CCT DEFAULT to clear. Blank = the shipped
  // default (5600 K), which the show warns about until a setpoint is entered.
  const HOME_PARAMS = ['cct', 'tint', 'hue', 'sat'];
  const HOME_DEFAULT = { cct: 5600, tint: 0, hue: 0, sat: 0 };
  let homeOpen = null;
  async function homePalette(force = false) {
    const box = $('#phome'); if (!box) return;
    const S = Q.spaceOf(); if (!S) return;
    const key = `${S.id}:${Q.show.seq}:${homeOpen}`;
    if (!force && box.dataset.s === key) return;
    if (box.contains(document.activeElement) && document.activeElement.tagName === 'INPUT' && !force) return;
    box.dataset.s = key;
    const doc = await Q.loadDoc();
    const palId = doc.spaces?.[S.id]?.homePalette ?? doc.homePalette ?? null;
    const P = (palId && doc.presets?.[palId]) || {};
    const types = {};
    for (const f of S.fixtures) { const F = Q.show.fixtures[f]; (types[F.profile] ||= []).push(f); }
    const params = ids => HOME_PARAMS.filter(p => ids.some(f => Q.show.fixtures[f].params.includes(p)));
    const cell = (line, cur, dflt) => {
      const p = line.trim().split(/\s+/).slice(-1)[0].toLowerCase();
      const inp = Q.dragNum(h('input', { class: 'm', type: 'text', inputmode: 'decimal', value: cur ?? '', placeholder: dflt != null ? String(dflt) : '', style: { width: '90px' } }), { p });
      let last = String(cur ?? '');
      const go = () => { const v = inp.value.trim(); if (v === last) return; last = v; Q.line(`${line} ${v === '' ? 'DEFAULT' : v}`); };
      inp.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); go(); } });
      inp.addEventListener('change', go);
      return inp;
    };
    const rows = [];
    for (const [pid, ids] of Object.entries(types)) {
      const ps = params(ids);
      if (!ps.length) continue;
      const tweaks = ids.filter(f => P.values?.[f] && ps.some(p => P.values[f][p] != null)).length;
      rows.push(h('tr', {},
        h('td', {}, h('b', {}, U(doc.profiles?.[pid]?.name || pid)), h('div', { class: 'dim' }, `${ids.length} FIXTURE${ids.length > 1 ? 'S' : ''}`)),
        h('td', {}, ps.map(p => h('label', { class: 'hp' }, U(p), cell(`HOME PROFILE ${pid} ${U(p)}`, P.profiles?.[pid]?.[p], HOME_DEFAULT[p])))),
        h('td', { class: 'acts' }, h('button', { class: homeOpen === pid ? 'on' : '', onclick: () => { homeOpen = homeOpen === pid ? null : pid; homePalette(true); } }, `PER FIXTURE${tweaks ? ` (${tweaks})` : ''}`))));
      if (homeOpen === pid) for (const f of ids) rows.push(h('tr', { class: 'sub' },
        h('td', { class: 'dim' }, `↳ ${U(Q.show.fixtures[f].label)}`),
        h('td', {}, ps.filter(p => Q.show.fixtures[f].params.includes(p)).map(p => h('label', { class: 'hp' }, U(p), cell(`HOME FIX ${f} ${U(p)}`, P.values?.[f]?.[p], P.profiles?.[pid]?.[p] ?? HOME_DEFAULT[p])))),
        h('td', {})));
    }
    box.replaceChildren(
      h('div', { class: 'hd' }, `HOME PALETTE · ${U(S.name)}`, h('span', { class: 'r' }, palId ? `${U(doc.presets?.[palId]?.name || palId)}${Q.show.spaces.filter(x => x.homePalette === palId).length > 1 ? ' · SHARED BY ' + Q.show.spaces.filter(x => x.homePalette === palId).map(x => U(x.name)).join(', ') : ''}` : 'NONE')),
      h('p', { class: 'dim', style: { margin: '0 0 8px' } }, 'BLANK = 5600 K'),
      rows.length ? h('table', { class: 't' }, h('tr', {}, ['FIXTURE TYPE', 'SETPOINT', ''].map(x => h('th', {}, x))), rows) : h('p', { class: 'dim m' }, 'NO COLOUR FIXTURES IN THIS SPACE'));
  }

  // ---------- PALETTE DETAIL ----------
  // What a palette holds, fixture by fixture, edited in place (AC, Dec 6: "how do I know what's actually in it ... and
  // how do I edit it?"). Each cell saves on Enter or when you leave it; blank takes that value out. Tick rows, then use
  // the TICKED row to set a parameter on all of them at once. x takes a fixture out of the palette. No PIN, no programmer.
  let detTicked = new Set(), detFor = null, palValues = false;
  // Colour and Values open in the lower half of the palette panel. The channel summary stays in the upper half.
  const syncPalTools = () => {
    const tools = $('#pdtools'), table = $('#pdtable'), host = $('#ppick');
    if (table) table.hidden = !palValues;
    const colourOn = !!(host && (host.childElementCount || host.dataset.busy === '1'));
    $('#pdcolour')?.classList.toggle('on', colourOn);
    $('#pdvalues')?.classList.toggle('on', palValues);
    tools?.classList.toggle('on', colourOn || palValues);
  };
  const fmtV = v => (typeof v === 'number' ? String(v) : v == null || v === '' ? '' : JSON.stringify(v));
  async function palDetail(force = false) {
    const box = $('#pdet'); if (!box) return;
    $('#psplit').classList.toggle('open', !!palPick);
    if (!palPick) { box.hidden = true; box.dataset.s = ''; const host = $('#ppick'); if (host) { host.replaceChildren(); host.dataset.sig = ''; } return; }
    box.hidden = false;
    const key = `${palPick}:${Q.show.seq}`;
    if (!force && box.dataset.s === key) return;
    if (!force && box.contains(document.activeElement) && document.activeElement.tagName === 'INPUT') return;
    box.dataset.s = key;
    if (detFor !== palPick) {
      detTicked = new Set(); detFor = palPick; palValues = false;
      const host = $('#ppick'); if (host) { host.replaceChildren(); host.dataset.sig = ''; host.dataset.busy = ''; }
    }
    const id = palPick, d = await Q.call('GET', `/api/preset?id=${encodeURIComponent(id)}`);
    if (id !== palPick) return;
    if (!d.ok) { box.replaceChildren(h('p', { class: 'dim m' }, d.message || 'NOT FOUND')); return; }
    detTicked = new Set([...detTicked].filter(f => d.rows.some(r => r.f === f)));
    // Colour picker: one column of swatches; a pick saves CIE xy (and its gel, if any) and clears the
    // fixture's other colour values, in one edit (one UNDO).
    await Q.pickerReady();
    const kind = d.palette;
    const colourOf = fs => fs.filter(f => Q.show.gamuts?.[Q.show.fixtures[f]?.profile]?.kind);
    const colourCol = kind !== 'intensity' && d.rows.some(r => Q.show.gamuts?.[r.profile]?.kind);
    const CLEAR = ['cct', 'tint', 'hue', 'sat', 'red', 'green', 'blue', 'white', 'amber', 'lime'];
    const pick = fs => {
      fs = colourOf(fs); if (!fs.length) return;
      const host = $('#ppick');
      const sig = `${id}:${fs.join(',')}`;
      if (host?.dataset.sig === sig && (host.childElementCount || host.dataset.busy === '1')) return;
      if (host) { host.dataset.sig = sig; host.dataset.busy = '1'; }
      syncPalTools();
      const rows = d.rows.filter(r => fs.includes(r.f)), first = rows.find(r => Q.valueSwatch(r.values)) || rows[0];
      const fv = first.values, profiles = {};
      for (const r of rows) profiles[r.profile] = (profiles[r.profile] || 0) + 1;
      const start = fv.x != null && fv.y != null ? [fv.x, fv.y] : null;
      const whole = colourOf(d.rows.map(r => r.f)).every(f => fs.includes(f));
      Q.picker({ host, title: `${palLabel(id)} · ${fs.length === 1 ? U(first.label || first.f) : `${fs.length} FIXTURES`}`, profiles, start, startValues: fv, gel: whole ? d.gel : null,
        apply: async ({ x, y, gel }) => {
          const set = {};
          for (const r of rows) { set[r.f] = { x, y }; for (const p of CLEAR) if (r.values[p] != null) set[r.f][p] = null; }
          // The gel label belongs to the whole palette: kept only when every colour fixture in it got the gel.
          const r = await Q.send({ op: 'palvalue', id, set, gel: whole ? gel : null });
          if (r.ok !== false) palDetail(true);
          return r;
        } }).finally(() => { if (host?.dataset.sig === sig) host.dataset.busy = ''; syncPalTools(); });
    };
    // A single cell keeps its focus (Tab to the next one); a TICKED set or a take-out redraws the table.
    const send = async (fixtures, param, value, redraw = fixtures.length > 1 || param === '*') => {
      const r = await Q.send({ op: 'palvalue', id, fixtures, param, value });
      if (redraw && r.ok !== false) palDetail(true);
    };
    const num = (cur, onSet, opts = {}) => {
      const inp = Q.dragNum(h('input', { class: 'm', type: 'text', inputmode: 'decimal', value: fmtV(cur), placeholder: opts.ph ?? '', disabled: !!opts.disabled, title: opts.title || '' }),
        { p: opts.p, start: opts.start });
      let last = inp.value;
      const go = () => {
        const v = inp.value.trim(); if (v === last) return;
        if (v !== '' && !/^-?\d+(\.\d+)?$/.test(v)) { Q.toast('A NUMBER, OR BLANK TO TAKE IT OUT', true); inp.value = last; return; }
        last = v; onSet(v === '' ? null : +v, inp);
      };
      inp.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); go(); } if (e.key === 'Escape') { inp.value = last; inp.blur(); } });
      inp.addEventListener('change', go);
      if (opts.preview) inp.addEventListener('input', () => { const v = inp.value.trim(); if (/^-?\d+(\.\d+)?$/.test(v)) opts.preview(+v); });
      return inp;
    };
    // While a colour value is dragged or typed, the row's swatch follows it; the value is saved on release or Enter.
    const SW_PARAMS = new Set(['cct', 'tint', 'hue', 'sat', 'x', 'y', 'red', 'green', 'blue']);
    const preview = (r, p) => SW_PARAMS.has(p) ? v => { const sw = box.querySelector(`.pdsw[data-f="${CSS.escape(r.f)}"]`); if (sw) sw.style.background = Q.valueSwatch({ ...r.values, [p]: v }) || 'transparent'; } : null;
    const tickAll = h('input', { type: 'checkbox', class: 'pick', title: 'Tick all', checked: d.rows.length && detTicked.size === d.rows.length,
      onchange: e => { detTicked = e.target.checked ? new Set(d.rows.map(r => r.f)) : new Set(); palDetail(true); } });
    const nT = detTicked.size;
    const bulk = h('tr', { class: 'bulk' }, h('td', {}, tickAll), h('td', { colspan: 2, class: 'dim m' }, nT ? `TICKED (${nT})` : ''),
      colourCol ? h('td', {}, h('button', { class: 'mini', disabled: !colourOf([...detTicked]).length, title: 'Colour picker for the ticked fixtures', onclick: () => pick([...detTicked]) }, 'PICK…')) : null,
      ...d.params.map(p => h('td', {}, num('', v => { if (v !== null) send([...detTicked], p, v); }, { p, disabled: !nT, ph: nT ? U(p) : '', title: `Set ${U(p)} on the ticked fixtures` }))),
      h('td', {}, h('button', { class: 'mini danger', disabled: !nT, title: 'Remove the ticked fixtures from this palette', onclick: async () => {
        if (await Q.confirm(`Remove ${nT} fixture${nT > 1 ? 's' : ''} from ${palLabel(id)}?`, 'REMOVE', true)) { send([...detTicked], '*', null); detTicked = new Set(); }
      } }, 'REMOVE')));
    const rows = d.rows.map(r => h('tr', { class: detTicked.has(r.f) ? 'sel' : '' },
      h('td', {}, h('input', { type: 'checkbox', class: 'pick', checked: detTicked.has(r.f), onchange: e => { e.target.checked ? detTicked.add(r.f) : detTicked.delete(r.f); palDetail(true); } })),
      h('td', { class: 'pf' }, Q.chNo(r.f)), h('td', { class: 'pl' }, U(r.label || ''), Object.keys(r.values).length ? null : h('span', { class: 'pdtype-tag', title: 'Only the values set for its fixture type' }, 'TYPE')),
      colourCol ? h('td', {}, Q.show.gamuts?.[r.profile]?.kind ? h('button', { class: 'pdsw', 'data-f': r.f, title: `Colour picker: ${U(r.label || r.f)}`, onclick: () => pick([r.f]),
        style: { background: Q.valueSwatch(r.values) || 'transparent' } }, Q.valueSwatch(r.values) ? '' : '…') : null) : null,
      ...d.params.map(p => h('td', {}, r.params.includes(p)
        ? num(r.values[p], v => send([r.f], p, v), { p, preview: preview(r, p), ph: r.type?.[p] != null ? fmtV(r.type[p]) : '—', start: r.type?.[p],
            title: r.values[p] == null && r.type?.[p] != null ? `${U(r.label || r.f)} ${U(p)}: ${fmtV(r.type[p])} from its fixture type` : `${U(r.label || r.f)} ${U(p)}. Blank takes it out.` })
        : h('span', { class: 'dim' }, ''))),
      h('td', {}, Object.keys(r.values).length ? h('button', { class: 'mini', title: 'Remove this fixture from the palette', onclick: () => send([r.f], '*', null) }, '×') : null)));
    // Column groups over the value columns: INTENSITY, COLOUR, OTHER.
    const CLS_LABEL = { intensity: 'INTENSITY', color: 'COLOUR', other: 'OTHER' }, clsRuns = [];
    for (const p of d.params) { const c = d.classes?.[p] || 'other', last = clsRuns[clsRuns.length - 1]; if (last?.[0] === c) last[1]++; else clsRuns.push([c, 1]); }
    const own = d.rows.filter(r => Object.keys(r.values).length);
    const bunches = new Map();
    for (const r of own) {
      const key = JSON.stringify(r.values);
      if (!bunches.has(key)) bunches.set(key, { values: r.values, rows: [] });
      bunches.get(key).rows.push(r);
    }
    const usedBy = d.usedBy || { looks: [], overlays: [], fx: [] };
    const usedLine = (label, names) => names.length ? h('div', { class: 'm' }, `${label}: ${names.map(U).join(', ')}`) : null;
    const stored = new Set(own.map(r => r.f));
    const hasParam = (fid, p) => (Q.show.fixtures[fid]?.params || []).includes(p);
    const seedFor = fid => {
      const sample = own[0]?.values || d.byType[0]?.values || {};
      const copied = Object.fromEntries(Object.entries(sample).filter(([p]) => hasParam(fid, p)));
      if (Object.keys(copied).length) return copied;
      if ((kind === 'intensity' || kind === 'all') && hasParam(fid, 'intensity')) return { intensity: 100 };
      if (hasParam(fid, 'cct')) return { cct: 5600 };
      if (hasParam(fid, 'hue')) return { hue: 0, ...(hasParam(fid, 'sat') ? { sat: 0 } : {}) };
      if (hasParam(fid, 'red')) return { red: 100, ...(hasParam(fid, 'green') ? { green: 100 } : {}), ...(hasParam(fid, 'blue') ? { blue: 100 } : {}) };
      const p = (Q.show.fixtures[fid]?.params || [])[0];
      return p ? { [p]: 0 } : null;
    };
    const addFixtures = async ids => {
      const set = {};
      for (const fid of ids) { const vals = seedFor(fid); if (vals) set[fid] = vals; }
      if (!Object.keys(set).length) return Q.toast('THAT FIXTURE HAS NO PARAMETER THIS PALETTE CAN STORE', true);
      const r = await Q.send({ op: 'palvalue', id, set });
      if (r.ok !== false) palDetail(true);
    };
    const spaceOf = Q.space;
    const candidates = Object.entries(Q.show.fixtures).filter(([fid, F]) => !stored.has(fid) && F.space === spaceOf);
    const findFx = h('input', { placeholder: 'Find a fixture', title: 'Filter the fixtures you can add' });
    const fxSel = h('select', { title: 'A fixture in this space that is not stored in the palette' }, h('option', { value: '' }, candidates.length ? 'FIXTURE…' : 'EVERY FIXTURE IN THIS SPACE IS IN IT'));
    const paintFx = () => {
      const q = findFx.value.trim().toLowerCase();
      const cur = fxSel.value;
      fxSel.replaceChildren(h('option', { value: '' }, 'FIXTURE…'), ...candidates.filter(([fid, F]) => !q || fid.toLowerCase().includes(q) || String(F.label || '').toLowerCase().includes(q) || Q.chNo(fid).includes(q)).slice(0, 200).map(([fid, F]) => h('option', { value: fid }, `${Q.chNo(fid)} · ${F.label || fid}`)));
      if ([...fxSel.options].some(o => o.value === cur)) fxSel.value = cur;
    };
    findFx.addEventListener('input', paintFx);
    paintFx();
    const selectedExtra = [...selectedFixtures()].filter(fid => Q.show.fixtures[fid] && !stored.has(fid));
    const members = h('div', { class: 'pdmembers' },
      h('div', { class: 'hd' }, 'FIXTURES', h('span', { class: 'r' }, String(stored.size))),
      h('div', { class: 'k' }, 'ADD OR REMOVE'),
      h('div', { class: 'row' }, findFx, fxSel, h('button', { onclick: () => { if (fxSel.value) addFixtures([fxSel.value]); } }, 'ADD FIXTURE'),
        selectedExtra.length ? h('button', { title: 'Add the fixtures selected in the programmer', onclick: () => addFixtures(selectedExtra) }, `ADD SELECTED ${selectedExtra.length}`) : null),
      stored.size ? h('div', { class: 'pdmem' }, own.map(r => h('div', { class: 'pdline' },
        h('b', {}, `${Q.chNo(r.f)} · ${U(r.label || r.f)}`),
        h('button', { class: 'mini danger', title: 'Take this fixture out of the palette', onclick: () => send([r.f], '*', null) }, 'REMOVE')))) : h('div', { class: 'dim m' }, 'No fixture is stored on its own.'));
    const board = h('div', { class: 'pdboard' },
      h('div', { class: 'hd' }, 'BY FIXTURE TYPE', h('span', { class: 'r' }, String(d.byType.length))),
      d.byType.length
        ? d.byType.map(t => h('div', { class: 'pdline' }, h('b', {}, U(t.name)), h('span', {}, Object.entries(t.values).map(([p, v]) => `${U(p)} ${fmtV(v)}`).join(' · '))))
        : h('div', { class: 'dim m' }, 'NONE'),
      h('div', { class: 'hd' }, 'OVERRIDES', h('span', { class: 'r' }, `${own.length} FIXTURE${own.length === 1 ? '' : 'S'}`)),
      bunches.size
        ? [...bunches.values()].map(({ values, rows: rs }) => h('div', { class: 'pdline' },
          h('b', { title: rs.map(r => r.label || r.f).join(', ') }, `${rs.map(r => r.f).join(', ')} · ${[...new Set(rs.map(r => r.label).filter(Boolean))].join(', ') || 'FIXTURE'}`),
          h('span', {}, Object.entries(values).map(([p, v]) => `${U(p)} ${fmtV(v)}`).join(' · '))))
        : h('div', { class: 'dim m' }, 'NONE'),
    );
    const side = h('div', {},
      h('div', { class: 'hd' }, 'USED BY', h('span', { class: 'r' }, String(usedBy.looks.length + usedBy.overlays.length + usedBy.fx.length))),
      usedBy.looks.length || usedBy.overlays.length || usedBy.fx.length
        ? h('div', {}, usedLine('LOOKS', usedBy.looks), usedLine('OVERLAYS', usedBy.overlays), usedLine('FX', usedBy.fx))
        : h('div', { class: 'dim m' }, 'NONE'),
      );
    const swatch = (own[0] && Q.valueSwatch(own[0].values)) || Q.show.presets[id]?.colour || 'var(--p2)';
    $('#pdetbody').replaceChildren(
      h('div', { class: 'pdhead' },
        h('i', { class: 'psq lg', style: { background: swatch } }),
        h('div', {}, h('b', {}, palLabel(id)), h('div', { class: 'dim' }, U(d.name))),
        colourCol ? h('button', { id: 'pdcolour', onclick: () => {
          const host = $('#ppick'), fs = colourOf(detTicked.size ? [...detTicked] : d.rows.map(r => r.f));
          const sig = `${id}:${fs.join(',')}`;
          if (host?.dataset.sig === sig && host.childElementCount) { host.replaceChildren(); host.dataset.sig = ''; syncPalTools(); return; }
          pick(fs);
        } }, 'COLOUR') : null,
        h('button', { id: 'pdvalues', class: palValues ? 'on' : '', onclick: () => { palValues = !palValues; syncPalTools(); } }, 'VALUES')),
      h('div', { class: 'pdacts' },
        h('button', { onclick: () => Q.line(palRef(id)) }, 'PREVIEW TO STAGE'),
        h('button', { class: 'on', onclick: () => Q.line(`UPDATE ${palRef(id)}`) }, 'UPDATE'),
        h('button', { onclick: () => ask(`Label for ${palLabel(id)}:`, v => `LABEL ${palRef(id)} ${v}`, Q.show.presets[id]?.name) }, 'LABEL…'),
        h('button', { class: 'danger', onclick: async () => { if (await Q.confirm(`DELETE ${palLabel(id)}?`, 'DELETE', true)) { Q.send({ op: 'delete', kind: 'preset', id }); palPick = null; } } }, 'DELETE…')),
      board,
      members);
    $('#pused').replaceChildren(side);
    $('#pdtable').replaceChildren(
      h('div', { class: 'hd' }, 'FIXTURES'),
      d.rows.length ? h('div', { class: 'pdscroll' }, h('table', { class: 't pdtab' },
        h('tr', { class: 'pdcls' }, h('th', { colspan: colourCol ? 4 : 3 }, ''), ...clsRuns.map(([c, n]) => h('th', { colspan: n, class: 'c-' + c }, CLS_LABEL[c])), h('th', {}, '')),
        h('tr', {}, h('th', {}, ''), h('th', {}, '#'), h('th', {}, 'FIXTURE'), colourCol ? h('th', {}, 'COLOUR') : null, ...d.params.map(p => h('th', { class: 'c-' + (d.classes?.[p] || 'other') }, U(p))), h('th', {}, '')),
        bulk, rows)) : h('p', { class: 'dim m' }, 'NO FIXTURE VALUES'));
    if (!colourCol) { const host = $('#ppick'); if (host && host.dataset.sig) { host.replaceChildren(); host.dataset.sig = ''; host.dataset.busy = ''; } }
    syncPalTools();
  }

  // ---------- PALETTES ----------
  const KORD = { color: 1, intensity: 2, all: 3 };
  const homeIds = () => new Set(Q.show.spaces.map(S => S.homePalette).filter(Boolean));
  const palSort = Q.sorter('palettes', {
    ref: (a, b) => (KORD[a[1].palette ?? 'all'] ?? 9) - (KORD[b[1].palette ?? 'all'] ?? 9) || (a[1].number ?? Infinity) - (b[1].number ?? Infinity),
    name: Q.byText(([, P]) => P.name), kind: Q.byText(([, P]) => P.palette || 'all'),
  }, { key: 'ref', dir: 1 });
  // PALETTES: tap a row to apply it to the selection; UPDATE, LABEL and DELETE are on that row's detail panel.
  // The home palette is not in the list: HOME PALETTE… opens its editor in place of the list (AC, Dec 6).
  let palPick = null, homeView = false, palKind = 'color';
  const PAL_KIND = { color: 'COLOUR', intensity: 'INTENSITY', all: 'PRESET' };
  const PAL_TABS = [['color', 'COLOUR'], ['intensity', 'INTENSITY'], ['all', 'PRESET']];
  Q.addPage('palettes', {
    // Delete key: the palette last tapped (asks first).
    async del() {
      if (homeView || !palPick || !Q.show.presets[palPick]) return false;
      const id = palPick;
      if (await Q.confirm(`DELETE ${palLabel(id)}?`, 'DELETE', true)) { Q.send({ op: 'delete', kind: 'preset', id }); palPick = null; }
      return true;
    },
    mount(root) {
      // One RECORD control: CP colour, IP intensity, PRESET everything, or a named palette.
      const rec = h('span', { class: 'recseg', title: 'Set the programmer, then record: CP colour, IP intensity, PRESET everything' }, h('span', { class: 'ttl' }, 'RECORD'),
        h('div', { class: 'seg' },
          ...[['CP', 'CP', 'colour palette'], ['IP', 'IP', 'intensity palette'], ['PR', 'PRESET', 'preset']].map(([k, l, w]) => h('button', { title: `Record a ${w} (${l} n)`, onclick: () => ask(`Record a ${w} (${l}). Number:`, v => `RECORD ${k} ${v}`) }, l)),
          h('button', { title: 'Record palette by name', onclick: () => ask('Record a named palette. Name:', v => `RECORD PALETTE ${v}`) }, 'NAMED')));
      const acts = h('span', { class: 'palacts', id: 'palacts' });
      root.append(h('div', { class: 'pad' },
        Q.toolbar('paltitle', Q.findBox('palq', 'FIND: CP 5, PRESET 5, NAME OR KIND'), 'palqcount', h('span', { class: 'row' }, acts, rec)),
        h('div', { class: 'seg palkinds', id: 'palkinds' }),
        h('div', { class: 'hd pprog', id: 'pprog' }),
        h('div', { class: 'palsplit', id: 'psplit' }, h('div', { class: 'pallist' }, h('div', { class: 'palgrid', id: 'ptab' })),
          h('div', { class: 'panel paldet', id: 'pdet', hidden: true },
            h('div', { class: 'pdsum', id: 'pdsum' }, h('div', { id: 'pdetbody' }), h('div', { class: 'pdside', id: 'pused' })),
            h('div', { class: 'pdtools', id: 'pdtools' }, h('div', { id: 'ppick' }), h('div', { id: 'pdtable', hidden: true })))),
        h('div', { class: 'panel homepal', id: 'phome', hidden: true })));
      $('#paltitle').textContent = 'PALETTES';
    },
    render() {
      const home = homeIds();
      const q = Q.findText('palq');
      if (q && homeView) homeView = false;
      $('#psplit').hidden = homeView; $('#phome').hidden = !homeView;
      if (homeView) homePalette();
      const all = Object.entries(Q.show.presets).filter(([id]) => !home.has(id));
      if (palPick && !Q.show.presets[palPick]) palPick = null;
      const kindOf = P => P.palette || 'all';
      const counts = { color: 0, intensity: 0, all: 0 };
      for (const [, P] of all) counts[kindOf(P)] = (counts[kindOf(P)] || 0) + 1;
      if (palPick && kindOf(Q.show.presets[palPick]) !== palKind) palKind = kindOf(Q.show.presets[palPick]);
      Q.region($('#palkinds'), JSON.stringify([palKind, counts]), () => [
        ...PAL_TABS.map(([k, l]) => h('button', { class: palKind === k ? 'sel' : '', onclick: () => { palKind = k; if (palPick && kindOf(Q.show.presets[palPick]) !== k) { palPick = null; const host = $('#ppick'); if (host) { host.replaceChildren(); host.dataset.sig = ''; } } Q.render(); } }, `${l} ${counts[k] || 0}`)),
        h('button', { disabled: true, class: 'more' }, 'FOCUS'),
        h('button', { disabled: true, class: 'more' }, 'BEAM')]);
      const sp = Q.show.spaces.find(s => s.id === Q.space), st = Q.spaceState(Q.space);
      const live = st.look ? (Q.show.looks[st.look]?.name || st.look) : 'OFF';
      $('#pprog').textContent = `${(sp?.name || Q.space || '').toUpperCase()} · PROGRAM: ${String(live).toUpperCase()}${st.onAir ? ' · ON AIR' : ''}`;
      const matched = all.filter(([id, P]) => !q || palLabel(id).toLowerCase().includes(q) || palRef(id).toLowerCase().includes(q) || String(P.number ?? '').startsWith(q) || P.name.toLowerCase().includes(q) || PAL_KIND[kindOf(P)].toLowerCase().includes(q));
      const rows = palSort.apply(matched.filter(([, P]) => kindOf(P) === palKind));
      if (rows.length && (!palPick || kindOf(Q.show.presets[palPick]) !== palKind)) palPick = rows[0][0];
      $('#palqcount').textContent = `${rows.length} ${PAL_KIND[palKind]}`;
      const palMenu = (id, P) => [
        { label: 'APPLY TO SELECTION', run: () => Q.line(palRef(id)) },
        { label: 'UPDATE', run: () => Q.line(`UPDATE ${palRef(id)}`) },
        { label: 'LABEL…', run: () => ask(`Label for ${palLabel(id)}:`, v => `LABEL ${palRef(id)} ${v}`, P.name) },
        { label: 'DELETE…', danger: true, run: async () => { if (await Q.confirm(`DELETE ${palLabel(id)}?`, 'DELETE', true)) { Q.send({ op: 'delete', kind: 'preset', id }); palPick = null; } } },
      ];
      Q.region($('#palacts'), String(homeView), () =>
        h('button', { class: homeView ? 'on' : '', title: 'Resting colour per fixture type for this space', onclick: () => { homeView = !homeView; Q.render(); } }, homeView ? '← ALL PALETTES' : 'HOME PALETTE…'));
      if (homeView) return;
      palDetail();
      const recKind = { color: ['CP', 'a colour palette (CP). Number:'], intensity: ['IP', 'an intensity palette (IP). Number:'], all: ['PRESET', 'a preset. Number:'] }[palKind];
      const cardsKey = JSON.stringify([palKind, rows.map(([id, P]) => [id, P.number, P.name, P.colour, id === palPick])]);
      Q.region($('#ptab'), cardsKey, () => [...rows.map(([id, P]) => { const k = kindOf(P);
          return h('button', { 'data-row': id, class: `rowtap pk-${k} palcard` + (id === palPick ? ' sel' : ''),
            // Tap posts the noun (CP 5). Fixtures selected: it applies to them. Nothing selected: it opens as the record
            // target (bare UPDATE and LABEL act on it). The row opens either way.
            onclick: () => { palPick = id; Q.line(palRef(id), {}, { quiet: !selectedFixtures().size }); Q.render(); },
            // Right-click / long press: the detail panel's actions for this palette.
            ...Q.contextMenu(() => { palPick = id; Q.render(); return palMenu(id, P); }) },
            h('i', { class: 'psq', style: { background: P.colour || 'var(--p2)' } }),
            h('span', { class: 'pcopy' }, h('b', {}, P.number != null ? palLabel(id) : ''), h('span', {}, U(P.name)))); }),
        h('button', { class: 'palcard new', onclick: () => ask(`Record ${recKind[1]}`, v => `RECORD ${recKind[0]} ${v}`) }, '+ NEW')]);
    },
  });
})();
