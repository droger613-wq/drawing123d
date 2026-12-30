// 在檢視器裡直接拖動有節點的物件（滑鼠、觸控、觸控筆）。
import { Raycaster, Vector2 } from 'three';
import { Linkage, inverse, mul } from './interact.js';

const M_TO_MM = 1000;
const GLOW = 0x2f7fe0;
const HINT_MS = 1600;
/// 按下後移動超過這麼多像素才算拖動，否則是點一下（只在有積木時區分）。
const CLICK_PX = 5;
/// 三角形太多時不做滑鼠移過的提示，避免畫面變慢；拖動不受影響。
const HOVER_MAX_TRIANGLES = 400000;

/// glTF（公尺、Y 朝上）→ 模型（mm、Z 朝上）。
export const toModel = (v, k) => [v.x * k, -v.z * k, v.y * k];

/// 模型的局部矩陣 → glTF 的局部矩陣，同 geom::glb 的 to_gltf_matrix。
export function toGltf(m) {
  const map = (i, k) => [m[i] * k, m[i + 2] * k, -m[i + 1] * k];
  return [...map(0, 1), 0, ...map(8, 1), 0, ...map(4, -1), 0, ...map(12, 1 / M_TO_MM), 1];
}

/// 反過來：glTF 的局部矩陣 → 模型的局部矩陣。
export function fromGltf(g) {
  const map = (i, k) => [g[i] * k, -g[i + 2] * k, g[i + 1] * k];
  return [...map(0, 1), 0, ...map(8, -1), 0, ...map(4, 1), 0, ...map(12, M_TO_MM), 1];
}

