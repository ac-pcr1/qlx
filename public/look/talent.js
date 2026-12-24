// QLX EDIT · Talent people library (KD-15). Roster / trims+delta / ON RUN position chips.
// Assignments: { op: 'talent', space, position, person }. People: config section "talent" (no Setup PIN).
(() => {
  const Q = window.QLX, { h, $ } = Q;
  const ROLES = ['key', 'fill', 'back', 'side'];
  const FILTERS = [['all', 'ALL'], ['morning', 'MORNING'], ['evening', 'EVENING'], ['weekend', 'WEEKEND'], ['archived', 'ARCHIVED']];
  const up = s => String(s ?? '').toUpperCase();
  const fmtTrim = n => {
    const v = Number(n) || 0;
    if (v === 0) return '0';
    return (v > 0 ? '+' : '−') + Math.abs(v);
  };
  const trimClass = n => { const v = Number(n) || 0; return v < 0 ? 'neg' : v > 0 ? 'pos' : 'zero'; };

  // What the page last drew. The state ticks twice a second: a page rebuilt with nothing new in it took FIND's focus
  // (the next letters went to the command line) and the trim slider out of the hand (the trim was never saved).
  let drawn = '', sliding = false;
  let filter = 'all', find = '', selected = null, menuId = null, openChip = null, chipFind = '';
  // EDIT > TALENT has two views: the people, and the positions they are assigned to (PAGE POSITIONS).
  let seat = null, made = null; // made: the name of a position just added, selected when the show brings it
  Q.talentView = 'people';

  const people = () => Object.entries(Q.show?.talent || {}).filter(([id]) => !String(id).startsWith('_'));
  const spaceOf = () => Q.spaceOf?.() || Q.show?.spaces?.find?.(s => s.id === Q.space) || Q.show?.spaces?.[0];
  const positions = () => {
    const S = spaceOf();
    const raw = S?.talentPositions || {};
    return Object.entries(raw).filter(([id]) => !id.startsWith('_')).map(([id, p]) => ({ id, name: p.name || id, ...p }));
  };
  const assign = () => Q.state?.spaces?.[Q.space]?.talentAssign || {};
  const recent = () => Q.state?.spaces?.[Q.space]?.talentRecent || {};

  const filtered = () => {
    const q = find.trim().toLowerCase();
    return people().filter(([id, p]) => {
      const tags = (p.tags || []).map(t => String(t).toLowerCase());
      if (filter === 'archived') { if (!p.archived) return false; }
      else if (p.archived) return false;
      else if (filter !== 'all' && !tags.includes(filter)) return false;
      if (!q) return true;
      return up(p.name).toLowerCase().includes(q) || up(p.short).toLowerCase().includes(q) || id.toLowerCase().includes(q);
    });
  };

  const seatFor = id => {
    const a = assign();
    for (const pos of positions()) if (a[pos.id] === id) return up(pos.name);
    return '';
  };

  const savePerson = async (id, value) => {
    const r = await Q.send({ op: 'config', section: 'talent', key: id, value });
    if (r.ok) Q.feedback(`TALENT · ${up(value?.name || id)}`);
    return r;
  };

  const assignPerson = async (posId, personId) => {
    const r = await Q.send({ op: 'talent', space: Q.space, position: posId, person: personId || 'NONE' });
    Q.actionResult?.(personId ? 'TALENT ASSIGN' : 'TALENT CLEAR', r);
    openChip = null; chipFind = '';
    Q.render();
    return r;
  };

  Q.chLabel = id => {
    const F = Q.show?.fixtures?.[id];
    if (F?.number != null) return `CH ${F.number}`;
    if (/^\d+(\.\d+)?$/.test(String(id))) return `CH ${id}`;
    return `CH ${id}`;
  };

  // Levels come from the engine, with nobody at the position (from) and with this person there (to). The live levels
  // already hold the trim of whoever is assigned, so adding a trim to them counted it twice.
  let trimmed = null, asking = false, asked = '', askedAt = 0;
  const loadTrimmed = async (person, pos) => {
    const space = Q.space, what = JSON.stringify([space, pos?.id, person]);
    if (asking || !person || !pos || (what === asked && Date.now() - askedAt < 400)) return;
    asking = true; asked = what; askedAt = Date.now();
    const r = await Q.call('GET', `/api/preview?${new URLSearchParams({ space, position: pos.id, person })}`).catch(() => null);
    asking = false;
    const next = r?.ok ? r : null;
    if (JSON.stringify(next) === JSON.stringify(trimmed)) return;
    trimmed = next;
    Q.render();
  };
  const trimmedFor = (person, pos) => (trimmed?.space === Q.space && trimmed.position === pos.id && trimmed.person === person ? trimmed.fixtures : null);

  const deltaFor = (id, person, pos) => {
    const look = Q.state?.spaces?.[Q.space]?.look;
    const lookName = look ? (Q.show.looks?.[look]?.name || look) : '';
    const rows = ROLES.map(role => {
      const trim = Number(person.overrides?.[pos.id]?.[role] ?? person.trims?.[role] ?? 0);
      const fx = (trimmedFor(id, pos) || []).filter(f => f.role === role && f.from != null && f.to != null);
      const mean = k => (fx.length ? Math.round(fx.reduce((sum, f) => sum + f[k], 0) / fx.length) : null);
      return { role: up(role), from: mean('from'), to: mean('to'), trim };
    });
    return { title: `${up(pos.name)}${lookName ? ` · ${up(lookName)}` : ''} + ${up(person.name)}`, rows };
  };

  // A press on the slider that changes nothing sends no change event.
  for (const t of ['pointerup', 'pointercancel']) addEventListener(t, () => { if (sliding) setTimeout(() => { sliding = false; Q.render(); }, 0); }, true);

  // ---- positions: a space's seats, and the group behind each role ----
  const rawRole = (p, role) => p?.[role] || p?.roles?.[role] || '';
  const inSpace = (id, seen = new Set()) => {
    if (Q.show.fixtures?.[id]) return Q.show.fixtures[id].space === Q.space ? [id] : [];
    if (seen.has(id)) return [];
    seen.add(id);
    return (Q.show.groups?.[id]?.members || []).flatMap(m => inSpace(m, seen));
  };
  const groupName = id => up(Q.show.groups?.[id]?.name || Q.show.fixtures?.[id]?.label || id);
  const usableGroups = () => Object.keys(Q.show.groups || {}).filter(id => inSpace(id).length)
    .sort((a, b) => groupName(a).localeCompare(groupName(b), undefined, { numeric: true }));

  const sendSeat = async cmd => {
    const r = await Q.send({ space: Q.space, ...cmd });
    drawn = ''; Q.render();
    return r;
  };
  const newSeat = async () => {
    const name = await Q.prompt('New position name'); if (!name) return;
    made = name.split(/\s+/).join(' ').toUpperCase();
    const r = await sendSeat({ op: 'position', name });
    if (!r.ok) made = null;
  };
  const renameSeat = async (p, typed) => {
    const name = typed ?? await Q.prompt('Name', p.name);
    if (name && name !== p.name) await sendSeat({ op: 'position', position: p.id, name });
    else { drawn = ''; Q.render(); }
  };
  const deleteSeat = async p => {
    if (await Q.confirm(`DELETE POSITION ${up(p.name)}?`, 'DELETE', true)) await sendSeat({ op: 'position', position: p.id, remove: true });
  };

  // IMPORT POSITIONS: a show of the shows folder, or a show file from this computer. The engine asks what to do with
  // names already here, and which space when the other show has several.
  const runImport = async cmd => {
    let r = await sendSeat({ op: 'positionimport', ...cmd });
    while (!r.ok && r.ask?.options?.length) {
      const all = r.ask.options;
      const pick = await Q.choose(r.ask.question, [{ id: 'no', label: 'CANCEL' }, ...all.map((o, i) => ({ id: String(i), label: o.label, cls: i ? '' : 'on' }))]);
      if (pick === 'no') return;
      r = await sendSeat(all[Number(pick)].cmd);
    }
    if (r.message) Q.toast(r.message, !r.ok);
  };
  const fromFile = async file => {
    let d;
    try { d = JSON.parse(await file.text()); } catch { return Q.toast('NOT A QLX SHOW FILE (.QLX.JSON)', true); }
    // Only what the import reads is sent: the positions and the names of the groups behind them.
    const pickOf = (o, keys) => Object.fromEntries(Object.entries(o || {}).map(([id, v]) => [id, Object.fromEntries(keys.map(k => [k, v?.[k]]))]));
    return runImport({ show: { spaces: pickOf(d.spaces, ['name', 'talentPositions']), groups: pickOf(d.groups, ['name']) } });
  };
  const importSeats = async () => {
    const lib = await Q.call('GET', '/api/show/library');
    const chooser = h('input', { type: 'file', accept: '.json', 'aria-label': 'Show file', style: { display: 'none' } });
    const d = h('dialog', { class: 'seatimport' }, h('div', { class: 'hd' }, 'IMPORT POSITIONS'),
      h('div', { class: 'k' }, 'SHOWS FOLDER'),
      h('div', { class: 'seatshows' }, (lib.items || []).map(x => h('button', { type: 'button', onclick: () => { d.close(); runImport({ from: x.name }); } }, up(x.name))),
        (lib.items || []).length ? [] : [h('div', { class: 'dim m' }, 'NO OTHER SHOWS SAVED')]),
      h('menu', {}, chooser,
        h('button', { type: 'button', onclick: () => chooser.click() }, 'SHOW FILE…'),
        h('button', { onclick: () => d.close() }, 'CANCEL')));
    chooser.addEventListener('change', () => { const f = chooser.files?.[0]; d.close(); if (f) fromFile(f); });
    d.onclose = () => d.remove();
    document.body.append(d); d.showModal();
  };

  const viewSwitch = () => h('div', { class: 'seg talviews', role: 'group', 'aria-label': 'Talent view' },
    [['people', 'PEOPLE'], ['positions', 'POSITIONS']].map(([id, label]) => h('button', { type: 'button', 'data-view': id,
      class: Q.talentView === id ? 'sel' : '', 'aria-pressed': String(Q.talentView === id), onclick: () => { Q.talentView = id; menuId = null; openChip = null; Q.feedback(`TALENT · ${label}`); Q.render(); } }, label)));

  const seatViews = () => {
    const list = positions();
    const added = made && list.find(p => up(p.name) === made);
    if (added) { seat = added.id; made = null; }
    if (!list.some(p => p.id === seat)) seat = list[0]?.id || null;
    const at = list.find(p => p.id === seat);
    const menu = p => [{ label: 'RENAME…', run: () => renameSeat(p) }, { label: 'DELETE…', danger: true, run: () => deleteSeat(p) }];
    const left = h('aside', { class: 'tallib' }, viewSwitch(),
      h('div', { class: 'tallist', id: 'seatlist' },
        ...list.map(p => h('button', { type: 'button', class: 'seatrow' + (p.id === seat ? ' sel' : ''), 'data-seat': p.id, ...Q.contextMenu(() => menu(p)),
          onclick: () => { seat = p.id; Q.feedback(`POSITION · ${up(p.name)}`); Q.render(); } },
          h('span', {}, up(p.name)),
          h('span', { class: 'dim' }, ROLES.filter(r => rawRole(p, r)).map(r => up(r)).join(' · ') || 'NO GROUPS'))),
        ...(list.length ? [] : [h('div', { class: 'dim m' }, 'NO TALENT POSITIONS ON THIS SPACE')])),
      h('button', { type: 'button', class: 'talnew', 'data-action': 'new-position', onclick: newSeat }, '+ NEW POSITION'),
      h('button', { type: 'button', class: 'talnew', 'data-action': 'import-positions', onclick: importSeats }, 'IMPORT…'));
    const groups = usableGroups();
    const main = h('main', { class: 'talmain' }, at
      ? h('div', { class: 'talinspect' },
        h('div', { class: 'talhead' },
          h('input', { class: 'm seatname', value: at.name, 'aria-label': 'Position name', onchange: e => renameSeat(at, e.target.value.trim()) }),
          h('button', { type: 'button', 'data-action': 'delete-position', onclick: () => deleteSeat(at) }, 'DELETE…')),
        h('div', { class: 'seatroles' }, ROLES.map(role => {
          const value = rawRole(at, role);
          const fixtures = value ? inSpace(value) : [];
          return h('div', { class: 'seatrole' },
            h('span', { class: 'lab' }, up(role)),
            h('select', { class: 'm', 'aria-label': `${role} group`, onchange: e => sendSeat({ op: 'position', position: at.id, [role]: e.target.value || null }) },
              h('option', { value: '', selected: !value }, '— NONE'),
              (value && !groups.includes(value) ? [value, ...groups] : groups).map(id => h('option', { value: id, selected: id === value }, groupName(id)))),
            h('span', { class: 'dim' }, fixtures.length ? fixtures.map(id => (Q.show.fixtures[id].number != null ? Q.chLabel(id) : up(Q.show.fixtures[id].label || id))).join(' · ') : value ? 'NO FIXTURES IN THIS SPACE' : ''));
        })))
      : h('div', { class: 'dim m pad' }, 'ADD A POSITION, OR IMPORT THEM FROM ANOTHER SHOW'));
    return [left, main];
  };

  Q.addPage('talent', {
    mount(root) {
      root.append(h('div', { class: 'talentpage', id: 'talentpage' }));
      drawn = ''; sliding = false;
      if (!selected) {
        const first = filtered()[0]?.[0];
        selected = first || null;
      }
    },
    leave() { menuId = null; openChip = null; },
    render() {
      const box = $('#talentpage'); if (!box || sliding) return;
      const at = positions();
      loadTrimmed(selected, at.find(p => assign()[p.id] === selected) || at[0]);
      const want = JSON.stringify([Q.talentView, seat, Q.show.seq, Q.show.talent, Q.space, filter, find, selected, menuId, openChip, chipFind, assign(), recent(), Q.spaceState(Q.space).look, trimmed]);
      if (want === drawn) return;
      drawn = want;
      const list = filtered();
      if (selected && !people().some(([id]) => id === selected)) selected = list[0]?.[0] || null;
      const person = selected ? Q.show.talent?.[selected] : null;
      const posList = positions();
      const a = assign();
      const primaryPos = posList.find(p => a[p.id] === selected) || posList[0];

      const roster = h('aside', { class: 'tallib' }, viewSwitch(),
        h('div', { class: 'talfind' },
          h('input', { type: 'search', class: 'm', value: find, placeholder: 'FIND', 'aria-label': 'Find talent',
            oninput: e => { find = e.target.value; Q.render(); } }),
          h('span', { class: 'count' }, String(list.length))),
        h('div', { class: 'talfilters' }, FILTERS.map(([id, l]) =>
          h('button', { type: 'button', class: filter === id ? 'sel' : '', onclick: () => { filter = id; Q.feedback(`TALENT FILTER · ${l}`); Q.render(); } }, l))),
        h('div', { class: 'tallist', id: 'tallist' },
          ...list.map(([id, p]) => {
            const seat = seatFor(id);
            // Right-click / long press: the same items as the row's ⋯ menu below.
            const row = h('div', { class: 'talrow' + (id === selected ? ' sel' : ''), ...Q.contextMenu(() => [
              { label: 'RENAME…', run: async () => { const name = await Q.prompt('Name', p.name); if (name) { await savePerson(id, { ...p, name }); Q.render(); } } },
              { label: 'ASSIGN POSITION', run: () => { selected = id; menuId = null; openChip = posList[0]?.id || null; Q.render(); } },
              { label: 'DELETE…', danger: true, run: async () => {
                if (!await Q.confirm(`Delete ${up(p.name)}?`, 'DELETE', true)) return;
                await savePerson(id, null); if (selected === id) selected = null; Q.render();
              } },
            ]) },
              h('button', { type: 'button', class: 'person', onclick: () => { selected = id; menuId = null; Q.feedback(`TALENT · ${up(p.name)}`); Q.render(); } },
                h('span', {}, up(p.name)),
                h('span', { class: 'tag' }, (p.tags?.[0] || '').toUpperCase().slice(0, 4) || '—'),
                h('span', { class: 'seat' }, seat || '')),
              h('button', { type: 'button', class: 'opt', 'aria-label': `${p.name} more`, 'aria-expanded': String(menuId === id),
                onclick: e => { e.stopPropagation(); menuId = menuId === id ? null : id; Q.render(); } }, '⋯'));
            const menu = menuId === id ? h('div', { class: 'talmenu', role: 'menu' },
              h('button', { type: 'button', role: 'menuitem', onclick: async () => {
                if (!await Q.confirm(`Delete ${up(p.name)}?`, 'DELETE', true)) return;
                await savePerson(id, null); menuId = null; if (selected === id) selected = null; Q.render();
              } }, 'Delete Talent'),
              h('button', { type: 'button', role: 'menuitem', onclick: async () => {
                const name = await Q.prompt('Name', p.name); if (!name) return;
                await savePerson(id, { ...p, name }); menuId = null; Q.render();
              } }, 'Rename Talent'),
              h('button', { type: 'button', role: 'menuitem', onclick: () => { selected = id; menuId = null; openChip = posList[0]?.id || null; Q.render(); } }, 'Assign new position'),
              h('div', { class: 'note' }, 'Menu inserts below the row — no column reflow.')) : null;
            return menu ? h('div', {}, row, menu) : row;
          }),
          ...(list.length ? [] : [h('div', { class: 'dim m' }, 'NO MATCHES')])),
        h('button', { type: 'button', class: 'talnew', onclick: async () => {
          const name = await Q.prompt('New talent name'); if (!name) return;
          const base = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'talent';
          let id = base, n = 2;
          while (Q.show.talent?.[id]) id = `${base}-${n++}`; // the id is only a key: a second Mike is another person
          const r = await savePerson(id, { name, tags: filter === 'all' || filter === 'archived' ? ['evening'] : [filter], trims: { key: 0, fill: 0, back: 0, side: 0 } });
          if (r.ok) { selected = id; Q.render(); }
        } }, '+ NEW TALENT'));

      const trims = person ? h('div', { class: 'taltrims' },
        h('div', { class: 'k' }, 'TRIM · relative to the look'),
        h('div', { class: 'taltrimgrid' }, ROLES.map(role => {
          const v = Number(person.trims?.[role] ?? 0);
          return h('div', { class: 'taltrim' },
            h('span', { class: 'lab' }, up(role)),
            h('span', { class: `num ${trimClass(v)}` }, fmtTrim(v)),
            h('input', { type: 'range', min: -40, max: 40, value: v, 'aria-label': `${role} trim`,
              onpointerdown: () => { sliding = true; },
              oninput: e => {
                const next = { ...person, trims: { ...(person.trims || {}), [role]: Number(e.target.value) } };
                Q.show.talent[selected] = next;
                e.target.previousElementSibling.textContent = fmtTrim(e.target.value);
                e.target.previousElementSibling.className = `num ${trimClass(e.target.value)}`;
              },
              onchange: async e => {
                sliding = false;
                await savePerson(selected, { ...person, trims: { ...(person.trims || {}), [role]: Number(e.target.value) } });
              } }));
        })),
        h('div', { class: 'taltrimgrid' },
          h('div', { class: 'taltrim' },
            h('span', { class: 'lab' }, 'CCT'),
            h('span', { class: 'num' }, person.cct == null ? '—' : `${person.cct > 0 ? '+' : ''}${person.cct}K`)),
          h('div', { class: 'talmore' }, h('span', {}, 'MORE ▸'), h('span', { class: 'dim' }, person.more || 'per-position overrides')))) : null;

      const triggers = person && primaryPos ? (() => {
        const pos = up(primaryPos.id).replace(/\s+/g, '_');
        const who = up(person.short || person.name).replace(/\s+/g, '_');
        return h('div', { class: 'taltriggers' },
          h('div', { class: 'k' }, 'TRIGGERS'),
          h('div', { class: 'taltriggrid' },
            h('span', { class: 'dim' }, 'RossTalk'), h('span', {}, `CMD SPACE ${Q.space} TALENT ${pos} ${who}`),
            h('span', { class: 'dim' }, 'OSC'), h('span', {}, `/qlx/cmd "${Q.space}" "TALENT ${pos} ${who}"`),
            h('span', { class: 'dim' }, 'Rundown'), h('span', {}, person.rundown || '—'),
            h('span', { class: 'dim' }, 'Clear'), h('span', {}, `CMD SPACE ${Q.space} TALENT ${pos} NONE`)));
      })() : null;

      const delta = person && primaryPos ? (() => {
        const d = deltaFor(selected, person, primaryPos);
        return h('div', { class: 'taldelta' },
          h('div', { class: 'k' }, d.title),
          h('div', { class: 'taldeltagrid' }, d.rows.map(r =>
            h('div', { class: 'taldeltarow' },
              h('span', { class: 'role' }, r.role),
              h('span', { class: 'swatch', 'aria-hidden': 'true' }),
              h('span', { class: `vals ${trimClass(r.trim)}` },
                r.from == null || r.to == null ? '—' : `${r.from} → ${r.to}`)))));
      })() : null;

      const channels = person && primaryPos ? h('div', { class: 'talchgrid' },
        (trimmedFor(selected, primaryPos) || []).map(({ role, trim, to, fixture: id }) => {
          const label = Q.show.fixtures?.[id]?.label || id;
          const shown = to == null ? '—' : `${Math.round(to)}%`;
          return h('div', { class: 'talch' },
            h('span', { class: 'id' }, Q.chLabel(id)),
            h('span', { class: 'val' }, shown),
            h('span', { class: 'name' }, up(label)),
            h('span', { class: 'meta' }, `${up(role)}${trim ? ` ${fmtTrim(trim)}` : ''}`));
        })) : null;

      const center = h('main', { class: 'talmain' },
        person ? h('div', { class: 'talinspect' },
          h('div', { class: 'talhead' },
            h('span', { class: 'name' }, up(person.name)),
            h('span', { class: 'dim' }, `${(person.tags || []).map(up).join(' · ') || '—'}`)),
          trims, triggers, delta, channels)
          : h('div', { class: 'dim m pad' }, 'SELECT A PERSON'));

      const chips = h('aside', { class: 'talright' },
        h('div', { class: 'k' }, 'ON RUN · POSITION CHIPS'),
        ...posList.map(pos => {
          const who = a[pos.id] ? Q.show.talent?.[a[pos.id]] : null;
          const open = openChip === pos.id;
          return h('div', { class: 'talchipwrap' },
            h('button', { type: 'button', class: 'talchip' + (who && a[pos.id] === selected ? ' on' : '') + (open ? ' open' : ''),
              onclick: () => { openChip = open ? null : pos.id; chipFind = ''; Q.render(); } },
              h('span', { class: 'pos' }, up(pos.name)),
              h('span', { class: 'who' }, who ? up(who.name) : '—'),
              h('span', { class: 'dim' }, '▾')),
            open ? h('div', { class: 'talpicker' },
              h('input', { type: 'search', class: 'm', value: chipFind, placeholder: 'FIND', 'aria-label': 'Find a person', autofocus: true,
                oninput: e => { chipFind = e.target.value; Q.render(); } }),
              h('div', { class: 'k' }, `RECENT · ${up(pos.name)}`),
              ...(recent()[pos.id] || []).slice(0, 4).map(id => {
                const p = Q.show.talent?.[id]; if (!p) return null;
                return h('button', { type: 'button', onclick: () => assignPerson(pos.id, id) }, up(p.name));
              }).filter(Boolean),
              h('div', { class: 'k' }, 'MATCHES'),
              ...people().filter(([, p]) => {
                if (p.archived) return false;
                const q = chipFind.trim().toLowerCase();
                if (!q) return true;
                return up(p.name).toLowerCase().includes(q) || up(p.short).toLowerCase().includes(q);
              }).slice(0, 8).map(([id, p]) => {
                const elsewhere = Object.entries(a).find(([pid, tid]) => tid === id && pid !== pos.id);
                return h('button', { type: 'button', onclick: () => assignPerson(pos.id, id) },
                  up(p.name), elsewhere ? h('span', { class: 'dim' }, ` at ${up(positions().find(x => x.id === elsewhere[0])?.name || elsewhere[0])}`) : null);
              }),
              h('button', { type: 'button', class: 'dim', onclick: () => assignPerson(pos.id, null) }, '— NONE')) : null);
        }),
        ...(posList.length ? [] : [h('div', { class: 'dim m' }, 'NO TALENT POSITIONS ON THIS SPACE')]));

      const f = document.activeElement, label = f && box.contains(f) ? f.getAttribute('aria-label') : null, caret = f?.selectionStart;
      // Positions take the whole page: who stands on each is RUN's business and the people view's.
      box.replaceChildren(Q.talentView === 'positions'
        ? h('div', { class: 'talentlayout seats' }, ...seatViews())
        : h('div', { class: 'talentlayout' }, roster, center, chips));
      const again = label && box.querySelector(`[aria-label="${label}"]`);
      if (again) { again.focus({ preventScroll: true }); if (again.type === 'search' && caret != null) again.setSelectionRange(caret, caret); }
    },
  });
})();
