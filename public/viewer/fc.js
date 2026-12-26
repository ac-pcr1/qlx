// Footcandles on the set from the live levels, for the VIEWER's FC pins and MAP. Direct light only: each lit
// fixture's candela toward the point, divided by the throw squared, times the cosine on the surface. No bounce, no
// shadows, no set or scenery in the way, so a meter on the floor reads higher than this (bounce) or lower (shadow).
// Scene units are feet, so candela / ft^2 is footcandles.
//
// Candela by type, matched on the rig or profile type name. "cd" is on-axis candela at full; the spread is either
// "cos" (cos(theta)^m, soft sources; m = 1 is Lambertian) or "beam" (generalised Gaussian through the beam angle at
// 50% and the field angle at 10%). Values marked in `guessed` are not from the maker's data. They get replaced when
// the meter readings come in (see CAL in the viewer: one factor over all of it until then).
export const TYPES = [
  { key: 'cineo-quantum', match: /cineo_?quantum/, name: 'Cineo Quantum Studio', cd: 14600, spread: 'cos', m: 1,
    note: '146 fc at 10 ft, 5600 K, 150 deg Lambertian (lower of the two published tables)',
    src: 'https://cdn.shopify.com/s/files/1/0263/4583/2508/files/Cineo_Quantum_Studio_Datasheet_FrameLight.pdf', guessed: ['which table is with diffuser'] },
  { key: 'bbs-area48-soft', match: /area_?48/, name: 'BB&S Area 48 Soft', cd: 3600, spread: 'cos', m: 1,
    note: '36 fc at 10 ft, 5600 K panel, 160 deg', src: 'https://cdn.shopify.com/s/files/1/0225/5987/files/BB_S_Lighting_Area_48_Soft_Data_sheet_11-2020.pdf', guessed: ['spread shape'] },
  { key: 'bbs-force-v', match: /force_?v/, name: 'BB&S Force V+', cd: 23300, spread: 'beam', beam: 30, field: 36,
    note: '36 deg standard lens: 2589 lx at 3 m, 5600 K', src: 'https://www.castinfo.de/downloaditem/f/o/forcev-datasheet-engulsmall.pdf', guessed: ['lens', 'beam angle'] },
  { key: 'strand-pl1', match: /(^|_)pl_?1(_|$)/, name: 'Strand PL1', cd: 5000, spread: 'beam', beam: 20, field: 40,
    note: '> 2000 lm published; no candela data found', src: 'https://pdf.archiexpo.com/pdf/strand-lighting/pl1-led-luminaire/60947-248062.html', guessed: ['cd', 'beam', 'field'] },
  { key: 'etc-colorsource-spot', match: /colorsrc_?spot|colorsource_?spot/, name: 'ETC ColorSource Spot', cd: 52210, spread: 'beam', beam: 25.1, field: 26.6,
    note: '26 deg EDLT, max output', src: 'https://www.fullcompass.com/common/files/36225-ColorSourceSpotPhotometricData.pdf', guessed: ['lens'] },
  { key: 'etc-s4-led-s3-daylight', match: /source_?4_?led_?series_?3|s4_?led_?s3/, name: 'ETC Source Four LED Series 3 Daylight HDR', cd: 82357, spread: 'beam', beam: 16, field: 26,
    note: 'Series 3 Lustr 26 deg figure used', src: 'https://goknight.com/content/documentation/S4LEDS3LS%20Spec%20Sheet.pdf', guessed: ['lens', 'engine', 'beam'] },
  { key: 'etc-s4-led-lustr', match: /s4_?led|source_?4_?led/, name: 'ETC Source Four LED Lustr+', cd: 62000, spread: 'beam', beam: 16, field: 26,
    note: 'Series 3 Lustr 26 deg x 0.75 for Series 2', src: 'https://goknight.com/content/documentation/S4LEDS3LS%20Spec%20Sheet.pdf', guessed: ['cd', 'lens', 'beam'] },
  { key: 'cineo-mavx', match: /mavx|maverick/, name: 'Cineo MavX', cd: 2550, spread: 'cos', m: 1,
    note: '8000 lm, 150 deg; Lambertian: lm / pi', src: 'https://www.provideocoalition.com/cineo-lighting-debuts-mavx-nab-2017/', guessed: ['spread shape'] },
  { key: 'bicolor-1x1', match: /1x1_?bi/, name: '1x1 bicolour panel', cd: 2500, spread: 'cos', m: 3, note: 'no data', src: null, guessed: ['all'] },
  { key: 'ayrton-mirocube', match: /miro_?cube/, name: 'Ayrton MiroCube 4C', cd: 4000, spread: 'beam', beam: 15, field: 30, note: 'no data', src: null, guessed: ['all'] },
  { key: 'dimmer', match: /^(eos_)?dimmer$/, name: 'Dimmer (1 kW fresnel assumed)', cd: 18000, spread: 'beam', beam: 46, field: 58, law: 'square',
    note: 'Mole 407 1K at flood used', src: 'https://www.mole.com/_files/ugd/446933_56fd6673ccd042e98a4ff18fe624589b.pdf', guessed: ['fixture', 'all'] },
];
export const DEFAULT_TYPE = { key: 'unknown', name: 'Unknown type', cd: 5000, spread: 'beam', beam: 30, field: 50, note: 'no data', src: null, guessed: ['all'] };

