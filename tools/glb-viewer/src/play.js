// 執行匯出檔裡的互動積木：每一幀推進執行程式，再把結果套到模型上。
// 執行程式與桌面版是同一份（crates/logic-run/assets/runtime.js）。
import { Box3, Matrix4, PropertyBinding, Vector3 } from 'three';
import { createRuntime } from '../../../crates/logic-run/assets/runtime.js';
import { eyeOf } from './camera.js';
import { Copies } from './copies.js';
import { fromGltf } from './drag.js';
import { called } from './names.js';
import { ZoneWatch } from './zones.js';

export class LogicPlayer {
  constructor({ setup, gltf, drag, physics, camera, pad, speaker, onText, onAsk, onGo, onError }) {
    this.setup = setup;
    /// 移動鏡頭：`run(orders, dt, scene)` 與 `reset()`
    this.camera = camera;
    /// 畫面上的搖桿與按鈕：`show(on)` 與 `stick()`
    this.pad = pad;
    /// 播聲音；沒有聲音積木時是 null
    this.speaker = speaker;
    this.drag = drag;
    /// 即時物理；檔案沒有物理時是 null
    this.physics = physics;
    this.onText = onText;
    /// 積木要問使用者的事；沒有時是 null
    this.onAsk = onAsk;
    /// 積木要換場景：`{ entry, secs, vars }`
    this.onGo = onGo;
    this.onError = onError;
    this.index = new Map(setup.nodes.map((n, i) => [n.id, i]));
    this.chains = setup.objects.map((_, i) => this.chain(i));
    this.clips = {};
    for (const [id, c] of Object.entries(setup.logic.clips)) {
      if (c.index !== undefined) this.clips[id] = sampler(gltf.animations[c.index], gltf.scene, drag.three);
    }
    this.rest = new Map();
    for (const mesh of drag.meshes) {
      const m = mesh.material;
      this.rest.set(mesh, { color: m.color.clone(), map: m.map, metalness: m.metalness });
    }
    this.copies = new Copies({ root: gltf.scene, drag, chains: this.chains, rest: this.rest, physics, aim: (at) => camera.aim(at) });
  }

  /// 物件與它外層的群組。
  chain(object) {
    const out = [];
    for (let i = object; i != null && out.length < 256; i = this.setup.objects[i].parent) out.push(this.setup.objects[i].id);
    return out;
  }

  start() {
    this.stop();
    this.runtime = createRuntime(this.setup.logic);
    this.events = [];
    this.zones = new ZoneWatch(this.setup.logic.zones);
    this.first = true;
    this.out = null;
    this.seen = '';
    this.drag.values = this.drag.linkage.home();
    this.copies.clear();
    this.physics?.reset();
    this.camera.reset(true);
    this.pad.show(true);
    this.refresh({ show: [], color: [], drag: [] });
  }

  /// 停止並還原物件的樣子；姿態由呼叫端還原。
  stop() {
    this.runtime = null;
    this.pad.show(false);
    this.pad.aim(false);
    this.speaker?.reset();
    this.camera.reset();
    this.drag.linkage.fixed.clear();
    this.drag.shift(new Map());
    this.copies.clear();
    if (this.seen) this.refresh({ show: [], color: [], drag: [] });
    this.onText('');
    this.onAsk(null);
    this.onError(null);
  }

  /// 使用者做的事；`object` 是點到的物件，`node` 是跟著動的節點。
  send(type, object, node = -1) {
    const more = node >= 0 ? this.chains[this.setup.nodes[node].object] : [];
    this.events.push({ type, objects: [...new Set([...this.chains[object], ...more])] });
  }

  key(key) {
    this.events.push({ type: 'key', key });
  }

  press(name) {
    this.events.push({ type: 'button', name });
  }

  answer(id, value) {
    this.events.push({ type: 'answer', id, value });
  }

  draggable(object, node) {
    const ids = new Set([...this.chains[object], ...this.chains[this.setup.nodes[node].object]]);
    return last(this.look.drag, (id) => ids.has(id)) ?? true;
  }

  clickable(object) {
    return this.chains[object].find((id) => this.runtime?.clickable.includes(id));
  }

  tick(dt) {
    const { drag } = this;
    const input = { dt, held: null, values: {}, events: this.events, first: this.first };
    if (this.physics && this.setup.logic.physics) input.physics = this.physics.sensed();
    input.stick = this.pad.stick();
    const held = drag.heldNode();
    if (held >= 0) {
      input.held = this.setup.nodes[held].id;
      input.values[input.held] = drag.values[held];
    }
    this.events = [];
    this.first = false;
    const out = this.runtime.step(input);
    for (const [id, i] of this.index) drag.values[i] = out.values[id].slice();
    this.pose(out.clip);
    drag.shift(this.camera.carry(dt));
    this.copies.run(out.objects);
    this.refresh(out);
    this.events.push(...this.physicsStep(dt, out.physics));
    drag.apply();
    this.copies.sync();
    if (this.zones.list.length) this.events.push(...this.zones.look(this.parts()));
    this.camera.run(out.camera, dt, this.scene());
    this.pad.aim(this.camera.walking());
    this.speaker?.run(out.sounds);
    this.onText(out.text);
    this.onAsk(out.ask);
    if (out.errors.length) this.onError(out.errors[0].message);
    if (out.scene) this.onGo(out.scene);
  }

