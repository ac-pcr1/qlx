// QLX look engine: the show file. Load, migrate, check and compile it into the form the resolver reads.
// Pure JavaScript, no Node imports (loadShowFile/saveShowFile in showfile.js do the disk work).
//
// A show file is plain JSON, kept in git:
//   { "qlx": 1, "name": "...", "output": { "rateHz": 40, "sourceName": "QLX", "priority": 150, "strobe": "lock" },
//     (output.strobe: "lock", the default, holds every strobe and shutter at open whatever asks for it; "allow" lets
//      looks, presets, FX and the programmer strobe. SAFE always holds it open. AC, Dec 6.)
//     "showKind": "tv-studio" | "film" | "remote" | "corporate" | "other" (optional; SHOW INFO),
//     "location": "Venue" | { "venue", "site", "note" } (optional venue/site metadata; spaces remain the stage map),
//     "homePalette": "<preset id>",
//     "spaces":   { "interview": { "name", "universes": { "6": { "priority": 150 } }, "sync": 6,
//                                  "fade": { "intensity": 3, "color": 3, "other": 0, "delay": 0 },
//                                  "backFade": 2 (seconds BACK takes unless typed with TIME; 2 when unset, AC 2026-12-06),
//                                  "homePalette": "<preset id>" (overrides the show's),
//                                  "home": { <target>: { <param>: value } }, "safe": { <target>: {...} } } },
//     "profiles": { "<id>": { "name", "modes": { "<mode>": { ... see profile.js } } } },
//     "fixtures": { "<id>": { "label", "profile", "mode", "space", "universe", "address", "also": ["1/101"], "trim": { "intensity": 90 },
//                             "map": { "x", "y", "trim?", "aim?" } (plan %; optional head height ft + aim ° for /viewer),
//                             "curve": "linear"|"s"|"square"|"log" or [[in, out], ...] 0..100 (custom) } },
//     "groups":   { "<id>": { "name", "members": ["<fixture or group id>", ...] } },
//     "presets":  { "<id>": { "name", "profiles": { "<profile id>": { <param>: number } },
//                             "values": { <target>: { <param>: number } } } },
//     "looks":    { "<id>": { "name", "space", "set": { <target>: { <param>: value } }, "timing": {...}, "tags": [],
//                             "archived": true (optional: off PLAYBACK look buttons, deck auto fill and dials; still
//                             runs by command, deck key, Companion, RossTalk, closures and triggers) } },
//     "overlays": { "<id>": { "name", "space", "set", "priority": 0, "merge": "ltp"|"htp", "in": 0.5, "out": 1,
//                             "exclusive": "<name>", "hit": { "hold": 2, "retrigger": "restart"|"ignore"|"stack" } } },
//   (LOOK n AS OVERLAY / OVERLAY n AS LOOK, program.js convert: fields only the other type has wait on the object as
//    "asLook": { timing, archived } on an overlay or "asOverlay": { priority, merge, in, out, exclusive, hit } on a
//    look, and come back on the move back. Neither is read here.)
//     "fx":       { "<id>": { "name", "space", "type": "wave"|"chase"|"random", "targets": [...], ... see fx.js } },
//     "effectsBus": { "recipes": { "<id>": { "name", "space", "kind": "pulse"|"wash"|"chase", ... fx.js fields } } },
//     "triggers": { "gpi": { "1": <command> }, "rosstalk": { "<exact text>": <command> }, "closures": { "3": <command> } } }
//   (a trigger may also be a list of commands, run in order; a closure may carry "onOpen": <command or list>)
// A <target> is a fixture id or a group id (one name space). A value is a number in physical units or
// { "preset": "<id>" }; a target may also be { "preset": "<id>" } alone, meaning every parameter that preset holds.
// Base looks are absolute: anything a look does not set goes to the space's home (AC, 2026-12-06).
// Home, like an Eos home colour palette: each fixture rests at the home palette's value for it (by fixture type,
// then by group, then by fixture, for measured tweaks), then the space's own "home" block. A parameter the palette
// leaves out rests at the profile's slot home. Nothing is a blanket setting: a CCT fixture with no setpoint
// anywhere rests at 5600 K and the file says so in a warning.
import { normMode, modeParams } from './profile.js';
import { PARAMS, rangeOf, classOf } from './params.js';
import { checkCommand, PLAYBACK_OPS, ALL_OPS } from './commands.js';
import { compileFx } from './fx.js';
import { compileRecipe } from './bus.js';
import { deckProblems } from './deck.js';
import { fillLibraryNumbers, libraryNumberOk } from './library-numbers.js';
import { compileTalent, compileTalentPositions } from './talent.js';

export const SHOW_VERSION = 1;
const ID = /^[A-Za-z0-9][A-Za-z0-9_.-]*$/;
export const LOOK_OPS = PLAYBACK_OPS;
const isObj = v => v && typeof v === 'object' && !Array.isArray(v);
const num = v => typeof v === 'number' && Number.isFinite(v);

