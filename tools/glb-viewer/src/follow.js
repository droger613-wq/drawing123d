// 鏡頭跟著物件走，以及搖桿換成世界方向。和 crates/geom/src/interact/follow.rs 算法相同，
// 兩邊讀同一份案例（test/follow-cases.json）。這裡的座標 Z 朝上，長度單位不限。

const START = 0.8;
const CATCH = 10;
const TURN = 2.5;
const SPIN = 2;
const LAG = 0.15;
const STILL = 0.03;
const LEVEL = 0.26;
const PITCH = { behind: 25, side: 10, top: 89.5, first: 0 };

/// [距離, 方位角, 仰角]；正上方沒有方位角。
function around({ pos, target }) {
  const [x, y, z] = pos.map((v, i) => v - target[i]);
  const flat = Math.hypot(x, y);
  const r = Math.hypot(flat, z);
  return [r, flat > r * 1e-6 ? Math.atan2(y, x) : null, Math.atan2(z, flat)];
}

const wrap = (a) => a - 2 * Math.PI * Math.round(a / (2 * Math.PI));

class Ease {
  constructor(from, to, secs, elapsed = 0) {
    Object.assign(this, { from, to, secs, elapsed });
  }

  step(dt) {
    this.elapsed += dt;
    this.done = this.elapsed >= this.secs - 1e-6;
    if (this.done) return this.to;
    const k = Math.min(Math.max(this.elapsed / this.secs, 0), 1);
    return this.from + (this.to - this.from) * k * k * (3 - 2 * k);
  }
}

export class Follow {
  /// 第一人稱（first）的 `reach` 大約是物件的高度，之後 `step` 的 `center` 給眼睛的位置。
  constructor(side, reach = 0) {
    this.side = side;
    this.reach = reach;
    this.fresh = true;
    this.last = null;
    this.az = -Math.PI / 2;
    this.eases = {};
  }

  zoom(now, times, secs, late) {
    const [from] = around(now);
    this.eases.dist = new Ease(from, from / times, secs, late);
  }

  /// 這一項正在變化時的值，沒有就是 `other`。
  ease(name, dt, other) {
    const e = this.eases[name];
    if (!e) return other;
    const v = e.step(dt);
    if (e.done) delete this.eases[name];
    return v;
  }

  /// `now` 是目前的視角（含玩家剛做的轉動），`center` 是物件現在的中心。
  step(now, center, dt) {
    if (this.side === 'first') return this.lookOut(now, center, dt);
    let [r, az, pitch] = around(now);
    az ??= this.az;
    const away = center.map((v, i) => v - now.target[i]);
    const far = Math.hypot(...away);
    if (this.fresh) {
      this.fresh = false;
      // 2D 的側面是平視
      const to = now.flat && this.side === 'side' ? 0 : PITCH[this.side];
      if (to !== undefined) this.eases.pitch = new Ease(pitch, (to * Math.PI) / 180, START);
      this.eases.gap = new Ease(far, 0, START);
    }
    r = this.ease('dist', dt, r);
    pitch = this.ease('pitch', dt, pitch);
    if (this.last && dt > 0) {
      const [dx, dy] = [center[0] - this.last[0], center[1] - this.last[1]];
      if (Math.hypot(dx, dy) > r * STILL * dt) {
        const by = this.turn(Math.atan2(dy, dx), az) * (1 - Math.exp(-dt * TURN));
        az += Math.min(Math.max(by, -SPIN * dt), SPIN * dt);
      }
    }
    this.last = center;
    this.az = az;
    let rest = Math.exp(-dt * CATCH);
    const limit = r * LAG + this.ease('gap', dt, 0);
    if (far * rest > limit) rest = limit / far;
    const target = center.map((v, i) => v - away[i] * rest);
    const back = offset(r, az, pitch);
    return { ...now, pos: target.map((v, i) => v + back[i]), target };
  }

  /// 鏡頭釘在眼睛上，方向由玩家轉。
  lookOut(now, eye, dt) {
    const [, az, pitch] = around(now);
    this.az = az ?? this.az;
    if (this.fresh) {
      this.fresh = false;
      this.from = now.pos.map((v, i) => v - eye[i]);
      this.eases.pitch = new Ease(pitch, 0, START);
      this.eases.gap = new Ease(1, 0, START);
    }
    const back = offset(this.reach, this.az, this.ease('pitch', dt, pitch));
    const k = this.ease('gap', dt, 0);
    const pos = eye.map((v, i) => v + this.from[i] * k);
    return { ...now, pos, target: pos.map((v, i) => v - back[i]) };
  }

  turn(heading, az) {
    if (this.side === 'behind') return wrap(heading + Math.PI - az);
    if (this.side !== 'side') return 0;
    const near = wrap(heading + Math.PI / 2 - az);
    return Math.abs(near) > Math.PI / 2 ? wrap(near + Math.PI) : near;
  }
}

/// 離開第一人稱：退到原來 `back` 的距離與仰角，方向留著，物件回到畫面中間。
export function stepBack(now, back) {
  const [r, , pitch] = around(back);
  const away = offset(r, around(now)[1] ?? -Math.PI / 2, pitch);
  return { ...back, pos: now.pos.map((v, i) => v + away[i]), target: now.pos };
}

/// 距離、方位角、仰角 → 從看著的位置到鏡頭。
function offset(r, az, pitch) {
  const flat = r * Math.cos(pitch);
  return [flat * Math.cos(az), flat * Math.sin(az), r * Math.sin(pitch)];
}

/// 搖桿的 [右, 上] 換成世界的 [X, Y]：往上推就是往畫面深處走。
/// 2D 從旁邊看時看不出深度，只留左右。
export function stickOnGround(now, [right, push]) {
  const [, angle, pitch] = around(now);
  const az = angle ?? -Math.PI / 2;
  const up = now.flat && Math.abs(pitch) < LEVEL ? 0 : push;
  const [sin, cos] = [Math.sin(az), Math.cos(az)];
  return [-sin * right - cos * up, cos * right - sin * up];
}
