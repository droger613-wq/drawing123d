// 匯出檔裡的即時物理：與桌面版同一種引擎（Rapier），這裡是單精度，翻滾後停下的位置會略有不同。
// Live 對應 crates/sim/src/physics/live.rs 與 physics.rs 的 Scene，
// PhysicsPlayer 對應 apps/drawing123d/src/blocks/physics.rs；改一邊要一起改另一邊。
// 傳入傳出都是 mm、Z 朝上、欄優先矩陣；引擎裡用公尺。
import { called } from './names.js';
import { Passing, REACH } from './passing.js';
import { before as energyOf, mount, refresh, resist, roller, settle, weigh } from './rolling.js';
import { IDENTITY, inverse, mul } from './vec.js';

const MM = 0.001;
const MAX_ADVANCE = 0.1;
const APART_SECS = 0.05;
const TOUCH_GAP = 0.0005;
const EARTH = 9810;
const STILL = 1e-7;
const HOME_WAIT = 0.2;
/// 接觸的另一邊是地面。
export const GROUND = -1;

const xyz = (v, k = 1) => ({ x: v[0] * k, y: v[1] * k, z: v[2] * k });
const farthest = (a, b) => a.reduce((most, v, i) => Math.max(most, Math.abs(v - b[i])), 0);

function bytes(text) {
  const raw = atob(text);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out.buffer;
}

/// 矩陣 → 位置（公尺）、四元數與縮放。
function split(m) {
  const s = [0, 4, 8].map((c) => Math.hypot(m[c], m[c + 1], m[c + 2]));
  const det =
    m[0] * (m[5] * m[10] - m[6] * m[9]) - m[4] * (m[1] * m[10] - m[2] * m[9]) + m[8] * (m[1] * m[6] - m[2] * m[5]);
  if (det < 0) s[0] = -s[0];
  const r = (row, col) => m[col * 4 + row] / (s[col] || 1);
  const [a, b, c] = [r(0, 0), r(1, 1), r(2, 2)];
  // 取最大的一項當分母，角度接近 180 度時才準
  const four = [1 + a - b - c, 1 - a + b - c, 1 - a - b + c, 1 + a + b + c];
  const big = four.indexOf(Math.max(...four));
  const [xy, xz, yz] = [r(1, 0) + r(0, 1), r(0, 2) + r(2, 0), r(2, 1) + r(1, 2)];
  const [wx, wy, wz] = [r(2, 1) - r(1, 2), r(0, 2) - r(2, 0), r(1, 0) - r(0, 1)];
  const q = [
    [four[0], xy, xz, wx],
    [xy, four[1], yz, wy],
    [xz, yz, four[2], wz],
    [wx, wy, wz, four[3]],
  ][big];
  const n = Math.hypot(...q);
  return { p: xyz([m[12], m[13], m[14]], MM), q: { x: q[0] / n, y: q[1] / n, z: q[2] / n, w: q[3] / n }, s };
}

function join(p, { x, y, z, w }, s) {
  return [
    ...[1 - 2 * (y * y + z * z), 2 * (x * y + w * z), 2 * (x * z - w * y)].map((v) => v * s[0]), 0,
    ...[2 * (x * y - w * z), 1 - 2 * (x * x + z * z), 2 * (y * z + w * x)].map((v) => v * s[1]), 0,
    ...[2 * (x * z + w * y), 2 * (y * z - w * x), 1 - 2 * (x * x + y * y)].map((v) => v * s[2]), 0,
    p.x / MM, p.y / MM, p.z / MM, 1,
  ];
}

/// 兩個姿態之間：位置直線、方向轉最近的一邊。
function between(a, b, u) {
  const keys = ['x', 'y', 'z', 'w'];
  let dot = keys.reduce((sum, k) => sum + a.q[k] * b.q[k], 0);
  const sign = dot < 0 ? -1 : 1;
  dot *= sign;
  const angle = Math.acos(Math.min(dot, 1));
  const [ka, kb] = angle < 1e-6 ? [1 - u, u] : [Math.sin((1 - u) * angle) / Math.sin(angle), Math.sin(u * angle) / Math.sin(angle)];
  const q = keys.map((k) => a.q[k] * ka + b.q[k] * sign * kb);
  const n = Math.hypot(...q);
  const at = (k) => a.p[k] + (b.p[k] - a.p[k]) * u;
  return { p: { x: at('x'), y: at('y'), z: at('z') }, q: { x: q[0] / n, y: q[1] / n, z: q[2] / n, w: q[3] / n } };
}