  /// 鏡頭要問的：存下的視角，以及物件現在的中心。
  scene() {
    return {
      shot: (id) => this.setup.logic.shots?.[id],
      center: (object) => this.around(object)?.getCenter(new Vector3()).toArray(),
      /// 眼睛的位置與物件的高度
      box: (object) => {
        const box = this.around(object);
        return box && eyeOf(box);
      },
    };
  }

  /// 物件現在的外框；物件不在時是 null。
  around(object) {
    const box = new Box3();
    for (const mesh of this.drag.meshes) {
      const own = this.drag.objectOf.get(mesh);
      if (own !== undefined && this.chains[own].includes(object)) box.expandByObject(mesh);
    }
    return box.isEmpty() ? null : box;
  }

  /// 推進物理；碰到的東西下一幀交給積木。
  physicsStep(dt, commands) {
    if (!this.physics) return [];
    return this.physics.step(commands, { dt, hidden: (object) => this.hidden(object), ...this.drag.driving() });
  }

  /// 積木藏起來或刪掉的；第一人稱時自己不畫，但不算藏起來。
  hidden(object) {
    return this.copies.gone.has(object) || last(this.look.show, (id) => called(this.chains[object], id)) === false;
  }

  /// 看得見的每一塊現在在哪裡，給觸發區比對。
  parts() {
    this.copies.root.updateWorldMatrix(true, true);
    const uids = new Map(this.copies.list.map((c) => [c.object, c.uid]));
    const list = this.drag.meshes.map((mesh) => [mesh, this.drag.objectOf.get(mesh)]);
    return list.filter(([, object]) => object !== undefined && !this.hidden(object)).map(([mesh, object]) => ({
      names: this.chains[object],
      uid: uids.get(object) ?? '',
      corners: this.copies.corners(mesh),
    }));
  }

  /// 動畫段落控制的物件改照段落的姿態。
  pose(clip) {
    const { fixed } = this.drag.linkage;
    fixed.clear();
    if (!clip || !this.clips[clip.id]) return;
    for (const [object, local] of this.clips[clip.id](clip.time)) fixed.set(object, local);
    for (const id of clip.released) fixed.delete(this.setup.nodes[this.index.get(id)].object);
  }

  /// 顯示、顏色與可否拖動；和上一幀相同就不用重套。
  refresh({ show, color, drag }) {
    const me = this.camera.me();
    const now = JSON.stringify([show, color, drag, me, this.copies.version]);
    if (now === this.seen) return;
    this.seen = now;
    this.look = { show, color, drag };
    for (const [mesh, rest] of this.rest) {
      const object = this.drag.objectOf.get(mesh);
      const mine = (id) => object !== undefined && called(this.chains[object], id);
      // 第一人稱時自己不畫，但照樣會碰撞
      mesh.visible = (last(show, mine) ?? true) && !(me && mine(`${me}!`)) && !this.copies.gone.has(object);
      const c = last(color, mine);
      const m = mesh.material;
      if (c) m.color.set(c);
      else m.color.copy(rest.color);
      const map = c ? null : rest.map;
      if (m.map !== map) {
        m.map = map;
        m.needsUpdate = true;
      }
      m.metalness = c ? 0 : rest.metalness;
    }
    this.drag.refreshHints();
  }
}

/// 後來設定的優先。
function last(list, match) {
  for (let i = list.length - 1; i >= 0; i--) if (match(list[i][0])) return list[i][1];
  return undefined;
}

/// 段落 → 指定時間各物件在模型座標的局部矩陣。
function sampler(clip, root, three) {
  const parts = new Map();
  for (const track of clip.tracks) {
    const { nodeName, propertyName } = PropertyBinding.parseTrackName(track.name);
    const o = PropertyBinding.findNode(root, nodeName);
    const object = three.indexOf(o);
    if (object < 0) continue;
    if (!parts.has(object)) parts.set(object, { o });
    parts.get(object)[propertyName] = track.createInterpolant();
  }
  const at = (f, t, rest) => (f ? rest.clone().fromArray(f.evaluate(t)) : rest);
  const rests = new Map([...parts].map(([i, { o }]) => [i, { p: o.position.clone(), q: o.quaternion.clone(), s: o.scale.clone() }]));
  return (t) =>
    [...parts].map(([object, { position, quaternion, scale }]) => {
      const r = rests.get(object);
      const m = new Matrix4().compose(at(position, t, r.p), at(quaternion, t, r.q), at(scale, t, r.s));
      return [object, fromGltf(m.elements)];
    });
}
