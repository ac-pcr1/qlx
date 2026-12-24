// QLX web UI: STAGE, the stage map. One space at a time, every fixture in its level and colour.
// One page, one layout, in RUN and EDIT (AC, Dec 13). The corner label says which:
//   RUN > STAGE   LIVE. A read-only monitor of what goes out: no selection, nothing typed into MANUAL, no TAKE,
//                 no PLACE. Only the space and the layout (PLAN / GROUPS / TYPES) change, and those are views.
//   EDIT > STAGE  EDITING. Select fixtures (the selection posts to the PROGRAMMER line) and flip the view:
//     LIVE  what goes out.  PROG  with the programmer, even on air (where the blind work shows).
//     NEXT  a look as it would be with TAKE (preview before take).
// Three layouts:
//   PLAN    fixtures where the show file's fixtures.<id>.map says ({ x, y } in % of the plan). With none placed they
//           line up in rows; with some placed, the rest wait in a strip under the plan. EDIT > PLACE drags them on
//           and off the plan, FROM VIEWER takes the viewer pack's rig as a top-down plan ({ op: 'place' }).
//   GROUPS  compact tiles in sections, one per show group: each fixture in the smallest group it belongs to.
//   TYPES   compact tiles in sections, one per fixture type.
// A big rig with nothing placed opens on GROUPS. Tap a fixture to select it. Ctrl toggles, Shift selects through
// from the last tap. ONE, ADD and THRU match those. A section's name selects the whole section.
(() => {
  const Q = window.QLX, { h, $ } = Q;
  // Every EDIT visit opens on PROG: a remembered NEXT (an after-TAKE preview) reads as live levels that never move.
  let view = 'stage', look = null, timer = null, prev = null, pending = null, leaving = false;
  let layoutPick = ['plan', 'groups', 'types'].includes(Q.store.get('qlx.stage.layout')) ? Q.store.get('qlx.stage.layout') : null;
  let placing = false, viewerPack = null, roomEd = false;
  const folded = new Set((() => { try { return JSON.parse(Q.store.get('qlx.stage.fold') || '[]'); } catch { return []; } })());
  const previewKey = S => JSON.stringify([S?.id, look, Q.show?.seq]);
  const up = s => String(s ?? '').toUpperCase();
  // RUN holds only ways to operate the show, so RUN > STAGE never changes output (AC, Dec 13).
  const monitor = () => Q.mode !== 'edit';
  const viewNow = () => (monitor() ? 'live' : view);
  const uiScale = () => parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--ui-scale')) || 1;

  const DENSE_FIXTURES = 100;          // above this, with nothing placed, a space opens on GROUPS
  const BROAD_GROUP_SHARE = 0.5;       // a group holding more than this share of the space ("All set") is no section
  const WIDE_SECTION = 24;             // sections with more tiles take a whole row
  const SMALL_SECTION_COLS = 12;       // a small section is at most this many tiles across
  const FIXTURE_WIDTH_PX = 58;
  const PICK_RADIUS_PX = 48;
  const DRAG_START_PX = 4;             // a press that moves less than this is a tap, not a move
  const PLAN_ASPECT = 16 / 9;          // .smap aspect-ratio
  const PLAN_MARGIN = 0.08;            // FROM VIEWER leaves this much of the plan clear at each edge

  let els = new Map();        // fixture id -> its element (plan dot or tile)
  let planEls = new Map();    // fixture id -> plan dot (pointer clicks there pick the nearest)
  let sections = [];          // [{ ids, sum }] for the folded-section summaries

  const byChannel = (a, b) => Q.chKey(a) - Q.chKey(b) || String(a).localeCompare(String(b));
  const placedIn = S => S.fixtures.filter(id => Q.show.fixtures[id].map);
  const layoutOf = S => layoutPick || (placedIn(S).length || S.fixtures.length <= DENSE_FIXTURES ? 'plan' : 'groups');
  const fixWord = id => (/^\d+$/.test(String(id)) ? `CH ${id}` : `FIX ${id}`);
  // CH 1 THRU 20 + CH 25 + FIX win-1: a section as one selection line.
  function selectionLine(ids) {
    const parts = [];
    for (let k = 0; k < ids.length; k++) {
      if (!/^\d+$/.test(ids[k])) { parts.push(fixWord(ids[k])); continue; }
      let j = k;
      while (j + 1 < ids.length && /^\d+$/.test(ids[j + 1]) && +ids[j + 1] === +ids[j] + 1) j++;
      parts.push(j > k ? `CH ${ids[k]} THRU ${ids[j]}` : `CH ${ids[k]}`);
      k = j;
    }
    return parts.join(' + ');
  }

  // ---- sections ----
  function groupMembers(ref, seen = new Set()) {
    if (seen.has(ref)) return [];
    seen.add(ref);
    const G = Q.show.groups[ref];
    if (!G) return Q.show.fixtures[ref] ? [ref] : [];
    return [...new Set((G.members || []).flatMap(m => groupMembers(m, seen)))];
  }
  function groupSections(S) {
    const inSpace = new Set(S.fixtures), broad = S.fixtures.length * BROAD_GROUP_SHARE;
    const groups = Object.entries(Q.show.groups).map(([id, G]) => ({ id, G, ids: groupMembers(id).filter(f => inSpace.has(f)) }))
      .filter(g => g.ids.length && g.ids.length <= broad);
    const groupNo = g => (Number.isFinite(g.G.number) ? g.G.number : Infinity);
    const home = new Map();
    for (const g of groups) for (const f of g.ids) {
      const cur = home.get(f);
      if (!cur || g.ids.length < cur.ids.length || (g.ids.length === cur.ids.length && groupNo(g) < groupNo(cur))) home.set(f, g);
    }
    const out = groups.map(g => ({ g, ids: g.ids.filter(f => home.get(f) === g).sort(byChannel) })).filter(x => x.ids.length)
      .sort((a, b) => groupNo(a.g) - groupNo(b.g) || String(a.g.G.name).localeCompare(String(b.g.G.name)))
      .map(({ g, ids }) => ({ key: `g:${g.id}`, name: g.G.name || g.id, ids, select: `GROUP ${g.G.number ?? g.id}` }));
    const rest = S.fixtures.filter(f => !home.has(f)).sort(byChannel);
    if (rest.length) out.push({ key: 'g:', name: 'Not in a group', ids: rest, select: selectionLine(rest) });
    return out;
  }
  function typeSections(S) {
    const types = new Map();
    for (const f of S.fixtures) {
      const t = Q.show.fixtures[f].type || Q.show.fixtures[f].profile;
      if (!types.has(t)) types.set(t, []);
      types.get(t).push(f);
    }
    return [...types].map(([t, ids]) => ({ key: `t:${t}`, name: t, ids: ids.sort(byChannel) }))
      .sort((a, b) => byChannel(a.ids[0], b.ids[0]))
      .map(s => ({ ...s, select: selectionLine(s.ids) }));
  }

  // ---- placing (EDIT > PLACE) ----
  const clampPct = n => Math.round(Math.min(100, Math.max(0, n)) * 10) / 10;
  async function place(positions, what) {
    const r = await Q.send({ op: 'place', positions });
    if (r.ok === false) Q.toast(r.message || 'NOT PLACED', true);
    else if (what) Q.feedback(what);
    return r;
  }
  function startDrag(e, id) {
    if (!placing || (e.button != null && e.button > 0)) return;
    e.preventDefault();
    const x0 = e.clientX, y0 = e.clientY;
    let ghost = null;
    const move = ev => {
      if (!ghost && Math.hypot(ev.clientX - x0, ev.clientY - y0) < DRAG_START_PX) return;
      if (!ghost) { ghost = h('div', { class: 'stage-ghost' }, Q.chNo(id)); document.body.append(ghost); }
      ghost.style.left = `${ev.clientX}px`; ghost.style.top = `${ev.clientY}px`;
    };
    const stop = () => {
      removeEventListener('pointermove', move); removeEventListener('pointerup', drop); removeEventListener('pointercancel', stop);
      ghost?.remove();
    };
    const drop = ev => {
      const moved = !!ghost;
      stop();
      if (!moved) return;
      const inside = el => { const r = el?.getBoundingClientRect(); return r && r.width && ev.clientX >= r.left && ev.clientX <= r.right && ev.clientY >= r.top && ev.clientY <= r.bottom ? r : null; };
      const plan = inside($('#smap'));
      if (plan) return place({ [id]: { x: clampPct(((ev.clientX - plan.left) / plan.width) * 100), y: clampPct(((ev.clientY - plan.top) / plan.height) * 100) } }, `PLACED ${Q.chNo(id)}`);
      if (inside($('#stray')) && Q.show.fixtures[id].map) return place({ [id]: null }, `${Q.chNo(id)} OFF THE PLAN`);
    };
    addEventListener('pointermove', move); addEventListener('pointerup', drop); addEventListener('pointercancel', stop);
  }
  // The viewer pack's rig seen from above (x across, z down the plan), turned so the camera side is at the bottom,
  // scaled to fit the plan with its proportions kept.
  function planFromRig(points, camera) {
    const xs = points.map(([, p]) => p[0]), zs = points.map(([, p]) => p[2]);
    const x0 = Math.min(...xs), x1 = Math.max(...xs), z0 = Math.min(...zs), z1 = Math.max(...zs);
    const cx = (x0 + x1) / 2, cz = (z0 + z1) / 2;
    const flip = Array.isArray(camera?.pos) && camera.pos[2] < cz ? -1 : 1;
    const usable = 1 - 2 * PLAN_MARGIN;
    const scale = Math.min(x1 > x0 ? (usable * PLAN_ASPECT) / (x1 - x0) : Infinity, z1 > z0 ? usable / (z1 - z0) : Infinity);
    const k = Number.isFinite(scale) ? scale : 0; // plan heights per model unit
    return Object.fromEntries(points.map(([id, p]) => [id, {
      x: clampPct(50 + ((flip * (p[0] - cx) * k) / PLAN_ASPECT) * 100),
      y: clampPct(50 + flip * (p[2] - cz) * k * 100),
    }]));
  }
  async function placeFromViewer(S) {
    const info = await Q.call('GET', '/api/viewer').catch(() => null);
    if (!info?.ok || !info.pack?.fixtures) return Q.toast('NO VIEWER PACK ON THIS SERVER', true);
    const rig = await Q.call('GET', '/viewer/pack/rig.json').catch(() => null);
    const inSpace = new Set(S.fixtures);
    const isPos = p => Array.isArray(p) && p.length === 3 && p.every(Number.isFinite);
    const points = Object.entries(rig?.fixtures || {})
      .filter(([id, f]) => inSpace.has(id) && isPos(f?.pos))
      .map(([id, f]) => [id, f.pos]);
    // Dimmers sit at their circuit's box, found by DMX address. Only the ones that carry levels: the rest just
    // hold the show's preheat and would bury the plan.
    const byAddress = rig?.dimmers?.at || {}, dimUniverse = rig?.dimmers?.universe;
    const named = new Set(points.map(([id]) => id));
    const dimmerPoints = S.fixtures.map(id => [id, Q.show.fixtures[id]])
      .filter(([id, F]) => !named.has(id) && F?.live && F.universe === dimUniverse && isPos(byAddress[F.address]?.pos))
      .map(([id, F]) => [id, byAddress[F.address].pos]);
    points.push(...dimmerPoints);
    if (!points.length) return Q.toast(`VIEWER PACK ${up(info.pack.name)} HAS NO FIXTURES IN ${up(S.name)}`, true);
    const already = points.filter(([id]) => Q.show.fixtures[id].map).length;
    const dimNote = dimmerPoints.length ? ` (${dimmerPoints.length} DIMMERS THAT CARRY LEVELS, AT THEIR CIRCUIT BOXES)` : '';
    const pick = await Q.choose(`PLACE ${points.length} OF ${S.fixtures.length} FIXTURES WHERE VIEWER PACK ${up(info.pack.name)} HANGS THEM${dimNote}?${already ? ` ${already} ALREADY ON THE PLAN MOVE.` : ''}`,
      [{ id: 'cancel', label: 'CANCEL' }, { id: 'place', label: 'PLACE', cls: 'on' }]);
    if (pick === 'place') await place(planFromRig(points, rig.camera), `PLACED ${points.length} FROM THE VIEWER`);
  }
  async function clearPlan(S) {
    const ids = placedIn(S);
    if (!ids.length) return;
    const pick = await Q.choose(`TAKE ALL ${ids.length} FIXTURES IN ${up(S.name)} OFF THE PLAN? UNDO PUTS THEM BACK.`,
      [{ id: 'cancel', label: 'CANCEL' }, { id: 'clear', label: 'CLEAR PLAN', cls: 'on' }]);
    if (pick === 'clear') await place(Object.fromEntries(ids.map(id => [id, null])), 'PLAN CLEARED');
  }

  // ---- picking ----
  // On a dense plan the dots still overlap top to bottom (dot, number, label and level are taller than a row), so a
  // pointer click goes to the fixture whose dot and number are nearest, not to whichever button is drawn on top.
  // A keyboard click (detail 0) keeps the focused button.
  function nearestFixture(e, fallbackId) {
    if (!e.detail) return fallbackId;
    let bestId = fallbackId, bestDistance = Infinity;
    for (const [id, el] of planEls) {
      const dot = el.querySelector('i'), num = el.querySelector('b');
      if (!dot || !num) continue;
      const a = dot.getBoundingClientRect(), b = num.getBoundingClientRect();
      const distance = Math.hypot(e.clientX - (a.left + a.width / 2), e.clientY - (a.top + b.bottom) / 2);
      if (distance < bestDistance) { bestDistance = distance; bestId = id; }
    }
    return bestDistance <= PICK_RADIUS_PX * uiScale() ? bestId : fallbackId;
  }
  function selectedIds() {
    const out = new Set();
    if (monitor()) return out;
    for (const t of Q.bar?.targets || []) {
      const minus = t.startsWith('-'), body = t.replace(/^-/, '');
      const [kind, ref] = body.split(/:(.*)/s);
      let ids = [];
      if (kind === 'fix') ids = [ref];
      else if (kind === 'group') ids = groupMembers(ref);
      else if (kind === 'range') { const [a, b] = ref.split('-').map(Number); for (let n = Math.min(a, b); n <= Math.max(a, b); n++) ids.push(String(n)); }
      else if (kind === 'addr') ids = Q.atAddress(ref);
      for (const id of ids) minus ? out.delete(id) : out.add(id);
    }
    return out;
  }

  // ---- drawing ----
  function paint() {
    const S = Q.spaceOf(); if (!S || !$('#smap')) return;
    const v = viewNow();
    const sw = v === 'next' ? (prev?.key === previewKey(S) ? prev.frame : null) : Q.levels[S.id];
    const before = v === 'next' ? sw?.program : Q.priorLevels[S.id], sel = selectedIds();
    const index = new Map(S.fixtures.map((id, k) => [id, k]));
    for (const [id, el] of els) {
      const k = index.get(id); if (k == null) continue;
      const i = sw?.i[k], c = sw?.c[k] || '#e8e8e8';
      el.classList.toggle('sel', sel.has(id));
      el.style.setProperty('--c', c); el.style.setProperty('--a', String(0.1 + 0.9 * (i ?? 0) / 100));
      Q.paintIntensity(el.querySelector('em'), Number.isFinite(i) ? String(i) : '',
        Q.hasIntensity(id) ? Q.intensityDirection(before?.i[k], i) : '');
    }
    for (const s of sections) {
      if (!s.sum) continue;
      const levels = s.ids.map(id => sw?.i[index.get(id)]).filter(Number.isFinite);
      const lit = levels.filter(v => v > 0);
      const text = lit.length ? `${lit.length} LIT · AVG ${Math.round(lit.reduce((a, b) => a + b, 0) / lit.length)}%` : 'ALL OUT';
      if (s.sum.textContent !== text) s.sum.textContent = text;
    }
  }
  const titleOf = id => { const F = Q.show.fixtures[id]; return `${Q.chNo(id)} ${F.label} · ${F.type || F.profile} · ${F.universe}/${F.address} · ${F.params.join(' ')}`; };
  function tile(id, order) {
    const el = h('button', { class: 'stile', title: titleOf(id),
      onpointerdown: e => startDrag(e, id),
      onclick: e => { if (!placing && !monitor()) Q.pick(e, id, order); } }, h('b', {}, Q.chNo(id)), h('em'));
    els.set(id, el);
    return el;
  }
  function sectionBox(S, sec, order, { foldable = true, hint = null } = {}) {
    const key = `${S.id}|${sec.key}`, isFolded = foldable && folded.has(key);
    const sum = h('span', { class: 'sum' });
    sections.push({ ids: sec.ids, sum });
    const wide = sec.ids.length > WIDE_SECTION;
    return h('section', { class: `ssec${wide ? ' wide' : ''}${isFolded ? ' folded' : ''}`, ...(sec.id ? { id: sec.id } : {}) },
      h('div', { class: 'hd' },
        foldable ? h('button', { class: 'fold', title: isFolded ? 'Show the fixtures' : 'Fold to one line', onclick: () => {
          isFolded ? folded.delete(key) : folded.add(key);
          Q.store.set('qlx.stage.fold', JSON.stringify([...folded]));
          build(S, true);
        } }, isFolded ? '▸' : '▾') : null,
        sec.select && !monitor() ? h('button', { class: 'name', title: `Select ${sec.name}`, onclick: () => Q.select(sec.select) }, up(sec.name)) : h('span', { class: 'name' }, up(sec.name)),
        h('span', { class: 'n' }, String(sec.ids.length)), sum, hint ? h('span', { class: 'hint' }, hint) : null),
      isFolded ? null : h('div', { class: 'tiles', style: { gridTemplateColumns: wide ? 'repeat(auto-fill, var(--tile-w))' : `repeat(${Math.min(sec.ids.length, SMALL_SECTION_COLS)}, var(--tile-w))` } },
        sec.ids.map(id => tile(id, order))));
  }
  function planLayout(S, ids) {
    const n = ids.length, cols = Math.max(4, Math.ceil(Math.sqrt(n * 1.8))), rows = Math.ceil(n / cols);
    // A dot is never wider than its column, so neighbours can't overlap and take each other's clicks.
    const width = `min(calc(${FIXTURE_WIDTH_PX}px * var(--ui-scale, 1)), ${(88 / cols).toFixed(3)}%)`;
    return Object.fromEntries(ids.map((id, k) => {
      const r = Math.floor(k / cols), c = k % cols;
      return [id, { x: 6 + (88 * (c + 0.5)) / cols, y: 8 + (84 * (r + 0.5)) / Math.max(rows, 1), width }];
    }));
  }
  function build(S, force = false) {
    const root = $('#stagebody'), layout = layoutOf(S);
    const sig = `${S.id}:${Q.show.seq}:${layout}:${placing}:${Q.mode}`;
    if (!force && root.dataset.sig === sig) return;
    root.dataset.sig = sig;
    els = new Map(); planEls = new Map(); sections = [];
    const map = $('#smap'), tiles = $('#stiles');
    if (layout !== 'plan') {
      const list = layout === 'types' ? typeSections(S) : groupSections(S);
      const order = list.flatMap(s => s.ids);
      map.hidden = true; map.replaceChildren();
      tiles.hidden = false;
      tiles.replaceChildren(...list.map(sec => sectionBox(S, sec, order)));
      return;
    }
    const placed = placedIn(S), order = [...S.fixtures].sort(byChannel);
    const loose = placing || placed.length ? S.fixtures.filter(id => !Q.show.fixtures[id].map).sort(byChannel) : [];
    const pos = placed.length || placing
      ? Object.fromEntries(placed.map(id => [id, Q.show.fixtures[id].map]))
      : planLayout(S, S.fixtures);
    map.hidden = false;
    map.classList.toggle('placing', placing);
    map.replaceChildren(...Object.keys(pos).map(id => {
      const F = Q.show.fixtures[id], p = pos[id];
      const el = h('button', { class: 'fx', style: { left: `${p.x}%`, top: `${p.y}%`, ...(p.width ? { width: p.width } : {}) }, title: titleOf(id),
        onpointerdown: e => startDrag(e, id),
        onclick: e => { if (!placing && !monitor()) Q.pick(e, nearestFixture(e, id), order); } }, h('i'), h('b', {}, Q.chNo(id)), h('span', {}, F.label), h('em'));
      els.set(id, el); planEls.set(id, el);
      return el;
    }));
    tiles.hidden = !loose.length;
    tiles.classList.toggle('placing', placing);
    tiles.replaceChildren(...(loose.length ? [sectionBox(S, { key: 'tray', id: 'stray', name: 'Not on the plan', ids: loose, select: selectionLine(loose) }, order,
      { foldable: false, hint: placing ? 'DRAG ONTO THE PLAN · DRAG BACK HERE TO TAKE OFF' : null })] : []));
  }
  async function fetchNext() {
    const S = Q.spaceOf(); if (viewNow() !== 'next' || !S) return;
    const key = previewKey(S);
    if (pending?.key === key) return;
    const request = { key };
    pending = request;
    const r = await Q.call('GET', `/api/preview?space=${encodeURIComponent(S.id)}&look=${encodeURIComponent(look || '')}`).catch(() => null);
    if (pending !== request) return;
    pending = null;
    if (Q.page !== 'stage' || viewNow() !== 'next' || previewKey(Q.spaceOf()) !== key) return;
    prev = r?.ok ? { key, frame: r } : null;
    paint();
  }

  Q.addPage('stage', {
    keepsSelects: true,
    mount(root) {
      root.append(h('div', { class: 'pad stage' }, h('div', { class: 'row', id: 'sbar' }),
        h('div', { class: 'docked' }, h('div', { id: 'stagebody' }, h('div', { class: 'smap', id: 'smap' }), h('div', { class: 'stiles', id: 'stiles' })))));
      // EDIT: set and record what is selected here (edit.js). RUN > STAGE stays a monitor.
      if (!monitor()) Q.dock.mount(root.querySelector('.docked'));
      leaving = false;
      clearInterval(timer); timer = setInterval(fetchNext, 400);
      Q.call('GET', '/api/viewer').then(r => {
        const pack = r?.ok && r.pack?.fixtures && !r.pack.problems?.length ? r.pack : null;
        // ROOM: the room builder ships with the viewer add-on only (never in -core, where /api/viewer is VIEWER OFF).
        const ed = Q.roomEditorOn(r);
        if (pack?.name !== viewerPack?.name || ed !== roomEd) { viewerPack = pack; roomEd = ed; Q.render(); }
      }).catch(() => {});
    },
    // A forced re-render calls leave() and mount() in one go; only a real page change goes back to STAGE.
    leave() {
      clearInterval(timer); pending = prev = null;
      leaving = true;
      queueMicrotask(() => { if (leaving) view = 'stage'; });
    },
    render() {
      const S = Q.spaceOf(); if (!S) return;
      if (placing && monitor()) placing = false;
      const v = viewNow(), ro = monitor();
      $('.stage')?.classList.toggle('ro', ro);
      Q.wantLevels(v === 'next' ? [] : [S.id], v === 'stage');
      const looks = Object.entries(Q.show.looks).filter(([, L]) => L.space === S.id);
      if (look && Q.show.looks[look]?.space !== S.id) look = null;
      if (v === 'next' && prev?.key !== previewKey(S)) fetchNext();
      const layout = layoutOf(S), placedCount = placedIn(S).length;
      // Only rebuild the bar when what it shows changes, never on a level tick (it holds two dropdowns).
      const bar = $('#sbar'), sig = `${S.id}|${v}|${look}|${Q.show.seq}|${Q.selMode}|${layout}|${placing}|${Q.mode}|${placedCount}|${viewerPack?.name ?? ''}|${roomEd}`;
      if (bar.dataset.sig !== sig) {
        bar.dataset.sig = sig;
        const seg = (items, current, onPick) => h('div', { class: 'seg' }, items.map(([id, l, t]) =>
          h('button', { class: current === id ? 'sel' : '', title: t, onclick: () => { if (current !== id) onPick(id, l); } }, l)));
        // replaceChildren prints null as "null", so the hidden controls are filtered out.
        bar.replaceChildren(...[
          h('span', { class: 'hd' }, 'STAGE'),
          h('select', { onchange: e => Q.setSpace(e.target.value) }, Q.show.spaces.map(x => h('option', { value: x.id, selected: x.id === S.id }, x.name.toUpperCase()))),
          ro ? null : seg([['live', 'LIVE', 'Output'], ['stage', 'PROG', 'Output plus programmer, also when held off stage on air'], ['next', 'NEXT', 'Look preview after TAKE']], v, (id, l) => {
            view = id; pending = prev = null;
            Q.feedback(`STAGE VIEW · ${l}`); Q.render();
          }),
          v === 'next' ? h('select', { onchange: e => {
            look = e.target.value || null; Q.feedback(`STAGE PREVIEW · ${Q.name('look', look)}`); paint(); Q.render();
          } },
            h('option', { value: '' }, 'HOME'), looks.map(([id, L]) => h('option', { value: id, selected: id === look }, L.name.toUpperCase()))) : null,
          v === 'next' ? h('button', { class: look ? 'on' : '', disabled: !look, onclick: () => look && Q.send({ op: 'fire', look }) }, 'TAKE') : null,
          // The plan tools hang off the layout switch, sized like it: they change the plan, they are not a fourth layout.
          h('span', { class: 'slayout' },
            seg([['plan', 'PLAN', 'Fixtures where the plan puts them'], ['groups', 'GROUPS', 'Tiles in sections, one per group'], ['types', 'TYPES', 'Tiles in sections, one per fixture type']], layout, (id, l) => {
              layoutPick = id; Q.store.set('qlx.stage.layout', id); if (id !== 'plan') placing = false;
              Q.feedback(`STAGE LAYOUT · ${l}`); Q.render();
            }),
            layout === 'plan' && Q.mode === 'edit' ? h('button', { class: `plantool${placing ? ' sel' : ''}`, title: 'Drag fixtures onto the plan, around it, or back off it', onclick: () => {
              placing = !placing; Q.feedback(placing ? 'STAGE · PLACE FIXTURES' : 'STAGE · PLACING DONE'); Q.render();
            } }, placing ? 'DONE' : 'PLACE') : null,
            placing && viewerPack ? h('button', { class: 'plantool', title: 'Place fixtures where the viewer pack hangs them, seen from above', onclick: () => placeFromViewer(S) }, 'FROM VIEWER') : null,
            placing && placedCount ? h('button', { class: 'plantool', title: 'Take every fixture in this space off the plan', onclick: () => clearPlan(S) }, 'CLEAR PLAN') : null,
            Q.mode === 'edit' && roomEd ? Q.roomLink('ROOM', { class: 'btn plantool', id: 'roomed' }) : null),
          ro ? null : Q.selModes(),
          h('span', { class: 'dim m fixn' }, layout === 'plan' && (placedCount || placing) ? `${placedCount}/${S.fixtures.length} PLACED` : `${S.fixtures.length} FIXTURES`),
          // Static corner label: which STAGE this is. Never blinks, never moves.
          h('span', { class: `smode ${ro ? 'live' : 'editing'}`, title: ro ? 'RUN: read-only monitor of output' : 'EDIT: selection goes to the programmer' }, ro ? 'LIVE' : 'EDITING')].filter(Boolean));
      }
      build(S);
      paint();
      Q.dock.paint();
    },
    onLevels() { paint(); Q.dock.levels(); },
  });
})();
