// 解說：換步驟、自動播放的計時，以及沒有動畫的步驟停在哪裡。
import assert from 'node:assert/strict';
import { PerspectiveCamera, Vector3 } from 'three';
import { CameraView } from '../src/camera.js';
import { GuideRun, clipFor } from '../src/guide_run.js';

const steps = [
  { scene: 0, clip: 2, secs: 3 },
  { scene: 0, secs: 2 },
  { scene: 1, secs: 4 },
  { scene: 0, secs: 1 },
];
assert.deepEqual(clipFor(steps, 0), { clip: 2, play: true });
assert.deepEqual(clipFor(steps, 1), { clip: 2, play: false }, '停在前一步播完的樣子');
assert.deepEqual(clipFor(steps, 2), { clip: null, play: false });
assert.deepEqual(clipFor(steps, 3), { clip: null, play: false }, '離開過場景就從頭來');

const run = new GuideRun(steps);
assert.ok(!run.move(-1) && run.at === 0);
run.enter(1);
assert.ok(!run.tick(99), '沒有自動播放就等人按');
run.auto = true;
run.enter(1);
assert.ok(!run.tick(3.5), '鏡頭移過來的時間不算');
assert.ok(run.tick(0.6) && run.move(1));
assert.equal(run.at, 1);
run.at = 3;
run.enter(0);
assert.ok(!run.tick(2) && !run.auto, '最後一步停下來');
assert.ok(run.last && !run.move(1));

// 鏡頭：先移到起點，再播錄好的移動
const controls = { target: new Vector3(), update() {} };
const camera = new PerspectiveCamera(40, 1);
const view = new CameraView(null, camera, controls);
view.place({ pos: [0, 0, 5], target: [0, 0, 0] });
const shot = {
  pos: [5, 0, 0], target: [0, 0, 0], fov: 30,
  frames: [[0, 5, 0, 0, 0, 0, 0, 0], [2, 5, 4, 0, 0, 0, 0, 0]],
};
const none = { shot: () => null, center: () => null, box: () => null };
view.glide(shot, 1);
view.run([], 0.5, none);
const half = camera.position.toArray();
assert.ok(half[0] > 1 && half[2] > 1 && Math.abs(Math.hypot(...half) - 5) < 1e-6, '繞著轉過去，不穿過模型');
view.run([], 0.5, none);
assert.deepEqual(camera.position.toArray(), shot.pos);
view.play(shot);
view.run([], 1, none);
assert.ok(Math.abs(camera.position.y - 2) < 1e-6);
view.glide(shot, 0);
assert.ok(!view.playback && camera.position.y === 0);
console.log('解說：通過');