/// 邊跑邊算的物理。
export class Live {
  constructor(R, data) {
    this.R = R;
    // 複製品會加在後面，不能改到原本的清單
    this.data = { ...data, bodies: data.bodies.slice() };
    this.world = new R.World(xyz([0, 0, 0]));
    this.world.timestep = data.dt;
    this.setGravity(data.gravity);
    this.shapes = data.shapes.map((parts) => this.shape(parts));
    this.index = new Map();
    this.rest = 0;
    this.steps = 0;
    /// 接觸中的一對 → 最後一次碰到的步數。
    this.touches = new Map();
    /// 引擎說有接觸的每一對。
    this.near = new Map();
    this.events = new R.EventQueue(true);
    this.passing = new Passing(R, this.world);
    this.bodies = data.bodies.map((b, i) => this.addBody(b, i));
    this.special = data.bodies.some((b) => b.bounce || b.kind === 'wake_on_hit');
    this.ground = data.ground === null ? null : this.addGround(data.ground);
    data.joints.forEach((j) => this.addJoint(j));
  }

  free() {
    this.events.free();
    this.world.free();
  }

  shape(parts) {
    const { R } = this;
    // 圓柱不組合：單精度組合時會算錯轉動慣量；位置由 seat 放
    if (parts[0]?.turn) {
      const { half, radius, border } = parts[0];
      return border ? new R.RoundCylinder(half, radius, border) : new R.Cylinder(half, radius);
    }
    const made = parts.map((p) => {
      if (p.radius) return [new R.Ball(p.radius), p.at];
      const points = new Float32Array(bytes(p.points));
      return [p.tris ? new R.TriMesh(points, new Uint32Array(bytes(p.tris))) : new R.ConvexPolyhedron(points, null), [0, 0, 0]];
    });
    if (made.length === 1 && !parts[0].radius) return made[0][0];
    const still = { x: 0, y: 0, z: 0, w: 1 };
    return new R.Compound(made.map((m) => m[0]), made.map((m) => xyz(m[1])), made.map(() => still));
  }

  addBody(b, i) {
    const { R, world } = this;
    const start = split(b.start);
    const wakes = b.kind === 'wake_on_hit';
    const desc = { fixed: 'fixed', kinematic: 'kinematicPositionBased' }[b.kind] ?? 'dynamic';
    const rb = world.createRigidBody(
      R.RigidBodyDesc[desc]()
        .setTranslation(start.p.x, start.p.y, start.p.z)
        .setRotation(start.q)
        .setGravityScale(wakes ? 0 : 1)
        // 等著被碰的物件不能睡，否則漏掉輕碰
        .setCanSleep(!wakes)
        .setCcdEnabled(desc === 'dynamic'),
    );
    if (b.kind === 'dynamic') {
      rb.setLinvel(xyz(b.linvel, MM), true);
      rb.setAngvel(xyz(b.angvel), true);
    }
    const collider = this.addCollider(rb, i, b.still ?? b.solid, b.friction, b.restitution, desc === 'dynamic' ? b.density : 0);
    const roll = roller(this.data.shapes[b.solid]);
    if (desc === 'dynamic') weigh(collider, roll, b.density);
    if (b.still == null) mount({ rb, collider }, roll);
    return {
      rb, collider, start, kind: b.kind, first: b.kind, solid: b.still == null, roll,
      target: null, placed: 1, awake: false, grounded: false, on: true,
    };
  }

  addCollider(rb, i, shape, friction, restitution, density) {
    const { R } = this;
    const { ActiveCollisionTypes: T } = R;
    const collider = this.world.createCollider(
      new R.ColliderDesc(this.shapes[shape])
        .setFriction(friction)
        .setRestitution(restitution)
        .setDensity(density)
        // 預設不算「被帶著走的」與固定物件的接觸，門碰到牆才偵測得到
        .setActiveCollisionTypes(T.DEFAULT | T.KINEMATIC_FIXED | T.KINEMATIC_KINEMATIC)
        .setActiveEvents(R.ActiveEvents.COLLISION_EVENTS | R.ActiveEvents.CONTACT_FORCE_EVENTS)
        .setContactForceEventThreshold(0)
        .setActiveHooks(R.ActiveHooks.FILTER_CONTACT_PAIRS),
      rb,
    );
    this.index.set(collider.handle, i);
    return collider;
  }

