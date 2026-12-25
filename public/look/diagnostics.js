// Read-only diagnostics use the panel's show/state and the existing monitor and health endpoints.
(() => {
  const Q = window.QLX;
  const { h } = Q;
  // PROFILE moved to PATCH > NATIVE PATCH REVIEW > PROFILE REPORT… (AC, Dec 14).
  const TABS = [['overview', 'Overview'], ['sacn', 'sACN'], ['log', 'Trigger Log']];
  const REFRESH_MS = 2000;
  const EMPTY = '—';
  let workspace, renderOverview, stopRefresh, activeTab = 0;

  const head = labels => h('thead', {}, h('tr', {}, labels.map(label => h('th', { scope: 'col' }, label))));
  const cell = (value, className) => h('td', { class: className }, value);
  const tag = (text, kind) => h('span', { class: `tag ${kind}` }, text);
  const text = (value, className) => h('div', { class: className }, value);
  const panel = (label, ...contents) => h('section', { class: 'panel' }, h('h2', { class: 'hd' }, label), ...contents);
  const upper = value => String(value ?? '').toUpperCase();
  const lastSeen = at => at ? `${Math.max(0, Math.round((Date.now() - at) / 1000))} s ago` : 'never';
  const exportLink = (href, label, title) => h('a', { class: 'btn', href, download: '', title, onclick: e => {
    e.preventDefault();
    const kind = /format=csv/.test(href) ? 'text/csv' : 'application/json';
    Q.files.save({ what: label, name: 'export', url: href, type: kind });
  } }, label);
  const tools = (...items) => h('div', { class: 'row diag-tools' }, ...items);
  const spaceName = id => Q.show.spaces.find(space => space.id === id)?.name || upper(id);

  // Only poll the open tab. A slow or aborted response cannot repaint a different tab.
  function poll(path, onData, onError) {
    const request = new AbortController();
    let timer;
    async function refresh() {
      try {
        const response = await fetch(path, { signal: request.signal, cache: 'no-store' });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const data = await response.json();
        if (!request.signal.aborted) onData(data);
      } catch {
        if (!request.signal.aborted) onError();
      } finally {
        if (!request.signal.aborted) timer = setTimeout(refresh, REFRESH_MS);
      }
    }
    refresh();
    return () => { request.abort(); clearTimeout(timer); };
  }

  function overview(host) {
    const rows = h('tbody');
    const spaces = panel('Spaces', h('div', { class: 'diag-scroll' }, h('table', { class: 't', 'aria-label': 'Spaces' },
      head(['Space', 'Look', 'Air', 'Safety', 'GM', 'Overlays', 'FX', 'Programmer / Manual']), rows)));
    const output = h('div'), inputs = h('div'), tally = h('div'), show = h('div'), link = h('div');
    const status = h('div', { class: 'diag-note dim', role: 'status' }, 'LOADING HEALTH…');
    const onAirBanner = h('div', { class: 'diag-onair', role: 'status', 'aria-live': 'polite' });
    onAirBanner.hidden = true;
    host.append(h('div', { class: 'pad diag-overview' },
      tools(exportLink('/api/diagnostics/export?part=overview', 'EXPORT', 'Save health, spaces and warnings as JSON')),
      status, onAirBanner, spaces,
      h('div', { class: 'diag-health' }, panel('sACN Output', output), panel('Inputs', inputs), panel('TSL Tally', tally), panel('Show', show), panel('This Browser · Link Log', link))));
    let health, prevShow, prevSpaces;

    function renderHealth() {
      const { sacn, tsl } = health || {};
      output.replaceChildren(...(!sacn ? [text(EMPTY, 'dim')] : sacn.disabled ? [text('OUTPUT OFF', 'dim')] : [
        tag(sacn.errors ? 'OUTPUT ERRORS' : 'SENDING', sacn.errors ? 'air' : 'live'),
        text(`${sacn.rateHz} fps · Universes ${sacn.universes.join(', ') || EMPTY}`),
        text(`${sacn.frames} frames · ${sacn.packets} packets · ${sacn.errors} errors`),
        ...(sacn.lastError ? [text(sacn.lastError, 'diag-error')] : []),
      ]));
      inputs.replaceChildren(...(!health ? [text(EMPTY, 'dim')] : [
        ...[['RossTalk', health.rosstalk], ['Closures', health.closures], ['OSC', health.osc]].map(([label, input]) => h('div', {},
          h('b', {}, label), input ? ` ${input.port} · ` : ' · ',
          input ? tag(input.listening ? 'LISTENING' : 'NOT LISTENING', input.listening ? 'live' : 'air') : h('span', { class: 'dim' }, 'OFF'),
          input ? text(`Last ${lastSeen(input.last)}${input.lastText ? ` · ${input.lastText}` : ''}${input.clients != null ? ` · ${input.clients} clients` : ''}`, 'dim') : null,
          input?.error ? text(input.error, 'diag-error') : null)),
        text(`${health.clients} panel connections`, 'dim'),
      ]));
      // Every space's tally as QLX holds it, then what TSL is sending for it. On Air shows here with no TSL target.
      const destinations = Object.values(tsl?.destinations || {}), configured = new Set(tsl?.spaces || []);
      const sending = tsl && !tsl.disabled;
      tally.replaceChildren(
        ...(tsl?.disabled ? [text('TSL OUTPUT OFF · TALLY IS QLX ONLY', 'dim')] : []),
        ...Q.show.spaces.map(space => {
          const onAir = !!Q.state?.spaces?.[space.id]?.onAir, dest = destinations.find(d => d.space === space.id);
          const sent = !sending ? null : dest ? tag(dest.ok ? 'SENDING' : 'ERROR', dest.ok ? 'live' : 'air')
            : configured.has(space.id) ? tag('NOT SENT', 'warn') : h('span', { class: 'dim' }, 'NO TSL TARGET');
          return h('div', {}, h('b', {}, space.name), ' ', onAir ? tag('ON AIR', 'air') : h('span', { class: 'dim' }, 'OFF AIR'),
            sent ? [' · ', sent] : null, dest ? text(dest.ok ? dest.text : dest.error, dest.ok ? 'dim' : 'diag-error') : null);
        }),
        ...destinations.filter(d => !d.space && d.error).map(d => text(d.error, 'diag-error')));
      const warnings = Q.show.warnings || [];
      const log = Q.linkLog().slice(-15).reverse();
      link.replaceChildren(...(log.length ? log.map(e => text(`${new Date(e.at).toLocaleString()} · ${e.what}${e.n ? ` ×${e.n}` : ''}`, 'm dim')) : [text(EMPTY, 'dim')]));
      show.replaceChildren(text(health?.showFile || Q.show.name),
        ...(health?.faults ? [text(`${health.faults} engine faults since start · see qlx-faults.log beside the show`, 'diag-warn')] : []),
        ...(warnings.length ? warnings.map(warning => text(warning, 'diag-warn')) :
        [tag('NO WARNINGS', 'live')]));
    }

    renderOverview = () => {
      if (prevShow === Q.show && prevSpaces === Q.state?.spaces) return;
      prevShow = Q.show; prevSpaces = Q.state?.spaces;
      const name = (kind, id) => upper(Q.name(kind, id));
      const onAir = Q.show.spaces.filter(space => prevSpaces?.[space.id]?.onAir).map(space => space.name);
      onAirBanner.hidden = !onAir.length;
      onAirBanner.replaceChildren(...(onAir.length ? [tag('ON AIR', 'air'), h('b', {}, onAir.join(' · ')),
        h('span', { class: 'dim' }, 'Programmer held off stage')] : []));
      rows.replaceChildren(...Q.show.spaces.map(space => {
        const state = prevSpaces?.[space.id];
        const safety = state && [state.safe ? tag('SAFE', 'warn') : null, state.blackout ? tag('BLACKOUT', 'air') : null].filter(Boolean);
        const layers = state && [state.programmer ? `PROG ${state.programmer}${state.onStage ? ' ON STAGE' : ''}` : '',
          state.manual ? `MANUAL ${state.manual}` : ''].filter(Boolean).join(' · ');
        return h('tr', {},
          h('th', { scope: 'row' }, space.name),
          cell(state ? name('look', state.look) : EMPTY),
          cell(state ? (state.onAir ? tag('ON AIR', 'air') : h('span', { class: 'dim' }, 'OFF AIR')) : EMPTY),
          cell(safety?.length ? safety : EMPTY),
          cell(state?.gm != null ? `${state.gm}%` : EMPTY, 'diag-num'),
          cell(state?.overlays?.map(item => `${name('overlay', item.overlay)} ${item.level}%`).join(', ') || EMPTY),
          cell(state?.fx?.map(item => `${name('fx', item.fx)} ${item.hz} Hz`).join(', ') || EMPTY),
          cell(layers || EMPTY));
      }));
      renderHealth();
    };
    renderOverview();
    stopRefresh = poll('/api/health', data => {
      if (!data || !Number.isFinite(data.now)) throw new Error('Invalid health response');
      health = data;
      status.textContent = '';
      renderHealth();
    }, () => { status.textContent = health ? 'HEALTH UNAVAILABLE · LAST KNOWN VALUES' : 'HEALTH UNAVAILABLE'; });
  }

  // DETAIL adds who sent each command (operator, address, mode, space, Setup PIN, device) and the exact time.
  const DETAIL_KEY = 'qlx.diag.log.detail';
  const pad = (n, width = 2) => String(n).padStart(width, '0');
  const exactTime = at => {
    const d = new Date(at);
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
  };
  const deviceLabel = ua => {
    if (!ua) return EMPTY;
    const os = /iPad/.test(ua) ? 'iPad' : /iPhone/.test(ua) ? 'iPhone' : /Android/.test(ua) ? 'Android' : /Windows/.test(ua) ? 'Windows'
      : /Macintosh|Mac OS X/.test(ua) ? 'Mac' : /Linux/.test(ua) ? 'Linux' : '';
    const browser = /Edg\//.test(ua) ? 'Edge' : /Chrome\//.test(ua) ? 'Chrome' : /Firefox\//.test(ua) ? 'Firefox' : /Safari\//.test(ua) ? 'Safari' : '';
    return [os, browser].filter(Boolean).join(' · ') || ua.slice(0, 24);
  };

  function log(host) {
    const status = h('div', { class: 'diag-note dim', role: 'status' }, 'LOADING LOG…');
    const table = h('table', { class: 't log', 'aria-label': 'Trigger Log' });
    let detail = Q.store.get(DETAIL_KEY) === '1', events = null, snapshot;
    const toggle = h('button', { type: 'button', title: 'Show who sent each command and the exact time', onclick: () => {
      detail = !detail;
      Q.store.set(DETAIL_KEY, detail ? '1' : null);
      Q.feedback(`TRIGGER LOG · ${detail ? 'DETAIL' : 'SUMMARY'}`);
      paint();
    } }, 'DETAIL');
    host.append(h('div', { class: 'pad' },
      tools(toggle,
        exportLink('/api/log/export?format=csv', 'EXPORT CSV', 'Every entry still on disk, for a spreadsheet'),
        exportLink('/api/log/export?format=json', 'EXPORT JSON', 'Every entry still on disk, with every field')),
      status, panel('Trigger Log', h('div', { class: 'diag-scroll' }, table))));

    function row(event) {
      const who = event.who;
      const basic = [cell(event.at ? (detail ? exactTime(event.at) : new Date(event.at).toLocaleTimeString()) : EMPTY, detail ? 'diag-num' : ''),
        cell(event.input), cell(event.by, 'dim'), cell(event.line), cell(event.message)];
      const more = !detail ? [] : [cell(who?.operator || EMPTY), cell(who?.ip || EMPTY, 'm'), cell(who?.mode ? upper(who.mode) : EMPTY),
        cell(event.space ? spaceName(event.space) : EMPTY), cell(who?.setup ? tag('PIN', 'warn') : EMPTY),
        h('td', { class: 'dim', title: who?.device || '' }, deviceLabel(who?.device))];
      return h('tr', { class: event.ok ? '' : 'refused' }, ...basic, ...more);
    }
    function paint() {
      toggle.classList.toggle('on', detail);
      toggle.setAttribute('aria-pressed', String(detail));
      table.classList.toggle('detail', detail);
      table.replaceChildren(head(['Time', 'Input', 'From', 'Command', 'Result', ...(detail ? ['Operator', 'IP', 'Mode', 'Space', 'Setup', 'Device'] : [])]),
        h('tbody', {}, ...(events || []).slice().reverse().map(row)));
    }
    paint();
    stopRefresh = poll('/api/log?n=300', data => {
      if (!Array.isArray(data)) throw new Error('Invalid log response');
      status.textContent = '';
      const next = JSON.stringify(data);
      if (snapshot === next) return;
      snapshot = next;
      events = data;
      paint();
    }, () => { status.textContent = snapshot ? 'LOG UNAVAILABLE · LAST KNOWN ENTRIES' : 'LOG UNAVAILABLE'; });
  }

  function clearTab() {
    stopRefresh?.();
    stopRefresh = renderOverview = null;
  }

  let selectTabFn = null;
  Q.addPage('diagnostics', {
    mount(root) {
      const heading = h('h1', { class: 'hd' }, 'Diagnostics');
      const bar = h('div', { class: 'seg', role: 'tablist', 'aria-label': 'Diagnostics' });
      const body = h('div', { id: 'diag-panel', class: 'diag-body', role: 'tabpanel', tabindex: '0' });
      const exportAll = exportLink('/api/diagnostics/export?part=all', 'EXPORT ALL', 'One JSON file: health, spaces, sACN, warnings and the whole trigger log');
      exportAll.classList.add('diag-exportall');
      workspace = h('section', { class: 'diagnostics' }, h('header', { class: 'diag-header' }, heading, bar, exportAll), body);
      root.append(workspace);
      let active;
      const buttons = TABS.map(([id, label], index) => h('button', { type: 'button', role: 'tab', id: `diag-tab-${id}`,
        'aria-controls': body.id, onclick: () => select(index, true), onkeydown: event => {
          const target = { ArrowLeft: (index + TABS.length - 1) % TABS.length, ArrowRight: (index + 1) % TABS.length,
            Home: 0, End: TABS.length - 1 }[event.key];
          if (target == null) return;
          event.preventDefault();
          select(target, true);
          buttons[target].focus();
        } }, label));
      function select(index, announce = false) {
        if (index === active) return;
        active = activeTab = index;
        clearTab();
        body.replaceChildren();
        body.scrollTop = 0;
        body.setAttribute('aria-labelledby', buttons[index].id);
        buttons.forEach((button, n) => {
          button.classList.toggle('sel', n === index);
          button.setAttribute('aria-selected', String(n === index));
          button.tabIndex = n === index ? 0 : -1;
        });
        const [id, label] = TABS[index];
        if (announce) Q.feedback(`DIAGNOSTICS VIEW · ${label}`);
        if (id === 'overview') overview(body);
        else if (id === 'log') log(body);
        else body.append(h('div', { class: 'diag-sacn' },
          tools(exportLink('/api/diagnostics/export?part=sacn', 'EXPORT', 'Save the sACN output stats and monitor snapshot as JSON')),
          h('iframe', { class: 'diag-monitor', src: '/sacn?embed=1', title: 'sACN Monitor' })));
      }
      selectTabFn = select;
      bar.append(...buttons);
      select(activeTab);
    },
    selectTab(index) { selectTabFn?.(index, true); },
    tabLabel() { return TABS[activeTab]?.[1]?.toUpperCase() || 'OVERVIEW'; },
    render() { if (workspace?.isConnected) renderOverview?.(); },
    leave() {
      clearTab();
      selectTabFn = null;
      workspace = null;
      if (Q.page !== 'diagnostics') activeTab = 0;
    },
  });
})();
