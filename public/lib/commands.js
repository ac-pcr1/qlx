// QLX look engine: the one command shape. Triggers, the command line, OSC and (later) the web UI all produce these
// values, and LookEngine.exec runs them. Pure JavaScript, no Node imports.
//
// Playback (may sit in a show file's triggers):
//   { op: 'fire',     space?, look, fade? }               base look up (absolute against home)
//   { op: 'overlay',  space?, overlay, on }               overlay in / out; a hit releases itself
//   { op: 'release',  space | 'all' }                     back to home: base, overlays, manual, programmer
//   { op: 'back',     space | 'all', fade? }              un-take: the base look that was up before the last TAKE or
//                                                         RELEASE (home if none); overlays, manual, programmer stay
//   { op: 'panic',    space | 'all', on? }                safe (work light) on, or off with on: false
//   { op: 'gm',       space | 'all', level, time? }       grand master 0..100, intensity only, under safe
//   { op: 'blackout', space | 'all', on? }
//   { op: 'fx',       space?, fx, on }                     FX start / stop (milestone 3); fx: 'all' with on: false and a
//                                                         space stops every FX there
//   { op: 'fxrate',   space?, fx, rate }                  live rate for a running FX: { hz } | { bpm } | { period }, or
//                                                         null for the show file's rate; the phase carries on
//   { op: 'bus',      space?, recipe, on, level? }        live effects bus: fire / release a recipe; recipe: 'all' +
//                                                         on: false = BUS OFF (release instances). Optional level 0..1.
//   { op: 'fxgm',     space | 'all', level, time? }       effects grand master 0..100 (bus only; not the show)
//   { op: 'buskill',  space?, id }                        kill one bus instance by instance id or recipe id
//   { op: 'onair',    space | 'all', on }                 tally: on air keeps the programmer off stage
// Programming (milestone 2):
//   { op: 'set',   space, layer: 'programmer'|'manual', targets, values?, presets?, time? }
//        values: { <param>: number | { rel: points } | { preset: id } }; intensity also accepts { relPercent: n }.
//        presets: [id, ...] = every parameter the preset holds for each fixture, as a reference (CP 5, PALETTE warm-key)
//   { op: 'clear', space | 'all', layer, targets?, time? }  empty the layer (space 'all': every space), or take those fixtures out of it (with a
//                                                         time they fade to what is underneath, then leave)
//        confirmBig: true runs a set that touches more than CONFIRM_OVER fixtures; without it the engine asks first.
//   { op: 'parked', space | 'all', action: 'restore'|'discard', confirmBig? }   a programmer that came back with the
//        saved state at start waits parked, off stage: RESTORE PROGRAMMER puts it back, DISCARD PROGRAMMER drops it
//   { op: 'reset', confirm? }   RESET STATE: every space back to home (RELEASE ALL, bus off, parked dropped); asks
//        first without confirm. Setup PIN. GM, SAFE, BLACKOUT, ON AIR and talent stay as they are.
//   { op: 'output', action: 'on'|'backup'|'off'|'kill'|'release', how?: 'stop'|'terminate' }   OUTPUT: send mode, KILL, RELEASE. Setup PIN. Run by the server (outputs.json, not the show).
//   { op: 'pairtest', holdMs?, confirm? }   TEST FAILOVER: a real handover to the other copy of a pair and back. Run by
//        the server (src/look/server.js), not the engine; asks first without confirm. Setup PIN.
//   { op: 'record', space, kind, id, mode: 'record'|'update', ... }   see program.js
//   { op: 'record', space, kind: 'safe', mode, replace?, targets? }   the programmer as the space's work lights
//   { op: 'delete', kind, id }   { op: 'copy', kind, id, to }   { op: 'label', kind, id, name }
//   { op: 'fields', kind: 'look'|'overlay'|'fx', id, set: { ... } }
//   { op: 'convert', kind: 'look'|'overlay', id, to: 'overlay'|'look' }   LOOK n AS OVERLAY / OVERLAY n AS LOOK (program.js)
//   { op: 'lookchannel', kind: 'look'|'overlay', id, space, fixture, level }  level 0..100, or null removes the channel
//   The stored editor uses the same op with changes: [{ fixture, level }] for one atomic re-record.
//   { op: 'lookchannels', kind: 'look'|'overlay', id, space, fixtures, level }  one intensity edit to programmed channels
//   { op: 'palvalue', id, fixtures, param | '*', value | null }   a palette's values, fixture by fixture
//   { op: 'copy', kind, id, to, number?, replace? }   { op: 'move', kind, id, number, replace? }   (a new number)
//   { op: 'place', positions: { <fixture>: { x, y } | null } }   where fixtures sit on the STAGE plan (% of the plan),
//        null takes one off the plan; any number of fixtures in one edit (one undo step). Changes no output.
//   { op: 'undo' }   { op: 'redo' }   show edits only, never playback
// Setup (milestone 4, the web UI's config pages; always needs the Setup PIN, never in a trigger):
//   { op: 'config', section, key?, value }   section: spaces | fixtures | profiles | triggers | output.
//        key (a string, or [a, b] one level deeper, e.g. ['gpi', '3']) sets that entry, value null deletes it;
//        no key replaces the whole section. Patch, universes, TSL (spaces.<id>.tsl) and triggers are edited this way.
//   record kind 'fx': the selection becomes its targets; type? ('wave'|'chase'|'random'), param? for a new one
import { parseTarget } from './targets.js';
import { PARAMS, rangeOf } from './params.js';
import { libraryNumberOk, LIBRARY_SECTIONS } from './library-numbers.js';