  /// 係數乘 1：結果等於物件自己設的值。
  addGround(height) {
    const { R, world } = this;
    const { Multiply } = R.CoefficientCombineRule;
    const rb = world.createRigidBody(R.RigidBodyDesc.fixed().setTranslation(0, 0, height * MM));
    const desc = new R.ColliderDesc(new R.HalfSpace({ x: 0, y: 0, z: 1 }));
    desc.setFriction(1).setFrictionCombineRule(Multiply).setRestitution(1).setRestitutionCombineRule(Multiply);
    const collider = world.createCollider(desc, rb);
    this.index.set(collider.handle, GROUND);
    return collider;
  }

  addJoint(j) {
    const { R, world } = this;
    const b = j.b == null ? world.createRigidBody(R.RigidBodyDesc.fixed()) : this.bodies[j.b].rb;
    for (const i of [j.a, j.b]) if (i != null) this.bodies[i].jointed = true;
    const kind = j.hinge ? 'revolute' : 'prismatic';
    const data = R.JointData[kind](xyz(j.frame1), xyz(j.frame2), { x: 1, y: 0, z: 0 });
    const joint = world.createImpulseJoint(data, this.bodies[j.a].rb, b, true);
    [j.frame1, j.frame2].forEach((f, k) => {
      joint[`setLocalFrame${k + 1}`](xyz(f), { x: f[3], y: f[4], z: f[5], w: f[6] });
    });
    joint.setContactsEnabled(j.contacts);
    if (j.limits) joint.setLimits(...j.limits);
    if (j.motor) {
      joint.configureMotor(j.motor.position, j.motor.velocity, j.motor.stiffness, j.motor.damping);
      if (j.motor.maxForce != null) joint.setMotorMaxForce(j.motor.maxForce);
    }
  }

  /// 推進 `dt` 秒，回傳途中剛碰到的每一對 [編號, 另一個或地面]。一開始就靠在一起的不算。
  advance(dt) {
    this.rest += Math.min(Math.max(dt, 0), MAX_ADVANCE);
    const h = this.data.dt;
    // 容許誤差：每幀剛好一步時不能因為捨入少走
    const steps = Math.floor(this.rest / h + 1e-6);
    this.rest = Math.max(this.rest - steps * h, 0);
    if (!steps) return [];
    const moves = this.bodies.filter((b) => b.target).map((b) => {
      const move = [b, { p: b.rb.translation(), q: b.rb.rotation() }, split(b.target)];
      b.target = null;
      return move;
    });
    const hits = [];
    for (let k = 1; k <= steps; k++) {
      for (const [b, from, to] of moves) {
        const at = k === steps ? to : between(from, to, k / steps);
        b.rb.setNextKinematicTranslation(at.p);
        b.rb.setNextKinematicRotation(at.q);
      }
      this.tick(hits);
    }
    return hits;
  }

  tick(hits) {
    const before = this.special && this.bodies.map((b) => this.state(b));
    const near = [...this.near.values()].filter((p) => p.b !== GROUND && !p.settled);
    this.passing.update(near.map((p) => [this.bodies[p.a].collider, this.bodies[p.b].collider]), TOUCH_GAP);
    const rolls = this.bodies.filter((b) => b.roll && b.solid && b.rb.isDynamic());
    const { gravity } = this.world;
    for (const b of rolls) refresh(b, this.steps);
    const energies = rolls.map((b) => energyOf(b, gravity));
    this.world.step(this.events, this.passing.hooks);
    this.steps++;
    const pairs = this.contacts();
    rolls.forEach((b, k) => {
      const by = pairs.filter((p) => p.push > 0 && (this.bodies[p.a] === b || this.bodies[p.b] === b));
      if (!by.length) return;
      const free = !b.jointed && by.every((p) => p.b === GROUND || [p.a, p.b].every((i) => this.bodies[i] === b || this.bodies[i].rb.isFixed()));
      if (free) settle(b, energies[k], gravity);
      resist(b, gravity, this.data.dt);
    });
    if (this.special) this.react(pairs, before);
    this.collect(pairs, hits);
  }