const norm = s => String(s || '').toLowerCase().replace(/^eos\./, '').replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, '');
export function typeFor(name) { const n = norm(name); return TYPES.find(t => t.match.test(n)) || DEFAULT_TYPE; }

const RAD = Math.PI / 180;
// Pre-work one spread so the inner loop is a couple of Math calls.
function shape(t) {
  if (t.spread === 'cos') return { cos: true, m: t.m ?? 1 };
  const b = t.beam * RAD / 2, f = Math.max(t.field, t.beam * 1.05) * RAD / 2;
  const p = Math.log(Math.log(10) / Math.log(2)) / Math.log(f / b), a = Math.log(2) / Math.pow(b, p);
  return { cos: false, a, p };
}
// Candela factor (0-1) at angle theta off the axis, given cos(theta).
function falloff(s, c) {
  if (c <= 0) return 0;
  if (s.cos) return s.m === 1 ? c : Math.pow(c, s.m);
  const th = Math.acos(Math.min(1, c));
  return Math.exp(-s.a * Math.pow(th, s.p));
}
// Output of a saturated colour relative to white: the colour's luminance with its brightest channel at 1. Rough.
function colourFactor(hex) {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex || ''); if (!m) return 1;
  const v = parseInt(m[1], 16), r = (v >> 16 & 255) / 255, g = (v >> 8 & 255) / 255, b = (v & 255) / 255, mx = Math.max(r, g, b);
  return mx > 0 ? Math.max(0.05, (0.2126 * r + 0.7152 * g + 0.0722 * b) / mx) : 0;
}

// The lit fixtures as plain numbers for the loops. fx: [{ id, pos, target (THREE.Vector3), type, level 0-100, colour }].
// opts.curve 'linear' | 'square' (LED dimming; dimmers are always square), opts.cal (overall factor).
export function prepare(fx, opts = {}) {
  const out = [], cal = opts.cal > 0 ? opts.cal : 1;
  for (const f of fx) {
    if (!(f.level > 0)) continue;
    const t = f.ptype || typeFor(f.type), l = f.level / 100;
    const law = t.law || opts.curve || 'linear';
    const k = t.cd * (law === 'square' ? l * l : l) * colourFactor(f.colour) * cal;
    if (!(k > 0)) continue;
    const ax = f.target.x - f.pos.x, ay = f.target.y - f.pos.y, az = f.target.z - f.pos.z, al = Math.hypot(ax, ay, az) || 1;
    out.push({ id: f.id, x: f.pos.x, y: f.pos.y, z: f.pos.z, ax: ax / al, ay: ay / al, az: az / al, k, s: shape(t) });
  }
  return out;
}

// Footcandles at point (px, py, pz) on a surface with unit normal (nx, ny, nz). each(id, fc) sees every contribution.
export function fcAt(lit, px, py, pz, nx, ny, nz, each) {
  let e = 0;
  for (const L of lit) {
    const dx = px - L.x, dy = py - L.y, dz = pz - L.z, d2 = dx * dx + dy * dy + dz * dz;
    if (d2 < 0.25) continue;
    const d = Math.sqrt(d2), ux = dx / d, uy = dy / d, uz = dz / d;
    const inc = -(ux * nx + uy * ny + uz * nz);           // light arriving on the lit side of the surface
    if (inc <= 0) continue;
    const v = L.k * falloff(L.s, ux * L.ax + uy * L.ay + uz * L.az) / d2 * inc;
    if (v > 0) { e += v; if (each) each(L.id, v); }
  }
  return e;
}

// Colour scale for the map and the legend: a share of the top of the scale -> [r, g, b] 0-255. The top is a colour of
// its own and not white, so a hot spot still reads as one.
export const STOPS = [[0, [10, 14, 40]], [0.05, [40, 60, 200]], [0.125, [0, 170, 220]], [0.25, [40, 200, 90]], [0.375, [230, 220, 40]], [0.5, [255, 150, 30]], [0.75, [240, 50, 40]], [1, [255, 70, 210]]];
export const TOPS = [50, 100, 200, 500, 1000, 2000];
export function rampRGB(fc, top = 200) {
  const v = fc / top;
  if (!(v > 0)) return STOPS[0][1];
  for (let i = 1; i < STOPS.length; i++) {
    const [b, cb] = STOPS[i]; if (v > b) continue;
    const [a, ca] = STOPS[i - 1], t = (v - a) / (b - a);
    return [0, 1, 2].map(j => Math.round(ca[j] + (cb[j] - ca[j]) * t));
  }
  return STOPS[STOPS.length - 1][1];
}
// AUTO: the first scale that holds all but the hottest 2% of the map.
export function autoTop(values) {
  const v = Float32Array.from(values).sort(), hot = v.length ? v[Math.floor((v.length - 1) * 0.98)] : 0;
  return TOPS.find(t => t >= hot) || TOPS[TOPS.length - 1];
}

// Light for the picture, not a reading: many lights on one spot add up past what a screen can show and the set goes
// white. e is the light on a spot in units of one fixture at full. Up to KEY it is drawn as it is; past it, it still
// grows, but slowly, so a brighter look stays brighter and the set keeps its shape.
export const KEY = 0.35;
export const holdBack = e => (e > KEY ? Math.pow(KEY / e, 0.8) : 1);
