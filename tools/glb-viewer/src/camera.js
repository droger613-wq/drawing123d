// 鏡頭：開場視角，以及玩家能不能轉動、縮放。
import { MathUtils, Vector3 } from 'three';
import { Follow, stepBack, stickOnGround } from './follow.js';

/// 正中央正方形的視角（度）→ 畫面上下的視角；直式畫面以寬度為準。和 Rust 的 `shown_fov` 相同。
export function shownFov(fov, aspect) {
  const narrow = Math.min(Math.max(aspect, 0.01), 1);
  return MathUtils.radToDeg(Math.atan(Math.tan(MathUtils.degToRad(fov) / 2) / narrow)) * 2;
}

/// 檢視器的 Y 朝上與跟隨計算的 Z 朝上互換。
const M_TO_MM = 1000;
const toZ = ([x, y, z]) => [x, -z, y];
const toY = ([x, y, z]) => [x, z, -y];
const swap = (p, f) => ({ ...p, pos: f(p.pos), target: f(p.target) });

/// 一次拉近拉遠的範圍，和桌面版相同。
const ZOOM = [0.1, 10];
/// 鏡頭和看著的位置至少離這麼遠（公尺）。
const NEAREST = 1e-5;
/// 第一人稱的視角（度）；眼睛在物件中心往上，占高度的比例。
const EYE_FOV = 55;
const EYE = 0.4;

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
  // 兩種投影在看著的位置一樣大，途中用立體，到了才換成 2D
  return { pos, target, fov: mix(from.fov, to.fov), flat: !!from.flat && !!to.flat, roll: mix(from.roll ?? 0, to.roll ?? 0) };
}

/// 錄下的移動第 `secs` 秒的 `[秒, 位置 xyz, 看著的位置 xyz, 傾斜]`；和 Rust 的 `CameraPath::at` 相同。
export function along(frames, secs) {
  const after = frames.findIndex((f) => f[0] > secs);
  const b = frames[after < 0 ? frames.length - 1 : after];
  const a = frames[after < 0 ? frames.length - 1 : Math.max(after - 1, 0)];
  const k = b[0] > a[0] ? Math.min(Math.max((secs - a[0]) / (b[0] - a[0]), 0), 1) : 1;
  return a.map((v, i) => v + (b[i] - v) * k);
}

