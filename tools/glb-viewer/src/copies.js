// 匯出檔裡積木複製與刪除物件；算法對應 apps/drawing123d/src/app/blocks_spawn.rs。
//
// 每個複製品是照原物件做的網格，配一個排在原有物件後面的物件編號，
// 所以點選、換色、顯示與相機都和原物件走同一條路。
import { Box3, Vector3 } from 'three';
import { toGltf, toModel } from './drag.js';
import { called } from './names.js';
import { add, scale, sub } from './vec.js';
import { mul } from './vec.js';

const M_TO_MM = 1000;
const translation = (d) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, d[0], d[1], d[2], 1];

const middle = ([lo, hi]) => scale(add(lo, hi), 0.5);

/// 從 `start` 往 `dir` 射出時，中心要放在哪裡才不會卡在方框 [最小, 最大] 裡；`half` 是射出去的東西的一半大小。
export function muzzle(start, dir, [lo, hi], half) {
  let far = Infinity;
  dir.forEach((d, k) => {
    if (Math.abs(d) > 1e-9) far = Math.min(far, ((d > 0 ? hi[k] + half[k] : lo[k] - half[k]) - start[k]) / d);
  });
  // 留 1 mm，才不會一出來就碰到自己
  return add(start, scale(dir, (Number.isFinite(far) ? Math.max(far, 0) : 0) + 1));
}

export class Copies {
  /// `root` 是模型的根；`rest` 是網格 → 原本的顏色等，複製品也要登記進去。
  /// `aim(名字)` 給往鏡頭方向射的 `{ eye, dir }`（模型座標）。
  constructor({ root, drag, chains, rest, physics, aim }) {
    Object.assign(this, { root, drag, chains, rest, physics, aim });
    this.originals = chains.length;
    root.updateWorldMatrix(true, true);
    const back = root.matrixWorld.clone().invert();
    /// 原網格 → 一開始相對於模型根的矩陣
    this.start = new Map(drag.meshes.map((m) => [m, back.clone().multiply(m.matrixWorld)]));
    this.list = [];
    /// 被刪掉的原物件編號
    this.gone = new Set();
    this.version = 0;
  }

  clear() {
    for (const c of this.list) this.drop(c);
    this.list = [];
    this.gone.clear();
    this.chains.length = this.originals;
    this.version++;
  }

  drop(c) {
    for (const mesh of c.meshes) {
      mesh.removeFromParent();
      mesh.material.dispose();
      this.drag.meshes.splice(this.drag.meshes.indexOf(mesh), 1);
      this.drag.objectOf.delete(mesh);
      this.drag.hints.delete(mesh);
      this.rest.delete(mesh);
    }
    this.physics?.remove(c.object);
  }

  run(orders) {
    for (const o of orders) {
      if (o.do === 'spawn') this.spawn(o);
      else this.remove(o.object);
      this.version++;
    }
    // 做完才拿掉，同一幀才問得到剛刪掉的在哪裡
    this.list = this.list.filter((c) => !c.dead || this.drop(c));
  }

  /// 叫這個名字的網格；原物件的名字不含它的複製品。
  named(name) {
    const copy = name.startsWith('@');
    return this.drag.meshes.filter((m) => {
      const own = this.drag.objectOf.get(m);
      return own >= this.originals === copy && called(this.chains[own] ?? [], name);
    });
  }

  /// 模型座標（mm）的外框 [最小, 最大]；沒有東西是 null。
  bounds(meshes, matrixOf) {
    const box = new Box3();
    for (const mesh of meshes) {
      mesh.geometry.boundingBox ?? mesh.geometry.computeBoundingBox();
      box.union(mesh.geometry.boundingBox.clone().applyMatrix4(matrixOf(mesh)));
    }
    if (box.isEmpty()) return null;
    const [a, b] = [toModel(box.min, M_TO_MM), toModel(box.max, M_TO_MM)];
    return [a.map((v, k) => Math.min(v, b[k])), a.map((v, k) => Math.max(v, b[k]))];
  }