// Schema changes go here, oldest first: MIGRATIONS[n] turns a version-n file into version n+1.
const MIGRATIONS = {};
export function migrateShow(raw) {
  const notes = [];
  let doc = structuredClone(raw);
  let v = doc.qlx ?? SHOW_VERSION;
  if (!Number.isInteger(v) || v < 0) throw new Error(`"qlx" must be a whole version number, got ${JSON.stringify(doc.qlx)}`);
  if (v > SHOW_VERSION) throw new Error(`Show file is version ${v}; this build reads up to ${SHOW_VERSION}`);
  while (v < SHOW_VERSION) {
    if (!MIGRATIONS[v]) throw new Error(`No migration from show version ${v}`);
    doc = MIGRATIONS[v](doc); notes.push(`Migrated show file from version ${v} to ${v + 1}`); v++;
  }
  doc.qlx = SHOW_VERSION;
  // Older shows and partial imports can arrive without library numbers. Materialize them before compiling.
  fillLibraryNumbers(doc);
  return { doc, notes };
}

// TSL UMD out for a space (the multiviewer under-monitor text): { protocol: 'udp'|'tcp', host, port, version: 3.1|5,
// index, screen?, label? }, or null for none.
// Dimmer curves (AC, 2026-12-06): set per fixture in the patch; linear unless set. A custom curve is a list of
// [in, out] points in % with "in" never going down; two points at the same "in" make a step, so
// [[0, 0], [100, 0], [100, 100]] stays dark until full and then snaps on (a dimmer used as a switched circuit).
export const CURVES = ['linear', 's', 'square', 'log'];
export function curveProblem(c) {
  if (c == null || CURVES.includes(c)) return null;
  if (!Array.isArray(c)) return `must be ${CURVES.join(', ')} or a list of [in, out] points`;
  if (c.length < 2) return 'needs at least two points';
  for (let k = 0; k < c.length; k++) {
    const pt = c[k];
    if (!Array.isArray(pt) || pt.length !== 2 || !pt.every(v => num(v) && v >= 0 && v <= 100)) return `point ${k + 1} must be [in, out], each 0..100`;
    if (k && pt[0] < c[k - 1][0]) return `point ${k + 1} goes back (in must not go down)`;
    if (k > 1 && pt[0] === c[k - 1][0] && pt[0] === c[k - 2][0]) return `three points at in ${pt[0]}`;
  }
  return null;
}

function tslProblem(t) {
  if (t == null) return null;
  if (!isObj(t)) return 'must be { host, port, version, index }';
  if (t.protocol != null && !['udp', 'tcp'].includes(t.protocol)) return 'protocol must be udp or tcp';
  if (typeof t.host !== 'string' || !t.host.trim()) return 'needs a host';
  if (!(Number.isInteger(t.port) && t.port > 0 && t.port < 65536)) return 'port must be 1..65535';
  if (t.version != null && ![3.1, 5].includes(Number(t.version))) return 'version must be 3.1 or 5';
  if (!(Number.isInteger(t.index) && t.index >= 0 && t.index <= 65535)) return 'index must be 0..65535';
  return null;
}

// Commands (triggers, the CLI, OSC) are checked in commands.js; re-exported here for the engine and triggers.
export { checkCommand };