  /// 步進前的狀態；還在等著被碰的才需要記位置。
  state({ rb, kind, awake }) {
    const waits = kind === 'wake_on_hit' && !awake;
    return { v: rb.linvel(), rest: waits && { p: rb.translation(), q: rb.rotation(), w: rb.angvel() } };
  }

  /// 這一步有接觸的每一對。都聽引擎的通知：逐對去讀比較慢，碰到三角網格時也讀不到施力。
  contacts() {
    const pair = (h1, h2) => {
      const [i, j] = [this.index.get(h1), this.index.get(h2)];
      return j === GROUND || (i !== GROUND && i < j) ? [i, j] : [j, i];
    };
    this.events.drainCollisionEvents((h1, h2, started) => {
      const [a, b] = pair(h1, h2);
      const key = `${a} ${b}`;
      if (started) this.near.set(key, { key, a, b, push: 0, settled: false, same: false });
      else this.near.delete(key);
    });
    for (const p of this.near.values()) p.push = 0;
    this.events.drainContactForceEvents((e) => {
      const p = this.near.get(pair(e.collider1(), e.collider2()).join(' '));
      if (p) p.push = e.totalForceMagnitude();
    });
    const still = this.bodies.map(({ rb }) => rb.isFixed() || rb.isSleeping());
    for (const p of this.near.values()) {
      const quiet = still[p.a] && (p.b === GROUND || still[p.b]);
      // 兩邊都不動時結果不會變，不必每步重算
      p.same = quiet && p.settled;
      p.settled = quiet;
    }
    return [...this.near.values()];
  }

  collect(pairs, hits) {
    for (const p of pairs) {
      const { key, a, b } = p;
      if (p.same ? !this.touches.has(key) : !this.real(p)) continue;
      const placed = this.steps <= this.bodies[a].placed || (b !== GROUND && this.steps <= this.bodies[b].placed);
      if (!this.touches.has(key) && !placed) hits.push([a, b]);
      this.touches.set(key, this.steps);
    }
    const apart = Math.ceil(APART_SECS / this.data.dt);
    for (const [key, last] of this.touches) if (this.steps - last > apart) this.touches.delete(key);
  }

  /// 引擎連還差一點的都先列成接觸，從旁邊掠過時甚至會先推一下；要真的碰到才算。
  real({ a, b, push }) {
    const [one, two] = [this.bodies[a], this.bodies[b]];
    if (b === GROUND) return push > 0 || this.onGround(one.collider);
    if (push <= 0) return one.collider.contactCollider(two.collider, TOUCH_GAP) !== null;
    // 被擋下的速度一步能走多遠；遠超過現在的距離就是真的撞到，只是已經彈開或轉走
    const light = [one, two].reduce((sum, { rb }) => sum + (rb.isDynamic() ? 1 / rb.mass() : 0), 0);
    const blocked = push * light * this.data.dt ** 2;
    if (blocked > REACH) return true;
    const c = one.collider.contactCollider(two.collider, REACH);
    if (!c) return false;
    if (blocked > 2 * c.distance) return true;
    // 碰到後彈開的，這一步最多只會離開這麼遠
    const [v, w] = [one.rb.velocityAtPoint(c.point1), two.rb.velocityAtPoint(c.point2)];
    const n = c.normal1;
    const apart = (w.x - v.x) * n.x + (w.y - v.y) * n.y + (w.z - v.z) * n.z;
    return c.distance <= TOUCH_GAP + 1.5 * Math.max(apart, 0) * this.data.dt;
  }

  /// 引擎量到地面的距離會正負相反，改看地面抬高一點有沒有碰到。
  onGround(collider) {
    const p = this.ground.translation();
    return collider.intersectsShape(this.ground.shape, { ...p, z: p.z + TOUCH_GAP }, this.ground.rotation());
  }

  // ---------- 碰撞後動態與反彈方向 ----------