  /// 網格外框的八個角，在模型座標（mm）裡；矩陣要先更新過。
  corners(mesh) {
    const { min, max } = mesh.geometry.boundingBox ?? (mesh.geometry.computeBoundingBox(), mesh.geometry.boundingBox);
    const pick = (i) => new Vector3(i & 1 ? max.x : min.x, i & 2 ? max.y : min.y, i & 4 ? max.z : min.z);
    return Array.from({ length: 8 }, (_, i) => toModel(pick(i).applyMatrix4(mesh.matrixWorld), M_TO_MM));
  }

  restBounds(name) {
    return this.bounds(this.named(name), (m) => this.start.get(m));
  }

  /// 現在的外框；藏起來或這一幀剛刪掉的也算。
  nowBounds(name) {
    this.root.updateWorldMatrix(true, true);
    const back = this.root.matrixWorld.clone().invert();
    return this.bounds(this.named(name), (m) => back.clone().multiply(m.matrixWorld));
  }

  spawn({ id, object, at, offset, shoot }) {
    const rest = this.restBounds(object);
    const near = rest && this.nowBounds(at);
    if (!near) return;
    const from = middle(rest);
    let to = add(middle(near), offset);
    let velocity = null;
    if (shoot != null) {
      const { eye, dir } = this.aim(at);
      to = muzzle(eye ?? to, dir, near, scale(sub(rest[1], rest[0]), 0.5));
      velocity = scale(dir, shoot);
    }
    const delta = sub(to, from);
    // 原物件的每一塊（群組有好幾塊）各做一份
    const parts = new Map();
    for (const mesh of this.start.keys()) {
      const own = this.drag.objectOf.get(mesh);
      if (own === undefined || !this.chains[own].includes(object)) continue;
      parts.set(own, [...(parts.get(own) ?? []), mesh]);
    }
    let k = 0;
    for (const [source, meshes] of parts) {
      const leaf = parts.size > 1 ? `${id}/${k++}` : id;
      const virtual = this.chains.length;
      this.chains.push([...new Set([leaf, id, ...this.chains[source]])]);
      const copy = { uid: id, object: virtual, delta, meshes: meshes.map((m) => this.clone(m, virtual, delta)) };
      this.list.push(copy);
      this.physics?.spawn(source, virtual, this.chains[virtual], delta, velocity);
    }
  }

  clone(mesh, object, delta) {
    const out = mesh.clone();
    const look = this.rest.get(mesh);
    out.material = mesh.material.clone();
    out.material.color.copy(look.color);
    out.material.map = look.map;
    out.material.metalness = look.metalness;
    out.visible = true;
    out.matrixAutoUpdate = false;
    out.userData.d123Start = this.start.get(mesh);
    this.root.add(out);
    this.drag.meshes.push(out);
    this.drag.objectOf.set(out, object);
    this.rest.set(out, { ...look });
    this.place(out, translation(delta));
    return out;
  }

  /// `moved` 是從原物件一開始的位置移到現在位置的矩陣（模型座標）。
  place(mesh, moved) {
    mesh.matrix.fromArray(toGltf(moved)).multiply(mesh.userData.d123Start);
    mesh.matrixWorldNeedsUpdate = true;
  }

  remove(name) {
    const hit = (chain) => called(chain, name);
    for (const c of this.list) {
      if (c.uid !== name && !hit(this.chains[c.object])) continue;
      c.dead = true;
      this.physics?.remove(c.object);
    }
    for (let i = 0; i < this.originals; i++) if (hit(this.chains[i])) this.gone.add(i);
  }

  /// 物理走完後讓複製品跟上。
  sync() {
    for (const c of this.list) {
      const moved = this.physics?.moveOf(c.object);
      if (!moved) continue;
      for (const mesh of c.meshes) this.place(mesh, moved);
    }
  }
}