export class DragMode {
  constructor({ setup, gltf, aim, canvas, controls, signal, onChange }) {
    this.linkage = new Linkage(setup);
    this.values = this.linkage.home();
    /// 畫面上的一點射進去的線：`aim(at, raycaster)`
    this.aim = aim;
    this.canvas = canvas;
    this.controls = controls;
    this.onChange = onChange;
    this.active = false;
    this.pointers = new Set();
    this.drag = null;
    this.hover = null;
    this.lit = null;
    /// 執行中的積木；檔案沒有積木時為 null
    this.logic = null;
    this.press = null;
    this.posed = new Set();
    /// 物理算出的位置：物件 → 世界矩陣，蓋過節點算出的
    this.overlay = null;
    this.raycaster = new Raycaster();
    this.mapObjects(setup, gltf);
    this.listen(signal);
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
    /// 三維網格 → 它的物件編號
    this.objectOf = new Map();
    /// 三維網格 → 滑鼠移過時一起亮起的那一組；不能拖也不能點的沒有
    this.hints = new Map();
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
        if (object !== undefined) this.objectOf.set(o, object);
        if (node >= 0) this.nodeOf.set(o, node);
        // 材質可能與別的物件共用，各自一份才能單獨亮起與換色
        if (node >= 0 || setup.logic) o.material = o.material.clone();
      }
      for (const c of o.children) walk(c, object);
    };
    walk(gltf.scene, undefined);
    this.canHover = triangles <= HOVER_MAX_TRIANGLES;
    this.refreshHints();
  }

  /// 哪些物件能拖或能點；積木會改變能不能拖。
  refreshHints() {
    this.hints.clear();
    for (const [mesh, object] of this.objectOf) {
      const node = this.dragNode(mesh);
      const click = this.logic && this.logic.clickable(object);
      if (node >= 0) this.hints.set(mesh, `node ${node}`);
      else if (click) this.hints.set(mesh, `click ${click}`);
    }
    if (this.active) this.relight();
  }

  /// 拖這個網格會動的節點；沒有或目前不給拖時是 -1。
  dragNode(mesh) {
    const node = this.nodeOf.get(mesh) ?? -1;
    return node >= 0 && this.logic && !this.logic.draggable(this.objectOf.get(mesh), node) ? -1 : node;
  }

  /// 正被抓著移動的節點，沒有時是 -1。
  heldNode() {
    return this.drag && this.drag.moved ? this.drag.grab.node : -1;
  }

  /// 錄製推著走的物件（寫法同積木 → mm）；回傳有沒有改變。
  shift(by) {
    const { objects, shifts } = this.linkage;
    const now = new Map([...by].map(([id, v]) => [objects.findIndex((o) => o.id === id), v]).filter(([i]) => i >= 0));
    const same = now.size === shifts.size && [...now].every(([i, v]) => shifts.get(i)?.every((x, k) => x === v[k]));
    this.linkage.shifts = now;
    return !same;
  }

  /// 給物理的輸入：節點與動畫決定的位置，以及手抓著的物件。
  driving() {
    const memo = new Map();
    const node = this.heldNode();
    return {
      worldOf: (object) => this.linkage.world(object, this.values, memo, 0),
      held: node < 0 ? -1 : this.linkage.nodes[node].object,
    };
  }

  /// 進入或離開拖動模式；離開時由呼叫端還原模型的靜止姿態。
  setActive(on) {
    if (on === this.active) return;
    this.active = on;
    this.release();
    this.flashUntil = 0;
    this.glow(null);
    this.relight();
    for (const o of this.three) {
      if (!o) continue;
      o.updateMatrix();
      o.matrixAutoUpdate = !on;
    }
    this.posed.clear();
    if (on) {
      this.apply();
      this.flash();
    }
  }

  /// 一開始讓能動的物件亮一下；手機沒有滑鼠移過的提示。
  flash() {
    this.flashUntil = performance.now() + HINT_MS;
    this.relight();
  }

  apply() {
    const before = this.posed;
    this.posed = new Set();
    const { linkage } = this;
    const posed = new Map(linkage.poses(this.values).map((p) => [p.object, p]));
    for (const [object, world] of this.overlay?.() ?? []) {
      posed.set(object, { object, world, parent: linkage.parentWorld(object, this.values) });
    }
    for (const p of posed.values()) {
      const o = this.three[p.object];
      const back = o && inverse(p.parent);
      if (!back) continue;
      o.matrix.fromArray(toGltf(mul(back, p.world)));
      o.matrixWorldNeedsUpdate = true;
      this.posed.add(o);
    }
    // 動畫段落放開的物件回到原位；檢視器不改它們的 position 等屬性
    for (const o of before) if (!this.posed.has(o)) o.updateMatrix();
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

  relight() {
    const all = this.flashUntil > 0;
    for (const mesh of this.objectOf.keys()) {
      const hint = this.hints.get(mesh);
      this.light(mesh, hint !== undefined && (all || hint === this.lit));
    }
  }

  /// 亮起同一組的物件；`hint` 是 null 時全部熄掉。
  glow(hint) {
    if (hint === this.lit) return;
    this.lit = hint;
    this.relight();
    this.canvas.style.cursor = !hint ? '' : hint.startsWith('node') ? 'grab' : 'pointer';
  }

  /// 每幀一次。
  tick(now) {
    if (!this.active) return;
    if (this.flashUntil && now > this.flashUntil) {
      this.flashUntil = 0;
      this.relight();
    }
    if (this.hover && !this.drag) {
      const hit = this.pick(this.hover);
      this.hover = null;
      this.glow((hit && this.hints.get(hit.mesh)) || null);
    }
  }

  // ---------- 指標 ----------

  ray(e) {
    const r = this.canvas.getBoundingClientRect();
    const at = new Vector2(((e.clientX - r.left) / r.width) * 2 - 1, 1 - ((e.clientY - r.top) / r.height) * 2);
    this.aim(at, this.raycaster);
    const { origin, direction } = this.raycaster.ray;
    return { orig: toModel(origin, M_TO_MM), dir: toModel(direction, 1) };
  }

  /// 指標下最前面看得見的物件；`node` 是拖它會動的節點，不能動時是 -1。
  pick(e) {
    this.ray(e);
    const hit = this.raycaster.intersectObjects(this.meshes.filter((m) => m.visible), false)[0];
    if (!hit) return null;
    const mesh = hit.object;
    return { mesh, node: this.dragNode(mesh), object: this.objectOf.get(mesh), at: toModel(hit.point, M_TO_MM) };
  }

  /// 捕獲階段先處理：拖動物件時不讓視角控制收到事件。
  listen(signal) {
    const on = (type, f) => this.canvas.addEventListener(type, f, { capture: true, signal });
    on('pointerdown', (e) => this.down(e));
    on('pointermove', (e) => this.move(e));
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) on(type, (e) => this.up(e));
    on('pointerleave', () => {
      this.hover = null;
      if (this.active && !this.drag) this.glow(null);
    });
  }

  down(e) {
    if (this.drag) {
      // 拖動中的第二根手指不轉視角
      e.stopImmediatePropagation();
      return;
    }
    this.pointers.add(e.pointerId);
    this.press = null;
    if (!this.active || e.button !== 0 || this.pointers.size > 1) return;
    const hit = this.pick(e);
    if (!hit) return;
    if (this.logic && hit.object !== undefined) this.press = { id: e.pointerId, x: e.clientX, y: e.clientY, ...hit };
    if (hit.node < 0) return;
    e.stopImmediatePropagation();
    e.preventDefault();
    this.canvas.setPointerCapture(e.pointerId);
    this.controls.enabled = false;
    const grab = this.linkage.grab(hit.node, this.values, hit.at);
    this.drag = { id: e.pointerId, object: hit.object, grab, moved: !this.logic };
    this.flashUntil = 0;
    this.lit = null;
    this.glow(this.hints.get(hit.mesh) || null);
    this.canvas.style.cursor = 'grabbing';
  }

  /// 按下後有沒有移動到算是拖動。
  strayed(e) {
    return !this.press || Math.hypot(e.clientX - this.press.x, e.clientY - this.press.y) > CLICK_PX;
  }

  move(e) {
    if (this.press && e.pointerId === this.press.id && this.strayed(e)) this.press = null;
    if (!this.drag) {
      if (this.active && this.canHover && e.pointerType === 'mouse' && e.buttons === 0) this.hover = e;
      return;
    }
    e.stopImmediatePropagation();
    if (e.pointerId !== this.drag.id) return;
    const { grab } = this.drag;
    if (!this.drag.moved) {
      if (this.press) return;
      this.drag.moved = true;
      this.logic.send('dragStart', this.drag.object, grab.node);
    }
    this.setValues(grab.node, this.linkage.drag(grab, this.ray(e), this.values[grab.node]));
  }

  up(e) {
    this.pointers.delete(e.pointerId);
    if (this.press && e.pointerId === this.press.id) {
      if (e.type === 'pointerup') this.logic.send('click', this.press.object, this.press.node);
      this.press = null;
    }
    if (!this.drag) return;
    e.stopImmediatePropagation();
    if (e.pointerId !== this.drag.id) return;
    if (this.logic && this.drag.moved) this.logic.send('dragEnd', this.drag.object, this.drag.grab.node);
    this.release();
    if (e.pointerType === 'mouse') this.canvas.style.cursor = 'grab';
    else this.glow(null);
  }

  release() {
    this.drag = null;
    this.press = null;
    this.controls.enabled = true;
  }
}
