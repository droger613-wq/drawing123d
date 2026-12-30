// 互動節點的計算：與 Rust 版（crates/geom/src/interact/export.rs 的測試）比對同一份案例。
// 用法：node test/interact.mjs；算法有意改動時加 --write 重寫案例，再跑 Rust 測試確認。
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { IDENTITY, Linkage, inverse, mul, point } from '../src/interact.js';
import { makeTrack } from '../src/track.js';
import { fromGltf, toGltf } from '../src/drag.js';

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

// 物件：0 底座、1 上臂、2 下臂（接上臂）、3 放大的群組、4 群組裡的滑塊、5 固定在下臂上的把手、6 牆、
// 7 繞牆上的圓走、8 沿牆上的折線走（不轉向）、9 貼著牆上的球面走
const objects = [
  { parent: null, rest: move(0, 0, 0) },
  { parent: null, rest: move(30, 0, 20) },
  { parent: null, rest: chain(move(60, 0, 25), rot(2, 30)) },
  { parent: null, rest: chain(move(-80, 10, 0), rot(1, 20), size(2, 2, 2)) },
  { parent: 3, rest: chain(move(-80, 10, 0), rot(1, 20), size(2, 2, 2), move(5, 6, 7), rot(0, 40), size(1, 3, 1)) },
  { parent: null, rest: move(80, 5, 30) },
  { parent: null, rest: move(0, 200, 0) },
  { parent: null, rest: move(30, 200, 0) },
  { parent: null, rest: chain(move(-25, 200, 10), rot(2, 20)) },
  { parent: null, rest: move(0, 200, 32) },
].map((o, i) => ({ name: `o${i}`, glb: i, ...o }));
function circle(r, n) {
  const at = (i) => [r * Math.cos((2 * Math.PI * i) / n), r * Math.sin((2 * Math.PI * i) / n), 0];
  return Array.from({ length: n + 1 }, (_, i) => at(i % n));
}
function sphere(r, n, m) {
  const at = (i, j) => {
    const [a, b] = [(2 * Math.PI * (i % n)) / n, (Math.PI * j) / m];
    return [r * Math.sin(b) * Math.cos(a), r * Math.sin(b) * Math.sin(a), r * Math.cos(b)];
  };
  const points = [];
  const tris = [];
  for (let j = 0; j <= m; j++) for (let i = 0; i < n; i++) points.push(at(i, j));
  for (let j = 0; j < m; j++) {
    for (let i = 0; i < n; i++) {
      const [a, b] = [j * n + i, j * n + ((i + 1) % n)];
      if (j > 0) tris.push([a, a + n, b]);
      if (j < m - 1) tris.push([b, a + n, b + n]);
    }
  }
  return { points, tris };
}
/// 牆在 (0, 200, 0)，路徑與面都以牆的座標表示。
function onTrack(track, value, dofs) {
  const v = [...value, 0, 0, 0];
  return { track, value: v, dofs, frame: mul(move(0, 200, 0), makeTrack(track).joint(v)) };
}
const nodes = [
  { object: 1, attach: 0, frame: move(0, 0, 20), dofs: [F, F, F, F, F, R(-120, 135)], value: [0, 0, 0, 0, 0, 10] },
  { object: 2, attach: 1, frame: chain(move(60, 0, 25), rot(0, 15)), dofs: [R(-5, 25), F, F, F, O, O], value: [3, 0, 0, 0, -8, 12] },
  { object: 3, attach: null, frame: move(-80, 10, 0), dofs: [O, O, F, F, F, F], value: [0, 0, 0, 0, 0, 0] },
  { object: 4, attach: null, frame: chain(move(-70, 20, 10), rot(1, -50)), dofs: [O, F, R(-10, 40), O, F, F], value: [0, 0, 0, 0, 0, 0] },
  { object: 5, attach: 2, frame: move(80, 5, 30), dofs: [F, F, F, F, F, F], value: [0, 0, 0, 0, 0, 0] },
  { object: 7, attach: 6, ...onTrack({ kind: 'path', points: circle(20, 48), up: [[0, 0, 1]], closed: true, follow: true }, [0, 0, 0], [O, F, F, F, F, F]) },
  { object: 8, attach: 6, ...onTrack({ kind: 'path', points: [[-25, 0, 0], [0, 0, 10], [10, 30, 10], [40, 30, 0]], up: [[0, 0, 1], [0, 0, 1], [0.2, 0, 1], [0, 0, 1]], closed: false, follow: false }, [2, 0, 0], [R(0, 90), F, F, F, F, F]) },
  { object: 9, attach: 6, ...onTrack({ kind: 'surface', ...sphere(30, 16, 8), up: [0, 0, 1], follow: true }, [0, 0, 30], [O, O, O, F, F, F]) },
];
const setup = { version: 1, objects, nodes };
const poseCases = [
  nodes.map((n) => n.value),
  [[0, 0, 0, 0, 0, 90], [25, 0, 0, 0, 30, -70], [12, -7, 0, 0, 0, 0], [4, 0, 9, 200, 0, 0], [0, 0, 0, 0, 0, 0], [40, 0, 0, 0, 0, 0], [55, 0, 0, 0, 0, 0], [20, 15, 18, 0, 0, 0]],
  [[0, 0, 0, 0, 0, -120], [-5, 0, 0, 0, 400, 5], [0, 50, 0, 0, 0, 0], [-30, 0, -10, -45, 0, 0], [0, 0, 0, 0, 0, 0], [-70, 0, 0, 0, 0, 0], [90, 0, 0, 0, 0, 0], [-12, 5, -28, 0, 0, 0]],
];
// 動畫段落控制的物件（局部矩陣）：上臂與放大的群組；接在上面的下臂、把手與滑塊跟著走
const fixedCase = { values: poseCases[1], fixed: [[1, chain(move(10, 5, 40), rot(1, 25))], [3, chain(move(-60, 0, 9), size(2, 1, 1))]] };
// 每次拖動：起始姿態、抓的物件與它上面的局部點、視線方向、放開處離抓取點的距離
const dragCases = [
  [0, 1, [10, 2, 5], [0.3, 0.5, -0.8], [-20, 45, 3]],
  [0, 1, [10, 2, 5], [0.3, 0.5, -0.8], [-200, -100, 0]],
  [1, 2, [8, 0, 1], [-0.4, 0.7, -0.6], [15, 5, 12]],
  [1, 5, [2, 2, 2], [-0.4, 0.7, -0.6], [-6, 3, 4]],
  [0, 3, [1, 1, 1], [0.1, 0.9, -0.4], [33, -21, 4]],
  [2, 4, [3, 2, 1], [0.6, 0.1, -0.7], [12, 18, -9]],
  [0, 7, [2, 1, 5], [0.2, 0.3, -0.9], [-30, 25, 0]],
  [1, 7, [2, 1, 5], [0.2, 0.3, -0.9], [-5, -30, 0]],
  [0, 8, [1, 1, 1], [0.1, 0.4, -0.9], [40, 25, 0]],
  [0, 8, [1, 1, 1], [0.1, 0.4, -0.9], [300, 10, 0]],
  [0, 9, [3, 1, 2], [0.2, 0.3, -0.9], [18, -9, 0]],
  [2, 9, [3, 1, 2], [0.1, -0.2, 0.9], [9, 12, 0]],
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
  linkage.fixed = new Map(fixedCase.fixed);
  const driven = { ...fixedCase, worlds: objects.map((_, i) => linkage.world(i, fixedCase.values, new Map(), 0)) };
  return { setup, driven, draggable: objects.map((_, i) => linkage.draggable(i)), poses, drags };
}

