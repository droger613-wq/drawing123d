// 解說：換步驟、自動播放的計時，以及沒有動畫的步驟停在哪裡。
import assert from 'node:assert/strict';
import { PerspectiveCamera, Vector3 } from 'three';
import { CameraView } from '../src/camera.js';
import { GuideRun, clipFor } from '../src/guide_run.js';
import { bilingual, say } from '../src/guide_words.js';

const steps = [
  { scene: 0, clip: 2, secs: 3 },
  { scene: 0, secs: 2, leave: 'choice', choices: [{ text: '回頭', to: 0 }, { text: '尾聲', text_en: 'End', to: 3 }, { text: '結束', to: null }] },
  { scene: 1, secs: 4, leave: 'auto' },
  { scene: 0, secs: 1, leave: 'end' },
];
assert.deepEqual(clipFor(steps, [], 0), { clip: 2, play: true });
assert.deepEqual(clipFor(steps, [0], 1), { clip: 2, play: false }, '停在前一步播完的樣子');
assert.deepEqual(clipFor(steps, [0, 1], 2), { clip: null, play: false });
assert.deepEqual(clipFor(steps, [0, 1, 2], 3), { clip: null, play: false }, '離開過場景就從頭來');
assert.deepEqual(clipFor(steps, [0, 1], 3), { clip: 2, play: false }, '照走過的路，不照清單');

const run = new GuideRun(steps);
assert.ok(!run.back() && run.at === 0);
run.enter(1);
assert.ok(!run.tick(99), '沒有自動播放就等人按');
run.auto = true;
run.enter(1);
assert.ok(!run.tick(3.5), '鏡頭移過來的時間不算');
assert.ok(run.tick(0.6) && run.forward());
assert.equal(run.at, 1);
run.enter(0);
assert.ok(!run.tick(99) && run.auto && !run.forward(), '有選項時等人選');
run.jump(3);
run.enter(0);
assert.ok(!run.tick(2) && !run.auto && run.over, '結束的那一步停下來');
assert.ok(run.last && !run.forward());
assert.ok(run.back() && run.at === 1 && run.back() && run.at === 0, '照走過的路退回去');
run.jump(2);
run.enter(1);
assert.ok(!run.tick(4) && run.tick(1.1), '自動換的步驟不用按');

// 中英文
assert.ok(bilingual(steps) && !bilingual(steps.slice(0, 1)));
assert.deepEqual(steps[1].choices.map((c) => say(c, 'en')), ['回頭', 'End', '結束']);
assert.equal(say({ text: '', text_en: 'Roof' }, 'zh-TW'), 'Roof');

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
