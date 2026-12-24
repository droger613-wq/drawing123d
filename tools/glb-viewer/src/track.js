// 沿路徑或面移動：算法與 crates/geom/src/interact 的 track、surface、track_drag 相同。

import { IDENTITY, add, cross, dist, dot, inverse, len, lerp, normalize, scale, sub, vector } from './vec.js';

const SMOOTH = Math.cos((20 * Math.PI) / 180);
const CREASE = Math.cos((40 * Math.PI) / 180);
const SAME_SIDE = -0.3;
const REACH = 1 / 8;
const SCAN = 16;
const PATH_STEPS = 12;
const SURFACE_STEPS = 40;
const STRIDE = 1 / 20;
const GOLDEN = 0.6180339887498948;

export const makeTrack = (t) => (t.kind === 'path' ? new Path(t) : new Surface(t));

const axes = (x, y, z) => [...x, 0, ...y, 0, ...z, 0, 0, 0, 0, 1];

function place(at, frame, follow) {
  const out = (follow ? frame : IDENTITY).slice();
  out[12] = at[0];
  out[13] = at[1];
  out[14] = at[2];
  return out;
}

function anyPerpendicular(d) {
  return normalize(cross(Math.abs(d[2]) < 0.9 ? [0, 0, 1] : [1, 0, 0], d)) || [1, 0, 0];
}

class Path {
  constructor({ points, up, closed, follow }) {
    Object.assign(this, { points, up, closed, follow });
    this.at = [0];
    const dirs = [];
    for (let i = 1; i < points.length; i++) {
      const d = sub(points[i], points[i - 1]);
      this.at.push(this.at[i - 1] + len(d));
      dirs.push(normalize(d) || [1, 0, 0]);
    }
    const n = dirs.length;
    const bend = (a, b) => (dot(dirs[a], dirs[b]) > SMOOTH && normalize(add(dirs[a], dirs[b]))) || dirs[a];
    this.tangents = dirs.map((d, i) => [
      i > 0 ? bend(i, i - 1) : closed ? bend(i, n - 1) : d,
      i + 1 < n ? bend(i, i + 1) : closed ? bend(i, 0) : d,
    ]);
    this.length = this.at[n];
  }

  joint(v) {
    const { at, up, points, length } = this;
    const s = this.closed ? ((v[0] % length) + length) % length : Math.min(Math.max(v[0], 0), length);
    let [lo, hi] = [0, at.length - 1];
    while (hi - lo > 1) {
      const mid = (lo + hi) >> 1;
      if (at[mid] <= s) lo = mid;
      else hi = mid;
    }
    const span = at[lo + 1] - at[lo];
    const u = span > 0 ? (s - at[lo]) / span : 0;
    const [t0, t1] = this.tangents[lo];
    const x = normalize(lerp(t0, t1, u)) || t0;
    const top = up.length === 1 ? up[0] : lerp(up[lo], up[lo + 1], u);
    const z = normalize(sub(top, scale(x, dot(top, x)))) || anyPerpendicular(x);
    return place(lerp(points[lo], points[lo + 1], u), axes(x, cross(z, x), z), this.follow);
  }

  /// 讓 `error(值)` 變小；從目前位置連續走過去，不跳到路徑的另一處。
  drag(start, dofs, clamp, error) {
    const at = (s) => [clamp(dofs[0], s), ...start.slice(1)];
    const err = (s) => error(at(s));
    const step = (this.length * REACH) / SCAN;
    let s = start[0];
    let best = err(s);
    for (let i = 0; i < PATH_STEPS; i++) {
      let [near, low] = [s, best];
      for (let k = -SCAN; k <= SCAN; k++) {
        if (k === 0) continue;
        const c = at(s + step * k)[0];
        const e = err(c);
        if (e < low - 1e-9) [near, low] = [c, e];
      }
      const c = golden(at(near - step)[0], at(near + step)[0], err);
      const e = err(c);
      if (e < low) [near, low] = [c, e];
      const gain = best - low;
      if (gain <= 0) break;
      [s, best] = [near, low];
      if (gain < 1e-7 * (1 + best)) break;
    }
    return at(s);
  }
}

function golden(lo, hi, error) {
  let a = hi - (hi - lo) * GOLDEN;
  let b = lo + (hi - lo) * GOLDEN;
  let [ea, eb] = [error(a), error(b)];
  for (let i = 0; i < 40; i++) {
    if (ea < eb) {
      [hi, b, eb] = [b, a, ea];
      a = hi - (hi - lo) * GOLDEN;
      ea = error(a);
    } else {
      [lo, a, ea] = [a, b, eb];
      b = lo + (hi - lo) * GOLDEN;
      eb = error(b);
    }
  }
  return (lo + hi) * 0.5;
}

class Surface {
  constructor({ points, tris, axis, up, follow }) {
    Object.assign(this, { axis, up, follow });
    const key = (p) => p.map((v) => Math.round(v * 1000)).join();
    const around = new Map();
    this.tris = [];
    for (const t of tris) {
      const p = t.map((i) => points[i]);
      const area = cross(sub(p[1], p[0]), sub(p[2], p[0]));
      const face = normalize(area);
      if (!face) continue;
      for (const c of p) {
        const k = key(c);
        if (!around.has(k)) around.set(k, []);
        around.get(k).push([face, len(area)]);
      }
      const center = scale(add(add(p[0], p[1]), p[2]), 1 / 3);
      this.tris.push({ p, face, center, radius: Math.max(...p.map((c) => dist(c, center))) });
    }
    const lo = [Infinity, Infinity, Infinity];
    const hi = [-Infinity, -Infinity, -Infinity];
    for (const t of this.tris) {
      t.n = t.p.map((c) => {
        for (let k = 0; k < 3; k++) {
          lo[k] = Math.min(lo[k], c[k]);
          hi[k] = Math.max(hi[k], c[k]);
        }
        let sum = [0, 0, 0];
        for (const [n, w] of around.get(key(c))) if (dot(n, t.face) > CREASE) sum = add(sum, scale(n, w));
        return normalize(sum) || t.face;
      });
    }
    this.size = this.tris.length ? dist(lo, hi) : 0;
  }