export const PLAYBACK_OPS = new Set(['fire', 'overlay', 'release', 'back', 'rec', 'fx', 'fxrate', 'bus', 'fxgm', 'buskill', 'panic', 'gm', 'blackout', 'onair', 'talent']);
export const LAYER_OPS = new Set(['set', 'clear', 'parked', 'reset']);
// A set or a restore that touches more fixtures than this asks first (AC, Dec 13). Saved deck keys and RossTalk /
// OSC lines are set up in advance and run without the question.
export const CONFIRM_OVER = 50;
export const EDIT_OPS = new Set(['record', 'delete', 'copy', 'move', 'label', 'fields', 'convert', 'lookchannel', 'lookchannels', 'config', 'home', 'palvalue', 'place', 'undo', 'redo']);
export const MAX_PLACE_FIXTURES = 5000;
export const ALL_OPS = new Set([...PLAYBACK_OPS, ...LAYER_OPS, ...EDIT_OPS]);
export const LAYERS = ['programmer', 'manual'];
export const KINDS = ['look', 'overlay', 'preset', 'group', 'fx'];
// The show-file section each kind lives in.
export const SECTION = { look: 'looks', overlay: 'overlays', preset: 'presets', group: 'groups', fx: 'fx' };
// Kinds that carry fields (timing, priority, ...) and belong to one space.
export const FIELD_KINDS = ['look', 'overlay', 'fx'];
// Palette kinds: which parameters a palette records (AC: intensity, colour and presets; no beam/focus yet).
export const PALETTE_KINDS = ['intensity', 'color', 'all'];
// Show-file sections the Setup pages edit with { op: 'config' }.
// "show" is show-level meta (name, showKind, location, about, homePalette), not a nested section.
export const CONFIG_SECTIONS = ['spaces', 'fixtures', 'profiles', 'triggers', 'output', 'kiosks', 'decks', 'show', 'talent'];

const ID = /^[A-Za-z0-9][A-Za-z0-9_.-]*$/;
const isObj = v => v && typeof v === 'object' && !Array.isArray(v);
const num = v => typeof v === 'number' && Number.isFinite(v);
// What has a number (CP 5, GROUP 60.1, a look's number): what COPY ... TO n and MOVE ... TO n work on. Groups take decimals.
export const NUMBERED = ['preset', 'group', ...FIELD_KINDS];
const numberOk = cmd => LIBRARY_SECTIONS.includes(SECTION[cmd.kind]) ? libraryNumberOk(cmd.number)
  : num(cmd.number) && cmd.number > 0 && (cmd.kind === 'group' || Number.isInteger(cmd.number));
