// SETUP > PAIR: two QLX copies as primary and backup (src/look/pair.js). Behind the Setup PIN like the rest of
// Setup. Top: primary address, secondary address, failover state, FORCE FAILOVER (confirm). The one-time setup
// (node letter, peer address, pair key, timing, test, unpair) sits under ADVANCED, open only while not paired.
// Settings are this machine's own (<show>.pair.json), never the show file.
(() => {
  const Q = window.QLX, { h } = Q;
  const U = s => String(s ?? '').toUpperCase();
  let draftFrom = '', leaving = false;
  let rootEl = null, statEl = null, liveEl = null, info = null, draft = null, test = null, busy = false, advOpen = null, sim = null, holdS = 10;
  const shortId = v => (v ? String(v).slice(0, 8).toUpperCase() : '—');

  const roleText = r => ({ leader: 'PRIMARY', follower: 'SECONDARY', syncing: 'SYNCING' }[r] || '—');
  const ms = v => (v == null ? '—' : `${Math.round(v)} MS`);
  const host = u => String(u || '').replace(/^https?:\/\//, '');
  const span = list => { const v = [...new Set(list || [])].sort((a, b) => a - b); return !v.length ? '—' : v[0] === v[v.length - 1] ? String(v[0]) : `${v[0]}-${v[v.length - 1]}`; };

  async function load() {
    info = await Q.call('GET', '/api/pair?reveal=1');
    const c = info.config || {};
    // Drawn again by a show change with fields typed and not saved: keep them.
    if (draft && JSON.stringify(draft) !== draftFrom) return;
    draft = { node: c.node || 'A', peer: c.peer ? c.peer.replace(/^http:\/\//, '').replace(/:8080$/, '') : '', key: c.key || '',
      failoverMs: c.failoverMs, pollMs: c.pollMs, priorityOffset: c.priorityOffset,
      alertHost: c.alertHost || '', alertPort: c.alertPort, alertOn: c.alertOn, alertOff: c.alertOff };
    draftFrom = JSON.stringify(draft);
    test = null;
    if (advOpen == null) advOpen = !info.paired;
  }

  // ---------- status: primary, secondary, failover state, FORCE FAILOVER ----------
  function status() {
    const p = Q.state?.pair || info || {};
    const o = Q.state?.output || info?.output || {};
    const plan = info?.plan || {};
    const live = span((plan.rows || []).flatMap(r => r.live)), standby = span((plan.rows || []).flatMap(r => r.standby || []));
    const other = o.other || null;
    const rows = [];
    let failover, tone = '';
    if (!p.paired) {
      rows.push(['PRIMARY', `QLX · THIS COPY${info?.selfUrl ? ` · ${host(info.selfUrl)}` : ''} · sACN ${live}`, '']);
      rows.push(['SECONDARY', other ? `${other.name} · sACN ${other.priority} (SETUP > OUTPUTS)` : 'NONE', other ? '' : 'dim']);
      failover = other ? `NOT PAIRED · IF QLX STOPS, ${other.name} HOLDS THE RIG` : 'NOT PAIRED'; tone = 'dim';
      // A pair file that points at this copy: not started (src/look/server.js).
      if (p.ignored) { failover = p.ignored; tone = 'warn'; }
    } else {
      const peer = p.peer || {};
      const me = { node: p.node, url: info?.selfUrl, self: true, ok: true, role: p.role };
      const them = { node: peer.node || (p.node === 'A' ? 'B' : 'A'), url: p.peerUrl, self: false, ok: !!peer.ok, role: peer.role };
      const prim = p.role === 'leader' ? me : peer.role === 'leader' && peer.ok ? them : null;
      const sec = prim === me ? them : me;
      const line = (x, pri) => `${x.node} · ${host(x.url) || '—'}${x.self ? ' · THIS COPY' : x.ok ? ` · OK · ${ms(peer.rttMs)}` : ` · ${peer.error || 'NO ANSWER'}`} · sACN ${pri}`;
      rows.push(['PRIMARY', prim ? line(prim, live) : 'NONE ANSWERING', prim ? '' : 'warn']);
      rows.push(['SECONDARY', line(sec, sec.self || sec.ok ? standby : '—'), sec.self || sec.ok ? '' : 'warn']);
      if (p.role === 'syncing') { failover = 'SYNCING · OUTPUT HELD'; tone = 'warn'; }
      else if (o.kill) { failover = `KILLED · BOTH COPIES SILENT UNTIL RELEASE (SETUP > OUTPUTS)`; tone = 'warn'; }
      else if (!peer.ok) { failover = p.role === 'leader' ? `NO BACKUP · ${them.node} DOWN` : `TAKING OVER · ${them.node} NOT ANSWERING`; tone = 'warn'; }
      else failover = `ARMED · ${sec.node} TAKES PRIMARY ${p.failoverMs} MS AFTER ${prim?.node || '?'} STOPS ANSWERING`;
      if (other) rows.push(['OTHER', `${other.name} · sACN ${other.priority}`, '']);
    }
    rows.push(['FAILOVER', failover, tone]);
    const me = info?.self;
    if (me) rows.push(['THIS COPY', `${U(me.host)} · PORT ${me.port} · ID ${shortId(me.instance)}`, 'dim']);
    rows.push(['OUTPUT', `${o.label || '—'}${o.reason && o.state !== 'live' ? ` · ${o.reason}` : ''} · U ${o.universes || '—'}${o.control ? ` · RIG ${o.control.text}` : ''}`, o.state === 'off' ? 'warn' : '']);
    const warns = (o.warnings || []);
    const peerOk = !!p.peer?.ok;
    const target = p.paired ? (p.role === 'leader' ? p.peer?.node || 'PEER' : p.node) : null;
    return h('div', { class: 'pairstat' },
      h('table', { class: 't' }, rows.map(([k, v, c]) => h('tr', {}, h('th', {}, k), h('td', { class: 'm ' + c }, v)))),
      warns.length ? h('div', { style: { marginTop: '6px' } }, warns.map(w => h('div', { class: 'warn m' }, w))) : null,
      p.copyError ? h('div', { class: 'warn m' }, `SHOW COPY: ${U(p.copyError)}`) : null,
      p.paired ? h('div', { class: 'row', style: { gap: '8px', marginTop: '10px', alignItems: 'center' } },
        h('button', { class: 'danger', disabled: busy || !peerOk || p.role === 'syncing', onclick: force }, `FORCE FAILOVER → ${target}`),
        h('span', { class: 'dim m' }, peerOk ? `${target} BECOMES PRIMARY` : 'PEER NOT ANSWERING')) : null);
  }

  async function force() {
    const p = Q.state?.pair || {};
    const to = p.role === 'leader' ? p.peer?.node : p.node, from = p.role === 'leader' ? p.node : p.peer?.node;
    if (!await Q.confirm(`FORCE FAILOVER: ${to} BECOMES PRIMARY, ${from} GOES TO STANDBY (−${p.priorityOffset}). CONTINUE?`, 'FORCE FAILOVER', true)) return;
    busy = true; draw();
    const r = await Q.call('POST', '/api/pair/handover', {});
    busy = false; Q.toast(r.message || (r.ok ? 'FAILED OVER' : 'REFUSED'), !r.ok); draw();
  }

  async function unpair() {
    const p = Q.state?.pair || {};
    const warn = p.role === 'follower' ? 'UNPAIR: THIS COPY SENDS AT FULL SHOW PRIORITY. CONTINUE?' : 'UNPAIR THIS COPY?';
    if (!await Q.confirm(warn, 'UNPAIR', true)) return;
    const r = await Q.call('POST', '/api/pair', { set: { enabled: false } });
    Q.toast(r.message || (r.ok ? 'UNPAIRED' : 'REFUSED'), !r.ok);
    if (r.ok) { draft = null; await load(); draw(); }
  }

  // ---------- ADVANCED: one-time setup ----------
  const field = (label, input, note) => h('div', { class: 'row', style: { gap: '8px', alignItems: 'center', margin: '6px 0', flexWrap: 'wrap' } },
    h('span', { class: 'hd', style: { minWidth: '14ch' } }, label), input, note ? h('span', { class: 'dim m' }, note) : null);
  const numIn = (k, lim) => {
    const i = h('input', { class: 'm', type: 'number', min: lim?.[0], max: lim?.[1], value: draft[k] ?? '', style: { width: '9ch' } });
    i.oninput = () => { draft[k] = i.value === '' ? null : Number(i.value); };
    Q.dragNum?.(i, { min: lim?.[0], max: lim?.[1], step: k === 'priorityOffset' ? 1 : 50 });
    return i;
  };

  const txtIn = (k, ph, w) => {
    const i = h('input', { class: 'm', value: draft[k] ?? '', placeholder: ph || '', style: { width: w } });
    i.oninput = () => { draft[k] = i.value.trim(); };
    return i;
  };

  function advanced() {
    const L = info?.limits || {}, c = info?.config || {};
    const peer = h('input', { class: 'm', value: draft.peer, placeholder: 'HOST[:PORT]', style: { width: '24ch' } });
    peer.oninput = () => { draft.peer = peer.value.trim(); test = null; };
    const key = h('input', { class: 'm', value: draft.key, placeholder: 'PASTE FROM THE OTHER COPY', autocomplete: 'off', spellcheck: false, style: { width: '30ch' } });
    key.oninput = () => { draft.key = key.value.trim(); test = null; };
    const newKey = async () => {
      if (draft.key && !await Q.confirm('REPLACE PAIR KEY? THE OTHER COPY NEEDS THE NEW ONE.', 'NEW KEY', true)) return;
      const r = await Q.call('POST', '/api/pair/newkey', {});
      if (r.ok) { draft.key = r.key; test = null; draw(); }
    };
    const copy = async () => { try { await navigator.clipboard.writeText(draft.key); Q.toast('KEY COPIED'); } catch { key.select(); Q.toast('SELECT AND COPY', true); } };
    const run = async () => {
      busy = true; test = { pending: true }; draw();
      test = await Q.call('POST', '/api/pair/test', { peer: draft.peer, key: draft.key, node: draft.node });
      busy = false; draw();
    };
    const save = async () => {
      if (!test?.ok && !await Q.confirm('LINK NOT TESTED OK. SAVE ANYWAY?', 'SAVE', true)) return;
      busy = true; draw();
      const r = await Q.call('POST', '/api/pair', { set: { enabled: true, node: draft.node, peer: draft.peer, key: draft.key,
        failoverMs: draft.failoverMs, pollMs: draft.pollMs, priorityOffset: draft.priorityOffset,
        alertHost: draft.alertHost, alertPort: draft.alertPort, alertOn: draft.alertOn, alertOff: draft.alertOff } });
      busy = false;
      Q.toast(r.message || (r.ok ? 'SAVED' : 'REFUSED'), !r.ok);
      if (r.ok) { draft = null; await load(); advOpen = false; }
      draw();
    };
    const res = !test ? null : test.pending ? h('span', { class: 'dim m' }, 'TESTING…')
      : h('span', { class: 'm ' + (test.ok ? 'on' : 'warn') }, test.ok ? `OK · ${test.node} · ${ms(test.rttMs)} · v${test.version}${test.peer ? ` · POINTS AT ${host(test.peer)}` : ''}` : U(test.message || 'FAILED'));
    // Who answered, before SAVE: the peer's host, instance id and show beside this copy's.
    const ident = test?.ok ? h('div', { class: 'dim m', style: { marginTop: '4px' } },
      `PEER ${test.node} · ${U(test.host || '?')} · ID ${shortId(test.instance)} · SHOW ${U(test.show || '—')} · THIS COPY ${U(info?.self?.host || '?')} · ID ${shortId(info?.self?.instance)}`) : null;
    const maxOff = info?.plan?.maxOffset;
    const ro = !!info?.fromCli;
    const d = h('details', { open: advOpen, style: { marginTop: '16px' } },
      h('summary', { class: 'hd' }, `ADVANCED · PAIR SETUP${c.keySet ? '' : ' · KEY NOT SET'}`),
      ro ? h('p', { class: 'warn m' }, 'SET BY --node / --peer ON THE COMMAND LINE: READ ONLY') : null,
      field('THIS COPY', h('div', { class: 'seg' }, [['A', 'A · STARTS PRIMARY'], ['B', 'B · STARTS SECONDARY']].map(([v, l]) =>
        h('button', { class: draft.node === v ? 'sel' : '', onclick: () => { draft.node = v; draw(); } }, l)))),
      field('PEER ADDRESS', peer, 'PORT 8080 IF BLANK'),
      field('PAIR KEY', key, c.keySet ? `SET …${(c.key || '').slice(-4)}` : 'ONE TIME: NEW KEY ON A, PASTE ON B'),
      h('div', { class: 'row', style: { gap: '8px', margin: '4px 0 8px' } },
        h('button', { onclick: newKey }, 'NEW KEY'),
        h('button', { disabled: !draft.key, onclick: copy }, 'COPY KEY')),
      field('FAILOVER', numIn('failoverMs', L.failoverMs), `MS · DEFAULT ${info?.defaults?.failoverMs}`),
      field('POLL', numIn('pollMs', L.pollMs), `MS · UNDER ⅓ FAILOVER · DEFAULT ${info?.defaults?.pollMs}`),
      field('STANDBY sACN', numIn('priorityOffset', L.priorityOffset), `BELOW SHOW · DEFAULT ${info?.defaults?.priorityOffset}${maxOff != null ? ` · MAX ${maxOff} TO STAY ABOVE ${info?.output?.other?.name || 'OTHER'}` : ''}`),
      field('ALERT OUT', txtIn('alertHost', 'HOST OR IP · BLANK = OFF', '22ch'), 'UDP TEXT LINE WHILE THE PAIR IS NOT WHOLE (3 S TO RAISE, 1 S TO CLEAR, REPEATED EVERY 2 S)'),
      field('ALERT PORT', numIn('alertPort', [1, 65535]), `DEFAULT ${info?.defaults?.alertPort}`),
      field('ALERT ON', txtIn('alertOn', info?.defaults?.alertOn, '24ch'), 'TEXT SENT WHILE IN TROUBLE'),
      field('ALERT OFF', txtIn('alertOff', info?.defaults?.alertOff, '24ch'), 'TEXT SENT WHEN WHOLE'),
      h('div', { class: 'row', style: { gap: '8px', marginTop: '10px', alignItems: 'center', flexWrap: 'wrap' } },
        h('button', { disabled: busy || !draft.peer || !draft.key, onclick: run }, 'TEST LINK'),
        h('button', { class: 'on', disabled: busy || ro || !draft.peer || !draft.key, onclick: save }, info?.paired ? 'SAVE · RESTART PAIR' : 'SAVE · START PAIR'),
        info?.config?.enabled ? h('button', { class: 'danger', disabled: busy || ro, onclick: unpair }, 'UNPAIR') : null,
        res),
      ident,
      h('p', { class: 'dim m' }, 'SAME KEY ON BOTH COPIES. A SECONDARY TAKES THE PRIMARY’S SHOW; ITS OWN GOES TO HISTORY.'));
    d.ontoggle = () => { advOpen = d.open; };
    return d;
  }

  // SIMULATE FAILOVER: an in-memory pair of this show and state; the leader stops and the backup takes over.
  // No output, no pair file, no second copy.
  function simBlock() {
    const run = async () => {
      busy = true; sim = { pending: true }; draw();
      sim = await Q.call('POST', '/api/pair/simulate', {});
      busy = false; Q.toast(sim.message || (sim.ok ? 'FAILOVER OK' : 'FAILED'), !sim.ok); draw();
    };
    const res = !sim ? null : sim.pending ? h('span', { class: 'dim m' }, 'RUNNING…')
      : sim.steps ? h('table', { class: 't', style: { marginTop: '6px' } }, sim.steps.map(x =>
        h('tr', {}, h('th', {}, x.label), h('td', { class: 'm ' + (x.ok ? 'on' : 'warn') }, `${x.ok ? 'PASS' : 'FAIL'} · ${x.detail}`))))
      : h('div', { class: 'warn m' }, U(sim.message || 'FAILED'));
    return h('div', {},
      h('div', { class: 'row', style: { gap: '8px', alignItems: 'center' } },
        h('button', { class: 'on', disabled: busy, onclick: run }, 'SIMULATE FAILOVER'),
        h('span', { class: 'dim m' }, 'IN-MEMORY PAIR OF THIS SHOW AND STATE. NO OUTPUT, NO PAIR FILE.')),
      res);
  }

  // TEST FAILOVER: a real handover to the other copy with output on, held, then handed back (src/look/server.js).
  // Only with a paired peer answering. Refused while ON AIR. Progress and results come back in the pair status.
  const levels = d => (!d ? 'NOT CHECKED' : d.differ ? `${d.differ} OF ${d.compared} DIFFER` : `MATCH (${d.compared})`);
  function liveTest() {
    const p = Q.state?.pair || info || {};
    const t = p.failTest;
    const air = Object.entries(Q.state?.spaces || {}).filter(([, x]) => x.onAir).map(([id]) => U(id));
    const why = !p.peer?.ok ? 'PEER NOT ANSWERING' : p.role === 'syncing' || p.peer?.role === 'syncing' ? 'SYNCING'
      : air.length ? `ON AIR (${air.join(', ')})` : t?.running ? 'RUNNING' : null;
    const from = p.leader, to = from === p.node ? p.peer?.node : p.node;
    const run = async () => {
      const s = Math.min(120, Math.max(3, Number(holdS) || 10));
      if (!await Q.confirm(`TEST FAILOVER: ${to || 'THE OTHER COPY'} LEADS FOR ${s} S WITH REAL OUTPUT, THEN HANDS BACK TO ${from || 'THIS COPY'}. NOT WHILE ON AIR. CONTINUE?`, 'TEST FAILOVER', true)) return;
      const r = await Q.call('POST', '/api/pair/failtest', { holdMs: s * 1000 });
      Q.toast(r.message || (r.ok ? 'TEST FAILOVER' : 'REFUSED'), !r.ok);
    };
    const rows = !t ? [] : [
      ['RESULT', t.running ? `${t.step} · ${t.message || ''}` : t.message || '—', t.running ? '' : t.ok ? 'on' : 'warn'],
      ['TAKEOVER', `${t.from || '?'} → ${t.to || '?'} · ${ms(t.takeoverMs)} · LEVELS ${t.takeoverMs == null ? '—' : levels(t.levelsTakeover)}`, t.levelsTakeover?.differ ? 'warn' : ''],
      ['HANDBACK', `${t.to || '?'} → ${t.from || '?'} · ${ms(t.handbackMs)} · LEVELS ${t.handbackMs == null ? '—' : levels(t.levelsHandback)}`, t.levelsHandback?.differ ? 'warn' : ''],
      ['HOLD', `${(t.holdMs || 0) / 1000} S${t.startedAt ? ` · STARTED ${new Date(t.startedAt).toLocaleTimeString()}` : ''}`, 'dim'],
    ];
    return h('div', {},
      h('div', { class: 'row', style: { gap: '8px', alignItems: 'center', flexWrap: 'wrap' } },
        h('button', { class: 'danger', disabled: !!why, onclick: run }, `TEST FAILOVER${to ? ` → ${to}` : ''}`),
        h('span', { class: why && why !== 'RUNNING' ? 'warn m' : 'dim m' }, why && why !== 'RUNNING' ? `NOT AVAILABLE · ${why}` : 'REAL HANDOVER WITH OUTPUT ON, THEN BACK. TIMES AND LEVELS LOGGED.')),
      rows.length ? h('table', { class: 't', style: { marginTop: '6px' } }, rows.map(([k, v, c]) => h('tr', {}, h('th', {}, k), h('td', { class: 'm ' + c }, v)))) : null);
  }
  function liveBlock() {
    const p = Q.state?.pair || info || {};
    if (!p.paired) return null;
    const hold = h('input', { class: 'm', type: 'number', min: 3, max: 120, value: holdS, style: { width: '7ch' } });
    hold.oninput = () => { holdS = hold.value === '' ? 10 : Number(hold.value); };
    Q.dragNum?.(hold, { min: 3, max: 120, step: 1 });
    liveEl = h('div', {}, liveTest());
    return h('div', { style: { marginTop: '12px' } },
      h('div', { class: 'row', style: { gap: '8px', alignItems: 'center', margin: '0 0 6px' } },
        h('span', { class: 'hd', style: { minWidth: '14ch' } }, 'HOLD (S)'), hold, h('span', { class: 'dim m' }, '3-120, DEFAULT 10')),
      liveEl);
  }

  function draw() {
    if (!rootEl || !draft) return;
    statEl = h('div', {}, status());
    rootEl.replaceChildren(h('div', { class: 'pad' },
      h('div', { class: 'hd', style: { marginBottom: '6px' } }, 'FAILOVER'),
      statEl,
      h('div', { class: 'hd', style: { margin: '16px 0 6px' } }, 'FAILOVER TEST'),
      simBlock(),
      liveBlock(),
      advanced()));
  }

  Q.addPage('pair', {
    async mount(root) { rootEl = root; leaving = false; root.replaceChildren(h('div', { class: 'pad dim m' }, 'LOADING')); await load(); draw(); },
    // A redraw calls leave() and mount() in one go; only a real page change drops what was typed.
    leave() { rootEl = null; leaving = true; queueMicrotask(() => { if (leaving) draft = null; }); },
    // State ticks redraw the status block only, never the form being typed into.
    render() {
      if (statEl && rootEl?.contains(statEl)) statEl.replaceChildren(status());
      // Paired or unpaired since the page was drawn: redraw (the TEST FAILOVER block comes and goes with it).
      const paired = !!(Q.state?.pair || info || {}).paired;
      if (rootEl && paired !== !!(liveEl && rootEl.contains(liveEl))) draw();
      else if (liveEl && rootEl?.contains(liveEl)) liveEl.replaceChildren(liveTest());
    },
  });
})();
