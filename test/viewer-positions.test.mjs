// node --test test/viewer-positions.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { planOf, slotOf, mapFrom, place, moveTo, aimAt, limitShift, sameMap, patchOf, angles, TALENT } from '../public/viewer/positions.js';
import { autoTop, rampRGB, holdBack, KEY, STOPS } from '../public/viewer/fc.js';
const near = (a, b, e = 0.01) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < e, `${a} is not ${b}`));
const plan = planOf(0, { min: [0, -71.3], max: [56.3, 0], trim: 14 }), slot = slotOf(3, 10);

test('a position survives the trip through the show file', () => {
  let m = moveTo(null, plan, slot, [12.5, 13, -40.25]);
  m = aimAt(m, plan, slot, [30, 4.5, -20]);
  const p = place(JSON.parse(JSON.stringify(m)), plan, slot);
  near(p.pos, [12.5, 13, -40.25]); near(p.target, [30, 4.5, -20]);
});
test('moving a light keeps its aim point', () => {
  const m = { x: 50, y: 50, aim: 90 }, was = place(m, plan, slot);
  const now = place(moveTo(m, plan, slot, [was.pos[0] + 6, was.pos[1], was.pos[2]]), plan, slot);
  near(now.target, was.target);
});
test('trim alone writes no aim', () => {
  const m = moveTo({ x: 10, y: 20 }, plan, slot, [...place({ x: 10, y: 20 }, plan, slot).pos.slice(0, 1), 12, place({ x: 10, y: 20 }, plan, slot).pos[2]]);
  assert.deepEqual(m, { x: 10, y: 20, trim: 12 });
});
test('aim is written for a QLX that only knows aim, and agrees with target', () => {
  const m = aimAt({ x: 50, y: 50 }, plan, slot, [plan.cx, 5, plan.cz - 10]);
  assert.equal(m.aim, 90);
  assert.equal(aimAt({ x: 50, y: 50 }, plan, slot, [plan.cx, 0, plan.cz]).aim, undefined, 'straight down has no plan angle');
});
test('an old show with aim only opens as before', () => {
  const p = place({ x: 50, y: 50, trim: 12, aim: 0 }, plan, slot);
  near(p.target, [plan.cx + 8, TALENT, plan.cz]);
});
test('placing one light leaves the unplaced ones where they were', () => {
  assert.deepEqual(slotOf(5, 696), slotOf(5, 696));
  assert.notDeepEqual(slotOf(5, 696), slotOf(6, 696));
});
test('a group stops at the plan edge with its spacing kept', () => {
  assert.deepEqual(limitShift([[1, 14, -5], [50, 14, -5]], plan, [20, 0, 0])[0].toFixed(2), '6.30');
});
test('same and patch', () => {
  assert.ok(sameMap(null, undefined)); assert.ok(sameMap({ x: 1, y: 2, aim: 5, target: [1, 2, 3] }, { x: 1, y: 2, target: [1, 2, 3] }));
  assert.ok(!sameMap({ x: 1, y: 2 }, { x: 1, y: 2, trim: 3 }));
  assert.deepEqual(patchOf({ x: 1, y: 2 }, { x: 1, y: 2, trim: 9 }), { x: 1, y: 2, trim: null });
  assert.equal(patchOf(null, { x: 1, y: 2 }), null);
});
test('a pack position becomes a map and back; a light set aside comes in to the edge when edited', () => {
  const p = place(mapFrom([40.94, 14, -31.71], [35.28, 5.2, -26.05], plan), plan, slot);
  near(p.pos, [40.94, 14, -31.71]); near(p.target, [35.28, 5.2, -26.05]);
  const far = slotOf(0, 10, true); assert.ok(far.y > 100); assert.equal(aimAt(null, plan, far, [1, 5, -1]).y, 100);
});
test('pan, tilt, throw', () => {
  const a = angles({ pos: [0, 15, 0], target: [0, 5, -10] });
  assert.equal(Math.round(a.pan), 90); assert.equal(Math.round(a.tilt), 45); assert.equal(a.throw.toFixed(1), '14.1');
});

test('the footcandle scale fits the map, and its top is not white', () => {
  assert.equal(autoTop(new Float32Array(100).fill(90)), 100);
  assert.equal(autoTop([...Array(99).fill(150), 900]), 200, 'one hot spot does not stretch the scale');
  assert.equal(autoTop([]), 50); assert.equal(autoTop([1e6]), 2000);
  assert.ok(Math.min(...rampRGB(5000, 200)) < 200); assert.deepEqual(rampRGB(100, 200), rampRGB(500, 1000)); assert.deepEqual(rampRGB(0), STOPS[0][1]);
});
test('many lights on one spot hold the picture back, and more light is still brighter', () => {
  assert.equal(holdBack(0), 1); assert.equal(holdBack(KEY), 1);
  let was = 0; for (const e of [0.1, 0.35, 1, 3, 10, 40]) { const out = e * holdBack(e); assert.ok(out > was, `${e} gives ${out}`); was = out; }
  assert.ok(was < 1, `40 lights at full on one spot draw as ${was.toFixed(2)} of one`);
});
