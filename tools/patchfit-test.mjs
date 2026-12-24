// Dev check for public/lib/patchfit.js: node tools/patchfit-test.mjs
import assert from 'node:assert/strict';
import { fitCheck, nextFree, occupancy, lostParams, planReassign, applyPlan, footprintOf, placementsOf } from '../public/lib/patchfit.js';

const mode = (n, params = ['intensity']) => ({ footprint: n, slots: params.map((p, i) => ({ param: p, ch: i + 1 })).concat(Array.from({ length: Math.max(0, n - params.length) }, (_, i) => ({ param: 'fan', ch: params.length + i + 1, fixed: 0 }))) });
const doc = () => ({
  spaces: { s: { universes: { 1: {}, 2: {} } } },
  profiles: { dim: { modes: { a: mode(1) } }, rgb: { modes: { a: mode(3, ['red', 'green', 'blue']), b: mode(8, ['red', 'green', 'blue', 'white']) } } },
  fixtures: {
    1: { profile: 'rgb', mode: 'a', space: 's', universe: 1, address: 1 },
    2: { profile: 'rgb', mode: 'a', space: 's', universe: 1, address: 4 },
    3: { profile: 'dim', mode: 'a', space: 's', universe: 1, address: 12, also: ['2/1'] },
  },
  looks: { day: { set: { 1: { red: 80, intensity: 100 } } }, other: { set: { 2: { intensity: 50 } } } },
});

const d = doc();
assert.equal(footprintOf(d, 'rgb', 'b'), 8);
assert.deepEqual(placementsOf(d.fixtures[3]), [{ universe: 1, address: 12 }, { universe: 2, address: 1 }]);

// 1: rgb a -> b grows 3 -> 8, runs into 2 at 4..6
let r = fitCheck(d, { id: '1', profile: 'rgb', mode: 'b', space: 's', placements: [{ universe: 1, address: 1 }] });
assert.equal(r.ok, false);
assert.equal(r.problems[0].kind, 'overlap');
assert.deepEqual(r.problems[0].with.map(x => [x.id, x.from, x.to]), [['2', 4, 6]]);

// overflow
r = fitCheck(d, { id: '1', profile: 'rgb', mode: 'b', space: 's', placements: [{ universe: 1, address: 508 }] });
assert.equal(r.problems[0].kind, 'overflow');
assert.equal(r.problems[0].end, 515);

// universe not in the space
r = fitCheck(d, { id: '1', profile: 'rgb', mode: 'a', space: 's', placements: [{ universe: 9, address: 1 }] });
assert.equal(r.problems[0].kind, 'nouniverse');

// next free for 8 channels from 1/1, with 1 and 2 lifted: 1/1 is free (1 skipped), 2 sits at 4
const occ = occupancy(d, new Set(['1']));
assert.deepEqual(nextFree(d, occ, 's', 8, { universe: 1, address: 1 }), { universe: 1, address: 13 });
// a full universe 1 falls to universe 2
const full = new Map(); for (let a = 1; a <= 512; a++) full.set(`1/${a}`, 'x');
assert.deepEqual(nextFree(d, full, 's', 8, { universe: 1, address: 1 }), { universe: 2, address: 1 });
for (let a = 1; a <= 512; a++) full.set(`2/${a}`, 'x');
assert.equal(nextFree(d, full, 's', 8, { universe: 1, address: 1 }), null);
// wraps back below the start
const hole = new Map(); for (let a = 1; a <= 512; a++) if (a > 20) hole.set(`1/${a}`, 'x'); for (let a = 1; a <= 512; a++) hole.set(`2/${a}`, 'x');
assert.deepEqual(nextFree(d, hole, 's', 8, { universe: 1, address: 100 }), { universe: 1, address: 1 });

// lost params: rgb -> dim drops red/green/blue; look "day" sets red on 1
const l = lostParams(d, '1', 'dim', 'a');
assert.ok(l.lost.includes('red') && l.lost.includes('blue'));
assert.deepEqual(l.used.looks, ['day']);
assert.equal(l.count, 1);
assert.equal(lostParams(d, '2', 'dim', 'a').count, 0);

// plan: 1 and 2 to rgb b (8 CH). 1 stays at 1..8; 2 (was 4) clashes, 9..16 hits fixture 3 at 12, so it takes 13
let p = planReassign(d, ['1', '2'], { profile: 'rgb', mode: 'b' }, 'next');
assert.equal(p.ok, true);
assert.deepEqual(p.rows.map(x => [x.id, x.status, x.to[0].address]), [['1', 'KEEP', 1], ['2', 'MOVED', 13]]);
assert.equal(p.moved, 1);
// keep policy blocks
p = planReassign(d, ['1', '2'], { profile: 'rgb', mode: 'b' }, 'keep');
assert.equal(p.ok, false);
assert.equal(p.rows[1].status, 'OVERLAP');
// apply writes the new section and leaves unselected alone
p = planReassign(d, ['1', '2'], { profile: 'rgb', mode: 'b' }, 'next');
const out = applyPlan(d, p, { profile: 'rgb', mode: 'b' });
assert.equal(out['3'].address, 12);
assert.equal(out['2'].mode, 'b');
// whole result still has no overlaps
const seen = new Set();
for (const [id, f] of Object.entries(out)) for (const q of placementsOf(f)) for (let a = q.address; a < q.address + footprintOf(d, f.profile, f.mode); a++) { const k = `${q.universe}/${a}`; assert.ok(!seen.has(k), `${id} overlaps at ${k}`); seen.add(k); }
// also placement follows
assert.equal(out['3'].also[0], '2/1');
console.log('patchfit ok');
