// QLX sACN view: live network activity from the look server's sACN monitor (src/sacn-monitor.js), over the
// WebSocket ({ type: 'sacn', universe }) four times a second. Read only; WATCH only adds a multicast group to listen on.
(() => {
  const $ = s => document.querySelector(s);
  const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const store = { get: k => { try { return localStorage.getItem(k); } catch { return null; } }, set: (k, v) => { try { localStorage.setItem(k, v); } catch {} } };
  const qs = new URLSearchParams(location.search);
  if (qs.get('embed') === '1') document.body.classList.add('sacn-embed');
  let sel = +(qs.get('u') || store.get('qlx.sacn.u') || 0) || null;
  let fmt = store.get('qlx.sacn.fmt') || 'pct', view = store.get('qlx.sacn.view') || 'lvl';
  let snap = null, hov = -1, pin = -1, ws = null;
  // Show patch: universe:address -> { hue, id, label } for outline + inspector (not drawn into grid cells).
  let patch = new Map();
  // Universe -> the space that owns it, so the list can show which universes sit together.
  let spaceOf = new Map();
  const SPACE_HUE = [210, 168, 262, 28, 332, 145];
  const hueOf = s => { let n = 0; for (let i = 0; i < String(s).length; i++) n = (n * 33 + String(s).charCodeAt(i)) % 360; return n; };
  const footprintOf = m => {
    if (!m) return 1;
    if (Number(m.footprint) > 0) return Number(m.footprint);
    const slots = Array.isArray(m.slots) ? m.slots : Array.isArray(m.params) ? m.params : [];
    return Math.max(1, slots.length);
  };
  async function loadPatch() {
    const doc = await fetch('/api/show').then(r => r.json()).catch(() => null);
    if (!doc) return;
    const owned = new Map();
    let nSpace = 0;
    for (const [id, S] of Object.entries(doc.spaces || {})) {
      if (id.startsWith('_')) continue;
      const list = Array.isArray(S.universes) ? S.universes : Object.keys(S.universes || {});
      const hue = SPACE_HUE[nSpace % SPACE_HUE.length];
      nSpace++;
      for (const u of list) owned.set(Number(u), { id, name: S.name || id, hue });
    }
    spaceOf = owned;
    if (!doc.fixtures) { if (snap) render(); return; }
    const map = new Map();
    for (const [id, F] of Object.entries(doc.fixtures)) {
      if (id.startsWith('_') || F.universe == null || F.address == null) continue;
      const mode = doc.profiles?.[F.profile]?.modes?.[F.mode];
      const fp = footprintOf(mode);
      const hue = hueOf(F.profile || id);
      const label = F.label || id;
      for (let a = Number(F.address); a < Number(F.address) + fp && a <= 512; a++) {
        map.set(`${Number(F.universe)}:${a}`, { hue, id, label, start: Number(F.address), span: fp });
      }
    }
    patch = map; if (snap) render(); else paint();
  }

  // One colour per CID, steady across refreshes.
  const PAL = ['#2d8cff', '#2fd27a', '#f0b429', '#a26bff', '#ff6b9a', '#3fd0d4', '#ff9f0a', '#c3e14b', '#e36bff', '#8bb8ff'];
  const colourOf = cid => { let h = 0; for (const ch of cid || '') h = (h * 31 + ch.charCodeAt(0)) >>> 0; return PAL[h % PAL.length]; };
  const b64 = s => Uint8Array.from(atob(s || ''), c => c.charCodeAt(0));
  const shortCid = c => (c ? `${c.slice(0, 8)}-${c.slice(8, 12)}-${c.slice(12, 16)}-${c.slice(16, 20)}-${c.slice(20)}` : '');
  const age = ms => (ms < 1000 ? `${ms} ms` : ms < 60000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.round(ms / 60000)} min`);
  const val = v => (fmt === 'dec' ? String(v) : fmt === 'hex' ? v.toString(16).toUpperCase().padStart(2, '0') : String(Math.round(v * 100 / 255)));

  // ---- 512-slot grid ----
  const grid = $('#grid'), cells = [];
  for (let k = 0; k < 512; k++) {
    const i = document.createElement('i'); i.innerHTML = `<s>${k + 1}</s><b></b>`; i.dataset.k = k;
    grid.append(i); cells.push(i);
  }
  grid.addEventListener('pointermove', e => { const k = +(e.target.closest('i')?.dataset.k ?? -1); if (k !== hov) { cells[hov]?.classList.remove('hov'); hov = k; cells[k]?.classList.add('hov'); slotInfo(); } });
  grid.addEventListener('pointerleave', () => { cells[hov]?.classList.remove('hov'); hov = -1; slotInfo(); });
  grid.addEventListener('click', e => { const k = +(e.target.closest('i')?.dataset.k ?? -1); if (k < 0) return; pin = pin === k ? -1 : k; cells.forEach((c, i) => c.classList.toggle('pin', i === pin)); slotInfo(); });

  function seg(id, cur, set) {
    for (const b of $(id).children) { b.classList.toggle('sel', (b.dataset.f || b.dataset.v) === cur); b.onclick = () => { set(b.dataset.f || b.dataset.v); seg(id, b.dataset.f || b.dataset.v, set); paint(); }; }
  }
  seg('#fmt', fmt, v => { fmt = v; store.set('qlx.sacn.fmt', v); });
  seg('#view', view, v => { view = v; store.set('qlx.sacn.view', v); });

  let L = null;   // decoded slots of the selected universe
  function decode() {
    const s = snap?.slots;
    L = s && s.universe === sel ? { lv: b64(s.levels), pr: b64(s.prio), wn: b64(s.winner), src: s.sources } : null;
  }
  function paint() {
    for (let k = 0; k < 512; k++) {
      const c = cells[k], b = c.lastChild;
      if (!L) { b.textContent = ''; c.style.setProperty('--h', '0%'); c.classList.add('z'); }
      else {
        const w = L.wn[k], v = L.lv[k], p = L.pr[k], cid = w === 255 ? null : L.src[w];
        const quiet = w === 255 || (view === 'lvl' && v === 0);
        c.classList.toggle('z', quiet);
        if (view === 'lvl') { b.textContent = quiet ? '' : val(v); c.style.setProperty('--h', quiet ? '0%' : `${(v * 100 / 255).toFixed(1)}%`); }
        else if (view === 'pri') { b.textContent = w === 255 ? '' : String(p); c.style.setProperty('--h', `${(p * 100 / 200).toFixed(1)}%`); }
        else { b.textContent = w === 255 ? '' : String(w + 1); c.style.setProperty('--h', w === 255 ? '0%' : '100%'); }
        c.style.setProperty('--c', cid ? colourOf(cid) : 'transparent');
      }
      const fx = patch.get(`${sel}:${k + 1}`);
      c.classList.toggle('fx', fx != null);
      if (fx != null) c.style.setProperty('--fh', String(fx.hue));
    }
    slotInfo();
  }
  function slotInfo() {
    const el = $('#slot'); if (!el) return;
    const set = (k, v) => { const n = el.querySelector(`[data-k="${k}"]`); if (n && n.textContent !== v) { n.textContent = v; n.title = v; } };
    const k = hov >= 0 ? hov : pin;
    if (k < 0) { set('address', '—'); set('level', '—'); set('source', 'HOVER AN ADDRESS'); set('fixture', '—'); return; }
    const addr = k + 1;
    let level = '—', source = '—';
    if (L) {
      const w = L.wn[k], v = L.lv[k], cid = w === 255 ? null : L.src[w];
      const s = cid && snap?.sources.find(x => x.cid === cid);
      level = w === 255 ? 'NO SOURCE' : `${Math.round(v * 100 / 255)}% · DMX ${v} · 0x${v.toString(16).toUpperCase().padStart(2, '0')} · PRI ${L.pr[k]}`;
      source = w === 255 ? 'NONE' : (s?.name || shortCid(cid));
    }
    const fx = patch.get(`${sel}:${addr}`);
    const fixture = fx
      ? `${fx.label} · #${fx.id} · ${fx.start}–${fx.start + fx.span - 1}`
      : 'UNPATCHED';
    set('address', String(addr));
    set('level', level);
    set('source', source);
    set('fixture', fixture);
    if (snap) feedbackTable();
  }

  // ---- tables ----
  const rate = n => `${Number(n || 0).toFixed(1)}/s`;
  // Level map per universe in the list (AC, Dec 14; Dec 15: legible). Brighter = higher. Idle rows: 64 x 8 strip.
  // The selected row: 32 x 16, square cells with a gap, so every address is readable. Shared with DIAGNOSTICS > sACN.
  function drawMini(cv, mini, hue, big) {
    if (!cv) return;
    const cols = big ? 32 : 64, rows = 512 / cols, cw = big ? 8 : 4, gap = 1;
    const key = `${mini || ''}|${hue ?? ''}|${big ? 1 : 0}`;
    if (cv.dataset.key === key) return;
    cv.dataset.key = key;
    if (cv.height !== rows * cw) { cv.width = cols * cw; cv.height = rows * cw; }
    const g = cv.getContext('2d'); if (!g) return;
    const lv = mini ? b64(mini) : null, hh = hue ?? 210;
    const rgb = (l, sat) => { const a = sat * Math.min(l, 1 - l), f = n => { const k = (n + hh / 30) % 12; return Math.round(255 * (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1)))); }; return `rgb(${f(0)},${f(8)},${f(4)})`; };
    g.fillStyle = "#0a0d11"; g.fillRect(0, 0, cv.width, cv.height);
    const base = rgb(0.22, 0.12);
    for (let k = 0; k < 512; k++) {
      const v = lv ? lv[k] : 0;
      g.fillStyle = v ? rgb(0.25 + 0.55 * v / 255, 0.65) : base;
      g.fillRect((k % cols) * cw, Math.floor(k / cols) * cw, cw - gap, cw - gap);
    }
  }
  function universes() {
    const us = snap.universes;
    const box = $('#us');
    if (!sel && us.length) { sel = (us.find(u => u.live) || us[0]).universe; send(); }
    // Rebuild only when the universe list or its spaces change. A rate tick updates the numbers in place,
    // so the row under the pointer is not thrown away four times a second.
    const key = us.map(u => `${u.universe}:${spaceOf.get(u.universe)?.id || ''}`).join(',');
    if (box.dataset.key !== key) {
      box.dataset.key = key;
      let prev = null;
      box.replaceChildren(...(us.length ? us.flatMap(u => {
        const sp = spaceOf.get(u.universe);
        const id = sp?.id || '';
        const head = id !== prev ? Object.assign(document.createElement('div'), { className: 'ugroup', textContent: sp ? sp.name.toUpperCase() : 'NO SPACE' }) : null;
        if (head && sp) head.style.setProperty('--sh', sp.hue);
        prev = id;
        const b = document.createElement('button');
        b.className = 'ur'; b.dataset.u = String(u.universe);
        if (sp) { b.classList.add('sp'); b.style.setProperty('--sh', sp.hue); }
        b.innerHTML = '<span class="n"></span><span class="src"></span><span class="rate"></span><span class="f"></span>'
          + `<canvas class="mini" width="256" height="32" aria-hidden="true"></canvas>`;
        b.onclick = () => { sel = +b.dataset.u; store.set('qlx.sacn.u', sel); send(); render(); };
        return head ? [head, b] : [b];
      }) : [Object.assign(document.createElement('div'), { className: 'dim', textContent: 'NO UNIVERSES' })]));
    }
    for (const u of us) {
      const b = box.querySelector(`[data-u="${u.universe}"]`); if (!b) continue;
      b.classList.toggle('sel', u.universe === sel);
      b.classList.toggle('idle', !u.live);
      b.querySelector('.n').textContent = String(u.universe);
      b.querySelector('.src').textContent = `${u.live} SRC${u.topPriority != null ? ` · PRI ${u.topPriority}` : ''}`;
      b.querySelector('.rate').textContent = rate(u.pps);
      const fl = [u.contention ? '<span class="flag warn">MERGE</span>' : '', u.sources.some(s => s.pap) ? '<span class="flag">PAP</span>' : '',
        u.sources.some(s => s.sync) ? `<span class="flag">SYNC ${u.sources.find(s => s.sync).sync}</span>` : '', u.sources.some(s => s.preview) ? '<span class="flag">PREVIEW</span>' : '',
        !u.sources.length && u.discoveredBy.length ? '<span class="flag">DISC</span>' : '', u.watched && !u.joined ? '<span class="flag bad">NOT JOINED</span>' : ''].join('');
      const f = b.querySelector('.f');
      if (f.dataset.fl !== fl) { f.dataset.fl = fl; f.innerHTML = fl || '&nbsp;'; }
      drawMini(b.querySelector('canvas.mini'), u.mini, spaceOf.get(u.universe)?.hue, u.universe === sel);
    }
    const sync = snap.syncs.length ? snap.syncs.map(y => `ADDR ${y.address} · ${rate(y.pps)} · ${y.sources.length} SRC`).join('\n') : '—';
    const syncEl = $('#sync');
    if (syncEl.textContent !== sync) syncEl.textContent = sync;
  }
  // Rebuild a table only when the rows change. A packet count updates the cell, so the columns do not move.
  function liveTable(el, key, heads, rows) {
    if (el.dataset.key !== key) {
      el.dataset.key = key;
      el.innerHTML = `<thead><tr>${heads.map(h => `<th class="${h[1] || ''}">${h[0]}</th>`).join('')}</tr></thead><tbody></tbody>`;
    }
    const tb = el.tBodies[0];
    const want = rows.map(r => r.key).join('|');
    const put = (tr, r) => {
      tr.className = r.cls || '';
      [...tr.children].forEach((td, i) => {
        const c = r.cells[i];
        if (td.dataset.h !== c.html) { td.dataset.h = c.html; td.innerHTML = c.html; }
        td.className = c.cls || '';
      });
    };
    if (tb.dataset.keys !== want) {
      tb.dataset.keys = want;
      tb.replaceChildren(...(rows.length ? rows.map(r => {
        const tr = document.createElement('tr');
        tr.dataset.k = r.key;
        tr.innerHTML = r.cells.map(() => '<td></td>').join('');
        put(tr, r);
        return tr;
      }) : [Object.assign(document.createElement('tr'), { innerHTML: `<td colspan="${heads.length}" class="dim">NO SOURCES</td>` })]));
      return;
    }
    for (const r of rows) { const tr = tb.querySelector(`[data-k="${CSS.escape(r.key)}"]`); if (tr) put(tr, r); }
  }
  const cell = (html, cls = '') => ({ html: String(html), cls });
  const num = (v, cls = '') => cell(v, `num ${cls}`.trim());
  function uSources() {
    const u = snap.universes.find(x => x.universe === sel);
    $('#uh').textContent = sel ? `UNIVERSE ${sel}` : '—';
    const rows = (u?.sources || []).map(t => {
      const s = snap.sources.find(x => x.cid === t.cid) || {};
      const state = t.terminated ? '<span class="bad">TERMINATED</span>' : t.preview ? 'PREVIEW' : t.live ? '<span class="ok">LIVE</span>' : 'LOST';
      return { key: t.cid, cls: t.live ? '' : 'off', cells: [
        cell(`<span class="sw" style="background:${colourOf(t.cid)}"></span>${esc(t.name || '—')}`),
        cell(esc(s.ip || '')), num(t.priority ?? '—'), num(rate(t.pps)), num(t.packets), num(t.seqErrors, t.seqErrors ? 'bad' : ''),
        cell(t.sync || '—', 'num'), num(t.slots), cell(state, 'st'), cell(age(t.ageMs), 'num'), cell(esc(shortCid(t.cid)), 'cid'),
      ] };
    });
    liveTable($('#usrc'), 'u', [['SOURCE'], ['IP'], ['PRI', 'num'], ['PKT/S', 'num'], ['PKTS', 'num'], ['SEQ ERR', 'num'], ['SYNC', 'num'], ['SLOTS', 'num'], ['STATE', 'st'], ['LAST', 'num'], ['CID']], rows);
  }
  function sources() {
    const rows = snap.sources.map(s => ({ key: s.cid, cls: s.online ? '' : 'off', cells: [
      cell(`<span class="sw" style="background:${colourOf(s.cid)}"></span>${esc(s.name || '—')}${s.own ? ' <span class="flag">THIS BOX</span>' : ''}`),
      cell(esc(s.ip)), cell(esc(s.universes.join(', '))), cell(s.discovered ? esc(s.discovered.join(', ')) : '—'),
      num(rate(s.pps)), num(s.packets), num(s.seqErrors, s.seqErrors ? 'bad' : ''),
      cell(s.own ? (s.onWire ? '<span class="ok">YES</span>' : '<span class="warn">NOT HEARD</span>') : '—', 'st'),
      cell(s.online ? '<span class="ok">ONLINE</span>' : 'OFFLINE', 'st'), cell(age(s.ageMs), 'num'), cell(esc(shortCid(s.cid)), 'cid'),
    ] }));
    liveTable($('#src'), 'all', [['SOURCE'], ['IP'], ['UNIVERSES'], ['DISCOVERY'], ['PKT/S', 'num'], ['PKTS', 'num'], ['SEQ ERR', 'num'], ['ON WIRE', 'st'], ['STATE', 'st'], ['LAST', 'num'], ['CID']], rows);
  }
  // Design Book feedback table: live non-zero (or pinned) slots with reserved shell; updates cells in place.
  function feedbackTable() {
    const el = $('#fbtab'); if (!el) return;
    const focus = hov >= 0 ? hov : pin;
    const rows = [];
    // PRI only where live sources on this universe differ; otherwise it is one value already in the universe header.
    const su = snap?.universes.find(x => x.universe === sel);
    const showPri = !!su && new Set(su.sources.filter(x => x.live).map(x => x.priority)).size > 1;
    if (L) {
      for (let k = 0; k < 512; k++) {
        const w = L.wn[k], v = L.lv[k];
        if (w === 255 || (view === 'lvl' && v === 0 && k !== focus)) continue;
        const cid = w === 255 ? null : L.src[w];
        const s = cid && snap?.sources.find(x => x.cid === cid);
        const fx = patch.get(`${sel}:${k + 1}`);
        const level = w === 255 ? '—' : (fmt === 'dec' ? String(v) : fmt === 'hex' ? v.toString(16).toUpperCase().padStart(2, '0') : `${Math.round(v * 100 / 255)}%`);
        rows.push({
          key: String(k + 1),
          cls: k === focus ? 'pin' : (w === 255 ? 'off' : ''),
          cells: [
            num(k + 1),
            cell(level, 'num'),
            cell(esc(s?.name || (cid ? shortCid(cid) : '—'))),
            cell(esc(fx ? `${fx.label} · #${fx.id}` : '—')),
            ...(showPri ? [num(w === 255 ? '—' : L.pr[k])] : []),
          ],
        });
        if (rows.length >= 64) break;
      }
    }
    liveTable(el, showPri ? 'fb-pri' : 'fb', [['ADDR', 'num'], ['LEVEL', 'num'], ['SOURCE'], ['FIXTURE'], ...(showPri ? [['PRI', 'num']] : [])], rows);
  }
  function render() {
    if (!snap) return;
    const pps = snap.universes.reduce((a, u) => a + u.pps, 0);
    $('#tot').innerHTML = `${snap.sources.filter(s => s.online).length} SRC · ${snap.universes.filter(u => u.live).length} UNIV LIVE · ${Math.round(pps)} PKT/S · ${snap.packets} PKTS${snap.bad ? ` · <span class="warn">${snap.bad} NOT E1.31</span>` : ''}${snap.listening ? '' : demo ? ' · DEMO: OWN OUTPUT ONLY' : ' · <span class="bad">NOT LISTENING</span>'}${snap.lastError ? ` · <span class="bad">${esc(snap.lastError)}</span>` : ''}`;
    universes(); uSources(); sources(); decode(); paint(); feedbackTable();
  }

  // ---- feed ----
  let demo = false; // the public demo listens to nothing on purpose
  fetch('/api/demo').then(r => r.json()).then(r => { demo = !!r.demo; }).catch(() => {});
  function send() { if (ws?.readyState === 1) ws.send(JSON.stringify({ type: 'sacn', on: true, universe: sel, mini: true })); }
  function connect() {
    ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`);
    ws.onopen = () => { $('#link').innerHTML = '<span class="ok">LINKED</span>'; send(); };
    ws.onmessage = e => { const m = JSON.parse(e.data); if (m.type === 'sacn') { snap = m; render(); } };
    ws.onclose = () => { $('#link').innerHTML = '<span class="bad">NO SERVER</span>'; setTimeout(connect, 1500); };
  }
  fetch('/api/sacn').then(r => r.json()).then(r => { if (!r.ok) $('#tot').innerHTML = `<span class="warn">${esc(r.message === 'SACN MONITOR OFF' ? 'sACN MONITOR OFF' : r.message)}</span>`; }).catch(() => {});
  $('#watch').onsubmit = async e => {
    e.preventDefault();
    const u = +$('#wu').value;
    const r = await fetch('/api/sacn/watch', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ universe: u }) }).then(x => x.json());
    if (r.ok) { sel = u; store.set('qlx.sacn.u', u); $('#wu').value = ''; send(); }
    else $('#tot').innerHTML = `<span class="warn">${esc(r.message)}</span>`;
  };
  connect();
  slotInfo();
  loadPatch();
  setInterval(loadPatch, 15000);

  // ---- CAPTURE: record the merged levels, import into the show (docs/design/capture.md). Universe: the selected one, else every live one. ----
  const rec = { st: null, imp: null };
  let saved = ''; // the last SAVE AS RECORDING answer, kept over the 2 s poll
  const post = (url, body) => fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) }).then(x => x.json()).catch(() => ({ ok: false, message: 'NO ANSWER' }));
  async function recPost(body) { saved = ''; const r = await post('/api/capture', body); rec.st = r; recDraw(r.message); }
  const recUs = () => (sel ? { universes: [sel] } : {});
  function recDraw(msg) {
    const st = rec.st; if (!st) return;
    const run = st.recording;
    $('#recbtn').hidden = !!run; $('#recrun').hidden = !run;
    $('#radd').hidden = !run || run.mode !== 'step';
    $('#recmsg').textContent = msg || saved || (run ? `RECORDING ${run.mode.toUpperCase()}` : st.monitor === false ? 'SACN MONITOR OFF' : `LIVE ${(st.live || []).join(', ') || 'NONE'}`);
    const list = st.captures || [];
    const box = $('#reclist'); const key = JSON.stringify(list);
    if (box.dataset.k === key) return;
    box.dataset.k = key;
    box.innerHTML = list.length ? `<table class="t"><thead><tr><th>NAME</th><th>MODE</th><th>UNIV</th><th class="num">SIZE</th><th></th></tr></thead><tbody>` + list.map(c =>
      `<tr><td>${esc(c.name)}${c.open ? ' <span class="warn">REC</span>' : ''}</td><td>${esc(c.mode.toUpperCase())}</td><td>${(c.universes || []).join(',')}</td>` +
      `<td class="num">${c.mode === 'timeline' ? `${c.events} EV ${(c.durationMs / 1000).toFixed(1)} S` : `${c.cues} CUE`}</td>` +
      `<td class="acts">${c.mode === 'timeline' || c.open ? '' : `<a href="#" data-imp="${esc(c.id)}">IMPORT</a> `}${c.open || c.mode === 'step' ? '' : `<a href="#" data-save="${esc(c.id)}">SAVE AS RECORDING</a> `}<a href="/api/capture?id=${esc(c.id)}" download="${esc(c.name)}.json">JSON</a> <a href="#" data-del="${esc(c.id)}">DEL</a></td></tr>`).join('') + '</tbody></table>' : '';
  }
  // IMPORT: preview first (nothing written), then IMPORT writes one look per cue.
  async function impPreview(msg) {
    const i = rec.imp; if (!i) return;
    const r = await post('/api/capture/import', { id: i.id, unit: i.unit, cue: i.cue || undefined, apply: false });
    const el = $('#capimp'); el.hidden = false;
    const cap = (rec.st?.captures || []).find(c => c.id === i.id);
    const head = `<div class="caphd"><b>IMPORT ${esc(cap?.name || '')}</b>` +
      `<span class="seg" id="iunit">${[['255', '0-255'], ['100', '0-100'], ['pct', 'PCT']].map(([v, l]) => `<button data-u="${v}"${i.unit === v ? ' class="sel"' : ''}>${l}</button>`).join('')}</span>` +
      `${cap && cap.cues > 1 ? `<select id="icue"><option value="">ALL ${cap.cues} CUES</option>${Array.from({ length: cap.cues }, (_, n) => `<option value="${n + 1}"${i.cue === n + 1 ? ' selected' : ''}>CUE ${n + 1}</option>`).join('')}</select>` : ''}</div>`;
    if (!r.ok) { el.innerHTML = head + `<div class="bad">${esc(r.message || 'FAILED')}</div><div class="caphd"><button id="icancel">CLOSE</button></div>`; wireImp(); return; }
    const pv = r.preview; let n = 0;
    const rows = pv.cues.map(c => c.looks.map(l => { n++; return `<div><b>${esc(l.id.toUpperCase())}</b> ${esc(l.name)} · ${esc(l.space.toUpperCase())} · ${l.fixtures} FIXTURES</div>` +
      `<div class="dim">${l.rows.slice(0, 8).map(x => `${esc(x.label)} ${x.level}`).join(' · ')}${l.rows.length > 8 ? ` · +${l.rows.length - 8}` : ''}</div>`; }).join('') +
      (c.skipped.length ? `<div class="warn">CUE ${c.n} SKIPPED: ${c.skipped.map(x => `${esc(x.f)} ${esc(x.why)}`).join(', ')}</div>` : '') +
      (c.unmappedCount ? `<div class="warn">CUE ${c.n} UNPATCHED, DROPPED: ${c.unmappedCount} ADDR (${esc(c.unmapped.join(' · '))})</div>` : '')).join('');
    el.innerHTML = head + `<div class="dim">LEVELS ${esc(pv.unit)} · ${esc(pv.rounding)}</div>` + rows +
      `<div class="caphd"><button id="iapply">IMPORT ${n} LOOK${n === 1 ? '' : 'S'}</button><button id="icancel">CANCEL</button><span id="imsg" class="dim">${esc(msg || '')}</span></div>`;
    wireImp();
  }
  function wireImp() {
    $('#icancel').onclick = () => { rec.imp = null; $('#capimp').hidden = true; };
    $('#iunit')?.addEventListener('click', e => { const u = e.target.dataset?.u; if (u) { rec.imp.unit = u; impPreview(); } });
    const c = $('#icue'); if (c) c.onchange = () => { rec.imp.cue = Number(c.value) || 0; impPreview(); };
    const a = $('#iapply'); if (a) a.onclick = async () => {
      const i = rec.imp; a.disabled = true;
      const r = await post('/api/capture/import', { id: i.id, unit: i.unit, cue: i.cue || undefined, apply: true });
      if (r.ok) { $('#capimp').innerHTML = `<div class="ok">${esc(r.message)}</div><div class="caphd"><button id="icancel">CLOSE</button></div>`; wireImp(); }
      else { a.disabled = false; $('#imsg').textContent = r.message || 'FAILED'; }
    };
  }
  $('#rsnap').onclick = () => recPost({ op: 'snapshot', ...recUs() });
  $('#rstep').onclick = () => recPost({ op: 'step', ...recUs() });
  $('#rtl').onclick = () => recPost({ op: 'timeline', ...recUs() });
  $('#radd').onclick = () => recPost({ op: 'stepadd' });
  $('#rstop').onclick = () => recPost({ op: 'stop' });
  $('#reclist').onclick = e => {
    const t = e.target.dataset || {};
    if (t.del) { e.preventDefault(); recPost({ op: 'delete', id: t.del }); }
    if (t.imp) { e.preventDefault(); rec.imp = { id: t.imp, unit: 'pct', cue: 0 }; impPreview(); }
    if (t.save) {
      e.preventDefault();
      const was = (rec.st?.captures || []).find(c => c.id === t.save);
      const name = window.prompt('Name for the recording:', was?.name || '');
      if (name === null) return;
      post('/api/capture', { op: 'save', id: t.save, name, space: $('#recspace').value }).then(r => { saved = r.message; recDraw(r.message); });
    }
  };
  // SAVE AS RECORDING: into the space picked above the list; the look engine can then TAKE it (EDIT > RECORDINGS).
  fetch('/api/show').then(r => r.json()).then(show => {
    $('#recspace').innerHTML = Object.entries(show.spaces || {}).map(([id, s]) => `<option value="${esc(id)}">${esc(s.name || id)}</option>`).join('');
  }).catch(() => {});
  async function recPoll() { const r = await fetch('/api/capture').then(x => x.json()).catch(() => null); if (r) { rec.st = r; recDraw(); } }
  recPoll(); setInterval(recPoll, 2000);
})();