function near(a, b, where) {
  if (typeof b === 'number') assert.ok(Math.abs(a - b) < 1e-9 * (1 + Math.abs(b)), `${where}: ${a} ≠ ${b}`);
  else if (b && typeof b === 'object') for (const k of Object.keys(b)) near(a[k], b[k], `${where}.${k}`);
  else assert.equal(a, b, where);
}

/// 抓住的點離滑鼠射線多遠。
function miss({ values, object, at, ray }, result) {
  const linkage = new Linkage(setup);
  const next = values.map((v, i) => (i === linkage.draggable(object) ? result : v));
  const local = point(inverse(linkage.world(object, values, new Map(), 0)), at);
  const p = point(linkage.world(object, next, new Map(), 0), local).map((v, i) => v - ray.orig[i]);
  const along = p.reduce((s, v, i) => s + v * ray.dir[i], 0);
  return Math.hypot(...p.map((v, i) => v - ray.dir[i] * along));
}

const now = build();
assert.deepEqual(now.draggable, [-1, 0, 1, 2, 3, 1, -1, 5, 6, 7]);
near(now.driven.worlds[1], fixedCase.fixed[0][1], '沒有上一層時局部就是世界');
assert.ok(Math.abs(now.driven.worlds[5][14] - objects[5].rest[14]) > 1, '把手要跟著上臂');
now.poses[0].worlds.forEach((w, i) => near(w, objects[nodes[i].object].rest, `原位 ${i}`));
assert.equal(now.drags[9].result[0], 90, '路徑走到範圍盡頭要停住');
for (const d of now.drags.slice(6)) assert.ok(miss(d, d.result) < miss(d, d.values[d.node]) * 0.8, '沿路徑或面拖動要更接近滑鼠');
assert.equal(now.drags[1].result[5], -120, '超出範圍要停住');
// 換成 glTF 座標：先移動再換座標，要和先換座標再移動落在同一點
const toGltfPoint = ([x, y, z]) => [x / 1000, z / 1000, -y / 1000];
for (const m of [IDENTITY, move(1, 2, 3), chain(move(5, -4, 9), rot(0, 20), rot(1, 50), rot(2, -35), size(1, 2, 3))]) {
  const p = [11, -7, 23];
  near(point(toGltf(m), toGltfPoint(p)), toGltfPoint(point(m, p)), '換座標');
  near(fromGltf(toGltf(m)), m, '換回來');
}
if (process.argv.includes('--write')) fs.writeFileSync(file, JSON.stringify(now) + '\n');
near(now, JSON.parse(fs.readFileSync(file, 'utf8')), 'case');
console.log('互動節點計算：全部通過');

