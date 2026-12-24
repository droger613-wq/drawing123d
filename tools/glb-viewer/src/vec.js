// 三維向量與 4×4 矩陣（欄優先）的基本運算。

export const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];

export const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
export const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
export const scale = (a, k) => [a[0] * k, a[1] * k, a[2] * k];
export const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
export const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
export const len = (a) => Math.hypot(a[0], a[1], a[2]);
export const dist = (a, b) => len(sub(a, b));
export const lerp = (a, b, u) => add(a, scale(sub(b, a), u));

/// 長度幾乎是 0 時回 null。
export function normalize(a) {
  const l = len(a);
  return l > 1e-12 ? scale(a, 1 / l) : null;
}

export function mul(a, b) {
  const out = new Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      let s = 0;
      for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k];
      out[c * 4 + r] = s;
    }
  }
  return out;
}

export function point(m, p) {
  return [0, 1, 2].map((r) => m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);
}

export function vector(m, v) {
  return [0, 1, 2].map((r) => m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2]);
}

/// 仿射矩陣的反矩陣；壓扁的物件回 null。
export function inverse(m) {
  const [a, b, c] = [0, 4, 8].map((i) => [m[i], m[i + 1], m[i + 2]]);
  const t = [m[12], m[13], m[14]];
  const det = dot(a, cross(b, c));
  if (!Number.isFinite(det) || Math.abs(det) < 1e-300) return null;
  const rows = [cross(b, c), cross(c, a), cross(a, b)].map((r) => scale(r, 1 / det));
  const out = IDENTITY.slice();
  rows.forEach((r, i) => {
    for (let k = 0; k < 3; k++) out[k * 4 + i] = r[k];
    out[12 + i] = -dot(r, t);
  });
  return out;
}
