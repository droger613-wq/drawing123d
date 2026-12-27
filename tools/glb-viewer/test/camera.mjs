// 鏡頭：視角換算和 Rust 的 `geom::interact::camera` 相同，鎖定時控制真的關掉。
import assert from 'node:assert/strict';
import { PerspectiveCamera, Vector3 } from 'three';
import { CameraView, blend, helpText, shownFov } from '../src/camera.js';

const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-5, `${a} ≠ ${b}`);
near(shownFov(35, 1.8), 35);
near(shownFov(35, 0.5), 64.470863);

const make = (setup) => {
  const controls = { target: new Vector3(), update() {} };
  const camera = new PerspectiveCamera(40, 1);
  return { controls, camera, view: new CameraView(setup, camera, controls) };
};
const start = { pos: [0, 1, 2], target: [0, 0.5, 0], fov: 35 };
const locked = make({ start, lockTurn: true, lockZoom: true });
assert.deepEqual([locked.controls.enableRotate, locked.controls.enableZoom, locked.controls.enablePan], [false, false, false]);
assert.ok(locked.view.fixed && locked.view.open());
assert.deepEqual(locked.camera.position.toArray(), start.pos);
assert.deepEqual(locked.controls.target.toArray(), start.target);
locked.view.resize(0.5);
near(locked.camera.fov, 64.470863);

const free = make(null);
assert.ok(free.controls.enableRotate && free.controls.enablePan && !free.view.open());
free.view.resize(0.5);
assert.equal(free.camera.fov, 40, '沒有鏡頭時照舊');

const L = { sep: '; ', turn: 'drag to orbit', zoom: 'pinch to zoom' };
assert.equal(helpText(L, free.view, null, false), 'Drag to orbit; pinch to zoom');
assert.equal(helpText(L, locked.view, 'Tap', undefined), 'Tap');
assert.equal(helpText(L, locked.view, null, false), '');
// 繞著轉：和 crates/geom 的測試相同的數字（模型 Z 朝上換成 Y 朝上）
const from = { pos: [10, 0, 0], target: [0, 0, 0], fov: 30 };
const to = { pos: [0, 0, -20], target: [0, 0, 0], fov: 40 };
const half = blend(from, to, 0.5, true);
half.pos.forEach((v, i) => near(v, [10.606602, 0, -10.606602][i]));
assert.equal(half.fov, 35);
assert.deepEqual(blend(from, to, 0.5, false).pos, [5, 0, -10]);
assert.equal(blend(from, to, 1, true), to);

// 積木的指令：移到鏡頭、看向物件、拉近、開關玩家，重新開始回到匯出的設定
const moved = make({ start, lockTurn: true });
moved.view.open();
const scene = { shot: (id) => id === 'a' && to, center: () => [1, 0, 0] };
moved.view.run([{ do: 'shot', shot: 'a', secs: 1, late: 0 }], 0, scene);
moved.view.run([], 0.5, scene);
assert.ok(moved.view.moving);
moved.view.run([], 0.5, scene);
assert.deepEqual([moved.view.moving, moved.camera.position.toArray(), moved.view.fov], [null, to.pos, 40]);
moved.view.run([{ do: 'look', object: 's', secs: 0, late: 0 }, { do: 'zoom', times: 2, secs: 0, late: 0 }], 0, scene);
assert.deepEqual([moved.controls.target.toArray(), moved.camera.position.toArray()], [[1, 0, 0], [0.5, 0, -10]]);
assert.ok(moved.view.run([{ do: 'player', what: 'turn', on: true }], 0, scene));
assert.ok(moved.controls.enableRotate);
moved.view.run([{ do: 'shot', shot: '刪掉了', secs: 0, late: 0 }], 0, scene);
assert.ok(moved.view.restart(() => assert.fail('有開場鏡頭不用對準')));
assert.deepEqual([moved.camera.position.toArray(), moved.controls.enableRotate, moved.view.fov], [start.pos, false, 35]);
assert.ok(!moved.view.restart(), '沒有再動過就不打斷玩家');
console.log('鏡頭：通過');
