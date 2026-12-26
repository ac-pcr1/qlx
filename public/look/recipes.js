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
  let templates = null; // built-in templates from the server, read only
  let limits = null;    // what each number may be, from the engine that checks them
  // The draft as the editor first showed it. `dirty` says SAVE has something to store (a new or template effect always
  // does); only a difference from this is work of the operator's, and only that is asked about before it is dropped.
  let base = null;
  const edited = () => dirty && !!draft && base !== null && Q.stable(draft) !== base;
  const unsaved = () => dirty && (!saved()[selected] || edited());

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
  const pick = id => { selected = id; draft = null; base = null; dirty = false; message = null; remount(); };
  const touch = () => { dirty = true; paintHead(); schedulePreview(); };
  const change = fn => { fn(); dirty = true; remount(); };

  // ---- graph: asked of the engine 150 ms after the last change ----
  // graph: { data, svg, note, page, at } what is drawn; page counts windows from the effect's start.
  let graph = null, frame = 0, phase = null, painted = 0;
  const PAINT_EVERY = 80; // ms between repaints of the picked icons
  function schedulePreview() {
    clearTimeout(timer);
    timer = setTimeout(() => preview(), 150);
  }
  async function preview(page = null) {
    if (!$('#fxgraphbox') || !draft) return;
    const n = ++asked, from = page != null && graph ? page * graph.data.cycles : undefined;
    const r = await Q.call('POST', '/api/fx/preview', { effect: draft, from, open: Q.fxPicker.open || '' });
    const box = $('#fxgraphbox');
    if (n !== asked || !box) return;
    graph = null;
    if (r.ok) Q.fxPicker.drawn(r);
    if (!r.ok) box.replaceChildren(h('div', { class: 'busmsg bad m', role: 'alert' }, r.message));
    else if (!r.tracks.length) box.replaceChildren(h('div', { class: 'dim m' }, 'NONE OF THE CHANNELS PICKED CAN DO THIS EFFECT'));
    else {
      const note = h('div', { class: 'dim busfield-hint', id: 'fxgraphnote' });
      const map = r.map ? Q.fxMap(r, { open: Q.fxPicker.show, name: Q.fxPicker.chan, group: groupOf() }) : null;
      graph = { data: r, svg: Q.fxGraph(r), map, note, page: Math.round(r.from / r.cycles), at: performance.now() };
      box.replaceChildren(...[r.example ? h('div', { class: 'fxexample m', role: 'status' }, h('b', {}, 'EXAMPLE FIXTURES'), ' NO CHANNELS PICKED: THIS EFFECT PUTS OUT NOTHING') : null, map ? openBar(r) : null, graph.svg, map, note].filter(Boolean));
      if (!frame) sweep();
    }
  }
  // Which of the channels in the map is drawn as a waveform: a tap on its row, these, or SHOW on the line.
  function openBar(r) {
    const id = r.tracks[0].id, at = r.line.indexOf(id);
    return h('div', { class: 'fxopenbar m' }, h('button', { type: 'button', class: 'mini', 'data-action': 'open-last', 'aria-label': 'Last channel', onclick: () => Q.fxPicker.step(-1) }, '◀'),
      h('b', { id: 'fxopen' }, Q.fxPicker.chan(id)), h('button', { type: 'button', class: 'mini', 'data-action': 'open-next', 'aria-label': 'Next channel', onclick: () => Q.fxPicker.step(1) }, '▶'),
      h('span', { class: 'dim' }, `${at + 1} OF ${r.of}`));
  }
  // The map's side labels: the smallest group a channel is in, else its type.
  function groupOf() {
    const names = new Map();
    for (const s of Q.rig.groupSections(Q.spaceOf())) if (s.key !== 'g:') for (const f of s.ids) names.set(f, up(s.name));
    return id => names.get(id) || up(Q.show.fixtures[id]?.type || '');
  }
  // Running and saved: the marker stands where the engine says the effect is. Otherwise it plays the draft through.
  function sweep() {
    frame = 0;
    if (!graph?.svg.isConnected) return;
    frame = requestAnimationFrame(sweep);
    const { data, svg, note } = graph, now = performance.now();
    const run = !dirty && Q.connected && Q.spaceState(spaceId()).bus?.find(o => o.recipe === selected);
    let share;
    if (run && Number.isFinite(run.cycles)) {
      if (phase?.run !== run) phase = { run, at: now };
      const windows = (run.cycles + run.hz * (now - phase.at) / 1000) / data.cycles, page = Math.floor(windows);
      const want = data.repeats == null ? page : Math.min(page, data.repeats);
      // An effect that never repeats is asked for again as it goes, a few times a second at most.
      if (want !== graph.page && !graph.asking && now - graph.at > 250) { graph.asking = true; preview(want); }
      share = windows - page;
    } else share = ((now - graph.at) / 1000 / data.window) % 1;
    svg.mark(share);
    graph.map?.mark(share);
    if (now - painted > PAINT_EVERY) {
      painted = now;
      const track = new Map(data.tracks.map(t => [t.id, t])), n = data.tracks[0].samples.length, i = Math.max(0, Math.min(n - 1, Math.floor(share * n)));
      Q.fxPicker.paint(id => (graph.map ? graph.map.colourAt(id, share) : Q.fxColourAt(track.get(id), i)));
    }
    const live = !!(run && Number.isFinite(run.cycles));
    if (graph.live !== live) {
      graph.live = live;
      svg.classList.toggle('live', live);
      note.textContent = `${data.window.toFixed(2)} s · over a ${data.under_sat ? 'full colour look at 30% · HUE ALONE DOES NOT SHOW ON WHITE' : 'white look at 30%'}${data.map?.each > 1 ? ` · MAP: 1 IN ${data.map.each} CHANNELS` : ''}${live ? ' · MARKER: LIVE OUTPUT' : ''}`;
    }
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
  // ---- numbers: a field never holds, and never sends, one the engine refuses ----
  const ANY = { min: -Infinity, max: null };
  const limitOf = key => limits?.common[key] || ANY;
  const settingLimit = key => ['low', 'high'].includes(key) ? limits?.params[draft.settings.param ?? 'intensity'] || ANY : limits?.settings[draft.generator]?.[key] || ANY;
  const within = (L, v) => Number.isFinite(v) && (L.above ? v > L.min : v >= L.min) && (L.max == null || v <= L.max) && (!L.whole || Number.isInteger(v)) && (!L.fits || L.fits(v));
  const spell = L => (L.max == null || L.max > 1e9 ? `${L.above ? 'ABOVE' : 'FROM'} ${L.min}` : `${L.min} TO ${L.max}`) + (L.whole ? ' · WHOLE' : '') + (L.fits ? ` · ${L.why}` : '');
  // A key that would make a refused number does nothing, and the range shows beside the field. One that may still become
  // good (the 3 of 3200, an empty field) stays, but nothing takes it, and leaving the field puts the last good one back.
  // take(number | null): null when a field that may be blank is.
  function numBox(attrs, L, take, { blank = false } = {}) {
    const step = Number(attrs.step) || (L.whole ? 1 : 0);
    const box = h('input', { class: 'm fxnum', type: 'number', inputmode: 'decimal', ...attrs,
      ...(Number.isFinite(L.min) ? { min: L.above ? step || 0.001 : L.min } : {}), ...(L.max != null ? { max: L.max } : {}) });
    const note = h('span', { class: 'fxlimit m', role: 'status' });
    let good = String(box.value), shown = good, fresh = false;
    const say = on => { note.textContent = on ? spell(L) : ''; };
    const keep = v => { good = shown = box.value; say(false); take(v); };
    box.addEventListener('focus', () => { fresh = true; });
    // The first click takes the whole number, so typing replaces it.
    box.addEventListener('click', () => { if (fresh) box.select(); fresh = false; });
    box.addEventListener('beforeinput', e => { if (/[eE+]/.test(e.data || '') || (L.min >= 0 && /-/.test(e.data || '')) || (L.whole && /[.,]/.test(e.data || ''))) { e.preventDefault(); say(true); } });
    box.addEventListener('input', () => {
      if (box.value === '') {
        shown = '';
        if (blank && !box.validity?.badInput) keep(null); else say(true);
        return;
      }
      const v = Number(box.value);
      if (within(L, v)) return keep(v);
      say(true);
      if (L.min >= 0 && (v <= L.min || (L.fits && !L.fits(v)))) shown = box.value; else box.value = shown;
    });
    const settle = () => { if (box.value !== good || box.validity?.badInput) { box.value = ''; box.value = shown = good; } say(false); };
    box.addEventListener('change', settle);
    box.addEventListener('blur', settle);
    // From a slider: false, and nothing taken, when it is refused.
    box.put = v => { if (!within(L, v)) { say(true); return false; } box.value = v; keep(v); return true; };
    return { box, note };
  }
  // min and max are the slider's travel; the number beside it goes as far as the engine does.
  const slider = (label, value, onValue, { min = 0, max = 100, step = 1, hint, limit = ANY } = {}) => {
    const lo = Math.max(min, limit.min), hi = Math.min(max, limit.max ?? max);
    const range = h('input', { type: 'range', min: lo, max: hi, step, value: Math.min(hi, Math.max(lo, value)), 'aria-label': `${label} slider` });
    let now = value;
    const { box, note } = numBox({ step, value, 'aria-label': label }, limit, v => { now = v; range.value = v; onValue(v); touch(); });
    range.addEventListener('input', () => { if (!box.put(Number(range.value))) range.value = now; });
    return field(label, h('span', { class: 'busrow busslider' }, range, box, note), hint);
  };
  const setting = (key, label, dflt, opts) => slider(label, draft.settings[key] ?? dflt, v => { draft.settings[key] = v; }, { limit: settingLimit(key), ...opts });
  const common = (key, label, dflt, opts) => slider(label, draft[key] ?? dflt, v => { draft[key] = v; }, { limit: limitOf(key), ...opts });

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
      const { box, note } = numBox({ step: 1, value: level, 'aria-label': `colour ${i + 1} level` }, limits?.colour.intensity || ANY,
        v => { c.intensity = v; range.value = v; if (!c.preset && !picking) pickColour.value = toHex(c); touch(); });
      let picking = false;
      range.addEventListener('input', () => box.put(Number(range.value)));
      pickColour.addEventListener('input', () => { const to = fromHex(pickColour.value); Object.assign(c, to); picking = true; box.put(to.intensity); picking = false; });
      const source = h('select', { class: 'm', 'aria-label': `colour ${i + 1} source`, onchange: e => change(() => {
        const keep = c.intensity ?? 100;
        list[i] = e.target.value ? { preset: e.target.value, intensity: keep } : { hue: c.hue ?? 210, sat: c.sat ?? 100, intensity: keep };
      }) }, h('option', { value: '', selected: !c.preset }, 'OWN COLOUR'),
        palettes.map(([id, P]) => h('option', { value: id, selected: c.preset === id }, up(P.name || id))));
      return h('span', { class: 'fxcolour' }, h('span', { class: 'n' }, String(i + 1)), c.preset ? null : pickColour, source, range, box, note,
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
        return h('span', { class: 'fxcolour' }, h('span', { class: 'n' }, String(i + 1)), h('span', { class: 'tag' }, st.under ? 'REST' : st.preset ? `PALETTE ${up(st.preset)}` : 'SET'), del);
      }
      const colour = h('input', { type: 'color', class: 'buspick', value: toHex(st), 'aria-label': `step ${i + 1} colour` });
      colour.addEventListener('input', () => { Object.assign(st, fromHex(colour.value)); touch(); });
      // A step with no colour needs its level: with neither there is nothing in it.
      const { box: level, note } = numBox({ step: 1, value: st.intensity ?? '', 'aria-label': `step ${i + 1} level` }, limits?.params.intensity || ANY,
        v => { if (v == null) delete st.intensity; else st.intensity = v; touch(); }, { blank: st.hue != null });
      return h('span', { class: 'fxcolour' }, h('span', { class: 'n' }, String(i + 1)), colour, level, note, del);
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
    return h('div', { class: 'fxspeed' }, slider('SPEED', draft[mode] ?? 6, v => { draft[mode] = v; }, { ...range, limit: limitOf(mode) }), unit);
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
    const range = () => [setting('low', 'LOW', 0, { min: 0, max: top }), setting('high', 'HIGH', top, { min: 0, max: top })];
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
      // Any one may be 0, but not all: together they are the time from hit to hit.
      const times = { attack: 0.05, hold: 0.2, decay: 0.6, gap: 0.15 };
      const timeOf = key => ({ min: 0, max: 5, step: 0.05, limit: { ...settingLimit(key), why: `ALL FOUR TOGETHER FROM ${limits?.punchPeriod} s`,
        fits: v => Object.keys(times).reduce((sum, k) => sum + (k === key ? v : s[k] ?? times[k]), 0) >= (limits?.punchPeriod ?? 0) } });
      return [
        setting('hits', 'HITS', 3, { min: 0, max: 20, step: 1, hint: '0 repeats until released' }),
        ...Object.entries(times).map(([key, dflt]) => setting(key, `${up(key)} s`, dflt, timeOf(key))),
      ];
    }
    // The waveforms PULSE has, running through the colours. The file keeps the first three under their older names.
    return [
      speedField(),
      word('blend', 'BLEND', [['straight', 'STRAIGHT'], ['wheel', 'COLOUR WHEEL']]),
      word('shape', 'SHAPE', [['smooth', 'SINE'], ['linear', 'TRIANGLE'], ['step', 'SQUARE'], ['ramp', 'RAMP'], ['saw', 'SAW']]),
      word('direction', 'DIRECTION', [['forward', 'FORWARD'], ['reverse', 'REVERSE']]),
    ];
  }

  const sortBy = word => { if (word === 'pick') delete draft.sort; else draft.sort = word; };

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
    const r = await send('SAVE EFFECT', selected, draft);
    if (r.ok) { dirty = false; await loadDoc(); pick(selected); } else remount();
    return r;
  }
  const freeId = base => {
    let id = base, n = 2;
    while (saved()[id] || Q.show.fx?.[id]) id = `${base}-${n++}`;
    return id;
  };
  function create() {
    selected = freeId('new-effect');
    draft = { name: 'New effect', space: spaceId(), generator: 'colour_wave', period: 6, targets: Q.fxPicker.selected(spaceId()), gaps: false, settings: structuredClone(NEW_SETTINGS.colour_wave) };
    base = null;
    dirty = true;
    message = null;
    remount();
  }
  async function loadTemplates() {
    const r = await Q.call('GET', '/api/fx/templates');
    templates = r.ok ? r.templates : {};
    limits = r.ok ? r.limits : null;
    sig = '';
    Q.render();
  }
  // A template opens as an unsaved effect in this space, on the channels selected; SAVE stores the copy.
  function fromTemplate(tid) {
    const T = templates?.[tid];
    if (!T) return;
    selected = freeId(tid);
    draft = { ...structuredClone(T), space: spaceId(), targets: Q.fxPicker.selected(spaceId()), gaps: false };
    base = null;
    dirty = true;
    message = null;
    remount();
  }
  async function duplicate() {
    if (!saved()[selected]) return;
    const id = freeId(`${selected}-copy`);
    const r = await send('DUPLICATE EFFECT', id, { ...structuredClone(saved()[selected]), name: `${saved()[selected].name || selected} copy` });
    if (r.ok) { await loadDoc(); pick(id); } else remount();
  }
  async function remove() {
    if (!saved()[selected]) { pick(null); return; }
    if (!await Q.confirm(`Delete effect ${up(saved()[selected].name || selected)}? (UNDO brings it back)`, 'DELETE', true)) return;
    const r = await send('DELETE EFFECT', selected, null);
    if (r.ok) { await loadDoc(); pick(null); } else remount();
  }
  async function run(on) {
    const r = await Q.send({ op: 'fx', space: spaceId(), fx: selected, on });
    Q.actionResult('FX TEST', r);
  }

  // The id is made from the name the first time, so TAKE FX and the lists read well.
  function rename(name) {
    draft.name = name;
    if (!saved()[selected]) selected = freeId(name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'new-effect');
    touch();
  }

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
      h('span', { class: 'tag' }, up(GENERATORS.find(g => g[0] === draft.generator)?.[1])),
      live ? h('span', { class: 'tag hit' }, `LIVE ${live.level}%`) : null,
      unsaved() ? h('span', { class: 'tag live' }, 'UNSAVED') : null,
      h('span', { class: 'sp1' }),
      h('button', { type: 'button', class: 'mini', disabled: !stored, title: unsaved() ? 'Runs the saved version' : 'Run it over the look', onclick: () => run(punch || !live) }, live && !punch ? 'STOP TEST' : 'TEST'),
      punch && live ? h('button', { type: 'button', class: 'mini', onclick: () => run(false) }, 'STOP') : null,
      h('button', { type: 'button', class: 'mini', disabled: !saved()[selected], onclick: duplicate }, 'DUPLICATE'),
      h('button', { type: 'button', class: 'mini danger', onclick: remove }, saved()[selected] ? 'DELETE' : 'DISCARD'),
      h('button', { type: 'button', class: 'act', 'data-action': 'save-effect', disabled: !unsaved(), onclick: save }, 'SAVE'),
    ].filter(Boolean));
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
      const { box, note } = numBox({ step: 'any', value: draft[key] ?? '', placeholder, 'aria-label': key }, limitOf(key),
        v => { if (v == null) delete draft[key]; else draft[key] = v; touch(); }, { blank: true });
      return h('span', { class: 'busrow' }, box, note);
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
      h('div', { class: 'busgrid fxwhat' },
        field('NAME', name),
        field('GENERATOR', seg('fxgenerator', GENERATORS, draft.generator, g => change(() => {
          // Trying types on an effect that is not stored and not yet worked on is browsing: nothing to lose.
          if (!saved()[selected] && !edited()) base = null;
          const colours = draft.settings.colours || [];
          draft.generator = g;
          draft.settings = structuredClone(NEW_SETTINGS[g]);
          if (draft.settings.colours && colours.length >= (g === 'colour_wave' ? 2 : 1)) draft.settings.colours = colours;
          for (const k of RATE_KEYS) delete draft[k];
          delete draft.spread;
          if (PERIODS[g]) draft.period = PERIODS[g];
          // Back on the stored type: its settings come back, not the defaults.
          const kept = saved()[selected];
          if (kept && g === kept.generator) {
            draft.settings = structuredClone(kept.settings || {});
            for (const k of [...RATE_KEYS, 'spread']) { if (kept[k] === undefined) delete draft[k]; else draft[k] = kept[k]; }
          }
        })))),
      h('div', { class: 'fxwork' },
        h('div', { class: 'fxgraphbox', id: 'fxgraphbox' }, h('div', { class: 'dim m' }, 'DRAWING…')),
        Q.fxPicker.mount(draft, { changed: touch, open: () => preview(graph?.data.map ? graph.page : null), sort: word => change(() => sortBy(word)) })),
      h('div', { class: 'busgrid' },
        draft.generator.startsWith('colour_') ? colourList() : null,
        ...generatorFields(),
        common('spread', 'SPREAD %', punch ? 0 : 100, { min: 0, max: 100, step: 1 }),
        field('ORDER', h('select', { class: 'm', 'aria-label': 'order', onchange: e => { draft.order = e.target.value; touch(); } },
          ORDERS.map(o => h('option', { value: o, selected: (draft.order ?? 'forward') === o }, up(o))))),
        field('SORT', seg('fxsort', [['pick', 'AS PICKED'], ['channel', 'CHANNEL'], ['stage', 'STAGE']], draft.sort ?? 'pick', v => change(() => sortBy(v))), 'before ORDER · STAGE: left to right'),
        field('FADE IN s', number('in', '0')),
        field('FADE OUT s', number('out', punch ? '0.5' : '0')),
        field('PRIORITY', number('priority', punch ? '100' : '0'), 'higher wins'),
        field('MERGE', h('select', { class: 'm', 'aria-label': 'merge', onchange: e => { draft.merge = e.target.value; touch(); } },
          [['ltp', 'LTP · LATEST WINS'], ['htp', 'HTP · HIGHEST INTENSITY']].map(([v, l]) => h('option', { value: v, selected: (draft.merge ?? 'ltp') === v }, l)))),
        field('NUMBER', number('number', '—'), 'library number'),
        field('STOP AFTER s', number('duration', '—'), 'blank runs until released'),
        field('EXCLUSIVE', text('exclusive', '—'), 'one effect per name runs at a time')),
      h('div', { class: 'busfoot' }, h('span', { class: 'dim m' }, `ID ${selected} · ${up(draft.space)}`)));
    Q.watchForm({ id: 'busrecipe', label: `EFFECT ${up(draft.name || selected)}`, scope: section, bar: head, compact: true, perSpace: true,
      save, dirty: edited, discard: () => { dirty = false; message = null; draft = null; if (!saved()[selected]) selected = null; sig = ''; } });
    base ??= Q.stable(draft); // after the fields, which fill in what the draft leaves out
    return section;
  }

  function library() {
    const row = ([id, E], tag) => h('button', { type: 'button', class: 'busitem' + (id === selected ? ' sel' : ''), 'data-effect': id,
      onclick: () => { if (id !== selected) Q.leaving(() => pick(id)); } },
      h('span', { class: 'name' }, up(E.name || id)), h('span', { class: 'tag' }, tag), h('span', { class: 'live' }, ''));
    const mine = inSpace(saved());
    return h('aside', { class: 'buslib', 'data-asks': '' }, // its own clicks ask (Q.leaving)
      h('div', { class: 'k' }, `EFFECTS · ${up(Q.spaceOf()?.name)}`),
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
    for (const b of document.querySelectorAll('#buslist .busitem')) {
      const live = liveOf(b.dataset.effect);
      const tag = b.querySelector('.live');
      tag.textContent = live ? `LIVE ${live.level}%` : '';
      tag.className = 'live' + (live ? ' tag hit' : '');
    }
    paintHead();
  }

  Q.addPage('bus', {
    mount(root) {
      root.append(h('div', { class: 'buspage', id: 'buspage' }));
      sig = ''; if (!Q.doc) loadDoc();
      if (!limits) loadTemplates();
    },
    leave() { clearTimeout(timer); sig = ''; },
    render() {
      const box = $('#buspage'); if (!box) return;
      if (!Q.doc) { if (!loading) loadDoc(); if (!box.childElementCount) box.replaceChildren(h('div', { class: 'dim m pad' }, 'LOADING…')); return; }
      if (selected && !dirty && !saved()[selected]) { selected = null; draft = null; }
      if (draft && draft.space !== spaceId()) { selected = null; draft = null; dirty = false; }
      // UNDO or another station changed the show: with nothing unsaved, show what is saved now.
      if (selected && !edited() && draft && copiedFrom !== Q.doc && saved()[selected]) { draft = null; dirty = false; sig = ''; }
      if (selected && !draft && saved()[selected]) { draft = structuredClone(saved()[selected]); base = null; copiedFrom = Q.doc; }
      // Rebuilt only when its shape changes; typing and sliders repaint the header and graph in place.
      const names = inSpace(saved()).map(([id, E]) => `${id}:${E.name}:${E.generator || ''}`).join(',');
      // An unsaved effect has no row, and its id follows the name; the form must not be rebuilt on each letter.
      const want = `${Q.show.seq}|${spaceId()}|${saved()[selected] ? selected : selected && 'new'}|${!!draft}|${!!limits}|${names}`;
      if (want !== sig) {
        const page = document.getElementById('page'), top = page?.scrollTop ?? 0;
        sig = want;
        // A rebuild keeps the control in use (a unit select, a slider) focused.
        const f = document.activeElement, fk = f && box.contains(f) ? (f.id ? `#${f.id}` : f.getAttribute?.('aria-label') ? `[aria-label="${f.getAttribute('aria-label')}"]` : null) : null;
        box.replaceChildren(library(), editor());
        if (fk) box.querySelector(`.busedit ${fk}`)?.focus({ preventScroll: true });
        if (page) page.scrollTop = top;
        preview();
      }
      paintLive();
    },
  });
})();