  react(pairs, before) {
    const woke = this.wakeUp(pairs, before);
    // 碰到後要離開到引擎不再列為接觸才算分開，小彈跳不重複觸發；只有設了反彈方向的用得到
    const landed = (p) => p.b === GROUND && this.data.bodies[p.a].bounce && (this.bodies[p.a].grounded || this.real(p));
    const grounded = new Set(pairs.filter(landed).map((p) => p.a));
    this.bodies.forEach((b, i) => {
      const { bounce } = this.data.bodies[i];
      const hit = grounded.has(i) && !b.grounded;
      b.grounded = grounded.has(i);
      if (!bounce) return;
      const was = before[i].v;
      const v = b.rb.linvel();
      if (woke.has(i)) this.launch(i, Math.hypot(v.x, v.y, v.z));
      else if (hit && was.z < -0.05) this.launch(i, Math.hypot(was.x, was.y, was.z));
      this.redirect(b, bounce, was);
    });
  }

  wakeUp(pairs, before) {
    const woke = new Set();
    const nudged = new Set();
    const starts = (b) => {
      if (b.kind !== 'wake_on_hit') return b.kind !== 'fixed';
      const v = b.rb.linvel();
      return b.awake || v.x * v.x + v.y * v.y + v.z * v.z > 0.0001;
    };
    for (const p of pairs) {
      const { a, b } = p;
      if (b === GROUND) continue;
      for (const [me, by] of [[a, b], [b, a]]) {
        const { kind, awake } = this.bodies[me];
        if (kind !== 'wake_on_hit' || awake || !starts(this.bodies[by])) continue;
        if (this.real(p)) woke.add(me);
        else if (p.push > 0) nudged.add(me);
      }
    }
    // 沒碰到卻被引擎推了一下的，退回原處繼續等
    for (const i of nudged) if (!woke.has(i)) this.restore(this.bodies[i].rb, before[i]);
    for (const i of woke) {
      const b = this.bodies[i];
      const { linvel, angvel } = this.data.bodies[i];
      b.awake = true;
      b.rb.setGravityScale(1, true);
      const [v, w] = [b.rb.linvel(), b.rb.angvel()];
      b.rb.setLinvel({ x: v.x + linvel[0] * MM, y: v.y + linvel[1] * MM, z: v.z + linvel[2] * MM }, true);
      b.rb.setAngvel({ x: w.x + angvel[0], y: w.y + angvel[1], z: w.z + angvel[2] }, true);
    }
    return woke;
  }

  restore(rb, { v, rest }) {
    rb.setTranslation(rest.p, true);
    rb.setRotation(rest.q, true);
    rb.setLinvel(v, true);
    rb.setAngvel(rest.w, true);
  }

  launch(i, impact) {
    const { bounce, bounceSpeed } = this.data.bodies[i];
    this.bodies[i].rb.setLinvel(xyz(bounce, bounceSpeed > 0 ? bounceSpeed * MM : impact), true);
  }

  /// 往下掉變成往上彈，或方向大幅反轉時，改往指定方向、大小保留。
  redirect(b, bounce, prev) {
    const v = b.rb.linvel();
    const g = this.world.gravity;
    const dot = (p, q) => p.x * q.x + p.y * q.y + p.z * q.z;
    const [pull, was, now] = [g, prev, v].map((x) => Math.hypot(x.x, x.y, x.z));
    const flip = pull > 1e-9 && dot(prev, g) / pull > 0.05 && dot(v, g) / pull < -0.01;
    const back = was > 0.05 && now > 0.01 && dot(v, prev) / was < -0.2 * now;
    if (flip || back) b.rb.setLinvel(xyz(bounce, now), true);
  }

  // ---------- 外面給的指令 ----------

  touching(i, j) {
    return this.touches.has(j === GROUND || i < j ? `${i} ${j}` : `${j} ${i}`);
  }

  pose(i) {
    const { rb, start } = this.bodies[i];
    return join(rb.translation(), rb.rotation(), start.s);
  }

  velocity(i) {
    const v = this.bodies[i].rb.linvel();
    return [v.x / MM, v.y / MM, v.z / MM];
  }

  /// 改由外面移動：下一次推進時走到 `world`，沿路推開碰到的物件。
  carry(i, world) {
    const b = this.bodies[i];
    if (b.kind !== 'kinematic') {
      this.makeSolid(i);
      this.setKindNow(b, 'kinematic');
    }
    b.target = world;
  }

  /// 直接放到 `world`，不經過中間。
  place(i, world) {
    this.carry(i, world);
    const b = this.bodies[i];
    b.target = null;
    b.placed = this.steps + 1;
    this.moveTo(b, split(world));
  }

  unsettle() {
    for (const p of this.near.values()) p.settled = false;
  }

