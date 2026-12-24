// QLX EDIT · FX: the effect editor (docs/superpowers/specs/2026-12-22-effects-engine-design.md).
// Effects live in the show file under `effects`; one is edited at a time as a draft and saved whole with
// { op: 'effect', id, effect } (one UNDO step, refused with the compiler's message). The graph is the engine's own
// answer (POST /api/fx/preview). Old effectsBus recipes are listed read only; TEST still runs them.
(() => {
  const Q = window.QLX, { h, $ } = Q;
  const up = s => String(s ?? '').toUpperCase();
  const GENERATORS = [['colour_wave', 'COLOUR WAVE'], ['colour_punch', 'COLOUR PUNCH'], ['pulse', 'PULSE'], ['chase', 'CHASE'], ['random', 'RANDOM'],
    ['fire', 'FIRE'], ['flicker', 'FLICKER'], ['lightning', 'LIGHTNING'], ['tv', 'TV']];
  const PARAMS = ['intensity', 'hue', 'sat', 'cct'];
  const PERIODS = { colour_wave: 6, pulse: 2, chase: 1.5, random: 1, fire: 1, flicker: 0.15, lightning: 6 };
  const ORDERS = ['forward', 'reverse', 'out', 'in', 'random'];
  const RATE_KEYS = ['period', 'rate', 'bpm'];
  const NEW_SETTINGS = {
    colour_wave: { colours: [{ hue: 0, sat: 100 }, { hue: 240, sat: 100 }], blend: 'straight', shape: 'smooth', direction: 'forward' },
    colour_punch: { colours: [{ hue: 45, sat: 100 }], hits: 3, attack: 0.05, hold: 0.2, decay: 0.6, gap: 0.15 },
    pulse: { param: 'intensity', shape: 'sine', low: 0, high: 100 },
    chase: { steps: [{ intensity: 100, hue: 220, sat: 85 }, { intensity: 20, hue: 220, sat: 85 }], fade: 25, direction: 'forward' },
    random: { param: 'intensity', low: 40, high: 100, smooth: 50 },
    fire: { amount: 60, shift: 0 },
    flicker: { amount: 40, dips: 20 },
    lightning: { flashes: 3, decay: 0.12, peak: 100 },
    tv: { amount: 50, scene: 2.5, colour: 0 },
  };

  let selected = null, draft = null, dirty = false, message = null, loading = false, sig = '';
  let lastDoc = null;    // the page goes on with this while a changed show is fetched, so nothing being typed is taken down
  let copiedFrom = null; // the show document the draft was copied from
  let timer = null, asked = 0;
  let find = null;       // the FIND box: one per mount, so a rebuilt list keeps what is typed
  let templates = null; // built-in templates from the server, read only

  const spaceId = () => Q.spaceOf()?.id;
  const bag = o => (o && typeof o === 'object' ? o : {});
  const saved = () => bag((Q.doc || lastDoc)?.effects);
  const inSpace = o => Object.entries(o).filter(([id, E]) => !id.startsWith('_') && E?.space === spaceId())
    .sort(([, a], [, b]) => String(a.name || '').localeCompare(String(b.name || '')));
  const liveOf = id => Q.spaceState(spaceId()).bus?.find(o => o.recipe === id && o.run?.dir !== 'out');

  const loadDoc = async () => {
    if (loading) return;
    loading = true;
    try { lastDoc = await Q.loadDoc(); } catch { Q.doc = null; } finally { loading = false; }
    sig = '';
    Q.render();
  };
  const remount = () => { sig = ''; Q.render(); };
  const pick = id => { selected = id; draft = null; dirty = false; message = null; remount(); };
  // The effect in the editor is the command bar's open item (FX 3), so a typed line and a tap here are one thing. An
  // unsaved draft stays until it is saved or discarded.
  const barEffect = () => { const o = Q.bar?.open; return o?.kind === 'fx' && saved()[o.id]?.space === spaceId() ? o.id : null; };
  const openEffect = id => Q.line(`FX ${id}`);
  const touch = () => { dirty = true; paintHead(); schedulePreview(); };
  const change = fn => { fn(); dirty = true; remount(); };

  // ---- graph: asked of the engine 150 ms after the last change ----
  function schedulePreview() {
    clearTimeout(timer);
    timer = setTimeout(preview, 150);
  }
  async function preview() {
    if (!$('#fxgraphbox') || !draft) return;
    const n = ++asked;
    const r = await Q.call('POST', '/api/fx/preview', { effect: draft });
    const box = $('#fxgraphbox');
    if (n !== asked || !box) return;
    if (!r.ok) box.replaceChildren(h('div', { class: 'busmsg bad m', role: 'alert' }, r.message));
    else if (!r.tracks.length) box.replaceChildren(h('div', { class: 'dim m' }, 'NONE OF THE TARGETS CAN DO COLOUR'));
    else box.replaceChildren(Q.fxGraph(r), h('div', { class: 'dim busfield-hint' }, `${r.window.toFixed(2)} s · over a white look at 30%`));
  }

  // ---- colours ----
  // The swatch shows the level too, so a dark colour looks dark.
  const toHex = ({ hue = 0, sat = 0, intensity = 100 }) => {
    const s = sat / 100;
    const ch = n => { const k = (n + hue / 60) % 6; return Math.round(255 * (intensity / 100) * (1 - s * Math.max(0, Math.min(k, 4 - k, 1)))).toString(16).padStart(2, '0'); };
    return `#${ch(5)}${ch(3)}${ch(1)}`;
  };
  const fromHex = hex => {
    const [r, g, b] = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255);
    const max = Math.max(r, g, b), d = max - Math.min(r, g, b);
    let hue = 0;
    if (d) hue = max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return { hue: Math.round(hue * 60), sat: max ? Math.round((d / max) * 100) : 0, intensity: Math.round(max * 100) };
  };

  // ---- form pieces ----
  const field = (label, control, hint) => h('div', { class: 'busfield' }, h('span', { class: 'k' }, label), control, hint ? h('span', { class: 'dim busfield-hint' }, hint) : null);
  const seg = (id, options, value, onPick) => h('span', { class: 'seg', id }, options.map(([v, l]) =>
    h('button', { type: 'button', class: v === value ? 'sel' : '', 'data-key': v, onclick: () => { if (v !== value) onPick(v); } }, l)));
  const slider = (label, value, onValue, { min = 0, max = 100, step = 1, hint } = {}) => {
    const range = h('input', { type: 'range', min, max, step, value: Math.min(max, Math.max(min, value)), 'aria-label': `${label} slider` });
    const box = h('input', { class: 'm fxnum', type: 'number', min, step, value, 'aria-label': label });
    range.addEventListener('input', () => { box.value = range.value; onValue(Number(range.value)); touch(); });
    box.addEventListener('input', () => { if (box.value === '') return; range.value = box.value; onValue(Number(box.value)); touch(); });
    return field(label, h('span', { class: 'busrow busslider' }, range, box), hint);
  };
  const setting = (key, label, dflt, opts) => slider(label, draft.settings[key] ?? dflt, v => { draft.settings[key] = v; }, opts);
  const common = (key, label, dflt, opts) => slider(label, draft[key] ?? dflt, v => { draft[key] = v; }, opts);

  function colourList() {
    const list = draft.settings.colours ||= [];
    const min = draft.generator === 'colour_wave' ? 2 : 1;
    const move = (i, to) => change(() => { [list[i], list[to]] = [list[to], list[i]]; });
    // Palettes that hold a colour (hue and saturation, xy or white temperature).
    const palettes = Object.entries(bag(Q.doc?.presets)).filter(([id, P]) => !id.startsWith('_') && ['color', 'all'].includes(P?.palette ?? 'all')
      && Object.values(bag(P?.values)).some(v => v && (v.hue != null || v.cct != null || v.x != null)));
    const rows = list.map((c, i) => {
      const level = c.intensity ?? 100;
      const pickColour = h('input', { type: 'color', class: 'buspick', value: toHex(c), 'aria-label': `colour ${i + 1}` });
      const range = h('input', { type: 'range', min: 0, max: 100, value: level, 'aria-label': `colour ${i + 1} level slider` });
      const box = h('input', { class: 'm fxnum', type: 'number', min: 0, max: 100, value: level, 'aria-label': `colour ${i + 1} level` });
      const setLevel = v => { c.intensity = v; if (!c.preset) pickColour.value = toHex(c); touch(); };
      range.addEventListener('input', () => { box.value = range.value; setLevel(Number(range.value)); });
      box.addEventListener('input', () => { if (box.value === '') return; range.value = box.value; setLevel(Number(box.value)); });
      pickColour.addEventListener('input', () => { Object.assign(c, fromHex(pickColour.value)); range.value = box.value = c.intensity; touch(); });
      const source = h('select', { class: 'm', 'aria-label': `colour ${i + 1} source`, onchange: e => change(() => {
        const keep = c.intensity ?? 100;
        list[i] = e.target.value ? { preset: e.target.value, intensity: keep } : { hue: c.hue ?? 210, sat: c.sat ?? 100, intensity: keep };
      }) }, h('option', { value: '', selected: !c.preset }, 'OWN COLOUR'),
        palettes.map(([id, P]) => h('option', { value: id, selected: c.preset === id }, up(P.name || id))));
      return h('span', { class: 'fxcolour' }, h('span', { class: 'n' }, String(i + 1)), c.preset ? null : pickColour, source, range, box,
        h('button', { type: 'button', class: 'mini', disabled: i === 0, title: 'Earlier', onclick: () => move(i, i - 1) }, '▲'),
        h('button', { type: 'button', class: 'mini', disabled: i === list.length - 1, title: 'Later', onclick: () => move(i, i + 1) }, '▼'),
        h('button', { type: 'button', class: 'mini danger', disabled: list.length <= min, title: 'Remove', onclick: () => change(() => list.splice(i, 1)) }, '✕'));
    });
    return field('COLOURS', h('span', { class: 'fxcolours' }, ...rows,
      h('button', { type: 'button', class: 'mini', 'data-action': 'add-colour', onclick: () => change(() => list.push({ hue: 210, sat: 100, intensity: 100 })) }, '+ COLOUR')));
  }

  function stepList() {
    const list = draft.settings.steps ||= [];
    const rows = list.map((st, i) => {
      const del = h('button', { type: 'button', class: 'mini danger', disabled: list.length <= 1, title: 'Remove', onclick: () => change(() => list.splice(i, 1)) }, '✕');
      // Palette, per-fixture and rest steps keep what they hold; only plain colour steps are edited here.
      if (st.preset || st.set || st.under) {
        return h('span', { class: 'fxcolour' }, h('span', { class: 'n' }, String(i + 1)), h('span', { class: 'tag' }, st.under ? 'REST' : st.preset ? `PALETTE ${up(st.preset)}${st.intensity != null ? ` · ${st.intensity}%` : ''}` : 'SET'), del);
      }
      const colour = h('input', { type: 'color', class: 'buspick', value: toHex(st), 'aria-label': `step ${i + 1} colour` });
      colour.addEventListener('input', () => { Object.assign(st, fromHex(colour.value)); touch(); });
      const level = h('input', { class: 'm fxnum', type: 'number', min: 0, max: 100, value: st.intensity ?? '', 'aria-label': `step ${i + 1} level` });
      level.addEventListener('input', () => { if (level.value === '') delete st.intensity; else st.intensity = Number(level.value); touch(); });
      return h('span', { class: 'fxcolour' }, h('span', { class: 'n' }, String(i + 1)), colour, level, del);
    });
    return field('STEPS · COLOUR, LEVEL %', h('span', { class: 'fxcolours' }, ...rows,
      h('button', { type: 'button', class: 'mini', onclick: () => change(() => list.push({ intensity: 100, hue: 210, sat: 100 })) }, '+ STEP')));
  }

  function speedField() {
    const mode = RATE_KEYS.find(k => draft[k] != null) || 'period';
    const unit = h('select', { class: 'm', 'aria-label': 'speed unit', onchange: e => change(() => {
      const v = draft[mode] ?? 6;
      for (const k of RATE_KEYS) delete draft[k];
      draft[e.target.value] = v;
    }) }, [['period', 'SECONDS PER CYCLE'], ['rate', 'HZ'], ['bpm', 'BPM']].map(([v, l]) => h('option', { value: v, selected: v === mode }, l)));
    const range = mode === 'period' ? { min: 0.2, max: 60, step: 0.1 } : mode === 'rate' ? { min: 0.02, max: 10, step: 0.01 } : { min: 1, max: 300, step: 1 };
    return h('div', { class: 'fxspeed' }, slider('SPEED', draft[mode] ?? 6, v => { draft[mode] = v; }, range), unit);
  }

  function generatorFields() {
    const s = draft.settings;
    const word = (key, label, options) => field(label, seg(`fx${key}`, options, s[key] ?? options[0][0], v => change(() => { s[key] = v; })));
    const paramField = () => field('PARAMETER', h('select', { class: 'm', 'aria-label': 'parameter', onchange: e => change(() => {
      s.param = e.target.value;
      delete s.size;
      [s.low, s.high] = s.param === 'hue' ? [0, 360] : s.param === 'cct' ? [3200, 5600] : [0, 100];
    }) }, PARAMS.map(v => h('option', { value: v, selected: (s.param ?? 'intensity') === v }, up(v)))));
    const top = s.param === 'hue' ? 360 : s.param === 'cct' ? 10000 : 100;
    // A saved SIZE (FX n SIZE 20) swings around the look; LOW and HIGH do nothing then.
    const range = () => s.size != null ? [setting('size', 'SIZE', 0, { min: 0, max: top })] : [setting('low', 'LOW', 0, { min: 0, max: top }), setting('high', 'HIGH', top, { min: 0, max: top })];
    if (draft.generator === 'pulse') {
      return [speedField(), paramField(), ...range(),
        word('shape', 'SHAPE', [['sine', 'SINE'], ['triangle', 'TRIANGLE'], ['square', 'SQUARE'], ['ramp', 'RAMP'], ['saw', 'SAW']])];
    }
    if (draft.generator === 'random') return [speedField(), paramField(), ...range(), setting('smooth', 'SMOOTH %', 0, { min: 0, max: 100 })];
    if (draft.generator === 'chase') {
      return [stepList(), speedField(), setting('fade', 'STEP FADE %', 0, { min: 0, max: 100 }),
        word('direction', 'DIRECTION', [['forward', 'FORWARD'], ['reverse', 'REVERSE'], ['bounce', 'BOUNCE'], ['random', 'RANDOM']])];
    }
    const pct = (key, label, dflt) => setting(key, label, dflt, { min: 0, max: 100 });
    if (draft.generator === 'fire') return [speedField(), pct('amount', 'AMOUNT %', 60), setting('shift', 'COLOUR SHIFT °', 0, { min: 0, max: 60 })];
    if (draft.generator === 'flicker') return [speedField(), pct('amount', 'AMOUNT %', 40), pct('dips', 'HOW OFTEN %', 20)];
    if (draft.generator === 'lightning') return [speedField(), setting('flashes', 'FLASHES', 3, { min: 0, max: 20 }), setting('decay', 'DECAY s', 0.12, { min: 0, max: 10, step: 0.01 }), pct('peak', 'PEAK %', 100)];
    if (draft.generator === 'tv') return [pct('amount', 'AMOUNT %', 50), setting('scene', 'SCENE LENGTH s', 2.5, { min: 0.1, max: 600, step: 0.1 }), pct('colour', 'COLOUR %', 0)];
    if (draft.generator === 'colour_punch') {
      const time = { min: 0, max: 5, step: 0.05 };
      return [
        setting('hits', 'HITS', 3, { min: 0, max: 20, step: 1, hint: '0 repeats until released' }),
        setting('attack', 'ATTACK s', 0.05, time), setting('hold', 'HOLD s', 0.2, time),
        setting('decay', 'DECAY s', 0.6, time), setting('gap', 'GAP s', 0.15, time),
      ];
    }
    return [
      speedField(),
      word('blend', 'BLEND', [['straight', 'STRAIGHT'], ['wheel', 'COLOUR WHEEL']]),
      word('shape', 'SHAPE', [['smooth', 'SMOOTH'], ['linear', 'LINEAR'], ['step', 'STEP']]),
      word('direction', 'DIRECTION', [['forward', 'FORWARD'], ['reverse', 'REVERSE']]),
    ];
  }

  function targetsField() {
    const count = h('span', { class: 'dim m' });
    const inp = h('input', { class: 'm', type: 'text', id: 'fxtargets', value: (draft.targets || []).join(' '), placeholder: '1-5+23-30+G3 or group ids', 'aria-label': 'targets' });
    const say = () => { count.textContent = draft.targets?.length ? `${draft.targets.join(' ')}` : 'NONE YET · THE GRAPH SHOWS FOUR EXAMPLE PLACES'; };
    const commit = () => {
      const raw = inp.value.trim();
      let targets = raw ? raw.split(/[\s,]+/).filter(Boolean) : [];
      // Group and fixture ids go in as typed; anything else is a command-line target expression.
      if (raw && !targets.every(t => Q.show.fixtures?.[t] || Q.show.groups?.[t]) && Q.parseTargetExpression) {
        const r = Q.parseTargetExpression(raw, spaceId());
        if (!r.ok) { inp.classList.add('bad'); Q.toast(r.message || 'BAD TARGETS', true); return; }
        targets = r.targets;
      }
      inp.classList.remove('bad');
      if (targets.join(' ') === (draft.targets || []).join(' ')) return;
      draft.targets = targets;
      say();
      touch();
    };
    inp.addEventListener('change', commit);
    inp.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); commit(); } });
    const use = h('button', { type: 'button', class: 'mini', title: 'Copy groups and fixtures from the command bar selection', onclick: () => {
      const ids = (Q.bar?.targets || []).map(t => String(t).match(/^(group|fix):(.+)$/)?.[2]).filter(Boolean);
      if (!ids.length) return Q.toast('SELECT GROUPS OR CHANNELS FIRST', true);
      inp.value = [...new Set(ids)].join(' ');
      commit();
    } }, 'USE SELECTION');
    say();
    return field('TARGETS', h('span', { class: 'bustarget-wrap' }, h('span', { class: 'busrow' }, inp, use), count), 'in order: the order drives the spread');
  }

  // ---- actions ----
  async function send(label, id, effect) {
    const r = await Q.send({ op: 'effect', id, effect });
    Q.actionResult(label, r);
    message = r.ok ? null : r.message;
    if (r.ok) Q.doc = null;
    return r;
  }
  async function save() {
    if (!draft || !selected) return { ok: false };
    const added = !saved()[selected], r = await send('SAVE EFFECT', selected, draft);
    if (r.ok) { await loadDoc(); if (added || !barEffect()) await openEffect(selected); pick(selected); } else remount();
    return r;
  }
  const freeId = base => {
    let id = base, n = 2;
    while (saved()[id] || Q.show.fx?.[id]) id = `${base}-${n++}`;
    return id;
  };
  function create() {
    selected = freeId('new-effect');
    draft = { name: 'New effect', space: spaceId(), generator: 'colour_wave', period: 6, targets: [], settings: structuredClone(NEW_SETTINGS.colour_wave) };
    dirty = true;
    message = null;
    remount();
  }
  async function loadTemplates() {
    const r = await Q.call('GET', '/api/fx/templates');
    templates = r.ok ? r.templates : {};
    sig = '';
    Q.render();
  }
  // A template opens as an unsaved effect in this space; SAVE stores the copy. Targets are set after.
  function fromTemplate(tid) {
    const T = templates?.[tid];
    if (!T) return;
    selected = freeId(tid);
    draft = { ...structuredClone(T), space: spaceId(), targets: [] };
    dirty = true;
    message = null;
    remount();
  }
  async function duplicate() {
    if (!saved()[selected]) return;
    const id = freeId(`${selected}-copy`);
    const r = await send('DUPLICATE EFFECT', id, { ...structuredClone(saved()[selected]), name: `${saved()[selected].name || selected} copy` });
    if (r.ok) { await loadDoc(); await openEffect(id); } else remount();
  }
  async function remove(id = selected) {
    if (!saved()[id]) { pick(null); return; }
    if (!await Q.confirm(`Delete effect ${up(saved()[id].name || id)}? (UNDO brings it back)`, 'DELETE', true)) return;
    const r = await send('DELETE EFFECT', id, null);
    if (r.ok) { await loadDoc(); if (id === selected) pick(null); } else remount();
  }
  const run = (id, on) => Q.line(`${on ? 'TAKE' : 'RELEASE'} FX ${id}`);
  // Right-click on a row, and the ⋯ in the editor's head.
  const effectMenu = id => {
    const name = saved()[id]?.name || id, live = liveOf(id);
    const line = async (text, make, value) => { const v = await Q.prompt(text, value); if (v) Q.line(make(v)); };
    // LABEL changes the saved effect, so an unsaved draft of it is settled first.
    const settled = fn => () => (id === selected ? Q.leaving(fn) : fn());
    return [
      ...(id === selected ? [] : [{ label: 'OPEN', run: () => Q.leaving(() => openEffect(id)) }]),
      { label: live ? 'RELEASE' : 'TAKE', run: () => run(id, !live) },
      { label: 'COPY…', run: () => line('Copy to (new ID or number):', v => `COPY FX ${id} TO ${v}`) },
      { label: 'LABEL…', run: settled(() => line(`Label for ${up(name)}:`, v => `LABEL FX ${id} ${v}`, name)) },
      { label: 'DELETE…', danger: true, run: () => remove(id) },
    ];
  };

  // The id is made from the name the first time, so TAKE FX and the lists read well.
  function rename(name) {
    draft.name = name;
    if (!saved()[selected]) selected = freeId(name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'new-effect');
    touch();
  }

  const numberOf = id => Q.show.fx?.[id]?.number ?? saved()[id]?.number ?? '';

  function paintHead() {
    const box = $('#bushead');
    if (!box) return;
    const E = draft;
    if (!E) return;
    const live = liveOf(selected);
    const stored = !!saved()[selected];
    const punch = draft?.generator === 'colour_punch' && draft.settings.hits !== 0;
    box.replaceChildren(...[
      h('b', {}, up(E.name || selected)),
      stored ? h('span', { class: 'tag' }, `FX ${numberOf(selected)}`) : null,
      h('span', { class: 'tag' }, up(GENERATORS.find(g => g[0] === draft.generator)?.[1])),
      live ? h('span', { class: 'tag hit' }, `LIVE ${live.level}%`) : null,
      dirty ? h('span', { class: 'tag live' }, 'UNSAVED') : null,
      h('span', { class: 'sp1' }),
      h('button', { type: 'button', class: 'mini', disabled: !stored, title: dirty ? 'Runs the saved version' : 'Run it over the look', onclick: () => run(selected, punch || !live) }, live && !punch ? 'RELEASE' : 'TAKE'),
      punch && live ? h('button', { type: 'button', class: 'mini', onclick: () => run(selected, false) }, 'RELEASE') : null,
      h('button', { type: 'button', class: 'mini', disabled: !saved()[selected], onclick: duplicate }, 'DUPLICATE'),
      h('button', { type: 'button', class: 'mini danger', onclick: () => remove() }, saved()[selected] ? 'DELETE' : 'DISCARD'),
      h('button', { type: 'button', class: 'act', 'data-action': 'save-effect', disabled: !dirty, onclick: save }, 'SAVE'),
      stored ? Q.more(E.name || selected, () => effectMenu(selected)) : null,
    ].filter(Boolean));
  }

  // Fields with no control above (SIZE, SEED, ONTAKE, palette STEPS), typed as on the command line.
  function moreFields(id) {
    const fields = h('input', { class: 'm', 'aria-label': 'Additional effect fields', placeholder: 'SHAPE SINE · SIZE 20 · BPM 90 · SEED 4 · LOOP · ONTAKE STOP · STEPS CP 3 FULL OUT' });
    return h('details', { class: 'lib-fields' }, h('summary', { class: 'm dim' }, 'MORE FIELDS'),
      h('form', { class: 'row', onsubmit: e => {
        e.preventDefault();
        const text = fields.value.trim(); if (!text) return;
        Q.leaving(async () => { if ((await Q.line(`FX ${id} ${text}`))?.ok) fields.value = ''; });
      } }, fields, h('button', { type: 'submit' }, 'SET FIELDS')));
  }

  function editor() {
    const head = h('div', { class: 'bushead', id: 'bushead' });
    if (!draft) {
      return h('section', { class: 'busedit' }, h('div', { class: 'dim m pad' }, 'PICK AN EFFECT, OR + NEW EFFECT'));
    }
    draft.settings ||= {};
    const name = h('input', { class: 'm', type: 'text', value: draft.name ?? '', 'aria-label': 'name' });
    name.addEventListener('input', () => rename(name.value));
    const number = (key, placeholder) => {
      const inp = h('input', { class: 'm', type: 'number', step: 'any', value: draft[key] ?? '', placeholder, 'aria-label': key });
      inp.addEventListener('input', () => { if (inp.value === '') delete draft[key]; else draft[key] = Number(inp.value); touch(); });
      return inp;
    };
    const text = (key, placeholder) => {
      const inp = h('input', { class: 'm', type: 'text', value: draft[key] ?? '', placeholder, 'aria-label': key });
      inp.addEventListener('input', () => { if (inp.value.trim() === '') delete draft[key]; else draft[key] = inp.value.trim(); touch(); });
      return inp;
    };
    const punch = draft.generator === 'colour_punch';
    const section = h('section', { class: 'busedit' },
      head,
      message ? h('div', { class: 'busmsg bad m', role: 'alert' }, message) : null,
      h('div', { class: 'fxgraphbox', id: 'fxgraphbox' }, h('div', { class: 'dim m' }, 'DRAWING…')),
      h('div', { class: 'busgrid' },
        field('NAME', name),
        field('GENERATOR', seg('fxgenerator', GENERATORS, draft.generator, g => change(() => {
          const colours = draft.settings.colours || [];
          draft.generator = g;
          draft.settings = structuredClone(NEW_SETTINGS[g]);
          if (draft.settings.colours && colours.length >= (g === 'colour_wave' ? 2 : 1)) draft.settings.colours = colours;
          for (const k of RATE_KEYS) delete draft[k];
          delete draft.spread;
          if (PERIODS[g]) draft.period = PERIODS[g];
        }))),
        targetsField(),
        draft.generator.startsWith('colour_') ? colourList() : null,
        ...generatorFields(),
        common('spread', 'SPREAD %', punch ? 0 : 100, { min: 0, max: 100, step: 1 }),
        field('ORDER', h('select', { class: 'm', 'aria-label': 'order', onchange: e => { draft.order = e.target.value; touch(); } },
          ORDERS.map(o => h('option', { value: o, selected: (draft.order ?? 'forward') === o }, up(o))))),
        field('FADE IN s', number('in', '0')),
        field('FADE OUT s', number('out', punch ? '0.5' : '0')),
        field('PRIORITY', number('priority', punch ? '100' : '0'), 'higher wins'),
        field('MERGE', h('select', { class: 'm', 'aria-label': 'merge', onchange: e => { draft.merge = e.target.value; touch(); } },
          [['ltp', 'LTP · LATEST WINS'], ['htp', 'HTP · HIGHEST INTENSITY']].map(([v, l]) => h('option', { value: v, selected: (draft.merge ?? 'ltp') === v }, l)))),
        field('NUMBER', number('number', '—'), 'library number'),
        field('STOP AFTER s', number('duration', '—'), 'blank runs until released'),
        field('EXCLUSIVE', text('exclusive', '—'), 'one effect per name runs at a time')),
      h('div', { class: 'busfoot' }, h('span', { class: 'dim m' }, `ID ${selected} · ${up(draft.space)}`), saved()[selected] ? moreFields(selected) : null));
    Q.watchForm({ id: 'busrecipe', label: `EFFECT ${up(draft.name || selected)}`, scope: section, bar: head, compact: true, perSpace: true,
      save, dirty: () => dirty, discard: () => { dirty = false; message = null; draft = null; if (!saved()[selected]) selected = null; sig = ''; } });
    return section;
  }

  function library() {
    const row = ([id, E], tag) => h('button', { type: 'button', class: 'busitem' + (id === selected ? ' sel' : ''), 'data-effect': id,
      onclick: () => { if (id !== selected) Q.leaving(() => openEffect(id)); }, ...Q.contextMenu(() => effectMenu(id)) },
      h('span', { class: 'name' }, h('span', { class: 'dim' }, `${numberOf(id)} `), up(E.name || id)), h('span', { class: 'tag' }, tag), h('span', { class: 'live' }, ''));
    const mine = inSpace(saved());
    return h('aside', { class: 'buslib' },
      Q.kindSwitch('fx'),
      h('div', { class: 'k' }, `EFFECTS · ${up(Q.spaceOf()?.name)} · `, h('span', { id: 'busqcount' })),
      find,
      h('div', { class: 'buslist', id: 'buslist' },
        ...mine.map(e => row(e, up(String(e[1].generator || '').replace('colour_', '')))),
        ...(mine.length ? [] : [h('div', { class: 'dim m' }, 'NONE YET')])),
      h('button', { type: 'button', class: 'talnew', 'data-action': 'new-effect', onclick: () => Q.leaving(create) }, '+ NEW EFFECT'),
      h('div', { class: 'k' }, 'TEMPLATES'),
      h('div', { class: 'buslist', id: 'fxtemplates' },
        ...Object.entries(templates || {}).map(([tid, T]) => h('button', { type: 'button', class: 'busitem', 'data-template': tid,
          onclick: () => Q.leaving(() => fromTemplate(tid)) },
          h('span', { class: 'name' }, up(T.name || tid)), h('span', { class: 'tag' }, up(String(T.generator || '').replace('colour_', ''))))),
        ...(templates ? [] : [h('div', { class: 'dim m' }, 'LOADING…')])));
  }

  function paintLive() {
    const q = Q.findText('busq'), rows = [...document.querySelectorAll('#buslist .busitem')];
    for (const b of rows) {
      const id = b.dataset.effect;
      b.hidden = !!q && !(String(numberOf(id)).startsWith(q) || id.toLowerCase().includes(q) || String(saved()[id]?.name || '').toLowerCase().includes(q));
    }
    const shown = rows.filter(b => !b.hidden).length, count = $('#busqcount');
    if (count) count.textContent = q ? `${shown} OF ${rows.length}` : String(rows.length);
    for (const b of rows) {
      const live = liveOf(b.dataset.effect);
      const tag = b.querySelector('.live');
      tag.textContent = live ? `LIVE ${live.level}%` : '';
      tag.className = 'live' + (live ? ' tag hit' : '');
    }
    paintHead();
  }

  Q.addPage('bus', {
    // FX 3 on the command line, or EDIT from RUN: the page follows the bar (render). With unsaved edits it asks first.
    onOpen({ kind, id }) {
      if (Q.page !== 'bus' || kind !== 'fx' || !dirty || id === selected) return;
      Q.resolveUnsaved().then(ok => { const want = ok ? id : selected; if (saved()[want] && barEffect() !== want) openEffect(want); else Q.render(); });
    },
    // Delete key: the open effect (asks first).
    async del() { if (!draft) return false; await remove(); return true; },
    mount(root) {
      find = Q.findBox('busq', 'FIND: NUMBER, NAME OR ID');
      root.append(h('div', { class: 'buspage', id: 'buspage' }));
      sig = ''; if (!Q.doc) loadDoc();
      if (!templates) loadTemplates();
    },
    leave() { clearTimeout(timer); sig = ''; },
    render() {
      const box = $('#buspage'); if (!box) return;
      if (!Q.doc) { if (!loading) loadDoc(); if (!box.childElementCount) box.replaceChildren(h('div', { class: 'dim m pad' }, 'LOADING…')); return; }
      if (!dirty && selected !== barEffect()) { selected = barEffect(); draft = null; message = null; }
      if (draft && draft.space !== spaceId()) { selected = null; draft = null; dirty = false; }
      // UNDO or another station changed the show: with nothing unsaved, show what is saved now.
      if (selected && !dirty && draft && copiedFrom !== Q.doc && saved()[selected]) { draft = null; sig = ''; }
      if (selected && !draft && saved()[selected]) { draft = structuredClone(saved()[selected]); copiedFrom = Q.doc; }
      // Rebuilt only when its shape changes; typing and sliders repaint the header and graph in place.
      const names = inSpace(saved()).map(([id, E]) => `${id}:${E.name}:${E.generator || ''}`).join(',');
      // An unsaved effect has no row, and its id follows the name; the form must not be rebuilt on each letter.
      const want = `${Q.show.seq}|${spaceId()}|${saved()[selected] ? selected : selected && 'new'}|${!!draft}|${names}`;
      if (want !== sig) {
        const page = document.getElementById('page'), top = page?.scrollTop ?? 0;
        sig = want;
        // A rebuild keeps the control in use (a unit select, a slider) focused.
        const f = document.activeElement, fk = f && box.contains(f) ? (f.id ? `#${f.id}` : f.getAttribute?.('aria-label') ? `.busedit [aria-label="${f.getAttribute('aria-label')}"]` : null) : null;
        box.replaceChildren(library(), editor());
        if (fk) box.querySelector(fk)?.focus({ preventScroll: true });
        if (page) page.scrollTop = top;
        preview();
      }
      paintLive();
    },
  });
})();
