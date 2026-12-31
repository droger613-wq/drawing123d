// 解說裡人物的演出。每一步的每一種演法在匯出時就算好，這裡只挑該演哪一種、放到畫面上。
// 對應 crates/geom/src/figure/script.rs。
import { Mesh, PropertyBinding } from 'three';

/// 演出的動畫名稱開頭；不是使用者做的段落，不列在選單。
const PREFIX = 'd123act:';
export const isAct = (clip) => clip.name.startsWith(PREFIX);

/// 播第 `at` 步時演哪一種；`trail` 是走過的步驟。沒有人物做事時是 null。
export function takeFor(takes, steps, trail, at) {
  let from = null;
  let take = null;
  // 離開過這個場景
  let away = false;
  const { scene } = steps[at];
  for (const step of [...trail, at]) {
    if (steps[step].scene !== scene) {
      away = from !== null;
      continue;
    }
    const same = takes.filter((t) => t.step === step);
    // 演法太多時沒有全部放進檔案，用同一步的第一種
    take = same.find((t) => t.from.some(([f, a]) => f === from && a === away)) ?? same[0] ?? null;
    if (!take) continue;
    from = takes.indexOf(take);
    away = false;
  }
  return take;
}

/// 演完之後一直重複最後一段。
export function actTime(t, [start, end]) {
  return t <= end || end <= start ? Math.min(t, end) : start + ((t - start) % (end - start));
}

/// 演一種演法。
class Act {
  constructor(root, clips, take) {
    this.cue = take.cue;
    this.reels = take.reels.map(({ anim, again }) => ({ again, tracks: clips.get(anim).tracks.map((t) => bind(root, t)) }));
  }

  /// 第 `t` 秒的樣子，蓋過這一步的動畫。
  pose(t) {
    for (const { again, tracks } of this.reels) {
      const now = actTime(t, again);
      for (const { to, by } of tracks) to.fromArray(by.evaluate(now));
    }
  }
}

function bind(root, track) {
  const { nodeName, propertyName } = PropertyBinding.parseTrackName(track.name);
  return { to: PropertyBinding.findNode(root, nodeName)[propertyName], by: track.createInterpolant() };
}

export class Acts {
  constructor(gltf, takes) {
    this.root = gltf.scene;
    this.takes = takes;
    this.clips = new Map(gltf.animations.filter(isAct).map((c) => [c.name, c]));
  }

  /// 這一步的演出；沒有人物時是 null。
  start({ steps, trail, at }) {
    const take = takeFor(this.takes, steps, trail, at);
    return take && new Act(this.root, this.clips, take);
  }
}

/// 不在解說時人物就是一般的物件，可以拖、可以被積木移動，所以換回不跟著骨頭的網格。
export function stiffen(gltf) {
  const found = [];
  gltf.scene.traverse((o) => o.isSkinnedMesh && found.push(o));
  for (const skinned of found) {
    const mesh = new Mesh(skinned.geometry, skinned.material);
    mesh.name = skinned.name;
    // 動畫軌道可能用 uuid 找節點
    mesh.uuid = skinned.uuid;
    mesh.userData = skinned.userData;
    mesh.position.copy(skinned.position);
    mesh.quaternion.copy(skinned.quaternion);
    mesh.scale.copy(skinned.scale);
    for (const child of [...skinned.children]) mesh.add(child);
    gltf.parser.associations.set(mesh, gltf.parser.associations.get(skinned));
    // 留在原來的位置，畫的順序才不變
    const { parent } = skinned;
    parent.children[parent.children.indexOf(skinned)] = mesh;
    mesh.parent = parent;
    skinned.parent = null;
    skinned.skeleton.dispose();
  }
}

/// 解說時人物會走出原來的範圍，不用原來的外框決定要不要畫。
export function loosen(gltf) {
  gltf.scene.traverse((o) => {
    if (o.isSkinnedMesh) o.frustumCulled = false;
  });
}