  moveTo({ rb }, { p, q }) {
    this.unsettle();
    rb.setTranslation(p, true);
    rb.setRotation(q, true);
  }

  setPresent(i, on) {
    this.bodies[i].rb.setEnabled(on);
    if (!on) this.detach(i);
    this.bodies[i].placed = this.steps + 1;
    this.forget(i);
  }

  detach(i) {
    for (const p of [...this.near.values()]) if (p.a === i || p.b === i) this.near.delete(p.key);
  }

  forget(i) {
    this.unsettle();
    for (const key of this.touches.keys()) if (key.split(' ').includes(String(i))) this.touches.delete(key);
  }

  /// 放開，回到原來的角色；會掉落的物件帶著放開當下的速度。
  release(i) {
    const b = this.bodies[i];
    if (b.kind !== 'kinematic') return;
    b.target = null;
    this.setKindNow(b, b.first);
  }

  setKind(i, kind) {
    const b = this.bodies[i];
    if (kind === 'dynamic') {
      if (!this.makeSolid(i)) return;
      const { density } = this.data.bodies[i];
      b.collider.setDensity(density);
      weigh(b.collider, b.roll, density);
      b.rb.recomputeMassPropertiesFromColliders();
    }
    b.target = null;
    b.first = kind;
    this.setKindNow(b, kind);
  }

  setKindNow(b, kind) {
    this.unsettle();
    const { RigidBodyType: T } = this.R;
    b.kind = kind;
    const type = { fixed: T.Fixed, kinematic: T.KinematicPositionBased }[kind] ?? T.Dynamic;
    b.rb.setBodyType(type, true);
    b.rb.enableCcd(type === T.Dynamic);
    b.rb.setGravityScale(kind === 'wake_on_hit' && !b.awake ? 0 : 1, true);
  }

  /// 固定物件用三角網格，沒有體積；第一次要動時換成凸形。
  makeSolid(i) {
    const b = this.bodies[i];
    const { solid } = this.data.bodies[i];
    if (!b.solid && solid != null) {
      // 引擎只在接上碰撞體時算防穿牆要用的厚度，所以整個重做，不能只換形狀
      const old = b.collider;
      b.collider = this.addCollider(b.rb, i, solid, old.friction(), old.restitution(), 0);
      this.index.delete(old.handle);
      this.world.removeCollider(old, false);
      this.detach(i);
      if (!b.rb.isEnabled()) {
        // 隱藏中的再關一次，新的碰撞體才會跟著關掉
        b.rb.setEnabled(true);
        b.rb.setEnabled(false);
      }
      b.solid = true;
      mount(b, b.roll);
    }
    return b.solid;
  }

  /// 照 `src` 現在的角色與形狀再放一個，位置是它一開始的位置加上 `offset`（mm）。
  /// `slot` 是之前拿掉的位置，拿來重用。回傳編號。
  spawn(src, offset, slot) {
    const from = this.data.bodies[src];
    const kind = this.bodies[src].first;
    const start = from.start.map((v, k) => (k >= 12 && k < 15 ? v + offset[k - 12] : v));
    const def = { ...from, kind, start, still: kind !== 'fixed' && from.solid != null ? null : from.still };
    const i = slot ?? this.bodies.length;
    if (slot != null) {
      this.index.delete(this.bodies[i].collider.handle);
      this.world.removeRigidBody(this.bodies[i].rb);
    }
    this.data.bodies[i] = def;
    this.bodies[i] = this.addBody(def, i);
    this.bodies[i].placed = this.steps + 1;
    this.forget(i);
    return i;
  }

  /// 射出去：一定會動，而且一出來就碰到的也算碰到。
  shoot(i, v) {
    this.setKind(i, 'dynamic');
    this.setVelocity(i, v);
    this.bodies[i].placed = 0;
  }

  /// 用來走路：永遠站直，也不會被牆或地面的摩擦力黏住。
  walk(i) {
    const { rb, collider } = this.bodies[i];
    collider.setFriction(0);
    rb.lockRotations(true, true);
    rb.setAngvel(xyz([0, 0, 0]), true);
  }

  push(i, by) {
    const v = this.velocity(i);
    this.setVelocity(i, v.map((x, k) => x + by[k]));
  }

