// The effect graph. It only draws what POST /api/fx/preview sends back: the engine does the arithmetic.
// data: { window (s), step (s), tracks: [{ id, label, samples: [[intensity, hue, sat], …] }] }
(() => {
  const Q = window.QLX;
  const NS = 'http://www.w3.org/2000/svg';
  const W = 720, LEFT = 96, PLOT = W - LEFT - 8, LEVEL = 48, STRIP = 14, GAP = 16, TOP = 6;
  const STRIP_CELLS = 120;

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

  Q.fxGraph = data => {
    const rowH = LEVEL + STRIP + GAP;
    const height = TOP + data.tracks.length * rowH + 14;
    const svg = el('svg', { class: 'fxgraph', viewBox: `0 0 ${W} ${height}`, role: 'img', 'aria-label': `Effect over ${data.window.toFixed(2)} seconds` });
    data.tracks.forEach((track, row) => {
      const y = TOP + row * rowH, n = track.samples.length;
      const x = i => LEFT + (i / Math.max(1, n - 1)) * PLOT;
      const d = track.samples.map((s, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)} ${(y + LEVEL - (Math.max(0, Math.min(100, s[0])) / 100) * LEVEL).toFixed(1)}`).join('');
      svg.append(
        el('text', { x: 0, y: y + 12, class: 'fxlabel' }, String(track.label).slice(0, 14)),
        el('rect', { x: LEFT, y, width: PLOT, height: LEVEL, class: 'fxplot' }),
        el('line', { x1: LEFT, x2: LEFT + PLOT, y1: y + LEVEL / 2, y2: y + LEVEL / 2, class: 'fxgrid' }),
        el('path', { d, class: 'fxline' }));
      const cells = Math.min(STRIP_CELLS, n), w = PLOT / cells;
      for (let c = 0; c < cells; c++) {
        svg.append(el('rect', { x: (LEFT + c * w).toFixed(2), y: y + LEVEL + 2, width: (w + 0.6).toFixed(2), height: STRIP, fill: rgb(track.samples[Math.floor(c * n / cells)]) }));
      }
    });
    const bottom = height - 3;
    svg.append(
      el('text', { x: LEFT, y: bottom, class: 'fxaxis' }, '0 s'),
      el('text', { x: LEFT + PLOT, y: bottom, class: 'fxaxis', 'text-anchor': 'end' }, `${data.window.toFixed(2)} s`),
      el('line', { x1: LEFT, x2: LEFT, y1: TOP, y2: height - 14, class: 'fxmarker' },
        el('animateTransform', { attributeName: 'transform', type: 'translate', from: '0 0', to: `${PLOT} 0`, dur: `${data.window}s`, repeatCount: 'indefinite' })));
    return svg;
  };
})();
