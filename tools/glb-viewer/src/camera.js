// 鏡頭：開場視角，以及玩家能不能轉動、縮放。
import { MathUtils } from 'three';

/// 正中央正方形的視角（度）→ 畫面上下的視角；直式畫面以寬度為準。和 Rust 的 `shown_fov` 相同。
export function shownFov(fov, aspect) {
  const narrow = Math.min(Math.max(aspect, 0.01), 1);
  return MathUtils.radToDeg(Math.atan(Math.tan(MathUtils.degToRad(fov) / 2) / narrow)) * 2;
}

/// 一次拉近拉遠的範圍，和桌面版相同。
const ZOOM = [0.1, 10];
/// 鏡頭和看著的位置至少離這麼遠（公尺）。
const NEAREST = 1e-5;

/// 鏡頭相對看著位置的 [距離, 方位角, 仰角]；Y 朝上，方位角和模型的 Z 朝上一致。
function around(p) {
  const [x, y, z] = p.pos.map((v, i) => v - p.target[i]);
  const flat = Math.hypot(x, z);
  const r = Math.hypot(flat, y);
  return [r, flat > r * 1e-6 ? Math.atan2(-z, x) : null, Math.atan2(y, flat)];
}

/// 一段移動中的視角，`k` 是 0 到 1。和 Rust 的 `CameraMove::now` 算法相同。
export function blend(from, to, k, orbit) {
  if (k >= 1) return to;
  const t = Math.max(k, 0);
  const e = t * t * (3 - 2 * t);
  const mix = (a, b) => a + (b - a) * e;
  const target = from.target.map((v, i) => mix(v, to.target[i]));
  let pos = from.pos.map((v, i) => mix(v, to.pos[i]));
  if (orbit) {
    const [r0, az0, el0] = around(from);
    const [r1, az1, el1] = around(to);
    // 正上方沒有方位角，用另一頭的
    const [a, b] = [az0 ?? az1 ?? 0, az1 ?? az0 ?? 0];
    const az = a + (b - a - 2 * Math.PI * Math.round((b - a) / (2 * Math.PI))) * e;
    const [r, el] = [mix(r0, r1), mix(el0, el1)];
    pos = [target[0] + r * Math.cos(el) * Math.cos(az), target[1] + r * Math.sin(el), target[2] - r * Math.cos(el) * Math.sin(az)];
  }
  return { pos, target, fov: mix(from.fov, to.fov) };
}

export class CameraView {
  constructor(setup, camera, controls) {
    this.setup = setup;
    this.camera = camera;
    this.controls = controls;
    this.start = setup?.start || null;
    this.baseFov = camera.fov;
    /// 積木動過鏡頭，重新開始時要還原
    this.touched = false;
    this.reset();
  }

  /// 回到匯出時設定的限制與視角大小。
  reset() {
    this.moving = null;
    /// 正中央正方形的視角；null 表示用檢視器原本的
    this.fov = this.start?.fov ?? null;
    this.allow(!this.setup?.lockTurn, !this.setup?.lockZoom);
  }

  allow(turn, zoom) {
    this.turn = turn;
    this.zoom = zoom;
    this.controls.enableRotate = turn;
    this.controls.enableZoom = zoom;
    this.controls.enablePan = zoom;
  }

  /// 玩家完全不能改視角。
  get fixed() {
    return !this.turn && !this.zoom;
  }

  resize(aspect) {
    this.camera.aspect = aspect;
    if (this.fov != null) this.camera.fov = shownFov(this.fov, aspect);
    this.camera.updateProjectionMatrix();
  }

  /// 回到開場鏡頭；沒有設定時回傳 false。
  open() {
    if (!this.start) return false;
    this.moving = null;
    this.fov = this.start.fov;
    this.resize(this.camera.aspect);
    this.camera.position.fromArray(this.start.pos);
    this.controls.target.fromArray(this.start.target);
    this.controls.update();
    return true;
  }

  // ---------- 積木移動鏡頭 ----------

  /// 每一幀：走完進行中的移動，再做積木新交代的事。`scene.shot(id)` 查存下的鏡頭，
  /// `scene.center(object)` 是物件現在的中心；回傳限制有沒有改變。
  run(orders, dt, scene) {
    this.advance(dt);
    let locks = false;
    for (const o of orders) {
      this.touched = true;
      if (o.do === 'player') {
        this.allow(o.what === 'turn' ? o.on : this.turn, o.what === 'zoom' ? o.on : this.zoom);
        locks = true;
      } else this.go(o, scene);
    }
    return locks;
  }

  pose() {
    const { camera } = this;
    const narrow = Math.min(Math.max(camera.aspect, 0.01), 1);
    const square = MathUtils.radToDeg(Math.atan(Math.tan(MathUtils.degToRad(camera.fov) / 2) * narrow)) * 2;
    return { pos: camera.position.toArray(), target: this.controls.target.toArray(), fov: this.fov ?? square };
  }

  go(order, scene) {
    const from = this.pose();
    let to = null;
    if (order.do === 'shot') to = scene.shot(order.shot);
    else if (order.do === 'look') {
      const target = scene.center(order.object);
      if (target) to = { ...from, target };
    } else if (order.do === 'zoom') {
      const times = Math.min(Math.max(order.times, ZOOM[0]), ZOOM[1]);
      to = { ...from, pos: from.pos.map((v, i) => from.target[i] + (v - from.target[i]) / times) };
    }
    if (!to || Math.hypot(...to.pos.map((v, i) => v - to.target[i])) <= NEAREST) return;
    this.moving = { from, to, orbit: order.do === 'shot', secs: order.secs, elapsed: order.late };
    this.advance(0);
  }

  advance(dt) {
    const m = this.moving;
    if (!m) return;
    m.elapsed += dt;
    const done = m.elapsed >= m.secs - 1e-6;
    const now = blend(m.from, m.to, done ? 1 : m.elapsed / m.secs, m.orbit);
    if (done) this.moving = null;
    this.fov = now.fov;
    this.resize(this.camera.aspect);
    this.camera.position.fromArray(now.pos);
    this.controls.target.fromArray(now.target);
  }

  /// 重新開始：積木動過鏡頭才回到開場，玩家自己轉的不打斷。`fit` 是沒有開場鏡頭時的對準。
  restart(fit) {
    if (!this.touched) return false;
    this.touched = false;
    this.reset();
    if (!this.open()) {
      this.camera.fov = this.baseFov;
      this.camera.updateProjectionMatrix();
      fit();
    }
    return true;
  }
}

/// 畫面左上角的操作說明，省略不能做的。
export function helpText(labels, view, action, after) {
  const parts = [action, view.turn && labels.turn, view.zoom && labels.zoom, after].filter(Boolean);
  const text = parts.join(labels.sep);
  return text.charAt(0).toUpperCase() + text.slice(1);
}
