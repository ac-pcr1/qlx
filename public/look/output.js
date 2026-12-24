// OUTPUT panel: the one place to see what goes out and to stop it. Opened from the LIVE / STANDBY / OUTPUT OFF badge
// and the status bar on every page and mode (no mode change). State on top, controls beside it:
// SEND ON / BACKUP / OFF, one row per target (ON / OFF), KILL OUTPUT with RELEASE, FORCE FAILOVER on a pair.
// Every action is a command (op output, same as the line OUTPUT KILL): the bar shows what was run. Setup PIN needed.
// Detail pages stay: SETTINGS > SYSTEM > OUTPUTS (targets, priority, RDM) and FAILOVER (pair setup).
(() => {
  const Q = window.QLX, { h } = Q;
  const U = s => String(s ?? '').toUpperCase();
  let dlg = null, info = null, busy = false, timer = null, killHow = 'stop', drawn = '';

  const tone = s => (s === 'ok' ? 'on' : s === 'disabled' || s === 'off' ? 'dim' : 'warn');
  // The same colours as the status bar badge (live, standby, off), each with a mark so colour is never the only cue.
  const MARK = { live: '▲', standby: '◆', off: '▼' };

  async function load() { const r = await Q.call('GET', '/api/outputs'); if (!r.offline) info = r; }
  async function run(cmd) {
    if (busy) return;
    busy = true; draw();
    const r = await Q.send(cmd);
    busy = false;
    await new Promise(res => setTimeout(res, 350));   // the server acts a moment after it answers
    await load(); draw();
    return r;
  }
  async function toggleTarget(t) {
    if (busy) return;
    busy = true; draw();
    const r = await Q.call('POST', '/api/outputs', { set: { id: t.id, set: { enabled: !t.enabled } } });
    busy = false;
    Q.toast(r.message || (r.ok ? 'SAVED' : 'REFUSED'), !r.ok);
    await load(); draw();
  }
  async function force() {
    const p = Q.state?.pair || {};
    if (!p.paired || !p.peer?.ok) return;
    const to = p.role === 'leader' ? p.peer?.node : p.node, from = p.role === 'leader' ? p.node : p.peer?.node;
    if (!await Q.confirm(`FORCE FAILOVER: ${to} BECOMES PRIMARY, ${from} GOES TO STANDBY (−${p.priorityOffset}). CONTINUE?`, 'FORCE FAILOVER', true)) return;
    busy = true; draw();
    const r = await Q.call('POST', '/api/pair/handover', {});
    busy = false; Q.toast(r.message || (r.ok ? 'FAILED OVER' : 'REFUSED'), !r.ok);
    await load(); draw();
  }
  const go = async id => { close(); await Q.go(id); };

  function unlockRow() {
    const pin = h('input', { type: 'password', class: 'm', autocomplete: 'off', placeholder: 'SETUP PIN', 'aria-label': 'Setup PIN', style: { width: '160px' } });
    const msg = h('span', { class: 'warn m' });
    const submit = async () => {
      const r = await Q.unlock(pin.value);
      if (!r.ok) { msg.textContent = U(r.message || 'REFUSED'); pin.value = ''; pin.focus(); return; }
      close(); setTimeout(open, 250);   // unlocking rebuilds the page and drops the dialog: open it again after
    };
    pin.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); submit(); } });
    setTimeout(() => pin.focus(), 30);
    return h('div', { class: 'row op-pin' }, h('span', { class: 'hd' }, 'SETUP PIN'), pin, h('button', { class: 'on', onclick: submit }, 'UNLOCK'), msg);
  }

  function who(o) {
    if (!o) return [];
    const host = u => (u ? ` ${u}` : '');
    if (o.paired) {
      const p = o.primary, s = o.secondary;
      return [p ? `PRIMARY ${p.node}${p.self ? ' (THIS)' : ''}${host(p.url)}` : 'NO PRIMARY',
        s ? `SECONDARY ${s.node}${s.self ? ' (THIS)' : ''}${host(s.url)}${s.self ? '' : s.ok ? ' OK' : ' DOWN'}` : null];
    }
    return ['PRIMARY QLX (THIS) · UNPAIRED', o.backup ? `BACKUP ${o.backup.name} ${o.backup.priority}` : null];
  }

  function body() {
    const o = Q.state?.output || info?.output;
    const k = info?.kill;
    const state = k || !Q.connected ? 'off' : (o?.state || 'off');
    const label = !Q.connected ? 'NO LINK' : k ? `KILLED · ${k.how === 'terminate' ? 'TERMINATED' : 'STOPPED'}` : (o?.label || 'OUTPUT —');
    const can = !!Q.setupOk && !busy;
    const p = Q.state?.pair || {};
    const targets = info?.targets || [];
    const warns = (o?.warnings || []);
    return [
      h('div', { class: 'op-state', 'data-state': state },
        h('span', { class: 'op-mark', 'aria-hidden': 'true' }, MARK[state] || '▼'),
        h('b', { class: 'op-label' }, label),
        o?.reason && !k && state !== 'live' ? h('span', { class: 'm' }, o.reason) : null),
      h('div', { class: 'op-who m' }, [...who(o), o ? `sACN ${o.priority ?? '—'}${o.artnet ? ' + ART-NET' : ''}` : null, o ? `U ${o.universes || '—'}` : null,
        o?.control && o.control.kind !== 'none' ? `RIG ${o.control.text}` : null].filter(Boolean).map(x => h('span', {}, x))),
      Q.setupOk ? null : unlockRow(),
      h('div', { class: 'row op-row' },
        h('span', { class: 'hd' }, 'SEND'),
        h('div', { class: 'seg' }, ['on', 'backup', 'off'].map(m =>
          h('button', { class: info?.mode === m ? 'sel' : '', disabled: !can || !info, title: `OUTPUT ${U(m)}`, onclick: () => info?.mode !== m && run({ op: 'output', action: m }) }, U(m)))),
        h('span', { class: 'dim m', 'data-k': 'summary' }, info?.summary || '')),
      h('table', { class: 't op-targets' },
        h('tr', {}, ['', 'TARGET', 'PROTOCOL', 'STATE', 'UNIVERSES', 'PKTS', 'ERR'].map(x => h('th', {}, x))),
        targets.length ? targets.map(t => h('tr', { 'data-id': t.id },
          h('td', {}, h('button', { class: 'm' + (t.enabled ? ' sel' : ''), disabled: !can, 'aria-pressed': String(!!t.enabled), onclick: () => toggleTarget(t) }, t.enabled ? 'ON' : 'OFF')),
          h('td', { class: 'm' }, t.name), h('td', { class: 'm' }, t.protocolLabel),
          h('td', { class: 'm ' + tone(t.state), title: t.lastError || '' }, `${t.state === 'ok' ? '▲ ' : t.state === 'disabled' || t.state === 'off' ? '▼ ' : '⚠ '}${t.stateText}`),
          h('td', { class: 'm' }, t.universesText), h('td', { class: 'm' }, String(t.packets)), h('td', { class: 'm' + (t.errors ? ' warn' : '') }, String(t.errors))))
          : h('tr', {}, h('td', { class: 'dim m', colspan: 7 }, info ? 'NO OUTPUT TARGETS' : 'LOADING'))),
      warns.length ? h('div', {}, warns.map(w => h('div', { class: 'warn m' }, `⚠ ${w}`))) : null,
      h('div', { class: 'row op-kill' },
        k ? [h('span', { class: 'warn m' }, `SINCE ${k.at ? new Date(k.at).toLocaleTimeString() : '—'}${k.by ? ` · ${U(k.by)}` : ''}`),
          h('button', { class: 'on op-big', disabled: !can, onclick: () => run({ op: 'output', action: 'release' }) }, 'RELEASE')]
          : [h('button', { class: 'danger solid op-big', disabled: !can, onclick: () => run({ op: 'output', action: 'kill', how: killHow }) }, 'KILL OUTPUT'),
            h('div', { class: 'seg' }, [['stop', 'STOP SENDING'], ['terminate', 'STREAM TERMINATED']].map(([v, l]) =>
              h('button', { class: killHow === v ? 'sel' : '', onclick: () => { killHow = v; draw(); } }, l))),
            h('span', { class: 'dim m' }, info?.pairOffset != null ? 'BOTH COPIES' : 'EVERY TARGET')]),
      p.paired ? h('div', { class: 'row op-row' },
        h('span', { class: 'hd' }, 'FAILOVER'),
        h('button', { class: 'danger', disabled: !can || !p.peer?.ok || p.role === 'syncing', onclick: force }, `FORCE FAILOVER → ${p.role === 'leader' ? p.peer?.node || 'PEER' : p.node}`),
        h('span', { class: 'dim m' }, p.peer?.ok ? '' : 'PEER NOT ANSWERING')) : null,
      h('div', { class: 'row op-row' },
        h('button', { onclick: () => go('outputs') }, 'OUTPUTS ›'),
        h('button', { onclick: () => go('pair') }, 'FAILOVER ›'),
        h('button', { onclick: () => { close(); Q.openDiagnostics('sacn'); } }, 'sACN MONITOR ›'),
        h('span', { style: { flex: 1 } }),
        h('span', { class: 'dim m' }, 'LINE: OUTPUT ON | BACKUP | OFF | KILL | RELEASE')),
    ];
  }

  // Counters patch in place; a rebuild only when something else changed, so keyboard focus stays on its button.
  const keyOf = () => JSON.stringify([{ ...info, targets: (info?.targets || []).map(({ packets, errors, ...t }) => t), summary: 0 }, Q.state?.output, Q.state?.pair, Q.connected, busy, killHow, Q.setupOk]);
  function patch() {
    for (const t of info?.targets || []) {
      const tr = dlg.querySelector(`tr[data-id="${CSS.escape(t.id)}"]`); if (!tr) continue;
      tr.children[5].textContent = String(t.packets);
      tr.children[6].textContent = String(t.errors);
    }
    const sum = dlg.querySelector('[data-k="summary"]'); if (sum) sum.textContent = info?.summary || '';
  }
  function draw(force = true) {
    if (!dlg) return;
    const k = keyOf();
    if (!force && k === drawn) return patch();
    drawn = k;
    const keep = dlg.querySelector('input')?.value;
    dlg.replaceChildren(
      h('div', { class: 'row', style: { alignItems: 'center' } }, h('span', { class: 'hd' }, 'OUTPUT'), h('span', { style: { flex: 1 } }),
        h('button', { onclick: close, 'aria-label': 'Close' }, 'CLOSE')),
      ...body().filter(Boolean));
    const inp = dlg.querySelector('input'); if (inp && keep) inp.value = keep;
  }
  function close() {
    clearInterval(timer); timer = null;
    const d = dlg; dlg = null;
    if (d?.open) d.close(); d?.remove();
  }
  async function open() {
    if (dlg) return;
    dlg = h('dialog', { class: 'outputpanel', 'aria-label': 'Output' });
    dlg.addEventListener('close', () => { if (dlg === d0) { dlg = null; clearInterval(timer); timer = null; } });
    const d0 = dlg;
    document.body.append(dlg); dlg.showModal();
    draw();
    await load(); draw();
    timer = setInterval(async () => { if (!dlg || busy || dlg.querySelector('input:focus')) return; await load(); draw(false); }, 2000);
  }
  Q.openOutput = open;
})();
