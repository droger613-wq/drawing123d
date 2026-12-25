// 在檢視器裡直接拖動有節點的物件（滑鼠、觸控、觸控筆）。
import { Raycaster, Vector2 } from 'three';
import { Linkage, inverse, mul } from './interact.js';

const M_TO_MM = 1000;
const GLOW = 0x2f7fe0;
const HINT_MS = 1600;
/// 三角形太多時不做滑鼠移過的提示，避免畫面變慢；拖動不受影響。
const HOVER_MAX_TRIANGLES = 400000;

/// glTF（公尺、Y 朝上）→ 模型（mm、Z 朝上）。
const toModel = (v, k) => [v.x * k, -v.z * k, v.y * k];

/// 模型的局部矩陣 → glTF 的局部矩陣，同 geom::glb 的 to_gltf_matrix。
export function toGltf(m) {
  const map = (i, k) => [m[i] * k, m[i + 2] * k, -m[i + 1] * k];
  return [...map(0, 1), 0, ...map(8, 1), 0, ...map(4, -1), 0, ...map(12, 1 / M_TO_MM), 1];
}

export class DragMode {
  /// `objectOf(three 物件)` 回傳它在 `setup.objects` 的編號。
  constructor({ setup, gltf, camera, canvas, controls, onChange }) {
    this.linkage = new Linkage(setup);
    this.values = this.linkage.home();
    this.camera = camera;
    this.canvas = canvas;
    this.controls = controls;
    this.onChange = onChange;
    this.active = false;
    this.pointers = new Set();
    this.drag = null;
    this.hover = null;
    this.lit = -1;
    this.raycaster = new Raycaster();
    this.mapObjects(setup, gltf);
    this.listen();
  }

  mapObjects(setup, gltf) {
    const byGlb = new Map();
    setup.objects.forEach((o, i) => {
      if (o.glb != null) byGlb.set(o.glb, i);
    });
    this.three = new Array(setup.objects.length).fill(null);
    this.meshes = [];
    /// 三維網格 → 拖它會動的節點
    this.nodeOf = new Map();
    let triangles = 0;
    const walk = (o, object) => {
      const link = gltf.parser.associations.get(o);
      const own = link && link.nodes !== undefined ? byGlb.get(link.nodes) : undefined;
      if (own !== undefined && !this.three[own]) {
        this.three[own] = o;
        object = own;
      }
      if (o.isMesh) {
        this.meshes.push(o);
        const g = o.geometry;
        triangles += (g.index ? g.index.count : g.attributes.position.count) / 3;
        const node = object === undefined ? -1 : this.linkage.draggable(object);
        if (node >= 0) {
          this.nodeOf.set(o, node);
          // 材質可能與不能動的物件共用，各自一份才能單獨亮起
          o.material = o.material.clone();
        }
      }
      for (const c of o.children) walk(c, object);
    };
    walk(gltf.scene, undefined);
    this.canHover = triangles <= HOVER_MAX_TRIANGLES;
  }

  /// 進入或離開拖動模式；離開時由呼叫端還原模型的靜止姿態。
  setActive(on) {
    if (on === this.active) return;
    this.active = on;
    this.release();
    this.flashUntil = 0;
    this.lit = -2;
    this.glow(-1);
    for (const n of this.linkage.nodes) {
      const o = this.three[n.object];
      if (o) o.matrixAutoUpdate = !on;
    }
    if (on) {
      this.apply();
      this.flash();
    }
  }

  /// 一開始讓能動的物件亮一下；手機沒有滑鼠移過的提示。
  flash() {
    for (const mesh of this.nodeOf.keys()) this.light(mesh, true);
    this.flashUntil = performance.now() + HINT_MS;
  }

  apply() {
    for (const p of this.linkage.poses(this.values)) {
      const o = this.three[p.object];
      const back = o && inverse(p.parent);
      if (!back) continue;
      o.matrix.fromArray(toGltf(mul(back, p.world)));
      o.matrixWorldNeedsUpdate = true;
    }
    this.onChange(this.moved());
  }

  moved() {
    return this.linkage.nodes.some((n, i) => n.value.some((v, k) => v !== this.values[i][k]));
  }

