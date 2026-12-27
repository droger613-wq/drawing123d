// 鏡頭：視角換算和 Rust 的 `geom::interact::camera` 相同，鎖定時控制真的關掉。
import assert from 'node:assert/strict';
import { PerspectiveCamera, Vector3 } from 'three';
import { CameraView, helpText, shownFov } from '../src/camera.js';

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
console.log('鏡頭：通過');
