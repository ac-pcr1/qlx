// QLX web UI: settings pages that are not show data or a machine page of their own.
//   SETUP > USER > PREFERENCES (page 'settings', no PIN): this browser (localStorage). A row with nothing set here
//     follows the TABLET DEFAULT; USE DEFAULT puts it back. Was TOOLS > SETTINGS > USER (same page id, same keys).
//   SETUP > SYSTEM > MACHINE (page 'machine', Setup PIN): this QLX: PIN, ports, HTTPS, TABLET DEFAULTS
//     (<show>.settings.json, /api/settings; was TOOLS > SETTINGS > APP) and where each machine file lives.
//   SETUP > SYSTEM > PATHS (page 'paths', view without the PIN, MOVE with it): every file QLX writes, full path,
//     COPY PATH, OPEN FOLDER (browser on the QLX machine only), MOVE / DEFAULT for state, trigger log, show history and
//     shows folder (<show>.paths.json, /api/paths).
//   TOOLS > LABS (page 'labs'): test tweaks that may not stay (AC, Dec 13), and the redundancy simulator.
(() => {
  const Q = window.QLX, { h } = Q;
  const U = s => String(s ?? '').toUpperCase();
  // PANEL OPACITY is the old POPUP OPACITY (same key qlx.popup.opacity): AC keeps one transparency for panels.
  const USER_ROWS = [
    { key: 'cmdChips', label: 'COMMAND CHIPS', hint: 'Name suggestions above the command line', kind: 'bool', on: 'ON', off: 'OFF' },
    { key: 'cmdPanel', label: 'COMMAND DETAILS', hint: 'SEL, RECENT, DOES, NEXT beside the command line (‹ on the bar)', kind: 'bool', on: 'MORE', off: 'SIMPLE' },
    { key: 'wheelFine', label: 'LEVEL WHEEL STEP', hint: 'Programmer level wheel: points per click', kind: 'bool', on: 'FINE 1', off: 'COARSE 5' },
    { key: 'popupOpacity', label: 'PANEL OPACITY', hint: 'Dialogs, menus, command chip list, messages', kind: 'pct', min: 50, max: 100 },
  ];
  // Server-side (the engine reads them): SETUP > SYSTEM > MACHINE. TALENT TIMEOUT is also on USER > PREFERENCES.
  const SYS_ROWS = [
    { key: 'manualAfterAuto', label: 'MANUAL AFTER AUTO', hint: 'A surface hit within 2 s after a RossTalk or closure take stays through automation look changes', kind: 'bool', on: 'ON', off: 'OFF' },
    { key: 'talentTimeout', label: 'TALENT TIMEOUT', hint: 'Clear a talent assignment after this long. 0 = never', kind: 'min', min: 0, max: 720 },
  ];
  // Per-element tweaks: LABS, drop candidates.
  const LAB_ROWS = [
    { key: 'chipPrefix', label: 'CHIP PREFIX FADE', hint: 'Command words (TAKE LOOK) beside the bold name', kind: 'pct', min: 15, max: 100 },
  ];
  const rangeOf = row => {
    const d = Q.appSettingDefs?.[row.key];
    return { min: d?.min ?? row.min, max: d?.max ?? row.max };
  };
  const sayNumber = (row, v) => (row.kind === 'min' ? (Number(v) === 0 ? 'OFF' : `${v} MIN`) : `${v}%`);
  const sayValue = (row, v) => (row.kind === 'bool' ? (v ? row.on : row.off) : sayNumber(row, v));

  const userValue = key => ({ cmdChips: Q.cmdChipsOn(), cmdPanel: Q.cmdPanelOn(), chipPrefix: Q.cmdChipsPrefix(), popupOpacity: Q.popupOpacity(), wheelFine: Q.progFine() }[key]);
  const setUser = (key, v) => {
    if (key === 'cmdChips') Q.setCmdChipsOn(v);
    else if (key === 'cmdPanel') Q.setCmdPanelOn(v);
    else if (key === 'chipPrefix') Q.setCmdChipsPrefix(v);
    else if (key === 'popupOpacity') Q.setPopupOpacity(v);
    else if (key === 'wheelFine') { Q.store.set('qlx.prog.fine', v ? '1' : '0'); Q.feedback(`LEVEL WHEEL STEP · ${v ? 'FINE 1' : 'COARSE 5'}`); }
    redraw();
  };
  const setApp = async (key, v) => {
    const r = await Q.call('POST', '/api/settings', { set: { [key]: v } });
    Q.actionResult('TABLET DEFAULTS', r);
    if (!r.ok) { Q.toast(r.message || 'NOT SAVED', true); redraw(true); return; }
    Q.appSettings = { ...Q.appSettings, ...r.settings };
    Q.applyCmdChipStyle();
    document.dispatchEvent(new Event('qlx-cmdchips'));
    redraw(true);
  };

  // One control: ON/OFF segment, or a slider with its value. PANEL OPACITY previews while the slider moves.
  function control(row, value, commit, disabled) {
    if (row.kind === 'bool') {
      return h('div', { class: 'seg' }, [[true, row.on], [false, row.off]].map(([v, l]) => h('button', {
        class: value === v ? 'sel' : '', 'aria-pressed': String(value === v), disabled,
        onclick: () => { if (value !== v) commit(v); },
      }, l)));
    }
    const { min, max } = rangeOf(row);
    const readout = h('b', { class: 'm setval' }, sayNumber(row, value));
    const slider = h('input', { type: 'range', min, max, step: 1, value, disabled, 'aria-label': row.label });
    slider.addEventListener('input', () => {
      readout.textContent = sayNumber(row, slider.value);
      if (row.key === 'popupOpacity') document.documentElement.style.setProperty('--pop', `${slider.value}%`);
    });
    slider.addEventListener('change', () => commit(Number(slider.value)));
    return h('div', { class: 'setrange' }, slider, readout);
  }
  const setrow = (label, hint, ctl, src) => h('div', { class: 'setrow' }, h('div', { class: 'setlab' }, h('b', {}, label), h('span', { class: 'dim' }, hint)), ctl, h('div', { class: 'setsrc' }, src));

  // This browser's value for each row; a row not set here follows the tablet default.
  const userRows = rows => rows.map(row => setrow(row.label, row.hint, control(row, userValue(row.key), v => setUser(row.key, v), false),
    Q.userPrefSet(row.key)
      ? h('button', { class: 'mini', title: `Follow the tablet default (${sayValue(row, Q.appSettings[row.key])})`, onclick: () => { Q.resetUserPref(row.key); Q.feedback(`${row.label} · FOLLOWS DEFAULT`); redraw(true); } }, 'USE DEFAULT')
      : h('span', { class: 'tag dim', title: 'Follows the tablet default (SYSTEM > SETUP)' }, 'DEFAULT')));

  function userPanel() {
    return h('div', { class: 'panel setpanel' },
      h('div', { class: 'hd' }, 'PREFERENCES', h('span', { class: 'r dim m' }, 'THIS BROWSER')),
      ...userRows(USER_ROWS),
      talentTimeoutRow(),
      densityRow(),
      clockRow(),
      railRow(),
      operatorRow());
  }

  // TALENT TIMEOUT: the engine clears talent after it, for every tablet (<show>.settings.json), so changing it needs the Setup PIN.
  function talentTimeoutRow() {
    const row = SYS_ROWS[1], locked = !Q.setupOk, v = Q.appSettings.talentTimeout;
    return setrow(row.label, row.hint, control(row, v, n => setApp(row.key, n), locked),
      h('span', { class: 'tag dim', title: locked ? 'Every tablet. Unlock SETUP (SYSTEM > MACHINE) to change' : 'Every tablet' }, locked ? 'EVERY TABLET · PIN' : 'EVERY TABLET'));
  }

  // This browser only (localStorage qlx.ui.density). Default: NORMAL in the desktop shell, SMALL in a browser.
  // Each button shows its scale, so LARGE (CONTROL ROOM) reads as the big one.
  function densityRow() {
    const D = window.QLXDensity, cur = Q.density(), own = Q.densitySet();
    const def = D.PRESETS[Q.densityDefault()].name;
    return h('div', { class: 'setrow' },
      h('div', { class: 'setlab' }, h('b', {}, 'SIZE'), h('span', { class: 'dim' }, 'Whole UI. LARGE is CONTROL ROOM. Ctrl+Alt+= larger, Ctrl+Alt+- smaller, Ctrl+Alt+0 default')),
      h('div', { class: 'seg density-seg', role: 'group', 'aria-label': 'UI size' }, D.ORDER.map(id => h('button', {
        class: cur === id ? 'sel' : '', 'aria-pressed': String(cur === id), 'data-density': id, title: D.PRESETS[id].name,
        onclick: () => { if (cur !== id || !own) { Q.setDensity(id); redraw(true); } },
      }, D.PRESETS[id].label, h('span', { class: 'dscale' }, `×${D.PRESETS[id].scale}`),
        id === 'control-room' ? h('span', { class: 'dnote' }, 'CONTROL ROOM') : null))),
      h('div', { class: 'setsrc' },
        own ? h('button', { class: 'mini', title: `Back to the default (${def})`, onclick: () => { Q.setDensity(null); redraw(true); } }, 'DEFAULT')
          : h('span', { class: 'tag dim', title: `Default here: ${def}` }, 'DEFAULT')));
  }

  // This browser only (localStorage qlx.clock): 12H (default) or 24H for the top-bar and full-screen clocks.
  function clockRow() {
    const on = Q.clock24();
    return h('div', { class: 'setrow' },
      h('div', { class: 'setlab' }, h('b', {}, 'CLOCK'), h('span', { class: 'dim' }, 'Top bar and full screen')),
      h('div', { class: 'seg', role: 'group', 'aria-label': 'Clock' }, [[false, '12H'], [true, '24H']].map(([v, l]) => h('button', {
        class: on === v ? 'sel' : '', 'aria-pressed': String(on === v), onclick: () => { if (on !== v) { Q.setClock24(v); redraw(true); } },
      }, l))),
      h('div', { class: 'setsrc' }, h('span', { class: 'tag dim', title: 'Set in this browser only' }, 'BROWSER')));
  }

  // This browser only (localStorage qlx.rail): FULL or SHORT setup rail on every page.
  function railRow() {
    const on = Q.railShort();
    return h('div', { class: 'setrow' },
      h('div', { class: 'setlab' }, h('b', {}, 'RAIL'), h('span', { class: 'dim' }, 'Setup pages, all or none')),
      h('div', { class: 'seg', role: 'group', 'aria-label': 'Rail' }, [[false, 'FULL'], [true, 'SHORT']].map(([v, l]) => h('button', {
        class: on === v ? 'sel' : '', 'aria-pressed': String(on === v), onclick: () => { if (on !== v) { Q.setRailShort(v); redraw(true); } },
      }, l))),
      h('div', { class: 'setsrc' }, h('span', { class: 'tag dim', title: 'Set in this browser only' }, 'BROWSER')));
  }

  // This tablet only: no default, so it never follows one.
  function operatorRow() {
    const input = h('input', { type: 'text', class: 'm', maxlength: 40, autocomplete: 'off', placeholder: 'LX1 OR A NAME', value: Q.operator(), 'aria-label': 'Operator name' });
    const save = () => { if (input.value.trim() !== Q.operator()) { Q.setOperator(input.value); redraw(true); } };
    input.addEventListener('change', save);
    input.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); input.blur(); } });
    return h('div', { class: 'setrow' },
      h('div', { class: 'setlab' }, h('b', {}, 'OPERATOR NAME'), h('span', { class: 'dim' }, 'This tablet in DIAGNOSTICS > TRIGGER LOG')),
      input,
      h('div', { class: 'setsrc' }, h('span', { class: 'tag dim', title: 'Set on this tablet only' }, 'TABLET')));
  }

  // Server defaults for every tablet (<show>.settings.json). Changes need the Setup PIN.
  function defaultsPanel(rows, title = 'TABLET DEFAULTS') {
    const locked = !Q.setupOk;
    const pin = h('input', { type: 'password', class: 'm', inputmode: 'numeric', autocomplete: 'off', placeholder: 'SETUP PIN', 'aria-label': 'Setup PIN' });
    const go = async () => {
      const r = await Q.unlock(pin.value);
      if (!r.ok) { pin.value = ''; Q.toast(r.message || 'WRONG PIN', true); pin.focus(); }
    };
    pin.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); go(); } });
    return h('div', { class: 'panel setpanel' },
      h('div', { class: 'hd' }, title, h('span', { class: 'r dim m' }, 'EVERY TABLET')),
      h('p', { class: 'dim m' }, 'On this QLX (SHOW.settings.json). A browser\'s own value wins.'),
      locked ? h('div', { class: 'row setlock' }, pin, h('button', { class: 'on', onclick: go }, 'UNLOCK SETUP')) : null,
      ...rows.map(row => {
        const value = Q.appSettings[row.key], def = Q.appSettingDefs?.[row.key]?.default;
        return setrow(row.label, row.hint, control(row, value, v => setApp(row.key, v), locked),
          !locked && def != null && value !== def
            ? h('button', { class: 'mini', title: `Back to ${sayValue(row, def)}`, onclick: () => setApp(row.key, null) }, 'BUILT-IN')
            : h('span', { class: 'tag dim', title: 'The built-in value' }, 'BUILT-IN'));
      }));
  }

  // ---- SETUP > SYSTEM > MACHINE > SERVER (desktop app only) ----
  // Which QLX this app opens: a server on the network (the failover pair) or this PC's own engine. Kept by the
  // shell in server.json (desktop/README.md). Not part of the show or the pair: it is this app's. TEST asks the server for its version; CONNECT keeps it and restarts the app.
  const shellCall = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args);
  let serverState = null; // { server, version, note, bad, busy }
  async function loadServer() {
    if (!Q.desktopShell || !window.__TAURI_INTERNALS__?.invoke) return;
    try { const i = await shellCall('server_info'); serverState = { ...(serverState || {}), server: i.server || null, version: i.version }; }
    catch (e) { serverState = { ...(serverState || {}), note: String(e), bad: true }; }
  }
  function serverPanel() {
    if (!Q.desktopShell || !serverState) return null;
    const st = serverState, input = h('input', { type: 'text', style: { width: '100%', maxWidth: '420px' }, placeholder: '10.0.0.140:8080', spellcheck: 'false', autocomplete: 'off', value: st.draft ?? (st.server ? st.server.replace(/\/$/, '') : '') });
    const say = (note, bad = false, busy = false) => { Object.assign(st, { note, bad, busy, draft: input.value }); Q.render(true); };
    const run = async (kind, target) => {
      const label = target.trim() ? target.trim() : 'THIS PC';
      say(kind === 'test' ? `TESTING ${label}…` : `CHECKING ${label}…`, false, true);
      try {
        const ver = await shellCall('test_server', { server: target }); // refuses a server that doesn't answer like a QLX
        const v = /^\d/.test(ver) ? `v${ver}` : ver;
        if (kind === 'test') return say(`${label} ANSWERS · ${v}`);
        // Nothing is kept and the app does not restart until this is confirmed.
        const diff = /^\d/.test(ver) && st.version && ver !== st.version;
        Object.assign(st, { confirm: { target, label, ver: v, diff }, note: null, busy: false, draft: input.value });
        Q.render(true);
      } catch (e) { say(String(e), true); }
    };
    const doConnect = async () => {
      const c = st.confirm; st.confirm = null;
      say(`RESTARTING ON ${c.label}…`, false, true);
      try { await shellCall('connect_server', { server: c.target }); } catch (e) { say(String(e), true); }
    };
    const cancel = () => { st.confirm = null; st.note = null; Q.render(true); };
    const dis = st.busy ? { disabled: 'disabled' } : {};
    input.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); if (input.value.trim()) run('connect', input.value); } });
    if (st.confirm) {
      const c = st.confirm;
      return h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'SERVER', h('span', { class: 'r dim m' }, 'THIS APP')),
        h('div', { class: 'm', style: { marginTop: '10px' } }, `${c.label} ANSWERS · ${c.ver}`),
        c.diff ? h('div', { class: 'warn m', style: { marginTop: '6px' } }, `VERSION DIFFERS · THIS APP v${st.version}`) : null,
        h('div', { class: 'm', style: { marginTop: '6px' } }, 'APP RESTARTS AND OPENS IT. THIS WINDOW CLOSES.'),
        h('div', { class: 'row', style: { marginTop: '10px' } },
          h('button', { class: 'on', onclick: doConnect }, 'RESTART'),
          h('button', { onclick: cancel }, 'CANCEL')));
    }
    return h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'SERVER', h('span', { class: 'r dim m' }, 'THIS APP')),
      kv([['OPENS', st.server ? st.server.replace(/\/$/, '') : 'THIS PC'], ['APP', st.version ? `v${st.version}` : null]]),
      h('div', { class: 'row', style: { marginTop: '10px' } }, input),
      h('div', { class: 'row', style: { marginTop: '10px' } },
        h('button', { class: 'on', ...dis, onclick: () => (input.value.trim() ? run('connect', input.value) : say('TYPE THE SERVER ADDRESS', true)) }, 'CONNECT'),
        h('button', { ...dis, onclick: () => (input.value.trim() ? run('test', input.value) : say('TYPE THE SERVER ADDRESS', true)) }, 'TEST'),
        h('button', { ...dis, onclick: () => run('connect', 'local') }, 'THIS PC')),
      st.note ? h('div', { class: st.bad ? 'warn m' : 'dim m', style: { marginTop: '8px' } }, st.note) : null);
  }

  // ---- SETUP > SYSTEM > MACHINE ----
  let machine = null;
  async function loadMachine() {
    const [about, who, outs, locs] = await Promise.all([
      Q.call('GET', '/api/about'), Q.call('GET', '/api/setup/whoami'),
      Q.call('GET', '/api/outputs').catch(() => ({})), Q.call('GET', '/api/locations/config').catch(() => ({})),
    ]);
    machine = { about, who, outFile: outs?.file || null, locFile: locs?.file || null };
    await loadServer();
  }
  // OVERRIDE PIN: a second way into SETUP when the Setup PIN is lost. Typed twice, hidden; a slip here would only
  // be found when it was needed.
  async function overridePin(remove) {
    let pin = '';
    if (remove) { if (!await Q.confirm('REMOVE THE OVERRIDE PIN?', 'REMOVE', true)) return; }
    else {
      const hidden = { type: 'password', autocomplete: 'new-password', 'data-1p-ignore': '', 'data-lpignore': 'true', 'data-bwignore': 'true' };
      pin = await Q.prompt('NEW OVERRIDE PIN (4 TO 12 CHARACTERS):', '', hidden); if (!pin) return;
      const again = await Q.prompt('TYPE THE OVERRIDE PIN AGAIN:', '', hidden); if (again == null) return;
      if (again !== pin) return Q.toast('THE TWO DO NOT MATCH: NOT SET', true);
    }
    const r = await Q.call('POST', '/api/setup/override', { pin });
    Q.actionResult('OVERRIDE PIN', r);
    Q.toast(r.message || 'NOT SAVED', !r.ok);
    if (r.ok) { await loadMachine(); redraw(true); }
  }
  const kv = rows => h('div', { class: 'kv' }, ...rows.filter(r => r && r[1] != null && r[1] !== '').flatMap(([k, v]) => [h('span', {}, k), h('b', {}, String(v))]));
  function machinePanels() {
    if (!machine) return [h('div', { class: 'dim m' }, 'LOADING')];
    const a = machine.about || {}, p = a.ports || {}, t = a.https, on = v => (v ? v : 'OFF');
    const showFile = a.show?.file || '';
    const base = showFile.replace(/(\.qlx)?\.json$/i, '');
    const go = id => h('button', { onclick: () => Q.go(id) }, id === 'outputs' ? 'OUTPUTS' : id === 'pair' ? 'FAILOVER' : 'STORAGE');
    const files = [
      ['SHOW FILE', showFile || '—', 'SHOW'],
      ['TABLET DEFAULTS', base ? `${base}.settings.json` : 'SHOW.settings.json', 'MACHINE'],
      ['SETUP PIN, KIOSK KEYS', base ? `${base}.access.json` : 'SHOW.access.json', 'MACHINE'],
      ['PAIR', base ? `${base}.pair.json` : 'SHOW.pair.json', 'PAIR'],
      ['OUTPUTS', machine.outFile || 'outputs.json', 'OUTPUTS'],
      ['LOCATIONS', machine.locFile || 'locations.json', 'LOCATIONS'],
      ['HTTPS CA', t ? (t.own ? 'OWN CERTIFICATE (--cert, --key)' : '~/QLX/tls or --tls-dir') : 'OFF', 'MACHINE'],
    ];
    return [
      serverPanel(),
      Q.account.admin(),
      h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'SETUP PIN'),
        kv([['PIN', machine.who?.open ? 'NONE IN THE DEMO' : machine.who?.pinSet ? 'SET' : 'NOT SET'], ['OVERRIDE PIN', machine.who?.open ? '' : machine.who?.override ? 'SET' : 'NOT SET'], ['THIS BROWSER', Q.setupOk ? 'UNLOCKED' : 'LOCKED'], ['GUARDS', 'SHOW AND SYSTEM PAGES, TABLET DEFAULTS, SHOW FILE']]),
        h('div', { class: 'row', style: { marginTop: '10px', gap: '8px', flexWrap: 'wrap' } },
          Q.setupOk && machine.who?.pinSet ? h('button', { onclick: async () => {
            const old = await Q.prompt('CURRENT PIN:'); if (old == null) return;
            const next = await Q.prompt('NEW PIN (4 TO 12):'); if (next == null) return;
            const r = await Q.call('POST', '/api/setup/pin', { old, new: next });
            Q.feedback(`SETUP PIN · ${r.ok ? 'CHANGED' : 'NOT CHANGED'}`, !r.ok);
            Q.toast(r.message || (r.ok ? 'PIN CHANGED' : 'NOT DONE'), !r.ok);
          } },'CHANGE PIN…') : null,
          Q.setupOk && machine.who?.pinSet ? h('button', { title: 'A second way into SETUP if the Setup PIN is lost', onclick: () => overridePin(false) }, machine.who?.override ? 'CHANGE OVERRIDE PIN…' : 'SET OVERRIDE PIN…') : null,
          Q.setupOk && machine.who?.override ? h('button', { onclick: () => overridePin(true) }, 'REMOVE OVERRIDE PIN') : null,
          Q.setupOk && !machine.who?.open ? h('button', { onclick: () => Q.lock() }, 'LOCK') : null)),
      h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'NETWORK'),
        kv([['HOST', a.host], ['HTTP', p.http], ['HTTPS', on(p.https)], ['ROSSTALK TCP', on(p.rosstalk)], ['CLOSURES UDP', on(p.closures)], ['OSC UDP', on(p.osc)], ['sACN', a.sacn ? 'ON' : 'OFF'], ['TSL', a.tsl ? 'ON' : 'OFF']]),
        h('p', { class: 'dim m' }, 'Listen address and ports: start options (--host, --port, --https-port). Output adapters: OUTPUTS.'),
        h('div', { class: 'row' }, go('outputs'), go('pair'), go('locations'))),
      h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'HTTPS'),
        kv([['HTTPS', t ? (t.port ? `PORT ${t.port}` : `OFF: ${U(t.error)}`) : 'OFF (--no-https)'],
          ['CERTIFICATE', t ? (t.own ? `OWN: ${t.ca}` : t.ca) : null], ['CA SHA-256', t?.fingerprint], ['NAMES', t?.names?.join(', ')],
          ['NOT COVERED', t?.outside?.length ? t.outside.join(', ') : null]]),
        t?.fingerprint && t.port ? h('div', { class: 'row', style: { marginTop: '10px' } }, h('a', { class: 'btn', href: '/qlx-ca.crt', download: 'qlx-ca.crt' }, 'CA CERTIFICATE')) : null),
      defaultsPanel(USER_ROWS),
      defaultsPanel(SYS_ROWS, 'LOOK CHANGE'),
      h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'FILES', h('span', { class: 'r dim m' }, 'NOT IN THE SHOW')),
        h('table', { class: 't' }, h('tr', {}, ['SETTING', 'FILE'].map(x => h('th', {}, x))),
          files.filter(([, , pg]) => pg !== 'SHOW').map(([k, f]) => h('tr', {}, h('td', {}, k), h('td', { class: 'dim m locwhere' }, f)))),
        h('div', { class: 'row', style: { marginTop: '10px' } }, h('button', { onclick: () => Q.go('paths') }, 'ALL PATHS'))),
    ];
  }

  // ---- SETUP > SYSTEM > PATHS ----
  let paths = null;
  const loadPaths = async () => { paths = await Q.call('GET', '/api/paths'); };
  const fmtBytes = n => (n == null ? '' : n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`);
  const copyPath = async p => { try { await navigator.clipboard.writeText(p); Q.toast('PATH COPIED'); } catch { Q.toast(p); } };
  const movePath = async (row, reset = false) => {
    if (!Q.setupOk) { Q.toast('SETUP PIN', true); return; }
    const to = reset ? null : await Q.prompt(`MOVE ${row.label}. NEW ${row.kind === 'folder' ? 'FOLDER' : 'FILE'} (FULL PATH, OR FROM THE SHOW FOLDER):`, row.path);
    if (!reset && (to == null || to === row.path)) return;
    let r = await Q.call('POST', '/api/paths', reset ? { id: row.id, reset: true } : { id: row.id, path: to });
    if (!r.ok && r.exists && await Q.confirm(r.message, 'REPLACE', true)) r = await Q.call('POST', '/api/paths', { id: row.id, path: to, overwrite: true });
    Q.actionResult(`PATHS · ${row.label}`, r);
    if (!r.ok) { Q.toast(r.message || 'NOT MOVED', true); return; }
    Q.toast(r.message); await loadPaths(); redraw(true);
  };
  function pathsPanels() {
    if (!paths) return [h('div', { class: 'dim m' }, 'LOADING')];
    if (!paths.ok) return [h('div', { class: 'warn m' }, U(paths.message || 'CAN\'T READ PATHS'))];
    const row = x => h('tr', { class: x.movable ? 'movable' : '' },
      h('td', {}, h('div', {}, x.label), h('div', { class: 'dim m' }, `${x.scope} · ${x.kind === 'folder' ? 'FOLDER' : 'FILE'}`)),
      h('td', { class: 'm ppath' }, h('div', { class: 'sel' }, x.path),
        x.note ? h('div', { class: 'dim' }, x.note) : null,
        !x.movable && x.why ? h('div', { class: 'dim' }, `FIXED: ${x.why}`) : null,
        x.source === 'MOVED' ? h('div', { class: 'dim' }, `MOVED · DEFAULT ${x.default}`) : null),
      h('td', { class: 'dim m' }, x.exists ? (x.size != null ? fmtBytes(x.size) : 'FOLDER') : 'NOT MADE YET'),
      h('td', { class: 'acts pacts' },
        h('button', { onclick: () => copyPath(x.path) }, 'COPY PATH'),
        paths.openFolder ? h('button', { disabled: !x.exists && x.kind === 'folder', onclick: async () => { const r = await Q.call('POST', '/api/paths/open', { id: x.id }); Q.toast(r.message, !r.ok); } }, 'OPEN FOLDER') : null,
        x.movable ? h('button', { disabled: !Q.setupOk, title: Q.setupOk ? '' : 'SETUP PIN', onclick: () => movePath(x) }, 'MOVE…') : null,
        x.movable && x.source === 'MOVED' ? h('button', { disabled: !Q.setupOk, onclick: () => movePath(x, true) }, 'DEFAULT') : null));
    return [
      h('div', { class: 'panel setpanel wide' }, h('div', { class: 'hd' }, 'PATHS', h('span', { class: 'r dim m' }, 'EVERY FILE QLX WRITES')),
        h('p', { class: 'dim m' }, `MOVES: ${paths.file}. START OPTIONS WIN. MOVE NEEDS THE SETUP PIN.${paths.openFolder ? '' : ' OPEN FOLDER: ONLY IN A BROWSER ON THE QLX MACHINE.'}`),
        h('table', { class: 't pathtab' }, h('tr', {}, ['FILE', 'PATH', 'SIZE', ''].map(x => h('th', {}, x))), paths.rows.map(row))),
    ];
  }

  // ---- TOOLS > LABS > TALENT FROM EOS ----
  // One cue list per person in an Eos show: the cue is a whole-rig snapshot. The server measures each person against a
  // baseline and averages the difference over the Eos groups given for each role (key, fill, back, side) into the trims
  // TALENT keeps. Nothing is written until APPLY, which uses the ordinary `config talent` command (one UNDO step).
  const ROLE_IDS = ['key', 'fill', 'back', 'side'];
  let eosT = null; // { name, data, res, lists: Set, ticks: Set, roles: {key: '1, 2'}, baseline, busy }
  const readB64 = file => new Promise((ok, bad) => { const r = new FileReader(); r.onload = () => ok(String(r.result).replace(/^data:[^,]*,/, '')); r.onerror = () => bad(r.error); r.readAsDataURL(file); });
  const idList = text => String(text || '').split(/[\s,]+/).filter(Boolean);
  async function eosTalentRead(first) {
    const E = eosT; if (!E) return;
    E.busy = true; redraw(true);
    const options = first ? {} : { lists: [...E.lists], baseline: E.baseline, roles: Object.fromEntries(ROLE_IDS.map(r => [r, idList(E.roles[r])])) };
    const r = await Q.call('POST', '/api/labs/eos-talent', { name: E.name, data: E.data, options });
    E.busy = false;
    if (!r.ok) { Q.toast(r.message || 'CAN\'T READ THAT FILE', true); if (first) eosT = null; return redraw(true); }
    E.res = r;
    if (first) {
      E.lists = new Set(r.picked); E.baseline = 'median';
      E.roles = Object.fromEntries(ROLE_IDS.map(k => [k, (r.roles[k] || []).join(', ')]));
    }
    // First read: tick the people in the picked lists who have levels. After that the ticks are the user's.
    if (first) E.ticks = new Set(r.people.filter(p => E.lists.has(p.list) && p.levels > 0).map(p => p.id));
    redraw(true);
  }
  async function eosTalentFile(file) {
    if (!file) return;
    eosT = { name: file.name, data: await readB64(file), res: null, lists: new Set(), ticks: new Set(), roles: {}, baseline: 'median', busy: true };
    await eosTalentRead(true);
  }
  async function eosTalentApply() {
    const E = eosT, rows = E.res.people.filter(p => E.ticks.has(p.id) && E.lists.has(p.list));
    if (!rows.length) return Q.toast('TICK PEOPLE FIRST', true);
    const have = Q.show?.talent || {};
    const upd = rows.filter(p => have[p.id]).length;
    if (!await Q.confirm(`${rows.length} PEOPLE (${rows.length - upd} NEW, ${upd} UPDATED: TRIMS ONLY). ONE UNDO STEP.`, 'APPLY')) return;
    const cmds = rows.map(p => ({ op: 'config', section: 'talent', key: p.id, value: { ...(have[p.id] || {}), name: have[p.id]?.name || p.name, trims: { ...(have[p.id]?.trims || {}), ...p.trims } } }));
    const r = await Q.send(cmds);
    Q.actionResult('TALENT FROM EOS', r);
    if (r.ok) { Q.toast(`TALENT: ${rows.length} FROM ${U(E.name)}`); eosT = null; redraw(true); }
  }
  function eosTalentPanel() {
    const E = eosT, R = E?.res;
    const head = h('div', { class: 'hd' }, 'TALENT FROM EOS', h('span', { class: 'r dim m' }, R ? U(`${R.title || E.name} · ${R.baseline}`) : 'EOS ASCII (.ASC)'));
    const pick = h('input', { type: 'file', accept: '.asc,.txt,text/plain', hidden: true, onchange: e => eosTalentFile(e.target.files[0]) });
    const open = h('button', { disabled: !Q.setupOk || E?.busy, title: Q.setupOk ? '' : 'SETUP PIN', onclick: () => pick.click() }, E?.busy ? 'READING…' : R ? 'OTHER FILE…' : 'CHOOSE FILE…');
    if (!R) return h('div', { class: 'panel setpanel wide' }, head,
      h('p', { class: 'dim m' }, 'One cue list per person in an Eos show becomes TALENT trims. Measured against the median of the people picked, or one cue.'),
      h('div', { class: 'setrow' }, open, pick));
    const again = () => eosTalentRead(false);
    const groupName = id => R.groups.find(g => g.id === id)?.label || '?';
    const roleRow = r => h('div', { class: 'setrow' }, h('div', { class: 'setlab' }, h('b', {}, U(r)), h('span', { class: 'dim' }, idList(E.roles[r]).map(id => `${id} ${U(groupName(id))}`).join(' · ') || 'NO GROUP: NOT SET')),
      h('input', { type: 'text', value: E.roles[r], size: 14, 'aria-label': `Eos groups for ${r}`, onchange: ev => { E.roles[r] = ev.target.value; again(); } }));
    const listRows = R.lists.filter(l => l.kind !== 'empty').map(l => h('tr', { class: l.kind === 'talent' ? '' : 'dim' },
      h('td', {}, h('input', { type: 'checkbox', checked: E.lists.has(l.id), 'aria-label': `List ${l.id}`, onchange: ev => { for (const p of R.people.filter(x => x.list === l.id)) { if (ev.target.checked && p.levels > 0) E.ticks.add(p.id); else if (!ev.target.checked) E.ticks.delete(p.id); } if (ev.target.checked) E.lists.add(l.id); else E.lists.delete(l.id); again(); } })),
      h('td', { class: 'm' }, l.id), h('td', {}, U(l.label)), h('td', { class: 'm' }, l.cues), h('td', { class: 'm' }, U(l.kind))));
    const people = R.people.filter(p => E.lists.has(p.list));
    const personRows = people.map(p => h('tr', {},
      h('td', {}, h('input', { type: 'checkbox', checked: E.ticks.has(p.id), 'aria-label': p.name, onchange: ev => { if (ev.target.checked) E.ticks.add(p.id); else E.ticks.delete(p.id); redraw(true); } })),
      h('td', {}, U(p.name)), h('td', { class: 'm dim' }, `${p.list}/${p.cue}`),
      ...ROLE_IDS.map(r => h('td', { class: 'm' }, p.trims[r] == null ? '' : (p.trims[r] > 0 ? '+' : '') + p.trims[r])),
      h('td', { class: 'm dim', title: 'Share of this cue\'s difference from the baseline that sits inside the role groups' }, p.captured == null ? 'NO LEVELS' : `${p.captured}%`),
      h('td', { class: 'm dim' }, p.exists ? 'UPDATE' : 'NEW')));
    const nTick = people.filter(p => E.ticks.has(p.id)).length;
    return h('div', { class: 'panel setpanel wide' }, head,
      h('p', { class: 'dim m' }, 'TRIM = MEAN POINTS ABOVE THE BASELINE ON THE ROLE\'S GROUPS. SHARE = HOW MUCH OF THE CUE\'S DIFFERENCE THE ROLES COVER; THE REST (CHAIRS, SETS, TRAFFIC) IS NOT KEPT.'),
      h('div', { class: 'setrow' }, h('div', { class: 'setlab' }, h('b', {}, 'BASELINE'), h('span', { class: 'dim' }, 'TRIM 0 = THIS LOOK')),
        h('select', { 'aria-label': 'Baseline', onchange: ev => { E.baseline = ev.target.value; again(); } },
          h('option', { value: 'median', selected: E.baseline === 'median' }, 'MEDIAN OF PICKED PEOPLE'),
          ...R.baselines.map(b => h('option', { value: b.key, selected: E.baseline === b.key }, `CUE ${b.key} ${U(b.label)}`)))),
      ...ROLE_IDS.map(roleRow),
      h('table', { class: 't' }, h('tr', {}, ['USE', 'LIST', 'LABEL', 'CUES', 'KIND'].map(x => h('th', {}, x))), listRows),
      h('table', { class: 't' }, h('tr', {}, ['', 'PERSON', 'CUE', ...ROLE_IDS.map(U), 'SHARE', ''].map(x => h('th', {}, x))), personRows),
      h('div', { class: 'setrow' }, open, pick,
        h('button', { class: 'go', disabled: !nTick || E.busy, onclick: eosTalentApply }, `APPLY ${nTick}`),
        h('button', { onclick: () => { eosT = null; redraw(true); } }, 'CLOSE')));
  }

  // CAPTURES (LABS): what the sACN page's REC saved. Recording happens on the sACN page; docs/design/capture.md.
  const caps = { list: null, at: 0 };
  const play = { st: null, msg: '', fade: '1' };
  async function playPost(body) {
    const r = await fetch('/api/player', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) }).then(x => x.json()).catch(() => ({ ok: false, message: 'NO ANSWER' }));
    play.st = r; play.msg = r.message || ''; redraw(true);
  }
  function capsLoad() {
    if (Date.now() - caps.at < 1500) return;
    caps.at = Date.now();
    fetch('/api/player').then(r => r.json()).then(r => { const k = JSON.stringify([r.loaded?.id, r.loaded?.at, r.loaded?.out]); if (k !== play.k) { play.k = k; play.st = r; redraw(true); } }).catch(() => {});
    fetch('/api/capture').then(r => r.json()).then(r => { const k = JSON.stringify(r.captures); if (k !== caps.k) { caps.k = k; caps.list = r; redraw(true); } }).catch(() => {});
  }
  async function capsDel(id) {
    await fetch('/api/capture', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ op: 'delete', id }) });
    caps.at = 0; caps.k = null; capsLoad();
  }
  function playerPanel() {
    const L = play.st?.loaded;
    const pos = !L ? 'NOTHING LOADED' : L.mode === 'timeline' ? (L.out ? `TIMELINE ${((L.timeline?.ms || 0) / 1000).toFixed(1)} / ${((L.timeline?.durationMs || 0) / 1000).toFixed(1)} S` : 'TIMELINE READY') : `CUE ${L.at || '-'} / ${L.cues}`;
    return h('div', { class: 'panel setpanel' },
      h('div', { class: 'hd' }, 'PLAYER', h('span', { class: 'r dim m' }, L?.out ? 'OUTPUT LIVE' : 'SILENT')),
      setrow(L ? L.name : 'LOAD A CAPTURE', pos, h('span', {}, h('button', { onclick: () => playPost({ op: 'back' }), disabled: !L }, 'BACK'), ' ',
        h('button', { onclick: () => playPost({ op: 'go', fade: Number(play.fade) }), disabled: !L }, 'GO'), ' ', h('button', { onclick: () => playPost({ op: 'release' }), disabled: !L }, 'RELEASE')), h('span', { class: 'tag dim' }, 'LAB')),
      setrow('FADE S', 'GO fade. BACK is 1 S.', h('input', { value: play.fade, size: 4, inputmode: 'decimal', oninput: e => { play.fade = e.target.value; } })),
      play.msg ? h('div', { class: 'dim m' }, play.msg) : null,
      h('div', { class: 'dim m' }, 'While live, it replaces the look engine on the universes it holds. Only universes in the show are sent. This machine only: the peer does not follow.'));
  }
  function capsPanel() {
    capsLoad();
    const l = caps.list?.captures || [];
    return h('div', { class: 'panel setpanel' },
      h('div', { class: 'hd' }, 'CAPTURES', h('span', { class: 'r dim m' }, `${l.length}`)),
      setrow('RECORD', 'sACN stream to cues: SNAPSHOT, STEP, TIMELINE.', h('a', { class: 'btn', href: '/sacn/' }, 'OPEN SACN'), h('span', { class: 'tag dim' }, 'LAB')),
      ...l.map(c => setrow(c.name, `${c.mode.toUpperCase()} U${(c.universes || []).join(',')} ${c.mode === 'timeline' ? c.events + ' EV' : c.cues + ' CUE'}`,
        h('span', {}, h('button', { onclick: () => playPost({ op: 'load', id: c.id }) }, 'LOAD'), ' ', h('a', { class: 'btn', href: `/api/capture?id=${c.id}`, download: `${c.name}.json` }, 'JSON'), ' ', h('button', { onclick: () => capsDel(c.id) }, 'DEL')))));
  }

  // ---- TOOLS > LABS ----
  function labsPanels() {
    return [
      h('div', { class: 'panel setpanel' },
        h('div', { class: 'hd' }, 'LABS', h('span', { class: 'r dim m' }, 'THIS BROWSER')),
        h('p', { class: 'dim m' }, 'Test tweaks. May change or go.'),
        ...userRows(LAB_ROWS)),
      defaultsPanel(LAB_ROWS, 'LABS DEFAULTS'),
      eosTalentPanel(),
      playerPanel(),
      capsPanel(),
      Q.devNotesPanel?.(),
      h('div', { class: 'panel setpanel' },
        h('div', { class: 'hd' }, 'SIMULATORS'),
        setrow('REDUNDANCY', 'A/B handover drill. Simulation only: no peer, no DMX. Real failover: SYSTEM > FAILOVER.',
          h('button', { onclick: () => Q.go('redundancy') }, 'OPEN'), h('span', { class: 'tag dim' }, 'SIM'))),
    ];
  }

  // One drawer for the three pages. Draw only when something shown changed, never under a slider being dragged.
  const pages = {
    settings: () => [userPanel(), Q.account.mine()],
    machine: machinePanels,
    paths: pathsPanels,
    labs: labsPanels,
  };
  let rootEl = null, which = null, sig = '';
  function redraw(force = false) {
    if (!rootEl) return;
    const next = JSON.stringify([which, Q.setupOk, Q.auth, Q.appSettings, Q.appSettingDefs, [...USER_ROWS, ...LAB_ROWS].map(r => [userValue(r.key), Q.userPrefSet(r.key)]), Q.operator(), Q.clock24(), Q.density(), Q.densitySet(), !!machine, !!paths]);
    if (!force && next === sig) return;
    if (!force && rootEl.contains(document.activeElement) && document.activeElement.tagName === 'INPUT') return;
    sig = next;
    // MACHINE and LABS: panels of mixed height in columns (no gaps under the short ones); one-panel pages stay a grid.
    const cols = which === 'machine' || which === 'labs';
    rootEl.replaceChildren(h('div', { class: 'pad setpage' }, h('div', { class: `setgrid${cols ? ' setcols' : ''}` }, ...pages[which]().filter(Boolean))));
  }
  Q.labsRedraw = () => { if (which === 'labs') redraw(true); };
  for (const id of Object.keys(pages)) {
    Q.addPage(id, {
      mount(root) {
        rootEl = root; which = id; sig = '';
        Q.account.redrawWith(redraw); Q.account.refresh().then(() => redraw(true));
        redraw(true);
        Q.loadAppSettings().then(() => redraw());
        if (id === 'machine') { machine = null; loadMachine().then(() => redraw(true)); }
        if (id === 'paths') { paths = null; loadPaths().then(() => redraw(true)); }
      },
      leave() { rootEl = null; },
      render() { redraw(); },
    });
  }
})();
