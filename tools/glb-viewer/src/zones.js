// 物件進入與離開觸發區。對應 crates/play/src/zones.rs 與 geom::interact::Zone::touches，算法要一致。
import { called } from './names.js';

/// 八個角（模型座標 mm）的方框有沒有碰到觸發區。
export function touches({ at, size, turn = 0 }, corners) {
  const [s, c] = [Math.sin((-turn * Math.PI) / 180), Math.cos((-turn * Math.PI) / 180)];
  const list = corners.map((p) => {
    const [x, y, z] = p.map((v, k) => v - at[k]);
    return [x * c - y * s, x * s + y * c, z];
  });
  const area = [[-size[0] / 2, size[0] / 2], [-size[1] / 2, size[1] / 2], [0, size[2]]];
  return area.every(([lo, hi], k) => Math.min(...list.map((p) => p[k])) < hi && Math.max(...list.map((p) => p[k])) > lo);
}

export class ZoneWatch {
  /// `list` 是 `Doc::logic_setup` 的 `zones`。
  constructor(list = []) {
    this.list = list;
    this.inside = null;
  }

  /// `parts` 是沒藏起來的每一塊：`{ names, uid, corners }`；`uid` 是複製品編號，原物件是空白。
  /// 第一眼只記下誰在裡面，一開始就在裡面的不算進入。
  look(parts) {
    if (!this.list.length) return [];
    const here = new Set();
    const inside = new Set();
    for (const { names, uid, corners } of parts) {
      this.list.forEach(({ object, zone }, i) => {
        if (!called(names, object)) return;
        here.add(`${i} ${uid}`);
        if (touches(zone, corners)) inside.add(`${i} ${uid}`);
      });
    }
    const before = this.inside;
    this.inside = inside;
    if (!before) return [];
    const event = (key, on) => {
      const at = key.indexOf(' ');
      const { object, zone } = this.list[key.slice(0, at)];
      const uid = key.slice(at + 1);
      return { type: 'zone', objects: uid ? [uid, object] : [object], zone: zone.id, inside: on };
    };
    // 藏起來或刪掉的不算離開
    const left = [...before].filter((k) => !inside.has(k) && here.has(k));
    return [...left.map((k) => event(k, false)), ...[...inside].filter((k) => !before.has(k)).map((k) => event(k, true))];
  }
}
