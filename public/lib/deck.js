// QLX Stream Deck layouts: the models, what each key does, how it reads and when it is lit. One module for the
// server (Companion presses, the Companion map), SETUP > DECKS (the editor) and RUN > DECK (the live deck), so the
// three never disagree. Pure JavaScript, no Node imports (served to the panel).
//
// Show file: "decks": { "<id>": { "name", "model", "pages": [{ "name", "keys": { "<index>": <key> } }] } }
//   key: { "do": "look" | "overlay" | "fx" | "fxstop" | "release" | "onair" | "blackout" | "safe" | "page" | "line"
//          | "handover" (pair: HAND OVER, press twice) | "pair" (pair status, no command)
//          | "alert" (pair or output trouble: flashes, shows the reason, no command),
//          "hold" (ms, 200 to 3000, 0 = on press: fire after the key is held that long; default 1000 for blackout and output; Companion file only),
//          "space", "id" (look/overlay/fx), "page" (index, for "page"), "line" (a command line), "label", "color" }
// Keys count left to right, top to bottom, from 0. Dials (Studio, Plus) are listed by model; they step through a
// space's looks (turn) and take the one shown (push), as on the Dec 5 deck. ARCHIVED looks are skipped.

export const MODELS = {
  studio: { name: 'Stream Deck Studio', cols: 16, rows: 2, dials: 2 },
  xl: { name: 'Stream Deck XL', cols: 8, rows: 4, dials: 0 },
  mk2: { name: 'Stream Deck MK.2', cols: 5, rows: 3, dials: 0 },
  plus: { name: 'Stream Deck +', cols: 4, rows: 2, dials: 4 },
  neo: { name: 'Stream Deck Neo', cols: 4, rows: 2, dials: 0 },
  mini: { name: 'Stream Deck Mini', cols: 3, rows: 2, dials: 0 },
};
export const ACTIONS = { look: 'TAKE LOOK', overlay: 'OVERLAY ON/OFF', fx: 'FX ON/OFF', fxstop: 'STOP ALL FX', rec: 'PLAY RECORDING', release: 'ALL OFF (HOME)', onair: 'ON AIR ON/OFF', blackout: 'BLACKOUT ON/OFF', safe: 'SAFE ON/OFF', page: 'GO TO PAGE', line: 'COMMAND LINE', handover: 'HAND OVER (PAIR)', pair: 'PAIR STATUS', output: 'OUTPUT KILL/RELEASE', alert: 'ALERT (FLASHES)' };
export const PAIR_KEYS = new Set(['handover', 'pair', 'output', 'alert']); // keys about the pair or the outputs: no space, no command here (the server runs them)
const SECT = { look: 'looks', overlay: 'overlays', fx: 'fx', rec: 'recordings' };
const isObj = v => v && typeof v === 'object' && !Array.isArray(v);
// Hold-to-fire ms: the key's own (0 = on press), else BLACKOUT and OUTPUT KILL ask for 1 s.
export const keyHold = key => (key?.hold != null ? Number(key.hold) || 0 : ['blackout', 'output'].includes(key?.do) ? 1000 : 0);
export const keyCount = model => (MODELS[model] ? MODELS[model].cols * MODELS[model].rows : 0);

