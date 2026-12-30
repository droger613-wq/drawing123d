// 換場景時物件從入口出現。對應 geom::interact::arrive 與 doc 的 Doc::arrive，結果要一致。
import { Matrix4, Vector3 } from 'three';
import { fromGltf, toGltf, toModel } from './drag.js';
import { join, split } from './pose.js';
import { IDENTITY, inverse, mul } from './vec.js';

const translation = ([x, y, z]) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1];

/// 底面中央搬到 `at` 並繞 Z 轉 `turn` 度的移動；`lo`、`hi` 是現在的外框（模型座標 mm）。
export function moveTo({ at, turn = 0 }, [lo, hi]) {
  const [s, c] = [Math.sin((turn * Math.PI) / 180), Math.cos((turn * Math.PI) / 180)];
  const foot = translation([(lo[0] + hi[0]) * -0.5, (lo[1] + hi[1]) * -0.5, -lo[2]]);
  return mul(mul(translation(at), [c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]), foot);
}

/// 每一塊外框的角合起來；沒有東西時是 null。
function bounds(root) {
  const [lo, hi] = [[Infinity, Infinity, Infinity], [-Infinity, -Infinity, -Infinity]];
  root.traverse((o) => {
    if (!o.isMesh) return;
    o.geometry.boundingBox ?? o.geometry.computeBoundingBox();
    const { min, max } = o.geometry.boundingBox;
    for (let i = 0; i < 8; i++) {
      const p = new Vector3(i & 1 ? max.x : min.x, i & 2 ? max.y : min.y, i & 4 ? max.z : min.z);
      toModel(p.applyMatrix4(o.matrixWorld), 1000).forEach((v, k) => {
        lo[k] = Math.min(lo[k], v);
        hi[k] = Math.max(hi[k], v);
      });
    }
  });
  return lo[0] <= hi[0] ? [lo, hi] : null;
}

/// 物理的起點與接頭；接頭跟著它的第一個物件。
function movePhysics(physics, by, moved) {
  const rigid = (start) => {
    const { p, q } = split(start);
    return join(p, q, [1, 1, 1]);
  };
  const place = (b) => (moved(b.object) ? { ...b, start: mul(by, b.start) } : b);
  const joint = (j) => {
    const a = moved(physics.bodies[j.a].object);
    const b = j.b != null && moved(physics.bodies[j.b].object);
    if (a === b) return j;
    const base = j.b == null ? IDENTITY : rigid(physics.bodies[j.b].start);
    const [x, y, z, ...q] = j.frame2;
    const world = mul(base, join({ x, y, z }, { x: q[0], y: q[1], z: q[2], w: q[3] }, [1, 1, 1]));
    const { p, q: r } = split(a ? mul(inverse(base), mul(by, world)) : mul(inverse(mul(by, base)), world));
    return { ...j, frame2: [p.x, p.y, p.z, r.x, r.y, r.z, r.w] };
  };
  return { ...physics, bodies: physics.bodies.map(place), joints: physics.joints.map(joint) };
}

/// 互動資料裡的位置跟著搬；回傳新的一份，原來的下次還要用。
export function moveSetup(setup, by, glbs) {
  const own = (i) => {
    for (let n = 0; i != null && n < 256; n++, i = setup.objects[i].parent) if (glbs.has(setup.objects[i].glb)) return true;
    return false;
  };
  const list = setup.objects.map((_, i) => own(i));
  const moved = (i) => i != null && list[i];
  const out = {
    ...setup,
    objects: setup.objects.map((o, i) => (moved(i) ? { ...o, rest: mul(by, o.rest) } : o)),
    // 沿路徑或面移動的看那條路徑在誰身上，不是看物件自己
    nodes: setup.nodes.map((n) => (moved(n.track ? n.attach : n.object) ? { ...n, frame: mul(by, n.frame) } : n)),
  };
  if (setup.physics) out.physics = movePhysics(setup.physics, by, moved);
  return out;
}

/// 模型裡的物件搬到入口；`entry` 是 `{ at, turn, node }`。回傳搬過的互動資料。
export function arrive(gltf, setup, entry) {
  const nodeOf = (o) => gltf.parser.associations.get(o)?.nodes;
  let object = null;
  if (entry?.node != null) gltf.scene.traverse((o) => (object ??= nodeOf(o) === entry.node ? o : null));
  if (!object) return setup;
  gltf.scene.updateMatrixWorld(true);
  const box = bounds(object);
  const back = inverse(fromGltf(object.parent.matrixWorld.elements));
  if (!box || !back) return setup;
  const by = moveTo(entry, box);
  const local = mul(back, mul(by, fromGltf(object.matrixWorld.elements)));
  new Matrix4().fromArray(toGltf(local)).decompose(object.position, object.quaternion, object.scale);
  object.updateMatrixWorld(true);
  const glbs = new Set();
  object.traverse((o) => glbs.add(nodeOf(o)));
  glbs.delete(undefined);
  return setup && moveSetup(setup, by, glbs);
}
