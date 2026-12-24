// QLX web UI: Stream Decks. RUN > DECK is the live deck (what Companion's keys do, lit by what is live, tappable);
// SETUP > DECKS lays decks out (model, pages, what each key does, label and colour, dials) and writes the Companion
// build sheet. Both draw the deck the same way, from src/look/deck.js (the same module the server presses keys with).
(() => {
  const Q = window.QLX, { h, $ } = Q;
  const U = s => String(s ?? '').toUpperCase();
  let L = null; // src/look/deck.js, loaded once
  const lib = async () => (L ||= await import('/lib/deck.js'));
  // deck.js wants spaces keyed by id; the panel's show summary lists them.
  const showFor = () => ({ ...Q.show, spaces: Object.fromEntries((Q.show.spaces || []).map(S => [S.id, S])) });

  // The deck as a rack unit: dials at the ends (Studio: one each side; Plus: four under the keys), keys in the model's grid.
  // onMove(from, to): drag a key onto another (pointer events: mouse, pen, touch). A drag never counts as a tap.
  // onMenu(i, key): a key's right-click / long-press items (context-menu.js); a drag cancels the long press.
  function rack(model, keys, { live = () => false, sel = null, onKey, onMove, onMenu = null, dials = [] } = {}) {
    const M = L.MODELS[model], show = showFor();
    let drag = null, over = null;
    const target = e => document.elementFromPoint(e.clientX, e.clientY)?.closest?.('.dkey[data-k]');
    const mark = el => { if (over === el) return; over?.classList.remove('dropto'); over = el; el?.classList.add('dropto'); };
    const grid = h('div', { class: 'dkeys' + (onMove ? ' dragable' : ''), style: { gridTemplateColumns: `repeat(${M.cols},minmax(0,1fr))` } },
      Array.from({ length: M.cols * M.rows }, (_, i) => {
        const key = keys?.[i];
        const cls = 'dkey' + (key ? ` k-${key.do}` : ' empty') + (key && live(key) ? ' live' : '') + (sel === i ? ' sel' : '');
        const drags = onMove && key ? {
          onpointerdown: e => { if (e.button) return; drag = { i, x: e.clientX, y: e.clientY, on: false, el: e.currentTarget }; e.currentTarget.setPointerCapture?.(e.pointerId); },
          onpointermove: e => {
            if (!drag) return;
            if (!drag.on && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 8) return;
            drag.on = true; drag.el.classList.add('dragging'); mark(target(e));
          },
          onpointerup: e => {
            const d = drag; drag = null; if (!d) return;
            d.el.classList.remove('dragging'); mark(null);
            if (!d.on) return;
            d.el.dataset.dragged = '1';
            const to = target(e);
            if (to && Number(to.dataset.k) !== d.i) onMove(d.i, Number(to.dataset.k));
          },
          onpointercancel: () => { if (drag) drag.el.classList.remove('dragging'); drag = null; mark(null); },
        } : {};
        const menu = onMenu ? Q.contextMenu(() => onMenu(i, key)) : {};
        const both = Object.fromEntries([...new Set([...Object.keys(drags), ...Object.keys(menu)])].map(k =>
          [k, drags[k] && menu[k] ? e => { drags[k](e); menu[k](e); } : drags[k] || menu[k]]));
        return h('button', { class: cls, 'data-k': i, title: key ? `${L.ACTIONS[key.do]}: ${L.keyLabel(show, key)}` : `Key ${i + 1}: empty`, style: key?.color ? { '--kc': key.color } : {},
          ...both, onclick: e => { if (e.currentTarget.dataset.dragged) { delete e.currentTarget.dataset.dragged; return; } onKey?.(i, key); } },
          key ? [h('b', {}, U(L.keyLabel(show, key))), h('small', {}, L.keySub(show, key))] : h('small', {}, String(i + 1)));
      }));
    const dial = d => h('div', { class: 'ddial' }, h('div', { class: 'knob' }, d.label || ''), h('div', { class: 'ptr' }, d.text || ''), d.buttons || null);
    if (M.dials === 2) return h('div', { class: 'drack studio' }, dial(dials[0] || {}), grid, dial(dials[1] || {}));
    return h('div', { class: 'drack', style: { maxWidth: `${Math.max(420, M.cols * 110)}px` } }, grid, M.dials ? h('div', { class: 'ddials' }, Array.from({ length: M.dials }, (_, i) => dial(dials[i] || {}))) : null);
  }

  // ---------- RUN > DECK ----------
  let runDeck = Q.store.get('qlx.deck') || null, runPage = 0, dialText = {};
  Q.runDeckId = () => runDeck;
  Q.setRunDeck = (id, { go = true } = {}) => {
    if (!id) return;
    if (runDeck !== id) { runDeck = id; runPage = 0; Q.store.set('qlx.deck', id); }
    if (go) {
      if (Q.mode !== 'run') Q.setMode('run').then(ok => { if (ok) Q.go('deck'); });
      else Q.go('deck');
    }
    Q.render(true);
  };
  // Companion keys carry a stamp of the layout they were exported from. The server flags a press from keys that don't match
  // this show's saved deck; say so here until a matching press (after a re-export) clears it.
  let staleList = [], staleAt = 0;
  const refreshStale = async () => {
    if (Date.now() - staleAt < 4000) return; staleAt = Date.now();
    try { const r = await Q.call('GET', '/api/deck/stale'); const n = r.stale || []; if (JSON.stringify(n) !== JSON.stringify(staleList)) { staleList = n; Q.render(); } } catch {}
  };
  const staleBanner = () => {
    refreshStale();
    if (!staleList.length) return null;
    return h('div', { class: 'warn m', role: 'alert' }, `COMPANION KEYS DO NOT MATCH THIS SHOW · ${staleList.map(x => `${U(x.deck)} ${x.kind}`).join(' · ')} · RE-EXPORT AND IMPORT`);
  };
  const press = async (id, page, key, pages) => {
    const r = await Q.call('GET', `/api/deck/press?deck=${encodeURIComponent(id)}&page=${page}&key=${key}&by=panel&space=${encodeURIComponent(Q.space)}`);
    if (r.page != null) {
      if (runDeck === id && runPage !== r.page) {
        runPage = r.page; Q.feedback(`DECK PAGE · ${pages[runPage]?.name || runPage + 1}`); Q.render();
      }
      return;
    }
    if (r.echo) Q.showResult(r.echo, { ...r, ask: undefined });
    else Q.actionResult(`DECK KEY ${key + 1}`, r);
    if (r.ok === false && !r.echo) Q.toast(r.message || 'REFUSED', true);
  };
  const turn = async (id, i, q) => {
    const r = await Q.call('GET', `/api/deck/dial?deck=${encodeURIComponent(id)}&dial=${i}&space=${encodeURIComponent(Q.space)}${q}`);
    const dial = `${id}:${i}`;
    if (r.echo) Q.showResult(r.echo, r);
    else if (!r.ok) { Q.actionResult(`DECK DIAL ${i + 1}`, r); Q.toast(r.message, true); }
    else if (dialText[dial] !== r.text) Q.feedback(`DECK DIAL ${i + 1} · NEXT ${Q.name('look', r.look)}`);
    dialText[dial] = r.text || ''; Q.render();
  };
  Q.addPage('deck', {
    async mount(root) { await lib(); root.append(h('div', { class: 'pad' }, h('div', { class: 'toolbar', id: 'dtool' }), h('div', { id: 'dbody' }))); },
    async render() {
      if (!L) return;
      const doc = await Q.loadDoc(), decks = Object.entries(doc.decks || {});
      if (!decks.length) { $('#dtool').replaceChildren(h('span', { class: 'ttl' }, 'STREAM DECK')); $('#dbody').replaceChildren(h('p', { class: 'dim m' }, 'NO DECKS (SETUP > DECKS)')); return; }
      if (!doc.decks[runDeck]) runDeck = decks[0][0];
      const d = doc.decks[runDeck], M = L.MODELS[d.model], pages = d.pages || [];
      if (runPage >= pages.length) runPage = 0;
      const pg = pages[runPage] || { keys: {} }, show = showFor(), status = Q.state?.spaces || {};
      // replaceChildren prints null as text: the hidden page tabs are filtered out.
      $('#dtool').replaceChildren(...[h('span', { class: 'ttl' }, 'STREAM DECK'),
        decks.length > 1 ? h('div', { class: 'seg' }, decks.map(([id, x]) => h('button', { class: id === runDeck ? 'sel' : '', onclick: () => {
          if (runDeck === id && runPage === 0) return;
          runDeck = id; runPage = 0; Q.store.set('qlx.deck', id); Q.feedback(`DECK VIEW · ${x.name || id}`); Q.render();
        } }, U(x.name || id)))) : h('span', { class: 'count' }, U(d.name || runDeck)),
        h('span', { class: 'count' }, `${M.name.toUpperCase()}`), h('span', { class: 'tbsp' }),
        pages.length > 1 ? h('div', { class: 'seg' }, pages.map((p, n) => h('button', { class: n === runPage ? 'sel' : '', onclick: () => {
          if (runPage === n) return;
          runPage = n; Q.feedback(`DECK PAGE · ${p.name || n + 1}`); Q.render();
        } }, U(p.name || `PAGE ${n + 1}`)))) : null].filter(Boolean));
      const dials = (d.dials || []).map((sp, i) => ({ label: U(doc.spaces?.[sp]?.name || sp || ''), text: dialText[`${runDeck}:${i}`] || '',
        buttons: sp ? h('div', { class: 'turn' }, h('button', { onclick: () => turn(runDeck, i, '&step=-1') }, '◀'), h('button', { onclick: () => turn(runDeck, i, '&push=1') }, 'PUSH'), h('button', { onclick: () => turn(runDeck, i, '&step=1') }, '▶')) : null }));
      $('#dbody').replaceChildren(...[staleBanner(), rack(d.model, pg.keys, { live: k => L.keyLive(show, status, k), onKey: (i, k) => k && press(runDeck, runPage, i, pages), dials })].filter(Boolean));
    },
  });

  // ---------- SETUP > DECKS ----------
  let sDeck = null, sPage = 0, sKey = null, autoOne = false, deckMode = 'replace', deckInc = null, deckTpl = 'spaces';
  const drafts = {}; // deck id -> the deck being edited, until SAVE
  const draftOf = {}; // deck id -> the saved deck its draft was copied from (JSON)
  const save = async (key, value, what) => { const r = await Q.send({ op: 'config', section: 'decks', key, value }); if (r.ok) Q.toast(r.message || `SAVED ${what}`); return r; };
  const redraw = () => { if (Q.page === 'decks') Q.render(true); };
  const deckFile = async (href, what, guard, id) => {
    if (guard.dirty() || !(await Q.loadDoc()).decks?.[id]) {
      if (!await Q.confirm(`${U(what)} uses the saved deck. Save deck ${U(id)} first?`, 'SAVE')) return;
      const r = await guard.save();
      if (!r?.ok) { Q.toast(r?.message || 'NOT SAVED', true); return; }
    }
    let res, text;
    try { res = await fetch(href, { headers: { 'x-qlx-mode': Q.mode || '' } }); text = await res.text(); }
    catch (e) { Q.toast(`${U(what)} · ${U(e.message)}`, true); return; }
    const cd = res.headers.get('content-disposition') || '', name = /filename="([^"]+)"/.exec(cd)?.[1];
    if (!res.ok || !name) {
      let msg = `HTTP ${res.status}`; try { msg = JSON.parse(text).message || msg; } catch {}
      Q.feedback(`${U(what)} · ${U(msg)}`); Q.toast(`${U(what)} · ${U(msg)}`, true); return;
    }
    const type = res.headers.get('content-type') || 'text/plain';
    const dl = () => Q.files.save({ what, name, text, type });
    const d = h('dialog', { class: 'dsheet' }, h('div', { class: 'hd' }, `${U(what)} · ${name}`), h('pre', { class: 'm' }, text),
      h('menu', {}, h('button', { onclick: async () => { try { await navigator.clipboard.writeText(text); Q.toast('COPIED'); } catch { Q.toast('COPY BLOCKED', true); } } }, 'COPY'),
        h('button', { onclick: dl }, 'DOWNLOAD'), h('button', { class: 'on', onclick: () => d.close() }, 'CLOSE')));
    d.onclose = () => d.remove();
    document.body.append(d); d.showModal();
    Q.feedback(`${U(what)} · ${name}`);
  };
  Q.addPage('decks', {
    async mount(root) {
      await lib();
      const doc = await Q.loadDoc(), decks = doc.decks || {};
      if (!decks[sDeck]) { sDeck = Object.keys(decks)[0] || null; sPage = 0; sKey = null; }
      const show = showFor(), spaces = Object.entries(doc.spaces || {}).filter(([id]) => !id.startsWith('_'));
      const newDeck = async () => {
        const name = await Q.prompt('Deck name:', '');
        if (!name) return;
        const id = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'deck';
        if (decks[id]) return Q.toast(`DECK ${U(id)} EXISTS`, true);
        const sp = Q.space && doc.spaces[Q.space] ? Q.space : spaces[0]?.[0];
        const r = await save(id, { name, model: 'studio', pages: L.autoFill(show, sp, 'studio'), dials: [sp, null] }, `DECK ${U(id)}`);
        if (r.ok) { sDeck = id; sPage = 0; sKey = null; Q.doc = null; redraw(); }
      };
      // IMPORT COMPANION: read a .companionconfig (page or full), preview what maps, then save it as a deck.
      // Keys match by their press URL; the rest is listed as skipped. Nothing is written until APPLY.
      const importCompanion = () => {
        const inp = h('input', { type: 'file', accept: '.companionconfig,.json,application/json', hidden: true });
        inp.onchange = async () => {
          const f = inp.files?.[0]; inp.remove(); if (!f) return;
          let text; try { text = await f.text(); } catch (e) { return Q.toast(`READ FAILED · ${U(e.message)}`, true); }
          let tgt = sDeck ? 'append' : 'new', nid = '', nname = '', res = null, d = null;
          const body = h('div', {});
          const run = async () => {
            const cur = tgt !== 'new' ? sDeck : '';
            res = await Q.call('POST', '/api/deck/companion-import', { file: text, deck: cur, name: tgt === 'new' ? nname : '', append: tgt === 'append' });
            draw();
          };
          const draw = () => {
            const t = res?.totals;
            const rows = (res?.pages || []).flatMap(p => [h('tr', {}, h('td', { colspan: 4, class: 'hd' }, `PAGE ${p.page} · ${U(p.name)}`)),
              ...p.keys.map(k => h('tr', { class: k.status === 'skip' ? 'warn' : '' }, h('td', { class: 'dim m' }, `R${k.row} C${k.col}`), h('td', { class: 'm' }, k.text),
                h('td', { class: 'm' }, k.status === 'ok' ? '▲ MATCH' : k.status === 'ref' ? '◆ BY POSITION' : '▼ SKIP'), h('td', { class: 'm' }, k.what)))]);
            const nm = h('input', { class: 'm', placeholder: 'NEW DECK NAME', value: nname, 'aria-label': 'New deck name' });
            nm.oninput = () => { nname = nm.value; nid = nname.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, ''); };
            nm.onchange = run;
            body.replaceChildren(
              h('div', { class: 'row' }, h('span', { class: 'hd' }, 'INTO'),
                h('div', { class: 'seg' }, [...(sDeck ? [['append', `ADD TO ${U(decks[sDeck]?.name || sDeck)}`], ['replace', `REPLACE ${U(decks[sDeck]?.name || sDeck)}`]] : []), ['new', 'NEW DECK']]
                  .map(([v, l]) => h('button', { class: tgt === v ? 'sel' : '', onclick: () => { tgt = v; run(); } }, l))), tgt === 'new' ? nm : null),
              res && !res.ok ? h('p', { class: 'warn m' }, U(res.message || 'REFUSED')) : null,
              t ? h('p', { class: 'm' }, `${t.pages} PAGES · ${U(L.MODELS[res.model]?.name || res.model)} · ${t.matched} MATCHED · ${t.byPosition} BY POSITION · ${t.skipped} SKIPPED`) : null,
              ...(res?.notes || []).map(n => h('p', { class: 'dim m' }, n)),
              rows.length ? h('div', { class: 'scrollbox', style: { maxHeight: '45vh', overflow: 'auto' } }, h('table', { class: 't' }, rows)) : null);
            const ok = res?.ok && (tgt !== 'new' || nid);
            apply.disabled = !ok;
            apply.textContent = tgt === 'replace' ? 'REPLACE' : tgt === 'new' ? 'CREATE DECK' : 'ADD PAGES';
          };
          const apply = h('button', { class: 'on', disabled: true, onclick: async () => {
            const id = tgt === 'new' ? nid : sDeck;
            if (tgt === 'new' && decks[id]) return Q.toast(`DECK ${U(id)} EXISTS`, true);
            if (tgt === 'replace' && !await Q.confirm(`REPLACE ALL PAGES OF ${U(decks[id]?.name || id)}?.`, 'REPLACE', true)) return;
            const r = await save(id, { ...res.deck, name: tgt === 'new' ? nname : res.deck.name }, `DECK ${U(id)}`);
            if (r.ok) { dlg.close(); sDeck = id; sPage = 0; sKey = null; delete drafts[id]; Q.doc = null; redraw(); }
          } }, 'APPLY');
          const dlg = h('dialog', { class: 'dsheet' }, h('div', { class: 'hd' }, `IMPORT COMPANION · ${f.name}`), body,
            h('menu', {}, h('button', { onclick: () => dlg.close() }, 'CANCEL'), apply));
          dlg.onclose = () => dlg.remove();
          document.body.append(dlg); dlg.showModal();
          await run();
        };
        document.body.append(inp); inp.click();
      };
      const list = h('table', { class: 't' }, h('tr', {}, ['DECK', 'MODEL', 'PAGES'].map(x => h('th', {}, x))),
        Object.entries(decks).map(([id, d]) => h('tr', { class: 'rowtap' + (id === sDeck ? ' sel' : ''), onclick: () => {
          if (id === sDeck) { if (sPage !== 0 || sKey != null) { sPage = 0; sKey = null; redraw(); } return; }
          Q.leaving(() => { Q.feedback(`DECK EDITOR · ${d.name || id}`); sDeck = id; sPage = 0; sKey = null; redraw(); });
        } },
          h('td', { class: 'rowname' }, U(d.name || id)), h('td', { class: 'dim' }, U(L.MODELS[d.model]?.name || d.model)), h('td', { class: 'dim' }, String((d.pages || []).length)))),
        Object.keys(decks).length ? null : h('tr', {}, h('td', { colspan: 3, class: 'dim m' }, 'NO DECKS YET')));
      let editor = h('div', { class: 'panel' }, h('div', { class: 'dim m' }, 'NO DECK SELECTED'));
      if (sDeck) {
        // Nothing edited here and the saved deck changed (another station, UNDO): show the saved one, not the old copy.
        if (drafts[sDeck] && JSON.stringify(drafts[sDeck]) === draftOf[sDeck]) delete drafts[sDeck];
        if (!drafts[sDeck]) { drafts[sDeck] = structuredClone(decks[sDeck]); draftOf[sDeck] = JSON.stringify(drafts[sDeck]); }
        const d = drafts[sDeck];
        d.pages ||= [{ name: 'PAGE 1', keys: {} }];
        if (sPage >= d.pages.length) sPage = 0;
        const M = L.MODELS[d.model], pg = d.pages[sPage];
        const dirty = JSON.stringify(d) !== JSON.stringify(decks[sDeck]);
        // the key inspector
        const key = sKey != null ? pg.keys[sKey] : null;
        const draftChange = label => { Q.feedback(`DECK DRAFT · ${label}`); redraw(); };
        const setKey = v => {
          if (v) pg.keys[sKey] = v; else delete pg.keys[sKey];
          draftChange(`KEY ${sKey + 1} · ${v ? L.ACTIONS[v.do] : 'CLEARED'}`);
        };
        const objs = (sect, sp) => Object.entries(doc[sect] || {}).filter(([, o]) => !sp || o.space === sp);
        let inspector = h('div', { class: 'dim m' }, 'SELECT A KEY');
        if (sKey != null) {
          const act = h('select', { onchange: e => { const v = e.target.value; setKey(v ? { do: v, ...(key?.label ? { label: key.label } : {}), ...(key?.color ? { color: key.color } : {}), ...(key?.hold != null ? { hold: key.hold } : {}),
            ...(['look', 'overlay', 'fx'].includes(v) ? { id: objs({ look: 'looks', overlay: 'overlays', fx: 'effects' }[v])[0]?.[0] } : v === 'page' ? { page: 0 } : v === 'line' ? { line: '' } : L.PAIR_KEYS.has(v) ? {} : { space: keySpaceOr(key) }) } : null); } },
            h('option', { value: '' }, 'EMPTY'), Object.entries(L.ACTIONS).map(([v, l]) => h('option', { value: v, selected: key?.do === v }, l)));
          const keySpaceOr = k => (k && L.keySpace(show, k)) || Q.space || spaces[0]?.[0];
          const what = !key || L.PAIR_KEYS.has(key.do) ? null
            : ['look', 'overlay', 'fx'].includes(key.do) ? h('select', { onchange: e => {
              key.id = e.target.value; draftChange(`KEY ${sKey + 1} · ${key.do} ${Q.name(key.do, key.id)}`);
            } },
              spaces.map(([sid, S]) => { const os = objs({ look: 'looks', overlay: 'overlays', fx: 'effects' }[key.do], sid); return os.length ? h('optgroup', { label: U(S.name || sid) }, os.map(([id, o]) => h('option', { value: id, selected: key.id === id }, U(o.name || id) + (o.archived ? ' · ARCHIVED' : '')))) : null; }))
            : key.do === 'page' ? h('select', { onchange: e => {
              key.page = Number(e.target.value); draftChange(`KEY ${sKey + 1} · PAGE ${key.page + 1}`);
            } }, d.pages.map((p, n) => h('option', { value: n, selected: key.page === n }, U(p.name || `PAGE ${n + 1}`))))
            : key.do === 'line' ? h('input', { class: 'm', value: key.line || '', placeholder: 'GROUP 1 AT 50 · TAKE LOOK DAY', onchange: e => { key.line = e.target.value; redraw(); } })
            : h('select', { onchange: e => {
              key.space = e.target.value; draftChange(`KEY ${sKey + 1} · SPACE ${doc.spaces[key.space]?.name || key.space}`);
            } }, spaces.map(([sid, S]) => h('option', { value: sid, selected: key.space === sid }, U(S.name || sid))));
          inspector = h('div', { class: 'form' },
            h('div', { class: 'full hd' }, `PAGE ${sPage + 1} · KEY ${sKey + 1} (ROW ${Math.floor(sKey / M.cols) + 1}, COLUMN ${(sKey % M.cols) + 1})`),
            h('label', {}, 'DOES'), act,
            key ? h('label', {}, 'WHAT') : null, what,
            key ? h('label', {}, 'LABEL') : null, key ? h('input', { class: 'm', value: key.label || '', placeholder: U(L.keyLabel(show, { ...key, label: '' })), onchange: e => { if (e.target.value.trim()) key.label = e.target.value; else delete key.label; redraw(); } }) : null,
            key ? h('label', {}, 'COLOUR') : null,
            key ? h('span', { class: 'row' }, h('input', { type: 'color', value: key.color || '#2a323b', onchange: e => {
              key.color = e.target.value; draftChange(`KEY ${sKey + 1} · COLOUR ${key.color}`);
            } }),
              h('button', { class: 'mini', onclick: () => {
                if (!key.color) return;
                delete key.color; draftChange(`KEY ${sKey + 1} · DEFAULT COLOUR`);
              } }, 'DEFAULT')) : null,
            key && key.do !== 'page' && key.do !== 'pair' && key.do !== 'alert' ? h('label', {}, 'HOLD') : null,
            key && key.do !== 'page' && key.do !== 'pair' && key.do !== 'alert' ? h('select', { onchange: e => {
              const ms = Number(e.target.value); if (ms === -1) delete key.hold; else key.hold = ms; draftChange(`KEY ${sKey + 1} · HOLD ${ms ? ms + ' MS' : 'OFF'}`);
            } }, [[-1, L.keyHold({ do: key.do }) ? 'DEFAULT · 1 S' : 'DEFAULT · ON PRESS'], [0, 'ON PRESS'], [500, '0.5 S'], [1000, '1 S'], [2000, '2 S']].map(([ms, l]) => h('option', { value: ms, selected: (key.hold ?? -1) === ms }, l))) : null);
        }
        const autoSp = h('select', {}, spaces.map(([sid, S]) => h('option', { value: sid }, U(S.name || sid))));
        const model = h('select', { onchange: async e => {
          const m = e.target.value, n = M.cols * M.rows, n2 = L.keyCount(m);
          if (n2 < n && d.pages.some(p => Object.keys(p.keys).some(k => Number(k) >= n2)) && !await Q.confirm(`A ${L.MODELS[m].name} has ${n2} keys: keys past ${n2} are dropped.`, 'CHANGE', true)) { e.target.value = d.model; return; }
          d.model = m; for (const p of d.pages) for (const k of Object.keys(p.keys)) if (Number(k) >= n2) delete p.keys[k];
          d.dials = Array.from({ length: L.MODELS[m].dials }, (_, i) => d.dials?.[i] || null); sKey = null; draftChange(`MODEL · ${L.MODELS[m].name}`);
        } }, Object.entries(L.MODELS).map(([id, m]) => h('option', { value: id, selected: d.model === id }, `${U(m.name)} · ${m.rows} × ${m.cols}${m.dials ? ` + ${m.dials} DIALS` : ''}`)));
        const dialSel = M.dials ? Array.from({ length: M.dials }, (_, i) => h('select', { onchange: e => {
          d.dials ||= []; d.dials[i] = e.target.value || null; draftChange(`DIAL ${i + 1} · ${doc.spaces?.[d.dials[i]]?.name || 'NOT USED'}`);
        } },
          h('option', { value: '' }, 'NOT USED'), spaces.map(([sid, S]) => h('option', { value: sid, selected: d.dials?.[i] === sid }, `${U(S.name || sid)} LOOKS`)))) : [];
        // AUTO FILL · DECK: MAIN (one key per space) + each space's pages, from the loaded show. Preview, then confirm.
        const deckFill = () => {
          const src = { ...show, fixtures: doc.fixtures || {} }, add = deckMode === 'add';
          if (!L.DECK_TEMPLATES[deckTpl]) deckTpl = Object.keys(L.DECK_TEMPLATES)[0];
          const r = L.autoFillDeckInto(d.pages, src, d.model, deckMode, { template: deckTpl, ...(deckInc ? { include: deckInc } : {}) });
          const inc = r.include || {};
          const flip = k => { deckInc = { ...inc, [k]: !inc[k] }; if (!deckInc.look && !deckInc.fx && !deckInc.overlay) deckInc.look = true; redraw(); };
          const total = r.pages.length;
          const hubPages = r.added - r.plan.reduce((t, x) => t + x.pages, 0);
          const rows = [...r.plan.map(x => [x.name, String(x.items), String(x.pages), x.left ? String(x.left) : '']),
            ...(r.hub != null ? [['SPACES', String(r.plan.length), String(hubPages), '']] : [])];
          return h('div', { class: 'panel' },
            h('div', { class: 'hd' }, 'AUTO FILL · DECK'),
            h('p', { class: 'dim m' }, r.hub != null ? 'PAGE PER SPACE, LARGEST FIRST, THEN SPACES. TOP: LOOKS + OVERLAYS TAGGED MAIN. NEW ROW: OVERLAYS, FX. LAST ROW: SPACES, STOP ALL FX, OFF, ON AIR, BLACKOUT. OTHER SPACES: MAIN ABOVE THE LAST ROW. DRAG KEYS TO REARRANGE.' : 'ONE SPACE: NO SPACES PAGE. TOP: LOOKS + OVERLAYS TAGGED MAIN. NEW ROW: OVERLAYS, FX. LAST ROW: STOP ALL FX, OFF, ON AIR, BLACKOUT.'),
            h('div', { class: 'row' },
              h('select', { title: 'Deck template', onchange: e => { deckTpl = e.target.value; redraw(); } }, Object.entries(L.DECK_TEMPLATES).map(([id, t]) => h('option', { value: id, selected: id === deckTpl }, t.name))),
              h('div', { class: 'seg' }, [['replace', 'REPLACE'], ['add', 'ADD']].map(([v, t]) => h('button', { class: deckMode === v ? 'sel' : '', title: v === 'add' ? 'Generated pages after the existing pages' : 'Generated pages replace every page of this deck', onclick: () => {
                if (deckMode !== v) { deckMode = v; redraw(); }
              } }, t))),
              h('div', { class: 'seg' }, [['look', 'LOOKS'], ['fx', 'FX'], ['overlay', 'OVERLAYS']].map(([k, t]) => h('button', { class: inc[k] ? 'sel' : '', onclick: () => flip(k) }, t))),
              deckInc ? h('button', { class: 'mini', title: 'Most content that fits in 30 pages', onclick: () => { deckInc = null; redraw(); } }, 'AUTO') : null),
            h('table', { class: 't' }, h('tr', {}, ['PAGES FOR', 'KEYS', 'PAGES', 'LEFT OUT'].map(x => h('th', {}, x))),
              rows.map(([a, b, c, e]) => h('tr', {}, h('td', { class: 'rowname' }, a), h('td', { class: 'dim' }, b), h('td', { class: 'dim' }, c), h('td', { class: e ? 'warn' : 'dim' }, e)))),
            h('div', { class: 'row' },
              h('span', { class: 'count' + (!r.fits || r.left ? ' warn' : '') }, `${add ? `${d.pages.length} KEPT + ${r.added} ADDED` : `${total} PAGES`}${r.left ? ` · ${r.left} LEFT OUT` : ''}${r.fits ? '' : ` · OVER ${L.DECK_MAX_PAGES} PAGES`}`),
              h('span', { class: 'tbsp' }),
              h('button', { class: 'mini', disabled: !r.fits || !r.added, onclick: async () => {
                const nm = U(d.name || sDeck);
                const msg = add ? `Add ${r.added} pages to deck ${nm} after page ${d.pages.length}? Existing pages kept. Not saved until SAVE.`
                  : `Replace all ${d.pages.length} page${d.pages.length === 1 ? '' : 's'} of deck ${nm} with ${r.added} generated pages? Not saved until SAVE.`;
                if (!await Q.confirm(msg, add ? 'ADD' : 'REPLACE', !add)) return;
                d.pages = r.pages;
                if (!add && M.dials) { const rank = L.rankSpaces(src); d.dials = Array.from({ length: M.dials }, (_, i) => rank[i] || null); }
                sPage = add ? total - r.added : 0; sKey = null;
                draftChange(`AUTO FILL DECK · ${add ? `${r.added} PAGES ADDED` : `${r.added} PAGES`}${r.left ? ` · ${r.left} LEFT OUT` : ''}`);
              } }, 'AUTO FILL DECK')));
        };
        const did = sDeck;
        const bar = h('div', { class: 'row actbar' },
          h('button', { class: 'on', disabled: !dirty, onclick: () => guard.save() }, 'SAVE'),
          h('button', { disabled: !dirty, onclick: () => { delete drafts[did]; sKey = null; Q.feedback('DECK DRAFT · CHANGES DISCARDED'); redraw(); } }, 'UNDO CHANGES'),
          h('span', { class: 'dim m' }, 'COMPANION MAP AND RUN > DECK USE THE SAVED LAYOUT'));
        editor = h('div', { class: 'panel dedit' }, staleBanner() || '',
          h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, `DECK · ${U(d.name || sDeck)}`), h('span', { class: 'count' + (dirty ? ' warn' : '') }, dirty ? 'UNSAVED CHANGES' : 'ALL CHANGES SAVED'), h('span', { class: 'tbsp' }),
            h('a', { class: 'btn', href: `/api/deck/companion?deck=${encodeURIComponent(sDeck)}`, title: 'Per key: the GET Companion sends and the variable that lights it (as saved)' }, 'COMPANION MAP'),
            h('a', { class: 'btn', href: `/api/deck/companion-export?deck=${encodeURIComponent(sDeck)}&page=${sPage}`, onclick: e => { e.preventDefault(); Q.files.save({ what: 'EXPORT COMPANION', name: 'companion.companionconfig', url: e.currentTarget.getAttribute('href'), type: 'application/octet-stream' }); }, title: 'Companion 5.x page import file for this page (as saved). Import > page; connection "qlx", Base URL = this controller' }, 'EXPORT COMPANION'),
            h('a', { class: 'btn', href: `/api/deck/companion-export-all?deck=${encodeURIComponent(sDeck)}`, onclick: e => { e.preventDefault(); Q.files.save({ what: 'EXPORT COMPANION · ALL PAGES', name: 'companion.companionconfig', url: e.currentTarget.getAttribute('href'), type: 'application/octet-stream' }); }, title: 'Companion 5.x import file: every page of this deck (as saved), tally trigger, custom variables. Full Import with Buttons ticked replaces all Companion pages; Buttons tab imports page by page'
              + (Q.state?.pair?.paired ? '. PAIRED: keys follow the leading copy (A and B), tally trigger required' : '') }, 'EXPORT COMPANION · ALL PAGES'),
            Q.more(d.name || sDeck, [{ label: 'COMPANION TALLY TRIGGER', run: () => { location.href = '/api/deck/companion-poll'; } },
              { label: 'COMPANION ALERT JUMP TRIGGER…', run: async () => {
                const sf = await Q.prompt('Companion surface id (Surfaces tab):', localStorage.getItem('qlx.alertSurface') || ''); if (!sf || !sf.trim()) return;
                const pg = await Q.prompt('Alert page (Companion page number):', localStorage.getItem('qlx.alertPage') || '1'); if (!pg) return;
                const bk = await Q.prompt('Back page when clear (blank = stay):', localStorage.getItem('qlx.alertBack') || '');
                localStorage.setItem('qlx.alertSurface', sf.trim()); localStorage.setItem('qlx.alertPage', pg.trim()); localStorage.setItem('qlx.alertBack', (bk || '').trim());
                location.href = `/api/deck/companion-alert-jump?surface=${encodeURIComponent(sf.trim())}&page=${encodeURIComponent(pg.trim())}${bk && bk.trim() ? `&back=${encodeURIComponent(bk.trim())}` : ''}`;
              } },
              { label: 'EXPORT COMPANION · WITH KEY HEADER', run: () => Q.files.save({ what: 'EXPORT COMPANION · WITH KEY HEADER', name: 'companion.companionconfig', url: `/api/deck/companion-export?deck=${encodeURIComponent(sDeck)}&page=${sPage}&key=1`, type: 'application/octet-stream' }) },
              { label: 'EXPORT COMPANION · ALL PAGES · WITH KEY HEADER', run: () => deckFile(`/api/deck/companion-export-all?deck=${encodeURIComponent(did)}&key=1`, 'EXPORT COMPANION · ALL PAGES · WITH KEY HEADER', guard, did) },
              { label: 'COMPANION TALLY TRIGGER · WITH KEY HEADER', run: () => { location.href = '/api/deck/companion-poll?key=1'; } },
              // A deck on a studio PC driving the network server: Companion's "qlx" connection Base URL = that server.
              { label: 'EXPORT COMPANION · ALL PAGES · FOR SERVER…', run: async () => {
                const v = await Q.prompt('Server URL for Companion (e.g. http://10.0.0.140:8080):', localStorage.getItem('qlx.companionBase') || location.origin);
                if (!v || !v.trim()) return;
                localStorage.setItem('qlx.companionBase', v.trim());
                deckFile(`/api/deck/companion-export-all?deck=${encodeURIComponent(did)}&pair=0&base=${encodeURIComponent(v.trim())}`, `EXPORT COMPANION · ALL PAGES · ${v.trim()}`, guard, did);
              } },
              // Paired (SETUP > PAIR): the files above reach both copies; these reach this copy only.
              ...(Q.state?.pair?.paired ? [
                { label: 'EXPORT COMPANION · ALL PAGES · THIS COPY ONLY', run: () => deckFile(`/api/deck/companion-export-all?deck=${encodeURIComponent(did)}&pair=0`, 'EXPORT COMPANION · ALL PAGES · THIS COPY ONLY', guard, did) },
                { label: 'COMPANION TALLY TRIGGER · THIS COPY ONLY', run: () => { location.href = '/api/deck/companion-poll?pair=0'; } },
              ] : []),
              { label: 'DELETE DECK…', danger: true, run: async () => {
              if (!await Q.confirm(`Delete deck ${U(d.name || sDeck)}? Companion keys pointing at it stop working.`, 'DELETE', true)) return;
              const r = await save(sDeck, null, `DECK ${U(sDeck)}`); if (r.ok) { delete drafts[sDeck]; sDeck = null; Q.doc = null; redraw(); }
            } }])),
          h('div', { class: 'row dmeta' }, h('span', { class: 'k' }, 'NAME'), h('input', { class: 'm', value: d.name || '', onchange: e => { d.name = e.target.value; redraw(); } }), h('span', { class: 'k' }, 'MODEL'), model),
          h('div', { class: 'row dpages' }, h('span', { class: 'k' }, 'PAGES'),
            h('div', { class: 'seg' }, d.pages.map((p, n) => h('button', { class: n === sPage ? 'sel' : '', onclick: () => {
              if (sPage !== n || sKey != null) Q.feedback(`DECK EDITOR PAGE · ${p.name || n + 1}`);
              sPage = n; sKey = null; redraw();
            } }, U(p.name || `PAGE ${n + 1}`)))),
            h('button', { class: 'mini', onclick: () => {
              d.pages.push({ name: `PAGE ${d.pages.length + 1}`, keys: {} }); sPage = d.pages.length - 1; sKey = null;
              draftChange(`PAGE ${sPage + 1} ADDED`);
            } }, '+ PAGE'),
            h('button', { class: 'mini', onclick: async () => {
              const v = await Q.prompt('Page name:', pg.name || ''); if (v && v !== pg.name) { pg.name = v; draftChange(`PAGE ${sPage + 1} RENAMED`); }
            } }, 'RENAME'),
            d.pages.length > 1 ? h('button', { class: 'mini danger', onclick: async () => {
              if (!await Q.confirm(`Delete page ${U(pg.name || sPage + 1)}?`, 'DELETE', true)) return;
              const removed = sPage;
              d.pages.splice(removed, 1);
              for (const p of d.pages) for (const k of Object.values(p.keys)) if (k.do === 'page') k.page = Math.min(k.page, d.pages.length - 1);
              sPage = 0; sKey = null; draftChange(`PAGE ${removed + 1} DELETED`);
            } }, 'DELETE PAGE') : null),
          h('div', { class: 'drackwrap' }, rack(d.model, pg.keys, { sel: sKey, onKey: i => {
            if (sKey !== i) Q.feedback(`DECK EDITOR · KEY ${i + 1}`);
            sKey = i; redraw();
          // Right-click / long press: the inspector's own actions for that key (tap selects; CLEAR KEY is below).
          }, onMenu: (i, k) => [
            { label: 'EDIT', run: () => { sKey = i; redraw(); } },
            ...(k ? [{ label: 'CLEAR KEY', danger: true, run: () => { sKey = i; setKey(null); } }] : []),
          ], onMove: (from, to) => {
            const swap = !!pg.keys[to];
            pg.keys = L.moveKey(pg.keys, from, to); sKey = to;
            draftChange(`KEY ${from + 1} ${swap ? '⇄' : '→'} KEY ${to + 1}`);
          }, dials: (d.dials || []).map(sp => ({ label: U(doc.spaces?.[sp]?.name || ''), text: sp ? 'TURN · PUSH' : '' })) })),
          h('div', { class: 'dlower' },
            h('div', { class: 'panel dinsp' }, inspector, sKey != null && key ? h('div', { class: 'row', style: { marginTop: '8px' } }, h('button', { class: 'mini danger', onclick: () => setKey(null) }, 'CLEAR KEY')) : null),
            h('div', { class: 'panel' },
              h('div', { class: 'hd' }, 'AUTO FILL · PAGE'),
              h('p', { class: 'dim m' }, autoOne
                ? `LOOKS + ALL OFF, ON AIR, BLACKOUT. REPLACES PAGE ${sPage + 1} (${U(pg.name || `PAGE ${sPage + 1}`)}) ONLY. LOOKS PAST THE LAST KEY LEFT OUT.`
                : `LOOKS, OVERLAYS, FX + ALL OFF, ON AIR, BLACKOUT. REPLACES PAGE ${sPage + 1} (${U(pg.name || `PAGE ${sPage + 1}`)}) ONLY. OVERFLOW ADDS PAGES AFTER IT.`),
              h('div', { class: 'row' }, autoSp,
                h('div', { class: 'seg' }, [[false, 'ALL'], [true, 'ONE PAGE']].map(([v, t]) => h('button', { class: autoOne === v ? 'sel' : '', title: v ? 'Looks + ALL OFF, ON AIR, BLACKOUT on this page only' : 'Looks, overlays, FX; overflow pages inserted after this page', onclick: () => {
                  if (autoOne !== v) { autoOne = v; redraw(); }
                } }, t))),
                h('button', { class: 'mini', onclick: async () => {
                const at = sPage, pn = U(pg.name || `PAGE ${at + 1}`), sn = U(doc.spaces?.[autoSp.value]?.name || autoSp.value), one = autoOne;
                if (!await Q.confirm(`Auto fill page ${pn} from ${sn}${one ? ' (one page, looks only)' : ''}? Replaces this page only. Other pages kept. Not saved until SAVE.`, 'AUTO FILL')) return;
                const r = L.autoFillPage(d.pages, at, show, autoSp.value, d.model, { onePage: one });
                d.pages = r.pages; sPage = at; sKey = null;
                draftChange(`AUTO FILL${one ? ' ONE PAGE' : ''} · PAGE ${at + 1} · ${sn}${r.added ? ` · ${r.added} PAGE${r.added === 1 ? '' : 'S'} INSERTED AFTER IT` : ''}${r.left ? ` · ${r.left} LOOK${r.left === 1 ? '' : 'S'} LEFT OUT` : ''}${d.pages.length > 30 ? ' · OVER 30 PAGES' : ''}`);
              } }, 'AUTO FILL')),
              M.dials ? h('div', {}, h('div', { class: 'hd', style: { marginTop: '10px' } }, 'DIALS: TURN = SELECT LOOK, PUSH = TAKE'), ...dialSel.map((s, i) => h('div', { class: 'row' }, h('span', { class: 'k' }, `DIAL ${i + 1}`), s))) : null)),
          h('div', { class: 'dfill' }, deckFill()),
          bar);
        const guard = Q.watchForm({ id: 'deck', label: `DECK ${U(d.name || did)}`, scope: editor, bar,
          dirty: () => !!drafts[did] && JSON.stringify(drafts[did]) !== JSON.stringify(decks[did]),
          save: async () => { const r = await save(did, drafts[did], `DECK ${U(did)}`); if (r.ok) { delete drafts[did]; Q.doc = null; redraw(); } return r; },
          discard: () => { delete drafts[did]; } });
        // Companion files (COMPANION MAP, and EXPORT COMPANION where present) come from the saved deck: unsaved or
        // never-saved decks are saved first, errors shown, and the file opened in a sheet with COPY and DOWNLOAD (a
        // plain link did nothing on a server error, or where the shell ignores attachment downloads).
        for (const a of editor.querySelectorAll('a[href^="/api/deck/companion"]')) a.addEventListener('click', e => {
          e.preventDefault(); deckFile(a.getAttribute('href'), a.textContent, guard, did);
        });
      }
      root.append(h('div', { class: 'pad' },
        h('div', { class: 'toolbar' }, h('span', { class: 'ttl' }, 'DECKS'), h('span', { class: 'count' }, `${Object.keys(decks).length} DECK${Object.keys(decks).length === 1 ? '' : 'S'}`), h('span', { class: 'tbsp' }),
          h('button', { title: 'Read a Companion export (page or full) and map it to a deck', onclick: () => Q.leaving(importCompanion) }, 'IMPORT COMPANION…'),
          h('button', { class: 'act', title: 'Stream Deck layout: model, pages, key actions', onclick: () => Q.leaving(newDeck) }, 'NEW DECK…')),
        h('div', { class: 'deckpage' }, h('div', { class: 'panel' }, list), editor)));
    },
  });
})();