const timeOk = t => (num(t) && t >= 0) || (isObj(t) && (t.up == null || (num(t.up) && t.up >= 0)) && (t.down == null || (num(t.down) && t.down >= 0)));

function checkSpace(show, sp, allowAll = true) {
  if (allowAll && sp === 'all') return null;
  return show.spaces[sp] ? null : `no space "${sp}"`;
}

function checkTargets(targets, required) {
  if (targets == null) return required ? 'targets required' : null;
  if (!Array.isArray(targets)) return 'targets must be a list';
  if (required && !targets.length) return 'nothing selected';
  for (const t of targets) if (!parseTarget(t)) return `bad target "${t}"`;
  return null;
}

// Check a command against a compiled show. Returns an error string or null. Deeper checks (does the selection
// hold anything in that space, is the programmer empty) happen when it runs.
export function checkCommand(show, cmd) {
  if (!isObj(cmd)) return 'command is not an object';
  if (!ALL_OPS.has(cmd.op)) return `unknown op "${cmd.op}"`;
  const sp = cmd.space;
  switch (cmd.op) {
    case 'fire': {
      const L = show.looks[cmd.look];
      if (!L) return `no look "${cmd.look}"`;
      if (sp && sp !== L.space) return `look "${cmd.look}" is in space ${L.space}, not ${sp}`;
      if (cmd.fade != null && !(num(cmd.fade) && cmd.fade >= 0)) return 'fade must be seconds, 0 or more';
      return null;
    }
    case 'overlay': {
      const O = show.overlays[cmd.overlay];
      if (!O) return `no overlay "${cmd.overlay}"`;
      if (sp && sp !== O.space) return `overlay "${cmd.overlay}" is in space ${O.space}, not ${sp}`;
      return null;
    }
    case 'release': case 'panic': case 'blackout': return checkSpace(show, sp);
    case 'fx': {
      // STOP ALL FX uses space: 'all'; RELEASE FX uses the home space.
      if (cmd.fx === 'all') return cmd.on === false ? checkSpace(show, sp, true) : 'only a stop can name all FX';
      const X = show.fx[cmd.fx];
      if (!X) return `no FX "${cmd.fx}"`;
      if (sp && sp !== X.space) return `FX "${cmd.fx}" is in space ${X.space}, not ${sp}`;
      return null;
    }
    case 'rec': {
      if (cmd.rec === 'all') return cmd.on === false ? checkSpace(show, sp, true) : 'only a stop can name all recordings';
      const X = show.recordings?.[cmd.rec];
      if (!X) return `no recording "${cmd.rec}"`;
      if (sp && sp !== X.space) return `recording "${cmd.rec}" is in space ${X.space}, not ${sp}`;
      return null;
    }
    case 'fxrate': {
      const X = show.fx[cmd.fx];
      if (!X) return `no FX "${cmd.fx}"`;
      if (sp && sp !== X.space) return `FX "${cmd.fx}" is in space ${X.space}, not ${sp}`;
      return rateProblem(cmd.rate);
    }
    case 'bus': {
      if (cmd.recipe === 'all') return cmd.on === false ? checkSpace(show, sp, true) : 'only a stop can name all bus recipes';
      const R = show.effectsBus?.recipes?.[cmd.recipe];
      if (!R) return `no bus recipe "${cmd.recipe}"`;
      if (sp && sp !== R.space) return `bus recipe "${cmd.recipe}" is in space ${R.space}, not ${sp}`;
      if (cmd.level != null && !(num(cmd.level) && cmd.level >= 0 && cmd.level <= 1)) return 'bus level must be 0..1';
      return null;
    }
    case 'fxgm':
      return checkSpace(show, sp) || (num(cmd.level) && cmd.level >= 0 && cmd.level <= 100 ? null : 'fxgm level must be 0..100')
        || (cmd.time == null || (num(cmd.time) && cmd.time >= 0) ? null : 'time must be seconds');
    case 'buskill': {
      if (typeof cmd.id !== 'string' || !cmd.id) return 'buskill needs an instance or recipe id';
      return sp == null ? null : checkSpace(show, sp, true);
    }
    case 'back': return checkSpace(show, sp) || (cmd.fade == null || (num(cmd.fade) && cmd.fade >= 0) ? null : 'fade must be seconds, 0 or more');
    case 'onair': return checkSpace(show, sp) || (typeof cmd.on === 'boolean' ? null : 'onair needs on: true or false');
    case 'talent': {
      const e = checkSpace(show, sp, false);
      if (e) return e;
      if (typeof cmd.position !== 'string' || !cmd.position.trim()) return 'talent needs a position';
      if (cmd.person != null && typeof cmd.person !== 'string') return 'talent person must be a name or NONE';
      return null;
    }
    case 'gm':
      return checkSpace(show, sp) || (num(cmd.level) && cmd.level >= 0 && cmd.level <= 100 ? null : 'gm level must be 0..100')
        || (cmd.time == null || (num(cmd.time) && cmd.time >= 0) ? null : 'time must be seconds');
    case 'set': {
      const e = checkSpace(show, sp, false) || (LAYERS.includes(cmd.layer) ? null : 'layer must be programmer or manual') || checkTargets(cmd.targets, true);
      if (e) return e;
      if (cmd.values != null && !isObj(cmd.values)) return 'values must be { param: value }';
      if (cmd.presets != null && !(Array.isArray(cmd.presets))) return 'presets must be a list';
      if (!Object.keys(cmd.values || {}).length && !(cmd.presets || []).length) return 'nothing to set';
      for (const [p, v] of Object.entries(cmd.values || {})) {
        // A profile's own parameter (zoom, gobo, fan…), as the OTHER section sets it, is fine where a fixture has it.
        if (!PARAMS.includes(p) && !Object.values(show.fixtures).some(F => F.space === sp && F.params?.has(p))) return `no parameter "${p}"`;
        if (num(v)) { const [lo, hi] = rangeOf(p); if (v < lo || v > hi) return `${p} ${v} is outside ${lo}..${hi}`; }
        else if (isObj(v) && Object.hasOwn(v, 'relPercent')) {
          if (p !== 'intensity') return 'proportional adjustment is only for intensity';
          const extra = Object.keys(v).filter(k => k !== 'relPercent' && k !== 'scaleOf');
          if (!num(v.relPercent) || extra.length || (v.scaleOf != null && v.scaleOf !== true)) {
            return 'intensity: relPercent must be a finite number; scaleOf may only be true';
          }
        }
        else if (isObj(v) && num(v.rel)) { /* relative */ }
        else if (isObj(v) && typeof v.preset === 'string') { if (!show.presets[v.preset]) return `no preset "${v.preset}"`; }
        else return `${p}: value must be a number, { rel }, { preset }${p === 'intensity' ? ' or { relPercent }' : ''}`;
      }
      for (const id of cmd.presets || []) if (!show.presets[id]) return `no preset "${id}"`;
      if (cmd.time != null && !timeOk(cmd.time)) return 'time must be seconds, or { up, down }';
      return null;
    }
    case 'clear':
      if (cmd.time != null && !cmd.targets?.length) return 'time needs targets (a timed take-out)';
      if (cmd.time != null && !timeOk(cmd.time)) return 'time must be seconds, or { up, down }';
      return checkSpace(show, sp, !cmd.targets?.length) || (LAYERS.includes(cmd.layer) ? null : 'layer must be programmer or manual') || checkTargets(cmd.targets, false);
    case 'parked':
      return checkSpace(show, sp) || (['restore', 'discard'].includes(cmd.action) ? null : 'action must be restore or discard');
    case 'reset': return null;
    case 'record': {
      const e = checkSpace(show, sp, false);
      if (e) return e;
      if (cmd.kind === 'safe') return ['record', 'update'].includes(cmd.mode) ? checkTargets(cmd.targets, false) : 'mode must be record or update';
      if (!KINDS.includes(cmd.kind)) return `can't record a "${cmd.kind}"`;
      if (!['record', 'update'].includes(cmd.mode)) return 'mode must be record or update';
      if (typeof cmd.id !== 'string' || !ID.test(cmd.id)) return `bad ${cmd.kind} id "${cmd.id}"`;
      if (cmd.mode === 'update' && !show[SECTION[cmd.kind]][cmd.id]) return `no ${cmd.kind} "${cmd.id}"`;
      if (cmd.kind === 'preset' && cmd.palette != null && !PALETTE_KINDS.includes(cmd.palette)) return 'palette must be intensity, color or all';
      if (cmd.number != null && !numberOk(cmd)) return 'invalid number: use a positive number (whole for palettes)';
      if (cmd.name != null && !(typeof cmd.name === 'string' && cmd.name.trim())) return 'a label must be text';
      if (cmd.base != null && !show.looks[cmd.base] && !show.overlays[cmd.base]) return `no look or overlay "${cmd.base}"`;
      if (cmd.presets != null && !['preset', 'look'].includes(cmd.presets)) return 'presets must be "preset" or "look"';
      if (cmd.type != null && (cmd.kind !== 'fx' || !['wave', 'chase', 'random'].includes(cmd.type))) return 'type must be wave, chase or random (FX only)';
      if (cmd.param != null && (cmd.kind !== 'fx' || !PARAMS.includes(cmd.param))) return `no parameter "${cmd.param}"`;
      return checkTargets(cmd.targets, cmd.kind === 'group');
    }
    case 'delete': case 'copy': case 'label': case 'fields': {
      if (!KINDS.includes(cmd.kind) || (cmd.op === 'fields' && !FIELD_KINDS.includes(cmd.kind))) return `can't ${cmd.op} a "${cmd.kind}"`;
      if (!show[SECTION[cmd.kind]][cmd.id]) return `no ${cmd.kind} "${cmd.id}"`;
      if (cmd.op === 'copy' && !(typeof cmd.to === 'string' && ID.test(cmd.to))) return `bad ${cmd.kind} id "${cmd.to}"`;
      if (cmd.op === 'copy' && cmd.number != null && !NUMBERED.includes(cmd.kind)) return `a ${cmd.kind} has no number`;
      if (cmd.op === 'copy' && cmd.number != null && !numberOk(cmd)) return 'number must be above 0';
      if (cmd.op === 'label' && !(typeof cmd.name === 'string' && cmd.name.trim())) return 'label needs a name';
      if (cmd.op === 'fields' && !isObj(cmd.set)) return 'fields needs set: { ... }';
      if (cmd.op === 'fields' && cmd.set.archived !== undefined && (cmd.kind !== 'look' || typeof cmd.set.archived !== 'boolean')) return 'archived is a look field: true or false';
      return null;
    }
    case 'convert': {
      if (!['look', 'overlay'].includes(cmd.kind) || !['look', 'overlay'].includes(cmd.to)) return 'convert is look <-> overlay';
      if (!show[SECTION[cmd.kind]][cmd.id]) return `no ${cmd.kind} "${cmd.id}"`;
      return null;
    }
    // The home palette (AC, Dec 6): a measured setpoint per fixture type, with per-fixture tweaks. A user setting,
    // edited from PALETTES, no Setup PIN. { op: 'home', space, profile | fixture, param, value: number | null }.
    case 'home': {
      const S = show.spaces[sp];
      if (!S) return `no space "${sp}"`;
      if ((cmd.profile == null) === (cmd.fixture == null)) return 'home needs a profile or a fixture';
      const fx = cmd.fixture != null ? [show.fixtures[cmd.fixture]].filter(F => F && F.space === sp) : S.fixtures.map(f => show.fixtures[f]).filter(F => F.profile === cmd.profile);
      if (!fx.length) return cmd.fixture != null ? `no fixture "${cmd.fixture}" in ${sp}` : `no ${cmd.profile} fixtures in ${sp}`;
      if (typeof cmd.param !== 'string' || !fx.some(F => F.params.has(cmd.param))) return `no ${cmd.param} parameter there`;
      if (cmd.value !== null) {
        if (!num(cmd.value)) return 'home value must be a number, or null to clear it';
        const [lo, hi] = rangeOf(cmd.param);
        if (cmd.value < lo || cmd.value > hi) return `${cmd.param} ${cmd.value} is outside ${lo}..${hi}`;
      }
      return null;
    }
    case 'lookchannel': case 'lookchannels': {
      if (cmd.kind !== 'look' && cmd.kind !== 'overlay') return 'channel edits need a look or overlay';
      const objects = show[SECTION[cmd.kind]];
      if (!Object.hasOwn(objects, cmd.id) || objects[cmd.id].space !== sp) return `no ${cmd.kind} "${cmd.id}" in ${sp}`;
      if (cmd.op === 'lookchannels') {
        const { fixtures, level } = cmd;
        if (!Array.isArray(fixtures) || !fixtures.length) return 'select at least one programmed channel';
        if (!num(level) || level < 0 || level > 100) return 'intensity must be 0..100';
        const programmed = new Set(objects[cmd.id].entries.map(entry => entry.f));
        if (fixtures.length > programmed.size || new Set(fixtures).size !== fixtures.length) return 'invalid programmed channel list';
        for (const id of fixtures) {
          if (typeof id !== 'string' || !programmed.has(id)) return 'all selected channels must be programmed in this item';
          const fixture = show.fixtures[id];
          if (!fixture || fixture.space !== sp) return `no fixture "${id}" in ${sp}`;
          if (!fixture.params.has('intensity')) return `fixture "${id}" has no intensity`;
        }
        return null;
      }
      const changes = cmd.changes === undefined ? [cmd] : cmd.changes;
      if (!Array.isArray(changes) || !changes.length || changes.length > show.spaces[sp].fixtures.length) return 'invalid channel change count';
      const seen = new Set();
      for (const change of changes) {
        if (!isObj(change) || typeof change.fixture !== 'string') return 'channel edits need a fixture';
        const { fixture, level } = change;
        const F = Object.hasOwn(show.fixtures, fixture) && show.fixtures[fixture];
        if (!F || F.space !== sp) return `no fixture "${fixture}" in ${sp}`;
        if (seen.has(fixture)) return `duplicate fixture "${fixture}"`;
        seen.add(fixture);
        if (level === null) continue;
        if (!F.params.has('intensity')) return `fixture "${fixture}" has no intensity`;
        if (!(num(level) && level >= 0 && level <= 100)) return 'intensity must be 0..100';
      }
      return null;
    }
    // MOVE changes a number without changing the ID that triggers and layouts reference.
    case 'move': {
      if (!NUMBERED.includes(cmd.kind)) return `can't move a "${cmd.kind}": MOVE changes a number`;
      if (!show[SECTION[cmd.kind]][cmd.id]) return `no ${cmd.kind} "${cmd.id}"`;
      return numberOk(cmd) ? null : 'number must be above 0';
    }
    case 'place': {
      if (!isObj(cmd.positions)) return 'place needs positions: { fixture: { x, y } | null }';
      const ids = Object.keys(cmd.positions);
      if (!ids.length || ids.length > MAX_PLACE_FIXTURES) return 'place needs fixtures';
      for (const f of ids) {
        if (!show.fixtures[f]) return `no fixture "${f}"`;
        const p = cmd.positions[f];
        if (p === null) continue;
        if (!isObj(p) || !num(p.x) || !num(p.y) || Object.keys(p).some(k => k !== 'x' && k !== 'y')) return `fixture "${f}": position must be { x, y }`;
        if (p.x < 0 || p.x > 100 || p.y < 0 || p.y > 100) return `fixture "${f}": x and y are 0..100 (% of the plan)`;
      }
      return null;
    }
    // A palette's values edited fixture by fixture. { op: 'palvalue', id, fixtures: [ids], param | '*', value: n | null }.
    case 'palvalue': {
      if (!show.presets[cmd.id]) return `no preset "${cmd.id}"`;
      if (cmd.gel !== undefined && cmd.gel !== null && !(typeof cmd.gel === 'string' && cmd.gel.length <= 40)) return 'gel must be a short label, or null';
      // set: { fixture: { param: value | null } }, several fixtures and parameters in one edit (the colour picker)
      if (cmd.set !== undefined) {
        if (!cmd.set || typeof cmd.set !== 'object' || Array.isArray(cmd.set)) return 'set must be { fixture: { param: value } }';
        const fs = Object.keys(cmd.set);
        if (!fs.length || fs.length > 5000) return 'set needs fixtures';
        for (const f of fs) {
          if (!show.fixtures[f]) return `no fixture "${f}"`;
          for (const [p, v] of Object.entries(cmd.set[f] || {})) {
            if (!PARAMS.includes(p)) return `no parameter "${p}"`;
            if (v === null) continue;
            if (!num(v)) return 'value must be a number, or null to take it out';
            const [lo, hi] = rangeOf(p);
            if (v < lo || v > hi) return `${p} ${v} is outside ${lo}..${hi}`;
          }
        }
        return null;
      }
      if (!Array.isArray(cmd.fixtures) || !cmd.fixtures.length || cmd.fixtures.length > 5000) return 'palvalue needs fixtures: [ids]';
      const bad = cmd.fixtures.find(f => !show.fixtures[f]);
      if (bad != null) return `no fixture "${bad}"`;
      if (cmd.param === '*') return cmd.value === null ? null : "param '*' only takes value null (take the fixtures out)";
      if (!PARAMS.includes(cmd.param)) return `no parameter "${cmd.param}"`;
      if (!cmd.fixtures.some(f => show.fixtures[f].params.has(cmd.param))) return `none of those fixtures has ${cmd.param}`;
      if (cmd.value !== null) {
        if (!num(cmd.value)) return 'value must be a number, or null to take it out';
        const [lo, hi] = rangeOf(cmd.param);
        if (cmd.value < lo || cmd.value > hi) return `${cmd.param} ${cmd.value} is outside ${lo}..${hi}`;
      }
      return null;
    }
    case 'config': {
      if (!CONFIG_SECTIONS.includes(cmd.section)) return `can't configure "${cmd.section}"`;
      const key = cmd.key == null ? [] : Array.isArray(cmd.key) ? cmd.key : [cmd.key];
      if (key.length > 2 || key.some(k => typeof k !== 'string' || !k || k.startsWith('_'))) return 'key must be a name, or [name, name]';
      if (!key.length && !isObj(cmd.value)) return `${cmd.section} must be an object`;
      if (!('value' in cmd)) return 'config needs a value (null deletes)';
      return null;
    }
  }
  return null;
}