  nearest(p, side) {
    let best = Infinity;
    let hit = null;
    for (const t of this.tris) {
      if (dist(p, t.center) - t.radius >= best || (side && dot(side, t.face) < SAME_SIDE)) continue;
      const w = closest(p, t.p);
      const at = blend(t.p, w);
      const gap = dist(p, at);
      if (gap < best - 1e-9) {
        best = gap;
        hit = { point: at, normal: normalize(blend(t.n, w)) || t.face };
      }
    }
    return hit;
  }

  frame(n) {
    const x = this.axis && normalize(cross(this.axis, n));
    if (x) return axes(x, cross(n, x), n);
    const up = normalize(this.up) || [0, 0, 1];
    const w = 1 + dot(up, n);
    if (w < 1e-9) return quat([...anyPerpendicular(up), 0]);
    const q = [...cross(up, n), w];
    const l = Math.hypot(...q);
    return quat(q.map((c) => c / l));
  }

  joint(v) {
    const p = v.slice(0, 3);
    const h = this.nearest(p);
    return h ? place(h.point, this.frame(h.normal), this.follow) : place(p, IDENTITY, false);
  }

  /// `gapAt(值)` 是抓住的點到射線的世界向量，`base` 是歸零時的座標系。
  drag(start, base, gapAt) {
    const back = inverse(base);
    if (!back) return start;
    const error = (v) => len(gapAt(v));
    let value = start;
    let best = error(value);
    for (let i = 0; i < SURFACE_STEPS; i++) {
      const hit = this.nearest(value.slice(0, 3));
      if (!hit) break;
      const gap = vector(back, gapAt(value));
      let slide = sub(gap, scale(hit.normal, dot(gap, hit.normal)));
      const far = len(slide);
      if (far < 1e-9) break;
      const reach = this.size * STRIDE;
      slide = scale(slide, Math.min(reach / far, 1));
      const next = this.step(hit, slide, gap, reach, best, error);
      if (!next) break;
      const gain = best - next[0];
      [best, value] = next;
      if (best < 1e-6 || gain < 1e-6 * (1 + best)) break;
    }
    return value;
  }

  step(hit, slide, gap, reach, best, error) {
    for (const k of [1, 0.5, 0.25, 0.1]) {
      let found = null;
      for (const q of this.candidates(hit, scale(slide, k), gap, reach * k)) {
        if (!q) continue;
        const v = [...q, 0, 0, 0];
        const e = error(v);
        if (!found || e < found[0]) found = [e, v];
      }
      if (found && found[0] < best - 1e-9) return found;
    }
    return null;
  }

  /// 可能到的位置：貼著面走、轉過邊角到相鄰的面、被邊界擋住時沿著邊界走。
  candidates(hit, step, gap, reach) {
    const to = (p) => this.nearest(p, hit.normal)?.point;
    const far = len(step);
    const ahead = add(hit.point, step);
    const flat = to(ahead);
    // 往下壓一點才轉得過邊角
    const out = [flat, to(sub(ahead, scale(hit.normal, far * 0.5)))];
    const moved = flat && sub(flat, hit.point);
    const d = moved && len(moved) < far * 0.5 && normalize(moved);
    if (d) out.push(to(add(hit.point, scale(d, Math.min(dot(gap, d), reach)))));
    return out;
  }
}

function quat([x, y, z, w]) {
  return [
    1 - 2 * (y * y + z * z), 2 * (x * y + z * w), 2 * (x * z - y * w), 0,
    2 * (x * y - z * w), 1 - 2 * (x * x + z * z), 2 * (y * z + x * w), 0,
    2 * (x * z + y * w), 2 * (y * z - x * w), 1 - 2 * (x * x + y * y), 0,
    0, 0, 0, 1,
  ];
}

const blend = (v, w) => add(add(scale(v[0], w[0]), scale(v[1], w[1])), scale(v[2], w[2]));

/// 三角形上離 `p` 最近的點，以三個角的權重表示。
function closest(p, t) {
  const ab = sub(t[1], t[0]);
  const ac = sub(t[2], t[0]);
  const to = (c) => [dot(ab, sub(p, c)), dot(ac, sub(p, c))];
  const [d1, d2] = to(t[0]);
  if (d1 <= 0 && d2 <= 0) return [1, 0, 0];
  const [d3, d4] = to(t[1]);
  if (d3 >= 0 && d4 <= d3) return [0, 1, 0];
  const vc = d1 * d4 - d3 * d2;
  if (vc <= 0 && d1 >= 0 && d3 <= 0) return [1 - d1 / (d1 - d3), d1 / (d1 - d3), 0];
  const [d5, d6] = to(t[2]);
  if (d6 >= 0 && d5 <= d6) return [0, 0, 1];
  const vb = d5 * d2 - d1 * d6;
  if (vb <= 0 && d2 >= 0 && d6 <= 0) return [1 - d2 / (d2 - d6), 0, d2 / (d2 - d6)];
  const va = d3 * d6 - d5 * d4;
  if (va <= 0 && d4 >= d3 && d5 >= d6) {
    const w = (d4 - d3) / (d4 - d3 + (d5 - d6));
    return [0, 1 - w, w];
  }
  const k = 1 / (va + vb + vc);
  return [1 - (vb + vc) * k, vb * k, vc * k];
}
