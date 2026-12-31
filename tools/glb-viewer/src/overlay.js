// 一般模式的格線與邊線。
import { BufferAttribute, BufferGeometry, LineBasicMaterial, LineSegments, SkinnedMesh, Vector3 } from 'three';

/// `mesh` 的邊線，`ends` 是每條線兩端的頂點編號；跟著骨頭動的網格，線也跟著動。
function lines(mesh, ends, material) {
  const geo = new BufferGeometry();
  const names = mesh.isSkinnedMesh ? ['position', 'skinIndex', 'skinWeight'] : ['position'];
  for (const name of names) {
    const { array, itemSize, normalized } = mesh.geometry.attributes[name];
    const to = new array.constructor(ends.length * itemSize);
    ends.forEach((id, i) => to.set(array.subarray(id * itemSize, (id + 1) * itemSize), i * itemSize));
    geo.setAttribute(name, new BufferAttribute(to, itemSize, normalized));
  }
  if (!mesh.isSkinnedMesh) return new LineSegments(geo, material);
  // three.js 沒有會彎的線：用會彎的網格，但當成線來畫
  const out = new SkinnedMesh(geo, material);
  Object.assign(out, { isMesh: false, isLine: true, isLineSegments: true, frustumCulled: false, raycast: () => {} });
  out.bind(mesh.skeleton, mesh.bindMatrix);
  return out;
}

/// 物件邊線（面夾角 > 30° 的邊）加到物件上，回傳地面格線；沒有東西時是 null。
export function addNormalOverlay(root, box) {
  const lineMat = new LineBasicMaterial({ color: 0x44586e });
  root.traverse((o) => {
    if (!o.isMesh || !o.geometry || !o.geometry.attributes.position) return;
    const pos = o.geometry.attributes.position;
    const idx = o.geometry.index;
    const triCount = idx ? idx.count / 3 : pos.count / 3;
    if (triCount > 200000) return;
    const edges = new Map();
    const pt = (i) => [pos.getX(i), pos.getY(i), pos.getZ(i)];
    const key = (a) => a.map((v) => Math.round(v * 1e5)).join(',');
    for (let f = 0; f < triCount; f++) {
      const ids = [0, 1, 2].map((k) => (idx ? idx.getX(f * 3 + k) : f * 3 + k));
      const [a, b, c] = ids.map(pt);
      const u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
      const v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
      let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
      const len = Math.hypot(n[0], n[1], n[2]) || 1;
      n = n.map((x) => x / len);
      const pts = [a, b, c];
      for (let e = 0; e < 3; e++) {
        const p1 = pts[e];
        const p2 = pts[(e + 1) % 3];
        const k1 = key(p1);
        const k2 = key(p2);
        const ek = k1 < k2 ? `${k1}|${k2}` : `${k2}|${k1}`;
        const rec = edges.get(ek);
        if (rec) rec.normals.push(n);
        else edges.set(ek, { ends: [ids[e], ids[(e + 1) % 3]], normals: [n] });
      }
    }
    const out = [];
    for (const { ends, normals } of edges.values()) {
      const sharp =
        normals.length === 1 ||
        normals.some(
          (n) =>
            n[0] * normals[0][0] + n[1] * normals[0][1] + n[2] * normals[0][2] < 0.866,
        );
      if (sharp) out.push(...ends);
    }
    if (out.length === 0) return;
    o.add(lines(o, out, lineMat));
  });
  if (box.isEmpty()) return null;
  const size = box.getSize(new Vector3());
  const center = box.getCenter(new Vector3());
  const span = Math.max(size.x, size.z, 0.01) * 1.6;
  const step = span / 20;
  const y = box.min.y;
  const grid = [];
  for (let i = 0; i <= 20; i++) {
    const t = -span / 2 + i * step;
    grid.push(center.x + t, y, center.z - span / 2, center.x + t, y, center.z + span / 2);
    grid.push(center.x - span / 2, y, center.z + t, center.x + span / 2, y, center.z + t);
  }
  const geo = new BufferGeometry();
  geo.setAttribute('position', new BufferAttribute(new Float32Array(grid), 3));
  return new LineSegments(geo, new LineBasicMaterial({ color: 0xb9c6d4 }));
}
