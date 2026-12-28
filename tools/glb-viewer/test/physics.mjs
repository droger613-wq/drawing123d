// 匯出檔的即時物理。情境對應桌面版的 crates/sim/src/physics/live_tests.rs
// 與 apps/drawing123d/src/blocks/physics_tests.rs；先檢查打包好的引擎真的載得起來。
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { GROUND, Live } from '../src/physics.js';
import RAPIER, { init } from '@dimforge/rapier3d-deterministic-compat';

const ASSETS = new URL('../../../crates/geom/assets/', import.meta.url);
(0, eval)(readFileSync(new URL('glb_physics.js', ASSETS), 'utf8'));
const makePlayer = await globalThis.d123Physics(new Uint8Array(readFileSync(new URL('glb_physics.wasm.gz', ASSETS))));
await init();

const b64 = (typed) => Buffer.from(typed.buffer).toString('base64');
const at = (x, y, z) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1];
/// 底面中心在原點的方塊（公尺）。
function box(w, d, h, tris) {
  const p = [0, h].flatMap((z) => [-d / 2, d / 2].flatMap((y) => [-w / 2, w / 2].flatMap((x) => [x, y, z])));
  const quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
  const out = { points: b64(new Float32Array(p)) };
  if (tris) out.tris = b64(new Uint32Array(quads.flatMap(([a, b, c, e]) => [a, b, c, a, c, e])));
  return [out];
}
const SHAPES = [box(0.02, 0.02, 0.02, true), box(0.02, 0.02, 0.02), [{ radius: 0.012, at: [0, 0, 0.012] }], box(0.3, 0.2, 0.01, true)];
const body = (kind, start, more) => ({
  object: 0, kind, start, density: 1000, friction: 0.5, restitution: 0, bounce: null, bounceSpeed: 0,
  linvel: [0, 0, 0], angvel: [0, 0, 0], still: kind === 'fixed' ? 0 : null, solid: 1, ...more,
});
const data = (bodies, more) => ({ gravity: [0, 0, -9810], dt: 1 / 240, ground: 0, auto: false, shapes: SHAPES, joints: [], bodies, ...more });
const near = (a, b, by, what) => assert.ok(Math.abs(a - b) <= by, `${what}：${a}，應該約 ${b}`);
const run = (live, secs) => Array.from({ length: Math.round(secs * 60) }, () => live.advance(1 / 60)).flat();