// A rate: exactly one of { hz }, { bpm }, { period }, each above 0; null goes back to the show file's rate.
export function rateProblem(rate) {
  if (rate === null) return null;
  if (!isObj(rate)) return 'rate must be { hz }, { bpm } or { period }';
  const ks = Object.keys(rate);
  if (ks.length !== 1 || !['hz', 'bpm', 'period'].includes(ks[0])) return 'rate must be { hz }, { bpm } or { period }';
  return num(rate[ks[0]]) && rate[ks[0]] > 0 ? null : `${ks[0]} must be above 0`;
}

// Does this command change the show file? Only Setup edits (op config) need the Setup PIN.
export const editsShow = cmd => EDIT_OPS.has(cmd?.op);
// Setup (the shared PIN) guards the config pages only (AC, Dec 6): config, triggers, TSL, universes and patch
// (op 'config'). Groups and palettes need no PIN either (AC, Dec 6, 12:04). Recording and editing looks, overlays,
// FX, groups and palettes, playback and typing levels never need it.
// Talent people-library edits are EDIT content (KD-15), not Setup config — no PIN.
// RESET STATE takes everything back to home, so it needs the PIN too (AC, Dec 13). So does TEST FAILOVER.
export const needsSetup = cmd => (cmd?.op === 'config' && cmd.section !== 'talent') || cmd?.op === 'reset' || cmd?.op === 'pairtest' || cmd?.op === 'output';
