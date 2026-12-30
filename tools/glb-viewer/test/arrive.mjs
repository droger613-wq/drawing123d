// 從入口出現：和 geom::interact::arrive、doc 的 Doc::arrive 用同樣的數字。
import assert from 'node:assert/strict';
import { moveSetup, moveTo } from '../src/arrive.js';
import { findPlace } from '../src/places.js';
import { join, split } from '../src/pose.js';
import { IDENTITY, inverse, mul, point } from '../src/vec.js';

const near = (a, b, why) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < 1e-6, `${why}：${a} ≠ ${b}`));
const at = (x, y, z) => [...IDENTITY.slice(0, 12), x, y, z, 1];

// 底面中央到入口，再轉 90 度
const by = moveTo({ at: [100, 0, 5], turn: 90 }, [[0, 0, 0], [20, 10, 30]]);
near(point(by, [10, 5, 0]), [100, 0, 5], '底面中央');
near(point(by, [20, 5, 0]), [100, 10, 5], '轉 90 度');

// 0 是走進來的，1 接在它身上，2 是別人
const frame = (m) => {
  const { p, q } = split(m);
  return [p.x, p.y, p.z, q.x, q.y, q.z, q.w];
};
const worldOf = (start, [x, y, z, a, b, c, d]) => mul(start, join({ x, y, z }, { x: a, y: b, z: c, w: d }, [1, 1, 1]));
const pin = at(7, 0, 3);
const joint = (a, b, starts) => ({ a, b, frame1: frame(mul(inverse(starts[a]), pin)), frame2: frame(b == null ? pin : mul(inverse(starts[b]), pin)) });
const starts = [at(1, 2, 3), at(4, 5, 6), at(50, 0, 0)];
const setup = {
  objects: [{ glb: 3, parent: null }, { glb: null, parent: 0 }, { glb: 5, parent: null }].map((o, i) => ({ ...o, rest: starts[i] })),
  nodes: [
    { object: 1, attach: null, frame: at(4, 5, 6) },
    { object: 2, attach: 0, frame: at(50, 0, 0) },
    // 路徑在走進來的物件身上，跟著搬；路徑在世界裡的不搬
    { object: 2, attach: 0, track: {}, frame: at(1, 2, 3) },
    { object: 0, attach: null, track: {}, frame: IDENTITY },
  ],
  physics: {
    bodies: starts.map((start, object) => ({ object, start })),
    joints: [joint(0, 1, starts), joint(0, null, starts), joint(1, 2, starts), joint(2, 0, starts)],
  },
};
const before = JSON.stringify(setup);
const out = moveSetup(setup, by, new Set([3]));
assert.equal(JSON.stringify(setup), before, '原來的設定不變，下次還要用');
[0, 1].forEach((i) => near(out.objects[i].rest, mul(by, starts[i]), '物件與接在它下面的'));
near(out.objects[2].rest, starts[2], '別人不動');
near(out.nodes[0].frame, mul(by, at(4, 5, 6)), '節點');
near(out.nodes[1].frame, at(50, 0, 0), '別人的節點');
near(out.nodes[2].frame, mul(by, at(1, 2, 3)), '帶著走的路徑');
near(out.nodes[3].frame, IDENTITY, '世界裡的路徑');
// 接頭兩邊仍在同一點，位置跟著第一個物件
out.physics.joints.forEach((j, i) => {
  const [a, b] = [j.a, j.b].map((k) => (k == null ? IDENTITY : out.physics.bodies[k].start));
  const want = j.a === 2 ? pin : mul(by, pin);
  near(worldOf(a, j.frame1), want, `接頭 ${i} 第一邊`);
  near(worldOf(b, j.frame2), want, `接頭 ${i} 第二邊`);
});

const scenes = [{ id: 'main' }, { id: 'a/b', entries: [{ id: 'en' }] }];
assert.deepEqual(findPlace(scenes, 'main'), { index: 0, entry: null });
assert.deepEqual(findPlace(scenes, 'a/b/en'), { index: 1, entry: { id: 'en' } });
assert.equal(findPlace(scenes, 'a/b/gone'), null);
console.log('從入口出現：通過');
