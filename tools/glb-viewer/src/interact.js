// 互動節點的計算：由各自由度的值算出物件姿態，以及由滑鼠射線反推值。
// 算法與 crates/geom/src/interact 相同；兩邊都要通過 test/interact-cases.json。
// 座標是 mm、Z 朝上；矩陣欄優先，角度是度。

const MAX_CHAIN = 256;
const AXES = 6;
const MAX_STEPS = 40;
const DAMPING = 1e-3;
const MIN_VISIBLE = 0.05;
const MAX_TURN_DEG = 20;
const PROBES_DEG = [4, -4, 15, -15];
const UNIT = [
  [1, 0, 0],
  [0, 1, 0],
  [0, 0, 1],
];
const RAD = Math.PI / 180;

export const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];

const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const scale = (a, k) => [a[0] * k, a[1] * k, a[2] * k];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const len = (a) => Math.hypot(a[0], a[1], a[2]);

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

function vector(m, v) {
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

function rotation(axis, deg) {
  const c = Math.cos(deg * RAD);
  const s = Math.sin(deg * RAD);
  const [i, j] = [(axis + 1) % 3, (axis + 2) % 3];
  const out = IDENTITY.slice();
  out[i * 4 + i] = c;
  out[i * 4 + j] = s;
  out[j * 4 + i] = -s;
  out[j * 4 + j] = c;
  return out;
}

/// 先平移，再依 X、Y、Z 旋轉。
function joint(v) {
  const out = mul(mul(rotation(0, v[3]), rotation(1, v[4])), rotation(2, v[5]));
  out[12] = v[0];
  out[13] = v[1];
  out[14] = v[2];
  return out;
}

function jointAxis(base, v, axis) {
  const origin = point(base, [v[0], v[1], v[2]]);
  let dir = UNIT[axis % 3];
  if (axis === 4) dir = vector(rotation(0, v[3]), UNIT[1]);
  if (axis === 5) dir = vector(mul(rotation(0, v[3]), rotation(1, v[4])), UNIT[2]);
  return [origin, vector(base, dir)];
}

const isOpen = (dof) => dof.kind !== 'fixed';
const clamp = (dof, v) => (dof.kind === 'range' ? Math.min(Math.max(v, dof.min), dof.max) : v);

/// `setup` 是匯出時寫進設定的 `interact`；`values` 是每個節點六個值的陣列。
export class Linkage {
  constructor(setup) {
    this.objects = setup.objects;
    this.nodes = setup.nodes;
    this.nodeOf = new Map(this.nodes.map((n, i) => [n.object, i]));
  }

  home() {
    return this.nodes.map((n) => n.value.slice());
  }

  /// 物件直接跟著誰動：「接在」的物件優先，否則是上一層。
  carrier(object) {
    const node = this.nodes[this.nodeOf.get(object)];
    return (node && node.attach) ?? this.objects[object].parent;
  }

  /// 拖這個物件時會動的節點；自己不能動就往承載的物件找，沒有時回 -1。
  draggable(object) {
    for (let i = 0; i < MAX_CHAIN && object != null; i++) {
      const n = this.nodeOf.get(object);
      if (n !== undefined && this.nodes[n].dofs.some(isOpen)) return n;
      object = this.carrier(object);
    }
    return -1;
  }

  /// 有節點的物件在 `values` 下的世界矩陣與上一層的世界矩陣。
  poses(values) {
    const memo = new Map();
    return this.nodes.map((n) => {
      const parent = this.objects[n.object].parent;
      return {
        object: n.object,
        world: this.world(n.object, values, memo, 0),
        parent: parent == null ? IDENTITY : this.world(parent, values, memo, 0),
      };
    });
  }

  world(object, values, memo, depth) {
    if (memo.has(object)) return memo.get(object);
    const rest = this.objects[object].rest;
    if (depth > MAX_CHAIN) return rest;
    let out = mul(this.carried(object, values, memo, depth), rest);
    const i = this.nodeOf.get(object);
    if (i !== undefined) {
      const n = this.nodes[i];
      // frame 是模型位置（值為 n.value）時的節點座標系
      const own = mul(mul(mul(n.frame, inverse(joint(n.value))), joint(values[i])), inverse(n.frame));
      out = mul(mul(this.carried(object, values, memo, depth), own), rest);
    }
    memo.set(object, out);
    return out;
  }

  /// 承載的物件從模型位置移動了多少。
  carried(object, values, memo, depth) {
    const c = this.carrier(object);
    if (c == null) return IDENTITY;
    const back = inverse(this.objects[c].rest);
    return back ? mul(this.world(c, values, memo, depth + 1), back) : IDENTITY;
  }

  /// 節點歸零時的座標系，已跟著承載的物件移動。
  base(i, values) {
    const n = this.nodes[i];
    return mul(mul(this.carried(n.object, values, new Map(), 0), n.frame), inverse(joint(n.value)));
  }

  /// 記住按下時抓住的世界點，回傳拖拉用的資料。
  grab(i, values, at) {
    const base = this.base(i, values);
    return { node: i, base, local: point(inverse(mul(base, joint(values[i]))), at) };
  }

  /// 把抓住的點拖向射線 `{orig, dir}`，回傳這個節點新的六個值。
  drag(grab, ray, start) {
    return dragTo(this.nodes[grab.node].dofs, grab, ray, start);
  }
}

function gap(ray, p) {
  const rel = sub(p, ray.orig);
  return sub(scale(ray.dir, dot(rel, ray.dir)), rel);
}

/// 各自由度移動一個單位時抓取點在畫面上的位移；看不出移動的不採用。
function columns(dofs, base, value, p, ray) {
  const out = [];
  for (let axis = 0; axis < AXES; axis++) {
    if (!isOpen(dofs[axis])) continue;
    let [origin, motion] = jointAxis(base, value, axis);
    let unit = 1;
    if (axis >= 3) {
      const arc = cross(motion, sub(p, origin));
      const radius = len(arc);
      if (radius < 1e-6) continue;
      motion = scale(arc, 1 / radius);
      unit = 1 / radius / RAD;
    }
    const dir = sub(motion, scale(ray.dir, dot(motion, ray.dir)));
    if (len(dir) >= MIN_VISIBLE) out.push({ axis, dir, unit });
  }
  return out;
}

function leastSquares(cols, e, view) {
  const side = cross(Math.abs(view[2]) < 0.9 ? UNIT[2] : UNIT[0], view);
  const u = scale(side, 1 / len(side));
  const w = cross(view, u);
  let [a, b, d] = [DAMPING, 0, DAMPING];
  for (const c of cols) {
    const [x, y] = [dot(c.dir, u), dot(c.dir, w)];
    a += x * x;
    b += x * y;
    d += y * y;
  }
  const det = a * d - b * b;
  const [ex, ey] = [dot(e, u), dot(e, w)];
  const k = add(scale(u, (d * ex - b * ey) / det), scale(w, (a * ey - b * ex) / det));
  return cols.map((c) => dot(c.dir, k));
}

/// 一步的增量；已頂到範圍邊界又要往外的自由度排除後重算。
function step(dofs, base, value, p, ray) {
  let cols = columns(dofs, base, value, p, ray);
  const e = gap(ray, p);
  for (;;) {
    const out = new Array(AXES).fill(0);
    leastSquares(cols, e, ray.dir).forEach((s, i) => {
      out[cols[i].axis] = s * cols[i].unit;
    });
    const kept = cols.filter(({ axis }) => out[axis] === 0 || clamp(dofs[axis], value[axis] + out[axis]) !== value[axis]);
    if (kept.length === cols.length) {
      const turn = Math.max(...out.slice(3).map(Math.abs));
      return turn > MAX_TURN_DEG ? out.map((v) => (v * MAX_TURN_DEG) / turn) : out;
    }
    cols = kept;
  }
}

function dragTo(dofs, grab, ray, start) {
  const at = (v) => point(mul(grab.base, joint(v)), grab.local);
  const error = (v) => len(gap(ray, at(v)));
  let value = start.slice();
  let best = error(value);
  for (let n = 0; n < MAX_STEPS; n++) {
    const delta = step(dofs, grab.base, value, at(value), ray);
    let next = null;
    for (const k of [1, 0.5, 0.25, 0.1, 0.03]) {
      const v = value.map((x, i) => (delta[i] === 0 ? x : clamp(dofs[i], x + delta[i] * k)));
      const err = error(v);
      if (err < best - 1e-9) {
        next = [err, v];
        break;
      }
    }
    next = next || probe(dofs, value, best, error);
    if (!next) break;
    const gain = best - next[0];
    [best, value] = next;
    if (best < 1e-6 || gain < 1e-7 * (1 + best)) break;
  }
  return value;
}

/// 抓取點剛好朝著視線動時算不出方向：往兩邊各轉一點看哪邊比較接近。
function probe(dofs, value, best, error) {
  let found = null;
  for (let axis = 3; axis < AXES; axis++) {
    if (!isOpen(dofs[axis])) continue;
    for (const deg of PROBES_DEG) {
      const v = value.slice();
      v[axis] = clamp(dofs[axis], v[axis] + deg);
      const err = error(v);
      if (err < best * 0.999 - 1e-6 && (!found || err < found[0])) found = [err, v];
    }
  }
  return found;
}