// 掉到地面只算碰到一次；速度與放回原位
{
  const live = new Live(RAPIER, data([body('dynamic', at(0, 0, 100))]));
  assert.deepEqual(run(live, 1.5), [[0, GROUND]]);
  near(live.pose(0)[14], 0, 0.3, '停在地面');
  assert.ok(live.touching(0, GROUND));
  live.push(0, [0, 0, 900]);
  live.advance(1 / 60);
  assert.ok(live.velocity(0)[2] > 600);
  live.putBack(0);
  assert.deepEqual([live.pose(0)[14], live.velocity(0)[2]].map(Math.round), [100, 0]);
}
// 掉在固定的三角網格上：平放、彈起來的都算碰到，而且只算一次
for (const restitution of [0, 0.9]) {
  const slab = body('fixed', at(0, 0, 20), { still: 3, solid: null, restitution });
  const live = new Live(RAPIER, data([slab, body('dynamic', at(3, 2, 200), { restitution })], { ground: null }));
  const hits = run(live, 0.3);
  assert.deepEqual(hits, [[0, 1]], `反彈係數 ${restitution}`);
  assert.ok(restitution ? live.pose(1)[14] > 60 : live.touching(0, 1));
}
// 隱藏的不擋路；沒有重力時停在原處
{
  const live = new Live(RAPIER, data([body('fixed', at(0, 0, 30)), body('dynamic', at(0, 0, 100))]));
  live.setPresent(0, false);
  assert.deepEqual(run(live, 1), [[1, GROUND]]);
}
// 引擎連還差約 20 mm 的都先列成接觸，要真的碰到才觸發
{
  const STEP = 1 / 240;
  for (const [gap, woke] of [[10, false], [1, false], [0, true]]) {
    const live = new Live(RAPIER, data([body('dynamic', at(0, 0, 0)), body('wake_on_hit', at(20 + gap, 0, 0))]));
    run(live, 0.5);
    assert.equal(live.bodies[1].awake, woke, `間隔 ${gap} mm`);
  }
  // 帶著走的從旁邊 10 mm 掠過，不會叫醒也不會推動
  for (const speed of [600, 3000]) {
    const live = new Live(RAPIER, data([body('fixed', at(-150, 30, 100)), body('wake_on_hit', at(0, 0, 100))]));
    for (let k = 1; k * STEP * speed < 300; k++) {
      live.carry(0, at(-150 + speed * k * STEP, 30, 100));
      live.advance(STEP);
    }
    assert.ok(!live.bodies[1].awake, `掠過 ${speed} mm/s`);
    assert.deepEqual(live.pose(1).slice(12, 15).map(Math.round), [0, 0, 100]);
  }
  // 方塊和圓球：落地通知與改方向都在碰到地面時
  for (const more of [{}, { solid: 2 }]) {
    for (const drop of [5, 50, 200, 500]) {
      const live = new Live(RAPIER, data([body('dynamic', at(0, 0, drop), { ...more, bounce: [1, 0, 0], bounceSpeed: 600 })]));
      for (let k = 0; k < 240 && !live.touching(0, GROUND); k++) live.advance(STEP);
      near(live.pose(0)[14], 0, 2, `從 ${drop} mm 落地`);
      assert.ok(live.velocity(0)[0] > 500, '改往指定方向');
    }
  }
}
// 從旁邊飛過的不會被推偏；轉動的門扇只推得到碰得到的
{
  const [STEP, float] = [1 / 240, { gravity: [0, 0, 0] }];
  for (const speed of [600, 1500]) {
    for (let k = 0; k < 24; k++) {
      const gap = [10, 5, 1][k % 3];
      const live = new Live(RAPIER, data([body('dynamic', at(-150 - k, 20 + gap, 0), { linvel: [speed, 0, 0] }), body('dynamic', at(0, 0, 0))], float));
      for (let n = 0; n * STEP * speed < 300; n++) live.advance(STEP);
      near(live.pose(0)[13], 20 + gap, 0.01, `間隔 ${gap} mm、每秒 ${speed} mm`);
      near(live.pose(1)[13], 0, 0.01, '旁邊的');
    }
  }
  const shapes = [...SHAPES, box(0.3, 0.2, 0.01)];
  for (const [gap, moves] of [[10, false], [2, false], [-5, true]]) {
    const y = Math.hypot(150, 100) + 10 + gap;
    const live = new Live(RAPIER, data([body('fixed', at(0, 0, 0), { still: 3, solid: 4 }), body('dynamic', at(0, y, 0))], { ...float, shapes }));
    for (let k = 1; k <= 480; k++) {
      const [c, s] = [Math.cos((k / 240) * Math.PI), Math.sin((k / 240) * Math.PI)];
      live.carry(0, [c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
      live.advance(STEP);
    }
    assert.equal(Math.hypot(live.pose(1)[12], live.pose(1)[13] - y) > 1, moves, `門扇間隔 ${gap} mm`);
  }
}
// 碰到才會掉、反彈方向、球會滾、凹形的多塊組合
{
  const pusher = body('dynamic', at(-100, 0, 100), { linvel: [600, 0, 650] });
  const waits = body('wake_on_hit', at(0, 0, 100), { bounce: [0, 1, 0], bounceSpeed: 400 });
  const live = new Live(RAPIER, data([pusher, waits]));
  run(live, 0.1);
  near(live.pose(1)[14], 100, 0.01, '還沒碰到就停在原處');
  run(live, 1);
  assert.ok(live.pose(1)[14] < 20 && live.pose(1)[13] > 20, `往指定方向彈 ${live.pose(1)}`);

  const ball = new Live(RAPIER, data([body('dynamic', at(0, 0, 0), { solid: 2, linvel: [200, 0, 0] })]));
  run(ball, 3);
  const c = ball.pose(0);
  const center = [c[8] * 12 + c[12], c[9] * 12 + c[13], c[10] * 12 + c[14]];
  near(center[0], 271, 6, '球滾的距離，有滾動阻力');
  near(center[2], 12, 0.3, '球的高度');

  const two = [...box(0.02, 0.02, 0.02), { radius: 0.005, at: [0, 0, 0.03] }];
  const pair = new Live(RAPIER, data([body('dynamic', at(0, 0, 60))], { shapes: [SHAPES[0], two] }));
  run(pair, 1);
  near(pair.pose(0)[14], 0, 0.5, '組合形狀停在地面');
}
// 圓柱會滾也停得住；放著不會自己動、斜坡會往下滾。軸偏離原點的也一樣
for (const [ground, by] of [[0, 0.05], [null, 0.65]]) {
  for (const at0 of [[0, 0, 0.012], [0.03, 0.01, 0.012]]) {
    const wheel = [{ radius: 0.012, half: 0.01, turn: [0, 0, 0, 1], at: at0 }];
    const slab = body('fixed', at(0, 0, -10), { still: 5, solid: null });
    const roll = (speed, secs, gravity) => {
      const bodies = [body('dynamic', at(0, 0, 0), { solid: 4, linvel: [speed, 0, 0] }), ...(ground === null ? [slab] : [])];
      const live = new Live(RAPIER, data(bodies, { ground, shapes: [...SHAPES, wheel, box(3, 3, 0.01)], ...(gravity && { gravity }) }));
      const start = live.bodies[0].rb.worldCom().x;
      run(live, secs);
      return [(live.bodies[0].rb.worldCom().x - start) * 1000, live.bodies[0].rb.isSleeping()];
    };
    for (const [speed, far] of [[30, 6], [100, 68], [200, 272]]) {
      const [went, asleep] = roll(speed, 12);
      near(went, far, 1 + far * by, `圓柱每秒 ${speed} mm，地面 ${ground}`);
      if (ground === 0) assert.ok(asleep, '會停下來');
    }
    near(roll(0, 5)[0], 0, 0.5, '放著不動');
    near(roll(0, 1, [9810 * Math.sin(0.052), 0, -9810 * Math.cos(0.052)])[0], 153, 20, '3 度的坡');
  }
}
// 倒角／圓角的輪子用圓角圓柱，一樣滾得動、停得住
{
  const wheel = [{ radius: 0.0105, half: 0.0085, border: 0.0015, turn: [0, 0, 0, 1], at: [0, 0, 0.012] }];
  const live = new Live(RAPIER, data([body('dynamic', at(0, 0, 0), { solid: 4, linvel: [200, 0, 0] })], { shapes: [...SHAPES, wheel] }));
  const start = live.bodies[0].rb.worldCom().x;
  run(live, 12);
  near((live.bodies[0].rb.worldCom().x - start) * 1000, 272, 25, '倒角輪子');
  near(live.bodies[0].rb.worldCom().z, 0.012, 0.0005, '高度');
  assert.ok(live.bodies[0].rb.isSleeping(), '會停下來');
}
// 有角度與縮放的姿態進出不變
{
  const [c, s] = [Math.cos(2.8), Math.sin(2.8)];
  const start = [2 * c, 2 * s, 0, 0, -s, c, 0, 0, 0, 0, 0.5, 0, 5, 6, 700, 1];
  const live = new Live(RAPIER, data([body('dynamic', start)]));
  live.pose(0).forEach((v, i) => near(v, start[i], 1e-3, `姿態 ${i}`));
}
// 滑軌停在限位
{
  const rail = [0, 0, 0, 0, 0, 0, 1];
  const joint = { hinge: false, a: 0, b: null, frame1: rail, frame2: [0, 0, 0.1, 0, 0, 0, 1], limits: [-0.05, 0], motor: null, contacts: false };
  const live = new Live(RAPIER, data([body('dynamic', at(0, 0, 100))], { joints: [joint], gravity: [3000, 0, -9810] }));
  run(live, 1.5);
  near(live.pose(0)[12], 50, 2, '滑到限位');
  near(live.pose(0)[14], 100, 1, '沒有掉下去');
}

// ---------- 和節點、積木一起 ----------

function world(auto = false) {
  const objects = [at(0, 0, 100), at(-60, 0, 0)].map((rest, i) => ({ id: ['s_ball', 's_plate'][i], parent: null, rest }));
  const bodies = [body('fixed', objects[0].rest), body('fixed', objects[1].rest, { object: 1 })];
  if (auto) bodies[0] = body('dynamic', objects[0].rest);
  const logic = { physics: { speeds: ['s_ball'], touching: [['s_ball', ''], ['s_ball', 's_plate']] } };
  const player = makePlayer({ objects, physics: data(bodies, { auto }), logic });
  const w = { player, driven: objects.map((o) => o.rest), held: -1, gone: new Set() };
  w.step = (...commands) => player.step(commands, { dt: 1 / 60, worldOf: (i) => w.driven[i], held: w.held, hidden: (i) => w.gone.has(i) });
  w.run = (n) => Array.from({ length: n }, () => w.step()).flat();
  w.at = (i) => (player.moved().get(i) ?? w.driven[i]).slice(12, 15);
  w.drop = () => w.step({ do: 'body', object: 's_ball', moves: true }, { do: 'run', on: true });
  return w;
}
{
  const w = world();
  w.step({ do: 'body', object: 's_ball', moves: true });
  assert.deepEqual(w.run(30), []);
  assert.deepEqual(w.at(0), [0, 0, 100]);
  w.step({ do: 'run', on: true });
  assert.deepEqual(w.run(90), [{ type: 'ground', objects: ['s_ball'] }]);
  assert.deepEqual(w.player.sensed().touching, [['s_ball', '']]);
  w.step({ do: 'push', object: 's_ball', by: [0, 0, 900] });
  assert.ok(w.player.sensed().speeds.s_ball[2] > 500);
  w.step({ do: 'run', on: false });
  const up = w.at(0);
  w.run(10);
  assert.deepEqual(w.at(0), up);
  assert.deepEqual(w.player.sensed().speeds.s_ball, [0, 0, 0]);
  w.player.reset();
  assert.deepEqual(w.at(0), [0, 0, 100]);
}
// 節點推過去；全部回到原位
{
  const w = world();
  w.drop();
  w.run(90);
  const hits = [];
  for (let k = 1; k <= 60; k++) {
    w.driven[1] = at(-60 + 2 * k, 0, 0);
    hits.push(...w.step());
  }
  assert.ok(w.at(0)[0] > 70, `推走了 ${w.at(0)}`);
  assert.ok(hits.some((h) => h.type === 'hit' && [h.objects, h.others].flat().sort().join() === 's_ball,s_plate'));
  w.step({ do: 'home' });
  near(w.at(0)[2], 100, 3, '立刻回到空中');
  for (let k = 29; k >= 0; k--) {
    w.driven[1] = at(-60 + 4 * k, 0, 0);
    w.step();
  }
  w.run(5);
  assert.deepEqual(w.at(1), [-60, 0, 0]);
}
// 隱藏的跟著節點走，但不推別的物件
{
  const w = world();
  w.gone.add(1);
  w.drop();
  w.run(60);
  const rest = w.at(0);
  for (let k = 1; k <= 15; k++) {
    w.driven[1] = at(-60 + 8 * k, 0, 0);
    w.step();
  }
  w.at(0).forEach((v, k) => near(v, rest[k], 1, '沒被推動'));
  near(w.at(1)[0], 60, 1e-3, '隱藏的位置');
}
// 沒有積木時一開啟就執行；手抓著的不會掉
{
  const w = world(true);
  w.held = 0;
  w.run(30);
  near(w.at(0)[2], 100, 0.01, '抓著');
  w.held = -1;
  w.run(90);
  near(w.at(0)[2], 0, 0.3, '放開就掉下來');
}
// 走路：站直、被牆擋住，推著牆也不會黏在半空
{
  const live = new Live(RAPIER, data([body('dynamic', at(0, 0, 60)), body('fixed', at(60, 0, 0), { still: 3, solid: null })], {
    shapes: [...SHAPES.slice(0, 3), box(0.02, 0.2, 0.2, true)],
  }));
  live.walk(0);
  for (let k = 0; k < 120; k++) {
    live.setVelocity(0, [200, 0, live.velocity(0)[2]]);
    live.advance(1 / 60);
  }
  const m = live.pose(0);
  near(m[12], 40, 1, '停在牆前');
  near(m[14], 0, 0.5, '掉到地面，沒有黏在牆上');
  near(m[10], 1, 1e-4, '站直');
}
// 複製品照原物件掉落、碰撞，位置可以重用
{
  const live = new Live(RAPIER, data([body('dynamic', at(0, 0, 0))]));
  const i = live.spawn(0, [300, 0, 200], null);
  assert.equal(i, 1);
  near(live.pose(1)[12], 300, 0.1, '放在偏移的位置');
  assert.ok(run(live, 1.5).some(([a, b]) => a === 1 && b === GROUND), '掉到地面');
  near(live.pose(1)[14], 0, 0.5, '停在地面');
  live.setPresent(1, false);
  assert.equal(live.spawn(0, [0, 0, 400], 1), 1);
  assert.equal(live.bodies.length, 2);
  near(live.pose(1)[14], 400, 0.1, '重用時放到新位置');
}
// 很快的子彈不會穿過薄牆；貼著牆射也算碰到
for (const [gap, speed] of [[300, 50000], [333, 50000], [300, 100000], [310, 20000], [300, 10000], [300, 5000], [0, 1000]]) {
  const live = new Live(RAPIER, data([body('fixed', at(-900, 0, 400), { still: 0, solid: 1 }), body('fixed', at(20 + gap, 0, 400), { still: 0 })]));
  live.advance(1 / 60);
  const i = live.spawn(0, [900, 0, 0], null);
  live.shoot(i, [speed, 0, 0]);
  assert.ok(run(live, 0.3).some(([a, b]) => a === 1 && b === 2), `距離 ${gap} mm`);
}
console.log('匯出檔的即時物理：全部通過');
