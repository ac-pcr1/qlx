// The effect graph. It only draws what POST /api/fx/preview sends back: the engine does the arithmetic.
// data: { window (s), cycles, tracks: [{ id, label, samples: [[intensity, hue, sat], …], lanes: [{ param, lo, hi,
//         round, stops: [{ at, name, colour: [hue, sat] }], hits: [[sample, name]], values: [n | null, …] }] }] }
// A track is one fixture. A lane is one thing the effect drives on it, with its waveform: INTENSITY, HUE, SAT, CCT, or
// COLOUR, which climbs through the effect's own colours. Colour lanes are filled with the colour at that moment.
(() => {
  const Q = window.QLX;
  const NS = 'http://www.w3.org/2000/svg';
  const W = 720, LEFT = 96, PLOT = W - LEFT - 8, FULL = 48, FOOT = 8, STRIP = 12, GAP = 14, TOP = 6, AXIS = 14;
  const STRIP_CELLS = 120;
  // A lane's height: less when a fixture has two, and colour, which has more to say, keeps the larger share.
  const heightOf = (L, all) => (all.length < 2 ? FULL : isColour(L) ? 40 : 26);
  const NAMES = { intensity: 'INTENSITY', colour: 'COLOUR', hue: 'HUE', sat: 'SAT', cct: 'CCT' };

  const el = (tag, attrs = {}, ...kids) => {
    const n = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
    n.append(...kids);
    return n;
  };
  // Hue and saturation at a level, as the light would look.
  const rgb = ([i, hue, sat]) => {
    const v = Math.max(0, Math.min(1, i / 100)), s = Math.max(0, Math.min(1, sat / 100));
    const ch = n => { const k = (n + hue / 60) % 6; return Math.round(255 * v * (1 - s * Math.max(0, Math.min(k, 4 - k, 1)))); };
    return `rgb(${ch(5)},${ch(3)},${ch(1)})`;
  };
  const isColour = L => L.param !== 'intensity';
  // The colour a track's fixture shows at a sample: at full where the effect leaves the level alone.
  Q.fxColourAt = (track, i) => rgb(track.lanes.some(L => !isColour(L)) ? track.samples[i] : [100, track.samples[i][1], track.samples[i][2]]);

  function drawLane(svg, L, samples, y, height, x) {
    const share = v => Math.max(0, Math.min(1, (v - L.lo) / ((L.hi - L.lo) || 1)));
    const at = v => y + height * (1 - share(v));
    const n = L.values.length, colour = isColour(L);
    svg.append(el('rect', { x: LEFT, y, width: PLOT, height: height + (colour ? FOOT : 0), class: 'fxplot' }));
    // What the heights mean: the effect's colours by number, or the ends of the range.
    const stops = L.stops.length ? L.stops : [{ at: L.hi, name: String(Math.round(L.hi)) }, { at: L.lo, name: String(Math.round(L.lo)) }];
    const every = Math.max(1, Math.ceil(stops.length * 9 / (height + 9)));
    stops.forEach((s, i) => {
      if (i % every) return;
      const sy = at(s.at);
      if (sy > y + 1 && sy < y + height - 1) svg.append(el('line', { x1: LEFT, x2: LEFT + PLOT, y1: sy, y2: sy, class: 'fxgrid' }));
      const ty = Math.max(y + 8, Math.min(y + height, sy + 3));
      svg.append(el('text', { x: LEFT - 14, y: ty, class: 'fxstop', 'text-anchor': 'end' }, s.name));
      if (s.colour) svg.append(el('rect', { x: LEFT - 11, y: ty - 8, width: 8, height: 8, class: 'fxchip', fill: rgb([100, ...s.colour]) }));
    });
    if (!L.stops.length && height >= FULL) svg.append(el('line', { x1: LEFT, x2: LEFT + PLOT, y1: y + height / 2, y2: y + height / 2, class: 'fxgrid' }));
    if (L.param === 'hue') for (let i = 0; i < 24; i++) svg.append(el('rect', { x: LEFT - 11, y: y + height * (1 - (i + 1) / 24), width: 8, height: height / 24 + 0.4, fill: rgb([100, (i + 0.5) * 15, 100]) }));
    // A jump from the top to the bottom of a circle is no jump: the line breaks there.
    const breaks = i => L.values[i] == null || L.values[i - 1] == null || (L.round && Math.abs(L.values[i] - L.values[i - 1]) > (L.hi - L.lo) / 2);
    if (colour) {
      const base = y + height + FOOT, fill = el('g', { class: 'fxfill' });
      svg.append(fill);
      for (let i = 0; i < n; i++) {
        const a = L.values[i] == null ? y + height : at(L.values[i]);
        const b = i + 1 < n && !breaks(i + 1) ? at(L.values[i + 1]) : a;
        const x0 = x(i), x1 = Math.min(LEFT + PLOT, x(i + 1) + 0.4);
        fill.append(el('path', { d: `M${x0.toFixed(1)} ${base}L${x0.toFixed(1)} ${a.toFixed(1)}L${x1.toFixed(1)} ${b.toFixed(1)}L${x1.toFixed(1)} ${base}Z`, fill: rgb([100, samples[i][1], samples[i][2]]) }));
      }
    }
    let d = '';
    for (let i = 0; i < n; i++) if (L.values[i] != null) d += `${!d || breaks(i) ? 'M' : 'L'}${x(i).toFixed(1)} ${at(L.values[i]).toFixed(1)}`;
    if (colour) svg.append(el('path', { d, class: 'fxhalo' }));
    svg.append(el('path', { d, class: colour ? 'fxline colour' : 'fxline', 'data-param': L.param }));
    for (const [i, name] of L.hits) svg.append(el('text', { x: x(i), y: y + 12, class: 'fxhit', 'text-anchor': 'middle' }, name));
    const dot = el('circle', { r: 4, class: colour ? 'fxdot colour' : 'fxdot' });
    return { dot, show: i => {
      const v = L.values[i];
      dot.setAttribute('visibility', v == null ? 'hidden' : 'visible');
      if (v == null) return;
      dot.setAttribute('cx', x(i).toFixed(1)); dot.setAttribute('cy', at(v).toFixed(1));
      if (colour) dot.setAttribute('fill', rgb([100, samples[i][1], samples[i][2]]));
    } };
  }

  // The drawing, with mark(share) to stand the marker at a share (0..1) of the window.
  Q.fxGraph = data => {
    const heights = data.tracks.map(t => t.lanes.reduce((sum, L) => sum + heightOf(L, t.lanes) + (isColour(L) ? FOOT : 0) + 4, 0)
      + (t.lanes.some(L => !isColour(L)) ? STRIP : 0) + GAP);
    const height = TOP + heights.reduce((a, b) => a + b, 0) + AXIS;
    const svg = el('svg', { class: 'fxgraph', viewBox: `0 0 ${W} ${height}`, role: 'img', 'aria-label': `Effect over ${data.window.toFixed(2)} seconds: ${[...new Set(data.tracks.flatMap(t => t.lanes.map(L => NAMES[L.param] || L.param)))].join(', ')}` });
    const dots = [], count = data.tracks[0]?.samples.length || 1;
    let top = TOP;
    data.tracks.forEach((track, row) => {
      const n = track.samples.length, g = el('g', { class: 'fxtrack', 'data-fixture': track.id });
      const x = i => LEFT + (i / Math.max(1, n - 1)) * PLOT;
      let y = top;
      g.append(el('text', { x: 0, y: y + 9, class: 'fxlabel' }, String(track.label).slice(0, 10)));
      track.lanes.forEach((L, i) => {
        const h = heightOf(L, track.lanes);
        g.append(el('text', { x: 0, y: y + (i ? 9 : 21), class: 'fxparam' }, NAMES[L.param] || String(L.param).toUpperCase()));
        dots.push(drawLane(g, L, track.samples, y, h, x));
        y += h + (isColour(L) ? FOOT : 0) + 4;
      });
      // Colour and level together, as the light would look.
      if (track.lanes.some(L => !isColour(L))) {
        const cells = Math.min(STRIP_CELLS, n), w = PLOT / cells;
        for (let c = 0; c < cells; c++) g.append(el('rect', { x: (LEFT + c * w).toFixed(2), y: y - 2, width: (w + 0.6).toFixed(2), height: STRIP, fill: rgb(track.samples[Math.floor(c * n / cells)]) }));
      }
      svg.append(g);
      top += heights[row];
    });
    const marker = el('line', { x1: LEFT, x2: LEFT, y1: TOP, y2: height - AXIS, class: 'fxmarker' });
    svg.append(
      el('text', { x: LEFT, y: height - 3, class: 'fxaxis' }, '0 s'),
      el('text', { x: LEFT + PLOT, y: height - 3, class: 'fxaxis', 'text-anchor': 'end' }, `${data.window.toFixed(2)} s`),
      marker, ...dots.map(d => d.dot));
    let last = -1;
    svg.mark = share => {
      const i = Math.max(0, Math.min(count - 1, Math.floor(share * count)));
      marker.setAttribute('transform', `translate(${(Math.max(0, Math.min(1, share)) * PLOT).toFixed(1)} 0)`);
      if (i !== last) { last = i; for (const d of dots) d.show(i); }
    };
    svg.mark(0);
    return svg;
  };

  // Every channel over the same time, a row each, in the order the spread runs. data.map: { cells, each, rgb (base64) }.
  // on: open(id) when a row is tapped, name(id) for the readout, group(id) for the labels beside the rows.
  // mark(share) stands the marker; colourAt(id, share) is what a channel shows then.
  Q.fxMap = (data, on) => {
    const { cells, each } = data.map, line = data.line, bytes = Uint8Array.from(atob(data.map.rgb), c => c.charCodeAt(0));
    const rows = bytes.length / 3 / cells, rowOf = new Map(line.map((id, i) => [id, Math.floor(i / each)]));
    const h = Q.h, tall = Math.min(420, Math.max(120, rows * (rows > 60 ? 3 : 6)));
    const canvas = h('canvas', { width: cells, height: rows });
    const ctx = canvas.getContext?.('2d');
    if (ctx) {
      const image = ctx.createImageData(cells, rows);
      for (let i = 0, j = 0; i < bytes.length; i += 3, j += 4) { image.data[j] = bytes[i]; image.data[j + 1] = bytes[i + 1]; image.data[j + 2] = bytes[i + 2]; image.data[j + 3] = 255; }
      ctx.putImageData(image, 0, 0);
    }
    // One label for each run of rows of a group, where there is room for it.
    const labels = [];
    let from = 0, clear = -Infinity;
    for (let r = 1; r <= rows; r++) {
      const name = on.group(line[from * each]);
      if (r < rows && on.group(line[r * each]) === name) continue;
      const top = Math.max(from / rows * tall, clear + 11);
      if (r / rows * tall - top >= 8) { labels.push(h('span', { style: { top: `${top.toFixed(1)}px` }, title: name }, name)); clear = top; }
      from = r;
    }
    const mark = h('div', { class: 'fxmapmark' }), openRow = h('div', { class: 'fxmapopen' });
    const place = id => { const r = rowOf.get(id); openRow.hidden = r == null; if (r != null) Object.assign(openRow.style, { top: `${r / rows * 100}%`, height: `${100 / rows}%` }); };
    const plot = h('div', { class: 'fxmapplot', style: { height: `${tall}px` }, onclick: e => {
      const b = plot.getBoundingClientRect(), r = Math.max(0, Math.min(rows - 1, Math.floor((e.clientY - b.top) / b.height * rows)));
      on.open(line[Math.min(line.length - 1, r * each)]);
    } }, canvas, openRow, mark);
    const root = h('div', { class: 'fxmap', 'data-rows': rows, role: 'img', 'aria-label': `${line.length} channels over ${data.window.toFixed(2)} seconds, ${on.name(line[0])} first, ${on.name(line.at(-1))} last` },
      h('div', { class: 'fxmaplabels' }, labels), plot, h('span'));
    place(data.tracks[0]?.id);
    root.mark = share => { mark.style.left = `${(Math.max(0, Math.min(1, share)) * 100).toFixed(2)}%`; };
    root.colourAt = (id, share) => {
      const r = rowOf.get(id);
      if (r == null) return null;
      const i = (r * cells + Math.max(0, Math.min(cells - 1, Math.floor(share * cells)))) * 3;
      return `rgb(${bytes[i]},${bytes[i + 1]},${bytes[i + 2]})`;
    };
    return root;
  };
})();
