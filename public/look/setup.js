// QLX web UI: SETUP > SHOW pages (show file) and TOOLS > SHOW FILE, behind the shared Setup PIN (AC, Dec 6: the
// PIN guards config, triggers, TSL, universes and patch). Every save is one { op: 'config', section, key, value } command; the server
// reloads the whole show as if from disk and refuses the edit with the first error (a patch overlap, a trigger that
// points nowhere), so a bad save never reaches the stage.
//
// CONFIG:   spaces (name, universes and sACN priority, sync, fades, MANUAL on TAKE, work lights) and sACN output.
// TRIGGERS: GPI, RossTalk and closure inputs, each typed as a command line (TAKE LOOK DAY ; TAKE OVERLAY BG-RED).
// TSL:      the multiviewer tally (UMD) target per space.
// PATCH:    a 512-address grid per universe and the fixtures on it. BY ADDRESS: type 6/14 and see the channel,
//           or patch a channel onto that address when it is free. Native qlx-patch review → confirm → apply
//           fills the Design Book impact table and address excerpt (primary + also) without driving sACN.
(() => {
  const Q = window.QLX;
  const { h, $ } = Q;
  const U = s => String(s ?? '').toUpperCase();
  // Short parameter tags for the patch map's fixture blocks: R G B W A L C, K = CCT, I = intensity.
  const PARAM_TAG = { intensity: 'I', dimmer: 'I', red: 'R', green: 'G', blue: 'B', white: 'W', amber: 'A', lime: 'L', cyan: 'C', indigo: 'IN',
    uv: 'UV', cct: 'K', tint: 'T', hue: 'H', sat: 'S', saturation: 'S', strobe: 'ST', shutter: 'SH', pan: 'P', tilt: 'TI', zoom: 'Z', focus: 'F',
    iris: 'IR', gobo: 'GO', fan: 'FN', fx: 'FX', mode: 'MD', control: 'CT', crossfade: 'XF', xfade: 'XF' };
  const paramTag = p => PARAM_TAG[String(p ?? '').toLowerCase()] ?? (U(p).replace(/[^A-Z0-9]/g, '').slice(0, 2) || '?');
  const save = async (section, key, value, what) => {
    const r = await Q.send({ op: 'config', section, key, value });
    if (r.ok) Q.toast(r.message || `SAVED ${what || ''}`);
    return r;
  };
  const num = v => (v === '' || v == null ? null : Number(v));
  const field = (label, input) => [h('label', {}, label), input];
  // Dimmer curves (AC, 2026-12-06). CUSTOM: in:out points in %; two points at one "in" make a step.
  const CURVE_OPTS = [['linear', 'LINEAR (default)'], ['s', 'S'], ['square', 'SQUARE'], ['log', 'LOG'], ['custom', 'CUSTOM']];
  const inp = (value, attrs = {}) => h('input', { class: 'm', value: value ?? '', ...attrs });
  const sel = (value, opts, attrs = {}) => h('select', attrs, opts.map(([v, l]) => h('option', { value: v, selected: String(v) === String(value) }, l)));
  // Setup pages draw when they open and when the show changes, never on the twice-a-second state tick, so a form
  // being typed into is never redrawn under the cursor.
  const page = (id, draw) => {
    let el = null;
    const redraw = () => el && draw(el);
    Q.addPage(id, { mount(root) { el = root; draw(root); }, leave() { el = null; } });
    return redraw;
  };

  // ---------- CONFIG ----------
  let cfgSpace = null, cfgTick = null;
  const redrawConfig = page('config', async root => {
    {
      const doc = await Q.loadDoc();
      const spaces = doc.spaces || {};
      if (!spaces[cfgSpace]) cfgSpace = Object.keys(spaces)[0] || null;
      const S = spaces[cfgSpace] || {};
      const unis = Array.isArray(S.universes) ? S.universes.map(String) : Object.entries(S.universes || {}).map(([u, o]) => (o?.priority != null ? `${u}:${o.priority}` : u));
      const f = {
        name: inp(S.name), universes: inp(unis.join(', '), { placeholder: '1, 2:120  (universe[:priority])' }), priority: inp(S.priority, { type: 'number', min: 0, max: 200 }),
        sync: inp(S.sync, { type: 'number', min: 1 }), fi: inp(S.fade?.intensity, { type: 'number', step: 0.1, min: 0 }), fc: inp(S.fade?.color, { type: 'number', step: 0.1, min: 0 }),
        fo: inp(S.fade?.other, { type: 'number', step: 0.1, min: 0 }), bf: inp(S.backFade, { type: 'number', step: 0.1, min: 0, placeholder: '2' }), mot: sel(S.manualOnTake || 'clear', [['clear', 'CLEAR (default)'], ['keep', 'KEEP']]),
      };
      const sid = cfgSpace;
      // Saves start from the show as it is now (another editor on this page may have saved since it was drawn).
      const saveSpace = async () => {
        const universes = {};
        for (const part of f.universes.value.split(/[,\s]+/).filter(Boolean)) {
          const [u, p] = part.split(':');
          universes[u] = p != null && p !== '' ? { priority: Number(p) } : {};
        }
        const cur = (await Q.loadDoc()).spaces?.[sid] || S;
        const value = { ...cur, name: f.name.value.trim() || sid, universes };
        const set = (k, v) => { if (v == null || Number.isNaN(v)) delete value[k]; else value[k] = v; };
        set('priority', num(f.priority.value)); set('sync', num(f.sync.value)); set('backFade', num(f.bf.value));
        value.fade = { ...(cur.fade || {}) };
        for (const [k, el] of [['intensity', f.fi], ['color', f.fc], ['other', f.fo]]) { const v = num(el.value); if (v == null) delete value.fade[k]; else value.fade[k] = v; }
        if (f.mot.value === 'keep') value.manualOnTake = 'keep'; else delete value.manualOnTake;
        return save('spaces', sid, value, U(sid));
      };
      const O = doc.output || {};
      const o = { rate: inp(O.rateHz ?? 40, { type: 'number', min: 1, max: 44 }), src: inp(O.sourceName ?? 'QLX'), pr: inp(O.priority ?? 150, { type: 'number', min: 0, max: 200 }),
        strobe: sel(O.strobe || 'lock', [['lock', 'LOCKED: SHUTTER OPEN (default)'], ['allow', 'ALLOWED']]) };
      // Work lights (SAFE): what WORK LIGHTS brings up over everything in this space. Edited as a draft until SAVE SAFE;
      // RECORD FROM PROGRAMMER replaces them with the programmer (the RECORD SAFE command).
      const P = await import('/lib/params.js');
      const fixtureOf = id => Q.show?.fixtures?.[id];
      const fixIds = Object.keys(Q.show?.fixtures || {}).filter(id => fixtureOf(id).space === cfgSpace);
      const grpIds = Object.entries(Q.show?.groups || {}).filter(([, G]) => G.members.length && G.members.every(m => fixtureOf(m)?.space === cfgSpace)).map(([id]) => id);
      const targetName = t => (Q.show?.groups?.[t] ? `GROUP ${U(Q.show.groups[t].name || t)}` : U(fixtureOf(t)?.label || t));
      const paramsOf = t => [...new Set((Q.show?.groups?.[t]?.members ?? [t]).flatMap(m => fixtureOf(m)?.params || []))].filter(p => !P.isStrobe(p));
      const savedSafe = S.safe || {};
      const safeDraft = structuredClone(savedSafe);
      const safeRows = h('table', { class: 't' });
      const safeStatus = h('span', { class: 'r' });
      const safeSaveBtn = h('button', { class: 'on' }, 'SAVE SAFE');
      const safeUndoBtn = h('button', {}, 'UNDO CHANGES');
      const paintSafeStatus = () => {
        const dirty = JSON.stringify(safeDraft) !== JSON.stringify(savedSafe);
        safeStatus.textContent = dirty ? 'UNSAVED CHANGES' : Object.keys(savedSafe).length ? 'SAVED' : 'NONE: NO WORK LIGHTS BUTTON';
        safeStatus.classList.toggle('warn', dirty);
        safeSaveBtn.disabled = !dirty; safeUndoBtn.disabled = !dirty;
      };
      const valueIn = (t, p, v) => {
        const [lo, hi] = P.rangeOf(p);
        const el = inp(v, { type: 'number', min: lo, max: hi, step: 'any', style: { width: '110px' } });
        el.addEventListener('input', () => {
          const n = Number(el.value), ok = el.value !== '' && Number.isFinite(n) && n >= lo && n <= hi;
          el.classList.toggle('bad', !ok);
          if (ok) safeDraft[t][p] = n;
          paintSafeStatus();
        });
        return el;
      };
      const removeSafe = (t, p) => { if (p == null) delete safeDraft[t]; else { delete safeDraft[t][p]; if (!Object.keys(safeDraft[t]).length) delete safeDraft[t]; } paintSafe(); };
      const addTarget = sel('', [['', 'TARGET…'], ...grpIds.map(id => [id, targetName(id)]), ...fixIds.map(id => [id, targetName(id)])]);
      const addParam = sel('', []);
      const addValue = inp(100, { type: 'number', step: 'any', style: { width: '110px' } });
      const fillParams = () => {
        const ps = addTarget.value ? paramsOf(addTarget.value) : [];
        addParam.replaceChildren(...ps.map(p => h('option', { value: p }, U(p))));
        if (ps.includes('intensity')) addParam.value = 'intensity';
        addValue.value = P.HOME_DEFAULT[addParam.value] != null && addParam.value !== 'intensity' ? P.HOME_DEFAULT[addParam.value] : 100;
      };
      addTarget.addEventListener('change', fillParams);
      addParam.addEventListener('change', () => { addValue.value = addParam.value === 'intensity' ? 100 : P.HOME_DEFAULT[addParam.value] ?? 0; });
      const addSafe = () => {
        const t = addTarget.value, p = addParam.value, n = Number(addValue.value);
        if (!t || !p) return Q.toast('PICK A TARGET AND A PARAMETER', true);
        const [lo, hi] = P.rangeOf(p);
        if (addValue.value === '' || !Number.isFinite(n) || n < lo || n > hi) return Q.toast(`${U(p)} MUST BE ${lo}..${hi}`, true);
        if (typeof safeDraft[t]?.preset === 'string') return Q.toast(`${targetName(t)} TAKES A WHOLE PALETTE: REMOVE THAT ROW FIRST`, true);
        (safeDraft[t] ||= {})[p] = n;
        paintSafe();
      };
      const paintSafe = () => {
        const rows = [];
        for (const [t, block] of Object.entries(safeDraft)) {
          const known = Q.show?.groups?.[t] || fixtureOf(t) ? '' : ' (NOT IN THIS SHOW)';
          if (typeof block?.preset === 'string') {
            rows.push(h('tr', {}, h('td', {}, targetName(t) + known), h('td', { class: 'dim' }, 'ALL'), h('td', { class: 'dim m' }, `PALETTE ${U(Q.show?.presets?.[block.preset]?.name || block.preset)}`),
              h('td', { class: 'acts' }, h('button', { onclick: () => removeSafe(t) }, 'REMOVE'))));
            continue;
          }
          for (const [p, v] of Object.entries(block || {})) {
            const unit = P.parameterSpec(p).unit;
            rows.push(h('tr', {}, h('td', {}, targetName(t) + known), h('td', {}, `${U(p)}${unit ? ` ${unit}` : ''}`),
              h('td', {}, typeof v === 'number' ? valueIn(t, p, v) : h('span', { class: 'dim m' }, v?.preset ? `PALETTE ${U(Q.show?.presets?.[v.preset]?.name || v.preset)}` : JSON.stringify(v))),
              h('td', { class: 'acts' }, h('button', { onclick: () => removeSafe(t, p) }, 'REMOVE'))));
          }
        }
        safeRows.replaceChildren(h('tr', {}, ['TARGET', 'PARAMETER', 'VALUE', ''].map(x => h('th', {}, x))),
          ...(rows.length ? rows : [h('tr', {}, h('td', { colspan: 4, class: 'dim' }, 'NO WORK LIGHTS IN THIS SPACE YET. ADD A ROW BELOW, OR SET LEVELS AND RECORD FROM PROGRAMMER.'))]),
          h('tr', {}, h('td', {}, addTarget), h('td', {}, addParam), h('td', {}, addValue), h('td', { class: 'acts' }, h('button', { onclick: addSafe }, '+ ADD'))));
        paintSafeStatus();
      };
      const resetSafe = () => { for (const k of Object.keys(safeDraft)) delete safeDraft[k]; Object.assign(safeDraft, structuredClone(savedSafe)); };
      safeUndoBtn.onclick = () => { resetSafe(); paintSafe(); };
      const recordSafe = async () => {
        const cmd = { op: 'record', space: cfgSpace, kind: 'safe', mode: 'record' };
        let r = await Q.send(cmd, { quiet: true });
        if (r.ask && await Q.confirm(`Replace the work lights in ${U(S.name || cfgSpace)} with the programmer?`, 'REPLACE', true)) r = await Q.send({ ...cmd, replace: true }, { quiet: true });
        if (r.ok) { Q.toast(r.message); safeGuard.discard(); }
      };
      const testBtn = h('button', { title: 'SAFE on this space now, with the saved values' });
      const paintTest = on => { testBtn.textContent = on ? 'TEST: WORK LIGHTS OFF' : 'TEST: WORK LIGHTS ON'; testBtn.classList.toggle('warn', on); };
      testBtn.onclick = async () => {
        const on = !Q.spaceState(cfgSpace).safe;
        const r = await Q.send({ op: 'panic', space: cfgSpace, on }, { quiet: true });
        if (r.ok) paintTest(on);
      };
      paintTest(!!Q.spaceState(sid).safe);
      cfgTick = () => paintTest(!!Q.spaceState(sid).safe); // SAFE may change at a board or another station
      paintSafe();
      f.mot.addEventListener('change', () => Q.feedback(`SPACE DRAFT · MANUAL ON TAKE ${f.mot.value}`));
      o.strobe.addEventListener('change', () => Q.feedback(`OUTPUT DRAFT · STROBE ${o.strobe.value === 'allow' ? 'ALLOWED' : 'LOCKED'}`));
      const saveOutput = async () => {
        const strobe = o.strobe.value === 'allow' ? 'allow' : 'lock';
        const cur = (await Q.loadDoc()).output || O;
        if (strobe === 'allow' && cur.strobe !== 'allow' && !(await Q.confirm('Allow strobe? Looks, presets, FX and the programmer can then strobe fixtures.', 'ALLOW STROBE', true))) return { ok: false };
        return save('output', null, { ...cur, rateHz: num(o.rate.value), sourceName: o.src.value.trim() || 'QLX', priority: num(o.pr.value), strobe }, 'OUTPUT');
      };
      const spaceBar = h('div', { class: 'full row actbar' }, h('button', { class: 'on', onclick: () => spaceGuard.save() }, 'SAVE SPACE'),
        h('button', { class: 'danger', onclick: async () => { if (await Q.confirm(`Delete space ${U(sid)}? Remove its fixtures, looks and triggers first.`, 'DELETE', true)) save('spaces', sid, null, U(sid)); } }, 'DELETE SPACE'));
      const spaceForm = h('div', { class: 'form' },
        field('NAME', f.name), field('UNIVERSES', f.universes), field('SACN PRIORITY', f.priority), field('SYNC UNIVERSE', f.sync),
        field('FADE INTENSITY S', f.fi), field('FADE COLOUR S', f.fc), field('FADE OTHER S', f.fo), field('BACK FADE S', f.bf), field('MANUAL ON TAKE', f.mot), spaceBar);
      const spaceGuard = Q.watchForm({ id: 'config:space', label: `SPACE ${U(sid)}`, scope: spaceForm, bar: spaceBar, save: saveSpace });
      const safeBar = h('div', { class: 'row actbar' }, safeSaveBtn, safeUndoBtn,
        h('button', { onclick: recordSafe, title: 'RECORD SAFE: the programmer becomes the work lights' }, 'RECORD FROM PROGRAMMER'),
        testBtn,
        Object.keys(savedSafe).length ? h('button', { class: 'danger', onclick: async () => {
          if (!await Q.confirm(`Clear the work lights in ${U(S.name || sid)}? The WORK LIGHTS button goes away.`, 'CLEAR', true)) return;
          const r = await save('spaces', [sid, 'safe'], null, `${U(sid)} SAFE`); if (r.ok) safeGuard.discard();
        } }, 'CLEAR SAFE') : null);
      const safePanel = h('div', { class: 'panel safecfg', style: { marginTop: '12px' } }, h('div', { class: 'hd' }, 'WORK LIGHTS (SAFE)', safeStatus),
        h('p', { class: 'dim', style: { margin: '0 0 8px' } }, 'WORK LIGHTS puts these values over everything in this space, with no fade, and holds strobes open. GM and BLACKOUT do not dim them. Typed: RECORD SAFE · UPDATE SAFE.'),
        safeRows, safeBar);
      const safeGuard = Q.watchForm({ id: 'config:safe', label: `WORK LIGHTS ${U(sid)}`, scope: safePanel, bar: safeBar,
        dirty: () => JSON.stringify(safeDraft) !== JSON.stringify(savedSafe),
        save: () => save('spaces', [sid, 'safe'], Object.keys(safeDraft).length ? safeDraft : null, `${U(sid)} SAFE`), discard: resetSafe });
      safeSaveBtn.onclick = () => safeGuard.save();
      const outBar = h('div', { class: 'full row actbar' }, h('button', { class: 'on', onclick: () => outGuard.save() }, 'SAVE OUTPUT'));
      const outForm = h('div', { class: 'form' }, field('FRAMES A SECOND', o.rate), field('SOURCE NAME', o.src), field('DEFAULT PRIORITY', o.pr), field('STROBE', o.strobe),
        h('div', { class: 'full dim m' }, 'STROBE LOCKED: EVERY STROBE AND SHUTTER HELD OPEN, WHATEVER LOOKS, PRESETS, FX OR THE PROGRAMMER SET. SAFE ALWAYS HOLDS THEM OPEN.'),
        h('div', { class: 'full row' },
          h('button', { onclick: () => Q.openStatus('sacn') }, 'sACN MONITOR'),
          h('button', { onclick: () => Q.openStatus('log') }, 'TRIGGER LOG')),
        outBar);
      const outGuard = Q.watchForm({ id: 'config:output', label: 'SACN OUTPUT', scope: outForm, bar: outBar, save: saveOutput });
      root.replaceChildren(h('div', { class: 'pad setup2' },
        h('div', { class: 'panel list' }, h('div', { class: 'hd' }, 'SPACES'),
          Object.entries(spaces).filter(([id]) => !id.startsWith('_')).map(([id, x]) => h('button', { class: id === cfgSpace ? 'sel' : '', onclick: () => {
            if (cfgSpace === id) return;
            Q.leaving(() => { Q.feedback(`CONFIG SPACE · ${x.name || id}`); cfgSpace = id; redrawConfig(); });
          } }, U(x.name || id))),
          h('button', { onclick: () => Q.leaving(async () => {
            const id = await Q.prompt('Space ID (letters, digits, - _ .)'); if (!id) return;
            if (spaces[id]) return Q.toast(`SPACE ${U(id)} EXISTS`, true);
            const u = await Q.prompt('Universe'); if (!u) return;
            const r = await save('spaces', id, { name: id, universes: { [u]: {} } }, U(id)); if (r.ok) cfgSpace = id;
          }) }, '+ SPACE')),
        h('div', {},
          h('div', { class: 'panel' }, h('div', { class: 'hd' }, `SPACE ${U(sid)}`, h('span', { class: 'r' }, 'HOME, HOME PALETTE: SHOW FILE')), spaceForm),
          h('div', { class: 'panel', style: { marginTop: '12px' } }, h('div', { class: 'hd' }, 'SACN OUTPUT'), outForm),
          safePanel)));
    }
  });

  Q.pages.config.render = () => cfgTick?.();

  // ---------- TRIGGERS ----------
  const KINDS = [['gpi', 'GPI', 'GPI number'], ['rosstalk', 'ROSSTALK', 'GPI number or word'], ['closures', 'CLOSURES', 'closure input name']];
  // A trigger line: one or more command lines split by ';', each parsed by the server's parser (playback only).
  async function parseTrigger(text, space) {
    const parts = String(text).split(';').map(s => s.trim()).filter(Boolean);
    if (!parts.length) return { ok: false, message: 'EMPTY' };
    const cmds = [], echo = [];
    for (const p of parts) {
      const r = await Q.parse(p, { playback: true, space });
      if (!r.ok) return { ok: false, message: r.message, incomplete: r.incomplete };
      cmds.push(...r.commands); echo.push(r.echo);
    }
    return { ok: true, cmds, echo: echo.join(' ; ') };
  }
  let trigQ = '';
  const redrawTriggers = page('triggers', async root => {
    {
      const doc = await Q.loadDoc();
      const T = doc.triggers || {};
      const space = Q.space;
      const rows = [];
      for (const [kind] of KINDS) for (const [k, v] of Object.entries(T[kind] || {})) if (!k.startsWith('_')) rows.push({ kind, key: k, v });
      const stored = rows.map(r => { const v = r.v; const open = v && !Array.isArray(v) ? v.onOpen : null; const main = open ? (({ onOpen, ...rest }) => rest)(v) : v; return [main, open]; });
      const printed = rows.length ? (await Q.call('POST', '/api/print', { cmds: stored.flatMap(([a, b]) => [a ?? [], b ?? []]) })).lines : [];
      const row = (kind, key, line, openLine, isNew = false) => {
        const keyIn = inp(key, { style: { width: '120px' }, placeholder: KINDS.find(x => x[0] === kind)[2], disabled: !isNew });
        const lineIn = inp(line, { class: 'cl m', placeholder: 'TAKE LOOK DAY ; TAKE OVERLAY BG-RED' });
        const openIn = kind === 'closures' ? inp(openLine, { class: 'cl m', placeholder: 'ON OPEN (optional)' }) : null;
        const echo = h('div', { class: 'echo' });
        const check = async () => {
          const r = await parseTrigger(lineIn.value, space);
          lineIn.classList.toggle('bad', !r.ok && !r.incomplete);
          echo.className = 'echo' + (r.ok ? '' : ' bad');
          echo.textContent = r.ok ? `= ${r.echo}` : r.message;
          return r;
        };
        let t; lineIn.addEventListener('input', () => { clearTimeout(t); t = setTimeout(check, 150); });
        const go = async () => {
          const k = keyIn.value.trim(); if (!k) return Q.toast('NEEDS AN INPUT NAME', true);
          if (isNew && T[kind]?.[k] !== undefined) return Q.toast(`${U(kind)} ${U(k)} EXISTS`, true);
          const r = await check(); if (!r.ok) return Q.toast(r.message, true);
          let open = null;
          if (openIn?.value.trim() && r.cmds.length > 1) return Q.toast('ON OPEN NEEDS ONE COMMAND ON CLOSE', true);
          if (openIn?.value.trim()) { const o = await parseTrigger(openIn.value, space); if (!o.ok) return Q.toast(`ON OPEN: ${o.message}`, true); open = o.cmds; }
          return save('triggers', [kind, k], open ? { ...r.cmds[0], onOpen: open.length === 1 ? open[0] : open } : (r.cmds.length === 1 ? r.cmds[0] : r.cmds), `${U(kind)} ${U(k)}`);
        };
        if (line) check();
        // New-input rows always show; saved ones carry their name and line for FIND.
        const tr = h('tr', { class: 'trow', ...(isNew ? {} : { 'data-q': `${kind} ${key} ${line || ''} ${openLine || ''}`.toLowerCase() }),
          ...Q.contextMenu(() => [{ label: 'SAVE', run: () => guard.save() },
            ...(isNew ? [] : [{ label: 'DELETE…', danger: true, run: async () => { if (await Q.confirm(`Delete ${U(kind)} ${U(key)}?`, 'DELETE', true)) save('triggers', [kind, key], null); } }])]) },
          h('td', {}, keyIn), h('td', {}, lineIn, openIn, echo),
          h('td', { class: 'acts' }, h('button', { class: 'on', onclick: () => guard.save() }, 'SAVE'),
            isNew ? null : Q.more(`${kind} ${key}`, [{ label: 'DELETE…', danger: true, run: async () => { if (await Q.confirm(`Delete ${U(kind)} ${U(key)}?`, 'DELETE', true)) save('triggers', [kind, key], null); } }])));
        const guard = Q.watchForm({ id: `trigger:${kind}:${isNew ? '+new' : key}`, label: `${U(kind)} ${isNew ? 'NEW INPUT' : U(key)}`, scope: tr, bar: tr, compact: true, save: go });
        return tr;
      };
      const count = h('span', { class: 'dim m' }, '');
      const runFind = () => { const [n, all] = filterRows('trigs', trigQ); count.textContent = trigQ ? `${n} OF ${all}` : `${all} TRIGGERS`; };
      const find = Q.findBox('trigq', 'FIND: INPUT, LOOK, OVERLAY OR ANY WORD OF THE LINE', e => { trigQ = e.target.value.trim().toLowerCase(); runFind(); });
      find.value = trigQ;
      root.replaceChildren(h('div', { class: 'pad', id: 'trigs' },
        h('p', { class: 'dim', style: { marginTop: 0 } }, `Command-line syntax, playback commands only. No SPACE: runs in ${U(space)}. With ON OPEN, ON CLOSE takes one command.`),
        h('div', { class: 'row findrow' }, find, count),
        ...KINDS.map(([kind, label]) => h('div', { class: 'panel', style: { marginBottom: '12px' } },
          h('div', { class: 'hd' }, label),
          h('table', { class: 't' },
            ...rows.map((r, i) => r.kind === kind ? row(kind, r.key, printed[2 * i], printed[2 * i + 1], false) : null).filter(Boolean),
            row(kind, '', '', '', true))))));
      runFind();
    }
  });

  // ---------- TSL ----------
  const redrawTsl = page('tsl', async root => {
    {
      const doc = await Q.loadDoc();
      const spaces = Object.entries(doc.spaces || {}).filter(([id]) => !id.startsWith('_'));
      root.replaceChildren(h('div', { class: 'pad' },
        h('p', { class: 'dim', style: { marginTop: 0 } }, 'Tally to the multiviewer (TSL UMD): each space sends its look name and ON AIR, SAFE and FX state to one display index.'),
        h('table', { class: 't' }, h('tr', {}, ['SPACE', 'PROTOCOL', 'HOST', 'PORT', 'VERSION', 'INDEX', 'STATUS', ''].map(x => h('th', {}, x))),
          spaces.map(([id, S]) => {
            const t = S.tsl || {};
            const f = { protocol: sel(t.protocol || 'udp', [['udp', 'UDP'], ['tcp', 'TCP']]), host: inp(t.host, { placeholder: '10.0.0.20' }), port: inp(t.port, { type: 'number', style: { width: '90px' } }),
              version: sel(t.version ?? 5, [[5, '5.0'], [3.1, '3.1']]), index: inp(t.index ?? 0, { type: 'number', style: { width: '80px' } }) };
            const go = async () => {
              const cur = (await Q.loadDoc()).spaces?.[id]?.tsl || t;
              return save('spaces', [id, 'tsl'], { ...cur, protocol: f.protocol.value, host: f.host.value.trim(), port: num(f.port.value), version: Number(f.version.value), index: num(f.index.value) }, `${U(id)} TSL`);
            };
            const tr = h('tr', {}, h('td', {}, U(S.name || id)), h('td', {}, f.protocol), h('td', {}, f.host), h('td', {}, f.port), h('td', {}, f.version), h('td', {}, f.index),
              h('td', { class: 'dim', id: `tslst-${id}` }, S.tsl ? '' : 'OFF'),
              h('td', { class: 'acts' }, h('button', { class: 'on', onclick: () => guard.save() }, 'SAVE'), S.tsl ? h('button', { class: 'danger', onclick: () => save('spaces', [id, 'tsl'], null, `${U(id)} TSL`) }, 'OFF') : null));
            const guard = Q.watchForm({ id: `tsl:${id}`, label: `${U(S.name || id)} TSL`, scope: tr, bar: tr, compact: true, save: go });
            return tr;
          }))));
      const hl = await Q.call('GET', '/api/health');
      for (const d of Object.values(hl.tsl?.destinations || {})) { const el = d.space && $(`#tslst-${CSS.escape(d.space)}`); if (el) el.textContent = d.ok ? `SENDING · ${U(d.text)}` : `ERR ${U(d.error)}`; }
    }
  });

  // ---------- PATCH ----------
  let uni = null, pick = null, newAt = null, pinAddr = null;
  // The address field stays on the page. U/A is universe/address (3/344). ABS counts from 1: universe 1 is 1–512, so 1366 is 3/342.
  let catchAbs = false, catchText = '', catchCh = '', catchFocus = null, catchKey = '';
  const SPACE_HUE = [210, 168, 262, 28, 332, 145];
  // Fixture list: find filters rows in place (no redraw, so typing keeps focus) and keeps its text across redraws.
  let patchQ = '';
  // Several fixtures ticked for BULK reassign (id set), the shift-click anchor, and the BULK form's picks.
  let multi = new Set(), multiAnchor = null;
  const bulk = { profile: '', mode: '', policy: 'next', touched: false };
  let PF = null; // public/lib/patchfit.js, loaded when the page draws
  // Native Patch review state (Design Book impact table). Reserved space keeps neighbouring controls steady.
  const patchNative = {
    profile: '', mode: '', pick: null, token: null, review: null, status: '',
    available: null, busy: false, moves: {}, focus: null,
  };
  const filterRows = (table, q) => {
    let n = 0, all = 0;
    for (const tr of document.querySelectorAll(`#${table} tr[data-q]`)) { all++; const on = !q || tr.dataset.q.includes(q); tr.hidden = !on; if (on) n++; }
    return [n, all];
  };
  const patchFind = () => {
    const count = h('span', { class: 'dim m' }, '');
    const box = Q.findBox('patchq', 'FIND: ADDRESS, NAME, ID OR PROFILE', e => { patchQ = e.target.value.trim().toLowerCase(); const [n, all] = filterRows('patchtab', patchQ); count.textContent = patchQ ? `${n} OF ${all}` : ''; });
    box.value = patchQ;
    requestAnimationFrame(() => { const [n, all] = filterRows('patchtab', patchQ); count.textContent = patchQ ? `${n} OF ${all}` : ''; });
    return h('div', { class: 'row findrow' }, box, count,
      h('button', { type: 'button', title: 'Tick every fixture shown', onclick: () => {
        for (const tr of document.querySelectorAll('#patchtab tr[data-id]')) if (!tr.hidden) multi.add(tr.dataset.id);
        Q.feedback(`PATCH SELECT · ${multi.size} CHANNELS`); redrawPatch();
      } }, 'ALL'),
      h('button', { type: 'button', disabled: !multi.size, onclick: () => { multi.clear(); Q.feedback('PATCH SELECT · NONE'); redrawPatch(); } }, 'NONE'));
  };
  const patchSort = Q.sorter('patch', { addr: Q.byNum(([, f]) => f.address), label: Q.byText(([id, f]) => f.label || id), profile: Q.byText(r => r[3]), ch: Q.byNum(r => r[2]) }, { key: 'addr', dir: 1 }, () => redrawPatch());
  const cloneMode = mode => JSON.parse(JSON.stringify(mode || {}));
  const moveKey = (id, index) => `${id}:${index}`;
  const stagedMoves = () => Object.entries(patchNative.moves).map(([key, v]) => {
    const [fixture, index] = key.split(':');
    return { fixture, index: Number(index), universe: Number(v.universe), address: Number(v.address) };
  }).filter(m => m.fixture && Number.isFinite(m.index) && Number.isFinite(m.universe) && Number.isFinite(m.address));
  const impactVerdict = row => {
    const issues = (row.placements || []).flatMap(p => p.issues || []);
    if (!issues.length) return { label: 'FITS', bad: false };
    const codes = [...new Set(issues.map(p => String(p.code || 'issue').toUpperCase()))];
    return { label: codes[0] || 'BLOCKED', bad: true };
  };
  const sayPlace = (u, a, n) => `U${u}/${String(a).padStart(3, '0')}–${String(a + n - 1).padStart(3, '0')}`;
  // PROFILE REPORT (AC, Dec 14: moved from DIAGNOSTICS > PROFILE to PATCH): read-only qlx-profile report for one
  // fixture mode. Opens from NATIVE PATCH REVIEW with its profile and mode picked. No edit, no sACN.
  Q.profileReport = async (want = {}) => {
    const status = h('div', { class: 'diag-note dim', role: 'status' }, 'LOADING NATIVE PROFILE…');
    const profileSel = h('select', { id: 'diag-profile', 'aria-label': 'Profile' });
    const modeSel = h('select', { id: 'diag-mode', 'aria-label': 'Mode' });
    const inspectBtn = h('button', { type: 'button', class: 'on', disabled: true }, 'INSPECT');
    let lastReport = null;
    const exportBtn = h('button', { type: 'button', disabled: true, title: 'Save this report as JSON', onclick: () => {
      if (!lastReport) return;
      Q.files.save({ what: 'EXPORT REPORT', name: `qlx-profile-${lastReport.profile}-${lastReport.mode}.json`.replace(/[^\w.-]/g, '_'), text: JSON.stringify(lastReport, null, 1) });
    } }, 'EXPORT REPORT');
    const report = h('pre', { class: 'diag-profile-report', 'aria-live': 'polite' }, '');
    const meta = h('div', { class: 'diag-note dim' });
    const d = h('dialog', { class: 'profile-report diag-profile', 'aria-label': 'Profile report' },
      h('div', { class: 'hd' }, 'PROFILE REPORT', h('span', { class: 'r dim' }, 'QLX-PROFILE · READ ONLY')),
      status,
      h('div', { class: 'row diag-profile-pick' }, h('label', {}, 'PROFILE', profileSel), h('label', {}, 'MODE', modeSel), inspectBtn, exportBtn),
      meta, report,
      h('menu', {}, h('button', { type: 'button', onclick: () => d.close() }, 'CLOSE')));
    d.onclose = () => d.remove();
    document.body.append(d); d.showModal();
    let catalog = [];
    const fillModes = (mode) => {
      const modes = catalog.find(item => item.id === profileSel.value)?.modes || [];
      modeSel.replaceChildren(...(modes.length ? modes : ['']).map(m => h('option', { value: m, selected: m === mode }, m || 'NONE')));
      modeSel.disabled = !modes.length;
      inspectBtn.disabled = !modes.length;
    };
    profileSel.addEventListener('change', () => fillModes());
    inspectBtn.addEventListener('click', async () => {
      inspectBtn.disabled = true; exportBtn.disabled = true; lastReport = null;
      status.textContent = 'RUNNING QLX-PROFILE…'; report.textContent = '';
      try {
        const q = new URLSearchParams({ profile: profileSel.value, mode: modeSel.value });
        const data = await Q.call('GET', `/api/native/profile/inspect?${q}`);
        if (!data?.ok) {
          status.textContent = data?.message || 'INSPECT FAILED';
          meta.textContent = data?.bin ? `BIN ${data.bin}` : '';
          report.textContent = data?.stderr || '';
          return;
        }
        status.textContent = data.issues ? `REPORT WITH ${data.issues} ISSUE${data.issues === 1 ? '' : 'S'} (EXIT ${data.exitCode})` : `CLEAN REPORT (EXIT ${data.exitCode})`;
        meta.textContent = `${U(data.profile)} / ${U(data.mode)} · ${data.bin}`;
        report.textContent = JSON.stringify(data.report, null, 2);
        lastReport = { product: 'QLX', report: 'profile', exportedAt: new Date().toISOString(), profile: data.profile, mode: data.mode,
          bin: data.bin, exitCode: data.exitCode, issues: data.issues, result: data.report };
        exportBtn.disabled = false;
      } catch (error) {
        status.textContent = error?.message || 'INSPECT FAILED';
      } finally {
        inspectBtn.disabled = !modeSel.value;
      }
    });
    try {
      const data = await Q.call('GET', '/api/native/profile');
      if (!data?.ok) { status.textContent = data?.message || 'NATIVE PROFILE UNAVAILABLE'; return; }
      catalog = data.profiles || [];
      if (!data.available) {
        status.textContent = 'QLX-PROFILE NOT INSTALLED ON THIS HOST';
        meta.textContent = 'Install ships /usr/local/bin/qlx-profile in the look-engine image, or set QLX_PROFILE_BIN.';
        profileSel.replaceChildren(h('option', { value: '' }, 'NONE'));
        fillModes();
        return;
      }
      status.textContent = catalog.length ? 'SELECT A PROFILE AND MODE' : 'NO PROFILES IN THIS SHOW';
      meta.textContent = `BIN ${data.bin}${data.showFile ? ` · SHOW ${data.showFile}` : ''} · READ ONLY`;
      profileSel.replaceChildren(...(catalog.length ? catalog : [{ id: '', name: 'NONE' }]).map(item =>
        h('option', { value: item.id, selected: item.id === want.profile }, item.id ? `${U(item.name || item.id)} (${item.id})` : 'NONE')));
      profileSel.disabled = !catalog.length;
      fillModes(want.mode);
    } catch { status.textContent = 'NATIVE PROFILE UNAVAILABLE'; }
  };
  const buildNativePatch = (doc, profiles) => {
    const catalog = Object.entries(profiles).filter(([id]) => id && !String(id).startsWith('_'))
      .map(([id, p]) => ({
        id,
        name: p?.name || id,
        modes: Object.keys(p?.modes || {}).filter(m => m && !String(m).startsWith('_')),
      })).filter(p => p.modes.length);
    if (!catalog.length) {
      return h('div', { class: 'panel patch-native', id: 'patch-native' },
        h('div', { class: 'hd' }, 'NATIVE PATCH REVIEW', h('span', { class: 'r dim' }, 'NO PROFILES')),
        h('p', { class: 'dim m patch-native-status' }, 'Add a fixture profile before reviewing Patch.'));
    }
    if (!catalog.some(p => p.id === patchNative.profile)) patchNative.profile = catalog[0].id;
    const entry = catalog.find(p => p.id === patchNative.profile) || catalog[0];
    if (!entry.modes.includes(patchNative.mode)) patchNative.mode = entry.modes[0];
    const profileSel = sel(patchNative.profile, catalog.map(p => [p.id, U(p.name || p.id)]), { id: 'npatch-profile', 'aria-label': 'Profile for native review' });
    const modeSel = sel(patchNative.mode, entry.modes.map(m => [m, U(m)]), { id: 'npatch-mode', 'aria-label': 'Mode for native review' });
    profileSel.addEventListener('change', () => {
      patchNative.profile = profileSel.value;
      patchNative.mode = '';
      patchNative.token = null; patchNative.review = null; patchNative.moves = {}; patchNative.pick = null;
      redrawPatch();
    });
    modeSel.addEventListener('change', () => {
      patchNative.mode = modeSel.value;
      patchNative.token = null; patchNative.review = null; patchNative.moves = {}; patchNative.pick = null;
      redrawPatch();
    });
    const review = patchNative.review;
    const affected = Array.isArray(review?.affected) ? review.affected : [];
    const problems = Array.isArray(review?.problems) ? review.problems : [];
    const blockers = affected.filter(row => impactVerdict(row).bad).length;
    const status = h('p', {
      class: 'dim m patch-native-status' + (problems.length ? ' bad' : ''),
      role: 'status',
      id: 'npatch-status',
    }, patchNative.status
      || (patchNative.available === false ? 'QLX-PATCH NOT INSTALLED IN THIS IMAGE'
        : review
          ? (review.ok
            ? `REVIEW CLEAN · ${affected.length} AFFECTED · TOKEN READY`
            : `REVIEW BLOCKED · ${problems.length || blockers} ISSUE${(problems.length || blockers) === 1 ? '' : 'S'}`)
          : 'REVIEW A MODE TO FILL THE IMPACT TABLE. APPLY NEEDS A FRESH TOKEN AND CONFIRM.'));
    const runReview = async () => {
      if (patchNative.busy) return;
      const modeDoc = profiles[patchNative.profile]?.modes?.[patchNative.mode];
      if (!modeDoc) return Q.toast('PICK A PROFILE AND MODE', true);
      patchNative.busy = true; patchNative.status = 'REVIEWING…'; redrawPatch();
      try {
        const data = await Q.call('POST', '/api/native/patch/review', {
          profile: patchNative.profile,
          mode: patchNative.mode,
          draft_mode: cloneMode(modeDoc),
          moves: stagedMoves(),
          session: 'setup',
        });
        if (data?.setup === false) { patchNative.status = 'SETUP PIN'; Q.toast('SETUP PIN', true); return; }
        if (data?.available === false) {
          patchNative.available = false;
          patchNative.review = null; patchNative.token = null;
          patchNative.status = data.message || 'QLX-PATCH NOT INSTALLED';
          return;
        }
        patchNative.available = true;
        patchNative.review = {
          ok: !!data.ok,
          affected: data.affected || data.review?.affected || [],
          problems: data.problems || data.review?.problems || [],
          grid: data.grid || data.review?.grid || null,
          footprint: data.footprint ?? data.review?.footprint ?? null,
          changed: data.changed ?? data.review?.changed,
        };
        patchNative.token = data.ok ? (data.token || null) : null;
        patchNative.status = '';
        if (!data.ok && data.message && !patchNative.review.problems.length) {
          patchNative.status = data.message;
        }
      } catch (error) {
        patchNative.token = null; patchNative.review = null;
        patchNative.status = error?.message || 'REVIEW FAILED';
      } finally {
        patchNative.busy = false; redrawPatch();
      }
    };
    const runApply = async () => {
      if (patchNative.busy || !patchNative.token) return;
      if (!await Q.confirm(
        `Apply native Patch for ${U(patchNative.profile)} / ${U(patchNative.mode)}? Revalidates the show, then writes atomically.`,
        'APPLY PATCH',
        true,
      )) return;
      patchNative.busy = true; patchNative.status = 'APPLYING…'; redrawPatch();
      try {
        const data = await Q.call('POST', '/api/native/patch/apply', {
          token: patchNative.token,
          confirm: true,
          session: 'setup',
        });
        if (data?.setup === false) { patchNative.status = 'SETUP PIN'; Q.toast('SETUP PIN', true); return; }
        if (!data?.ok) {
          patchNative.token = null;
          patchNative.status = data?.message || (data?.problems?.[0]?.message) || 'APPLY REFUSED';
          Q.toast(patchNative.status, true);
          return;
        }
        Q.doc = null;
        patchNative.token = null; patchNative.review = null; patchNative.moves = {}; patchNative.pick = null;
        patchNative.status = data.message || 'NATIVE PATCH APPLIED';
        Q.toast(patchNative.status);
      } catch (error) {
        patchNative.status = error?.message || 'APPLY FAILED';
        Q.toast(patchNative.status, true);
      } finally {
        patchNative.busy = false; redrawPatch();
      }
    };
    const impactHead = h('div', { class: 'patch-impact-head' },
      h('span', { class: 'caption' }, affected.length
        ? `${affected.length} AFFECTED · ${blockers} BLOCKER${blockers === 1 ? '' : 'S'}`
        : '0 AFFECTED'),
      h('b', {}, affected.length ? 'CURRENT FIXTURES ON THIS MODE' : 'NO REVIEW YET'));
    const impactList = h('div', { class: 'patch-impact-list', id: 'npatch-impact', 'aria-label': 'Affected fixture review' },
      ...(affected.length ? affected.map(row => {
        const verdict = impactVerdict(row);
        const primary = row.placements?.[0];
        const before = row.before?.[0];
        const fp = primary?.footprint || review?.footprint || 1;
        const also = (row.placements || []).length > 1 ? ' + ALSO' : '';
        const from = before ? sayPlace(before.universe, before.address, fp) : '—';
        const to = primary ? sayPlace(primary.universe, primary.address, fp) : '—';
        return h('button', {
          type: 'button',
          class: 'patch-impact-row' + (patchNative.pick === row.id ? ' sel' : ''),
          'aria-pressed': patchNative.pick === row.id ? 'true' : 'false',
          'data-fixture': row.id,
          onclick: () => { patchNative.pick = row.id; redrawPatch(); },
        },
          h('span', {},
            h('b', {}, `#${U(row.id)} · ${U(row.label || row.id)}${row.candidate ? ' · NEW' : ''}`),
            h('small', {}, `${from} → ${to}${also}`)),
          h('span', { class: 'verdict' + (verdict.bad ? ' bad' : '') }, verdict.label));
      }) : [h('div', { class: 'dim m patch-impact-empty' }, 'Run REVIEW to list primary and also placements.')]));
    const picked = affected.find(row => row.id === patchNative.pick) || null;
    const moveEditors = h('div', { class: 'patch-move-editors', id: 'npatch-moves' });
    if (picked) {
      moveEditors.append(
        h('p', { class: 'dim m' }, `STAGE MOVES FOR #${U(picked.id)}. RE-REVIEW AFTER CHANGES.`),
        ...(picked.placements || []).map(place => {
          const key = moveKey(picked.id, place.index);
          const staged = patchNative.moves[key];
          const uBox = inp(staged?.universe ?? place.universe, { type: 'number', min: 1, 'aria-label': `Universe for ${picked.id} placement ${place.index}` });
          const aBox = inp(staged?.address ?? place.address, { type: 'number', min: 1, max: 512, 'aria-label': `Address for ${picked.id} placement ${place.index}` });
          const commit = () => {
            patchNative.moves[key] = { universe: Number(uBox.value), address: Number(aBox.value) };
            patchNative.token = null;
            patchNative.focus = key;
          };
          uBox.addEventListener('change', commit);
          aBox.addEventListener('change', commit);
          return h('div', { class: 'row patch-move-row' },
            h('span', { class: 'dim m' }, place.index === 0 ? 'PRIMARY' : `ALSO ${place.index}`),
            uBox, aBox,
            h('span', { class: 'dim m' }, `END ${place.end} · ${place.footprint} CH`));
        }),
      );
    } else {
      moveEditors.append(h('p', { class: 'dim m patch-impact-note' },
        affected.length ? 'Select a fixture to stage primary or also address moves.' : 'Impact rows reserve this space after REVIEW.'));
    }
    const grid = review?.grid;
    const excerpt = h('div', { class: 'patch-excerpt', 'aria-label': 'Patch address excerpt' });
    if (grid?.cells?.length) {
      excerpt.append(
        h('div', { class: 'patch-excerpt-head' }, `U${grid.universe} · ${grid.start}–${grid.start + grid.cells.length - 1}${grid.fixture ? ` · #${U(grid.fixture)}` : ''}`),
        h('div', { class: 'patch-excerpt-grid' }, ...grid.cells.map(cell => {
          const owners = cell.owners || [];
          const clash = owners.length > 1 || cell.out;
          const mine = grid.fixture && owners.includes(grid.fixture);
          return h('div', {
            class: 'patch-excerpt-cell' + (mine ? ' mine' : owners.length ? ' taken' : '') + (clash ? ' clash' : '') + (cell.out ? ' out' : ''),
            title: owners.length ? owners.join(', ') : 'FREE',
          }, cell.offset != null ? String(cell.offset) : '·');
        })),
        h('div', { class: 'patch-excerpt-legend dim m' }, 'OFFSET ON FOCUS · TAKEN · CLASH / OUTSIDE'),
      );
    } else {
      excerpt.append(h('div', { class: 'patch-excerpt-empty dim m' }, 'Address excerpt appears after REVIEW.'));
    }
    const problemList = problems.length
      ? h('ul', { class: 'patch-native-problems' }, problems.slice(0, 8).map(p => h('li', {},
        `${String(p.code || '').toUpperCase()}${p.fixture ? ` · #${U(p.fixture)}` : ''}: ${p.message || ''}`)))
      : null;
    const actions = h('div', { class: 'full row actbar' },
      h('button', { class: 'on', type: 'button', disabled: patchNative.busy, onclick: runReview }, patchNative.busy && patchNative.status === 'REVIEWING…' ? 'REVIEWING…' : 'REVIEW'),
      h('button', {
        class: 'on', type: 'button',
        disabled: patchNative.busy || !patchNative.token,
        title: patchNative.token ? 'Confirm and apply the reviewed Patch' : 'Review must succeed before apply',
        onclick: runApply,
      }, 'CONFIRM APPLY'),
      h('button', {
        type: 'button',
        disabled: patchNative.busy || (!patchNative.review && !Object.keys(patchNative.moves).length),
        onclick: () => {
          patchNative.token = null; patchNative.review = null; patchNative.moves = {}; patchNative.pick = null; patchNative.status = '';
          redrawPatch();
        },
      }, 'CLEAR REVIEW'),
      h('button', { type: 'button', title: 'Read-only qlx-profile report for this profile and mode', onclick: () => Q.profileReport({ profile: patchNative.profile, mode: patchNative.mode }) }, 'PROFILE REPORT…'));
    return h('div', { class: 'panel patch-native', id: 'patch-native' },
      h('div', { class: 'hd' }, 'NATIVE PATCH REVIEW', h('span', { class: 'r dim' }, 'QLX-PATCH · NO SACN')),
      h('div', { class: 'form patch-native-form' },
        field('PROFILE', profileSel), field('MODE', modeSel),
        h('div', { class: 'full' }, status),
        h('div', { class: 'full patch-native-split' },
          h('div', { class: 'patch-impact' }, impactHead, impactList, moveEditors),
          excerpt),
        problemList ? h('div', { class: 'full' }, problemList) : null,
        actions));
  };
  // Every patch redraw comes from a pick, a tab or the review panel; with the fixture form edited, it asks first.
  const redrawPatch = () => Q.leaving(drawPatch);
  const drawPatch = page('patch', async root => {
    {
      PF ||= await import('/lib/patchfit.js');
      const doc = await Q.loadDoc();
      for (const id of [...multi]) if (!doc.fixtures?.[id]) multi.delete(id);
      if (multi.size < 2) bulk.touched = false;
      const owner = {};
      for (const [id, S] of Object.entries(doc.spaces || {})) {
        if (id.startsWith('_')) continue;
        const list = Array.isArray(S.universes) ? S.universes : Object.keys(S.universes || {});
        for (const u of list) owner[Number(u)] = id;
      }
      const spaceHue = {};
      for (const id of Object.keys(doc.spaces || {})) if (!id.startsWith('_') && spaceHue[id] == null) spaceHue[id] = SPACE_HUE[Object.keys(spaceHue).length % SPACE_HUE.length];
      const unis = Object.keys(owner).map(Number).sort((a, b) => a - b);
      const hueHere = spaceHue[owner[uni]] ?? 210;
      if (!unis.includes(uni)) uni = unis[0] ?? null;
      const profiles = doc.profiles || {};
      const footprint = f => profiles[f.profile]?.modes?.[f.mode]?.footprint
        ?? Math.max(1, ...(profiles[f.profile]?.modes?.[f.mode]?.slots || []).map(s => (s.bits === 16 ? s.fine ?? s.ch + 1 : s.ch)));
      const fixtures = Object.entries(doc.fixtures || {}).filter(([id, f]) => !id.startsWith('_') && Number(f.universe) === uni).sort((a, b) => a[1].address - b[1].address);
      const slots = Array(513).fill(null);
      for (const [id, f] of fixtures) for (let a = f.address; a < f.address + footprint(f) && a <= 512; a++) slots[a] = slots[a] ? 'CLASH' : id;
      // One colour per fixture type, stable for the profile id, so a patched run reads as a block.
      const hueOf = s => { let n = 0; for (let i = 0; i < s.length; i++) n = (n * 33 + s.charCodeAt(i)) % 360; return n; };
      const DFLT = { intensity: [0, 100], cct: [1000, 20000], tint: [-100, 100], hue: [0, 360], sat: [0, 100] };
      const modeSlots = (profileId, modeId) => {
        const m = profiles[profileId]?.modes?.[modeId];
        if (!m) return [];
        if (Array.isArray(m.slots)) return m.slots.map(s => ({ param: s.param, ch: Number(s.ch), bits: s.bits === 16 ? 16 : 8, fine: s.bits === 16 ? Number(s.fine ?? s.ch + 1) : null, min: s.min, max: s.max, fixed: s.fixed }));
        if (Array.isArray(m.params)) return m.params.map(([name, ch, size]) => ({ param: String(name), ch: Number(ch), bits: Number(size) === 2 ? 16 : 8, fine: Number(size) === 2 ? Number(ch) + 1 : null }));
        return [];
      };
      const unitOf = p => p === 'cct' ? 'K' : p === 'hue' ? '°' : '%';
      const rangeOfSlot = s => { const d = DFLT[s.param] || [0, 100]; return `${s.min ?? d[0]}–${s.max ?? d[1]}${unitOf(s.param)}`; };
      const saySlot = (s, off) => {
        const fine = s.bits === 16 && s.fine === off;
        const role = s.fixed != null ? `FIXED ${s.fixed}` : s.bits === 16 ? (fine ? '16-BIT FINE' : '16-BIT COARSE') : '8-BIT';
        return `${U(s.param)} · ${role} · ${rangeOfSlot(s)}`;
      };
      const about = a => {
        const id = slots[a];
        if (!id) return { hue: null, mark: String(a), lines: [['PIN / SPAN', `${uni}/${String(a).padStart(3, '0')} · FREE`], ['FIXTURE', 'FREE'], ['TYPE', '—'], ['THIS SLOT', 'No fixture is patched here'], ['MAP', '—']] };
        if (id === 'CLASH') return { hue: null, mark: '!', lines: [['PIN / SPAN', `${uni}/${String(a).padStart(3, '0')} · CLASH`], ['FIXTURE', 'CLASH'], ['TYPE', '—'], ['THIS SLOT', 'Two fixtures use this address'], ['MAP', '—']] };
        const F = doc.fixtures[id], off = a - F.address + 1, list = modeSlots(F.profile, F.mode);
        const fp = footprint(F);
        const here = list.filter(s => s.ch === off || s.fine === off);
        const map = list.map(s => `${s.ch} ${U(s.param)}${s.bits === 16 ? `+${s.fine}` : ''}`).join(' · ');
        // A slot can carry several parameters, and one parameter can be several ranges of 0–255. That list lives
        // in the card under the grid, not in the cell.
        const slotText = here.length
          ? here.map(s => {
            const ranges = (s.ranges || []).map(r => `${r.from ?? r.min ?? ''}–${r.to ?? r.max ?? ''} ${U(r.label || r.name || '')}`.trim()).filter(Boolean);
            return saySlot(s, off) + (ranges.length ? ` (${ranges.join(', ')})` : '');
          }).join(' · ')
          : `Offset ${off}. Nothing mapped in the profile`;
        return { hue: hueOf(F.profile), lines: [
          ['PIN / SPAN', `${uni}/${String(a).padStart(3, '0')} · ${F.address}–${F.address + fp - 1}`],
          ['FIXTURE', `${U(F.label || id)} · ${id}`],
          ['TYPE', `${U(profiles[F.profile]?.name || F.profile)} · ${U(F.mode)}`],
          ['THIS SLOT', slotText],
          ['MAP', map || '—'],
        ] };
      };
      const info = h('div', { class: 'patchinfo', id: 'patchinfo' });
      const paintInfo = a => {
        const d = a ? about(a) : null;
        const lines = d ? d.lines : [['PIN / SPAN', '—'], ['FIXTURE', '—'], ['TYPE', '—'], ['THIS SLOT', 'Hover or click a DMX address'], ['MAP', '—']];
        info.replaceChildren(...lines.flatMap(([k, v]) => [h('span', { class: 'k' }, k), h('span', { class: 'v', title: v }, v)]));
      };
      // Design Book address map: soft cell chrome, always-visible address #, amber pin (not white inset).
      // Fixture blocks (AC, Dec 14): each fixture's footprint draws as one bar in its type's colour. The first cell
      // carries the channel, the others the parameter on that address (R G B W, K, I, + for a 16-bit fine half), so a
      // multi-parameter LED reads at a glance. The legend under the map lists each type and mode on this universe.
      const padA = n => String(n).padStart(3, '0');
      const slotCache = {};
      const slotsOf = F => (slotCache[`${F.profile}\u0000${F.mode}`] ??= modeSlots(F.profile, F.mode));
      const tagAt = (F, off) => {
        const list = slotsOf(F);
        const coarse = list.filter(s => s.ch === off), fine = list.find(s => s.fine === off);
        if (coarse.length) return paramTag(coarse[0].param) + (coarse.length > 1 ? '*' : '');
        if (fine) return paramTag(fine.param) + '+';
        return '·';
      };
      const pickCell = a => {
        const id = slots[a];
        pinAddr = a;
        catchText = catchAbs ? String((uni - 1) * 512 + a) : `${uni}/${a}`;
        catchKey = `${uni}/${a}`;
        if (id && id !== 'CLASH') { pick = id; newAt = null; } else { pick = null; newAt = a; }
        Q.feedback(`PATCH ADDRESS · ${uni}/${a} · ${pick ? `CHANNEL ${pick}` : id === 'CLASH' ? 'CLASH' : 'FREE'}`);
        redrawPatch();
      };
      const grid = h('div', { class: 'pgrid patch-map', role: 'group', 'aria-label': 'Patch address cells' }, Array.from({ length: 512 }, (_, k) => {
        const a = k + 1, id = slots[a];
        const F = id && id !== 'CLASH' ? doc.fixtures[id] : null;
        const kind = !id ? 'free' : id === 'CLASH' ? 'conflict' : 'occupied';
        const label = kind === 'free' ? 'Free' : kind === 'conflict' ? 'Clash' : String(id);
        const inSpan = !!(F && id === pick);
        let cls = 'address' + (inSpan ? ' span-pick' : ''), body = padA(a), style = null, tip = `${uni}/${padA(a)} · ${label}`;
        if (F) {
          const fp = footprint(F), off = a - F.address + 1, first = off === 1, last = off === fp || a === 512;
          cls += ' fx' + (first ? ' fx-first' : '') + (last ? ' fx-last' : '') + (a % 32 === 0 ? ' fx-rowend' : '') + (a % 32 === 1 ? ' fx-rowstart' : '');
          style = `--fx-h:${hueOf(F.profile)}`;
          const tag = tagAt(F, off);
          body = [h('span', { class: 'an' }, padA(a)), h('span', { class: first ? 'ft id' : 'ft' }, first ? U(id) : tag)];
          tip = `${uni}/${padA(a)} · CHANNEL ${U(id)} · ${U(profiles[F.profile]?.name || F.profile)} ${U(F.mode)} · ${F.address}–${F.address + fp - 1} · ${tag}`;
        }
        return h('button', {
          type: 'button',
          class: cls,
          style,
          'data-a': String(a),
          'data-kind': kind,
          'aria-pressed': String(a === pinAddr),
          'aria-label': `Address ${a} · ${label}`,
          title: tip,
          onclick: () => pickCell(a),
        }, body);
      }));
      // Legend: one line per type and mode on this universe, in its colour, with count and footprint.
      const kinds = new Map();
      for (const [, f] of fixtures) {
        const key = `${f.profile}\u0000${f.mode}`;
        const k = kinds.get(key) || { profile: f.profile, mode: f.mode, n: 0, w: footprint(f), first: f.address };
        k.n++; kinds.set(key, k);
      }
      const legend = kinds.size ? h('div', { class: 'patch-legend', 'aria-label': 'Fixture types on this universe' }, [...kinds.values()].sort((x, y) => x.first - y.first).map(k => {
        const tags = slotsOf(k).map(s => paramTag(s.param)).filter((t, i, all) => all.indexOf(t) === i).join(' ');
        return h('span', { class: 'lg', style: `--fx-h:${hueOf(k.profile)}`, title: `${U(profiles[k.profile]?.name || k.profile)} · ${U(k.mode)} · ${k.w} CH · ${tags}` },
          h('i', {}), `${k.n} × ${U(profiles[k.profile]?.name || k.profile)} · ${U(k.mode)} · ${k.w} CH`, tags ? h('span', { class: 'dim' }, ` ${tags}`) : null);
      })) : null;
      // Right-click (AC, Dec 14): a shortcut only. SELECT = a click on the cell or row, NEW FIXTURE = NEW with the
      // address set, PATCH A CHANNEL HERE = the PATCH box above the map, PROFILE REPORT and DELETE = their buttons.
      let delOpen = null; // the open form's DELETE, so a menu delete of the fixture being edited drops its draft too
      const selectFixture = id => {
        const f = doc.fixtures[id];
        if (!f) return;
        pick = id; pinAddr = Number(f.address); newAt = null;
        if (Number(f.universe) !== uni) uni = Number(f.universe);
        Q.feedback(`PATCH INSPECT · CHANNEL ${id} · ${f.universe}/${f.address}`);
        redrawPatch();
      };
      const unpatch = async id => {
        if (id === pick && delOpen) return delOpen();
        if (await Q.confirm(`Unpatch ${U(id)}? Remove it from looks and groups first.`, 'DELETE', true)) await save('fixtures', id, null, U(id));
      };
      const newFixtureAt = a => { pick = null; newAt = a; pinAddr = a; Q.feedback(`PATCH · NEW FIXTURE FORM · ${uni}/${a}`); redrawPatch(); };
      const fixtureActs = id => {
        const f = doc.fixtures[id];
        if (!f) return [];
        const next = Number(f.address) + footprint(f);
        const nextFree = Number(f.universe) === uni && next <= 512 && !slots[next];
        return [
          { label: `SELECT CHANNEL ${U(id)}`, run: () => selectFixture(id) },
          nextFree ? { label: `NEW FIXTURE AT ${uni}/${next}`, run: () => newFixtureAt(next) } : null,
          { label: 'PROFILE REPORT…', run: () => Q.profileReport({ profile: f.profile, mode: f.mode }) },
          { label: `DELETE ${U(id)}…`, danger: true, run: () => unpatch(id) },
        ].filter(Boolean);
      };
      const cellActs = a => {
        const id = slots[a];
        if (id === 'CLASH') return covering(uni, a).map(H => ({ label: `SELECT CHANNEL ${U(H.id)}${H.also ? ' (ALSO)' : ''}`, run: () => selectFixture(H.id) }));
        if (id) return fixtureActs(id);
        return [
          { label: `NEW FIXTURE AT ${uni}/${a}`, run: () => newFixtureAt(a) },
          { label: 'PATCH A CHANNEL HERE…', run: () => { catchText = catchAbs ? String((uni - 1) * 512 + a) : `${uni}/${a}`; catchKey = ''; pinAddr = a; catchFocus = 'ch'; redrawPatch(); } },
        ];
      };
      // One menu for the whole map: the cell under the pointer (or the focused one, menu key) picks the list.
      let menuCell = null;
      const cellOf = e => Number(e.target?.closest?.('[data-a]')?.dataset.a) || null;
      grid.addEventListener('contextmenu', e => { menuCell = cellOf(e); }, true);
      grid.addEventListener('pointerdown', e => { menuCell = cellOf(e); }, true);
      for (const [k, fn] of Object.entries(Q.contextMenu(() => (menuCell ? cellActs(menuCell) : [])))) grid.addEventListener(k.slice(2), fn);
      const shownAddr = () => pinAddr || (pick && Number(doc.fixtures[pick]?.universe) === uni ? Number(doc.fixtures[pick].address) : null);
      grid.addEventListener('mouseover', e => { const cell = e.target.closest('[data-a]'); if (cell) paintInfo(+cell.dataset.a); });
      grid.addEventListener('mouseleave', () => paintInfo(shownAddr()));
      paintInfo(shownAddr());
      const form = h('div', { class: 'panel', id: 'pform' });
      const edit = (id, address) => {
        const f = id ? doc.fixtures[id] : { profile: Object.keys(profiles)[0], mode: Object.keys(Object.values(profiles)[0]?.modes || {})[0], universe: uni, address };
        const x = { id: inp(id || catchCh || '', { disabled: !!id, placeholder: '101' }), label: inp(f.label), profile: sel(f.profile, Object.entries(profiles).map(([pid, p]) => [pid, U(p.name || pid)])),
          mode: h('select'), universe: sel(f.universe ?? uni, unis.map(u => [u, `${u} (${U(owner[u])})`])), address: inp(f.address, { type: 'number', min: 1, max: 512 }),
          also: inp(id ? PF.alsoText(PF.placementsOf(f)) : '', { placeholder: '2/101 3/20', autocomplete: 'off', spellcheck: 'false', title: 'Extra addresses for this channel, universe/address, space between' }),
          fit: h('div', { class: 'full fitbox', id: 'fitbox', role: 'status' }),
          mx: inp(f.map?.x, { type: 'number', placeholder: 'x %' }), my: inp(f.map?.y, { type: 'number', placeholder: 'y %' }),
          curve: sel(Array.isArray(f.curve) ? 'custom' : f.curve || 'linear', CURVE_OPTS),
          points: inp(Array.isArray(f.curve) ? f.curve.map(([a, b]) => `${a}:${b}`).join(' ') : '', { placeholder: '0:0 100:0 100:100  (in:out %)' }) };
        const showPts = () => { x.points.style.display = x.curve.value === 'custom' ? '' : 'none'; };
        x.curve.addEventListener('change', () => {
          if (x.curve.value === 'custom' && !x.points.value) x.points.value = '0:0 100:0 100:100';
          Q.feedback(`PATCH DRAFT · DIMMER CURVE ${x.curve.value}`); showPts();
        });
        showPts();
        const modes = () => { x.mode.replaceChildren(...Object.entries(profiles[x.profile.value]?.modes || {}).map(([mid, m]) => h('option', { value: mid, selected: mid === f.mode }, `${U(mid)} · ${m.footprint ?? '?'} CH`))); plan(); paintFit(); };
        // Profile search: type part of a name, profile id or Eos type number; the list narrows to the matches.
        const allProfiles = Object.entries(profiles).map(([pid, p]) => [pid, U(p.name || pid)]);
        x.find = inp('', { type: 'search', placeholder: `FIND A PROFILE (${allProfiles.length})`, autocomplete: 'off' });
        x.found = h('span', { class: 'dim m found' }, '');
        const filterProfiles = () => {
          const q = x.find.value.trim().toLowerCase(), keep = x.profile.value;
          const hits = allProfiles.filter(([pid, l]) => !q || `${pid} ${l}`.toLowerCase().replace(/_/g, ' ').includes(q.replace(/_/g, ' ')));
          x.profile.replaceChildren(...(hits.length ? hits : [['', 'NO MATCH']]).map(([v, l]) => h('option', { value: v, selected: v === keep }, l)));
          x.profile.disabled = !hits.length;
          x.found.textContent = q ? `${hits.length} MATCH${hits.length === 1 ? '' : 'ES'}` : '';
          if (x.profile.value !== keep) modes();
        };
        x.find.addEventListener('input', filterProfiles);
        x.find.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); x.profile.focus(); } });
        // Range patch (new fixtures only): COUNT fixtures of this profile and mode, one after another from ADDRESS,
        // GAP spare addresses between them. IDs and labels get -1, -2... and 1, 2...; one save, all or nothing.
        x.count = inp(1, { type: 'number', min: 1, max: 512 });
        x.gap = inp(0, { type: 'number', min: 0, max: 511 });
        x.plan = h('div', { class: 'full dim m rangeplan' }, '');
        const fp = () => footprint({ profile: x.profile.value, mode: x.mode.value });
        const range = () => {
          const n = Math.max(1, Math.floor(num(x.count.value) || 1)), gap = Math.max(0, Math.floor(num(x.gap.value) || 0));
          const base = x.id.value.trim(), label = x.label.value.trim(), start = num(x.address.value) || 1, w = fp();
          return Array.from({ length: n }, (_, k) => ({
            id: n === 1 ? base : `${base}-${k + 1}`, label: n === 1 ? label : label ? `${label} ${k + 1}` : '', address: start + k * (w + gap), last: start + k * (w + gap) + w - 1 }));
        };
        function plan() {
          if (id || !x.plan) return;
          const r = range(), a = r[0], z = r[r.length - 1];
          x.plan.textContent = r.length === 1 ? `1 FIXTURE · ${fp()} CH · ADDRESSES ${a.address}-${a.last}`
            : `${r.length} × ${fp()} CH · ADDRESSES ${a.address}-${z.last} · IDS ${U(a.id || '?')} … ${U(z.id || '?')}`;
          x.plan.classList.toggle('bad', z.last > 512);
        }
        for (const el of [x.count, x.gap, x.id, x.label, x.address]) el.addEventListener('input', plan);
        x.mode.addEventListener('change', () => { Q.feedback(`PATCH DRAFT · FIXTURE MODE ${x.mode.value}`); plan(); paintFit(); });
        x.profile.addEventListener('change', () => { Q.feedback(`PATCH DRAFT · PROFILE ${profiles[x.profile.value]?.name || x.profile.value}`); modes(); });
        x.universe.addEventListener('change', () => { Q.feedback(`PATCH DRAFT · UNIVERSE ${x.universe.value}`); paintFit(); });
        for (const el of [x.address, x.also, x.count, x.gap]) el.addEventListener('input', () => paintFit());
        // FIT: what the form says now, checked against the rest of the patch. Nothing here is saved.
        const fitSpec = () => {
          const list = [{ universe: Number(x.universe.value), address: Number(x.address.value) }];
          const more = PF.alsoFromText(x.also.value);
          return { id: id || '', profile: x.profile.value, mode: x.mode.value, space: id ? f.space || owner[list[0].universe] : owner[list[0].universe], placements: [...list, ...more.filter(Boolean)], badAlso: more.some(m => !m) };
        };
        const sayProblem = (p, w) => {
          const where = p.index ? `ALSO U${p.universe ?? ''}` : 'PRIMARY';
          if (p.kind === 'overlap') return `${p.index ? `ALSO ${sayPlaceLite(p.universe, p.address, w)}` : sayPlaceLite(p.universe, p.address, w)} OVERLAPS ${p.with.slice(0, 4).map(o => `${U(o.id)} (${o.from === o.to ? o.from : `${o.from}–${o.to}`})`).join(', ')}${p.with.length > 4 ? ` +${p.with.length - 4}` : ''}`;
          if (p.kind === 'overflow') return `${p.index ? 'ALSO ' : ''}RUNS PAST 512 (ENDS ${p.end})`;
          if (p.kind === 'nouniverse') return `UNIVERSE ${p.universe} IS NOT IN THIS SPACE`;
          if (p.kind === 'self') return 'ALSO ADDRESS OVERLAPS ITS OWN OTHER ADDRESS';
          if (p.kind === 'nomode') return 'NO SUCH PROFILE MODE';
          return `${where} ADDRESS NOT A NUMBER`;
        };
        const sayPlaceLite = (u, a, w) => PF.sayPlace(u, a, w);
        const fitNow = () => {
          const spec = fitSpec();
          const r = PF.fitCheck(doc, spec);
          if (spec.badAlso) r.problems.push({ kind: 'bad', index: 1 });
          const was = id ? footprint(f) : 0;
          const changed = !!id && (x.profile.value !== f.profile || x.mode.value !== f.mode);
          const L = changed ? PF.lostParams(doc, id, x.profile.value, x.mode.value) : null;
          return { spec, r, was, changed, L };
        };
        function paintFit() {
          if (!id && Number(x.count.value) > 1) { x.fit.replaceChildren(h('span', { class: 'dim m' }, 'RANGE: CHECKED ON SAVE')); return; }
          const { spec, r, was, changed, L } = fitNow();
          const rows = [];
          rows.push(h('div', { class: 'fitline' }, h('b', {}, `${r.w || '?'} CH`), changed && was !== r.w ? h('span', { class: 'dim' }, ` · WAS ${was} CH`) : '', ' · ', r.ok ? `${PF.sayPlace(spec.placements[0].universe, spec.placements[0].address, r.w)}${spec.placements.length > 1 ? ` + ${spec.placements.length - 1} ALSO` : ''} FITS` : ''));
          for (const p of r.problems) rows.push(h('div', { class: 'fitline bad' }, sayProblem(p, r.w)));
          if (L?.lost.length) {
            const by = [['LOOK', L.used.looks], ['OVERLAY', L.used.overlays], ['PRESET', L.used.presets], ['HOME', L.used.homes]].filter(([, l]) => l.length).map(([k, l]) => `${l.length} ${k}${l.length > 1 && k !== 'HOME' ? 'S' : ''}`);
            rows.push(h('div', { class: 'fitline warn' }, `NOT MAPPED AFTER: ${L.lost.map(U).join(' ')}`, by.length ? ` · SET BY ${by.join(', ')}; VALUES STAY, IGNORED` : ' · NOT USED'));
          }
          if (L?.gained.length) rows.push(h('div', { class: 'fitline dim' }, `NEW: ${L.gained.map(U).join(' ')}`));
          if (!r.ok) {
            const occ = PF.occupancy(doc, new Set(id ? [id] : []));
            const moved = []; let fail = false;
            r.problems.forEach(p => {
              if (p.kind === 'bad' || p.kind === 'nomode' || p.kind === 'self') return;
              const q = PF.nextFree(doc, occ, spec.space, r.w, spec.placements[p.index] || spec.placements[0]);
              if (!q) { fail = true; return; }
              moved[p.index] = q;
              for (let a = q.address; a < q.address + r.w; a++) occ.set(`${q.universe}/${a}`, id || '_');
            });
            const any = moved.some(Boolean);
            const next = h('button', { type: 'button', class: 'on', disabled: !any, onclick: () => {
              const list = spec.placements.map((pl, i) => moved[i] || pl);
              x.universe.value = String(list[0].universe); x.address.value = String(list[0].address);
              x.also.value = PF.alsoText(list);
              for (const el of [x.universe, x.address, x.also]) el.dispatchEvent(new Event('change', { bubbles: true }));
              Q.feedback(`PATCH DRAFT · NEXT FREE ${list[0].universe}/${list[0].address}`);
              paintFit();
            } }, any ? `NEXT FREE · ${moved.filter(Boolean).map(q => `U${q.universe}/${q.address}`).join(' ')}` : 'NEXT FREE · NO ROOM');
            rows.push(h('div', { class: 'row fitacts' }, next,
              h('button', { type: 'button', onclick: () => { x.address.focus(); x.address.select(); Q.feedback('PATCH DRAFT · EDIT ADDRESS'); } }, 'EDIT ADDRESS'),
              h('button', { type: 'button', class: 'danger', onclick: () => { guard.discard(); Q.feedback('PATCH DRAFT · DISCARDED'); redrawPatch(); } }, 'DISCARD')));
            if (fail && any) rows.push(h('div', { class: 'fitline dim' }, 'SOME ADDRESSES HAVE NO ROOM IN THIS SPACE'));
          }
          // A button that repaints the box must not take focus with it: leaving the form would ask DISCARD / SAVE.
          const held = x.fit.contains(document.activeElement);
          x.fit.replaceChildren(...rows);
          x.fit.classList.toggle('bad', !r.ok);
          if (held) (x.fit.querySelector('button:not([disabled])') || x.address).focus({ preventScroll: true });
        }
        modes();
        const go = async () => {
          const fid = x.id.value.trim(); if (!fid) return Q.toast('NEEDS AN ID', true);
          if (!x.profile.value) return Q.toast('PICK A PROFILE', true);
          const u = Number(x.universe.value);
          if (!id && range().length > 1) return goRange(u);
          const fs = fitNow();
          if (!fs.r.ok) { paintFit(); Q.toast(sayProblem(fs.r.problems[0], fs.r.w), true); return { ok: false }; }
          if (fs.L?.count && !await Q.confirm(`${U(id)}: ${fs.L.count} look, overlay, preset or home entries set ${fs.L.lost.map(U).join(' ')}. Values stay in the show and are ignored while this mode is used.`, 'SAVE')) return { ok: false };
          const cur = (await Q.loadDoc()).fixtures || {};
          if (!id && cur[fid]) return Q.toast(`ID ALREADY USED: ${U(fid)}`, true);
          const value = { ...(id ? cur[id] || doc.fixtures[id] : {}), label: x.label.value.trim() || fid, profile: x.profile.value, mode: x.mode.value, space: owner[u], universe: u, address: num(x.address.value) };
          if (x.curve.value === 'linear') delete value.curve;
          else if (x.curve.value !== 'custom') value.curve = x.curve.value;
          else {
            const pts = x.points.value.trim().split(/[\s,]+/).filter(Boolean).map(t => t.split(':').map(Number));
            if (pts.some(p => p.length !== 2 || p.some(Number.isNaN))) return Q.toast('CURVE POINTS: IN:OUT (0:0 100:0 100:100)', true);
            value.curve = pts;
          }
          if (x.mx.value !== '' && x.my.value !== '') value.map = { x: Number(x.mx.value), y: Number(x.my.value) }; else delete value.map;
          if (!value.label) delete value.label;
          const alsoList = fs.spec.placements.slice(1);
          if (alsoList.length) value.also = alsoList.map(q => `${q.universe}/${q.address}`); else delete value.also;
          const r = await save('fixtures', fid, value, U(fid)); if (r.ok) pick = fid;
          return r;
        };
        const curveOf = () => {
          if (x.curve.value === 'linear') return undefined;
          if (x.curve.value !== 'custom') return x.curve.value;
          const pts = x.points.value.trim().split(/[\s,]+/).filter(Boolean).map(t => t.split(':').map(Number));
          return pts.some(p => p.length !== 2 || p.some(Number.isNaN)) ? null : pts;
        };
        async function goRange(u) {
          const list = range(), curve = curveOf();
          if (curve === null) return Q.toast('CURVE POINTS: IN:OUT (0:0 100:0 100:100)', true);
          const taken = list.filter(r => doc.fixtures?.[r.id]).map(r => U(r.id));
          if (taken.length) return Q.toast(`ID${taken.length > 1 ? 'S' : ''} ALREADY USED: ${taken.slice(0, 4).join(', ')}${taken.length > 4 ? '…' : ''}`, true);
          if (list[list.length - 1].last > 512) return Q.toast(`RANGE RUNS PAST 512 (ENDS AT ${list[list.length - 1].last})`, true);
          const clash = list.find(r => slots.slice(r.address, r.last + 1).some(Boolean));
          if (Number(u) === uni && clash) return Q.toast(`${U(clash.id)} AT ${clash.address} OVERLAPS ${U(slots.slice(clash.address, clash.last + 1).find(Boolean))}`, true);
          if (!await Q.confirm(`Patch ${list.length} × ${U(profiles[x.profile.value]?.name || x.profile.value)} on universe ${u}, addresses ${list[0].address}-${list[list.length - 1].last}?`, 'PATCH')) return;
          const all = { ...((await Q.loadDoc()).fixtures || {}) };
          for (const r of list) {
            all[r.id] = { label: r.label || r.id, profile: x.profile.value, mode: x.mode.value, space: owner[u], universe: u, address: r.address };
            if (curve !== undefined) all[r.id].curve = curve;
          }
          // One save of the whole section: the server checks the lot and takes all of it or none.
          const res = await save('fixtures', null, all, `${list.length} FIXTURES`);
          if (res.ok) { pick = list[0].id; newAt = null; }
          return res;
        }
        const del = async () => { if (await Q.confirm(`Unpatch ${U(id)}? Remove it from looks and groups first.`, 'DELETE', true)) { const r = await save('fixtures', id, null, U(id)); if (r.ok) { guard.discard(); pick = null; } } };
        delOpen = id ? del : null;
        const formBar = h('div', { class: 'full row actbar' }, h('button', { class: 'on', onclick: () => guard.save() }, 'SAVE'),
          id ? h('button', { class: 'danger', onclick: del }, 'DELETE') : null,
          h('button', { onclick: () => { pick = null; newAt = null; Q.feedback('PATCH · NEW FIXTURE FORM'); redrawPatch(); } }, 'NEW'));
        const sub = t => h('div', { class: 'full sub' }, t);
        form.replaceChildren(h('div', { class: 'hd' }, id ? `FIXTURE ${U(id)}` : 'NEW FIXTURE', h('span', { class: 'r' }, 'SPACE FROM UNIVERSE')),
          h('div', { class: 'form' },
            x.fit,
            sub('IDENTITY'), field('ID', x.id), field('LABEL', x.label),
            sub('TYPE'), field('FIND', h('span', { class: 'row' }, x.find, x.found)), field('PROFILE', x.profile), field('MODE', x.mode),
            sub('PLACEMENT'), field('UNIVERSE', x.universe), field('ADDRESS', x.address), field('ALSO', x.also),
            id ? null : field('COUNT / GAP', h('span', { class: 'row' }, x.count, x.gap)),
            id ? null : x.plan,
            sub('OUTPUT'), field('DIMMER CURVE', h('span', { class: 'row' }, x.curve, x.points)),
            id ? null : field('', h('span', { class: 'dim m' }, 'MAP X / Y: PER FIXTURE, AFTER PATCHING')),
            field('MAP X / Y %', h('span', { class: 'row' }, x.mx, x.my)),
            formBar));
        const guard = Q.watchForm({ id: 'patch:fixture', label: id ? `FIXTURE ${U(id)}` : 'NEW FIXTURE', scope: form, bar: formBar, save: go });
      };
      // BULK: one profile and mode for every ticked fixture. Preview first; SAVE writes the whole section or nothing.
      const editBulk = () => {
        const ids = [...multi].filter(i => doc.fixtures[i]);
        const first = doc.fixtures[ids[0]];
        if (!bulk.profile || !profiles[bulk.profile]) bulk.profile = first.profile;
        if (!profiles[bulk.profile]?.modes?.[bulk.mode]) bulk.mode = bulk.profile === first.profile && profiles[bulk.profile]?.modes?.[first.mode] ? first.mode : Object.keys(profiles[bulk.profile]?.modes || {})[0];
        const pSel = sel(bulk.profile, Object.entries(profiles).map(([pid, p]) => [pid, U(p.name || pid)]), { 'aria-label': 'Profile for selected' });
        const mSel = sel(bulk.mode, Object.entries(profiles[bulk.profile]?.modes || {}).map(([mid, m]) => [mid, `${U(mid)} · ${m.footprint ?? '?'} CH`]), { 'aria-label': 'Mode for selected' });
        const polSel = sel(bulk.policy, [['next', 'MOVE IF NEEDED'], ['keep', 'KEEP ADDRESSES']], { 'aria-label': 'Overlap policy' });
        const plan = PF.planReassign(doc, ids, { profile: bulk.profile, mode: bulk.mode }, bulk.policy);
        const same = ids.every(i => doc.fixtures[i].profile === bulk.profile && doc.fixtures[i].mode === bulk.mode);
        const dropped = plan.rows.filter(r => r.drops.count);
        const sayP = list => list.map(q => `${q.universe}/${q.address}`).join(' + ');
        const table = h('table', { class: 't bulkplan' },
          h('tr', {}, h('th', {}, 'CHANNEL'), h('th', {}, 'WAS'), h('th', {}, 'NOW'), h('th', {}, ''), h('th', {}, 'DROPS')),
          plan.rows.map(r => h('tr', { class: r.blocked ? 'bad' : r.status === 'MOVED' ? 'moved' : '' },
            h('td', { class: 'rowname' }, U(r.id)), h('td', { class: 'dim' }, sayP(r.from)), h('td', {}, sayP(r.to)),
            h('td', { class: 'verdict' + (r.blocked ? ' bad' : '') }, r.status),
            h('td', { class: 'dim' }, r.drops.lost.length ? `${r.drops.lost.map(U).join(' ')}${r.drops.count ? ` · ${r.drops.count} USED` : ''}` : ''))));
        const actions = h('div', { class: 'full row actbar' },
          h('button', { class: 'on', type: 'button', onclick: () => guard.save() }, `SAVE ${ids.length}`),
          h('button', { type: 'button', onclick: () => { multi.clear(); bulk.touched = false; Q.feedback('PATCH SELECT · NONE'); redrawPatch(); } }, 'CLEAR SELECTION'));
        const repaint = () => { Q.feedback(`PATCH DRAFT · ${ids.length} CHANNELS · ${bulk.profile} ${bulk.mode} · ${bulk.policy === 'next' ? 'MOVE IF NEEDED' : 'KEEP ADDRESSES'}`); drawPatch(); };
        pSel.addEventListener('change', () => { bulk.touched = true; bulk.profile = pSel.value; bulk.mode = ''; repaint(); });
        mSel.addEventListener('change', () => { bulk.touched = true; bulk.mode = mSel.value; repaint(); });
        polSel.addEventListener('change', () => { bulk.touched = true; bulk.policy = polSel.value; repaint(); });
        const other = ids.filter(i => Number(doc.fixtures[i].universe) !== uni).length;
        const go = async () => {
          if (same) return Q.toast('NO CHANGE: PICK ANOTHER PROFILE OR MODE', true) || { ok: false };
          if (!plan.ok) return Q.toast(`${plan.blocked} CHANNEL${plan.blocked > 1 ? 'S' : ''} BLOCKED: ${plan.rows.find(r => r.blocked).status}`, true) || { ok: false };
          if (dropped.length && !await Q.confirm(`${dropped.length} of ${ids.length} channels lose mapped parameters that looks, overlays, presets or home set. Values stay in the show and are ignored while this mode is used.`, 'SAVE')) return { ok: false };
          const r = await save('fixtures', null, PF.applyPlan(doc, plan, { profile: bulk.profile, mode: bulk.mode }), `${ids.length} CHANNELS`);
          if (r.ok) { multi.clear(); bulk.touched = false; pick = ids[0]; }
          return r;
        };
        form.replaceChildren(h('div', { class: 'hd' }, `${ids.length} CHANNELS`, h('span', { class: 'r' }, other ? `${other} ON OTHER UNIVERSES` : 'BULK')),
          h('div', { class: 'form' },
            h('div', { class: 'full fitbox' + (plan.ok ? '' : ' bad') },
              h('div', { class: 'fitline' }, h('b', {}, `${plan.w || '?'} CH EACH`), ` · ${plan.moved} MOVED · ${plan.blocked} BLOCKED${same ? ' · NO CHANGE' : ''}`),
              dropped.length ? h('div', { class: 'fitline warn' }, `${dropped.length} CHANNELS DROP MAPPED PARAMETERS USED BY LOOKS, OVERLAYS, PRESETS OR HOME`) : null),
            h('div', { class: 'full sub' }, 'TYPE'), field('PROFILE', pSel), field('MODE', mSel), field('OVERLAP', polSel),
            h('div', { class: 'full bulkscroll' }, table),
            actions));
        const guard = Q.watchForm({ id: 'patch:bulk', label: `${ids.length} CHANNELS`, scope: form, bar: actions, save: go, dirty: () => bulk.touched && !same, discard: () => { multi.clear(); bulk.touched = false; } });
      };
      const covering = (u, a) => {
        const hits = [];
        for (const [id, f] of Object.entries(doc.fixtures || {})) {
          if (id.startsWith('_') || !f) continue;
          const w = footprint(f);
          const hit = (universe, address, also) => {
            if (Number(universe) !== u || a < Number(address) || a >= Number(address) + w) return;
            hits.push({ id, f, w, off: a - Number(address) + 1, also });
          };
          hit(f.universe, f.address, false);
          for (const A of f.also || []) hit(A.universe, A.address, true);
        }
        return hits;
      };
      const sayHit = hits => {
        if (!hits.length) return null;
        return hits.map(H => {
          const name = U(H.f.label || H.id), type = U(profiles[H.f.profile]?.name || H.f.profile);
          const where = H.also ? `ALSO AT ${H.f.universe}/${H.f.address}` : `START ${H.f.universe}/${H.f.address}`;
          return `CHANNEL ${U(H.id)} · ${name} · ${type} ${U(H.f.mode)} · ${where} · ADDRESS ${H.off} OF ${H.w}`;
        }).join('   ');
      };
      const addrBox = inp(catchText, { id: 'catchaddr', placeholder: catchAbs ? '1366' : '3/344', autocomplete: 'off', spellcheck: 'false',
        title: catchAbs ? 'Absolute address, counted from 1 across universes of 512. 1366 is universe 3 address 342.' : 'Universe/address. 344 uses the universe tab. 3/344 is universe 3.' });
      const chBox = inp(catchCh, { id: 'catchch', placeholder: '101', autocomplete: 'off', title: 'Channel to patch at this address' });
      const hitEl = h('span', { class: 'hit', id: 'catchhit' }, '');
      const patchBtn = h('button', { class: 'on' }, 'PATCH');
      const toAbs = (u, a) => (u - 1) * 512 + a;
      const fromAbs = n => ({ u: Math.floor((n - 1) / 512) + 1, a: ((n - 1) % 512) + 1 });
      const where = (u, a) => `${u}/${a} · ABS ${toAbs(u, a)}`;
      const parseAddr = text => {
        const s = String(text || '').trim().replace(/^address\s+/i, '');
        if (!s) return null;
        if (catchAbs) {
          if (!/^\d+$/.test(s)) return { bad: 'TYPE 1366' };
          const n = +s;
          if (n < 1) return { bad: 'COUNT FROM 1' };
          const { u, a } = fromAbs(n);
          if (!unis.includes(u)) return { bad: `NO UNIVERSE ${u}` };
          return { u, a, abs: n };
        }
        const both = s.match(/^(\d+)\s*\/\s*(\d+)$/), bare = s.match(/^(\d+)$/);
        if (!both && !bare) return { bad: 'TYPE 3/344' };
        if (bare && +bare[1] > 512) return { bad: 'USE 3/344, OR ABS FOR A RUNNING COUNT' };
        const u = both ? +both[1] : uni, a = both ? +both[2] : +bare[1];
        if (!unis.includes(u)) return { bad: `NO UNIVERSE ${u}` };
        if (a < 1 || a > 512) return { bad: 'ADDRESS 1–512' };
        return { u, a, abs: toAbs(u, a) };
      };
      const paintCatch = () => {
        const p = parseAddr(catchText);
        chBox.hidden = patchBtn.hidden = true;
        if (!p) { hitEl.textContent = catchAbs ? 'TYPE AN ABSOLUTE ADDRESS, 1366' : 'TYPE A UNIVERSE/ADDRESS, 3/344'; hitEl.className = 'hit free'; return; }
        if (p.bad) { hitEl.textContent = p.bad; hitEl.className = 'hit free'; return; }
        const hits = covering(p.u, p.a);
        const said = sayHit(hits);
        if (said) { hitEl.textContent = `${where(p.u, p.a)} · ${said}`; hitEl.className = 'hit'; return; }
        hitEl.textContent = `${where(p.u, p.a)} IS FREE`;
        hitEl.className = 'hit free';
        chBox.hidden = patchBtn.hidden = false;
      };
      const flipAbs = abs => {
        if (abs === catchAbs) return;
        const p = parseAddr(catchText);
        catchAbs = abs;
        if (p && !p.bad) catchText = abs ? String(p.abs) : `${p.u}/${p.a}`;
        catchKey = ''; catchFocus = 'addr';
        Q.feedback(`PATCH ADDRESS FORMAT · ${abs ? 'ABSOLUTE' : 'UNIVERSE/ADDRESS'}`);
        redrawPatch();
      };
      const jump = () => {
        const p = parseAddr(catchText);
        if (!p || p.bad) { paintCatch(); return; }
        const key = `${p.u}/${p.a}`;
        const hits = covering(p.u, p.a).filter(H => !H.also);
        const id = hits[0]?.id || null;
        if (key === catchKey && p.u === uni) { pinAddr = p.a; paintCatch(); for (const cell of grid.querySelectorAll('[data-a]')) cell.classList.toggle('pin', +cell.dataset.a === p.a); paintInfo(p.a); return; }
        catchKey = key; pinAddr = p.a; uni = p.u;
        if (id) { pick = id; newAt = null; } else { pick = null; newAt = p.a; }
        catchFocus = 'addr';
        redrawPatch();
      };
      addrBox.addEventListener('input', () => { catchText = addrBox.value; catchKey = ''; jump(); });
      addrBox.addEventListener('focus', () => { catchFocus = 'addr'; });
      addrBox.addEventListener('blur', () => { if (catchFocus === 'addr') catchFocus = null; });
      addrBox.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); if (!chBox.hidden) chBox.focus(); } });
      chBox.addEventListener('input', () => { catchCh = chBox.value.trim(); });
      chBox.addEventListener('focus', () => { catchFocus = 'ch'; });
      chBox.addEventListener('blur', () => { if (catchFocus === 'ch') catchFocus = null; });
      const patchHere = async () => {
        const p = parseAddr(catchText);
        if (!p || p.bad) return Q.toast(p?.bad || 'TYPE 6/14', true);
        const id = chBox.value.trim();
        if (!id) return Q.toast('NEEDS A CHANNEL', true);
        if (covering(p.u, p.a).length) return Q.toast(`${p.u}/${p.a} IS ALREADY PATCHED`, true);
        catchCh = id;
        const existing = doc.fixtures?.[id];
        if (!existing) {
          pick = null; newAt = p.a; uni = p.u; catchFocus = null;
          Q.feedback(`PATCH DRAFT · CHANNEL ${id} AT ${p.u}/${p.a}`); redrawPatch();
          Q.toast(`CHANNEL ${U(id)} IS NEW. SET THE TYPE, THEN SAVE.`); return;
        }
        const w = footprint(existing);
        if (p.a + w - 1 > 512) return Q.toast(`CHANNEL ${U(id)} IS ${w} ADDRESSES AND RUNS PAST 512`, true);
        if (Number(existing.universe) === p.u && Number(existing.address) === p.a) return Q.toast(`CHANNEL ${U(id)} IS ALREADY AT ${p.u}/${p.a}`);
        if (!await Q.confirm(`Move channel ${U(id)} from ${existing.universe}/${existing.address} to ${p.u}/${p.a}?`, 'PATCH')) return;
        const value = { ...existing, universe: p.u, address: p.a, space: owner[p.u] };
        const r = await save('fixtures', id, value, `CHANNEL ${U(id)}`);
        if (r.ok) { pick = id; newAt = null; uni = p.u; catchKey = ''; }
      };
      patchBtn.addEventListener('click', patchHere);
      chBox.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); patchHere(); } });
      paintCatch();
      const catchBar = h('div', { class: 'catchbar' },
        h('span', { class: 'seg' },
          h('button', { class: catchAbs ? '' : 'sel', title: 'Universe/address, 3/344', onclick: () => flipAbs(false) }, 'U/A'),
          h('button', { class: catchAbs ? 'sel' : '', title: 'Absolute address, counted from 1. 512 ends universe 1. 1366 is 3/342.', onclick: () => flipAbs(true) }, 'ABS')),
        addrBox, hitEl, chBox, patchBtn);
      const free = 512 - slots.filter(Boolean).length;
      const rows = h('div', { class: 'prows', 'aria-hidden': 'true' }, ...Array.from({ length: 16 }, (_, i) => h('span', {}, String(i * 32 + 1))));
      const listAt = root.querySelector('#patchscroll')?.scrollTop || 0;
      const formAt = root.querySelector('#pform')?.scrollTop || 0;
      const nativeAt = root.querySelector('#patch-native')?.scrollTop || 0;
      // Prefer the selected fixture's profile/mode when the native review has no selection yet.
      if (pick && doc.fixtures[pick] && !patchNative.review) {
        const F = doc.fixtures[pick];
        if (F.profile && profiles[F.profile]?.modes?.[F.mode]) {
          if (!patchNative.profile) patchNative.profile = F.profile;
          if (!patchNative.mode) patchNative.mode = F.mode;
        }
      }
      const nativePanel = buildNativePatch(doc, profiles);
      root.replaceChildren(h('div', { class: 'pad patchpage' },
        h('div', { class: 'patchhead' },
          h('div', { class: 'row tabs' }, h('span', { class: 'hd' }, 'UNIVERSE'), unis.map(u => h('button', {
            class: 'utab' + (u === uni ? ' sel' : ''), style: { '--sh': String(spaceHue[owner[u]] ?? 210) },
            onclick: () => {
              if (uni !== u || pick != null || newAt != null) Q.feedback(`PATCH UNIVERSE · ${u}`);
              uni = u; pick = null; newAt = null; catchKey = ''; redrawPatch();
            } }, `${u} · ${U(owner[u])}`)),
            h('span', { class: 'dim m' }, `${fixtures.length} FIXTURES · ${slots.filter(Boolean).length} USED · ${free} FREE`)),
          catchBar,
          h('div', { class: 'pmap' }, rows, grid),
          legend,
          info),
        h('div', { class: 'patchwork' },
          h('div', { class: 'panel spacewash patchscroll', id: 'patchscroll', style: { '--sh': String(hueHere) } }, patchFind(), h('table', { class: 't', id: 'patchtab' },
            h('tr', {}, h('th', { class: 'tick' }, ''), patchSort.head('addr', 'ADDR', 'bignum'), patchSort.head('label', 'CHANNEL'), patchSort.head('profile', 'PROFILE'), patchSort.head('ch', 'CH')),
            patchSort.apply(fixtures.map(([id, f]) => [id, f, footprint(f), U(profiles[f.profile]?.name || f.profile)])).map(([id, f, w, pname], _i, all) => h('tr', {
              ...Q.contextMenu(() => fixtureActs(id)),
              class: 'rowtap' + (id === pick ? ' sel' : '') + (multi.has(id) ? ' ticked' : ''), style: `--fx-h:${hueOf(f.profile)}`, 'data-id': id, 'data-q': `${id} ${f.label || ''} ${f.address} ${pname} ${f.profile}`.toLowerCase(), onclick: e => {
                // Ctrl/Cmd toggles one, Shift ticks the run from the last one; a plain click selects just this fixture.
                if (e.ctrlKey || e.metaKey || e.shiftKey) {
                  const ids = all.map(r => r[0]);
                  if (e.shiftKey && multiAnchor && ids.includes(multiAnchor)) {
                    const [a, b] = [ids.indexOf(multiAnchor), ids.indexOf(id)].sort((x, y) => x - y);
                    for (const k of ids.slice(a, b + 1)) multi.add(k);
                  } else if (multi.has(id)) multi.delete(id); else { multi.add(id); if (multi.size === 1 && pick && pick !== id) multi.add(pick); }
                  multiAnchor = id; pick = id; newAt = null;
                  Q.feedback(`PATCH SELECT · ${multi.size} CHANNELS`); redrawPatch(); return;
                }
                multi.clear(); multiAnchor = id;
                if (pick !== id || pinAddr !== Number(f.address)) Q.feedback(`PATCH INSPECT · CHANNEL ${id} · ${f.universe}/${f.address}`);
                pick = id; pinAddr = Number(f.address); newAt = null;
                if (!patchNative.review) { patchNative.profile = f.profile || patchNative.profile; patchNative.mode = f.mode || patchNative.mode; }
                redrawPatch();
              } },
              h('td', { class: 'tick' }, h('input', { type: 'checkbox', 'data-nosave': '', checked: multi.has(id), 'aria-label': `Select channel ${id}`,
                onclick: e => { e.stopPropagation(); if (multi.has(id)) multi.delete(id); else { multi.add(id); if (multi.size === 1 && pick && pick !== id) multi.add(pick); } multiAnchor = id; pick = id; newAt = null; Q.feedback(`PATCH SELECT · ${multi.size} CHANNELS`); redrawPatch(); } })),
              h('td', { class: 'bignum' }, `${f.address}`), h('td', { class: 'rowname' }, U(id), f.label && U(f.label) !== U(id) ? h('span', { class: 'dim' }, `  ${U(f.label)}`) : ''), h('td', { class: 'dim' }, `${pname} ${U(f.mode)}`), h('td', { class: 'dim' }, `${w}`))))),
          form),
        nativePanel));
      const sc = root.querySelector('#patchscroll');
      if (sc) sc.scrollTop = listAt;
      const nativeEl = root.querySelector('#patch-native');
      if (nativeEl) nativeEl.scrollTop = nativeAt;
      const firstFree = slots.findIndex((v, i) => i > 0 && !v);
      if (multi.size >= 2) editBulk(); else edit(pick && doc.fixtures[pick] ? pick : null, newAt ?? (firstFree > 0 ? firstFree : 1));
      form.scrollTop = formAt;
      const focus = catchFocus === 'ch' ? chBox : catchFocus === 'addr' ? addrBox : null;
      if (focus) { focus.focus({ preventScroll: true }); const n = focus.value.length; focus.setSelectionRange?.(n, n); }
      else if (patchNative.focus) {
        const moveFocus = root.querySelector(`#npatch-moves input[aria-label*="${CSS.escape(patchNative.focus.split(':')[0])}"]`);
        patchNative.focus = null;
        moveFocus?.focus({ preventScroll: true });
      }
    }
  });

  // ---------- SHOW: export, import (one review for every format), history and restore ----------
  // Import: choose a file -> the server reads it (format detected) -> options for that format (target space; for
  // Eos / grandMA sequences, the cue lists that become looks) -> review: per section new / changed / removed, fixtures moved from another
  // space, and the show checker's errors -> pick the mode and sections -> APPLY. A copy of the show is kept first.
  const SECT_LABEL = { spaces: 'SPACES', profiles: 'FIXTURE TYPES', fixtures: 'FIXTURES', groups: 'GROUPS', presets: 'PALETTES', looks: 'LOOKS', overlays: 'OVERLAYS', effects: 'EFFECTS', triggers: 'TRIGGERS' };
  const MODES = { replace: ['REPLACE SHOW', 'Replace the show with the file'], new: ['NEW SHOW', 'New show from the file; current show saved to HISTORY'],
    merge: ['MERGE', 'Add and update from the file; keep the rest'], sync: ['UPDATE SPACE', 'Merge, then remove items missing from the file'] };
  const IMPORT_FORMATS = 'EOS CSV EXPORT + ASCII (.CSV/.ASC) · EOS ASCII (.ASC) · GRANDMA2/3 XML (.XML/.GMA) · STATION FILE · CSV PATCH · GDTF · MVR · OPEN FIXTURE LIBRARY (.JSON)';
  const whole = m => m === 'replace' || m === 'new'; // the show becomes the file: no sections to pick
  let imp = null, impFile = null, impMode = 'merge', impSections = null, impBusy = false, impNames = {}, impNew = false, impRoom = true, impKind = 'import';
  let opening = false; // OPEN SHOW: reading or taking a QLX show file
  const readFile = file => new Promise((ok, bad) => { const r = new FileReader(); r.onload = () => ok(String(r.result).replace(/^data:[^,]*,/, '')); r.onerror = () => bad(r.error); r.readAsDataURL(file); });
  // IMPORT: APPLY the review (merge, update space, new show from Eos, or a station file as the whole show).
  async function applyStagedImport({ confirm = true } = {}) {
    if (!imp?.id || !impFile) return false;
    const R = imp.review || {};
    if (R.errorCount) {
      Q.toast(R.errors?.[0] || `THE SHOW WOULDN'T LOAD (${R.errorCount})`, true);
      return false;
    }
    const nothing = !Object.values(R.sections || {}).some(x => x.counts.added || x.counts.changed || x.counts.removed);
    if (nothing) { Q.toast('NOTHING WOULD CHANGE', true); return false; }
    if (!whole(impMode) && !impSections.size) { Q.toast('PICK SECTIONS TO MERGE', true); return false; }
    if (impMode === 'new' && !String(impNames.space || '').trim()) { Q.toast('NAME THE SPACE FIRST (STUDIO, CHAPEL, STAGE)', true); return false; }
    if (confirm) {
      const n = Object.values(R.sections || {}).reduce((a, x) => a + x.counts.added + x.counts.changed + x.counts.removed, 0);
      if (!await Q.confirm(`${MODES[impMode][0]}: ${n} change${n === 1 ? '' : 's'} from ${impFile.name}. Current show saved to HISTORY.`, 'APPLY', impMode !== 'merge')) return false;
    }
    impBusy = true; redrawShow();
    const r = await Q.call('POST', '/api/import/apply', { id: imp.id, mode: impMode, sections: [...impSections], showName: impNames.show || '', spaceName: impNames.space || '', room: impRoom });
    impBusy = false;
    Q.actionResult(whole(impMode) ? 'OPEN IMPORTED SHOW' : 'APPLY IMPORT', r);
    if (!r.ok) { Q.toast(r.message, true); return false; }
    Q.toast(r.viewer ? `${r.message} · ${r.viewer.ok ? `VIEWER: ${r.viewer.fixtures} FIXTURES` : r.viewer.message}` : r.message, r.viewer && !r.viewer.ok);
    imp = null; impFile = null; impNames = {}; impNew = false; impKind = 'import'; Q.doc = null;
    Q.render(true);
    return true;
  }
  async function readImport(options = {}) {
    impBusy = true; redrawShow();
    const body = impFile.files ? { files: impFile.files, options } : { name: impFile.name, data: impFile.data, options };
    const r = await Q.call('POST', '/api/import/read', body);
    impBusy = false;
    Q.actionResult(impNew ? 'READ EOS EXPORT' : 'READ IMPORT FILE', r);
    if (!r.ok) {
      const f = impFile; imp = null; impFile = null; redrawShow();
      // A QLX show dropped on IMPORT: OPEN SHOW takes it.
      if (r.use === 'open' && f && !f.files && await Q.confirm(`${r.message}.`, 'OPEN SHOW…')) return readOpen(f);
      if (r.use !== 'open') Q.toast(r.message || 'CAN\'T READ THAT FILE', true);
      return;
    }
    if (impKind === 'eos' && !['eos', 'eoscsv'].includes(r.format)) { Q.toast(`NOT AN EOS EXPORT (${String(r.label).toUpperCase()})`, true); imp = null; impFile = null; return redrawShow(); }
    imp = r; impMode = r.mode; impSections = new Set(r.sections); impRoom = !!r.room?.placed;
    // NEW SHOW FROM EOS: start on NEW SHOW.
    const open = impNew && ((r.spaces || []).length ? 'new' : null);
    if (open && open !== impMode) { impMode = open; return reReview(); }
    redrawShow();
  }
  // OPEN SHOW: a QLX show file (.qlx.json) only. Read (checked; nothing changes), preview, then take it as the live show.
  // Anything else is refused and offered to IMPORT.
  async function readOpen(f) {
    opening = true; redrawShow();
    const r = await Q.call('POST', '/api/show/open/read', f.loc != null ? { loc: f.loc, file: f.file } : f.file != null ? { file: f.file } : { name: f.name, data: f.data });
    opening = false;
    Q.actionResult('READ SHOW FILE', r);
    if (!r.ok) {
      redrawShow();
      if (r.use === 'import' && r.format && f.data && await Q.confirm(`${r.message}.`, 'IMPORT…')) { impKind = 'import'; impNew = false; impFile = f; impNames = {}; return readImport(); }
      if (!(r.use === 'import' && r.format)) Q.toast(r.message || 'CAN\'T READ THAT FILE', true);
      return redrawShow();
    }
    const S = r.show, C = r.current;
    const what = `${U(S.name || r.name)} · ${S.spaces} SP · ${S.fixtures} FIX · ${S.looks} LK${S.showKind ? ` · ${kindLabel(S.showKind)}` : ''}`;
    const warn = r.warningCount ? ` ${r.warningCount} WARNING${r.warningCount > 1 ? 'S' : ''}: ${String(r.warnings[0]).toUpperCase()}.` : '';
    if (!await Q.confirm(`OPEN ${what}\nREPLACES ${U(C.name || 'UNTITLED')} (${C.fixtures} FIX · ${C.looks} LK). CURRENT SHOW COPIED TO HISTORY.${warn}`, 'OPEN', true)) {
      Q.feedback('OPEN SHOW · CANCELLED'); return redrawShow();
    }
    opening = true; redrawShow();
    const t = await Q.call('POST', '/api/show/open', { id: r.id });
    opening = false;
    Q.actionResult('OPEN SHOW', t);
    if (!t.ok) { Q.toast(t.message, true); return redrawShow(); }
    if (Q.state) Q.state.saved = { ...(Q.state.saved || {}), at: t.at, ok: true, message: null, rev: t.rev, pending: t.pending, savedAs: t.savedAs, savedAt: t.savedAt };
    Q.toast(t.message); Q.doc = null;
    Q.render(true);
  }
  async function reReview() {
    const r = await Q.call('POST', '/api/import/review', { id: imp.id, mode: impMode, sections: [...impSections] });
    if (!r.ok) { Q.actionResult('REVIEW IMPORT', r); Q.toast(r.message, true); imp = null; return redrawShow(); }
    imp.review = r.review; redrawShow();
  }
  const fmtSize = n => (n > 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`);
  // Show kinds / format metadata for SETUP > SHOW and the wizard (keep in sync with src/look/demos.js SHOW_KINDS).
  const SHOW_KINDS = [
    { id: 'tv-studio', label: 'TV STUDIO', blurb: 'Broadcast: dayparts, hits, talent looks.', demoId: 'studio',
      spaces: [{ name: 'Studio 1', from: 1, to: 3 }, { name: 'Flash 1', from: 8, to: 8 }] },
    { id: 'film', label: 'FILM SET', blurb: 'One stage: day / golden hour / night + FX.', demoId: 'film',
      spaces: [{ name: 'Stage', from: 1, to: 1 }] },
    { id: 'remote', label: 'SMALL REMOTE', blurb: 'Kit show on one universe.', demoId: 'remote',
      spaces: [{ name: 'Remote', from: 1, to: 1 }] },
    { id: 'corporate', label: 'CORPORATE', blurb: 'Lobby / boardroom install.', demoId: 'corporate',
      spaces: [{ name: 'Floor', from: 1, to: 1 }] },
    { id: 'other', label: 'OTHER', blurb: 'Custom show format; patch and presets after CREATE.', demoId: null,
      spaces: [{ name: 'Space 1', from: 1, to: 1 }] },
  ];
  const kindLabel = id => SHOW_KINDS.find(k => k.id === id)?.label || (id ? U(id) : 'NOT SET');
  const kindBlurb = id => SHOW_KINDS.find(k => k.id === id)?.blurb || '';
  const locText = loc => {
    if (!loc) return '';
    if (typeof loc === 'string') return loc;
    return [loc.venue, loc.site].filter(Boolean).join(' · ') || loc.version || loc.note || '';
  };
  const sectCount = (o) => Object.keys(o || {}).filter(k => !k.startsWith('_')).length;
  const presetReady = P => !!(P && ((P.values && Object.keys(P.values).length) || (P.profiles && Object.keys(P.profiles).length)));
  const saveShowField = async (key, value) => {
    const r = await Q.send({ op: 'config', section: 'show', key, value });
    if (r.ok) { Q.doc = null; if (!Q.unsaved().length) redrawShow(); }
    return r;
  };
  // Creation wizard draft (guided new show). Defaults follow the selected kind.
  const kindDefaults = id => {
    const K = SHOW_KINDS.find(k => k.id === id) || SHOW_KINDS[SHOW_KINDS.length - 1];
    return {
      kind: K.id,
      start: K.demoId ? 'demo' : 'empty',
      demoId: K.demoId || null,
      name: '',
      venue: '',
      site: '',
      uniMode: (K.spaces || []).length > 1 || (K.spaces?.[0] && K.spaces[0].to > K.spaces[0].from) ? 'multi' : 'single',
      spaces: (K.spaces || [{ name: 'Space 1', from: 1, to: 1 }]).map(s => ({ ...s })),
    };
  };
  let showView = 'main'; // main | wizard (own page)
  let wizardOpen = false, wizardStep = 0, wiz = kindDefaults('tv-studio'), wizDemos = null, wizBusy = false, wizErr = null;
  const WIZ_STEPS = [
    { id: 'kind', label: 'SHOW TYPE' },
    { id: 'start', label: 'START' },
    { id: 'identity', label: 'NAME / PLACE' },
    { id: 'universes', label: 'UNIVERSES' },
    { id: 'presets', label: 'PRESETS' },
    { id: 'create', label: 'CREATE' },
  ];
  const loadWizDemos = async () => {
    if (wizDemos) return wizDemos;
    const r = await Q.call('GET', '/api/demos');
    wizDemos = r.ok ? (r.items || []) : [];
    return wizDemos;
  };
  const demosForKind = (items, kind) => {
    const exact = items.filter(x => x.showKind === kind);
    if (exact.length) return exact;
    const K = SHOW_KINDS.find(k => k.id === kind);
    return K?.demoId ? items.filter(x => x.id === K.demoId || x.id.startsWith(K.demoId)) : items;
  };
  const uniLabel = (from, to) => (Number(from) === Number(to) ? String(from) : `${from}–${to}`);
  // AC (Dec 11): each space row may be one universe or a FROM–TO range (e.g. Studio 1 → 1–3). Confusion was labeling
  // only (“multi-universe” vs multi-location), not validation — see docs/design/2026-12-11-show-wizard-universes.md.
  // SINGLE = one location row (one universe); MULTI = multiple rows, each row may still use a range.
  const applyUniMode = mode => {
    wiz.uniMode = mode;
    if (mode === 'single') {
      const first = wiz.spaces[0] || { name: 'Space 1', from: 1, to: 1 };
      wiz.spaces = [{ name: first.name || 'Space 1', from: Number(first.from) || 1, to: Number(first.from) || 1 }];
    } else if (wiz.spaces.length < 2) {
      const base = Number(wiz.spaces[0]?.from) || 1;
      const name0 = wiz.spaces[0]?.name || 'Studio A';
      wiz.spaces = [
        { name: name0, from: base, to: base + 3 },
        { name: 'Studio B', from: base + 4, to: base + 7 },
        { name: 'Flash 1', from: base + 8, to: base + 8 },
      ];
    }
  };
  const syncWizFields = () => {
    const g = id => document.getElementById(id);
    if (g('wizname')) wiz.name = g('wizname').value;
    if (g('wizvenue')) wiz.venue = g('wizvenue').value;
    if (g('wizsite')) wiz.site = g('wizsite').value;
    if (wiz.start === 'empty') {
      const rows = [...document.querySelectorAll('[data-wiz-space]')];
      if (rows.length) {
        wiz.spaces = rows.map(row => ({
          name: row.querySelector('[data-k=name]')?.value || '',
          from: Number(row.querySelector('[data-k=from]')?.value) || 1,
          to: Number(row.querySelector('[data-k=to]')?.value) || Number(row.querySelector('[data-k=from]')?.value) || 1,
        }));
        if (wiz.uniMode === 'single' && wiz.spaces[0]) wiz.spaces[0].to = wiz.spaces[0].from;
      } else if (!wiz.spaces?.length) {
        wiz.spaces = kindDefaults(wiz.kind).spaces;
      }
    }
  };
  const wizardCreateCheck = () => {
    syncWizFields();
    if (!String(wiz.name || '').trim()) return 'NAME THE SHOW (STEP: NAME / PLACE)';
    if (wiz.start === 'empty') {
      if (!wiz.spaces.length) return 'ADD AT LEAST ONE SPACE';
      const bad = wiz.spaces.find(s => !String(s.name || '').trim());
      if (bad) return 'EVERY SPACE NEEDS A NAME (STEP: UNIVERSES)';
    }
    if (wiz.start === 'demo' && !wiz.demoId) return 'PICK A DEMO TEMPLATE';
    if (!(Q.show?.firstStart || Q.setupOk)) return 'SETUP LOCKED — UNLOCK SETUP (TOP RIGHT) TO CREATE A NEW SHOW';
    return null;
  };
  const createFromWizard = async () => {
    const block = wizardCreateCheck();
    if (block) {
      wizErr = block;
      Q.toast(block, true);
      Q.feedback(block);
      redrawShow();
      return;
    }
    wizErr = null;
    wizBusy = true;
    redrawShow();
    const body = {
      name: wiz.name.trim(),
      showKind: wiz.kind,
      venue: wiz.venue.trim(),
      site: wiz.site.trim(),
      fromDemo: wiz.start === 'demo' ? wiz.demoId : null,
      spaces: wiz.start === 'empty' ? wiz.spaces : undefined,
    };
    try {
      const r = await Q.call('POST', '/api/show/wizard', body);
      if (!r.ok) {
        wizErr = r.message || 'WIZARD FAILED';
        Q.toast(wizErr, true);
        Q.feedback(wizErr);
        return;
      }
      await Q.refreshLook?.();
      Q.feedback(r.message || 'SHOW CREATED');
      Q.toast(r.message || 'SHOW CREATED');
      wizardOpen = false;
      showView = 'main';
      wizardStep = 0;
      wizErr = null;
      Q.render(true);
      redrawShow();
    } catch (e) {
      wizErr = String(e.message || e);
      Q.toast(wizErr, true);
      Q.feedback(wizErr);
    } finally {
      wizBusy = false;
      redrawShow();
    }
  };
  const fmtSavedAt = at => new Date(at).toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', second: '2-digit' });
  const redrawShow = page('show', async root => {
    const doc = await Q.loadDoc();
    const hist = await Q.call('GET', '/api/show/history');
    const sv = await Q.call('GET', '/api/show/saved');
    // ROOM EDITOR (AC, Dec 14): the room builder, only when the viewer add-on has it (never -core).
    const roomOn = Q.roomEditorOn(await Q.call('GET', '/api/viewer').catch(() => null));
    const spaces = Object.entries(doc.spaces || {}).filter(([id]) => !id.startsWith('_'));
    const presets = Object.entries(doc.presets || {}).filter(([id]) => !id.startsWith('_'));
    const homeIds = new Set([doc.homePalette, ...spaces.map(([, S]) => S.homePalette)].filter(Boolean));
    await loadWizDemos();
    // ---- IMPORT ----
    // One file, or an Eos CSV export (.csv) with the same show's ASCII export (.asc) picked together.
    const ACCEPT = { eos: '.csv,.asc,.txt', import: '.json,.asc,.txt,.csv,.tsv,.gdtf,.mvr,.xml,.gma' };
    const choose = kind => { impKind = kind; impNew = kind === 'eos'; chooser.accept = ACCEPT[kind]; chooser.click(); };
    // OPEN SHOW: one QLX show file.
    const openChooser = h('input', { type: 'file', accept: '.json', style: { display: 'none' }, onchange: async e => {
      const f = e.target.files?.[0]; e.target.value = ''; if (!f) return;
      if (f.size > 55e6) return Q.toast('FILE TOO BIG (55 MB MAX)', true);
      readOpen({ name: f.name, size: f.size, data: await readFile(f) });
    } });
    const chooser = h('input', { type: 'file', multiple: true, accept: ACCEPT.import, style: { display: 'none' }, onchange: async e => {
      const fs = [...(e.target.files || [])]; if (!fs.length) return;
      const size = fs.reduce((a, f) => a + f.size, 0);
      if (size > 55e6) return Q.toast('FILE TOO BIG (55 MB MAX)', true);
      if (fs.length > 2) return Q.toast('ONE FILE, OR AN EOS .CSV WITH ITS .ASC', true);
      const f = fs[0];
      impFile = fs.length > 1
        ? { name: fs.map(x => x.name).join(' + '), size, files: await Promise.all(fs.map(async x => ({ name: x.name, data: await readFile(x) }))) }
        : { name: f.name, size: f.size, data: await readFile(f) };
      impNames = {}; e.target.value = '';
      readImport();
    } });
    // OPEN SHOW: the shows folder (station, or the network store's copy), a location, or a file from this computer.
    const pickOpenShow = async () => {
      if (opening) return;
      const lib = await Q.call('GET', '/api/show/library');
      const items = lib.items || [];
      const where = lib.remote ? `SHOWS FOLDER · ${U(lib.remote.label)}` : 'SHOWS FOLDER · STATION';
      const d = h('dialog', { class: 'show-open', 'aria-label': 'Open show' },
        h('div', { class: 'hd' }, 'OPEN SHOW'),
        h('div', { class: 'k', title: lib.dir || '' }, where),
        h('div', { class: 'histlist' }, h('table', { class: 't' }, items.length ? items.map(x => h('tr', { class: x.name === lib.savedAs ? 'named' : '' },
          h('td', { class: 'rowname' }, U(x.name)),
          h('td', { class: 'dim m' }, new Date(x.at).toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })),
          h('td', { class: 'dim m' }, fmtSize(x.size)),
          h('td', {}, h('button', { onclick: () => { d.close(); readOpen({ file: x.name, name: x.file, size: x.size }); } }, 'OPEN…'))))
          : [h('tr', {}, h('td', { class: 'dim m' }, 'NO SHOWS SAVED HERE YET. SAVE AS… ADDS ONE.'))])),
        // Locations (public/look/locations.js): folders, S3, Google Drive, OneDrive, Dropbox.
        Q.locations ? Q.locations.openSection(f => { d.close(); readOpen(f); }, () => d.close()) : null,
        h('menu', {},
          Q.locations ? h('button', { type: 'button', title: 'Folder, S3, Google Drive, OneDrive, Dropbox (Setup PIN)', onclick: async () => { d.close(); if (await Q.locations.add()) pickOpenShow(); } }, 'ADD LOCATION…') : null,
          h('button', { type: 'button', title: 'A QLX show file (.qlx.json) from this computer', onclick: () => { d.close(); openChooser.click(); } }, 'FROM THIS COMPUTER…'),
          h('button', { type: 'button', title: 'Built-in demo shows (starter patch, presets, looks)', onclick: () => { d.close(); Q.demos(); } }, 'DEMO SHOWS…'),
          h('button', { type: 'button', onclick: () => d.close() }, 'CANCEL')));
      d.onclose = () => d.remove();
      document.body.append(d); d.showModal();
    };
    const pickEos = () => choose('eos');
    const pickImport = () => choose('import');
    // Import review: its own page while a file is staged (IMPORT… picks the file).
    const panel = h('div', { class: 'panel showimp active' },
      h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'IMPORT REVIEW'),
        impFile ? h('span', { class: 'count' }, `${impFile.name} · ${fmtSize(impFile.size)}${imp?.label ? ` · ${U(imp.label)}` : ''}`) : null));
    if (imp) {
      const R = imp.review || {};
      panel.append(h('div', { class: 'impreport' }, imp.report.map(l => h('div', {}, l))));
      const opts = imp.options || {};
      if (opts.space != null) {
        const isNew = !spaces.some(([id]) => id === opts.space);
        const spSel = h('select', {}, spaces.map(([id, S]) => h('option', { value: id, selected: id === opts.space }, `${String(S.name || id).toUpperCase()} (${id})`)),
          isNew ? h('option', { value: opts.space, selected: true }, `NEW SPACE: ${String(impNames.space || opts.space).toUpperCase()}`) : null,
          h('option', { value: '__new' }, 'NEW SPACE…'));
        // Lists that are one person each (LABS > TALENT FROM EOS), name-only or empty are hidden until SHOW; ticked ones still count.
        const hideKind = l => ['talent', 'name only', 'empty'].includes(l.kind);
        const nHidden = (opts.lists || []).filter(l => hideKind(l) && !(opts.picked || []).includes(l.id)).length;
        const rows = (opts.lists || []).map(l => h('label', { class: 'chk', hidden: hideKind(l) && !(opts.picked || []).includes(l.id) },
          h('input', { type: 'checkbox', class: 'pick', value: l.id, checked: (opts.picked || []).includes(l.id) }), ` LIST ${l.id} ${String(l.label || '').toUpperCase()} · ${l.labelled} LABELLED CUE${l.labelled === 1 ? '' : 'S'}${hideKind(l) ? ` · ${U(l.kind)}` : ''}`));
        const showHidden = nHidden ? h('button', { type: 'button', class: 'mini', title: 'Per-person, name-only and empty cue lists', onclick: e => {
          const open = e.currentTarget.dataset.open !== '1';
          e.currentTarget.dataset.open = open ? '1' : '0';
          e.currentTarget.textContent = open ? 'HIDE PERSON AND EMPTY LISTS' : `SHOW ${nHidden} PERSON AND EMPTY LISTS`;
          rows.forEach((r, i) => { if (hideKind(opts.lists[i]) && !r.querySelector('input').checked) r.hidden = !open; });
        } }, `SHOW ${nHidden} PERSON AND EMPTY LISTS`) : null;
        const lists = opts.lists ? h('div', { class: 'implists' }, ...rows, showHidden) : null;
        const picked = () => (lists ? [...lists.querySelectorAll('input:checked')].map(x => x.value) : undefined);
        // Eos CSV export: suggested looks (macros that recall palettes, labelled presets), ticked ones become looks.
        const looks = opts.looks ? h('div', { class: 'implists' }, opts.looks.map(L => h('label', { class: 'chk' },
          h('input', { type: 'checkbox', class: 'pick', value: L.id, checked: (opts.picked || []).includes(L.id) }),
          ` ${String(L.name || L.id).toUpperCase()} · ${String(L.from || '').toUpperCase()} · ${(L.palettes || []).join(' ')}${L.group != null ? ` · GROUP ${L.group}` : ''}`))) : null;
        const mGroups = opts.looks && (opts.macroGroupList || []).length ? h('input', { type: 'checkbox', checked: !!opts.macroGroups }) : null;
        const again = sp => ({ space: sp, spaceName: impNames.space || undefined, lists: picked(),
          ...(looks ? { looks: [...looks.querySelectorAll('input:checked')].map(x => x.value), macroGroups: !!mGroups?.checked } : {}) });
        // A new space is named by the person (not every install calls it STUDIO).
        spSel.addEventListener('change', async () => {
          if (spSel.value !== '__new') return;
          const name = await Q.prompt('Space name:', '');
          if (!name) { spSel.value = opts.space; return; }
          impNames.space = name;
          readImport(again(name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'space'));
        });
        panel.append(h('div', { class: 'impopts' },
          h('div', { class: 'row' }, h('span', { class: 'k' }, 'INTO SPACE'), spSel,
            h('button', { onclick: () => readImport(again(spSel.value === '__new' ? opts.space : spSel.value)) }, 'READ AGAIN')),
          lists ? h('div', {}, h('span', { class: 'k' }, 'SEQUENCES / CUE LISTS AS LOOKS (LABELLED CUES ONLY)'), lists) : null,
          looks ? h('div', {}, h('span', { class: 'k' }, 'LOOKS (TICK, THEN READ AGAIN)'), looks) : null,
          mGroups ? h('label', { class: 'chk' }, mGroups, ` MACRO LOOKS KEEP THE MACRO'S GROUP (${opts.macroGroupList.map(String).join(', ').toUpperCase()}); OFF: EVERY CHANNEL IN THE PALETTES`) : null));
      }
      // Viewer room from the same Eos ASCII (Augment3d positions): saved as the show's viewer pack on APPLY.
      if (imp.room) {
        panel.append(h('div', { class: 'impopts' }, imp.room.placed
          ? h('label', { class: 'chk' }, h('input', { type: 'checkbox', checked: impRoom, onchange: e => { impRoom = e.target.checked; } }),
            ` VIEWER ROOM: ${imp.room.placed} FIXTURE${imp.room.placed === 1 ? '' : 'S'} PLACED FROM AUGMENT3D${imp.room.replaces === 'room' ? ' · REPLACES THE CURRENT ROOM (OLD FILES KEPT IN .PREV)' : imp.room.replaces === 'pack' ? ' · SHOWN IN PLACE OF THE CURRENT VIEWER PACK (KEPT)' : ''}`)
          : h('div', { class: 'dim m' }, 'VIEWER ROOM: NO AUGMENT3D POSITIONS IN THE .ASC'),
          imp.room.notes.length ? h('div', { class: 'dim m' }, imp.room.notes.slice(0, 3).join(' · ')) : null));
      }
      panel.append(h('div', { class: 'row impmode' }, h('span', { class: 'k' }, 'HOW'),
        h('div', { class: 'seg' }, Object.entries(MODES).filter(([m]) => (m !== 'replace' || imp.whole) && (m !== 'new' || (!imp.whole && (imp.spaces || []).length)) && (m !== 'sync' || (imp.spaces || []).length)).map(([m, [l, t]]) =>
          h('button', { class: impMode === m ? 'sel' : '', title: t, onclick: () => {
            if (impMode === m) return;
            impMode = m; Q.feedback(`IMPORT MODE · ${l}`); reReview();
          } }, l))),
        h('span', { class: 'dim m' }, MODES[impMode][1])));
      if (impMode === 'new') {
        if (impNames.show == null) impNames.show = imp.title || impFile.name.replace(/\.[^.]+$/, '');
        const nm = (key, ph) => h('input', { class: 'm', value: impNames[key] || '', placeholder: ph, oninput: e => { impNames[key] = e.target.value; goBtn?.toggleAttribute('disabled', !canApply()); } });
        panel.append(h('div', { class: 'impnames' },
          h('div', { class: 'row' }, h('span', { class: 'k' }, 'SHOW NAME'), nm('show', 'show name')),
          h('div', { class: 'row' }, h('span', { class: 'k' }, 'SPACE NAME'), nm('space', 'space name'),
            h('span', { class: 'dim m' }, 'REQUIRED'))));
      }
      const secs = Object.keys(SECT_LABEL).filter(s => imp.sections.includes(s) || R.sections?.[s]?.counts.removed);
      const pickable = secs.filter(s => imp.sections.includes(s));
      const ids = (list, n) => (n ? h('details', {}, h('summary', {}, String(n)), h('div', { class: 'ids m' }, list.join(', ') + (n > list.length ? ` … +${n - list.length}` : ''))) : h('span', { class: 'dim' }, '·'));
      if (!whole(impMode)) panel.append(h('div', { class: 'row impicks' },
        h('button', { onclick: () => { for (const s of pickable) impSections.add(s); Q.feedback(`IMPORT SECTIONS · ${impSections.size} CHECKED`); reReview(); } }, 'CHECK ALL'),
        h('button', { onclick: () => { for (const s of pickable) impSections.delete(s); Q.feedback(`IMPORT SECTIONS · ${impSections.size} CHECKED`); reReview(); } }, 'UNCHECK ALL'),
        h('span', { class: 'dim m' }, 'UNCHECKED SECTIONS STAY AS THEY ARE. CLEAR THEM, THEN CHECK THE ONES TO MERGE.')));
      panel.append(h('table', { class: 't imptab' },
        h('tr', {}, h('th', {}, ''), h('th', {}, 'SECTION'), h('th', {}, 'NEW'), h('th', {}, 'CHANGED'), h('th', {}, 'REMOVED'), h('th', {}, 'SAME')),
        secs.map(s => { const c = R.sections?.[s]?.counts || { added: 0, changed: 0, removed: 0, same: 0 }, L = R.sections?.[s] || {};
          return h('tr', { class: !whole(impMode) && !impSections.has(s) ? 'off' : '' },
            h('td', {}, whole(impMode) ? '' : h('input', { type: 'checkbox', class: 'pick', checked: impSections.has(s), disabled: !imp.sections.includes(s), onchange: e => {
              e.target.checked ? impSections.add(s) : impSections.delete(s);
              Q.feedback(`IMPORT SECTION · ${SECT_LABEL[s]} ${e.target.checked ? 'INCLUDED' : 'EXCLUDED'}`); reReview();
            } })),
            h('td', { class: 'rowname' }, SECT_LABEL[s]), h('td', { class: 'add' }, ids(L.added || [], c.added)), h('td', { class: 'chg' }, ids(L.changed || [], c.changed)),
            h('td', { class: 'del' }, ids(L.removed || [], c.removed)), h('td', { class: 'dim' }, String(c.same))); })));
      if (R.movedCount) panel.append(h('div', { class: 'impwarn' }, `${R.movedCount} FIXTURE${R.movedCount > 1 ? 'S' : ''} MOVE FROM ANOTHER SPACE (SAME CHANNEL NUMBER): `, h('span', { class: 'm' }, R.moved.slice(0, 12).join(', ') + (R.movedCount > 12 ? ' …' : ''))));
      if (R.errorCount) panel.append(h('div', { class: 'imperr' }, h('b', {}, `THE SHOW WOULDN'T LOAD (${R.errorCount}): NOTHING CAN BE APPLIED`), R.errors.map(e => h('div', { class: 'm' }, e))));
      else if (R.warningCount) panel.append(h('div', { class: 'dim m' }, `${R.warningCount} WARNING${R.warningCount > 1 ? 'S' : ''} (THE SHOW LOADS): ${R.warnings.slice(0, 3).join(' · ')}`));
      const nothing = !Object.values(R.sections || {}).some(x => x.counts.added || x.counts.changed || x.counts.removed);
      const canApply = () => !R.errorCount && !nothing && (whole(impMode) || impSections.size) && (impMode !== 'new' || String(impNames.space || '').trim());
      const goBtn = h('button', { class: 'on', disabled: !canApply(), onclick: () => applyStagedImport({ confirm: true }) }, whole(impMode) ? 'OPEN THIS SHOW' : 'APPLY');
      panel.append(h('div', { class: 'row impgo actbar' }, goBtn,
        h('button', { onclick: () => { imp = null; impFile = null; impNames = {}; impNew = false; impKind = 'import'; Q.feedback('IMPORT REVIEW · DISCARDED'); redrawShow(); } }, 'CANCEL'),
        h('span', { class: 'dim m' }, nothing ? 'NOTHING WOULD CHANGE' : R.errorCount ? 'ERRORS ABOVE' : impMode === 'new' && !String(impNames.space || '').trim() ? 'SPACE NAME REQUIRED' : '')));
    }

    // ---- LOCATION: venue/site + spaces as stage locations ----
    const L0 = doc.location && typeof doc.location === 'object'
      ? { venue: doc.location.venue || '', site: doc.location.site || '', version: doc.location.version || doc.location.note || '' }
      : { venue: typeof doc.location === 'string' ? doc.location : '', site: '', version: '' };
    const venueInp = inp(L0.venue || '', { placeholder: 'VENUE / BUILDING' });
    const siteInp = inp(L0.site || '', { placeholder: 'SITE / CITY' });
    const noteInp = inp(L0.version || '', { placeholder: 'VERSION (OPTIONAL)' });
    const locBar = h('div', { class: 'full row actbar' }, h('button', { class: 'on', onclick: () => locGuard.save() }, 'SAVE LOCATION'));
    // Location of the live show: edited on the SHOW WIZARD page (THIS SHOW), shown read-only here.
    const locForm = h('div', { class: 'form' }, field('VENUE', venueInp), field('SITE', siteInp), field('VERSION', noteInp), locBar);
    const locGuard = Q.watchForm({ id: 'show:location', label: 'SHOW LOCATION', scope: locForm, bar: locBar,
      save: () => saveShowField('location', { venue: venueInp.value, site: siteInp.value, version: noteInp.value }) });
    const spacesTable = h('table', { class: 't ov-spaces' },
      h('tr', {}, h('th', {}, 'SPACE'), h('th', {}, 'UNIVERSES'), h('th', {}, 'FIX')),
      spaces.length ? spaces.map(([id, S]) => {
        const unis = Array.isArray(S.universes) ? S.universes : Object.keys(S.universes || {});
        const nFix = Object.values(doc.fixtures || {}).filter(f => f.space === id).length;
        return h('tr', {}, h('td', { class: 'rowname', title: id }, U(S.name || id)), h('td', { class: 'm' }, unis.join(', ') || '—'), h('td', { class: 'm' }, String(nFix)));
      }) : [h('tr', {}, h('td', { class: 'dim m', colspan: 3 }, 'NO SPACES'))]);

    // ---- REBUILT PRESETS: palette inventory at show level ----
    const byKind = { home: [], color: [], intensity: [], all: [] };
    for (const [id, P] of presets) {
      if (homeIds.has(id) || /^home/i.test(id) || /^home\b/i.test(P.name || '')) byKind.home.push([id, P]);
      else byKind[P.palette || 'all'].push([id, P]);
    }
    const readyN = presets.filter(([, P]) => presetReady(P)).length;
    const tallyCell = (n, label) => h('div', { class: 'tcell' }, h('b', {}, String(n)), h('span', {}, label));
    const counts = h('div', { class: 'ov-counts' },
      h('div', { class: 'showpreset-tally' },
        tallyCell(sectCount(doc.fixtures), 'FIXTURES'),
        tallyCell(presets.length ? `${readyN}/${presets.length}` : 0, 'PRESETS REBUILT'),
        tallyCell(sectCount(doc.groups), 'GROUPS'),
        tallyCell(sectCount(doc.looks), 'LOOKS'),
        tallyCell(sectCount(doc.overlays), 'OVERLAYS'),
        tallyCell(sectCount(doc.effects), 'FX')),
      h('div', { class: 'showpreset-kinds' },
        [['home', 'HOME'], ['color', 'CP'], ['intensity', 'IP'], ['all', 'PR']].map(([k, l]) =>
          h('span', { class: 'chip' + (byKind[k].length ? '' : ' dim') }, `${l} ${byKind[k].length}`)),
        doc.homePalette ? h('span', { class: 'dim m' }, `HOME PALETTE ${U(doc.presets?.[doc.homePalette]?.name || doc.homePalette)}`) : null));

    // ---- SHOW WIZARD: guided new-show creation ----
    wizardStep = Math.max(0, Math.min(wizardStep, WIZ_STEPS.length - 1));
    const W = WIZ_STEPS[wizardStep];
    const kindDemos = demosForKind(wizDemos || [], wiz.kind);
    const pickedDemo = (wizDemos || []).find(x => x.id === wiz.demoId) || kindDemos[0] || null;
    if (wiz.start === 'demo' && pickedDemo && wiz.demoId !== pickedDemo.id) wiz.demoId = pickedDemo.id;
    const setKind = id => {
      const keepName = wiz.name, keepVenue = wiz.venue, keepSite = wiz.site;
      wiz = kindDefaults(id);
      wiz.name = keepName; wiz.venue = keepVenue; wiz.site = keepSite;
      if (wiz.start === 'demo' && wiz.demoId) {
        const match = demosForKind(wizDemos || [], id).find(x => x.id === wiz.demoId) || demosForKind(wizDemos || [], id)[0];
        wiz.demoId = match?.id || wiz.demoId;
      }
      redrawShow();
    };
    const canNext = () => {
      syncWizFields();
      if (W.id === 'kind') return !!wiz.kind;
      if (W.id === 'start') return wiz.start === 'empty' || !!wiz.demoId;
      if (W.id === 'identity') return !!String(wiz.name || '').trim();
      if (W.id === 'universes') return wiz.start === 'demo' || wiz.spaces.every(s => s.name && s.from >= 1);
      return true;
    };
    const refreshWizNext = () => {
      syncWizFields();
      const btn = document.getElementById('wiznext');
      if (btn) btn.disabled = !canNext();
    };
    const wizInp = (value, attrs = {}) => inp(value, { oninput: refreshWizNext, ...attrs });
    const createBlock = W.id === 'create' ? wizardCreateCheck() : null;
    const canCreate = W.id === 'create' && !wizBusy;
    const wizardBody = () => {
      if (W.id === 'kind') {
        return h('div', { class: 'wizbody' },
          h('p', { class: 'dim m' }, 'SHOW TYPE: SETS THE WIZARD DEFAULTS (DEMO TEMPLATE, SPACES, UNIVERSES).'),
          h('div', { class: 'showkinds' }, SHOW_KINDS.map(k => h('button', {
            class: 'chip' + (wiz.kind === k.id ? ' sel' : ''), title: k.blurb, onclick: () => setKind(k.id),
          }, k.label))),
          h('p', { class: 'dim m' }, kindBlurb(wiz.kind)));
      }
      if (W.id === 'start') {
        return h('div', { class: 'wizbody' },
          h('p', { class: 'dim m' }, 'DEMO TEMPLATE (PATCH, PRESETS, LOOKS) OR EMPTY.'),
          h('div', { class: 'seg' },
            h('button', { class: wiz.start === 'demo' ? 'sel' : '', disabled: !kindDemos.length, onclick: () => { wiz.start = 'demo'; wiz.demoId = kindDemos[0]?.id || wiz.demoId; redrawShow(); } }, 'DEMO TEMPLATE'),
            h('button', { class: wiz.start === 'empty' ? 'sel' : '', onclick: () => { wiz.start = 'empty'; redrawShow(); } }, 'EMPTY SKELETON')),
          wiz.start === 'demo' ? h('div', { class: 'wizdemos' }, kindDemos.length ? kindDemos.map(x => h('button', {
            class: 'wizdemo' + (wiz.demoId === x.id ? ' sel' : ''),
            onclick: () => { wiz.demoId = x.id; redrawShow(); },
          }, h('b', {}, U(x.name)), h('span', { class: 'dim m' }, `${x.spaces} SP · ${x.fixtures} FIX · ${x.presets} PRE · ${x.looks} LK`),
            h('span', { class: 'dim m' }, x.description || ''))) : h('div', { class: 'dim m' }, 'NO DEMO FOR THIS SHOW TYPE: USE EMPTY SKELETON.'))
            : h('p', { class: 'dim m' }, 'EMPTY: NAME, LOCATION, UNIVERSES ONLY.'));
      }
      if (W.id === 'identity') {
        return h('div', { class: 'wizbody' },
          h('p', { class: 'dim m' }, 'Show name, venue, site.'),
          h('div', { class: 'form' },
            field('SHOW NAME', wizInp(wiz.name, { id: 'wizname', placeholder: 'KGO · STUDIO 1' })),
            field('VENUE', wizInp(wiz.venue, { id: 'wizvenue', placeholder: 'BUILDING / PLANT' })),
            field('SITE', wizInp(wiz.site, { id: 'wizsite', placeholder: 'CITY / SITE' }))));
      }
      if (W.id === 'universes') {
        // Universe allocation UI — ranges per space are valid; terminology notes in 2026-12-11-show-wizard-universes.md.
        if (wiz.start === 'demo') {
          const rows = pickedDemo?.spaceList || [];
          return h('div', { class: 'wizbody' },
            h('p', { class: 'dim m' }, 'DEMO KEEPS ITS SPACE-UNIVERSE MAP.'),
            h('table', { class: 't' },
              h('tr', {}, h('th', {}, 'SPACE / LOCATION'), h('th', {}, 'UNIVERSES')),
              rows.length ? rows.map(s => h('tr', {}, h('td', { class: 'rowname' }, U(s.name)), h('td', { class: 'm' }, (s.universes || []).join(', ') || '—')))
                : [h('tr', {}, h('td', { class: 'dim m', colspan: 2 },
                  pickedDemo ? 'NO SPACES IN THIS DEMO FILE' : (wizDemos?.length ? 'PICK A DEMO TEMPLATE ON THE START STEP' : 'COULD NOT LOAD DEMOS')))]));
        }
        return h('div', { class: 'wizbody' },
          h('p', { class: 'dim m' }, 'One universe per space.'),
          h('div', { class: 'seg' },
            h('button', { class: wiz.uniMode === 'single' ? 'sel' : '', title: 'One location, one universe (USB / Enttec-style)', onclick: () => { syncWizFields(); applyUniMode('single'); redrawShow(); } }, 'SINGLE UNIVERSE'),
            h('button', { class: wiz.uniMode === 'multi' ? 'sel' : '', title: 'Studios and remotes each get a universe or range', onclick: () => { syncWizFields(); applyUniMode('multi'); redrawShow(); } }, 'MULTI-LOCATION')),
          wiz.uniMode === 'single'
            ? h('div', { class: 'wizunis wizunis-single' },
              h('div', { class: 'wizuni-hd' }, h('span', {}, 'LOCATION'), h('span', {}, 'UNIVERSE')),
              (wiz.spaces[0] ? [wiz.spaces[0]] : [{ name: 'Space 1', from: 1, to: 1 }]).map((s, i) => h('div', { class: 'wizuni-row', 'data-wiz-space': String(i) },
                wizInp(s.name, { 'data-k': 'name', placeholder: 'STUDIO / KIT' }),
                wizInp(s.from, { 'data-k': 'from', type: 'number', min: 1, max: 63999, title: 'DMX universe number', placeholder: '8' }))))
            : h('div', { class: 'wizunis' },
              h('div', { class: 'wizuni-hd' }, h('span', {}, 'LOCATION'), h('span', {}, 'FROM'), h('span', {}, 'TO'), h('span', {}, '')),
              wiz.spaces.map((s, i) => h('div', { class: 'wizuni-row', 'data-wiz-space': String(i) },
                wizInp(s.name, { 'data-k': 'name', placeholder: 'STUDIO / FLASH' }),
                wizInp(s.from, { 'data-k': 'from', type: 'number', min: 1, max: 63999 }),
                wizInp(s.to, { 'data-k': 'to', type: 'number', min: 1, max: 63999 }),
                h('button', { class: 'mini danger', title: 'Remove', onclick: () => { syncWizFields(); wiz.spaces.splice(i, 1); if (!wiz.spaces.length) wiz.spaces = [{ name: 'Space 1', from: 1, to: 1 }]; redrawShow(); } }, '×')))),
          wiz.uniMode === 'multi' ? h('div', { class: 'row' }, h('button', { onclick: () => {
            syncWizFields();
            const last = wiz.spaces[wiz.spaces.length - 1];
            const next = (Number(last?.to) || Number(last?.from) || 0) + 1;
            wiz.spaces.push({ name: `Space ${wiz.spaces.length + 1}`, from: next, to: next });
            redrawShow();
          } }, '+ LOCATION')) : null,
          h('p', { class: 'dim m' }, wiz.uniMode === 'single'
            ? `ONE LOCATION → UNIVERSE ${wiz.spaces[0]?.from || 1}.`
            : `RANGES: ${wiz.spaces.map(s => `${U(s.name)} ${uniLabel(s.from, s.to)}`).join(' · ')}`));
      }
      if (W.id === 'presets') {
        if (wiz.start === 'demo' && pickedDemo) {
          const list = pickedDemo.presetList || [];
          return h('div', { class: 'wizbody' },
            h('p', { class: 'dim m' }, `Demo “${U(pickedDemo.name)}” brings ${pickedDemo.presets} rebuilt presets (home + CP/IP/PR). They land with the show on CREATE.`),
            h('div', { class: 'showpreset-kinds' },
              h('span', { class: 'chip' }, `${pickedDemo.presets} PRESETS`),
              h('span', { class: 'chip' }, `${pickedDemo.looks} LOOKS`),
              h('span', { class: 'chip' }, `${pickedDemo.fixtures} FIXTURES`)),
            list.length ? h('div', { class: 'wizpreset-list m' }, list.map(p => h('span', { class: 'tag' }, U(p.name))).concat(pickedDemo.presets > list.length ? [h('span', { class: 'dim' }, `+${pickedDemo.presets - list.length}`)] : []))
              : h('div', { class: 'dim m' }, 'PRESET LIST UNAVAILABLE.'));
        }
        return h('div', { class: 'wizbody' },
          h('p', { class: 'dim m' }, 'EMPTY: NO PRESETS. PATCH, THEN RECORD ON PALETTES.'),
          h('button', { onclick: () => { syncWizFields(); wiz.start = 'demo'; wiz.demoId = kindDemos[0]?.id || null; wizardStep = 1; redrawShow(); } }, 'SWITCH TO DEMO TEMPLATE…'));
      }
      // create
      const spaceSummary = wiz.start === 'demo'
        ? (pickedDemo?.spaceList || []).map(s => `${U(s.name)} ${ (s.universes || []).join(',') }`).join(' · ')
        : wiz.spaces.map(s => `${U(s.name)} ${uniLabel(s.from, s.to)}`).join(' · ');
      return h('div', { class: 'wizbody' },
        h('p', { class: 'dim m' }, 'CREATE REPLACES THE SHOW (OLD ONE TO HISTORY).'),
        !(Q.show?.firstStart || Q.setupOk) ? h('p', { class: 'wizwarn m' }, 'SETUP IS LOCKED. UNLOCK FROM THE TOP BAR, THEN CREATE SHOW.') : null,
        wizErr ? h('div', { class: 'wizerr m', role: 'alert' }, wizErr) : null,
        h('div', { class: 'kv wizsum' },
          h('span', {}, 'SHOW TYPE'), h('b', {}, kindLabel(wiz.kind)),
          h('span', {}, 'NAME'), h('b', {}, U(wiz.name || '—')),
          h('span', {}, 'LOCATION'), h('b', {}, U([wiz.venue, wiz.site].filter(Boolean).join(' · ') || '—')),
          h('span', {}, 'START'), h('b', {}, wiz.start === 'demo' ? `DEMO ${U(pickedDemo?.name || wiz.demoId || '')}` : 'EMPTY SKELETON'),
          h('span', {}, 'UNIVERSES'), h('b', {}, spaceSummary || '—'),
          h('span', {}, 'PRESETS'), h('b', {}, wiz.start === 'demo' ? `${pickedDemo?.presets || 0} FROM DEMO` : 'NONE YET')));
    };
    const openWizardPage = () => Q.leaving(() => { showView = 'wizard'; wizardOpen = true; wizardStep = 0; redrawShow(); });
    const closeWizardPage = () => Q.leaving(() => { showView = 'main'; wizardOpen = false; redrawShow(); });
    const wizard = h('div', { class: 'panel showwizard open' },
      h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'NEW SHOW'),
        h('span', { class: 'count' }, `STEP ${wizardStep + 1}/${WIZ_STEPS.length}`)),
      h('div', { class: 'wizsteps' }, WIZ_STEPS.map((s, i) => h('button', {
        class: 'wizstep' + (wizardOpen && i === wizardStep ? ' sel' : '') + (i < wizardStep ? ' ok' : ''),
        onclick: () => { syncWizFields(); wizardOpen = true; wizardStep = i; redrawShow(); },
      }, `${i < wizardStep ? '●' : '○'} ${s.label}`))),
      wizardOpen ? h('div', { class: 'wizpanel' },
        h('div', { class: 'hd' }, `STEP ${wizardStep + 1}/${WIZ_STEPS.length}: ${W.label}`),
        wizardBody(),
        h('div', { class: 'row actbar' },
          h('button', { disabled: wizardStep === 0 || wizBusy, onclick: () => { syncWizFields(); wizardStep--; redrawShow(); } }, 'BACK'),
          W.id === 'create' ? h('button', { class: 'on', disabled: !canCreate, title: createBlock || (wizBusy ? 'CREATING…' : ''), onclick: () => createFromWizard() }, wizBusy ? 'CREATING…' : 'CREATE SHOW')
            : h('button', { id: 'wiznext', class: 'on', disabled: !canNext(), onclick: () => { if (!canNext()) return Q.toast('FINISH THIS STEP', true); syncWizFields(); wizardStep++; redrawShow(); } }, 'NEXT'),
          h('button', { disabled: wizBusy, onclick: closeWizardPage }, 'CLOSE'))) : null);

    // ---- THIS SHOW / HISTORY ----
    // Each copy: when, AUTOSAVE / SAVE / COPY / VERSION and why, the show it was a copy of, its file name and full path.
    // THIS SHOW: only copies of the live show (the list can hold copies of other shows opened here).
    const histOnly = sessionStorage.getItem('qlx.hist.only') === '1';
    const histAll = hist.items || [];
    const histRows = histOnly ? histAll.filter(x => x.current) : histAll;
    const KIND = { autosave: 'AUTOSAVE', save: 'SAVE', copy: 'COPY', version: 'VERSION' };
    const histWhy = x => {
      const w = String(x.why || '').toUpperCase();
      return x.kind === 'autosave' ? 'BEFORE EDIT' : x.kind === 'save' ? w.replace(/^SAVED( AS)?\s*/, m => (m.trim() === 'SAVED AS' ? 'AS ' : '')) : w;
    };
    const histShow = x => h('td', { class: 'hshow' + (x.current ? '' : ' other') },
      h('div', {}, String(x.show || '—').toUpperCase(), x.current ? null : h('span', { class: 'tag', style: { marginLeft: '6px' } }, 'OTHER SHOW')),
      x.savedAs ? h('div', { class: 'dim m' }, `shows/${x.savedAs}.qlx.json`) : null,
      x.recorded ? null : h('div', { class: 'dim m', title: 'NO RECORD AT COPY TIME: NAME READ FROM THE FILE' }, 'NAME FROM FILE'));
    const filterBtn = (on, label) => h('button', { class: histOnly === on ? 'sel' : '', onclick: () => { sessionStorage.setItem('qlx.hist.only', on ? '1' : '0'); redrawShow(); } }, label);
    const history = h('div', { class: 'panel showhist' }, h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'HISTORY'),
        h('span', { class: 'count' }, histOnly ? `${histRows.length} OF ${histAll.length} COPIES` : `${histAll.length} COPIES`),
        h('span', { class: 'seg histfilter' }, filterBtn(false, 'ALL'), filterBtn(true, 'THIS SHOW'))),
        h('p', { class: 'dim m' }, 'COPIES OF THE LIVE SHOW FILE: ON SAVE, AT QLX START, BEFORE OPEN, IMPORT, RESTORE, NEW SHOW, A BIG DELETE. NONE WHEN THE SHOW IS UNCHANGED. EDITS: UNDO (50 STEPS, UNTIL RESTART). LAST 100. NAMED VERSIONS KEPT.'),
        hist.showFile ? h('p', { class: 'dim m histpath' }, `SHOW FILE ${hist.showFile}`, h('br'), `HISTORY ${hist.dir}`) : null,
        h('div', { class: 'histlist' }, h('table', { class: 't' },
          histRows.length ? [h('tr', {}, h('th', {}, 'TIME'), h('th', {}, 'TYPE'), h('th', {}, 'SHOW'), h('th', {}, 'FILE'), h('th', {}, 'SIZE'), h('th', {})),
            ...[...histRows.filter(x => x.named), ...histRows.filter(x => !x.named)].map(x => h('tr', { class: [x.named ? 'named' : '', 'k-' + (x.kind || 'copy')].join(' ').trim() },
          h('td', { class: 'm' }, x.at ? new Date(x.at).toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', second: '2-digit' }) : '—'),
          h('td', { class: 'htype' }, h('span', { class: 'tag k-' + (x.kind || 'copy') }, KIND[x.kind] || 'COPY'),
            h('span', { class: x.named ? '' : 'dim', style: { marginLeft: '6px' } }, x.named ? h('b', {}, histWhy(x)) : histWhy(x))),
          histShow(x),
          h('td', { class: 'hfile m' }, h('div', { class: 'sel' }, x.file), x.path ? h('div', { class: 'dim sel', title: x.path }, x.path) : null),
          h('td', { class: 'dim m' }, fmtSize(x.size)),
          h('td', { class: 'acts' }, Q.more(x.file, [
            { label: 'DOWNLOAD COPY', run: () => { location.href = `/api/show/copy?file=${encodeURIComponent(x.file)}`; } },
            { label: 'COPY PATH', run: async () => { try { await navigator.clipboard.writeText(x.path || x.file); Q.toast('PATH COPIED'); } catch { Q.toast(x.path || x.file); } } },
            { label: 'RESTORE PART…', run: () => Q.part?.open({ from: 'history', file: x.file }) },
            { label: x.named ? 'OPEN THIS VERSION…' : 'RESTORE…', danger: true, run: async () => {
              const of = x.show ? ` (${String(x.show).toUpperCase()})` : '';
              if (!await Q.confirm(x.named ? `Open version ${String(x.why).toUpperCase()}${of} as the show? Current show saved to HISTORY.` : `Restore the show from ${x.file}${of}? Current show saved to HISTORY.`, x.named ? 'OPEN' : 'RESTORE', true)) return;
              const r = await Q.call('POST', '/api/show/restore', { file: x.file });
              Q.actionResult(x.named ? 'OPEN SHOW VERSION' : 'RESTORE SHOW COPY', r);
              if (!r.ok) return Q.toast(r.message, true);
              Q.toast(r.message); Q.doc = null; redrawShow();
            } }]))))] : [h('tr', {}, h('td', { class: 'dim m' }, histOnly && histAll.length ? 'NO COPIES OF THIS SHOW' : 'NO COPIES YET'))])));

    const openImport = () => {
      const importPreview = imp && impFile
        ? h('div', { class: 'ioimp-prev' },
          h('p', { class: 'm' }, `${impFile.name} · ${fmtSize(impFile.size)} · ${String(imp.label || 'FILE').toUpperCase()}`),
          h('p', { class: 'dim m' }, (imp.report || []).slice(0, 2).join(' · ') || 'FILE READ'),
          imp.review ? h('table', { class: 't ioexp' },
            h('tr', {}, h('th', {}, 'SECTION'), h('th', {}, 'NEW'), h('th', {}, 'CHG'), h('th', {}, 'DEL')),
            Object.keys(SECT_LABEL).filter(k => imp.sections?.includes(k) || imp.review.sections?.[k]).map(k => {
              const c = imp.review.sections?.[k]?.counts || {};
              return h('tr', {}, h('td', { class: 'rowname' }, SECT_LABEL[k]), h('td', { class: 'add' }, String(c.added || 0)),
                h('td', { class: 'chg' }, String(c.changed || 0)), h('td', { class: 'del' }, String(c.removed || 0)));
            })) : h('p', { class: 'dim m' }, 'READING…'))
        : h('p', { class: 'dim m' }, 'NO FILE. CHOOSE ONE TO COMPARE.');
      const d = h('dialog', { class: 'show-io', 'aria-label': 'Import from another console' },
        h('div', { class: 'hd' }, 'IMPORT'),
        h('div', { class: 'iopane' },
          h('div', { class: 'k' }, 'IMPORT'),
          h('p', { class: 'dim m' }, 'OTHER CONSOLES AND FIXTURE FILES. REVIEW, THEN APPLY TO THIS SHOW OR START A NEW ONE.'),
          h('p', { class: 'dim m' }, IMPORT_FORMATS),
          h('p', { class: 'dim m' }, 'ADDS OR UPDATES PATCH, FIXTURE TYPES, LOOKS. UNDO: HISTORY > RESTORE.'),
          h('p', { class: 'dim m' }, 'NEW SHOW FROM EOS: CSV EXPORT + ASCII EXPORT (.ASC) PICKED TOGETHER. BUILDS PATCH, LOOKS, VIEWER ROOM.'),
          h('p', { class: 'dim m' }, 'QLX SHOW FILES (.QLX.JSON): OPEN SHOW, NOT IMPORT.'),
          importPreview,
          h('div', { class: 'row iopick' },
            h('button', { class: 'act', title: 'Patch, types, groups, palettes, looks from another console or fixture file. Review, then APPLY.', onclick: () => { d.close(); pickImport(); } }, 'IMPORT FILE…'),
            h('button', { class: 'act', title: 'New show from an Eos CSV export and its ASCII export (.asc), picked together. Current show copied to HISTORY.', onclick: () => { d.close(); pickEos(); } }, 'NEW SHOW FROM EOS…'),
            roomOn ? Q.roomLink('ROOM EDITOR', { class: 'btn act', id: 'roomed-imp' }) : null,
            imp ? h('button', { onclick: () => d.close() }, 'BACK TO REVIEW') : null)),
        h('menu', {}, h('button', { type: 'button', onclick: () => d.close() }, 'CLOSE')));
      d.onclose = () => d.remove();
      document.body.append(d);
      d.showModal();
    };
    // Show type (TV studio, film set…; field showKind), set on the SHOW WIZARD page. Not the save state.
    const setShowKind = async k => {
      if (!k || k === doc.showKind) return;
      const r = await saveShowField('showKind', k);
      Q.actionResult('SHOW TYPE', r);
      if (!r.ok) Q.toast(r.message, true);
    };
    // EXPORT: what leaves this show as a file. Other console formats: not built.
    const openExport = () => {
      const d = h('dialog', { class: 'show-io', 'aria-label': 'Export' },
        h('div', { class: 'hd' }, 'EXPORT'),
        h('div', { class: 'iopane' },
          h('p', { class: 'dim m' }, 'QLX SHOW FILE (.QLX.JSON) TO THIS COMPUTER: FILE DIALOG IN THE APP, DOWNLOAD IN A BROWSER WITHOUT ONE. THE STATION SHOW IS UNCHANGED.'),
          h('p', { class: 'dim m' }, 'EOS / GRANDMA FORMATS: NOT AVAILABLE.'),
          h('div', { class: 'row iopick' },
            h('button', { class: 'act', title: 'Download a copy of the live show', onclick: () => { d.close(); Q.files.save({ what: 'EXPORT SHOW', copied: true, name: 'show.qlx.json', url: `/api/show/export${sv.savedAs ? `?name=${encodeURIComponent(sv.savedAs)}` : ''}` }); } }, 'QLX SHOW FILE'))),
        h('menu', {}, h('button', { type: 'button', onclick: () => d.close() }, 'CLOSE')));
      d.onclose = () => d.remove(); document.body.append(d); d.showModal();
    };
    const kv = (k, v, attrs = {}) => [h('span', {}, k), h('b', attrs, v)];
    const showFile = h('div', { class: 'panel showfile showfile-pinned show-ov' },
      h('div', { class: 'toolbar ov-head' },
        h('span', { class: 'sf-name', title: doc.name || '' }, U(doc.name || 'UNTITLED')),
        h('span', { class: 'tag sf-kind' + (doc.showKind ? '' : ' unset'), title: 'Show type. Set on SHOW WIZARD.' },
          doc.showKind ? `SHOW TYPE: ${kindLabel(doc.showKind)}` : 'SHOW TYPE NOT SET'),
        h('button', { class: 'act sf-info', title: 'Show name, show type, venue, site, version, notes. Also in SAVE AS.', onclick: () => Q.showInfo.edit() }, 'EDIT INFO…'),
        impBusy || opening ? h('span', { class: 'dim m' }, 'READING FILE…') : null),
      h('div', { class: 'showfile-actions' },
        h('button', { class: 'act' + (opening ? ' sel' : ''), 'data-fileop': 'open', disabled: opening, title: 'Open a QLX show file (.qlx.json) as the live show. Preview, then OPEN. Current show copied to HISTORY.', onclick: pickOpenShow }, 'OPEN SHOW…'),
        h('button', { class: 'act', 'data-fileop': 'import', title: 'Another console\'s export (Eos, grandMA) or a fixture file. Review, then APPLY.', onclick: openImport }, 'IMPORT…'),
        h('button', { class: 'act', 'data-fileop': 'part', title: 'Bring chosen parts (patch, looks, palettes…) from a show file into the live show. Review, then APPLY. Current show copied to HISTORY.', onclick: () => Q.part?.open({ from: 'file' }) }, 'RESTORE PART…'),
        h('button', { class: 'act', 'data-fileop': 'exportpart', title: 'Write chosen parts of the live show to a show file', onclick: () => Q.part?.exportPart() }, 'EXPORT PART…'),
        h('button', { class: 'act', 'data-fileop': 'export', title: 'Show file to this computer', onclick: openExport }, 'EXPORT…'),
        h('button', { class: 'act on', title: 'Save where the show is saved (its name in the shows folder). Ctrl+S', onclick: () => Q.saveShow() }, 'SAVE'),
        h('button', { class: 'act', title: 'Name and place: shows folder, a location or this computer. Ctrl+Shift+S', onclick: () => Q.saveShowAs() }, 'SAVE AS…'),
        h('button', { class: 'act', title: 'Own page: new show, this show\'s type and location', onclick: openWizardPage }, 'SHOW WIZARD…'),
        roomOn ? Q.roomLink('ROOM EDITOR', { class: 'btn act', id: 'roomed-show' }) : null,
        h('button', { class: 'act danger', title: 'RESET STATE: all spaces to home (programmer, manual, overlays, FX, bus, parked). GM, SAFE, BLACKOUT, ON AIR kept. Old state copied to <show>.state-history.',
          onclick: async () => { if (await Q.confirm('RESET STATE · PROGRAMMER, MANUAL, OVERLAYS, FX TO HOME · OLD STATE KEPT IN STATE-HISTORY', 'RESET', true)) Q.send({ op: 'reset', confirm: true }); } }, 'RESET STATE…'),
        chooser, openChooser),
      h('div', { class: 'ov-body' },
        h('div', { class: 'kv ov-kv' },
          kv('FILE', sv.file || '—', { class: 'm sf-path', title: 'Show file (autosaved)' + (sv.library ? ` · shows folder ${sv.library}` : '') }),
          h('span', {}, 'AUTOSAVE'), h('b', { id: 'autosaveline', class: 'sf-auto m', title: AUTOSAVE_TIP(sv.autosave), 'data-remote': sv.autosave?.remote ? U(sv.autosave.remote.label) : '' }, ''),
          h('span', {}, 'SHOWS FOLDER'), h('b', { id: 'savedline', class: 'savedline sf-saved m', title: SAVED_TIP }, ''),
          h('span', {}, 'LAST COPY'), h('b', { id: 'copyline', class: 'sf-copy m', title: COPY_TIP }, ''),
          kv('LOCATION', U(locText(doc.location) || 'NOT SET'), { class: locText(doc.location) ? '' : 'dim' }),
          (L0.version || L0.note) ? kv('VERSION', U(L0.version || L0.note), { class: 'dim' }) : null,
          doc._about ? kv('ABOUT', U(doc._about), { class: 'dim sf-about' }) : null),
        spacesTable,
        counts));
    const firstRun = Q.show?.firstStart ? h('div', { class: 'panel show-firstrun showhelp-info' },
      h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'NEW STATION'), h('span', { class: 'tag' }, 'INFO')),
      h('p', { class: 'dim m' }, 'EMPTY SHOW. DEMO OR WIZARD.'),
      h('div', { class: 'row actbar' },
        h('button', { class: 'act', type: 'button', title: 'Browse built-in demo shows (replaces this empty show)', onclick: () => Q.demos(true) }, 'BROWSE DEMO SHOWS…'),
        h('button', { type: 'button', onclick: openWizardPage }, 'SHOW WIZARD…'))) : null;
    const pageBar = (ttl, back) => h('div', { class: 'panel showpage-bar' }, h('div', { class: 'toolbar' },
      h('span', { class: 'ttl' }, ttl), h('span', { class: 'count sf-name' }, U(doc.name || 'UNTITLED')),
      h('button', { class: 'act', onclick: back }, 'BACK TO SHOW')));
    if (showView === 'wizard') {
      // SHOW WIZARD page: THIS SHOW (kind + location of the live show) + NEW SHOW (guided create).
      const thisKind = h('div', { class: 'panel showkind' },
        h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'THIS SHOW · SHOW TYPE'), h('span', { class: 'count' }, doc.showKind ? kindLabel(doc.showKind) : 'NOT SET')),
        h('div', { class: 'showkinds' }, SHOW_KINDS.map(K => h('button', { class: 'chip' + (K.id === doc.showKind ? ' sel' : ''), title: K.blurb, onclick: () => setShowKind(K.id) }, K.label))));
      const thisShow = h('div', { class: 'panel showlocs' },
        h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'THIS SHOW · LOCATION'), h('span', { class: 'count' }, locText(doc.location) ? U(locText(doc.location)) : 'NOT SET')),
        locForm);
      root.replaceChildren(h('div', { class: 'pad showpage showwizpage' }, pageBar('SHOW WIZARD', closeWizardPage), thisKind, thisShow, wizard, chooser, openChooser));
      return savedLine(true);
    }
    if (imp) {
      root.replaceChildren(h('div', { class: 'pad showpage showimppage' }, pageBar('IMPORT', () => {
        imp = null; impFile = null; impNames = {}; impNew = false; impKind = 'import'; Q.feedback('IMPORT REVIEW · DISCARDED'); redrawShow();
      }), panel, chooser, openChooser));
      return savedLine(true);
    }
    root.replaceChildren(h('div', { class: 'pad showpage' }, showFile, firstRun, history, Q.backupsPanel?.()));
    savedLine(true);
  });
  // Show bar state, from the live state. AUTOSAVE: every change is in the show file (and the network store) as made.
  // SAVED: the show's name in the shows folder and whether edits since SAVE are only in the autosave.
  const SAVED_TIP = 'SAVE writes the show to its name in the shows folder. SAVE AS names it and picks the place.';
  const COPY_TIP = 'SAVE AS to a folder, a location or this computer writes a copy. The station show and its name are unchanged.';
  const AUTOSAVE_TIP = a => `Every change is written as it is made: ${a?.file || 'show file'}${a?.remote ? ` · copied to ${a.remote.label}${a.remote.error ? ` · ERROR ${a.remote.error}` : ''}` : ''}`;
  let savedKey = '';
  const savedLine = (force = false) => {
    const el = document.getElementById('savedline'), au = document.getElementById('autosaveline'), s = Q.state?.saved; if (!el || !s) return;
    const t = s.autoTo;
    const key = `${s.at}|${s.ok}|${s.message}|${s.rev}|${s.pending}|${s.savedAs}|${s.savedAt}|${s.copy ? `${s.copy.path}|${s.copy.at}|${s.copy.edits}` : ''}|${t ? `${t.label}|${t.ok}|${t.at}|${t.message}` : ''}`; if (!force && key === savedKey) return; savedKey = key;
    if (au) {
      // AUTOSAVE ALSO TO (STORAGE): the location's copy, when one is set.
      const also = t ? (t.ok ? ` · ALSO ${U(t.label)}${t.at ? ` ${fmtSavedAt(t.at)}` : ''}` : ` · ${U(t.label)} FAILED: ${t.message}`) : '';
      au.className = `sf-auto m ${s.ok === false || t?.ok === false ? 'bad' : 'ok'}`;
      au.textContent = s.ok === false ? `AUTOSAVE FAILED · ${s.message}${also}` : `AUTOSAVE ON${au.dataset.remote ? ` · ${au.dataset.remote}` : ''}${s.at ? ` · ${fmtSavedAt(s.at)}` : ''}${also}`;
    }
    const name = s.savedAs ? U(s.savedAs) : null;
    const st = !name ? 'pend' : s.pending ? 'pend' : 'ok';
    el.className = `savedline sf-saved m ${st}`;
    // SHOWS FOLDER: the station's named copy that SAVE writes. No name yet: the show lives only in the show file (FILE row).
    el.textContent = !name ? 'NONE · SHOW FILE ONLY · SAVE AS… > SHOWS FOLDER NAMES IT'
      : s.pending ? `${name} · ${s.pending} EDIT${s.pending === 1 ? '' : 'S'} SINCE SAVE`
      : `${name}${s.savedAt ? ` · SAVED ${fmtSavedAt(s.savedAt)}` : ''}`;
    const cp = document.getElementById('copyline');
    if (cp) {
      const c = s.copy;
      cp.className = `sf-copy m ${c && c.edits ? 'pend' : c ? 'ok' : 'dim'}`;
      cp.textContent = !c ? 'NONE' : `${c.path || c.where} · ${c.where} · ${fmtSavedAt(c.at)}${c.edits ? ` · ${c.edits} EDIT${c.edits === 1 ? '' : 'S'} SINCE COPY` : ''}`;
    }
  };
  Q.pages.show.render = () => savedLine();
  Q.pages.show.saved = () => redrawShow();
  Q.pages.show.openWizard = () => { showView = 'wizard'; wizardOpen = true; wizardStep = 0; wiz = kindDefaults(wiz.kind || 'tv-studio'); redrawShow(); };

  // ---------- SHOW INFO: name, show type, venue, site, version, notes. Saved in the show file. ----------
  // AC, Dec 14: "show info should be rolled into the save". No tab of its own: the fields are in SAVE AS, and EDIT INFO…
  // on the SHOW FILE overview and in the show chip opens them alone. Same fields the SHOW WIZARD sets; each change is
  // one { op: 'config', section: 'show' } (Setup PIN). Without the PIN the fields show read-only.
  Q.showInfo = {
    async form() {
      const doc = await Q.loadDoc();
      const L0 = doc.location && typeof doc.location === 'object'
        ? { venue: doc.location.venue || '', site: doc.location.site || '', version: doc.location.version || doc.location.note || '' }
        : { venue: typeof doc.location === 'string' ? doc.location : '', site: '', version: '' };
      const ro = !Q.setupOk, off = ro ? { disabled: true } : {};
      const f = {
        name: inp(doc.name || '', { maxlength: 80, ...off }),
        kind: sel(doc.showKind || '', [['', 'NOT SET'], ...SHOW_KINDS.map(K => [K.id, K.label])], off),
        venue: inp(L0.venue, { placeholder: 'VENUE / BUILDING', ...off }), site: inp(L0.site, { placeholder: 'SITE / CITY', ...off }),
        version: inp(L0.version, { placeholder: 'VERSION', ...off }),
        about: h('textarea', { class: 'm', rows: 3, maxlength: 500, placeholder: 'NOTES', ...off }, doc._about || ''),
      };
      const steps = () => {
        const out = [];
        if (f.name.value.trim() !== (doc.name || '')) out.push(['name', f.name.value]);
        if (f.kind.value !== (doc.showKind || '')) out.push(['showKind', f.kind.value]);
        const loc = { venue: f.venue.value, site: f.site.value, version: f.version.value };
        if (JSON.stringify(loc) !== JSON.stringify(L0)) out.push(['location', loc]);
        if (f.about.value.trim() !== (doc._about || '')) out.push(['about', f.about.value.trim() ? f.about.value : null]);
        return out;
      };
      const node = h('div', { class: 'form showinfo-form' },
        field('SHOW NAME', f.name), field('SHOW TYPE', f.kind), field('VENUE', f.venue), field('SITE', f.site), field('VERSION', f.version), field('NOTES', f.about),
        ro ? h('p', { class: 'full dim m' }, 'READ ONLY · SETUP PIN TO EDIT') : null);
      // Send the changed fields; stops at the first refusal.
      const apply = async () => {
        if (ro) return { ok: true, changed: 0 };
        const todo = steps();
        let r = { ok: true };
        for (const [key, value] of todo) { r = await Q.send({ op: 'config', section: 'show', key, value }); if (!r.ok) break; }
        if (todo.length) Q.doc = null;
        Q.actionResult('SHOW INFO', r);
        return { ...r, changed: todo.length };
      };
      return { node, apply, ro, changed: () => !ro && steps().length > 0 };
    },
    // EDIT INFO…: the fields alone, for when nothing is being saved as.
    async edit() {
      const fm = await Q.showInfo.form();
      const d = h('dialog', { class: 'showinfo-dlg' }, h('div', { class: 'hd' }, 'SHOW INFO'), fm.node,
        h('menu', {}, h('button', { onclick: () => d.close('') }, fm.ro ? 'CLOSE' : 'CANCEL'), fm.ro ? null : h('button', { class: 'on', onclick: () => d.close('ok') }, 'SAVE INFO')));
      const res = await new Promise(res => { d.onclose = () => { res(d.returnValue); d.remove(); }; document.body.append(d); d.showModal(); });
      if (res !== 'ok') return false;
      const r = await fm.apply();
      if (!r.ok) { Q.toast(r.message || 'SHOW INFO NOT SAVED', true); return false; }
      if (r.changed) Q.toast('SAVED SHOW INFO');
      Q.pages[Q.page]?.saved?.();
      Q.render();
      return true;
    },
  };

  // ---------- KIOSKS: locked-down playback pages for installs (/kiosk/<id>) ----------
  // A kiosk is one space and a short list of looks, overlays and FX it may fire (and optionally ALL OFF). Its key is
  // made here and shown once as a link; the server checks it on every tap. On air the kiosk locks.
  let kPick = null, kLink = null;
  // The kiosk as its screen shows it (saved settings), scaled into the column; view-only, through the Setup session.
  const kioskPreview = id => {
    const frame = h('iframe', { src: `/kiosk/${encodeURIComponent(id)}?preview=${encodeURIComponent(Q.setupKey || '')}`, title: 'Kiosk preview', tabindex: '-1' });
    const box = h('div', { class: 'kprev' }, frame);
    const fit = () => { if (box.isConnected) box.style.setProperty('--s', String(box.clientWidth / 1280)); };
    requestAnimationFrame(fit); new ResizeObserver(fit).observe(box);
    return h('div', { class: 'panel' }, h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'PREVIEW'), h('span', { class: 'count' }, 'AS SAVED · 1280 × 800')), box);
  };
  const redrawKiosks = page('kiosks', async root => {
    const doc = await Q.loadDoc();
    const K = doc.kiosks || {};
    const keys = (await Q.call('GET', '/api/kiosk/keys')).keys || {};
    const spaces = Object.entries(doc.spaces || {}).filter(([id]) => !id.startsWith('_'));
    if (kPick && !K[kPick]) kPick = null;
    if (!kPick) kPick = Object.keys(K)[0] || null;
    const newKiosk = async () => {
      const name = await Q.prompt('Kiosk name:', '');
      if (!name) return;
      const id = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'kiosk';
      if (K[id]) return Q.toast(`KIOSK ${id.toUpperCase()} EXISTS`, true);
      const r = await save('kiosks', id, { name, space: Q.space && doc.spaces[Q.space] ? Q.space : spaces[0]?.[0], items: [], release: false }, `KIOSK ${id.toUpperCase()}`);
      if (r.ok) { kPick = id; kLink = null; Q.doc = null; redrawKiosks(); }
    };
    const list = h('table', { class: 't' }, h('tr', {}, ['KIOSK', 'SPACE', 'ITEMS', 'LINK'].map(x => h('th', {}, x))),
      Object.entries(K).map(([id, k]) => h('tr', { class: 'rowtap' + (id === kPick ? ' sel' : ''), onclick: () => {
        if (kPick === id) return;
        Q.leaving(() => { Q.feedback(`KIOSK EDITOR · ${k.name || id}`); kPick = id; kLink = null; redrawKiosks(); });
      } },
        h('td', { class: 'rowname' }, U(k.name || id)), h('td', { class: 'dim' }, U(doc.spaces?.[k.space]?.name || k.space)),
        h('td', { class: 'dim' }, `${(k.items || []).length}${k.release ? ' + ALL OFF' : ''}`), h('td', { class: keys[id] ? '' : 'dim' }, keys[id] ? 'SET' : 'NONE'))),
      Object.keys(K).length ? null : h('tr', {}, h('td', { colspan: 4, class: 'dim m' }, 'NO KIOSKS YET')));
    let editor = h('div', { class: 'panel' }, h('div', { class: 'dim m' }, 'NO KIOSKS'));
    if (kPick) {
      const k = K[kPick], kid = kPick;
      const f = { name: inp(k.name || kPick), space: sel(k.space, spaces.map(([id, S]) => [id, `${U(S.name || id)} (${id})`])), release: h('input', { type: 'checkbox', checked: !!k.release }) };
      // The kiosk being edited: its tiles in order (with their own labels) and its layout and branding.
      const SECT = { look: 'looks', overlay: 'overlays', fx: 'effects' };
      const d = { items: (k.items || []).map(it => { const kind = ['look', 'overlay', 'fx'].find(x => it[x] != null); return { kind, id: String(it[kind]) }; }), style: structuredClone(k.style || {}) };
      d.style.labels ||= {};
      // EXTENDED: select channels and groups and drive them (intensity, palette, colour). Off unless ticked; the lists are the allow-list.
      d.ext = { on: k.extended === true, groups: [...(k.groups || [])], fixtures: [...(k.fixtures || [])], palettes: [...(k.palettes || [])], white: k.whiteMode === 'warmcool' ? 'warmcool' : 'kelvin' };
      const nameOf = it => doc[SECT[it.kind]]?.[it.id]?.name || it.id;
      const box = h('div', { class: 'kitems' }), order = h('div', { class: 'korder' });
      const drawOrder = () => order.replaceChildren(...(d.items.length ? d.items.map((it, n) => h('div', { class: 'krow' },
        h('span', { class: 'kk' }, it.kind.toUpperCase()), h('span', { class: 'kn' }, U(nameOf(it))),
        h('input', { class: 'm', value: d.style.labels[`${it.kind}:${it.id}`] || '', placeholder: 'TILE LABEL (OPTIONAL)', oninput: e => { const v = e.target.value; if (v.trim()) d.style.labels[`${it.kind}:${it.id}`] = v; else delete d.style.labels[`${it.kind}:${it.id}`]; } }),
        h('button', { class: 'mini', title: 'Earlier', disabled: n === 0, onclick: () => {
          [d.items[n - 1], d.items[n]] = [d.items[n], d.items[n - 1]];
          Q.feedback(`KIOSK DRAFT · ${nameOf(it)} MOVED TO TILE ${n}`); drawOrder();
        } }, '▲'),
        h('button', { class: 'mini', title: 'Later', disabled: n === d.items.length - 1, onclick: () => {
          [d.items[n + 1], d.items[n]] = [d.items[n], d.items[n + 1]];
          Q.feedback(`KIOSK DRAFT · ${nameOf(it)} MOVED TO TILE ${n + 2}`); drawOrder();
        } }, '▼')))
        : [h('div', { class: 'dim m' }, 'NOTHING SELECTED')]));
      const fill = () => {
        const sp = f.space.value;
        if (sp !== k.space) d.items = d.items.filter(it => doc[SECT[it.kind]]?.[it.id]?.space === sp);
        const group = (title, kind, sect) => {
          const objs = Object.entries(doc[sect] || {}).filter(([, o]) => o.space === sp);
          return objs.length ? h('div', {}, h('div', { class: 'k' }, title), h('div', { class: 'kgrid' }, objs.map(([id, o]) =>
            h('label', { class: 'chk' }, h('input', { type: 'checkbox', class: 'pick', checked: d.items.some(it => it.kind === kind && it.id === id), onchange: e => {
              if (e.target.checked) d.items.push({ kind, id }); else d.items = d.items.filter(it => !(it.kind === kind && it.id === id));
              Q.feedback(`KIOSK DRAFT · TILE ${o.name || id} ${e.target.checked ? 'ADDED' : 'REMOVED'}`);
              drawOrder();
            } }), ` ${U(o.name || id)}`)))) : null;
        };
        box.replaceChildren(...[group('LOOKS', 'look', 'looks'), group('OVERLAYS', 'overlay', 'overlays'), group('FX', 'fx', 'effects')].filter(Boolean));
        if (!box.children.length) box.append(h('div', { class: 'dim m' }, 'NOTHING IN THIS SPACE'));
        drawOrder();
      };
      const extBox = h('div', { class: 'kitems' });
      const fillExt = () => {
        const sp = f.space.value, inSp = Object.entries(doc.fixtures || {}).filter(([, o]) => o.space === sp).map(([id]) => id);
        d.ext.fixtures = d.ext.fixtures.filter(id => inSp.includes(id));
        const pick = (title, key, entries) => entries.length ? h('div', {}, h('div', { class: 'k' }, title), h('div', { class: 'kgrid' }, entries.map(([id, name]) =>
          h('label', { class: 'chk' }, h('input', { type: 'checkbox', class: 'pick', checked: d.ext[key].includes(id), onchange: e => {
            d.ext[key] = e.target.checked ? [...d.ext[key], id] : d.ext[key].filter(x => x !== id);
            Q.feedback(`KIOSK DRAFT · EXTENDED ${key === 'fixtures' ? 'CH' : key.slice(0, -1).toUpperCase()} ${name} ${e.target.checked ? 'ADDED' : 'REMOVED'}`);
          } }), ` ${U(name)}`)))) : null;
        extBox.replaceChildren(...[
          pick('GROUPS', 'groups', Object.entries(doc.groups || {}).map(([id, g]) => [id, g.name || id])),
          pick('CHANNELS', 'fixtures', inSp.map(id => [id, doc.fixtures[id].label || id])),
          pick('PALETTES', 'palettes', Object.entries(doc.presets || {}).map(([id, p]) => [id, p.name || id])),
        ].filter(Boolean));
        extBox.hidden = !d.ext.on;
      };
      const whiteSeg = h('div', { class: 'seg' }, [['kelvin', 'KELVIN'], ['warmcool', 'WARM-COOL']].map(([v, t]) => h('button', { class: d.ext.white === v ? 'sel' : '', onclick: e => {
        if (d.ext.white === v) return;
        d.ext.white = v; for (const b of e.currentTarget.parentElement.children) b.classList.toggle('sel', b === e.currentTarget);
        Q.feedback(`KIOSK DRAFT · WHITE CONTROL ${t}`);
      } }, t)));
      f.ext = h('input', { type: 'checkbox', checked: d.ext.on, onchange: e => { d.ext.on = e.target.checked; extBox.hidden = !d.ext.on; Q.feedback(`KIOSK DRAFT · EXTENDED ${d.ext.on ? 'ON' : 'OFF'}`); } });
      f.space.addEventListener('change', () => fillExt());
      f.space.addEventListener('change', () => { Q.feedback(`KIOSK DRAFT · SPACE ${doc.spaces?.[f.space.value]?.name || f.space.value}`); fill(); });
      f.release.addEventListener('change', () => Q.feedback(`KIOSK DRAFT · ALL OFF KEY ${f.release.checked ? 'ON' : 'OFF'}`));
      fill(); fillExt();
      // Layout and branding.
      const S = d.style;
      const txt = (key, ph) => h('input', { class: 'm', value: S[key] || '', placeholder: ph, maxlength: 120, oninput: e => { S[key] = e.target.value; } });
      const colour = (key, dflt) => h('span', { class: 'row' }, h('input', { type: 'color', value: S[key] || dflt, oninput: e => { S[key] = e.target.value; } }),
        h('button', { class: 'mini', title: 'Back to the default', onclick: e => {
          delete S[key]; e.target.previousSibling.value = dflt; Q.feedback(`KIOSK DRAFT · ${key === 'bg' ? 'BACKGROUND' : 'ACCENT'} DEFAULT`);
        } }, 'DEFAULT'));
      const tileSeg = h('div', { class: 'seg' }, ['S', 'M', 'L'].map(t => h('button', { class: (S.tile || 'M') === t ? 'sel' : '', onclick: e => {
        if ((S.tile || 'M') === t) return;
        S.tile = t; for (const b of e.currentTarget.parentElement.children) b.classList.toggle('sel', b === e.currentTarget);
        Q.feedback(`KIOSK DRAFT · TILE SIZE ${t}`);
      } }, t)));
      const cols = sel(S.columns || 0, [[0, 'FIT THE SCREEN'], ...[1, 2, 3, 4, 5, 6, 8].map(n => [n, `${n}`])], { onchange: e => {
        S.columns = Number(e.target.value); Q.feedback(`KIOSK DRAFT · COLUMNS ${S.columns || 'FIT THE SCREEN'}`);
      } });
      const heads = h('input', { type: 'checkbox', checked: S.headings !== false, onchange: e => {
        S.headings = e.target.checked; Q.feedback(`KIOSK DRAFT · HEADINGS ${S.headings ? 'ON' : 'OFF'}`);
      } });
      const logoImg = h('img', { class: 'klogo', src: S.logo || '', hidden: !S.logo });
      const logoPick = h('input', { type: 'file', accept: 'image/png,image/jpeg,image/svg+xml,image/webp', style: { display: 'none' }, onchange: async e => {
        const file = e.target.files?.[0]; if (!file) return;
        if (file.size > 250_000) return Q.toast('LOGO TOO BIG (250 KB MAX)', true);
        S.logo = await new Promise(ok => { const r = new FileReader(); r.onload = () => ok(String(r.result)); r.readAsDataURL(file); });
        logoImg.src = S.logo; logoImg.hidden = false;
        Q.feedback('KIOSK DRAFT · LOGO SELECTED'); guard.paint();
      } });
      const go = async () => {
        const items = d.items.map(it => ({ [it.kind]: it.id }));
        const style = { ...S, labels: Object.fromEntries(Object.entries(S.labels || {}).filter(([key]) => d.items.some(it => `${it.kind}:${it.id}` === key))) };
        for (const key of ['title', 'subtitle']) if (!String(style[key] || '').trim()) delete style[key];
        if (!Object.keys(style.labels).length) delete style.labels;
        if (!style.logo) delete style.logo;
        const r = await save('kiosks', kid, { ...k, name: f.name.value.trim() || kid, space: f.space.value, items, release: f.release.checked, style, extended: d.ext.on, whiteMode: d.ext.white, groups: d.ext.groups, fixtures: d.ext.fixtures, palettes: d.ext.palettes }, `KIOSK ${kid.toUpperCase()}`);
        if (r.ok) { Q.doc = null; redrawKiosks(); }
        return r;
      };
      const makeLink = async () => {
        if (keys[kPick] && !await Q.confirm(`New link for ${U(k.name || kPick)}? The current link stops working.`, 'NEW LINK', true)) return;
        const r = await Q.call('POST', '/api/kiosk/key', { id: kPick });
        Q.actionResult('CREATE KIOSK LINK', r);
        if (!r.ok) return Q.toast(r.message, true);
        kLink = location.origin + r.path; Q.toast(r.message); redrawKiosks();
      };
      const linkBox = kLink ? h('div', { class: 'klink' },
        h('div', { class: 'k' }, 'KIOSK LINK (SHOWN ONCE)'),
        h('input', { class: 'm', value: kLink, readonly: true, onfocus: e => e.target.select() }),
        h('div', { class: 'row' }, h('button', { onclick: async () => {
          try { await navigator.clipboard.writeText(kLink); Q.feedback('KIOSK LINK · COPIED'); Q.toast('LINK COPIED'); }
          catch { Q.feedback('KIOSK LINK · COPY FAILED', true); Q.toast('COPY FAILED: SELECT AND COPY', true); }
        } }, 'COPY'),
          h('a', { class: 'btn', href: kLink, target: '_blank', rel: 'noopener' }, 'OPEN'))) : null;
      const kBar = h('div', { class: 'row actbar' }, h('button', { class: 'on', onclick: () => guard.save() }, 'SAVE'),
        h('button', { onclick: () => Q.leaving(makeLink) }, keys[kPick] ? 'NEW LINK…' : 'MAKE LINK'),
        keys[kPick] ? h('button', { class: 'danger', onclick: () => Q.leaving(async () => {
          const r = await Q.call('POST', '/api/kiosk/revoke', { id: kid });
          Q.actionResult('REVOKE KIOSK LINK', r); Q.toast(r.message, !r.ok); kLink = null; redrawKiosks();
        }) }, 'REVOKE LINK') : null,
        h('span', { class: 'dim m' }, keys[kPick] ? 'LINK SET · LOCKS ON AIR' : 'NO LINK'));
      editor = h('div', { class: 'panel kedit' },
        h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, `KIOSK · ${U(k.name || kPick)}`), h('span', { class: 'count' }, `/kiosk/${kPick}`), h('span', { class: 'tbsp' }),
          Q.more(k.name || kPick, [{ label: 'DELETE KIOSK…', danger: true, run: async () => {
            if (!await Q.confirm(`Delete kiosk ${U(k.name || kPick)}? Its screen stops working.`, 'DELETE', true)) return;
            if (keys[kPick]) await Q.call('POST', '/api/kiosk/revoke', { id: kPick });
            const r = await save('kiosks', kPick, null, `KIOSK ${kPick.toUpperCase()}`); if (r.ok) { kPick = null; kLink = null; Q.doc = null; redrawKiosks(); }
          } }])),
        h('div', { class: 'form' }, field('NAME', f.name), field('SPACE', f.space), field('ALL OFF KEY', h('label', { class: 'chk' }, f.release, ' RELEASE THE SPACE TO HOME'))),
        h('div', { class: 'hd', style: { marginTop: '12px' } }, 'WHAT IT MAY FIRE'), box,
        h('div', { class: 'hd', style: { marginTop: '12px' } }, 'EXTENDED'),
        h('div', { class: 'form' }, field('EXTENDED', h('label', { class: 'chk' }, f.ext, ' PICK CH / GROUPS, SET INTENSITY, PALETTE, COLOUR (MANUAL)')), field('WHITE', whiteSeg)), extBox,
        h('div', { class: 'hd', style: { marginTop: '12px' } }, 'TILES: ORDER AND LABELS'), order,
        h('div', { class: 'hd', style: { marginTop: '12px' } }, 'LAYOUT AND BRANDING'),
        h('div', { class: 'form' },
          field('TITLE', txt('title', `${U(k.name || kPick)} (THE KIOSK NAME)`)), field('SUBTITLE', txt('subtitle', 'optional')),
          field('LOGO', h('span', { class: 'row' }, logoImg, logoPick, h('button', { class: 'mini', onclick: () => logoPick.click() }, S.logo ? 'REPLACE…' : 'CHOOSE…'),
            h('button', { class: 'mini', onclick: () => { if (!S.logo) return; delete S.logo; logoImg.hidden = true; Q.feedback('KIOSK DRAFT · LOGO CLEARED'); } }, 'CLEAR'), h('span', { class: 'dim m' }, 'PNG, JPEG, SVG · 250 KB'))),
          field('ACCENT', colour('accent', '#2fd17c')), field('BACKGROUND', colour('bg', '#07090b')),
          field('TILE SIZE', tileSeg), field('COLUMNS', cols), field('HEADINGS', h('label', { class: 'chk' }, heads, ' LOOKS / ON-OFF HEADINGS'))),
        kBar,
        linkBox);
      const snapshot = () => JSON.stringify({ name: f.name.value, space: f.space.value, release: f.release.checked, items: d.items, style: d.style, ext: d.ext });
      const base = snapshot();
      const guard = Q.watchForm({ id: 'kiosk', label: `KIOSK ${U(k.name || kid)}`, scope: editor, bar: kBar, save: go, dirty: () => snapshot() !== base });
    }
    root.replaceChildren(h('div', { class: 'pad' },
      h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'KIOSKS'), h('span', { class: 'count' }, `${Object.keys(K).length} KIOSK${Object.keys(K).length === 1 ? '' : 'S'}`), h('span', { class: 'tbsp' }),
        h('button', { class: 'act', title: 'Locked playback page for one space', onclick: () => Q.leaving(newKiosk) }, 'NEW KIOSK…')),
      h('div', { class: 'kioskpage' }, h('div', { class: 'kleft' }, h('div', { class: 'panel' }, list), kPick ? kioskPreview(kPick) : null), editor)));
  });
})();
