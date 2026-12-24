// QLX web UI: PLAYBACK, one board per space. Tapping a look makes it NEXT and the channel preview
// shows what would change; TAKE puts it up. No Live/Blind: the programmer is the
// only blind place, and the stage map shows it.
// Every button is one typed command; the bar shows the line it stands for (TAKE LOOK day, TAKE OVERLAY goal...).
(() => {
  const Q = window.QLX, { h, $ } = Q;
  const next = {};            // space -> previewed look id ('' = home)
  Q.queuedLook = space => next[space];
  const preview = {};         // space -> { look, frame } from /api/preview
  const previewPending = new Map(), blackoutRequests = new Set();
  let filter = Q.store.get('qlx.play.filter') || 'all';
  // Live layers (zone D): one tab per kind the space has. The pick is kept per space in this browser.
  const LAYERS = [['ov', 'OVERLAYS'], ['fx', 'FX'], ['rec', 'RECORDINGS']];
  const layerKey = sid => `qlx.play.layer.${sid}`;
  // Channel preview (zone F): open or collapsed for every board. Default: collapsed in CONTROL ROOM.
  const previewOpen = () => {
    const v = Q.store.get('qlx.play.preview');
    return v === 'open' ? true : v === 'closed' ? false : Q.density?.() !== 'control-room';
  };
  let timer = null;
  // KILL OUTPUT beside the space filter: same op as the OUTPUT panel and the line OUTPUT KILL | RELEASE.
  // The server asks for confirmation (and the setup PIN) before it acts. State shows in the label and mark.
  const killButton = () => {
    const k = Q.state?.output?.kill;
    const act = k ? 'release' : 'kill';
    return h('button', { class: 'killout ' + (k ? 'killed' : 'live'), 'data-state': k ? 'killed' : 'live', 'aria-pressed': String(!!k),
      title: k ? 'OUTPUT RELEASE' : 'OUTPUT KILL', onclick: () => Q.send({ op: 'output', action: act }) },
      h('span', { 'aria-hidden': 'true' }, k ? '▼ ' : '▲ '), k ? 'OUTPUT KILLED · RELEASE' : 'OUTPUT LIVE · KILL');
  };
  // Live state ticks rebuild the boards; replacing a control between pointerdown and click swallows the press.
  // Hold the DOM steady while a finger or mouse is down on the board, then redraw after the click lands.
  let boardPointer = null, boardPressed = null, redrawAfterPress = false, boardReleaseTimer = null;

  // Look button menu (AC, Dec 13): right-click, or a long press on touch (context-menu.js). A shortcut only: every
  // item is also on EDIT > PLAYBACK (the row's ⋯ menu, the ARCHIVED button and the TYPE switch), so nothing needs right-click (KVM).
  // Overlay / FX tiles: the tile's own action (visible), then EDIT and RENAME (also on EDIT > PLAYBACK for an overlay, EDIT > FX for an effect).
  // AS LOOK / AS OVERLAY (AC, Dec 13): also the TYPE switch in the EDIT editor and LOOK n AS OVERLAY on the line.
  const AS_TIP = 'Same id, name and levels. Triggers, deck keys and kiosk items follow. Not while up or in.';
  const libMenu = (kind, id, first = []) => {
    const o = Q.show[{ overlay: 'overlays', fx: 'fx' }[kind]]?.[id]; if (!o) return null;
    return [...first,
      { label: 'EDIT', run: () => Q.openLibrary?.(kind, id) },
      ...(kind === 'overlay' ? [{ label: o.survive ? 'RELEASE ON LOOK CHANGE' : 'SURVIVE LOOK CHANGE', title: 'A look change releases overlays. SURVIVE keeps this one up.',
        run: () => Q.send({ op: 'fields', kind, id, set: { survive: !o.survive }, space: o.space }) }] : []),
      ...(kind === 'overlay' ? [{ label: 'AS LOOK', title: AS_TIP, run: () => Q.send({ op: 'convert', kind, id, to: 'look' }) }] : []),
      { label: 'RENAME…', run: async () => {
        const v = await Q.prompt(`Rename ${o.name}:`, o.name);
        if (v && v !== o.name) Q.send({ op: 'label', kind, id, name: v, space: o.space });
      } }];
  };
  const lookMenu = id => {
    const L = Q.show.looks[id]; if (!L) return null;
    const space = L.space;
    return [
      { label: 'EDIT', run: () => Q.openLook?.(id) },
      { label: 'RENAME…', run: async () => {
        const v = await Q.prompt(`Rename ${L.name}:`, L.name);
        if (v && v !== L.name) Q.send({ op: 'label', kind: 'look', id, name: v, space });
      } },
      { label: 'DUPLICATE…', run: async () => {
        const v = await Q.prompt(`Duplicate ${L.name} as:`, `${L.name} copy`); if (!v) return;
        const base = v.replace(/\s+/g, '-').replace(/[^A-Za-z0-9_.-]/g, '').replace(/^[^A-Za-z0-9]+/, '').toLowerCase() || `${id}-copy`;
        let to = base, n = 2;
        while (Object.hasOwn(Q.show.looks, to)) to = `${base}-${n++}`;
        const r = await Q.send({ op: 'copy', kind: 'look', id, to, space });
        if (r?.ok && v !== to) Q.send({ op: 'label', kind: 'look', id: to, name: v, space }, { quiet: true });
      } },
      { label: 'ARCHIVE', title: 'Off PLAYBACK buttons, deck auto fill and dials. Still runs by command, deck key, Companion, RossTalk, closures and triggers.',
        run: () => Q.send({ op: 'fields', kind: 'look', id, set: { archived: true }, space }) },
      { label: 'AS OVERLAY', title: AS_TIP, run: () => Q.send({ op: 'convert', kind: 'look', id, to: 'overlay', space }) },
    ];
  };

  const pct = v => `${Math.round(v)}%`;
  // A level readout that keeps its width when off: the placeholder holds the space, hidden.
  const lv = (text, room, cls = '') => h('span', { class: `lv ${cls}` + (text ? '' : ' ghost') }, text || room);
  const setLv = (el, text, room) => {
    if (!el) return;
    el.textContent = text || room;
    el.classList.toggle('ghost', !text);
  };

  async function refreshPreviews() {
    await Promise.all(Object.entries(next).map(async ([space, look]) => {
      const seq = Q.show.seq;
      if (previewPending.get(space)?.look === look && previewPending.get(space)?.seq === seq) return;
      const request = { look, seq };
      previewPending.set(space, request);
      let frame = null;
      try {
        const result = await Q.call('GET', `/api/preview?space=${encodeURIComponent(space)}&look=${encodeURIComponent(look)}`);
        if (result.ok) frame = result;
      } catch {
        // Keep the selected shot armed and retry on the next preview poll.
      }
      if (previewPending.get(space) !== request) return;
      previewPending.delete(space);
      if (next[space] !== look || Q.show.seq !== seq) return;
      preview[space] = { look, frame, seq };
      if (Q.page === 'playback') updateChannelPreview(Q.show.spaces.find(item => item.id === space));
    }));
  }

  function paintChannelPreview(element, space) {
    const live = Q.levels[space.id], queued = next[space.id];
    const armed = queued !== undefined;
    const stored = preview[space.id];
    const result = stored?.look === queued && stored?.seq === Q.show.seq ? stored : null;
    const frame = armed ? result?.frame : live;
    const before = armed ? frame?.program : Q.priorLevels[space.id];
    const [caption, map] = element.children;
    const [, status, rising, falling] = caption.children;
    let changing = 0, lit = 0, up = 0, down = 0;
    for (const [index, fixture] of space.fixtures.entries()) {
      const level = frame?.i[index], previous = before?.i[index];
      const colour = frame?.c[index], previousColour = before?.c[index];
      const colourChanged = colour != null && previousColour != null && colour !== previousColour;
      const levelChanged = Q.intensityDirection(previous, level);
      const direction = Q.hasIntensity(fixture) ? levelChanged : '';
      const changed = !!(armed && frame && before && (levelChanged || colourChanged));
      if (changed) changing++;
      if (level > 0) lit++;
      if (direction === 'up') up++;
      if (direction === 'down') down++;
      const dot = map.children[index];
      const patch = Q.show.fixtures[fixture];
      const name = patch?.label || fixture;
      const location = patch?.universe && patch?.address ? ` · ${patch.universe}/${patch.address}` : '';
      const levelText = !Number.isFinite(level) ? 'no level' : direction || (armed && levelChanged) ? `${pct(previous)} → ${pct(level)}` : pct(level);
      const title = `${name}${location} · ${levelText}${direction ? ` · ${Q.intensityLabel(direction)}` : ''}${changed && colourChanged ? ' · COLOR CHANGE' : ''}`;
      if (dot.title !== title) dot.title = title;
      // Keep data-intensity-direction stable across equal level ticks so the CSS pulse does not restart.
      const marked = dot.dataset.intensityDirection || '';
      if (direction) {
        delete dot.dataset.intensityMisses;
        if (marked !== direction) dot.dataset.intensityDirection = direction;
      } else if (marked) {
        const fading = !!Q.spaceState(space.id).fade;
        const misses = Number(dot.dataset.intensityMisses || 0) + 1;
        if (fading || misses < 3) {
          if (!fading) dot.dataset.intensityMisses = String(misses);
        } else {
          delete dot.dataset.intensityDirection;
          delete dot.dataset.intensityMisses;
        }
      }
      dot.classList.toggle('changed', changed);
      dot.style.setProperty('--swatch', colour || 'var(--dim)');
      dot.style.setProperty('--level', String(.12 + .88 * (level ?? 0) / 100));
    }
    const summary = armed ? (frame && before ? `${changing} / ${space.fixtures.length} CHANGING` :
      result && !frame ? 'PREVIEW UNAVAILABLE' : 'WAITING FOR PREVIEW') :
      (live ? `${lit} / ${space.fixtures.length} LIT · PROGRAM` : 'WAITING FOR PROGRAM');
    if (status.textContent !== summary) status.textContent = summary;
    for (const [el, n, direction] of [[rising, up, 'up'], [falling, down, 'down']]) {
      el.hidden = !n;
      if (n) Q.paintIntensity(el, String(n), direction);
    }
  }

  function updateChannelPreview(space) {
    if (!space) return;
    const element = $(`.board[data-space="${CSS.escape(space.id)}"] .channel-preview`);
    if (element && element.lastChild.childElementCount === space.fixtures.length) paintChannelPreview(element, space);
  }

  function channelPreview(space) {
    const open = previewOpen();
    const element = h('div', { class: 'channel-preview' + (open ? '' : ' collapsed') },
      h('div', { class: 'channel-caption' },
        h('button', { class: 'k preview-toggle', 'aria-expanded': String(open), title: 'Show or hide the channel map on every board',
          onclick: () => setPreviewOpen(!previewOpen()) }, 'CHANNEL PREVIEW'),
        h('span', { class: 'dim', title: 'Compares the displayed level and color for each fixture' }),
        h('span', { hidden: true }), h('span', { hidden: true })),
      h('div', { class: 'channel-map', 'aria-hidden': 'true' }, space.fixtures.map(() => h('i'))));
    paintChannelPreview(element, space);
    return element;
  }

  // In place on every board: the boards above the preview do not move.
  function setPreviewOpen(open) {
    Q.store.set('qlx.play.preview', open ? 'open' : 'closed');
    for (const el of document.querySelectorAll('.board .channel-preview')) {
      el.classList.toggle('collapsed', !open);
      el.querySelector('.preview-toggle')?.setAttribute('aria-expanded', String(open));
    }
    Q.feedback(`CHANNEL PREVIEW · ${open ? 'SHOWN' : 'HIDDEN'}`);
  }

  // Zone D tab switch, in place: panes share one grid cell, so the board keeps its height and nothing moves.
  function showLayer(boardEl, kind) {
    const zone = boardEl?.querySelector('.play-layers');
    if (!zone || !zone.querySelector(`.layer-pane[data-layer="${kind}"]`)) return;
    zone.dataset.tab = kind;
    for (const tab of zone.querySelectorAll('.layer-tab')) {
      const on = tab.dataset.layer === kind;
      tab.classList.toggle('sel', on);
      tab.setAttribute('aria-selected', String(on));
    }
    for (const pane of zone.querySelectorAll('.layer-pane')) {
      const on = pane.dataset.layer === kind;
      pane.classList.toggle('off', !on);
      pane.inert = !on;
      pane.setAttribute('aria-hidden', String(!on));
    }
    Q.store.set(layerKey(boardEl.dataset.space), kind);
  }

  async function setBlackout(space, on) {
    if (blackoutRequests.has(space.id)) return;
    blackoutRequests.add(space.id);
    try {
      const state = Q.spaceState(space.id);
      const workLights = state.safe ? ' Work lights stay on while WORK LIGHTS is active.' : '';
      if (on && !await Q.confirm(`Black out ${space.name}?${workLights}`, 'CONFIRM BLACKOUT', true)) return;
      Q.render();
      await Q.send({ op: 'blackout', space: space.id, on });
    } catch {
      Q.toast('BLACKOUT REQUEST FAILED · CHECK LINK', true);
    } finally {
      blackoutRequests.delete(space.id);
      Q.render();
    }
  }

  // Structure that forces a full rebuild. Live look / overlay / FX / GM / badges paint in place.
  function boardStructure(S) {
    const sid = S.id;
    const of = (section, pick) => Object.entries(Q.show[section] || {}).filter(([, o]) => o.space === sid).map(([id, o]) => [id, o.name, ...pick(o)]);
    return JSON.stringify([sid, S.name, S.fixtures.length, of('looks', L => [!!L.archived]), of('overlays', O => [!!O.hit, O.exclusive]),
      of('fx', X => [X.type, !!X.oneShot]), of('recordings', R => [!!R.loop, R.number]), !!(S.hasSafe || Q.spaceState(sid).safe), blackoutRequests.has(sid)]);
  }

  function paintBoard(el, S) {
    const st = Q.spaceState(S.id), sid = S.id;
    const nx = next[sid];
    const live = st.look || null;
    el.classList.toggle('air', !!st.onAir);
    el.classList.toggle('safe', !!st.safe);

    const air = el.querySelector('.airbtn');
    if (air) {
      air.classList.toggle('on', !!st.onAir);
      air.textContent = st.onAir ? 'ON AIR' : 'OFF AIR';
    }
    const prog = el.querySelector('.bh .tag:not(.man)');
    if (prog) {
      prog.className = 'tag' + (st.programmer ? (st.onStage ? ' prev' : '') : ' ghost');
      prog.title = st.onStage ? 'The programmer shows on stage (off air)' : 'Programmer held off stage while on air';
      prog.textContent = st.programmer ? `PROG ${st.programmer}${st.onStage ? ' ON STAGE' : ''}` : 'PROG';
    }
    const man = el.querySelector('.bh .tag.man');
    if (man) {
      man.classList.toggle('ghost', !st.manual);
      man.textContent = st.manual ? `M ${st.manual}` : 'M';
    }

    const status = el.querySelector('.shot-status');
    if (status) {
      const [program, queued] = status.children;
      const programName = Q.name('look', live).toUpperCase();
      const programB = program?.querySelector('b');
      if (programB) { programB.title = Q.name('look', live); programB.textContent = programName; }
      if (queued) {
        queued.className = nx === undefined ? '' : 'queued';
        const queuedB = queued.querySelector('b');
        if (queuedB) {
          queuedB.title = nx === undefined ? '' : Q.name('look', nx || null);
          queuedB.textContent = nx === undefined ? '—' : Q.name('look', nx || null).toUpperCase();
        }
      }
    }

    for (const btn of el.querySelectorAll('.lk button[data-shot]')) {
      const id = btn.dataset.shot;
      const lookId = id === '' ? '' : id;
      const onProgram = live === (lookId || null), isQueued = nx === lookId;
      btn.classList.toggle('cur', onProgram);
      btn.classList.toggle('nx', isQueued);
      if (onProgram) btn.setAttribute('aria-current', 'true'); else btn.removeAttribute('aria-current');
      btn.setAttribute('aria-pressed', String(isQueued));
      if (onProgram) btn.dataset.run = `fade:${sid}`; else delete btn.dataset.run;
      const badges = btn.querySelector('.shot-badges');
      if (badges) {
        const want = `${onProgram ? 'P' : ''}${isQueued ? 'N' : ''}`;
        if (badges.dataset.sig !== want) {
          badges.dataset.sig = want;
          badges.replaceChildren(...[
            onProgram ? h('span', { class: 'shot-badge program' }, 'PGM') : null,
            isQueued ? h('span', { class: 'shot-badge next' }, 'NEXT') : null].filter(Boolean));
        }
      }
    }

    const takeBtn = el.querySelector('.go .take');
    if (takeBtn) takeBtn.classList.toggle('armed', nx !== undefined);
    const backBtn = el.querySelector('.go [data-run^="via:back:"]');
    if (backBtn) {
      backBtn.disabled = st.back === undefined;
      backBtn.title = st.back !== undefined ? `BACK to ${Q.name('look', st.back)}` : 'Nothing to go back to';
    }

    for (const [kind, n] of [['ov', st.overlays?.length || 0], ['fx', st.fx?.length || 0], ['rec', st.rec ? 1 : 0]]) {
      const tab = el.querySelector(`.layer-tab[data-layer="${kind}"]`);
      if (!tab) continue;
      tab.classList.toggle('live', n > 0);
      const count = tab.querySelector('.n');
      if (count) count.textContent = String(n);
    }
    for (const btn of el.querySelectorAll('.overlay-controls button[data-run^="ov:"]')) {
      const id = btn.dataset.run.split(':')[2];
      const on = st.overlays?.find(o => o.overlay === id);
      btn.classList.toggle('on', !!on);
      setLv(btn.querySelector('.lv'), on && pct(on.level), '100%');
    }

    for (const wrap of el.querySelectorAll('.fx-controls .fxb')) {
      const btn = wrap.querySelector('button[data-run^="fx:"]');
      const kill = wrap.querySelector('button.kill');
      if (!btn) continue;
      const id = btn.dataset.run.split(':')[2];
      const on = st.fx?.find(o => o.fx === id);
      const hz = Number(on?.hz);
      const rate = Number.isFinite(hz) ? `${hz.toFixed(1)} HZ` : '0.0 HZ';
      btn.className = on ? 'run-layer on' : 'run-layer';
      setLv(btn.querySelector('.lv'), on && `${pct(on.level)} · ${rate}`, '100% · 0.0 HZ');
      if (kill) {
        kill.classList.toggle('ghost', !on);
        kill.disabled = !on;
        if (on) kill.removeAttribute('tabindex'); else kill.tabIndex = -1;
      }
    }
    for (const wrap of el.querySelectorAll('.rec-controls .fxb')) {
      const btn = wrap.querySelector('button[data-run^="rec:"]');
      const kill = wrap.querySelector('button.kill');
      if (!btn) continue;
      const on = st.rec && st.rec.rec === btn.dataset.run.split(':')[2] ? st.rec : null;
      btn.className = on && !on.out ? 'run-layer on' : 'run-layer';
      setLv(btn.querySelector('.lv'), on && `${pct(on.level)} · ${(on.ms / 1000).toFixed(0)} S`, '100% · 000 S');
      if (kill) {
        kill.classList.toggle('ghost', !on);
        kill.disabled = !on;
        if (on) kill.removeAttribute('tabindex'); else kill.tabIndex = -1;
      }
    }
    const fxN = st.fx?.length || 0;
    const fxFade = el.querySelector('.fx-controls .fx-fade');
    if (fxFade) fxFade.disabled = !fxN;
    const fxOff = el.querySelector('.fx-controls .fx-off');
    if (fxOff) {
      fxOff.disabled = !fxN;
      fxOff.classList.toggle('armed', !!fxN);
      fxOff.textContent = fxN ? `FX OFF · ${fxN}` : 'FX OFF';
    }
    const fxgmInput = el.querySelector('.fxgm input[type=range]');
    if (fxgmInput && !faderHeld(fxgmInput, `fxgm:${sid}`)) fxgmInput.value = String(st.fxgm ?? 100);
    const fxgmLabel = el.querySelector('.fxgm b.m');
    if (fxgmLabel) fxgmLabel.textContent = pct(st.fxgm ?? 100);

    const gmInput = el.querySelector('.gm:not(.fxgm) input[type=range]');
    const gmLabel = el.querySelector('.gm:not(.fxgm) b.m');
    if (gmInput && !faderHeld(gmInput, `gm:${sid}`)) gmInput.value = String(st.gm ?? 100);
    if (gmLabel) gmLabel.textContent = pct(st.gm ?? 100);

    el.classList.toggle('blackout', !!st.blackout);
    if (st.blackout) {
      el.dataset.blackout = 'true';
      el.setAttribute('aria-label', `${S.name} · BLACKOUT`);
    } else {
      delete el.dataset.blackout;
      el.removeAttribute('aria-label');
    }
    const blackout = el.querySelector('.gm:not(.fxgm) .blackout');
    if (blackout) {
      const busy = blackoutRequests.has(sid);
      blackout.disabled = busy;
      blackout.classList.toggle('on', !!st.blackout);
      blackout.classList.toggle('danger', !!st.blackout);
      blackout.setAttribute('aria-pressed', String(!!st.blackout));
      blackout.title = st.blackout ? 'Clear blackout' : 'Confirm blackout for this space';
      blackout.textContent = busy ? 'BLACKOUT…' : st.blackout ? 'BLACKOUT OFF' : 'BLACKOUT';
    }

    const clearManual = el.querySelector('.play-masters .row .mini');
    if (clearManual && clearManual.textContent === 'CLEAR MANUAL') clearManual.disabled = !st.manual;
    const safeBtn = el.querySelector('.safebtn');
    if (safeBtn) {
      safeBtn.classList.toggle('on', !!st.safe);
      safeBtn.textContent = st.safe ? 'WORK LIGHTS OFF' : 'WORK LIGHTS';
    }

    updateChannelPreview(S);
  }

  // Zone D: OVERLAYS / FX as tabs over one pane slot. The selected tab is outlined (folder tab); a hidden tab
  // with live layers shows a dot.
  function layers(S, st, panes) {
    const counts = { ov: st.overlays?.length || 0, fx: st.fx?.length || 0, rec: st.rec ? 1 : 0 };
    const kinds = LAYERS.map(([kind, label], i) => ({ kind, label, pane: panes[i] })).filter(k => k.pane);
    if (!kinds.length) return null;
    const stored = Q.store.get(layerKey(S.id));
    const active = kinds.some(k => k.kind === stored) ? stored : kinds[0].kind;
    return h('div', { class: 'play-layers', 'data-tab': active },
      h('div', { class: 'layer-tabs', role: 'tablist', 'aria-label': `${S.name} live layers` }, kinds.map(({ kind, label }) =>
        h('button', { class: `layer-tab ${kind}-tab${counts[kind] ? ' live' : ''}`, role: 'tab', 'data-layer': kind,
          onclick: e => showLayer(e.currentTarget.closest('.board'), kind) },
          h('span', { class: 'lt' }, label), h('b', { class: 'n' }, String(counts[kind]))))),
      h('div', { class: 'layer-panes' }, kinds.map(k => {
        k.pane.setAttribute('role', 'tabpanel');
        return k.pane;
      })));
  }

  function board(S) {
    const st = Q.spaceState(S.id), sid = S.id;
    // ARCHIVED looks get no button here; they still run by command, deck key, Companion, RossTalk and triggers.
    const looks = Object.entries(Q.show.looks).filter(([, L]) => L.space === sid && !L.archived);
    const ovs = Object.entries(Q.show.overlays).filter(([, O]) => O.space === sid);
    const fxs = Object.entries(Q.show.fx).filter(([, X]) => X.space === sid);
    const recs = Object.entries(Q.show.recordings || {}).filter(([, R]) => R.space === sid).sort(([, a], [, b]) => a.number - b.number);
    const recUp = id => { const r = Q.spaceState(sid).rec; return !!r && r.rec === id && !r.out; };
    const nx = next[sid];
    const live = st.look || null;
    const send = c => Q.send({ ...c, space: c.space ?? sid });
    // Up means running and not already fading out: a second tap then brings it back rather than stopping it again.
    // Read when pressed: paintBoard updates the button in place, so a level taken at build time would stay stale.
    const ovUp = id => Q.spaceState(sid).overlays?.some(o => o.overlay === id && o.run?.dir !== 'out');
    const fxUp = id => Q.spaceState(sid).bus?.some(o => o.recipe === id && o.run?.dir !== 'out');
    const clearPreview = () => {
      delete next[sid]; delete preview[sid];
      previewPending.delete(sid);
    };
    const queue = look => {
      const alreadyQueued = next[sid] === look;
      clearPreview();
      if (!alreadyQueued) { next[sid] = look; refreshPreviews(); }
      Q.feedback(`NEXT · ${S.name} · ${alreadyQueued ? 'CLEARED' : Q.name('look', look || null)}`);
      Q.render();
    };
    const take = (look = next[sid]) => {
      if (look === undefined) {
        Q.feedback('NEXT · PICK A LOOK FIRST', true);
        return Q.toast('PICK A LOOK FIRST: TAP IT, THEN TAKE', true);
      }
      const c = look ? { op: 'fire', look } : { op: 'release', space: sid };
      clearPreview();
      Q.render();
      return send(c);
    };
    const shot = (id, name) => {
      const onProgram = live === (id || null), isQueued = nx === id;
      return h('button', {
        class: [!id && 'home', onProgram && 'cur', isQueued && 'nx'].filter(Boolean).join(' '),
        title: id ? `${name}: select for NEXT` : 'RELEASE to home',
        'aria-current': onProgram ? 'true' : null,
        'aria-pressed': String(isQueued),
        'data-shot': id,
        'data-row': `look:${sid}:${id}`,
        'data-run': onProgram ? `fade:${sid}` : null,
        onclick: () => queue(id),
        ...(id ? { ondblclick: () => take(id), ...Q.contextMenu(() => lookMenu(id)) } : {}),
      }, h('span', { class: 'shot-name' }, name.toUpperCase()),
      h('span', { class: 'shot-badges', 'aria-hidden': 'true', 'data-sig': `${onProgram ? 'P' : ''}${isQueued ? 'N' : ''}` },
        onProgram ? h('span', { class: 'shot-badge program' }, 'PGM') : null,
        isQueued ? h('span', { class: 'shot-badge next' }, 'NEXT') : null));
    };
    const parts = {
      bh:
      h('div', { class: 'bh' },
        h('b', {}, S.name.toUpperCase()),
        h('button', { class: 'airbtn' + (st.onAir ? ' on' : ''), title: 'Tally: programmer held off stage on air', onclick: () => send({ op: 'onair', on: !Q.spaceState(sid).onAir }) }, st.onAir ? 'ON AIR' : 'OFF AIR'),
        h('span', { class: 'sp1' }),
        h('span', { class: 'tag' + (st.programmer ? (st.onStage ? ' prev' : '') : ' ghost'), title: st.onStage ? 'The programmer shows on stage (off air)' : 'Programmer held off stage while on air' }, st.programmer ? `PROG ${st.programmer}${st.onStage ? ' ON STAGE' : ''}` : 'PROG'),
        h('span', { class: 'tag hit man' + (st.manual ? '' : ' ghost'), title: 'MANUAL: live changes over the look; cleared on TAKE' }, st.manual ? `M ${st.manual}` : 'M')),
      status:
      h('div', { class: 'shot-status', role: 'group', 'aria-label': 'Playback status' },
        h('span', { class: 'program' }, h('span', { class: 'status-key' }, 'PROGRAM'),
          h('b', { title: Q.name('look', live) }, Q.name('look', live).toUpperCase())),
        h('span', { class: nx === undefined ? '' : 'queued' }, h('span', { class: 'status-key' }, 'NEXT'),
          h('b', { title: nx === undefined ? '' : Q.name('look', nx || null) }, nx === undefined ? '—' : Q.name('look', nx || null).toUpperCase()))),
      lk:
      h('div', { class: 'lk' }, looks.map(([id, look]) => shot(id, look.name)), shot('', 'HOME')),
      go:
      h('div', { class: 'go', role: 'group', 'aria-label': 'TAKE BACK RELEASE' },
        h('button', { class: 'take' + (nx !== undefined ? ' armed' : ''), 'data-run': `via:take:${sid} via:release:${sid}`, onclick: () => take() }, 'TAKE'),
        h('button', { title: st.back !== undefined ? `BACK to ${Q.name('look', st.back)}` : 'Nothing to go back to', 'data-run': `via:back:${sid}`, disabled: st.back === undefined, onclick: () => send({ op: 'back' }) }, 'BACK'),
        h('button', { class: 'danger', 'data-run': `via:release:${sid}`, onclick: async () => { if (await Q.confirm(`${S.name}: RELEASE to home? Clears overlays, FX, MANUAL and programmer.`, 'RELEASE', true)) send({ op: 'release' }); } }, 'RELEASE')),
      ov:
      ovs.length ? h('div', { class: 'sub layer-pane overlay-controls', 'data-layer': 'ov' },
        h('div', { class: 'layer-grid' }, ovs.map(([id, O]) => {
          const on = st.overlays?.find(o => o.overlay === id);
          return h('button', { class: `run-layer${on ? ' on' : ''}${O.hit ? ' hit' : ''}`, 'data-row': `ov:${sid}:${id}`, title: O.hit ? 'Hit: runs in, holds, releases itself' : O.exclusive ? `Exclusive: ${O.exclusive}` : 'Overlay in / out', 'data-run': `ov:${sid}:${id}`,
            onclick: () => send({ op: 'overlay', overlay: id, on: !!O.hit || !ovUp(id) }),
            ...Q.contextMenu(() => libMenu('overlay', id, [{ label: O.hit ? 'FIRE' : ovUp(id) ? 'OUT' : 'IN', run: () => send({ op: 'overlay', overlay: id, on: !!O.hit || !ovUp(id) }) }])) },
            h('span', { class: 'fx-name' }, O.name.toUpperCase()), lv(on && pct(on.level), '100%'));
        }))) : null,
      fx:
      fxs.length ? h('div', { class: 'sub layer-pane fx-controls', 'data-layer': 'fx', title: 'Effects run over the look; FXGM scales them' },
        h('div', { class: 'layer-grid' }, fxs.map(([id, X]) => {
          const on = st.fx?.find(o => o.fx === id);
          const hz = Number(on?.hz);
          const rate = Number.isFinite(hz) ? `${hz.toFixed(1)} HZ` : '0.0 HZ';
          return h('span', { class: 'fxb', 'data-row': `fx:${sid}:${id}` },
            h('button', { class: on ? 'run-layer on' : 'run-layer', title: `${X.type}: tap to fire, tap again to fade out`, 'data-run': `fx:${sid}:${id}`,
              onclick: () => send({ op: 'fx', fx: id, on: X.oneShot || !fxUp(id) }),
              ...Q.contextMenu(() => libMenu('fx', id, [
                { label: fxUp(id) ? 'FADE OUT' : 'FIRE', run: () => send({ op: 'fx', fx: id, on: !fxUp(id) }) },
                ...(fxUp(id) ? [{ label: 'RATE (BPM)', run: async () => {
                  const v = await Q.prompt(`${X.name}: rate in BPM (blank = show file rate)`, '');
                  if (v !== null) send({ op: 'fxrate', fx: id, rate: v === '' ? null : { bpm: Number(v) } });
                } }] : []),
              ])) },
              h('span', { class: 'fx-name' }, X.name.toUpperCase()), lv(on && `${pct(on.level)} · ${rate}`, '100% · 0.0 HZ', 'fxlv')),
            // The KILL key stays in the cell when the effect is off, so the row does not reflow.
            h('button', { class: 'mini kill' + (on ? '' : ' ghost'), disabled: !on, tabindex: on ? null : '-1', title: 'KILL: cut this effect now (no fade)',
              onclick: () => send({ op: 'fx', fx: id, on: false, cut: true }) }, 'KILL'));
        })),
        h('div', { class: 'layer-acts' }, h('button', { class: 'mini fx-fade', disabled: !st.fx?.length, title: 'Fade every effect out over its own OUT time; the look stays',
          onclick: () => send({ op: 'fx', fx: 'all', on: false }) }, 'FX FADE'),
        h('button', { class: 'mini fx-off' + (st.fx?.length ? ' armed' : ''), disabled: !st.fx?.length, title: 'Cut every effect now; the look stays',
          onclick: () => send({ op: 'fx', fx: 'all', on: false, cut: true }) }, st.fx?.length ? `FX OFF · ${st.fx.length}` : 'FX OFF'))) : null,
      rec:
      recs.length ? h('div', { class: 'sub layer-pane rec-controls', 'data-layer': 'rec', title: 'A recording replaces the levels of the universes it was recorded on, in this space' },
        h('div', { class: 'layer-grid' }, recs.map(([id, R]) => {
          const on = st.rec && st.rec.rec === id ? st.rec : null;
          return h('span', { class: 'fxb', 'data-row': `rec:${sid}:${id}` },
            h('button', { class: on && !on.out ? 'run-layer on' : 'run-layer', title: `${R.loop ? 'Loops' : 'Plays once'}: tap to play, tap again to fade out`, 'data-run': `rec:${sid}:${id}`,
              onclick: () => send({ op: 'rec', rec: id, on: !recUp(id) }),
              ...Q.contextMenu(() => [{ label: recUp(id) ? 'FADE OUT' : 'PLAY', run: () => send({ op: 'rec', rec: id, on: !recUp(id) }) },
                { label: 'EDIT', run: () => Q.setMode('edit').then(() => Q.go('recordings')) }]) },
              h('span', { class: 'fx-name' }, R.name.toUpperCase()), lv(on && `${pct(on.level)} · ${(on.ms / 1000).toFixed(0)} S`, '100% · 000 S', 'fxlv')),
            h('button', { class: 'mini kill' + (on ? '' : ' ghost'), disabled: !on, tabindex: on ? null : '-1', title: 'KILL: cut this recording now (no fade)',
              onclick: () => send({ op: 'rec', rec: id, on: false, cut: true }) }, 'KILL'));
        }))) : null,
      fxgm:
      fxs.length ? h('div', { class: 'gm fxgm', title: 'Effects grand master: scales effects only, never the look' },
        h('span', { class: 'k' }, 'FXGM'),
        h('input', { type: 'range', min: 0, max: 100, value: st.fxgm ?? 100, 'aria-label': `${S.name} effects grand master`,
          oninput: e => gm(sid, +e.target.value, false, 'fxgm'), onchange: e => gm(sid, +e.target.value, true, 'fxgm') }),
        h('b', { class: 'm' }, pct(st.fxgm ?? 100))) : null,
      gm:
      h('div', { class: 'gm' },
        h('span', { class: 'k' }, 'GM'),
        h('input', { type: 'range', min: 0, max: 100, value: st.gm ?? 100, 'aria-label': `${S.name} grand master`, oninput: e => gm(sid, +e.target.value), onchange: e => gm(sid, +e.target.value, true) }),
        h('b', { class: 'm' }, pct(st.gm ?? 100)),
        h('button', { class: 'mini blackout' + (st.blackout ? ' on danger' : ''), disabled: blackoutRequests.has(sid),
          title: st.blackout ? 'Clear blackout' : 'Confirm blackout for this space',
          'aria-pressed': String(!!st.blackout),
          // Live state: paintBoard updates the label in place without rebuilding, so a closed-over st.blackout stays stale.
          onclick: () => setBlackout(S, !Q.spaceState(sid).blackout) },
          blackoutRequests.has(sid) ? 'BLACKOUT…' : st.blackout ? 'BLACKOUT OFF' : 'BLACKOUT')),
      foot:
      h('div', { class: 'row' },
        h('button', { class: 'mini', disabled: !st.manual, onclick: () => send({ op: 'clear', layer: 'manual' }) }, 'CLEAR MANUAL'),
        h('button', { class: 'mini', 'data-action': 'snapshot', title: 'SNAPSHOT: record what is on stage now as a new look', onclick: async () => {
          const name = await Q.prompt(`${S.name}: name for a look of what is on stage now`);
          if (!name) return;
          // Look ids take no spaces: the id is made from the name, which is kept as the label.
          const base = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'snapshot';
          let id = base, n = 2;
          while (Object.hasOwn(Q.show.looks, id)) id = `${base}-${n++}`;
          send({ op: 'record', kind: 'look', id, name, mode: 'record', stage: true });
        } }, 'SNAPSHOT'),
        S.hasSafe || st.safe ? h('button', { class: 'safebtn' + (st.safe ? ' on' : ''), title: 'SAFE: work lights over everything. Tap again to release.',
          onclick: () => send({ op: 'panic', on: !Q.spaceState(sid).safe }) }, st.safe ? 'WORK LIGHTS OFF' : 'WORK LIGHTS') : null),
    };
    const cls = 'board' + (st.onAir ? ' air' : '') + (st.safe ? ' safe' : '') + (st.blackout ? ' blackout' : '');
    const section = h('section', {
      class: cls,
      'data-space': sid,
      'data-structure': boardStructure(S),
      'data-blackout': st.blackout ? 'true' : null,
      'aria-label': st.blackout ? `${S.name} · BLACKOUT` : null,
    }, parts.bh, parts.status,
      h('div', { class: 'play-shots' }, parts.lk, parts.go),
      layers(S, st, [parts.ov, parts.fx, parts.rec]),
      h('div', { class: 'play-masters' }, parts.gm, parts.fxgm, parts.foot),
      channelPreview(S));
    if (section.querySelector('.play-layers')) showLayer(section, section.querySelector('.play-layers').dataset.tab);
    return section;
  }
  // A fader drag sends at most every 80 ms, and the last value always. op: 'gm' or 'fxgm' (effects master).
  const gmT = {};
  // A fader is the operator's while it is pressed, and for a moment after each move (arrow keys, the state on its way
  // back). Focus alone is not a hold: it stays on the fader long after the move.
  const movedAt = {}, FADER_HOLD_MS = 700;
  const faderHeld = (input, key) => boardPressed === input || performance.now() - (movedAt[key] ?? -Infinity) < FADER_HOLD_MS;
  function gm(space, level, last = false, op = 'gm') {
    const key = `${op}:${space}`;
    movedAt[key] = performance.now();
    const previous = gmT[key];
    clearTimeout(previous?.t);
    if (last && previous?.level === level) {
      delete gmT[key];
      // The input event already applied this exact value; reuse its canonical response.
      previous.result.then(r => { if (!gmT[key] && r.ok !== false) Q.showResult(r.echo, r); });
      return;
    }
    const now = Date.now();
    if (last || !previous || now - previous.at > 80) {
      const result = Q.send({ op, space, level }, { quiet: !last });
      if (last) delete gmT[key];
      else gmT[key] = { at: now, level, result };
    } else previous.t = setTimeout(() => gm(space, level, false, op), 90);
  }

  // Full screen keeps the same hierarchy; a wider board gives the shot grid more room.
  const onResize = () => { if (Q.full) Q.render(); };
  const beginBoardPress = event => {
    if (event.button !== 0) return;
    const boards = $('#boards');
    if (!boards?.contains(event.target)) return;
    if (!event.target.closest?.('button, input[type=range]')) return;
    clearTimeout(boardReleaseTimer);
    boardPointer = event.pointerId; boardPressed = event.target;
  };
  const finishBoardPress = () => {
    clearTimeout(boardReleaseTimer);
    boardPointer = boardPressed = null;
    if (redrawAfterPress) { redrawAfterPress = false; Q.render(); }
  };
  const endBoardPress = event => {
    if (boardPointer === null || (event.type === 'blur' ? event.target !== window : event.pointerId !== boardPointer)) return;
    // Let pointerup produce its click before any queued render replaces the control.
    if (event.type === 'pointerup') boardReleaseTimer = setTimeout(finishBoardPress, 0);
    else finishBoardPress();
  };
  // FIND narrows the buttons on RUN (number, name, ID or tag). What is on program, queued or running never hides.
  let find = null;
  function applyFind() {
    const box = $('#boards'), count = $('#pfindn'); if (!box || !count) return;
    const q = (find?.value || '').trim().toLowerCase();
    const hit = (sect, id) => {
      const o = Q.show[sect]?.[id];
      return !q || (!!o && (String(o.number ?? '').startsWith(q) || String(o.name).toLowerCase().includes(q) || id.toLowerCase().includes(q) || (o.tags || []).some(t => t.toLowerCase().includes(q))));
    };
    const found = { LOOKS: 0, OVERLAYS: 0, FX: 0, RECORDINGS: 0 };
    const show = (el, kind, match, live) => { el.hidden = !(match || live); if (q && match) found[kind]++; };
    for (const b of box.querySelectorAll('.lk button[data-shot]')) {
      const id = b.dataset.shot; if (!id) continue;
      show(b, 'LOOKS', hit('looks', id), b.classList.contains('cur') || b.classList.contains('nx'));
    }
    for (const b of box.querySelectorAll('.overlay-controls button[data-run^="ov:"]')) show(b, 'OVERLAYS', hit('overlays', b.dataset.run.split(':')[2]), b.classList.contains('on'));
    for (const [sel, kind, sect, prefix] of [['.fx-controls', 'FX', 'fx', 'fx:'], ['.rec-controls', 'RECORDINGS', 'recordings', 'rec:']]) {
      for (const w of box.querySelectorAll(`${sel} .fxb`)) {
        const b = w.querySelector(`button[data-run^="${prefix}"]`);
        if (b) show(w, kind, hit(sect, b.dataset.run.split(':')[2]), b.classList.contains('on'));
      }
    }
    const parts = Object.entries(found).filter(([, n]) => n).map(([k, n]) => `${n} ${n === 1 ? k.replace(/S$/, '') : k}`);
    count.textContent = q ? parts.join(' · ') || 'NO MATCH' : '';
  }
  Q.addPage('playback', {
    mount(root) {
      find = Q.findBox('pfind', 'FIND: NUMBER, NAME OR TAG', applyFind);
      find.setAttribute('aria-label', 'Find a look, overlay or effect');
      find.addEventListener('keydown', e => { if (e.key === 'Escape') { e.preventDefault(); find.value = ''; applyFind(); find.blur(); } });
      root.append(h('div', { class: 'pad playpage' }, h('div', { class: 'row tabs', id: 'pfilter' }), h('div', { class: 'boards', id: 'boards' })));
      clearInterval(timer); timer = setInterval(() => { if (Object.keys(next).length) refreshPreviews(); }, 500);
      addEventListener('resize', onResize);
      addEventListener('pointerdown', beginBoardPress, true);
      for (const type of ['pointerup', 'pointercancel', 'blur']) addEventListener(type, endBoardPress, true);
    },
    leave() {
      clearInterval(timer);
      clearTimeout(boardReleaseTimer);
      removeEventListener('resize', onResize);
      removeEventListener('pointerdown', beginBoardPress, true);
      for (const type of ['pointerup', 'pointercancel', 'blur']) removeEventListener(type, endBoardPress, true);
      boardPointer = boardPressed = null; redrawAfterPress = false;
    },
    render() {
      this.draw();
      applyFind();
    },
    draw() {
      // One space: no ALL SPACES button, the board is that space.
      const single = Q.show.spaces.length === 1;
      if (single) filter = Q.show.spaces[0].id;
      if (!Q.show.spaces.some(space => space.id === filter)) filter = 'all';
      const spaces = Q.show.spaces.filter(S => filter === 'all' || S.id === filter);
      Q.wantLevels(spaces.map(S => S.id));
      const barKey = JSON.stringify([filter, Q.show.spaces.map(S => [S.id, S.name]), !!Q.state?.output?.kill, Q.full, Q.phone, Q.full && [Q.connected, Q.clockText()]]);
      Q.region($('#pfilter'), barKey, () => [
        h('span', { class: 'hd' }, 'PLAYBACK'),
        ...[...(single ? [] : [['all', 'ALL SPACES']]), ...Q.show.spaces.map(S => [S.id, S.name.toUpperCase()])].map(([id, l]) =>
          h('button', { class: filter === id ? 'sel' : '', onclick: () => {
            const changed = filter !== id || (id !== 'all' && Q.space !== id);
            filter = id; Q.store.set('qlx.play.filter', id);
            if (id !== 'all') Q.setSpace(id, true, false); else Q.render();
            if (changed) Q.feedback(`PLAYBACK VIEW · ${l}`);
          } }, l)),
        find, h('span', { class: 'count m', id: 'pfindn', role: 'status' }),
        h('span', { class: 'sp1' }),
        killButton(),
        Q.full ? h('span', { class: 'fullstat m' },
          Q.connected ? null : h('span', { class: 'tag air' }, 'NO LINK'),
          Q.clockText()) : null,
        Q.phone ? null : h('button', { class: 'fullbtn', title: Q.full ? 'Exit full screen (Escape)' : 'Full-screen playback', onclick: () => Q.setFull(!Q.full) },
          Q.full ? 'EXIT FULL SCREEN' : 'FULL SCREEN')].filter(Boolean));
      const box = $('#boards');
      // Full screen: as many columns as spaces, while each board keeps about 560 px; rows share the height.
      const n = spaces.length, cols = Math.max(1, Math.min(n, Math.floor((innerWidth - 24) / 560) || 1));
      box.style.gridTemplateColumns = Q.full ? `repeat(${cols}, minmax(0, 1fr))` : '';
      box.style.gridTemplateRows = Q.full && n ? `repeat(${Math.ceil(n / cols)}, minmax(0, 1fr))` : '';
      const sameSpaces = n === box.childElementCount && spaces.every((S, i) => box.children[i].dataset.space === S.id);
      const stale = (S, i) => box.children[i].dataset.structure !== boardStructure(S);
      if (sameSpaces && !spaces.some(stale)) {
        for (const [i, S] of spaces.entries()) paintBoard(box.children[i], S);
        return;
      }
      // Replacing a control between pointerdown and click can swallow the press, or take the fader out of the hand.
      if (boardPointer !== null) {
        redrawAfterPress = true;
        for (const S of spaces) {
          const el = box.querySelector(`.board[data-space="${CSS.escape(S.id)}"]`);
          if (el && el.dataset.structure === boardStructure(S)) paintBoard(el, S);
        }
        return;
      }
      Q.keepPlace(box, () => {
        if (!sameSpaces) return box.replaceChildren(...spaces.map(board));
        for (const [i, S] of spaces.entries()) if (stale(S, i)) box.children[i].replaceWith(board(S)); else paintBoard(box.children[i], S);
      });
    },
    onLevels() {
      for (const space of Q.show.spaces) updateChannelPreview(space);
    },
  });
})();