// 被鏡頭錄製推走的物件：加在節點的移動之上，接在上面的跟著走
{
  const linkage = new Linkage({
    objects: [{ parent: null, rest: move(0, 0, 0) }, { parent: null, rest: move(10, 0, 0) }, { parent: null, rest: move(0, 9, 0) }],
    nodes: [
      { id: 'a', object: 0, attach: null, frame: IDENTITY, dofs: [F, F, F, F, F, O], value: [0, 0, 0, 0, 0, 0] },
      { id: 'b', object: 1, attach: 0, frame: move(10, 0, 0), dofs: [F, F, F, F, F, O], value: [0, 0, 0, 0, 0, 0] },
    ],
  });
  linkage.shifts = new Map([[0, [0, 5, 1]], [2, [3, 0, 0]]]);
  const values = [[0, 0, 0, 0, 0, 90], [0, 0, 0, 0, 0, 0]];
  const at = new Map(linkage.poses(values).map((p) => [p.object, p.world.slice(12, 15).map((v) => Math.round(v * 1e9) / 1e9)]));
  assert.deepEqual([at.get(0), at.get(1), at.get(2)], [[0, 5, 1], [0, 15, 1], [3, 9, 0]]);
  assert.deepEqual(linkage.base(0, values).slice(12, 15), [0, 5, 1]);
}
