// 跟隨鏡頭：和 crates/geom 的 Rust 測試讀同一份案例。有意改算法時加 --write 重寫。
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { Follow, stepBack, stickOnGround } from '../src/follow.js';

const FILE = new URL('follow-cases.json', import.meta.url);
const run = (c) => {
  const follow = new Follow(c.side, 40);
  let now = { pos: c.pos, target: c.target, fov: 35, flat: c.flat };
  return c.steps.map(({ dt, center, zoom }) => {
    if (zoom) follow.zoom(now, zoom[0], zoom[1], 0);
    now = follow.step(now, center, dt);
    return { dt, center, ...(zoom && { zoom }), pos: now.pos, target: now.target, ground: stickOnGround(now, [0, 1]) };
  });
};
if (process.argv.includes('--write')) {
  const round = (_, v) => (typeof v === 'number' ? Math.round(v * 1e7) / 1e7 : v);
  // 先停著，往 X 走，再轉往 Y，途中拉近，最後停下
  const steps = [];
  let at = [40, 0, 10];
  for (let i = 0; i < 48; i++) {
    if (i >= 8 && i < 24) at = [at[0] + 12, at[1], at[2]];
    if (i >= 24 && i < 40) at = [at[0], at[1] + 12, at[2]];
    steps.push({ dt: 0.1, center: at, ...(i === 30 && { zoom: [2, 0.5] }) });
  }
  const flats = [['side', true], ['top', true], ['first']];
  const cases = ['behind', 'side', 'top', 'keep'].map((side) => [side]).concat(flats).map(([side, flat]) => ({ side, flat, pos: [200, -216, 190], target: [0, 0, 30], steps }));
  writeFileSync(FILE, `[\n${cases.map((c) => JSON.stringify({ ...c, steps: run(c) }, round)).join(',\n')}\n]\n`);
}
const cases = JSON.parse(readFileSync(FILE, 'utf8'));
const near = (a, b, what) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < 1e-5, `${what}：${a} ≠ ${b}`));
for (const c of cases) {
  run(c).forEach((s, i) => ['pos', 'target', 'ground'].forEach((k) => near(s[k], c.steps[i][k], `${c.side} ${i} ${k}`)));
  // 開始時不跳，之後物件都在畫面中間附近
  const jump = c.steps.slice(1).map((s, i) => Math.hypot(...s.pos.map((v, k) => v - c.steps[i].pos[k])));
  assert.ok(Math.max(...jump) < 90, `${c.side} 一幀移動 ${Math.max(...jump)}`);
  for (const s of c.side === 'first' ? [] : c.steps.slice(8)) {
    const [lag, r] = [s.center, s.pos].map((p) => Math.hypot(...p.map((v, k) => v - s.target[k])));
    assert.ok(lag <= r * 0.151, `${c.side} 落後 ${lag}`);
  }
}
const side = (name, i) => cases.find((c) => c.side === name).steps[i];
const flat = (s) => Math.atan2(s.pos[1] - s.target[1], s.pos[0] - s.target[0]) * (180 / Math.PI);
assert.ok(Math.abs(Math.abs(flat(side('behind', 23))) - 180) < 20, `往 X 走時在後面：${flat(side('behind', 23))}`);
assert.ok(Math.abs(flat(side('behind', 39)) + 90) < 20, `往 Y 走時在後面：${flat(side('behind', 39))}`);
near([flat(side('behind', 47))], [flat(side('behind', 40))], '停下來就不再轉');
assert.deepEqual(stickOnGround({ pos: [0, -10, 5], target: [0, 0, 0] }, [1, 0]).map(Math.round), [1, 0]);
const across = cases.find((c) => c.side === 'side' && c.flat).steps.at(-1);
assert.ok(Math.abs(across.pos[2] - across.target[2]) < 1e-3, '2D 側面平視');
near(across.ground, [0, 0], '2D 側面往上推不會走進深處');
assert.ok(Math.hypot(...cases.find((c) => c.side === 'top' && c.flat).steps.at(-1).ground) > 0.99, '2D 上面兩個方向都能走');
const eyes = cases.find((c) => c.side === 'first');
for (const s of eyes.steps.slice(8)) {
  near(s.pos, s.center, '鏡頭就在眼睛的位置');
  assert.ok(Math.abs(s.target[2] - s.pos[2]) < 1e-3, '平視');
}
const out = stepBack(eyes.steps.at(-1), { pos: [0, -100, 0], target: [0, 0, 0], fov: 35 });
near(out.target, eyes.steps.at(-1).pos, '退回後看著物件');
assert.ok(Math.abs(Math.hypot(...out.pos.map((v, i) => v - out.target[i])) - 100) < 1e-6);
console.log('跟隨鏡頭：通過');
