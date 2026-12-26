// 從旁邊掠過的不互相推。對應 crates/sim/src/physics/passing.rs；改一邊要一起改另一邊。
// 引擎會先算還差約 20 mm 的接觸，邊角對邊角時把路過的也當成迎面撞上。
// 每一步前先看照現在的動法會不會碰到，不會的那一對這一步不施力。

/// 引擎會先算接觸的最遠距離（m），多留一點。
export const REACH = 0.03;
/// 一步裡相對移動不到這麼多（m）的不必看，推不動。
const SLOW = 0.00005;
/// 轉動時每移動這麼多（m）看一次。
const STRIDE = 0.003;

const add = (a, b, k) => ({ x: a.x + b.x * k, y: a.y + b.y * k, z: a.z + b.z * k });
const length = (a) => Math.hypot(a.x, a.y, a.z);

/// 走 dt 秒後的姿態。
function after(rb, v, w, dt) {
  const [q, turn] = [rb.rotation(), length(w) * dt];
  if (turn < 1e-6) return [add(rb.translation(), v, dt), q];
  const k = Math.sin(turn / 2) / length(w);
  const d = { x: w.x * k, y: w.y * k, z: w.z * k, w: Math.cos(turn / 2) };
  const to = {
    x: d.w * q.x + d.x * q.w + d.y * q.z - d.z * q.y,
    y: d.w * q.y - d.x * q.z + d.y * q.w + d.z * q.x,
    z: d.w * q.z + d.x * q.y - d.y * q.x + d.z * q.w,
    w: d.w * q.w - d.x * q.x - d.y * q.y - d.z * q.z,
  };
  // 繞重心轉，原點跟著繞
  const com = rb.worldCom();
  const arm = add(rb.translation(), com, -1);
  const c = (a, b) => ({ x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x });
  const t = c(d, arm);
  const swung = add(add(arm, t, 2 * d.w), c(d, t), 2);
  return [add(add(com, v, dt), swung, 1), to];
}

export class Passing {
  constructor(R, world) {
    this.R = R;
    this.world = world;
    this.skip = new Set();
    const { EMPTY, COMPUTE_IMPULSE } = R.SolverFlags;
    this.hooks = {
      filterContactPair: (a, b) => (this.skip.has(this.key(a, b)) ? EMPTY : COMPUTE_IMPULSE),
      filterIntersectionPair: () => true,
    };
  }

  key(a, b) {
    return a < b ? `${a} ${b}` : `${b} ${a}`;
  }

  /// `pairs` 是引擎列為接觸的每一對 collider；`gap` 內算貼著（m）。
  update(pairs, gap) {
    this.skip.clear();
    for (const [a, b] of pairs) if (this.passes(a, b, gap)) this.skip.add(this.key(a.handle, b.handle));
  }

  /// 這一步的速度（在 `at` 這一點）與角速度。
  motion(rb, at) {
    const { timestep: dt, gravity } = this.world;
    if (rb.isFixed()) return [{ x: 0, y: 0, z: 0 }, { x: 0, y: 0, z: 0 }];
    const v = rb.velocityAtPoint(at);
    return [rb.isDynamic() ? add(v, gravity, rb.gravityScale() * dt) : v, rb.angvel()];
  }

  passes(a, b, gap) {
    const { timestep: dt } = this.world;
    const [one, two] = [a.parent(), b.parent()];
    if ((one.isFixed() || one.isSleeping()) && (two.isFixed() || two.isSleeping())) return false;
    const c = a.contactCollider(b, REACH);
    if (!c || c.distance <= gap) return false;
    const [[v, spin], [w, turn]] = [this.motion(one, c.point1), this.motion(two, c.point2)];
    const moved = length(add(v, w, -1)) * dt;
    if (moved < SLOW) return false;
    if (length(spin) + length(turn) === 0) return !a.castCollider(v, b, w, gap, dt, true);
    // 轉動時各點速度不同，沿路取幾個位置看
    const [p, q] = [this.motion(one, one.worldCom())[0], this.motion(two, two.worldCom())[0]];
    const count = Math.min(Math.ceil(moved / STRIDE), 6);
    for (let k = 1; k <= count; k++) {
      const t = (dt * k) / count;
      if (a.shape.contactShape(...after(one, p, spin, t), b.shape, ...after(two, q, turn, t), gap)) return false;
    }
    return true;
  }
}
