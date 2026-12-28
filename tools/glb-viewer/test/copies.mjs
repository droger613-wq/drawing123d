// 射出去的起點；數字對應 apps/drawing123d/src/blocks/copies.rs 的測試。
import assert from 'node:assert/strict';
import { muzzle } from '../src/copies.js';
import { called } from '../src/names.js';

const body = [[-10, -10, 0], [10, 10, 100]];
const from = (dir) => muzzle([0, 0, 90], dir, body, [5, 5, 5]).map((v) => Math.round(v * 1e6) / 1e6);
assert.deepEqual(from([1, 0, 0]), [16, 0, 90]);
assert.deepEqual(from([0, 0, -1]), [0, 0, -6]);
assert.deepEqual(from([0, 0.6, 0.8]), [0, 11.85, 105.8]);
const [first, copy] = [['s_1', 'g_1'], ['@1', 's_1', 'g_1']];
assert.ok(called(first, 'g_1') && called(copy, 'g_1') && called(copy, '@1'));
assert.ok(called(first, 'g_1!') && !called(copy, 'g_1!') && !called(first, 's_2!'));
console.log('射出去的起點：通過');