  setVelocity(i, v) {
    const b = this.bodies[i];
    if (b.kind === 'fixed' || b.kind === 'kinematic' || !v.every(Number.isFinite)) return;
    b.awake = true;
    b.rb.setGravityScale(1, true);
    b.rb.setLinvel(xyz(v, MM), true);
  }

  setGravity(g) {
    if (!g.every(Number.isFinite)) return;
    this.world.gravity = xyz(g, MM);
    for (const { rb } of this.bodies ?? []) if (rb.isDynamic()) rb.wakeUp();
  }

  /// 放回一開始的位置與角色，速度也還原。`setKind` 改過的角色保留。
  putBack(i) {
    const b = this.bodies[i];
    const { linvel, angvel } = this.data.bodies[i];
    b.target = null;
    b.awake = false;
    b.grounded = false;
    this.setKindNow(b, b.first);
    this.moveTo(b, b.start);
    const moving = b.kind === 'dynamic';
    b.rb.setLinvel(xyz(moving ? linvel : [0, 0, 0], MM), true);
    b.rb.setAngvel(xyz(moving ? angvel : [0, 0, 0]), true);
    b.placed = this.steps + 1;
    this.forget(i);
  }
}

/// 節點、動畫與手拖決定「帶著走的位置」；那個位置在變的物件由它帶著走，不變時交給物理。
export class PhysicsPlayer {
  constructor(R, setup) {
    this.R = R;
    this.setup = setup;
    const parent = (i) => setup.objects[i].parent;
    this.chains = setup.physics.bodies.map(({ object }) => {
      const out = [];
      for (let i = object; i != null && out.length < 256; i = parent(i)) out.push(i);
      return out;
    });
    this.ids = this.chains.map((c) => c.map((i) => setup.objects[i].id));
    const asked = setup.logic?.physics ?? {};
    this.speeds = asked.speeds ?? [];
    this.pairs = asked.touching ?? [];
    this.reset();
  }

  reset() {
    this.live?.free();
    this.live = new Live(this.R, this.setup.physics);
    this.running = this.setup.physics.auto;
    this.bodies = this.setup.physics.bodies.map(({ object }, i) => {
      const { rest } = this.setup.objects[object];
      // 物理只有位置、方向與縮放；物件有斜切時用這個補回來
      const back = inverse(this.live.pose(i));
      return { object, rest, shear: back ? mul(back, rest) : IDENTITY, driven: rest, carry: null, hidden: false };
    });
    this.chains.length = this.ids.length = this.bodies.length;
  }

  /// 照 `source` 物件再放一個，物件編號 `object`、在積木裡叫 `ids`。
  /// 有 `velocity`（mm/s）時射出去。
  spawn(source, object, ids, offset, velocity) {
    const from = this.bodies.findIndex((b) => b.source === undefined && b.object === source);
    if (from < 0) return;
    const free = this.bodies.findIndex((b) => b.free && b.source === source);
    const i = this.live.spawn(from, offset, free < 0 ? null : free);
    const { rest, shear } = this.bodies[from];
    const at = rest.map((v, k) => (k >= 12 && k < 15 ? v + offset[k - 12] : v));
    this.bodies[i] = { object, source, rest: at, shear, driven: at, carry: null, hidden: false, free: false };
    this.chains[i] = [object];
    this.ids[i] = ids;
    if (velocity) this.live.shoot(i, velocity);
  }

  remove(object) {
    const i = this.bodies.findIndex((b) => !b.free && b.source !== undefined && b.object === object);
    if (i < 0) return;
    this.live.setPresent(i, false);
    this.bodies[i].free = true;
    this.ids[i] = [];
  }

  /// 複製品從原物件一開始的位置移到現在位置的矩陣；沒有物理身體是 null。
  moveOf(object) {
    const i = this.bodies.findIndex((b) => !b.free && b.source !== undefined && b.object === object);
    if (i < 0) return null;
    const source = this.bodies.find((b) => b.source === undefined && b.object === this.bodies[i].source);
    return mul(this.world(i), inverse(source.rest));
  }

  world(i) {
    return mul(this.live.pose(i), this.bodies[i].shear);
  }

