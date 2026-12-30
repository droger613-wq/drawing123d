// 矩陣（mm、欄優先）與物理用的位置（公尺）、四元數互換。

const MM = 0.001;
const xyz = (v, k = 1) => ({ x: v[0] * k, y: v[1] * k, z: v[2] * k });

/// 矩陣 → 位置（公尺）、四元數與縮放。
export function split(m) {
  const s = [0, 4, 8].map((c) => Math.hypot(m[c], m[c + 1], m[c + 2]));
  const det =
    m[0] * (m[5] * m[10] - m[6] * m[9]) - m[4] * (m[1] * m[10] - m[2] * m[9]) + m[8] * (m[1] * m[6] - m[2] * m[5]);
  if (det < 0) s[0] = -s[0];
  const r = (row, col) => m[col * 4 + row] / (s[col] || 1);
  const [a, b, c] = [r(0, 0), r(1, 1), r(2, 2)];
  // 取最大的一項當分母，角度接近 180 度時才準
  const four = [1 + a - b - c, 1 - a + b - c, 1 - a - b + c, 1 + a + b + c];
  const big = four.indexOf(Math.max(...four));
  const [xy, xz, yz] = [r(1, 0) + r(0, 1), r(0, 2) + r(2, 0), r(2, 1) + r(1, 2)];
  const [wx, wy, wz] = [r(2, 1) - r(1, 2), r(0, 2) - r(2, 0), r(1, 0) - r(0, 1)];
  const q = [
    [four[0], xy, xz, wx],
    [xy, four[1], yz, wy],
    [xz, yz, four[2], wz],
    [wx, wy, wz, four[3]],
  ][big];
  const n = Math.hypot(...q);
  return { p: xyz([m[12], m[13], m[14]], MM), q: { x: q[0] / n, y: q[1] / n, z: q[2] / n, w: q[3] / n }, s };
}

/// `split` 反過來。
export function join(p, { x, y, z, w }, s) {
  return [
    ...[1 - 2 * (y * y + z * z), 2 * (x * y + w * z), 2 * (x * z - w * y)].map((v) => v * s[0]), 0,
    ...[2 * (x * y - w * z), 1 - 2 * (x * x + z * z), 2 * (y * z + w * x)].map((v) => v * s[1]), 0,
    ...[2 * (x * z + w * y), 2 * (y * z - w * x), 1 - 2 * (x * x + y * y)].map((v) => v * s[2]), 0,
    p.x / MM, p.y / MM, p.z / MM, 1,
  ];
}