  home() {
    this.values = this.linkage.home();
    this.apply();
  }

  setValues(node, values) {
    this.values[node] = values.slice();
    this.apply();
  }

  // ---------- 亮起提示 ----------

  light(mesh, on) {
    const m = mesh.material;
    if (!m.emissive) return;
    m.userData.d123Rest ??= [m.emissive.getHex(), m.emissiveIntensity];
    m.emissive.setHex(on ? GLOW : m.userData.d123Rest[0]);
    m.emissiveIntensity = on ? 0.35 : m.userData.d123Rest[1];
  }

  glow(node) {
    if (node === this.lit) return;
    this.lit = node;
    for (const [mesh, n] of this.nodeOf) this.light(mesh, n === node);
    this.canvas.style.cursor = node < 0 ? '' : 'grab';
  }

  /// 每幀一次。
  tick(now) {
    if (!this.active) return;
    if (this.flashUntil && now > this.flashUntil) {
      this.flashUntil = 0;
      for (const [mesh, n] of this.nodeOf) this.light(mesh, n === this.lit);
    }
    if (this.hover && !this.drag) {
      const hit = this.pick(this.hover);
      this.hover = null;
      this.glow(hit ? hit.node : -1);
    }
  }

  // ---------- 指標 ----------

  ray(e) {
    const r = this.canvas.getBoundingClientRect();
    const at = new Vector2(((e.clientX - r.left) / r.width) * 2 - 1, 1 - ((e.clientY - r.top) / r.height) * 2);
    this.camera.updateMatrixWorld();
    this.raycaster.setFromCamera(at, this.camera);
    const { origin, direction } = this.raycaster.ray;
    return { orig: toModel(origin, M_TO_MM), dir: toModel(direction, 1) };
  }

  /// 指標下最前面的物件；它不能動時回 null。
  pick(e) {
    this.ray(e);
    const hit = this.raycaster.intersectObjects(this.meshes, false)[0];
    const node = hit && this.nodeOf.get(hit.object);
    return node === undefined ? null : { node, at: toModel(hit.point, M_TO_MM) };
  }

  /// 捕獲階段先處理：拖動物件時不讓視角控制收到事件。
  listen() {
    const on = (type, f) => this.canvas.addEventListener(type, f, { capture: true });
    on('pointerdown', (e) => this.down(e));
    on('pointermove', (e) => this.move(e));
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) on(type, (e) => this.up(e));
    on('pointerleave', () => {
      this.hover = null;
      if (this.active && !this.drag) this.glow(-1);
    });
  }

  down(e) {
    if (this.drag) {
      // 拖動中的第二根手指不轉視角
      e.stopImmediatePropagation();
      return;
    }
    this.pointers.add(e.pointerId);
    if (!this.active || e.button !== 0 || this.pointers.size > 1) return;
    const hit = this.pick(e);
    if (!hit) return;
    e.stopImmediatePropagation();
    e.preventDefault();
    this.canvas.setPointerCapture(e.pointerId);
    this.controls.enabled = false;
    this.drag = { id: e.pointerId, grab: this.linkage.grab(hit.node, this.values, hit.at) };
    this.flashUntil = 0;
    this.lit = -2;
    this.glow(hit.node);
    this.canvas.style.cursor = 'grabbing';
  }

  move(e) {
    if (!this.drag) {
      if (this.active && this.canHover && e.pointerType === 'mouse' && e.buttons === 0) this.hover = e;
      return;
    }
    e.stopImmediatePropagation();
    if (e.pointerId !== this.drag.id) return;
    const { grab } = this.drag;
    this.setValues(grab.node, this.linkage.drag(grab, this.ray(e), this.values[grab.node]));
  }

  up(e) {
    this.pointers.delete(e.pointerId);
    if (!this.drag) return;
    e.stopImmediatePropagation();
    if (e.pointerId !== this.drag.id) return;
    this.release();
    if (e.pointerType === 'mouse') this.canvas.style.cursor = 'grab';
    else this.glow(-1);
  }

  release() {
    this.drag = null;
    this.controls.enabled = true;
  }
}