  /// 先做積木的指令，再推進一幀；回傳途中碰到的。
  /// `worldOf` 給還沒算物理的位置；`held` 是手抓著的節點的物件；`hidden` 問物件是不是藏起來。
  step(commands, { dt, worldOf, held, hidden }) {
    const before = this.bodies.map((b) => b.driven);
    for (const b of this.bodies) b.driven = b.source === undefined ? worldOf(b.object) : b.rest;
    for (const c of commands) this.command(c);
    this.bodies.forEach((b, i) => {
      if (b.free) return;
      const gone = hidden(b.object);
      if (b.hidden !== gone) {
        b.hidden = gone;
        this.live.setPresent(i, !gone);
      }
      const moving = this.chains[i].includes(held) || farthest(before[i], b.driven) > STILL;
      if (moving) this.carry(i, before[i]);
      else this.letGo(i, dt);
    });
    if (!this.running) return [];
    return this.live.advance(dt).map(([a, b]) =>
      b === GROUND ? { type: 'ground', objects: this.ids[a] } : { type: 'hit', objects: this.ids[a], others: this.ids[b] },
    );
  }

  letGo(i, dt) {
    const b = this.bodies[i];
    if (!b.carry) return;
    b.carry.still += dt;
    const home = farthest(b.driven, b.rest) <= STILL;
    const { homing, still } = b.carry;
    if (homing && !home && still < HOME_WAIT) return;
    b.carry = null;
    this.live.release(i);
    if (homing && home) this.live.putBack(i);
  }

  carry(i, before) {
    const b = this.bodies[i];
    if (!b.carry) {
      const now = this.world(i);
      const back = farthest(before, now) < 1e-3 ? null : inverse(before);
      b.carry = { offset: back ? mul(back, now) : IDENTITY, homing: false };
    }
    b.carry.still = 0;
    const to = mul(b.driven, b.carry.offset);
    // 隱藏中的直接放過去，重新顯示時才不會從舊位置一路撞過來
    if (this.running && !b.hidden) this.live.carry(i, to);
    else this.live.place(i, to);
  }

  command(c) {
    const each = (f) => this.named(c.object).forEach(f);
    const { live } = this;
    if (c.do === 'run') this.running = c.on;
    else if (c.do === 'gravity') live.setGravity([0, 0, (-EARTH * c.percent) / 100]);
    else if (c.do === 'push') each((i) => live.push(i, c.by));
    else if (c.do === 'velocity') each((i) => live.setVelocity(i, live.velocity(i).map((v, k) => (k === c.axis ? c.value : v))));
    else if (c.do === 'body') each((i) => live.setKind(i, c.moves ? 'dynamic' : 'fixed'));
    else if (c.do === 'walk') each((i) => live.walk(i));
    else if (c.do === 'back') {
      each((i) => {
        this.bodies[i].carry = null;
        live.putBack(i);
      });
    } else if (c.do === 'home') this.bodies.forEach((_, i) => this.goHome(i));
  }

  /// 節點還要一點時間才回到原位的，跟著它走到底。
  goHome(i) {
    this.live.putBack(i);
    const b = this.bodies[i];
    const away = farthest(b.driven, b.rest) > STILL;
    b.carry = away ? { offset: IDENTITY, homing: true, still: 0 } : null;
    if (away) this.live.place(i, b.driven);
  }

  named(id) {
    return this.ids.flatMap((ids, i) => (ids.length && called(ids, id) ? [i] : []));
  }

  /// 積木會問到的速度與接觸；群組的速度取平均。
  sensed() {
    const speed = (id) => {
      const list = this.running ? this.named(id) : [];
      const sum = [0, 0, 0];
      for (const i of list) this.live.velocity(i).forEach((v, k) => (sum[k] += v / list.length));
      return sum;
    };
    const touch = ([a, b]) => {
      const others = b === '' ? [GROUND] : this.named(b);
      return this.named(a).some((i) => others.some((j) => i !== j && this.live.touching(i, j)));
    };
    return { speeds: Object.fromEntries(this.speeds.map((id) => [id, speed(id)])), touching: this.pairs.filter(touch) };
  }

  /// 物理移動過的物件 → 世界矩陣；沒動到的不列。
  moved() {
    const out = new Map();
    this.bodies.forEach((b, i) => {
      if (b.source !== undefined) return;
      const world = this.world(i);
      // 單精度，差千分之一 mm 以內當作沒動
      if (farthest(world, b.driven) >= 1e-3) out.set(b.object, world);
    });
    return out;
  }
}
