// EDIT · FX: which channels an effect runs on. The rig's fixtures as icons, by type, group or place on the plan; tap
// the ones to run it on. What an effect cannot do anything on (a colour effect on a white fixture) is not offered.
//
// The effect's `targets` stay an ordered list of fixture and group ids. A whole group goes in by its id, so the effect
// follows the group; taking one channel out of it leaves the rest as channels. The engine says what order the spread
// runs in and what is skipped (POST /api/fx/preview: `line`, `skipped`).
//
// While an effect is open, a line that only selects (CH 201 THRU 224, + GROUP 6 - CH 210) picks its channels: see `line`.
(() => {
  const Q = window.QLX, { h } = Q;
  const NS = 'http://www.w3.org/2000/svg';
  const up = s => String(s ?? '').toUpperCase();
  const FOLD_OVER = 240;  // a type with more channels than this opens folded: under it, every icon shows
  const BLOCK_OVER = 48, BLOCK = 32; // a longer run of icons is cut into blocks, so a part of it can be picked in one tap
  const UNDO_MAX = 50;

  // ---- icons: the body says what kind of fixture it is, the lens what it can do (one cell white, two warm and cool,
  // three colour). A picked one fills its lens with what the effect puts out.
  const BODY = {
    panel: 'M2 5h20v14H2z', fresnel: 'M6 3h12l3 7-3 11H6L3 10z', par: 'M12 2.5a9.5 9.5 0 1 1 0 19a9.5 9.5 0 1 1 0-19z',
    strip: 'M1 8h22v8H1z', spot: 'M8 2h8v7l3 13H5l3-13z', mover: 'M12 5a7.5 7.5 0 1 1 0 15a7.5 7.5 0 1 1 0-15z',
  };
  const SPAN = { panel: [2, 22], fresnel: [3, 21], par: [2.5, 21.5], strip: [1, 23], spot: [7, 17], mover: [4.5, 19.5] };
  const YOKE = 'M3 13V4.5L6 2h12l3 2.5V13';
  const CELLS = { level: ['#8a8174'], white: ['#94723f', '#6a84a6'], colour: ['#8c4a48', '#4a7a55', '#4a5f9c'] };
  const node = (tag, attrs, ...kids) => {
    const n = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
    n.append(...kids);
    return n;
  };
  const clips = () => node('svg', { class: 'fxclips', width: 0, height: 0, 'aria-hidden': 'true' },
    node('defs', {}, ...Object.entries(BODY).map(([k, d]) => node('clipPath', { id: `fxclip-${k}` }, node('path', { d })))));
  const has = (F, ...params) => params.some(p => F?.params?.includes(p));
  const kindOf = F => {
    const t = `${F?.type || ''} ${F?.profile || ''}`;
    return has(F, 'pan', 'tilt') ? 'mover'
      : /tube|batten|strip|cyc|\bbar\b|pixel/i.test(t) ? 'strip'
      : /cineo|area|miro|skypanel|nova|panel|1x1|litemat/i.test(t) ? 'panel'
      : /\bpars?\b|\bcob\b/i.test(t) ? 'par'
      : /fresnel|force|pl_?1|ls[-_ ]?\d|storm/i.test(t) ? 'fresnel' : 'spot';
  };
  const lensOf = F => (has(F, 'hue') ? 'colour' : has(F, 'cct') ? 'white' : 'level');
  function icon(F) {
    const kind = kindOf(F), [a, b] = SPAN[kind], cells = CELLS[lensOf(F)], w = (b - a) / cells.length;
    return node('svg', { viewBox: '0 0 24 24', class: 'fxicon', 'aria-hidden': 'true', 'data-kind': kind },
      ...(kind === 'mover' ? [node('path', { d: YOKE, class: 'yoke' })] : []),
      node('g', { 'clip-path': `url(#fxclip-${kind})` },
        ...cells.map((fill, i) => node('rect', { x: (a + i * w).toFixed(2), y: 0, width: (w + 0.05).toFixed(2), height: 24, fill })),
        ...cells.slice(1).map((_, i) => node('path', { d: `M${(a + (i + 1) * w).toFixed(2)} 0v24`, class: 'cut' })),
        node('rect', { x: 0, y: 0, width: 24, height: 24, class: 'lit', fill: '#5b6a78' })),
      node('path', { d: BODY[kind], class: 'body' }),
      node('path', { d: 'M3 21L21 3', class: 'cant' }));
  }
  const ABILITY = [['LEVEL', 'intensity'], ['WHITE', 'cct'], ['COLOUR', 'hue'], ['PAN', 'pan']];

  // ---- what the effect needs of a fixture ----
  const WORD = { hue: 'COLOUR', sat: 'COLOUR', cct: 'WHITE TEMPERATURE', intensity: 'LEVEL' };
  // The parameters any one of which is enough; null when a palette or a saved step decides.
  function needs(d) {
    if (d.generator.startsWith('colour_')) return ['hue'];
    if (d.generator === 'pulse' || d.generator === 'random') return [d.settings?.param ?? 'intensity'];
    if (d.generator !== 'chase') return ['intensity'];
    const steps = d.settings?.steps || [];
    return steps.some(s => s.preset || s.set || s.under) ? null : [...new Set(steps.flatMap(s => Object.keys(s)))].filter(k => !['weight', 'fade'].includes(k));
  }

  // ---- state: the draft is the FX page's; the rest is how this station is looking at it ----
  let draft = null, hooks = null, root = null;
  let undo = [], anchor = null, last = null, thru = false, open = null, data = null;
  let layout = ['types', 'groups', 'plan'].includes(Q.store.get('qlx.fx.layout')) ? Q.store.get('qlx.fx.layout') : 'types';
  const folds = new Map();
  let tiles = new Map(), counts = [], order = [];

  const rig = () => Q.rig;
  const fixture = id => Q.show.fixtures?.[id];
  const space = () => Q.show.spaces.find(s => s.id === draft?.space) || Q.spaceOf();
  const inSpace = id => fixture(id)?.space === draft.space;
  const need = () => needs(draft);
  const can = (id, want = need()) => inSpace(id) && (!want || has(fixture(id), ...want));
  const chan = id => (/^\d/.test(String(id)) ? `CH ${id}` : `CH ${Q.chNo(id)} ${up(fixture(id)?.label || id)}`);
  const members = g => rig().groupMembers(g);
  const isGroup = t => !fixture(t) && !!Q.show.groups?.[t];
  const expand = t => (isGroup(t) ? members(t) : [t]);
  const picks = (targets = draft.targets || []) => [...new Set(targets.flatMap(expand))];

  const without = (targets, ids) => {
    const gone = new Set(ids);
    return targets.flatMap(t => {
      const own = expand(t);
      return own.some(f => gone.has(f)) ? own.filter(f => !gone.has(f)) : [t];
    });
  };
  const adding = (targets, ids) => {
    const now = new Set(picks(targets));
    return [...targets, ...ids.filter(f => !now.has(f))];
  };
  // By its id, in place of any of its channels already picked one by one.
  const addingGroup = (targets, g) => (targets.includes(g) ? targets : [...targets.filter(t => isGroup(t) || !members(g).includes(t)), g]);

  function commit(targets, more = {}) {
    const next = { targets: [...new Set(targets)], gaps: draft.gaps, ...more };
    if (next.targets.join(' ') === (draft.targets || []).join(' ') && next.gaps === draft.gaps) return false;
    undo.push({ targets: draft.targets || [], gaps: draft.gaps });
    if (undo.length > UNDO_MAX) undo.shift();
    apply(next);
    return true;
  }
  function apply({ targets, gaps }) {
    draft.targets = targets;
    if (gaps === undefined) delete draft.gaps; else draft.gaps = gaps;
    refresh();
    hooks.changed();
  }
  const stepBack = () => { const was = undo.pop(); if (was) apply(was); return !!was; };
  const skippedNow = () => { const want = need(); return picks().filter(id => !can(id, want)); };
  const takeOutSkipped = () => commit(without(draft.targets || [], skippedNow()));
  const closeGaps = () => commit(draft.targets || [], { gaps: false });

  function tap(id, e) {
    const want = need();
    if (!can(id, want) && !picks().includes(id)) return Q.toast(`${chan(id)}: ${cannot(want)}`, true);
    const from = e?.shiftKey ? last : thru ? anchor : null;
    last = id;
    if (from && from !== id && order.includes(from)) {
      const [a, b] = [order.indexOf(from), order.indexOf(id)].sort((x, y) => x - y), run = order.slice(a, b + 1).filter(f => can(f, want));
      anchor = null;
      if (!commit(adding(draft.targets || [], order.indexOf(from) > order.indexOf(id) ? run.reverse() : run))) refresh();
      return;
    }
    if (thru) anchor = anchor === id ? null : id;
    if (picks().includes(id) && !(thru && anchor)) return commit(without(draft.targets, [id]));
    if (!commit(adding(draft.targets || [], [id]))) refresh();
  }
  // A heading: all of it that can do the effect, or none of it. A group goes in by its id.
  function tapAll(ids, group) {
    const want = need(), able = ids.filter(f => can(f, want)), now = new Set(picks());
    if (!able.length) return Q.toast(cannot(want), true);
    anchor = null;
    if (able.every(f => now.has(f))) commit(without(draft.targets, ids));
    else commit(group ? addingGroup(draft.targets || [], group) : adding(draft.targets || [], able));
  }
  const cannot = want => `NO ${[...new Set((want || ['intensity']).map(p => WORD[p] || up(p)))].join(' OR ')}`;

  // ---- drawing ----
  function tile(id, want) {
    const F = fixture(id), ok = can(id, want);
    const el = h('button', { type: 'button', class: ok ? 'fxch' : 'fxch no', 'data-ch': id, title: `${chan(id)} · ${up(F.type || F.profile)}${ok ? '' : ` · ${cannot(want)}`}`, onclick: e => tap(layout === 'plan' ? nearest(e, id) : id, e) },
      icon(F), h('b', {}, Q.chNo(id)), h('i', {}));
    if (!tiles.has(id)) tiles.set(id, []);
    tiles.get(id).push(el);
    return el;
  }
  // Icons that overlap on the plan: the tap goes to the one whose middle is nearest.
  function nearest(e, id) {
    if (!e.detail) return id;
    let best = id, least = Infinity;
    for (const [f, [el]] of tiles) {
      const b = el.getBoundingClientRect?.();
      if (!b) return id;
      const d = Math.hypot(e.clientX - b.left - b.width / 2, e.clientY - b.top - b.height / 2);
      if (d < least) { least = d; best = f; }
    }
    return best;
  }
  const abilities = ids => ABILITY.filter(([, p]) => ids.some(f => has(fixture(f), p))).map(([l]) => l).join(' ');
  // A heading's count, kept up to date by refresh().
  function count(ids, want) {
    const el = h('span', { class: 'n' }), able = ids.filter(f => can(f, want));
    counts.push(now => {
      const on = able.filter(f => now.has(f)).length;
      el.textContent = `${on}/${able.length}`;
      el.closest('.fxhead')?.classList.toggle('some', on > 0);
      el.closest('.fxhead')?.classList.toggle('all', on > 0 && on === able.length);
    });
    return el;
  }
  function heading(cls, key, ids, name, { group, foldable, defaultFold = false, more = [], first = null }, want) {
    const shut = foldable && (folds.get(key) ?? defaultFold);
    return [h('div', { class: `fxhead ${cls}` },
      h('button', { type: 'button', class: 'fxall', 'data-all': key, title: `${up(name)}: all, or none`, onclick: () => tapAll(ids, group) }, first, h('b', {}, up(name)), ...more, count(ids, want)),
      foldable ? h('button', { type: 'button', class: 'fxfold mini', 'data-fold': key, 'aria-expanded': String(!shut), 'aria-label': `${shut ? 'Show' : 'Hide'} ${name}`, onclick: () => { folds.set(key, !shut); build(); } }, shut ? '▸' : '▾') : null), shut];
  }
  const row = (ids, want) => h('div', { class: 'fxtiles' }, ids.map(id => tile(id, want)));
  const cut = ids => (ids.length <= BLOCK_OVER ? [ids] : Array.from({ length: Math.ceil(ids.length / BLOCK) }, (_, i) => ids.slice(i * BLOCK, (i + 1) * BLOCK)));

  // Types or groups with nothing in them that can do the effect: named with the reason, not offered.
  const cannotList = (list, want) => (list.length ? [h('div', { class: 'fxcannot' }, h('span', { class: 'k' }, `CAN'T DO THIS EFFECT · ${cannot(want)}`),
    list.map(({ name, ids }) => h('span', { class: 'fxhead' }, icon(fixture(ids[0])), h('b', {}, `${ids.length} × ${up(name)}`), h('span', { class: 'can' }, abilities(ids)))))] : []);
  // One run of icons under a heading of its own, cut into blocks when it is long.
  function block(key, name, ids, group, many, want) {
    return cut(ids).map((part, i, all) => {
      const label = all.length > 1 ? `${name ? `${name} · ` : ''}CH ${Q.chNo(part[0])} THRU ${Q.chNo(part.at(-1))}` : name;
      const [head, shut] = heading('sub', `${key}:${i}`, part, label, { group: all.length > 1 ? null : group, foldable: true, defaultFold: many }, want);
      return h('div', { class: 'fxblock' }, head, shut ? null : row(part, want));
    });
  }
  function byType(S, want) {
    const homes = new Map();
    for (const s of rig().groupSections(S)) for (const f of s.ids) homes.set(f, s);
    const out = [], none = [];
    for (const T of rig().typeSections(S)) {
      if (!T.ids.some(f => can(f, want))) { none.push(T); continue; }
      const parts = new Map();
      for (const f of T.ids) { const s = homes.get(f); if (!parts.has(s)) parts.set(s, []); parts.get(s).push(f); }
      const [head, shut] = heading('type', T.key, T.ids, T.name, { foldable: true, more: [h('span', { class: 'can' }, abilities(T.ids))], first: icon(fixture(T.ids[0])) }, want);
      const many = T.ids.length > FOLD_OVER, one = parts.size === 1 && T.ids.length <= BLOCK_OVER;
      order.push(...[...parts.values()].flat());
      out.push(h('section', { class: 'fxtype', 'data-type': T.name }, head, shut ? null : one ? row(T.ids, want)
        : [...parts].flatMap(([s, ids]) => {
          const g = s.key.slice(2), whole = g && members(g).every(f => ids.includes(f));
          return block(`${T.key}|${s.key}`, s.name, ids, whole ? g : null, many, want);
        })));
    }
    return [...out, ...cannotList(none, want)];
  }
  function byGroup(S, want) {
    const here = new Set(S.fixtures), number = G => (Number.isFinite(G.number) ? G.number : Infinity);
    const all = Object.entries(Q.show.groups).map(([id, G]) => ({ id, G, name: G.name || id, ids: members(id) })).filter(g => g.ids.length && g.ids.every(f => here.has(f)))
      .sort((a, b) => number(a.G) - number(b.G) || String(a.G.name).localeCompare(String(b.G.name)));
    const works = ids => ids.some(f => can(f, want)), groups = all.filter(g => works(g.ids));
    const many = groups.reduce((n, g) => n + g.ids.length, 0) > FOLD_OVER, inOne = new Set(all.flatMap(g => g.ids));
    const loose = S.fixtures.filter(f => !inOne.has(f)).sort(rig().byChannel), rest = works(loose) ? loose : [];
    const seen = new Set();
    for (const f of [...groups.flatMap(g => g.ids), ...rest]) if (!seen.has(f)) { seen.add(f); order.push(f); }
    return [...groups.map(({ id, G, ids }) => {
      const [head, shut] = heading('type', `G:${id}`, ids, `${G.number != null ? `${G.number} ` : ''}${G.name || id}`, { group: id, foldable: true, defaultFold: many, more: [h('span', { class: 'can' }, abilities(ids))] }, want);
      return h('section', { class: 'fxtype', 'data-group': id }, head, shut ? null : row(ids, want));
    }), ...(rest.length ? block('G:', 'Not in a group', rest, null, many, want) : []),
      ...cannotList([...all.filter(g => !works(g.ids)), ...(loose.length && !rest.length ? [{ name: 'Not in a group', ids: loose }] : [])], want)];
  }
  function onPlan(S, want) {
    const placed = S.fixtures.filter(id => fixture(id).map);
    const pos = placed.length ? Object.fromEntries(placed.map(id => [id, fixture(id).map])) : rig().planLayout(S, [...S.fixtures].sort(rig().byChannel));
    const loose = S.fixtures.filter(id => !pos[id]).sort(rig().byChannel);
    // THRU runs across the plan, left to right.
    order.push(...Object.keys(pos).sort((a, b) => pos[a].x - pos[b].x || pos[a].y - pos[b].y), ...loose);
    return [h('div', { class: 'fxplan' }, Object.keys(pos).map(id => { const el = tile(id, want); Object.assign(el.style, { left: `${pos[id].x}%`, top: `${pos[id].y}%` }); return el; })),
      ...(loose.length ? block('P:', 'Not on the plan', loose, null, false, want) : [])];
  }

  const LAYOUTS = [['types', 'TYPES'], ['groups', 'GROUPS'], ['plan', 'PLAN']];
  const seg = (options, value, pick, name) => h('span', { class: 'seg', role: 'group', 'aria-label': name }, options.map(([v, l]) =>
    h('button', { type: 'button', class: v === value ? 'sel' : '', 'aria-pressed': String(v === value), 'data-key': v, onclick: () => pick(v) }, l)));
  const setLayout = v => { layout = v; Q.store.set('qlx.fx.layout', v); build(); };
  function build() {
    const S = space();
    if (!root || !S || !rig()) return;
    const want = need();
    tiles = new Map(); counts = []; order = [];
    const body = layout === 'groups' ? byGroup(S, want) : layout === 'plan' ? onPlan(S, want) : byType(S, want);
    Q.put(root, clips(),
      h('div', { class: 'fxpickbar' }, h('span', { class: 'k' }, 'CHANNELS'), seg(LAYOUTS, layout, setLayout, 'Layout'),
        seg([['add', 'ADD'], ['thru', 'THRU']], thru ? 'thru' : 'add', v => { thru = v === 'thru'; anchor = null; build(); }, 'Tap'),
        h('span', { class: 'sp1' }),
        h('button', { type: 'button', class: 'mini', 'data-action': 'undo-pick', onclick: stepBack }, 'UNDO PICK'),
        h('button', { type: 'button', class: 'mini', 'data-action': 'clear-picks', onclick: () => { anchor = null; commit([]); } }, 'CLEAR')),
      h('div', { class: 'fxpicked m', role: 'status' }), h('div', { class: 'fxskips' }),
      h('div', { class: `fxrig ${layout}` }, body));
    refresh();
  }

  // What is picked, as the command line would say it.
  function readout() {
    const out = [];
    let run = [];
    const flush = () => { if (run.length) out.push(rig().selectionLine(run)); run = []; };
    for (const t of draft.targets || []) {
      if (!isGroup(t)) { run.push(t); continue; }
      flush();
      const G = Q.show.groups[t];
      out.push(`GROUP ${G.number != null ? `${G.number} ` : ''}${up(G.name || t)}`);
    }
    flush();
    return out.join(' + ');
  }
  function refresh() {
    if (!root || !draft) return;
    const now = new Set(picks()), want = need(), rank = new Map((data?.line || []).map((id, i) => [id, i + 1]));
    for (const [id, els] of tiles) {
      const on = now.has(id), skip = on && !can(id, want);
      for (const el of els) {
        el.classList.toggle('on', on && !skip);
        el.classList.toggle('skip', skip);
        el.classList.toggle('open', on && id === data?.open);
        el.classList.toggle('from', thru && id === anchor);
        el.setAttribute('aria-pressed', String(on));
        const n = on && !skip ? String(rank.get(id) ?? '') : '';
        const badge = el.querySelector('i');
        if (badge.textContent !== n) badge.textContent = n;
      }
    }
    for (const f of counts) f(now);
    const skipped = skippedNow(), lost = skipped.filter(id => !inSpace(id)), n = now.size;
    Q.put(root.querySelector('.fxpicked'), h('b', {}, n ? `${n} CHANNEL${n === 1 ? '' : 'S'}` : 'NONE PICKED · NO OUTPUT'), n ? h('span', { class: 'dim' }, readout()) : null,
      thru ? h('span', { class: 'from' }, anchor ? `CH ${Q.chNo(anchor)} THRU …` : 'TAP THE FIRST CHANNEL') : null);
    // Closing the gaps is for an effect saved before there was a choice: a new one has none.
    Q.put(root.querySelector('.fxskips'), !skipped.length ? null : h('div', { class: 'fxskip m' },
      h('span', {}, h('b', {}, `${skipped.length} SKIPPED`), ` · ${lost.length === skipped.length ? 'NOT IN THIS SPACE' : cannot(want)}${lost.length && lost.length < skipped.length ? ` · ${lost.length} NOT IN THIS SPACE` : ''}${draft.gaps !== false && !lost.length ? ' · EACH LEAVES A GAP IN THE SPREAD' : ''}`),
      draft.gaps !== false && !lost.length ? h('button', { type: 'button', class: 'mini', 'data-action': 'close-gaps', onclick: closeGaps }, 'CLOSE GAPS') : null,
      h('button', { type: 'button', class: 'mini', 'data-action': 'take-out-skipped', onclick: takeOutSkipped }, 'TAKE OUT')));
    root.querySelector('[data-action="undo-pick"]').disabled = !undo.length;
    root.querySelector('[data-action="clear-picks"]').disabled = !n;
  }

  // ---- the command line, while an effect is open on this page ----
  const active = () => Q.page === 'bus' && Q.mode === 'edit' && !!draft && !!root?.isConnected;
  const TYPE = /^([+-]?)\s*TYPES?\s+(.+)$/, squash = s => up(s).replace(/[^A-Z0-9]+/g, '');
  const typeNamed = name => rig().typeSections(space()).filter(T => squash(T.name).includes(squash(name)));
  // What a line would do: { echo, run } or { echo, message } when it is ours and wrong; null when it is not ours.
  function read(text) {
    if (!active()) return null;
    const w = up(text).trim().replace(/\s+/g, ' ');
    const said = (echo, run) => ({ echo, run });
    let m;
    if (m = w.match(/^VIEW (TYPES|GROUPS|PLAN)$/)) return said(w, () => setLayout(m[1].toLowerCase()));
    if (m = w.match(/^SORT (PICK|CHANNEL|STAGE)$/)) return said(w, () => hooks.sort(m[1].toLowerCase()));
    if (w === 'GAPS CLOSED') return said(w, closeGaps);
    if (w === 'GAPS OPEN') return said(w, () => commit(draft.targets || [], { gaps: undefined }));
    if (w === '- SKIPPED' || w === '-SKIPPED') return said('- SKIPPED', takeOutSkipped);
    if (w === 'CLEAR CHANNELS') return said(w, () => commit([]));
    if (w === 'UNDO PICK') return undo.length ? said(w, stepBack) : { echo: w, message: 'NOTHING TO UNDO' };
    if (w === 'SHOW NEXT' || w === 'SHOW LAST') return said(w, () => step(w === 'SHOW NEXT' ? 1 : -1));
    if (m = w.match(/^SHOW (\d[\d.]*|(?:CH|FIX) .+)$/)) {
      const r = Q.parseSelection(m[1], [], draft.space);
      if (!r?.ok) return { echo: w, message: r?.message || 'WHICH CHANNEL' };
      const id = r.items.flatMap(i => i.fixtures)[0];
      return picks().includes(id) && can(id) ? said(w, () => show(id)) : { echo: w, message: `${chan(id)} IS NOT IN THIS EFFECT` };
    }
    if (m = w.match(TYPE)) {
      const found = typeNamed(m[2]);
      if (!found.length) return { echo: w, message: `NO TYPE ${m[2]}` };
      const want = need(), ids = found.flatMap(T => T.ids).filter(f => m[1] === '-' || can(f, want));
      if (!ids.length) return { echo: w, message: `${up(found[0].name)}: ${cannot(want)}` };
      const now = draft.targets || [];
      return said(`EFFECT CHANNELS · ${w}`, () => commit(m[1] === '-' ? without(now, ids) : adding(m[1] === '+' ? now : [], ids)));
    }
    // A selection and nothing else. With + or - in front it changes what is picked; without, it replaces it.
    const change = /^[+-]/.test(w), r = Q.parseSelection(text, change ? (draft.targets || []).map(t => (isGroup(t) ? `group:${t}` : `fix:${t}`)) : [], draft.space);
    if (!r?.ok) return null;
    return said(`EFFECT CHANNELS · ${r.echo}`, () => {
      let next = [];
      for (const i of r.items) next = i.out ? without(next, i.fixtures) : i.group && i.fixtures.every(inSpace) ? addingGroup(next, i.group) : adding(next, i.fixtures);
      commit(next);
    });
  }
  function line(text) {
    const r = read(text);
    if (!r) return null;
    if (r.message) return { ok: false, echo: r.echo, message: r.message };
    r.run();
    const n = picks().length;
    return { ok: true, echo: r.echo, message: /^(EFFECT|GAPS|-|CLEAR|UNDO)/.test(r.echo) ? `${n} CHANNEL${n === 1 ? '' : 'S'} · NOT SAVED YET` : 'OK' };
  }
  const check = text => { const r = read(text); return !r ? null : r.message ? { state: 'error', echo: r.echo, message: r.message } : { state: 'ok', echo: r.echo }; };

  // ---- the open channel: the one drawn as a waveform over the map ----
  const show = id => { open = id; hooks.open(); };
  function step(by) {
    const list = data?.line || [];
    if (list.length) show(list[(Math.max(0, list.indexOf(data.open)) + by + list.length) % list.length]);
  }

  Q.fxPicker = {
    // The picker for this draft. hooks: changed() after the targets change, sort(word), open() when another channel is.
    mount(d, on) {
      if (draft !== d) { undo = []; anchor = last = null; data = null; }
      draft = d; hooks = on;
      root = h('div', { class: 'fxpicker', id: 'fxpicker' });
      build();
      return root;
    },
    // The graph's answer: the order, and which channel is open.
    drawn(r) { data = r && !r.example ? { line: r.line, open: r.map ? r.tracks[0]?.id : null } : null; refresh(); },
    // Lenses of the picked ones, as the effect has them at this moment. colourOf(id) gives a colour or null.
    paint(colourOf) {
      if (!root?.isConnected || !data) return;
      for (const id of data.line) {
        const c = colourOf(id);
        for (const el of tiles.get(id) || []) { const lit = el.querySelector('.lit'); if (c && lit) lit.setAttribute('fill', c); }
      }
    },
    get open() { return open; },
    show, step, line, check, chan,
    // What a new effect starts on: the channels selected on the line, where they are in this space.
    selected(spaceId) {
      const from = Q.bar?.targets || [], here = f => fixture(f)?.space === spaceId;
      const ids = from.map(t => String(t).match(/^(group|fix):(.+)$/)).map(m => m?.[2]);
      if (ids.every(Boolean) && ids.every(t => expand(t).length && expand(t).every(here))) return [...new Set(ids)];
      return (Q.selectionFixtures?.(from) || []).map(f => f.id).filter(here);
    },
  };

  (Q.helpTopics ||= []).push({
    id: 'fx-channels', title: 'FX page: channels', words: ['FX', 'EFFECT', 'CHANNELS', 'TYPE', 'SORT', 'GAPS', 'SKIPPED', 'VIEW', 'SHOW'],
    syntax: ['With an effect open on EDIT > FX:', '<channels>                     run it on these', '+ <channels>  - <channels>     add, take out', 'TYPE <name>  + TYPE  - TYPE    every channel of a type that can do it',
      'SORT PICK|CHANNEL|STAGE        the order the spread runs in', '- SKIPPED                      take out what can\'t do it', 'GAPS CLOSED|OPEN               skipped channels leave no gap, or one',
      'SHOW <channel>  SHOW NEXT|LAST  the channel drawn large', 'VIEW TYPES|GROUPS|PLAN', 'UNDO PICK  CLEAR CHANNELS'],
    examples: [['CH 201 THRU 224', 'run the open effect on these 24'], ['+ GROUP 6 - CH 210', 'add a group, without one of it'], ['TYPE PANEL', 'every panel that can do it'], ['SORT STAGE', 'left to right on the plan'], ['SHOW 214', 'its waveform']],
    notes: 'SAVE keeps it. A line with a level (CH 5 @ 50) goes to MANUAL as anywhere else.',
  });
})();