// Compile a raw show (already migrated) into { show, errors, warnings }. Errors mean "do not run this":
// better a refused file at load than a dead button on air.
export function compileShow(raw) {
  const errors = [], warnings = [];
  const err = m => errors.push(m), warn = m => warnings.push(m);
  const show = { name: raw.name || 'Untitled', output: { rateHz: 40, sourceName: 'QLX', priority: 150, strobe: 'lock', ...(raw.output || {}) },
    showKind: null, location: null,
    spaces: {}, fixtures: {}, groups: {}, presets: {}, looks: {}, overlays: {}, fx: {},
    effectsBus: { recipes: {} },
    triggers: { gpi: {}, rosstalk: {}, closures: {} }, talent: {} };
  if (!['lock', 'allow'].includes(show.output.strobe)) err(`output.strobe must be "lock" or "allow", got ${JSON.stringify(show.output.strobe)}`);
  if (!(show.output.rateHz > 0 && show.output.rateHz <= 44)) err(`output.rateHz must be 1..44 (sACN allows up to 44 frames a second), got ${show.output.rateHz}`);
  // Optional show meta (SHOW INFO). Unknown kinds stay as text so older files and hand edits still load.
  if (raw.showKind != null) {
    if (typeof raw.showKind !== 'string' || !raw.showKind.trim()) err(`showKind must be text, got ${JSON.stringify(raw.showKind)}`);
    else show.showKind = raw.showKind.trim();
  }
  if (raw.location != null) {
    if (typeof raw.location === 'string') show.location = raw.location.trim() || null;
    else if (isObj(raw.location)) {
      const loc = {};
      for (const k of ['venue', 'site', 'note']) {
        if (raw.location[k] == null || raw.location[k] === '') continue;
        if (typeof raw.location[k] !== 'string') { err(`location.${k} must be text`); continue; }
        loc[k] = raw.location[k].trim();
      }
      show.location = Object.keys(loc).length ? loc : null;
    } else err(`location must be text or { venue, site, note }, got ${JSON.stringify(raw.location)}`);
  }

  const each = (key, fn) => {
    const sect = raw[key] ?? {};
    if (!isObj(sect)) { err(`"${key}" must be an object keyed by id`); return; }
    for (const [id, v] of Object.entries(sect)) {
      if (id.startsWith('_')) continue;
      if (!ID.test(id)) { err(`${key} id "${id}" must start with a letter or digit and use only letters, digits, _ . -`); continue; }
      if (!isObj(v)) { err(`${key} "${id}" must be an object`); continue; }
      fn(id, v);
    }
  };

  // Spaces and the universes each one owns. A universe belongs to one space only, so one space's look can never
  // reach another space's lights.
  const uniOwner = new Map();
  each('spaces', (id, s) => {
    const unis = {};
    const list = Array.isArray(s.universes) ? Object.fromEntries(s.universes.map(u => [u, {}])) : s.universes || {};
    for (const [u, o] of Object.entries(list)) {
      const n = Number(u);
      if (!Number.isInteger(n) || n < 1 || n > 63999) { err(`Space ${id}: universe "${u}" must be 1..63999`); continue; }
      if (uniOwner.has(n)) { err(`Universe ${n} is owned by both ${uniOwner.get(n)} and ${id}`); continue; }
      uniOwner.set(n, id);
      const pr = o?.priority ?? s.priority ?? show.output.priority;
      if (!(Number.isInteger(pr) && pr >= 0 && pr <= 200)) err(`Space ${id}, universe ${n}: sACN priority must be 0..200`);
      unis[n] = { priority: pr };
    }
    if (!Object.keys(unis).length) err(`Space ${id}: no universes`);
    if (s.backFade != null && !(num(s.backFade) && s.backFade >= 0)) err(`Space ${id}: backFade must be seconds, 0 or more`);
    if (s.manualOnTake != null && !['clear', 'keep'].includes(s.manualOnTake)) err(`Space ${id}: manualOnTake must be "clear" or "keep"`);
    if (s.sync != null && !(Number.isInteger(s.sync) && s.sync >= 1 && s.sync <= 63999)) err(`Space ${id}: sync must be a universe number for E1.31 sync packets`);
    const tsl = tslProblem(s.tsl);
    if (tsl) err(`Space ${id}: tsl ${tsl}`);
    show.spaces[id] = { id, name: s.name || id, universes: unis, sync: s.sync ?? null, fade: { intensity: 3, color: 3, other: 3, delay: 0, ...(s.fade || {}) },
      backFade: num(s.backFade) && s.backFade >= 0 ? s.backFade : 2, manualOnTake: s.manualOnTake ?? 'clear', tsl: isObj(s.tsl) ? { ...s.tsl } : null, fixtures: [], home: [], safe: [], homePalette: null, _rawPalette: s.homePalette ?? raw.homePalette ?? null,
      _rawHome: s.home || {}, _rawSafe: s.safe || {}, talentPositions: compileTalentPositions(s, err, id) };
  });
  if (!Object.keys(show.spaces).length) err('No spaces');

  show.talent = compileTalent(raw, err);

  // Profiles
  const modes = {};
  each('profiles', (id, p) => {
    if (!isObj(p.modes) || !Object.keys(p.modes).length) { err(`Profile ${id}: no modes`); return; }
    for (const [mid, m] of Object.entries(p.modes)) {
      const r = normMode(m, `Profile ${id} mode ${mid}`);
      r.errors.forEach(err);
      if (r.mode) modes[`${id}\u0000${mid}`] = r.mode;
    }
  });

  // Fixtures: profile, space, universe and address, with overlaps caught here and not on air.
  const slotOwner = new Map();
  each('fixtures', (id, f) => {
    const mode = modes[`${f.profile}\u0000${f.mode}`];
    if (!mode) { err(`Fixture ${id}: no profile "${f.profile}" mode "${f.mode}"`); return; }
    const S = show.spaces[f.space];
    if (!S) { err(`Fixture ${id}: no space "${f.space}"`); return; }
    const u = Number(f.universe), a = Number(f.address);
    // "also": more addresses the same fixture is patched to (an Eos multi-patch), each "u/a" or { universe, address }.
    const patches = [{ universe: u, address: a, primary: true }];
    if (f.also != null && !Array.isArray(f.also)) { err(`Fixture ${id}: also must be a list of addresses`); return; }
    for (const x of f.also || []) {
      const m = typeof x === 'string' ? /^(\d+)\/(\d+)$/.exec(x) : null;
      const pu = m ? +m[1] : Number(x?.universe), pa = m ? +m[2] : Number(x?.address);
      patches.push({ universe: pu, address: pa, raw: typeof x === 'string' ? x : `${x?.universe}/${x?.address}` });
    }
    let bad = false;
    for (const P of patches) {
      const where = P.primary ? `universe ${f.universe}` : `also ${P.raw}: universe ${P.universe}`;
      if (!S.universes[P.universe]) { err(`Fixture ${id}: ${where} is not one of space ${f.space}'s universes (${Object.keys(S.universes).join(', ') || 'none'})`); bad = true; break; }
      if (!Number.isInteger(P.address) || P.address < 1 || P.address + mode.footprint - 1 > 512) { err(`Fixture ${id}: address ${P.primary ? f.address : P.raw} with footprint ${mode.footprint} does not fit 1..512`); bad = true; break; }
      for (let i = P.address; i < P.address + mode.footprint; i++) {
        const k = `${P.universe}/${i}`, o = slotOwner.get(k);
        if (o) { err(`Fixture ${id} (${P.universe}/${P.address}) overlaps ${o === id ? 'its own other address' : o} at ${k}: a fixture can have several addresses, but each address belongs to one fixture`); bad = true; break; }
        slotOwner.set(k, id);
      }
      if (bad) break;
    }
    if (bad) return;
    const trim = {};
    for (const [p, v] of Object.entries(f.trim || {})) { if (num(v)) trim[p] = v; else err(`Fixture ${id}: trim ${p} must be a number`); }
    if (trim.intensity != null && !(trim.intensity >= 0 && trim.intensity <= 100)) err(`Fixture ${id}: trim intensity is a scale 0..100 %`);
    // map: where the fixture sits on the stage map (x, y in % of the space's plan). Optional; the web UI lays out the rest.
    // Optional trim (head height in ft) and aim (plan degrees) feed the plain /viewer floor view; intensity trim stays on f.trim.
    let map = null;
    if (f.map != null) {
      if (!isObj(f.map) || !num(f.map.x) || !num(f.map.y)) err(`Fixture ${id}: map must be { x, y } in % of the plan`);
      else {
        map = { x: f.map.x, y: f.map.y };
        if (f.map.trim != null) {
          if (!num(f.map.trim) || !(f.map.trim > 0 && f.map.trim < 200)) err(`Fixture ${id}: map.trim is head height in ft (0..200)`);
          else map.trim = f.map.trim;
        }
        if (f.map.aim != null) {
          if (!num(f.map.aim) || !Number.isFinite(f.map.aim)) err(`Fixture ${id}: map.aim is plan degrees`);
          else map.aim = f.map.aim;
        }
      }
    }
    const curve = curveProblem(f.curve);
    if (curve) err(`Fixture ${id}: curve ${curve}`);
    show.fixtures[id] = { id, label: f.label || id, profile: f.profile, space: f.space, universe: u, address: a, also: patches.slice(1).map(P => ({ universe: P.universe, address: P.address })), mode, params: modeParams(mode), trim,
      curve: curve || f.curve == null ? 'linear' : (Array.isArray(f.curve) ? f.curve.map(pt => [...pt]) : f.curve), ...(map ? { map } : {}) };
    S.fixtures.push(id);
  });

  // Groups: ordered members (order drives FX spread later); a group may name groups; no loops.
  const rawGroups = {};
  each('groups', (id, g) => {
    if (show.fixtures[id] || raw.fixtures?.[id]) { err(`Group ${id}: id is also a fixture id; targets share one name space`); return; }
    if (!Array.isArray(g.members)) { err(`Group ${id}: members must be a list`); return; }
    rawGroups[id] = g;
  });
  const expand = (id, seen = []) => {
    if (seen.includes(id)) { err(`Group loop: ${[...seen, id].join(' > ')}`); return []; }
    const out = [];
    for (const m of rawGroups[id].members) {
      if (show.fixtures[m]) out.push(m);
      else if (rawGroups[m]) out.push(...expand(m, [...seen, id]));
      else if (!raw.fixtures?.[m]) err(`Group ${id}: no fixture or group "${m}"`);
    }
    return [...new Set(out)];
  };
  for (const [id, g] of Object.entries(rawGroups)) {
    // Group numbers may be decimal, as on Eos (60.1, 60.2 slot in after 60 without renumbering the sequence).
    if (g.number != null && !(typeof g.number === 'number' && Number.isFinite(g.number) && g.number > 0)) err(`Group ${id}: number must be a number above 0`);
    show.groups[id] = { id, name: g.name || id, members: expand(id), number: g.number ?? null };
  }
  // Group numbers are what GROUP 3 types; palette numbers are per kind (CP 5, IP 5 and PR 5 are three palettes).
  const dupes = (list, key, what) => {
    const seen = new Map();
    for (const o of list) { if (o.number == null) continue; const k = `${key(o)}#${o.number}`; if (seen.has(k)) err(`${what} ${o.number} is used by both ${seen.get(k)} and ${o.id}`); else seen.set(k, o.id); }
  };
  dupes(Object.values(show.groups), () => '', 'Group number');

  const targetFixtures = (t, where) => {
    if (show.fixtures[t]) return [t];
    if (show.groups[t]) return show.groups[t].members;
    if (!raw.fixtures?.[t] && !rawGroups[t]) err(`${where}: no fixture or group "${t}"`);
    return null;
  };

  // Presets first (looks reference them). Values are literal numbers only.
  each('presets', (id, p) => {
    const byFix = {};
    if (p.values != null && !isObj(p.values)) { err(`Preset ${id}: values must be { target: { param: number } }`); return; }
    if (p.profiles != null && !isObj(p.profiles)) { err(`Preset ${id}: profiles must be { profile: { param: number } }`); return; }
    if (p.values == null && p.profiles == null) { err(`Preset ${id}: needs values or profiles`); return; }
    // By fixture type first: every fixture of that profile. Groups and fixtures below override it.
    for (const [pid, ps] of Object.entries(p.profiles || {})) {
      if (!isObj(raw.profiles?.[pid])) { err(`Preset ${id}: no profile "${pid}"`); continue; }
      if (!isObj(ps)) { err(`Preset ${id}, profile ${pid}: expected { param: number }`); continue; }
      const fx = Object.values(show.fixtures).filter(F => F.profile === pid);
      for (const [param, v] of Object.entries(ps)) {
        if (!num(v)) { err(`Preset ${id}, profile ${pid}.${param}: preset values must be numbers`); continue; }
        checkValue(`Preset ${id}, profile ${pid}.${param}`, param, v);
        if (fx.length && !fx.some(F => F.params.has(param))) warn(`Preset ${id}, profile ${pid}: no ${param} parameter in that profile`);
        for (const F of fx) if (F.params.has(param)) (byFix[F.id] ||= {})[param] = v;
      }
    }
    for (const [t, ps] of Object.entries(p.values || {})) {
      const fx = targetFixtures(t, `Preset ${id}`);
      if (!fx || !isObj(ps)) continue;
      const specific = !!show.fixtures[t];
      for (const [param, v] of Object.entries(ps)) {
        if (!num(v)) { err(`Preset ${id}, ${t}.${param}: preset values must be numbers`); continue; }
        checkValue(`Preset ${id}, ${t}.${param}`, param, v);
        for (const f of fx) {
          const cur = byFix[f] ||= {};
          if (specific || !cur['\u0000' + param]) { cur[param] = v; if (specific) cur['\u0000' + param] = 1; }
        }
      }
    }
    for (const o of Object.values(byFix)) for (const k of Object.keys(o)) if (k.startsWith('\u0000')) delete o[k];
    // A colour picked as xy is the fixture's colour: other colour values from its type or a group don't mix in.
    for (const o of Object.values(byFix)) if (o.x != null && o.y != null) for (const k of Object.keys(o)) if (k !== 'x' && k !== 'y' && classOf(k) === 'color') delete o[k];
    const number = p.number ?? null;
    if (number != null && !(Number.isInteger(number) && number > 0)) err(`Preset ${id}: number must be a whole number above 0`);
    if (p.palette != null && !['intensity', 'color', 'all'].includes(p.palette)) err(`Preset ${id}: palette must be intensity, color or all`);
    if (p.gel != null && typeof p.gel !== 'string') err(`Preset ${id}: gel must be a label`);
    show.presets[id] = { id, name: p.name || id, values: byFix, number, palette: p.palette ?? null, ...(typeof p.gel === 'string' ? { gel: p.gel.slice(0, 40) } : {}) };
  });

  dupes(Object.values(show.presets), P => P.palette ?? 'all', 'Palette number');

  function checkValue(where, param, v) {
    if (!PARAMS.includes(param) && !/^[a-z][a-z0-9_]*$/.test(param)) err(`${where}: "${param}" is not a parameter name`);
    const [lo, hi] = rangeOf(param);
    if (num(v) && (v < lo || v > hi)) warn(`${where}: ${v} is outside ${lo}..${hi} and will be clamped`);
  }

  // Compile a "set" block into entries [{ f, p, v }], group entries first so LTP fixture values win.
  // Library entries also carry the authoring target for the per-attribute inspector.
  function compileSet(set, spaceId, where, excluded, withSource = false, intensityOverrides) {
    const groupE = [], fixE = [];
    if (set == null) return [];
    if (!isObj(set)) { err(`${where}: set must be { target: { param: value } }`); return []; }
    for (const [t, ps] of Object.entries(set)) {
      const fx = targetFixtures(t, where);
      if (!fx) continue;
      const out = show.fixtures[t] ? fixE : groupE;
      const source = withSource ? { source: { kind: out === fixE ? 'fixture' : 'group', id: t } } : {};
      const wrong = fx.filter(f => show.fixtures[f].space !== spaceId);
      if (wrong.length) err(`${where}: ${t} includes ${wrong.join(', ')}, which ${wrong.length > 1 ? 'are' : 'is'} not in space ${spaceId}`);
      const inSpace = fx.filter(f => show.fixtures[f].space === spaceId && (out === fixE || !excluded?.has(f)));
      const keeps = (f, p) => out === fixE || p !== 'intensity' || !intensityOverrides?.has(f);
      if (isObj(ps) && typeof ps.preset === 'string' && Object.keys(ps).length === 1) {
        const P = show.presets[ps.preset];
        if (!P) { err(`${where}, ${t}: no preset "${ps.preset}"`); continue; }
        for (const f of inSpace) for (const p of Object.keys(P.values[f] || {})) if (keeps(f, p)) out.push({ f, p, v: { preset: ps.preset }, ...source });
        if (inSpace.length && !inSpace.some(f => P.values[f])) warn(`${where}, ${t}: preset ${ps.preset} holds nothing for these fixtures`);
        continue;
      }
      if (!isObj(ps)) { err(`${where}, ${t}: expected { param: value }`); continue; }
      for (const [p, v] of Object.entries(ps)) {
        const w = `${where}, ${t}.${p}`;
        if (isObj(v) && typeof v.preset === 'string') {
          const P = show.presets[v.preset];
          if (!P) { err(`${w}: no preset "${v.preset}"`); continue; }
          const missing = inSpace.filter(f => P.values[f]?.[p] == null);
          if (missing.length) warn(`${w}: preset ${v.preset} has no ${p} for ${missing.slice(0, 5).join(', ')}${missing.length > 5 ? ' ...' : ''}; home is used`);
        } else if (!num(v)) { err(`${w}: value must be a number or { "preset": id }`); continue; }
        else checkValue(w, p, v);
        const deaf = inSpace.filter(f => !show.fixtures[f].params.has(p));
        if (deaf.length && deaf.length === inSpace.length) warn(`${w}: no fixture in ${t} has a ${p} parameter`);
        for (const f of inSpace) if (keeps(f, p)) out.push({ f, p, v, ...source });
      }
    }
    return [...groupE, ...fixE];
  }

  if (raw.homePalette != null && (typeof raw.homePalette !== 'string' || !show.presets[raw.homePalette])) err(`homePalette: no preset "${raw.homePalette}"`);
  for (const S of Object.values(show.spaces)) {
    const hp = S._rawPalette;
    delete S._rawPalette;
    if (hp != null) {
      if (typeof hp === 'string' && show.presets[hp]) S.homePalette = hp;
      else if (hp !== raw.homePalette) err(`Space ${S.id} homePalette: no preset "${hp}"`);
    }
    S.home = compileSet(S._rawHome, S.id, `Space ${S.id} home`);
    const homed = new Set(S.home.filter(e => e.p === 'cct').map(e => e.f));
    const pal = S.homePalette && show.presets[S.homePalette].values;
    // Variable-CCT white sources: a CCT channel of their own, or warm and cool emitters (RGB colour mixing aside).
    const varCct = F => !!F.mode.bicolour || F.mode.slots.some(x => x.param === 'cct');
    const noSet = S.fixtures.filter(f => varCct(show.fixtures[f]) && pal?.[f]?.cct == null && !homed.has(f)
      && !show.fixtures[f].mode.slots.some(x => x.param === 'cct' && x.home != null));
    if (noSet.length) {
      const types = [...new Set(noSet.map(f => show.fixtures[f].profile))];
      warn(`Space ${S.id}: no home CCT setpoint for ${types.join(', ')} (${noSet.length} fixture${noSet.length > 1 ? 's' : ''}); resting at 5600 K. Set it in the home palette.`);
    }
    S.safe = compileSet(S._rawSafe, S.id, `Space ${S.id} safe`);
    delete S._rawHome; delete S._rawSafe;
  }

  const checkTiming = (t, where) => {
    if (t == null) return;
    if (!isObj(t)) { err(`${where}: timing must be { intensity, color, other, delay }`); return; }
    for (const [k, v] of Object.entries(t)) {
      if (!['intensity', 'color', 'other', 'delay'].includes(k)) { err(`${where}: timing has unknown key "${k}"`); continue; }
      const ok = x => num(x) && x >= 0;
      if (k === 'intensity' && isObj(v)) { if (!(v.up == null || ok(v.up)) || !(v.down == null || ok(v.down))) err(`${where}: intensity up/down must be seconds`); }
      else if (!ok(v)) err(`${where}: timing ${k} must be seconds, 0 or more`);
    }
  };
  for (const S of Object.values(show.spaces)) checkTiming(S.fade, `Space ${S.id} fade`);

  function libraryEntries(id, o, where) {
    if (o.excludedChannels != null && (!Array.isArray(o.excludedChannels) || !o.excludedChannels.every(f => typeof f === 'string' && ID.test(f)))) {
      err(`${where} ${id}: excludedChannels must be a list of fixture IDs`);
      return [];
    }
    if (o.intensityOverrides != null && (!Array.isArray(o.intensityOverrides) || !o.intensityOverrides.every(f => typeof f === 'string' && ID.test(f)))) {
      err(`${where} ${id}: intensityOverrides must be a list of fixture IDs`);
      return [];
    }
    // Keep group attributes, but let a batch-written fixture intensity win within its HTP overlay.
    const overrides = o.merge === 'htp' ? new Set(o.intensityOverrides?.filter(f => num(o.set?.[f]?.intensity))) : null;
    return compileSet(o.set, o.space, `${where} ${id}`, new Set(o.excludedChannels), true, overrides);
  }
  function libraryNumber(o, where) {
    if (!libraryNumberOk(o.number)) err(`${where}: number must be above 0 and within the safe numeric range`);
    return o.number;
  }

  each('looks', (id, L) => {
    if (!show.spaces[L.space]) { err(`Look ${id}: no space "${L.space}"`); return; }
    checkTiming(L.timing, `Look ${id}`);
    if (L.archived != null && typeof L.archived !== 'boolean') err(`Look ${id}: archived must be true or false`);
    show.looks[id] = { id, name: L.name || id, space: L.space, number: libraryNumber(L, `Look ${id}`), timing: L.timing || null, tags: Array.isArray(L.tags) ? L.tags.map(String) : [],
      archived: L.archived === true, entries: libraryEntries(id, L, 'Look') };
  });
  dupes(Object.values(show.looks), L => L.space, 'Look number');

  each('overlays', (id, O) => {
    if (!show.spaces[O.space]) { err(`Overlay ${id}: no space "${O.space}"`); return; }
    const merge = O.merge ?? 'ltp';
    if (!['ltp', 'htp'].includes(merge)) err(`Overlay ${id}: merge must be "ltp" or "htp"`);
    for (const k of ['in', 'out']) if (O[k] != null && !(num(O[k]) && O[k] >= 0)) err(`Overlay ${id}: ${k} must be seconds`);
    if (O.priority != null && !Number.isInteger(O.priority)) err(`Overlay ${id}: priority must be a whole number`);
    let hit = null;
    if (O.hit != null) {
      if (!isObj(O.hit) || !(num(O.hit.hold) && O.hit.hold >= 0)) err(`Overlay ${id}: hit must be { "hold": seconds, "retrigger": ... }`);
      const rt = O.hit?.retrigger ?? 'restart';
      if (!['restart', 'ignore', 'stack'].includes(rt)) err(`Overlay ${id}: retrigger must be restart, ignore or stack`);
      hit = { hold: O.hit?.hold ?? 0, retrigger: rt };
    }
    show.overlays[id] = { id, name: O.name || id, space: O.space, number: libraryNumber(O, `Overlay ${id}`), priority: O.priority ?? 0, merge, in: O.in ?? 0, out: O.out ?? 0,
      exclusive: O.exclusive ?? null, hit, entries: libraryEntries(id, O, 'Overlay') };
  });
  dupes(Object.values(show.overlays), O => O.space, 'Overlay number');

  each('fx', (id, X) => {
    const fx = compileFx(id, X, { show, err, warn, targetFixtures, compileSet: (set, space, where) => compileSet(set, space, where, null, true), checkValue });
    if (fx) show.fx[id] = { ...fx, number: libraryNumber(X, `FX ${id}`) };
  });
  dupes(Object.values(show.fx), X => X.space, 'FX number');

  // Live effects bus recipes (SPEC 2026-12-10): templates only; live instances are runtime.
  const busRaw = raw.effectsBus;
  if (busRaw != null) {
    if (!isObj(busRaw)) err('"effectsBus" must be an object');
    else if (busRaw.recipes != null && !isObj(busRaw.recipes)) err('"effectsBus.recipes" must be an object');
    else {
      const fxCtx = { show, err, warn, targetFixtures, compileSet: (set, space, where) => compileSet(set, space, where, null, true), checkValue };
      for (const [id, R] of Object.entries(busRaw.recipes || {})) {
        if (id.startsWith('_')) continue;
        if (!ID.test(id)) { err(`Bus recipe id "${id}" is not a plain name`); continue; }
        const recipe = compileRecipe(id, R, fxCtx);
        if (recipe) show.effectsBus.recipes[id] = recipe;
      }
    }
  }

  // Effects (`effects` section): the engine compiles them; the panel only needs to list them.
  for (const [id, E] of Object.entries(isObj(raw.effects) ? raw.effects : {})) {
    if (id.startsWith('_') || !isObj(E)) continue;
    const row = { id, name: E.name || id, space: E.space, number: E.number ?? null };
    show.fx[id] ??= row;
    show.effectsBus.recipes[id] ??= row;
  }

  const t = raw.triggers ?? {};
  if (!isObj(t)) err('"triggers" must be an object');
  else for (const sect of ['gpi', 'rosstalk', 'closures']) {
    for (const [k, cmd] of Object.entries(t[sect] || {})) {
      if (k.startsWith('_')) continue;
      // A trigger is one command or a list run in order (a base look and its set overlay from one GPI).
      const one = x => (isObj(x) && ALL_OPS.has(x.op) && !PLAYBACK_OPS.has(x.op) ? `"${x.op}" is not a playback command` : checkCommand(show, x));
      const check = c => (Array.isArray(c) ? (c.length ? c.map(one).find(Boolean) : 'empty command list') : one(c));
      const open = isObj(cmd) ? cmd.onOpen : null;
      const e = check(cmd) || (open != null && check(open) ? `onOpen: ${check(open)}` : null);
      if (e) err(`Trigger ${sect} "${k}": ${e}`);
      else show.triggers[sect][k] = cmd;
    }
  }

  // Kiosks: a locked-down playback page for one space (/kiosk/<id>), firing only the looks, overlays and FX listed.
  //   "kiosks": { "<id>": { "name", "space", "items": [{ "look" | "overlay" | "fx": id }], "release": true } }   (release: an ALL OFF key)
  // On air the kiosk is locked (the lockout has no override from a kiosk).
  // Their keys are not in the show (it is downloadable): they sit with the Setup PIN in <show>.access.json.
  show.kiosks = {};
  const K = raw.kiosks ?? {};
  if (!isObj(K)) err('"kiosks" must be an object');
  else for (const [id, k] of Object.entries(K)) {
    if (id.startsWith('_')) continue;
    if (!/^[a-z0-9][a-z0-9_-]*$/i.test(id)) { err(`Kiosk "${id}": id must be letters, digits, _ or -`); continue; }
    if (!isObj(k)) { err(`Kiosk ${id}: must be an object`); continue; }
    const S = show.spaces[k.space];
    if (!S) { err(`Kiosk ${id}: no space "${k.space}"`); continue; }
    const items = [];
    for (const it of Array.isArray(k.items) ? k.items : []) {
      const kind = ['look', 'overlay', 'fx'].find(x => it && it[x] != null), ref = kind && String(it[kind]);
      const sect = { look: 'looks', overlay: 'overlays', fx: 'fx' }[kind];
      if (!kind) { err(`Kiosk ${id}: an item needs look, overlay or fx`); continue; }
      const o = show[sect][ref];
      if (!o) { err(`Kiosk ${id}: no ${kind} "${ref}"`); continue; }
      if (o.space !== k.space) { err(`Kiosk ${id}: ${kind} ${ref} is in ${o.space}, not ${k.space}`); continue; }
      items.push({ kind, id: ref });
    }
    if (!items.length) warn(`Kiosk ${id}: nothing to fire yet`);
    // Layout and branding: "style": { title, subtitle, logo (data: URL, png/jpeg/svg), accent, bg (#rrggbb),
    // tile "S" | "M" | "L", columns (0 = fit), headings (true), labels: { "look:day": "Daytime" } }
    const st = isObj(k.style) ? k.style : {}, style = {};
    const hex = (f, v) => { if (v == null || v === '') return; if (/^#[0-9a-f]{6}$/i.test(v)) style[f] = v; else err(`Kiosk ${id}: ${f} must be a colour like #2fd17c`); };
    for (const f of ['title', 'subtitle']) if (st[f] != null) { if (typeof st[f] === 'string' && st[f].length <= 120) style[f] = st[f]; else err(`Kiosk ${id}: ${f} must be text (120 characters at most)`); }
    if (st.logo != null && st.logo !== '') {
      if (typeof st.logo === 'string' && /^data:image\/(png|jpeg|svg\+xml|webp);base64,[A-Za-z0-9+/=]+$/.test(st.logo) && st.logo.length <= 350_000) style.logo = st.logo;
      else err(`Kiosk ${id}: logo must be a PNG, JPEG, SVG or WebP image, about 250 KB at most`);
    }
    hex('accent', st.accent); hex('bg', st.bg);
    if (st.tile != null) { if (['S', 'M', 'L'].includes(st.tile)) style.tile = st.tile; else err(`Kiosk ${id}: tile must be S, M or L`); }
    if (st.columns != null) { if (Number.isInteger(st.columns) && st.columns >= 0 && st.columns <= 8) style.columns = st.columns; else err(`Kiosk ${id}: columns must be 0 (fit) to 8`); }
    style.headings = st.headings !== false;
    if (isObj(st.labels)) style.labels = Object.fromEntries(Object.entries(st.labels).filter(([key, v]) => /^(look|overlay|fx):/.test(key) && typeof v === 'string' && v.trim()).map(([key, v]) => [key, v.slice(0, 60)]));
    show.kiosks[id] = { id, name: k.name || id, space: k.space, items, release: !!k.release, style };
  }

  // Stream Deck layouts (deck.js): a model, pages of keys, each key one action; checked like any reference.
  show.decks = {};
  const D = raw.decks ?? {};
  if (!isObj(D)) err('"decks" must be an object');
  else for (const [id, d] of Object.entries(D)) {
    if (id.startsWith('_')) continue;
    if (!/^[a-z0-9][a-z0-9_-]*$/i.test(id)) { err(`Deck "${id}": id must be letters, digits, _ or -`); continue; }
    const probs = deckProblems(show, id, d);
    if (probs.length) { probs.forEach(err); continue; }
    show.decks[id] = { id, name: d.name || id, model: d.model, pages: (d.pages || []).map(p => ({ name: p?.name || '', keys: { ...(p?.keys || {}) } })), dials: [...(d.dials || [])] };
  }

  return { show, errors, warnings };
}

// Load from a parsed object: migrate, then compile. Throws on a file that cannot be run, with every error listed.
export function loadShow(raw) {
  const { doc, notes } = migrateShow(raw);
  const r = compileShow(doc);
  r.warnings.unshift(...notes);
  r.doc = doc;
  return r;
}
