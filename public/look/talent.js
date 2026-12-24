// QLX EDIT · Talent people library (KD-15). Roster / trims+delta / ON RUN position chips.
// Assignments: { op: 'talent', space, position, person }. People: config section "talent" (no Setup PIN).
(() => {
  const Q = window.QLX, { h, $ } = Q;
  const ROLES = ['key', 'fill', 'back', 'side'];
  const FILTERS = [['all', 'ALL'], ['morning', 'MORNING'], ['evening', 'EVENING'], ['weekend', 'WEEKEND'], ['archived', 'ARCHIVED']];
  const up = s => String(s ?? '').toUpperCase();
  const clamp = (n, lo, hi) => Math.max(lo, Math.min(hi, n));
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

  const membersOf = ref => {
    if (!ref) return [];
    if (Q.show.fixtures?.[ref]) return [ref];
    const g = Q.show.groups?.[ref];
    if (!g) return [];
    const out = [];
    for (const m of g.members || []) out.push(...membersOf(m));
    return [...new Set(out)];
  };

  const roleFixtures = pos => {
    const rows = [];
    for (const role of ROLES) {
      const group = pos[role] || pos.roles?.[role];
      if (!group) continue;
      for (const f of membersOf(group)) rows.push({ role, id: f, label: Q.show.fixtures?.[f]?.label || f });
    }
    return rows;
  };

  const liveLevel = id => {
    const spaceLevels = Q.levels?.[Q.space] || {};
    const lv = spaceLevels[id];
    if (lv == null) return null;
    if (typeof lv === 'number') return lv;
    return lv.i ?? lv.intensity ?? lv.level ?? null;
  };

  const deltaFor = (person, pos) => {
    const look = Q.state?.spaces?.[Q.space]?.look;
    const lookName = look ? (Q.show.looks?.[look]?.name || look) : '';
    const rows = ROLES.map(role => {
      const group = pos[role] || pos.roles?.[role];
      const trim = Number(person.overrides?.[pos.id]?.[role] ?? person.trims?.[role] ?? 0);
      if (!group) return { role: up(role), from: null, to: null, trim };
      const fx = membersOf(group);
      let from = 0, to = 0, n = 0;
      for (const f of fx) {
        const base = liveLevel(f);
        if (base == null) continue;
        from += base; to += clamp(base + trim, 0, 100); n++;
      }
      return { role: up(role), from: n ? Math.round(from / n) : null, to: n ? Math.round(to / n) : null, trim };
    });
    return { title: `${up(pos.name)}${lookName ? ` · ${up(lookName)}` : ''} + ${up(person.name)}`, rows };
  };

  // A press on the slider that changes nothing sends no change event.
  for (const t of ['pointerup', 'pointercancel']) addEventListener(t, () => { if (sliding) setTimeout(() => { sliding = false; Q.render(); }, 0); }, true);

  Q.addPage('talent', {
    mount(root) {
      root.append(h('div', { class: 'talentpage', id: 'talentpage' }));
      drawn = ''; sliding = false;
      if (!selected) {
        const first = filtered()[0]?.[0];
        selected = first || null;
      }
      Q.wantLevels?.([Q.space], false);
    },
    leave() { menuId = null; openChip = null; },
    render() {
      const box = $('#talentpage'); if (!box || sliding) return;
      Q.wantLevels?.([Q.space], false);
      const want = JSON.stringify([Q.show.seq, Q.show.talent, Q.space, filter, find, selected, menuId, openChip, chipFind, assign(), recent(), Q.spaceState(Q.space).look, Q.levels?.[Q.space]?.i]);
      if (want === drawn) return;
      drawn = want;
      const list = filtered();
      if (selected && !people().some(([id]) => id === selected)) selected = list[0]?.[0] || null;
      const person = selected ? Q.show.talent?.[selected] : null;
      const posList = positions();
      const a = assign();
      const primaryPos = posList.find(p => a[p.id] === selected) || posList[0];

      const roster = h('aside', { class: 'tallib' },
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
        const d = deltaFor(person, primaryPos);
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
        roleFixtures(primaryPos).map(({ role, id, label }) => {
          const trim = Number(person.trims?.[role] ?? 0);
          const base = liveLevel(id);
          const shown = base == null ? '—' : `${Math.round(clamp(base + trim, 0, 100))}%`;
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
      box.replaceChildren(h('div', { class: 'talentlayout' }, roster, center, chips));
      const again = label && box.querySelector(`input[aria-label="${label}"]`);
      if (again) { again.focus({ preventScroll: true }); if (again.type === 'search' && caret != null) again.setSelectionRange(caret, caret); }
    },
  });
})();
