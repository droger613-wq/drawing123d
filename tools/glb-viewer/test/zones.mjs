// 觸發區；數字對應 crates/play/src/zones.rs 與 crates/geom/src/interact/places.rs 的測試。
import assert from 'node:assert/strict';
import { ZoneWatch, touches } from '../src/zones.js';

const box = ([x, y, z]) => [0, 1, 2, 3, 4, 5, 6, 7].map((i) => [x + (i & 1 ? 5 : -5), y + (i & 2 ? 5 : -5), z + (i & 4 ? 5 : -5)]);
const hit = (turn, at) => touches({ at: [100, 0, 0], size: [40, 10, 20], turn }, box(at));
assert.ok(hit(0, [76, 0, 5]) && !hit(0, [74, 0, 5]));
assert.ok(!hit(0, [100, 20, 5]) && hit(90, [100, 20, 5]), '轉過之後跟著轉');
assert.ok(!hit(0, [100, 0, 26]) && hit(0, [100, 0, 24]));
assert.ok(!hit(0, [100, 0, -5]), '只貼著不算');

const watch = new ZoneWatch([{ object: 'g', zone: { id: 'z', at: [100, 0, 0], size: [40, 40, 40] } }]);
const me = (x) => ({ names: ['me', 'g'], uid: '', corners: box([x, 0, 5]) });
const copy = { names: ['@1', 'me', 'g'], uid: '@1', corners: box([100, 0, 5]) };
const told = (objects, inside) => [{ type: 'zone', objects, zone: 'z', inside }];
assert.deepEqual(watch.look([me(100)]), [], '一開始就在裡面');
assert.deepEqual(watch.look([me(0)]), told(['g'], false));
assert.deepEqual(watch.look([me(76)]), told(['g'], true));
assert.deepEqual(watch.look([me(80)]), []);
assert.deepEqual(watch.look([]), [], '藏起來不算離開');
assert.deepEqual(watch.look([me(0)]), []);
assert.deepEqual(watch.look([me(0), copy]), told(['@1', 'g'], true));
assert.deepEqual(watch.look([me(0)]), [], '拿掉不算離開');
console.log('觸發區：通過');