/// 物件外框 → 眼睛的位置與物件的高度。
export function eyeOf(box) {
  const [x, y, z] = box.getCenter(new Vector3()).toArray();
  const height = box.max.y - box.min.y;
  return { eye: [x, y + height * EYE, z], height };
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
    /// 正在跟的物件：`{ object, by }`
    this.follow = null;
    /// 第一人稱：`{ object, back }`，`back` 是離開時要退回的視角
    this.eyes = null;
    /// 播放中的錄製：`{ shot, secs }`
    this.playback = null;
    /// 錄的時候從它的眼睛看出去：`{ object, height }`；播完後鏡頭還在它裡面時也不畫它
    this.inside = null;
    /// 錄製推著走的物件現在移開多遠；播完留在最後的位置，再播一次才從頭來
    this.shifts = new Map();
    this.roll = this.start?.roll ?? 0;
    /// 正中央正方形的視角；null 表示用檢視器原本的
    this.fov = this.start?.fov ?? null;
    this.setFlat(this.start?.flat);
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

  /// 2D：正交投影，遠近一樣大。鏡頭物件不換，縮放、平移照舊用視距算。
  setFlat(flat) {
    this.flat = !!flat;
    if (!flat) this.camera.updateProjectionMatrix();
  }

  /// 第一人稱（含播放中的）時扮演的物件。
  get me() {
    return this.eyes?.object ?? this.inside?.object;
  }

  /// 左右傾斜；controls 每次更新都會擺正，所以畫圖與點選前再轉一次。
  tilt() {
    if (!this.roll) return;
    this.camera.lookAt(this.controls.target);
    this.camera.rotateZ(MathUtils.degToRad(-this.roll));
  }

  /// 畫圖與點選前呼叫；2D 的大小跟著視距變。`reach` 是模型多大（公尺）。
  project(reach = 0) {
    this.tilt();
    if (!this.flat) return;
    const { camera } = this;
    const dist = camera.position.distanceTo(this.controls.target);
    const h = Math.max(dist, 1e-6) * Math.tan(MathUtils.degToRad(camera.fov) / 2);
    const w = h * camera.aspect;
    // 鏡頭後面的東西也看得到
    const far = reach * 2 + dist * 10;
    camera.projectionMatrix.makeOrthographic(-w, w, h, -h, -far, far, camera.coordinateSystem);
    camera.projectionMatrixInverse.copy(camera.projectionMatrix).invert();
  }

  /// 畫面上的一點（-1 到 1）射進去的線。
  aim(at, raycaster, reach) {
    this.tilt();
    this.camera.updateMatrixWorld();
    this.project(reach);
    raycaster.setFromCamera(at, this.camera);
    if (!this.flat) return;
    raycaster.ray.origin.set(at.x, at.y, -1).unproject(this.camera);
    this.camera.getWorldDirection(raycaster.ray.direction);
  }

  /// 回到開場鏡頭，錄了移動的從頭播放；沒有設定時回傳 false。
  open() {
    if (!this.start) return false;
    this.halt();
    if (this.start.frames) this.playback = { shot: this.start, secs: 0 };
    this.roll = this.start.roll ?? 0;
    this.fov = this.start.fov;
    this.setFlat(this.start.flat);
    this.resize(this.camera.aspect);
    this.camera.position.fromArray(this.start.pos);
    this.controls.target.fromArray(this.start.target);
    this.controls.update();
    return true;
  }

  // ---------- 解說 ----------

  /// 移到 `shot` 的起點；`secs` 是 0 時直接到。
  glide(shot, secs) {
    const from = this.pose();
    this.halt();
    this.shifts.clear();
    if (secs > 0) this.moving = { from, to: shot, orbit: true, secs, elapsed: 0 };
    else {
      this.see(shot.fov, shot.flat);
      this.place(shot);
    }
  }

  /// 從頭播放錄下的移動。
  play(shot) {
    this.halt();
    this.playback = { shot, secs: 0 };
  }

  // ---------- 積木移動鏡頭 ----------

  /// 錄製推著走的物件這一幀移開多遠（物件 → 模型座標 mm）。每一幀算物件的姿態前呼叫，`dt` 和接著的 `run` 相同。
  carry(dt) {
    const p = this.playback;
    const about = p?.shot.about;
    if (about?.carry) {
      const f = along(p.shot.frames, p.secs + dt);
      const k = about.first ? 1 : 4;
      this.shifts.set(about.object, about.at.map((v, i) => f[k + i] - v));
    }
    return new Map([...this.shifts].map(([object, by]) => [object, toZ(by).map((v) => v * M_TO_MM)]));
  }

  /// 每一幀：走完進行中的移動，再做積木新交代的事。`scene.shot(id)` 查存下的鏡頭，
  /// `scene.center(object)` 是物件現在的中心；回傳限制有沒有改變。
  run(orders, dt, scene) {
    this.advance(dt);
    this.playOn(dt, scene);
    let locks = false;
    for (const o of orders) {
      this.touched = true;
      if (o.do === 'player') {
        this.allow(o.what === 'turn' ? o.on : this.turn, o.what === 'zoom' ? o.on : this.zoom);
        locks = true;
      } else if (o.do === 'follow') {
        if (o.side === 'first') this.lookOut(o.object, scene);
        else {
          this.leave();
          this.halt();
          this.roll = 0;
          this.follow = { object: o.object, by: new Follow(o.side) };
        }
      } else if (o.do === 'stay') {
        this.leave();
        this.follow = null;
        this.playback = null;
      } else if (o.do === 'play' && scene.shot(o.shot)?.frames) {
        this.halt();
        this.playback = { shot: scene.shot(o.shot), secs: o.late };
        this.playOn(0, scene);
      } else this.go(o, scene);
    }
    this.chase(dt, scene);
    this.stepOut(scene);
    return locks;
  }

  /// 換別的動法之前，原來的都停下來。
  halt() {
    this.moving = null;
    this.follow = null;
    this.eyes = null;
    this.playback = null;
    this.inside = null;
  }

  /// 播放錄下的移動；以物件為主錄的，物件在哪裡就跟到哪裡。
  playOn(dt, scene) {
    const p = this.playback;
    if (!p) return;
    p.secs += dt;
    const { frames, about, fov, flat } = p.shot;
    let at = null;
    if (about?.first) {
      const box = scene.box(about.object);
      at = box?.eye;
      this.inside ??= box && { object: about.object, height: box.height };
    } else if (about) at = scene.center(about.object);
    const f = along(frames, p.secs);
    // 錄製自己推的那一段已經在取樣裡，不能再算一次
    const pushed = (about?.carry && this.shifts.get(about.object)) || [0, 0, 0];
    const point = (k) => [0, 1, 2].map((i) => f[k + i] + (at ? at[i] - pushed[i] - about.at[i] : 0));
    this.see(fov, flat);
    this.place({ pos: point(1), target: point(4), roll: f[7] });
    if (p.secs >= frames.at(-1)[0] - 1e-6) this.playback = null;
  }

  /// 播完之後離開了主角，就把它畫回來。
  stepOut(scene) {
    if (!this.inside || this.playback) return;
    const eye = scene.box(this.inside.object)?.eye;
    if (!eye || Math.hypot(...eye.map((v, i) => v - this.camera.position.getComponent(i))) > this.inside.height) this.inside = null;
  }

  /// 跟著物件走一幀；物件刪掉了就停在原地。
  chase(dt, scene) {
    const center = this.follow && (this.eyes ? scene.box(this.follow.object)?.eye : scene.center(this.follow.object));
    if (center) this.place(swap(this.follow.by.step(swap(this.pose(), toZ), toZ(center), dt), toY));
  }

  /// 從物件的眼睛看出去；物件本身先不畫，才不會擋住。
  lookOut(object, scene) {
    const box = scene.box(object);
    if (!box) return;
    const back = this.eyes?.back ?? { ...this.pose(), roll: 0 };
    this.halt();
    this.roll = 0;
    this.eyes = { object, back };
    this.follow = { object, by: new Follow('first', box.height) };
    this.see(EYE_FOV, false);
  }

  /// 離開第一人稱，退回看得到物件的距離。
  leave() {
    if (!this.eyes) return;
    const to = swap(stepBack(swap(this.pose(), toZ), swap(this.eyes.back, toZ)), toY);
    this.eyes = null;
    this.see(to.fov, to.flat);
    this.place(to);
  }

  see(fov, flat) {
    this.fov = fov;
    this.setFlat(flat);
    this.resize(this.camera.aspect);
  }

  /// 往鏡頭方向射要用的眼睛位置與方向（模型座標）；`at` 不是自己時沒有眼睛，從它的中心射。
  sight(at) {
    const { pos, target } = swap(this.pose(), toZ);
    const d = target.map((v, k) => v - pos[k]);
    const n = Math.hypot(...d);
    return { eye: this.me === at.replace(/!$/, '') ? pos.map((v) => v * M_TO_MM) : null, dir: n > 0 ? d.map((v) => v / n) : [0, 1, 0] };
  }

  /// 搖桿的 [右, 上] 照現在的視角換成物件座標的 [X, Y]。
  ground(stick) {
    return stickOnGround(swap(this.pose(), toZ), stick);
  }

  pose() {
    const { camera } = this;
    const narrow = Math.min(Math.max(camera.aspect, 0.01), 1);
    const square = MathUtils.radToDeg(Math.atan(Math.tan(MathUtils.degToRad(camera.fov) / 2) * narrow)) * 2;
    return { pos: camera.position.toArray(), target: this.controls.target.toArray(), fov: this.fov ?? square, flat: this.flat, roll: this.roll };
  }

  go(order, scene) {
    if (order.do === 'look') this.leave();
    if (order.do === 'zoom' && this.eyes) return;
    const from = this.pose();
    let to = null;
    if (order.do === 'shot' || order.do === 'play') to = scene.shot(order.shot);
    else if (order.do === 'look') {
      const target = scene.center(order.object);
      if (target) to = { ...from, target };
    } else if (order.do === 'zoom') {
      const times = Math.min(Math.max(order.times, ZOOM[0]), ZOOM[1]);
      if (this.follow) {
        this.follow.by.zoom(from, times, order.secs, order.late);
        return;
      }
      to = { ...from, pos: from.pos.map((v, i) => from.target[i] + (v - from.target[i]) / times) };
    }
    if (!to || Math.hypot(...to.pos.map((v, i) => v - to.target[i])) <= NEAREST) return;
    this.halt();
    this.moving = { from, to, orbit: order.do !== 'look' && order.do !== 'zoom', secs: order.secs, elapsed: order.late };
    this.advance(0);
  }

  advance(dt) {
    const m = this.moving;
    if (!m) return;
    m.elapsed += dt;
    const done = m.elapsed >= m.secs - 1e-6;
    const now = blend(m.from, m.to, done ? 1 : m.elapsed / m.secs, m.orbit);
    if (done) this.moving = null;
    this.see(now.fov, now.flat);
    this.place(now);
  }

  place({ pos, target, roll }) {
    this.roll = roll ?? 0;
    this.camera.position.fromArray(pos);
    this.controls.target.fromArray(target);
  }

  /// 重新開始：積木動過鏡頭才回到開場，玩家自己轉的不打斷。`fit` 是沒有開場鏡頭時的對準；
  /// `replay` 是開場錄了移動的話從頭再播。
  restart(fit, replay) {
    if (!this.touched && !(replay && this.start?.frames)) return false;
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
