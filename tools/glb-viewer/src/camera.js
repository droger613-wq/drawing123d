// 鏡頭：開場視角，以及玩家能不能轉動、縮放。
import { MathUtils } from 'three';

/// 正中央正方形的視角（度）→ 畫面上下的視角；直式畫面以寬度為準。和 Rust 的 `shown_fov` 相同。
export function shownFov(fov, aspect) {
  const narrow = Math.min(Math.max(aspect, 0.01), 1);
  return MathUtils.radToDeg(Math.atan(Math.tan(MathUtils.degToRad(fov) / 2) / narrow)) * 2;
}

export class CameraView {
  constructor(setup, camera, controls) {
    this.camera = camera;
    this.controls = controls;
    this.start = setup?.start || null;
    this.turn = !setup?.lockTurn;
    this.zoom = !setup?.lockZoom;
    controls.enableRotate = this.turn;
    controls.enableZoom = this.zoom;
    controls.enablePan = this.zoom;
  }

  /// 玩家完全不能改視角。
  get fixed() {
    return !this.turn && !this.zoom;
  }

  resize(aspect) {
    this.camera.aspect = aspect;
    if (this.start) this.camera.fov = shownFov(this.start.fov, aspect);
    this.camera.updateProjectionMatrix();
  }

  /// 回到開場鏡頭；沒有設定時回傳 false。
  open() {
    if (!this.start) return false;
    this.camera.position.fromArray(this.start.pos);
    this.controls.target.fromArray(this.start.target);
    this.controls.update();
    return true;
  }
}

/// 畫面左上角的操作說明，省略不能做的。
export function helpText(labels, view, action, after) {
  const parts = [action, view.turn && labels.turn, view.zoom && labels.zoom, after].filter(Boolean);
  const text = parts.join(labels.sep);
  return text.charAt(0).toUpperCase() + text.slice(1);
}
