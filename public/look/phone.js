// QLX web UI: the phone view.
// AC, Dec 6: "blocked or minimally usable on a phone screen". AC, Dec 13: "minimal set on phone, view only for most
// options, what's up, working.. Tablet needs full functionality."
// A phone (app.js: Q.phone) gets this page in every mode: no RUN/EDIT/SETUP, no programming, no command line, no setup.
//   STATUS   view only: link, pair, sACN, warnings, and per space LIVE look, fade, ON AIR, SAFE, BLACKOUT, GM,
//            PROGRAMMER / MANUAL counts, overlays and FX running.
//   CONTROL  one space: pick NEXT, TAKE, BACK, WORK LIGHTS. Off with PHONE_CONTROL = false (STATUS only).
// Every CONTROL button sends the same command as the PLAYBACK board's (TAKE LOOK day, BACK, SAFE).
(() => {
  const Q = window.QLX, { h } = Q;
  const PHONE_CONTROL = true;
  const TAB_KEY = 'qlx.phone.tab';
  const tab = () => (PHONE_CONTROL && sessionStorage.getItem(TAB_KEY) === 'control' ? 'control' : 'status');
  const setTab = id => { sessionStorage.setItem(TAB_KEY, id); Q.render(); };
  const next = {};   // space -> look id picked for NEXT ('' = home); per space, like PLAYBACK's
  // Same mid-click rebuild hazard as PLAYBACK: hold the phone board while a tap is in progress.
  let phonePointer = null, redrawAfterPress = false, phoneReleaseTimer = null;
  // STATUS reads /api/health (sACN, TSL, warnings) every few seconds while it is open.
  let health = null, healthErr = false, healthTimer = null;
  const pollHealth = async () => {
    try { const r = await Q.call('GET', '/api/health'); health = r && Number.isFinite(r.now) ? r : null; healthErr = !health; }
    catch { healthErr = true; }
    if (tab() === 'status') Q.render();
  };
  const startHealth = () => { if (healthTimer) return; pollHealth(); healthTimer = setInterval(pollHealth, 4000); };
  const stopHealth = () => { clearInterval(healthTimer); healthTimer = null; };

  const beginPhonePress = event => {
    if (event.button !== 0) return;
    const box = document.getElementById('ph');
    if (!box?.contains(event.target)) return;
    if (!event.target.closest?.('button')) return;
    clearTimeout(phoneReleaseTimer);
    phonePointer = event.pointerId;
  };
  const finishPhonePress = () => {
    clearTimeout(phoneReleaseTimer);
    phonePointer = null;
    if (redrawAfterPress) { redrawAfterPress = false; Q.render(); }
  };
  const endPhonePress = event => {
    if (phonePointer === null || (event.type === 'blur' ? event.target !== window : event.pointerId !== phonePointer)) return;
    if (event.type === 'pointerup') phoneReleaseTimer = setTimeout(finishPhonePress, 0);
    else finishPhonePress();
  };

  const U = s => String(s ?? '').toUpperCase();
  const names = (kind, list, key) => (list || []).map(o => U(Q.name(kind, o[key]))).join(' · ');

  // ---------- STATUS: view only ----------
  function sysChips() {
    const pair = Q.state?.pair || {};
    const sacn = health?.sacn;
    const chips = [];
    chips.push(['LINK', Q.connected ? 'OK' : 'DOWN', Q.connected ? 'ok' : 'bad']);
    if (!pair.paired) chips.push(['PAIR', pair.enabled ? 'WAITING' : 'OFF', pair.enabled ? 'warn' : '']);
    else {
      const role = U(pair.role || '—'), peerOk = pair.peer?.ok;
      chips.push(['PAIR', `${role}${pair.peer ? (peerOk ? ' · PEER OK' : ' · PEER DOWN') : ''}`, peerOk === false || pair.copyError ? 'bad' : role === 'SYNCING' ? 'warn' : 'ok']);
    }
    if (!health) chips.push(['OUTPUT', healthErr ? 'UNKNOWN' : '…', healthErr ? 'warn' : '']);
    else if (sacn?.disabled) chips.push(['OUTPUT', 'OFF', 'warn']);
    else {
      const sending = sacn?.outputs && sacn.outputs !== 'NONE';
      chips.push(['OUTPUT', `${sacn?.outputs || 'NONE'}${sacn?.errors ? ` · ${sacn.errors} ERR` : ''}`, sacn?.errors ? 'bad' : sending ? 'ok' : 'warn']);
    }
    if (health?.warnings) chips.push(['WARN', String(health.warnings), 'warn']);
    return h('div', { class: 'phsys' }, chips.map(([k, v, tone]) =>
      h('div', { class: `phchip ${tone}` }, h('span', {}, k), h('b', {}, v))));
  }

  const openControl = id => { Q.setSpace(id); setTab('control'); };
  function spaceCard(S) {
    const st = Q.spaceState(S.id);
    const fading = st.fade && st.fade.look !== undefined ? st.fade : null;
    const flags = [
      st.onAir && ['ON AIR', 'air'],
      st.safe && ['WORK LIGHTS', 'warn'],
      st.blackout && ['BLACKOUT', 'bad'],
      Number.isFinite(st.gm) && st.gm < 100 && [`GM ${st.gm}`, 'warn'],
      st.programmer && [`PROG ${st.programmerFixtures || st.programmer}`, 'edit'],
      st.manual && [`MAN ${st.manual}`, 'edit'],
    ].filter(Boolean);
    const rows = [
      ['LIVE', fading ? `${U(Q.name('look', fading.look))} ◂ FADE` : U(Q.name('look', st.look ?? null))],
      st.overlays?.length && ['OVL', names('overlay', st.overlays, 'overlay')],
      st.fx?.length && ['FX', names('fx', st.fx, 'fx')],
      st.rec && ['REC', U(Q.name('rec', st.rec.rec))],
    ].filter(Boolean);
    return h('div', { class: 'phcard' + (st.onAir ? ' air' : '') + (st.safe ? ' safe' : ''), 'data-space': S.id,
      ...(PHONE_CONTROL ? { role: 'button', tabindex: '0', 'aria-label': `${S.name}: open CONTROL`, onclick: () => openControl(S.id), onkeydown: e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openControl(S.id); } } } : {}) },
      h('div', { class: 'phcard-hd' }, h('b', {}, U(S.name || S.id)),
        h('span', { class: 'phflags' }, flags.length ? flags.map(([t, tone]) => h('span', { class: `tag ${tone}` }, t)) : h('span', { class: 'tag ghost' }, 'IDLE'))),
      rows.map(([k, v]) => h('div', { class: 'phrow' }, h('span', { class: 'k' }, k), h('span', { class: 'v' }, v))));
  }

  function renderStatus(root) {
    let box = root.querySelector('.phstatus');
    if (!box) { root.querySelector('.phctl')?.remove(); root.append(box = h('div', { class: 'phstatus', 'aria-live': 'polite' })); }
    startHealth();
    const spaces = Q.show?.spaces || [];
    box.replaceChildren(sysChips(),
      spaces.length ? h('div', { class: 'phcards' }, spaces.map(spaceCard)) : h('div', { class: 'dim m' }, 'NO SPACES'),
      h('div', { class: 'phnote' }, `${U(Q.show?.name)} · v${Q.state?.saved?.rev ?? 1}${Q.state?.saved?.pending ? ` +${Q.state.saved.pending}` : ''}`));
  }

  // ---------- tabs ----------
  function paintTabs(root) {
    if (!PHONE_CONTROL) { root.querySelector('.phtabs')?.remove(); return; }
    let bar = root.querySelector('.phtabs');
    if (!bar) root.prepend(bar = h('div', { class: 'seg phtabs', role: 'tablist' },
      [['status', 'STATUS'], ['control', 'CONTROL']].map(([id, l]) => h('button', { role: 'tab', 'data-tab': id, onclick: () => setTab(id) }, l))));
    for (const b of bar.querySelectorAll('button')) {
      const on = b.dataset.tab === tab();
      b.classList.toggle('sel', on); b.setAttribute('aria-selected', String(on));
    }
  }

  Q.addPage('phone', {
    keepsSelects: true,
    mount(root) {
      root.append(h('div', { class: 'ph', id: 'ph' }));
      addEventListener('pointerdown', beginPhonePress, true);
      for (const type of ['pointerup', 'pointercancel', 'blur']) addEventListener(type, endPhonePress, true);
    },
    leave() {
      clearTimeout(phoneReleaseTimer);
      stopHealth();
      removeEventListener('pointerdown', beginPhonePress, true);
      for (const type of ['pointerup', 'pointercancel', 'blur']) removeEventListener(type, endPhonePress, true);
      phonePointer = null; redrawAfterPress = false;
    },
    render() {
      const root = document.getElementById('ph'); if (!root) return;
      paintTabs(root);
      if (tab() === 'status') return renderStatus(root);
      stopHealth();
      renderControl(root);
    },
  });

  // ---------- CONTROL: one space ----------
  function spacePicker(sid) {
    const spaces = Q.show?.spaces || [];
    if (spaces.length < 2) return null;
    return h('select', { id: 'phspace', 'aria-label': 'Space', onchange: e => Q.setSpace(e.target.value) },
      spaces.map(S => h('option', { value: S.id, selected: S.id === sid }, U(S.name || S.id))));
  }

  function renderControl(root) {
    let box = root.querySelector('.phctl');
    if (!box) { root.querySelector('.phstatus')?.remove(); root.append(box = h('div', { class: 'phctl' })); }
    const S = Q.spaceOf(); if (!S) { box.replaceChildren(h('div', { class: 'dim m' }, 'NO SPACES')); return; }
    const sid = S.id, st = Q.spaceState(sid), live = st.look || null, nx = next[sid];
    const sel = document.getElementById('phspace'); if (sel && sel.value !== sid) sel.value = sid;
    const send = c => Q.send({ space: sid, ...c });
    // Handlers are built once per structure and kept across fast repaints, so they read NEXT when pressed, never a copy
    // taken at render time (a stale copy made TAKE say "PICK A LOOK FIRST" with a look highlighted).
    const pick = id => {
      const cur = next[sid];
      if (cur === id) delete next[sid]; else next[sid] = id;
      Q.feedback(`NEXT · ${cur === id ? 'CLEARED' : Q.name('look', id || null)}`);
      Q.render();
    };
    const take = () => {
      const want = next[sid];
      if (want === undefined) {
        Q.feedback('NEXT · PICK A LOOK FIRST', true);
        return Q.toast('PICK A LOOK FIRST, THEN TAKE', true);
      }
      delete next[sid];
      return send(want ? { op: 'fire', look: want } : { op: 'release' });
    };
    const looks = Object.entries(Q.show.looks).filter(([, L]) => L.space === sid && !L.archived);
    const structure = `${sid}|${Q.show.seq}|${looks.map(([id]) => id).join(',')}|${S.hasSafe ? 1 : 0}|${Q.show.spaces.length}`;
    if (box.dataset.structure === structure && box.querySelector('.phlooks')) {
      const stEl = box.querySelector('.phst');
      if (stEl) {
        stEl.classList.toggle('air', !!st.onAir);
        stEl.classList.toggle('safe', !!st.safe);
        const labels = stEl.querySelectorAll('b');
        if (labels[0]) labels[0].textContent = Q.name('look', live).toUpperCase();
        if (labels[1]) labels[1].textContent = nx === undefined ? '—' : Q.name('look', nx || null).toUpperCase();
        const tags = stEl.querySelectorAll('.tags .tag');
        if (tags[0]) tags[0].classList.toggle('ghost', !st.onAir);
        if (tags[1]) tags[1].classList.toggle('ghost', !st.safe);
        if (tags[2]) tags[2].classList.toggle('ghost', !!Q.connected);
      }
      for (const btn of box.querySelectorAll('.phlooks button[data-shot]')) {
        const id = btn.dataset.shot;
        const onProgram = live === (id || null), isQueued = nx === id;
        btn.className = `${id === '' ? 'home ' : ''}${onProgram ? 'cur ' : ''}${isQueued ? 'nx' : ''}`.trim();
        if (onProgram) btn.dataset.run = `fade:${sid}`; else delete btn.dataset.run;
      }
      const takeBtn = box.querySelector('.phgo .take');
      if (takeBtn) takeBtn.classList.toggle('armed', nx !== undefined);
      const backBtn = box.querySelector('.phgo [data-run^="via:back:"]');
      if (backBtn) backBtn.disabled = st.back === undefined;
      const safeBtn = box.querySelector('.phgo .safe');
      if (safeBtn) {
        safeBtn.className = 'safe' + (st.safe ? ' on' : '') + (S.hasSafe || st.safe ? '' : ' ghost');
        safeBtn.disabled = !(S.hasSafe || st.safe);
        safeBtn.textContent = st.safe ? 'WORK LIGHTS OFF' : 'WORK LIGHTS';
      }
      return;
    }
    if (phonePointer !== null) { redrawAfterPress = true; return; }
    box.dataset.structure = structure;
    box.replaceChildren(
      spacePicker(sid),
      h('div', { class: 'phst' + (st.onAir ? ' air' : '') + (st.safe ? ' safe' : '') },
        h('span', { class: 'k live' }, 'PROGRAM'), h('b', {}, Q.name('look', live).toUpperCase()),
        h('span', { class: 'k next' }, 'NEXT'), h('b', {}, nx === undefined ? '—' : Q.name('look', nx || null).toUpperCase()),
        h('div', { class: 'tags' },
          h('span', { class: 'tag air' + (st.onAir ? '' : ' ghost') }, 'ON AIR'),
          h('span', { class: 'tag warn' + (st.safe ? '' : ' ghost') }, 'WORK LIGHTS'),
          h('span', { class: 'tag air' + (Q.connected ? ' ghost' : '') }, 'NO LINK'))),
      h('div', { class: 'phlooks' },
        looks.map(([id, L]) => h('button', { class: (live === id ? 'cur ' : '') + (nx === id ? 'nx' : ''), 'data-shot': id, 'data-run': live === id ? `fade:${sid}` : null, onclick: () => pick(id) }, L.name.toUpperCase())),
        h('button', { class: 'home' + (nx === '' ? ' nx' : ''), 'data-shot': '', 'data-run': live === null ? `fade:${sid}` : null, onclick: () => pick('') }, 'HOME')),
      h('div', { class: 'phgo' },
        h('button', { class: 'take' + (nx !== undefined ? ' armed' : ''), 'data-run': `via:take:${sid} via:release:${sid}`, onclick: take }, 'TAKE'),
        h('button', { disabled: st.back === undefined, 'data-run': `via:back:${sid}`, onclick: () => send({ op: 'back' }) }, 'BACK'),
        h('button', { class: 'safe' + (st.safe ? ' on' : '') + (S.hasSafe || st.safe ? '' : ' ghost'), disabled: !(S.hasSafe || st.safe), title: 'SAFE: work lights over everything',
          onclick: () => send({ op: 'panic', on: !Q.spaceState(sid).safe }) }, st.safe ? 'WORK LIGHTS OFF' : 'WORK LIGHTS')),
    );
  }
})();