// Problems with one deck in a compiled show (for the show checker), as text.
export function deckProblems(show, id, d) {
  const out = [];
  if (!isObj(d)) return [`Deck ${id}: must be an object`];
  const M = MODELS[d.model];
  if (!M) return [`Deck ${id}: model must be one of ${Object.keys(MODELS).join(', ')}`];
  const pages = Array.isArray(d.pages) ? d.pages : [];
  if (pages.length > 30) out.push(`Deck ${id}: 30 pages at most`);
  pages.forEach((p, n) => {
    for (const [k, key] of Object.entries(isObj(p?.keys) ? p.keys : {})) {
      const at = `Deck ${id} page ${n + 1} key ${Number(k) + 1}`;
      if (!/^\d+$/.test(k) || Number(k) >= M.cols * M.rows) { out.push(`${at}: no such key on a ${M.name}`); continue; }
      if (!isObj(key) || !ACTIONS[key.do]) { out.push(`${at}: "do" must be one of ${Object.keys(ACTIONS).join(', ')}`); continue; }
      if (key.color != null && !/^#[0-9a-f]{6}$/i.test(key.color)) out.push(`${at}: color must be like #2fd17c`);
      if (key.hold != null && key.hold !== 0 && !(Number.isFinite(key.hold) && key.hold >= 200 && key.hold <= 3000)) out.push(`${at}: hold must be 200 to 3000 ms`);
      if (SECT[key.do]) {
        const o = show[SECT[key.do]]?.[key.id];
        if (!o) out.push(`${at}: no ${key.do} "${key.id}"`);
      } else if (['fxstop', 'release', 'onair', 'blackout', 'safe'].includes(key.do)) {
        if (!show.spaces[key.space]) out.push(`${at}: no space "${key.space}"`);
      } else if (key.do === 'page') {
        if (!Number.isInteger(key.page) || key.page < 0 || key.page >= pages.length) out.push(`${at}: no page ${Number(key.page) + 1}`);
      } else if (key.do === 'line' && !(typeof key.line === 'string' && key.line.trim())) out.push(`${at}: the command line is empty`);
    }
  });
  if (d.dials != null && !Array.isArray(d.dials)) out.push(`Deck ${id}: dials must be a list of spaces`);
  for (const sp of d.dials || []) if (sp && !show.spaces[sp]) out.push(`Deck ${id}: dial space "${sp}" doesn't exist`);
  return out;
}

// The space a key works in.
export const keySpace = (show, key) => (SECT[key?.do] ? show[SECT[key.do]]?.[key.id]?.space : key?.space) || null;

// What a key says: its own label, else the object's name, else the action.
export function keyLabel(show, key) {
  if (!key) return '';
  if (key.label) return key.label;
  if (SECT[key.do]) return show[SECT[key.do]]?.[key.id]?.name || key.id || '';
  if (key.do === 'page') return `PAGE ${Number(key.page) + 1}`;
  if (key.do === 'line') return key.line;
  if (key.do === 'handover') return 'HAND OVER';
  if (key.do === 'pair') return 'PAIR';
  if (key.do === 'output') return 'OUTPUT KILL';
  if (key.do === 'alert') return 'ALERT';
  const sp = show.spaces[key.space]?.name || key.space || '';
  return { fxstop: 'STOP ALL FX', release: `${sp} OFF`, onair: 'ON AIR', blackout: 'BLACKOUT', safe: 'SAFE' }[key.do] || '';
}
export const keySub = (show, key) => (!key ? '' : key.do === 'output' ? 'OUTPUT' : PAIR_KEYS.has(key.do) ? 'PAIR' : key.do === 'line' ? 'COMMAND' : key.do === 'page' ? 'PAGE' : key.do === 'look' ? 'LOOK' : key.do === 'overlay' ? 'OVERLAY' : key.do === 'fx' ? 'FX' : key.do === 'rec' ? 'REC' : String(show.spaces[key.space]?.name || key.space || '').toUpperCase());

// Lit: from what is live on the controller (whoever fired it), so a look from the switcher lights its key too.
// status: engine.status() (per space: look, overlays [{overlay}], fx [{fx}], onAir, blackout, safe).
export function keyLive(show, status, key) {
  if (!key) return false;
  const st = status?.[keySpace(show, key)];
  if (!st) return false;
  switch (key.do) {
    case 'look': return st.look === key.id;
    case 'overlay': return !!st.overlays?.some(o => o.overlay === key.id);
    case 'fx': return !!st.fx?.some(o => o.fx === key.id);
    case 'rec': return st.rec?.rec === key.id && !st.rec.out;
    case 'fxstop': return !!st.fx?.length; // armed: any FX running in the space
    case 'onair': return !!st.onAir;
    case 'blackout': return !!st.blackout;
    case 'safe': return !!st.safe;
    default: return false;
  }
}

// A key's action as URL query (Companion press URLs carry it, Dec 15): "do=look&id=main.am", "do=release&kspace=main".
// Only keys that map to one engine command; page, line and pair keys still go by deck/page/key.
export const KEY_QUERY_DOS = new Set(['look', 'overlay', 'fx', 'rec', 'fxstop', 'release', 'onair', 'blackout', 'safe', 'output']);
export function keyQuery(key) {
  if (!key || !KEY_QUERY_DOS.has(key.do)) return '';
  return key.do === 'output' ? 'do=output' : SECT[key.do] ? `do=${encodeURIComponent(key.do)}&id=${encodeURIComponent(key.id)}` : `do=${encodeURIComponent(key.do)}&kspace=${encodeURIComponent(key.space)}`;
}
// The key a press URL describes ({ do, id } or { do, space }), or { error } when it names nothing on this show.
// null when the URL carries no action (an older Companion export): the caller uses the saved deck key.
export function keyFromQuery(show, q) {
  const what = q.get('do');
  if (!what) return null;
  if (!KEY_QUERY_DOS.has(what)) return { error: `UNKNOWN KEY ACTION ${String(what).toUpperCase().slice(0, 20)}` };
  if (what === 'output') return { do: 'output' };
  if (SECT[what]) {
    const id = q.get('id') || '';
    return show[SECT[what]]?.[id] ? { do: what, id } : { error: `NO ${what.toUpperCase()} ${id.toUpperCase().slice(0, 40)} ON THIS SERVER` };
  }
  const space = q.get('kspace') || ''; // not "space": RUN > DECK sends that for the echo
  return show.spaces?.[space] ? { do: what, space } : { error: `NO SPACE ${space.toUpperCase().slice(0, 40)} ON THIS SERVER` };
}

// The command a press sends (null for "page" and "line", which the caller handles). Toggles read what is live now.
export function keyCommand(show, status, key) {
  const sp = keySpace(show, key), st = status?.[sp] || {}, live = keyLive(show, status, key);
  switch (key?.do) {
    case 'look': return { op: 'fire', space: sp, look: key.id };
    case 'overlay': return { op: 'overlay', space: sp, overlay: key.id, on: !live };
    case 'fx': return { op: 'fx', space: sp, fx: key.id, on: !!show.fx?.[key.id]?.oneShot || !live };
    case 'rec': return { op: 'rec', space: sp, rec: key.id, on: !live };
    case 'fxstop': return { op: 'fx', space: sp, fx: 'all', on: false }; // STOP ALL FX (OUT fade)
    case 'release': return { op: 'release', space: sp };
    case 'onair': return { op: 'onair', space: sp, on: !st.onAir };
    case 'blackout': return { op: 'blackout', space: sp, on: !st.blackout };
    case 'safe': return { op: 'panic', space: sp, on: !st.safe };
    default: return null;
  }
}

// A first layout for a space, as on the Dec 5 deck: its looks, then overlays and FX, with ALL OFF, ON AIR and
// BLACKOUT at the end of the last row. More than fits goes onto more pages, each with a NEXT/BACK key. A page that
// holds FX keys also gets STOP ALL FX, just before the paging key (or before ALL OFF when there is no paging).
export function autoFill(show, space, model) {
  const M = MODELS[model]; if (!M) return [];
  const n = M.cols * M.rows;
  const of = (sect, kind) => Object.entries(show[sect] || {}).filter(([, o]) => o.space === space && !(kind === 'look' && o.archived)).map(([id]) => ({ do: kind, id }));
  const items = [...of('looks', 'look'), ...of('overlays', 'overlay'), ...of('fx', 'fx')];
  const fixed = [{ do: 'release', space }, { do: 'onair', space }, { do: 'blackout', space }].slice(0, n >= 8 ? 3 : 1);
  const split = paging => {
    const out = [];
    for (let i = 0; i < items.length || !out.length;) {
      const base = n - fixed.length - (paging ? 1 : 0);
      let take = items.slice(i, i + base);
      if (take.some(k => k.do === 'fx')) take = items.slice(i, i + base - 1);
      out.push(take); i += take.length;
      if (!take.length) break;
    }
    return out;
  };
  let groups = split(false);
  const paging = groups.length > 1;
  if (paging) groups = split(true);
  const name = String(show.spaces[space]?.name || space).toUpperCase();
  const stopAt = n - fixed.length - (paging ? 1 : 0) - 1;
  const pages = groups.map((g, p) => {
    const keys = {};
    g.forEach((k, i) => (keys[i] = k));
    if (g.some(k => k.do === 'fx')) keys[stopAt] = { do: 'fxstop', space };
    fixed.forEach((k, i) => (keys[n - fixed.length + i] = k));
    return { name: p ? `${name} ${p + 1}` : name, keys };
  });
  if (paging) pages.forEach((pg, p) => { pg.keys[n - fixed.length - 1] = { do: 'page', page: (p + 1) % pages.length, label: p + 1 < pages.length ? 'MORE ▶' : '◀ BACK' }; });
  return pages;
}

// AUTO FILL into one page of an existing deck (SETUP > DECKS): page `at` is replaced by the space's layout; every
// other page is kept. Overflow pages go in right after `at`, and "page" keys on the kept pages are moved to follow
// the pages they pointed at. Returns { pages, added, left } (added = pages inserted after `at`; left = looks left out
// by ONE PAGE).
// ONE PAGE (opts.onePage): the space's looks with ALL OFF, ON AIR and BLACKOUT, no overlays or FX, never more than
// page `at`; looks that don't fit are left out and counted in `left`.
export function autoFillOne(show, space, model) {
  const M = MODELS[model]; if (!M) return { page: null, left: 0 };
  const n = M.cols * M.rows;
  const looks = Object.entries(show.looks || {}).filter(([, o]) => o.space === space && !o.archived).map(([id]) => ({ do: 'look', id }));
  const fixed = [{ do: 'release', space }, { do: 'onair', space }, { do: 'blackout', space }].slice(0, n >= 8 ? 3 : 1);
  const room = n - fixed.length, keys = {};
  looks.slice(0, room).forEach((k, i) => (keys[i] = k));
  fixed.forEach((k, i) => (keys[n - fixed.length + i] = k));
  return { page: { name: String(show.spaces[space]?.name || space).toUpperCase(), keys }, left: Math.max(0, looks.length - room) };
}

export function autoFillPage(pages, at, show, space, model, opts = {}) {
  const out = JSON.parse(JSON.stringify(Array.isArray(pages) && pages.length ? pages : [{ name: 'PAGE 1', keys: {} }]));
  if (!Number.isInteger(at) || at < 0 || at >= out.length) at = 0;
  let fill, left = 0;
  if (opts.onePage) { const one = autoFillOne(show, space, model); fill = one.page ? [one.page] : []; left = one.left; }
  else fill = autoFill(show, space, model);
  if (!fill.length) return { pages: out, added: 0, left };
  const added = fill.length - 1;
  for (const p of out) for (const k of Object.values(p.keys || {})) if (k?.do === 'page' && Number.isInteger(k.page) && k.page > at) k.page += added;
  for (const p of fill) for (const k of Object.values(p.keys)) if (k.do === 'page') k.page += at;
  const old = out[at]?.name;
  if (old && !/^PAGE \d+$/i.test(old)) fill[0].name = old;
  out.splice(at, 1, ...fill);
  return { pages: out, added, left };
}

// Drag to rearrange (SETUP > DECKS): key `from` onto key `to` on one page. Onto a key: the two swap. Onto an empty
// key: it moves. Returns a new keys object; the input is not changed.
export function moveKey(keys, from, to) {
  const out = { ...(keys || {}) };
  from = Number(from); to = Number(to);
  if (!Number.isInteger(from) || !Number.isInteger(to) || from === to || !out[from]) return out;
  const a = out[from], b = out[to];
  out[to] = a;
  if (b) out[from] = b; else delete out[from];
  return out;
}

// AUTO FILL · DECK: the whole deck from the show, by template (DECK_TEMPLATES; more can be added beside "spaces").
// MAIN + SPACES ("spaces", from AC's hand-built 3 × 5 deck, Dec 13): one page per space, largest first (most
// fixtures, then most looks/overlays/FX), then the rest in show order, then a SPACES page last.
//   Space page: top rows: looks, then overlays tagged "main" (still overlays); the next row starts overlays, then FX
//   (each by library number). Last row: SPACES at its first key, then STOP ALL FX (on pages with FX), <SPACE> OFF,
//   ON AIR, BLACKOUT on the right. Pages of the other spaces: MAIN (back to the first space page) on the last key
//   of the row above (AC, Dec 13). Overflow: MORE ▶ / ◀ BACK there, or just left of MAIN where MAIN is.
//   SPACES page: a key per other space, in order, then DECK (back to the first space page).
//   One space: no SPACES page and no SPACES key. Small decks (< 8 keys): ALL OFF only on the right.
// opts: include { look, fx, overlay } (default: the most that fits in max pages, dropping overlays, then FX);
//       max (pages, default 30); base (index of the first generated page, for ADD); template.
// Over max: items are cut from the tail of the largest space (overlays first) and counted in `left`.
// Returns { pages, plan: [{ space, name, items, pages, left, first }], hub (SPACES page index | null), include, left, fits }.
export const DECK_MAX_PAGES = 30;
export const DECK_TEMPLATES = { spaces: { name: 'MAIN + SPACES' } };
const byNumber = (a, b) => (a[1].number ?? Infinity) - (b[1].number ?? Infinity);
const isMain = o => Array.isArray(o?.tags) && o.tags.some(t => String(t).toLowerCase() === 'main');
// ARCHIVED looks (AC, Dec 13) get no auto fill key. A key already on a deck still fires them.
const playable = (sect, o) => !(sect === 'looks' && o?.archived);
export function rankSpaces(show) {
  const ids = Object.keys(show.spaces || {}).filter(id => !id.startsWith('_'));
  const count = (sect, id) => Object.values(show[sect] || {}).filter(o => o?.space === id && playable(sect, o)).length;
  const score = id => [count('fixtures', id), count('looks', id) + count('overlays', id) + count('fx', id)];
  const first = ids.map((id, i) => ({ id, i, s: score(id) })).sort((a, b) => b.s[0] - a.s[0] || b.s[1] - a.s[1] || a.i - b.i)[0]?.id;
  return first ? [first, ...ids.filter(id => id !== first)] : []; // the largest, then the rest in show order
}
// A space's items in deck order; `top` marks the ones for the top rows (looks, overlays tagged "main").
function spaceItems(show, space, inc) {
  const of = (sect, kind, pick = () => true) => (inc[kind] ? Object.entries(show[sect] || {}).filter(([, o]) => o?.space === space && playable(sect, o) && pick(o)).sort(byNumber).map(([id]) => ({ do: kind, id })) : []);
  return [...of('looks', 'look').map(k => ({ ...k, top: true })), ...of('overlays', 'overlay', isMain).map(k => ({ ...k, top: true })),
    ...of('overlays', 'overlay', o => !isMain(o)), ...of('fx', 'fx')];
}
// The fixed keys of a space page on a model: { fxstop, release, onair, blackout, hub, main, more } (key indexes or
// null). `back`: a page of a space other than the first, which gets MAIN.
function spaceSlots(model, hub, paging, back = false) {
  const M = MODELS[model], n = M.cols * M.rows, small = n < 8, last = n - M.cols;
  const S = small ? { fxstop: n - 2, release: n - 1, onair: null, blackout: null } : { fxstop: n - 4, release: n - 3, onair: n - 2, blackout: n - 1 };
  const tail = Math.min(...[S.fxstop, S.release].filter(x => x != null));
  S.hub = hub ? (last < tail ? last : tail - 1) : null;
  const spare = M.rows > 1 && last - 1 !== S.hub ? last - 1 : Math.min(tail, S.hub ?? tail) - 1;
  S.main = back && hub ? spare : null;
  S.more = paging ? (S.main != null ? spare - 1 : spare) : null;
  for (const k of ['hub', 'main', 'more']) if (S[k] != null && S[k] < 0) S[k] = null;
  return S;
}
// Lay a space's items onto pages: [[{ key, item }]]. A new section after the top rows starts on a new row.
function spaceLayout(items, model, hub, back = false) {
  const M = MODELS[model], n = M.cols * M.rows;
  const run = paging => {
    const S = spaceSlots(model, hub, paging, back), fixed = new Set(Object.values(S).filter(x => x != null));
    const free = Array.from({ length: n }, (_, i) => i).filter(i => !fixed.has(i));
    if (!free.length) return [[]];
    const pages = [];
    let i = 0;
    do {
      const page = [];
      let f = 0, sawTop = false;
      while (i < items.length && f < free.length) {
        const it = items[i];
        if (!it.top && sawTop) { // first item after the top rows: next row start on this page
          sawTop = false;
          if (free[f] % M.cols) { const g = free.findIndex((k, j) => j >= f && k % M.cols === 0); if (g < 0) break; f = g; }
        }
        if (it.top) sawTop = true;
        page.push({ key: free[f++], item: it }); i++;
      }
      pages.push(page);
    } while (i < items.length);
    return pages;
  };
  const one = run(false);
  return one.length > 1 ? run(true) : one;
}
const strip = ({ top, ...k }) => k;
export function autoFillDeck(show, model, opts = {}) {
  const M = MODELS[model], n = keyCount(model);
  const max = opts.max ?? DECK_MAX_PAGES, base = opts.base ?? 0;
  if (!M) return { pages: [], plan: [], hub: null, include: null, left: 0, fits: false };
  const spaces = rankSpaces(show), hub = spaces.length > 1;
  // SPACES: a key per other space, then DECK. More than fits: MORE/BACK on the last key.
  const hubKeys = hub ? [...spaces.slice(1).map(sp => ({ sp })), { deck: true }] : [];
  const hubGroups = [];
  if (hub) { const per = hubKeys.length > n ? n - 1 : n; for (let i = 0; i < hubKeys.length; i += per) hubGroups.push(hubKeys.slice(i, i + per)); }
  const back = sp => hub && sp !== spaces[0]; // pages of the other spaces get MAIN
  const pagesFor = (sp, items) => spaceLayout(items, model, hub, back(sp)).length;
  const plan = inc => {
    const items = Object.fromEntries(spaces.map(sp => [sp, spaceItems(show, sp, inc)]));
    const all = Object.fromEntries(spaces.map(sp => [sp, items[sp].length]));
    const total = () => hubGroups.length + spaces.reduce((t, sp) => t + pagesFor(sp, items[sp]), 0);
    for (let guard = 0; total() > max && guard < 10000; guard++) {
      const big = spaces.reduce((a, b) => (pagesFor(b, items[b]) > pagesFor(a, items[a]) ? b : a));
      const target = pagesFor(big, items[big]) - 1;
      if (target < 1) break;
      while (items[big].length && pagesFor(big, items[big]) > target) items[big] = items[big].slice(0, -1);
    }
    return { items, all, total: total() };
  };
  const INCLUDES = [{ look: true, fx: true, overlay: true }, { look: true, fx: true, overlay: false }, { look: true, fx: false, overlay: false }];
  let include = opts.include ? { look: !!opts.include.look, fx: !!opts.include.fx, overlay: !!opts.include.overlay } : null, p;
  if (include) p = plan(include);
  else for (const inc of INCLUDES) { include = inc; p = plan(inc); if (spaces.every(sp => p.items[sp].length === p.all[sp])) break; }
  // page numbers: space pages from base, SPACES pages after them
  const layouts = Object.fromEntries(spaces.map(sp => [sp, spaceLayout(p.items[sp], model, hub, back(sp))]));
  const out = [];
  let at = base;
  for (const sp of spaces) {
    out.push({ space: sp, name: String(show.spaces[sp]?.name || sp).toUpperCase(), items: p.items[sp].length, pages: layouts[sp].length, left: p.all[sp] - p.items[sp].length, first: at });
    at += layouts[sp].length;
  }
  const hubAt = hub ? at : null;
  const pages = [];
  for (const x of out) {
    const L = layouts[x.space], paging = L.length > 1, S = spaceSlots(model, hub, paging, back(x.space)), sp = x.space;
    L.forEach((page, q) => {
      const keys = {};
      for (const { key, item } of page) keys[key] = strip(item);
      if (S.hub != null) keys[S.hub] = { do: 'page', page: hubAt, label: 'SPACES' };
      if (S.main != null) keys[S.main] = { do: 'page', page: base, label: 'MAIN' };
      if (page.some(e => e.item.do === 'fx') && S.fxstop != null) keys[S.fxstop] = { do: 'fxstop', space: sp };
      keys[S.release] = { do: 'release', space: sp };
      if (S.onair != null) keys[S.onair] = { do: 'onair', space: sp };
      if (S.blackout != null) keys[S.blackout] = { do: 'blackout', space: sp };
      if (paging && S.more != null) keys[S.more] = { do: 'page', page: x.first + (q + 1) % L.length, label: q + 1 < L.length ? 'MORE ▶' : '◀ BACK' };
      pages.push({ name: paging ? `${x.name} ${q + 1}/${L.length}` : x.name, keys });
    });
  }
  hubGroups.forEach((g, q) => {
    const keys = {};
    g.forEach((k, i) => (keys[i] = k.deck ? { do: 'page', page: base, label: 'DECK' } : { do: 'page', page: out.find(x => x.space === k.sp).first, label: out.find(x => x.space === k.sp).name }));
    if (hubGroups.length > 1) keys[n - 1] = { do: 'page', page: hubAt + (q + 1) % hubGroups.length, label: q + 1 < hubGroups.length ? 'MORE ▶' : '◀ BACK' };
    pages.push({ name: q ? `SPACES ${q + 1}` : 'SPACES', keys });
  });
  const left = out.reduce((t, x) => t + x.left, 0);
  return { pages, plan: out, hub: hubAt, include, left, fits: base + pages.length <= max };
}

// AUTO FILL · DECK into an existing deck. mode "replace": the generated pages are the deck. mode "add": they go after
// the existing pages (page keys inside them shifted to match), existing pages untouched.
export function autoFillDeckInto(pages, show, model, mode = 'replace', opts = {}) {
  const keep = mode === 'add' && Array.isArray(pages) ? JSON.parse(JSON.stringify(pages)) : [];
  const r = autoFillDeck(show, model, { ...opts, base: keep.length });
  return { ...r, pages: [...keep, ...r.pages], added: r.pages.length };
}

// The Companion build sheet for one deck: per page and key, the GET to send and the variable that lights it.
export function companionSheet(show, id, d, base) {
  const M = MODELS[d.model];
  const L = [`# Companion: ${d.name || id} (${M.name}, ${M.rows} × ${M.cols}${M.dials ? `, ${M.dials} dials` : ''})`, '',
    `Each key is a Generic HTTP GET. Keys light from what is live on the controller (whoever fired it): poll \`${base}/api/companion\` (JSON into custom variables, every 250 to 500 ms) and add a "Variable: check value = 1" feedback per key.`, ''];
  (d.pages || []).forEach((p, n) => {
    L.push(`## Page ${n + 1}: ${p.name || ''}`, '', '| Row | Key | Label | Press (GET) | Lit when |', '|---|---|---|---|---|');
    for (let k = 0; k < M.cols * M.rows; k++) {
      const key = p.keys?.[k]; if (!key) continue;
      const kq = keyQuery(key), press = key.do === 'page' ? `Companion: go to page ${key.page + 1}` : `\`${base}/api/deck/press?deck=${id}&page=${n}&key=${k}${kq ? `&${kq}` : ''}\``;
      const lit = key.do === 'look' ? `look_${key.id}` : key.do === 'overlay' ? `overlay_${key.id}` : key.do === 'fx' ? `fx_${key.id}` : key.do === 'rec' ? `rec_${key.id}`
        : ['onair', 'blackout', 'safe'].includes(key.do) ? `${key.space}_${key.do}` : key.do === 'fxstop' ? `${key.space}_fx_running`
        : key.do === 'handover' ? 'pair_armed' : key.do === 'pair' ? 'pair_peer_ok' : key.do === 'output' ? 'out_killed' : '';
      L.push(`| ${Math.floor(k / M.cols) + 1} | ${(k % M.cols) + 1} | ${keyLabel(show, key).toUpperCase()} | ${press} | ${lit ? `\`$(generic:${lit})\` = 1` : ''} |`);
    }
    L.push('');
  });
  if (M.dials) {
    L.push('## Dials', '', '| Dial | Space | Turn left | Turn right | Push | Text |', '|---|---|---|---|---|---|');
    for (let i = 0; i < M.dials; i++) {
      const sp = d.dials?.[i]; if (!sp) continue;
      L.push(`| ${i + 1} | ${String(show.spaces[sp]?.name || sp).toUpperCase()} | \`${base}/api/deck/dial?deck=${id}&dial=${i}&step=-1\` | \`${base}/api/deck/dial?deck=${id}&dial=${i}&step=1\` | \`${base}/api/deck/dial?deck=${id}&dial=${i}&push=1\` | \`${base}/api/deck/dial?deck=${id}&dial=${i}\` (text) |`);
    }
    L.push('');
  }
  return L.join('\n');
}
