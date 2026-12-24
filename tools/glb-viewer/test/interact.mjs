// 互動節點的計算：與 Rust 版（crates/geom/src/interact/export.rs 的測試）比對同一份案例。
// 用法：node test/interact.mjs；算法有意改動時加 --write 重寫案例，再跑 Rust 測試確認。
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { IDENTITY, Linkage, mul, point } from '../src/interact.js';

const file = new URL('./interact-cases.json', import.meta.url);
const F = { kind: 'fixed' };
const O = { kind: 'free' };
const R = (min, max) => ({ kind: 'range', min, max });

function rot(axis, deg) {
  const m = IDENTITY.slice();
  const [i, j] = [(axis + 1) % 3, (axis + 2) % 3];
  const a = (deg * Math.PI) / 180;
  m[i * 5] = m[j * 5] = Math.cos(a);
  m[i * 4 + j] = Math.sin(a);
  m[j * 4 + i] = -Math.sin(a);
  return m;
}
const move = (x, y, z) => [...IDENTITY.slice(0, 12), x, y, z, 1];
const size = (x, y, z) => [x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1];
const chain = (...ms) => ms.reduce(mul);
const unit = (v) => v.map((x) => x / Math.hypot(...v));

// 物件：0 底座、1 上臂、2 下臂（接上臂）、3 放大的群組、4 群組裡的滑塊、5 固定在下臂上的把手、6 牆
const objects = [
  { parent: null, rest: move(0, 0, 0) },
  { parent: null, rest: move(30, 0, 20) },
  { parent: null, rest: chain(move(60, 0, 25), rot(2, 30)) },
  { parent: null, rest: chain(move(-80, 10, 0), rot(1, 20), size(2, 2, 2)) },
  { parent: 3, rest: chain(move(-80, 10, 0), rot(1, 20), size(2, 2, 2), move(5, 6, 7), rot(0, 40), size(1, 3, 1)) },
  { parent: null, rest: move(80, 5, 30) },
  { parent: null, rest: move(0, 200, 0) },
].map((o, i) => ({ name: `o${i}`, glb: i, ...o }));
const nodes = [
  { object: 1, attach: 0, frame: move(0, 0, 20), dofs: [F, F, F, F, F, R(-120, 135)], value: [0, 0, 0, 0, 0, 10] },
  { object: 2, attach: 1, frame: chain(move(60, 0, 25), rot(0, 15)), dofs: [R(-5, 25), F, F, F, O, O], value: [3, 0, 0, 0, -8, 12] },
  { object: 3, attach: null, frame: move(-80, 10, 0), dofs: [O, O, F, F, F, F], value: [0, 0, 0, 0, 0, 0] },
  { object: 4, attach: null, frame: chain(move(-70, 20, 10), rot(1, -50)), dofs: [O, F, R(-10, 40), O, F, F], value: [0, 0, 0, 0, 0, 0] },
  { object: 5, attach: 2, frame: move(80, 5, 30), dofs: [F, F, F, F, F, F], value: [0, 0, 0, 0, 0, 0] },
];
const setup = { version: 1, objects, nodes };
const poseCases = [
  nodes.map((n) => n.value),
  [[0, 0, 0, 0, 0, 90], [25, 0, 0, 0, 30, -70], [12, -7, 0, 0, 0, 0], [4, 0, 9, 200, 0, 0], [0, 0, 0, 0, 0, 0]],
  [[0, 0, 0, 0, 0, -120], [-5, 0, 0, 0, 400, 5], [0, 50, 0, 0, 0, 0], [-30, 0, -10, -45, 0, 0], [0, 0, 0, 0, 0, 0]],
];
// 每次拖動：起始姿態、抓的物件與它上面的局部點、視線方向、放開處離抓取點的距離
const dragCases = [
  [0, 1, [10, 2, 5], [0.3, 0.5, -0.8], [-20, 45, 3]],
  [0, 1, [10, 2, 5], [0.3, 0.5, -0.8], [-200, -100, 0]],
  [1, 2, [8, 0, 1], [-0.4, 0.7, -0.6], [15, 5, 12]],
  [1, 5, [2, 2, 2], [-0.4, 0.7, -0.6], [-6, 3, 4]],
  [0, 3, [1, 1, 1], [0.1, 0.9, -0.4], [33, -21, 4]],
  [2, 4, [3, 2, 1], [0.6, 0.1, -0.7], [12, 18, -9]],
];

function build() {
  const linkage = new Linkage(setup);
  const poses = poseCases.map((values) => ({ values, worlds: linkage.poses(values).map((p) => p.world) }));
  const drags = dragCases.map(([pose, object, local, dir, shift]) => {
    const values = poseCases[pose];
    const at = point(linkage.world(object, values, new Map(), 0), local);
    const d = unit(dir);
    const ray = { orig: at.map((v, i) => v + shift[i] - d[i] * 500), dir: d };
    const node = linkage.draggable(object);
    return { values, object, node, at, ray, result: linkage.drag(linkage.grab(node, values, at), ray, values[node]) };
  });
  return { setup, draggable: objects.map((_, i) => linkage.draggable(i)), poses, drags };
}

function near(a, b, where) {
  if (typeof b === 'number') assert.ok(Math.abs(a - b) < 1e-9 * (1 + Math.abs(b)), `${where}: ${a} ≠ ${b}`);
  else if (b && typeof b === 'object') for (const k of Object.keys(b)) near(a[k], b[k], `${where}.${k}`);
  else assert.equal(a, b, where);
}

const now = build();
assert.deepEqual(now.draggable, [-1, 0, 1, 2, 3, 1, -1]);
now.poses[0].worlds.forEach((w, i) => near(w, objects[nodes[i].object].rest, `原位 ${i}`));
assert.equal(now.drags[1].result[5], -120, '超出範圍要停住');
if (process.argv.includes('--write')) fs.writeFileSync(file, JSON.stringify(now) + '\n');
near(now, JSON.parse(fs.readFileSync(file, 'utf8')), 'case');
console.log('互動節點計算：全部通過');
