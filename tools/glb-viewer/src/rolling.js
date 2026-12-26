// 圓球與圓柱的滾動。對應 `crates/sim/src/physics/rolling.rs`；改一邊要一起改另一邊。
//
// 滾動阻力：引擎沒有，不加的話圓球在平地上永遠不會停。
// 重算接觸：物件只動一點點時引擎沿用舊的接觸點，圓柱會被落後的接觸點越推越快。
// 圓柱繞自己的軸轉多少外形都一樣，每步把外形轉開一點，引擎就會重算。

/// 滾動阻力係數；坡度比這個還小時停得住。
const RESIST = 0.005;
/// 每步來回轉開這麼多（弧度）；超過引擎沿用接觸點的 1 度。
const TURN = 0.02;
/// 表面滾動比這個慢（m/s）就不必重算，才停得下來。
const CREEP = 0.002;

const dot = (a, b) => a.x * b.x + a.y * b.y + a.z * b.z;
const cross = (a, b) => ({ x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x });

/// 向量照四元數轉。
function turned(q, v) {
  const t = cross(q, v);
  const u = cross(q, t);
  return { x: v.x + 2 * (q.w * t.x + u.x), y: v.y + 2 * (q.w * t.y + u.y), z: v.z + 2 * (q.w * t.z + u.z) };
}

/// 整個就是一顆圓球或一根圓柱的才會滾。`axis` 是物件自己座標裡的軸，圓球沒有。
export function roller(parts) {
  const p = parts?.length === 1 && parts[0].radius ? parts[0] : null;
  if (!p) return null;
  const at = { x: p.at[0], y: p.at[1], z: p.at[2] };
  if (!p.turn) return { at, radius: p.radius, axis: null };
  const [x, y, z, w] = p.turn;
  const base = { x, y, z, w };
  const border = p.border ?? 0;
  return { at, radius: p.radius + border, half: p.half + border, border, base, axis: turned(base, { x: 0, y: 1, z: 0 }) };
}

/// 圓柱外形放在物件裡的位置，再繞自己的軸轉 `angle`。
function seat({ collider }, { at, base, axis }, angle = 0) {
  const s = Math.sin(angle / 2);
  const [a, w] = [{ x: axis.x * s, y: axis.y * s, z: axis.z * s }, Math.cos(angle / 2)];
  const c = cross(a, base);
  collider.setTranslationWrtParent(at);
  collider.setRotationWrtParent({
    x: w * base.x + base.w * a.x + c.x,
    y: w * base.y + base.w * a.y + c.y,
    z: w * base.z + base.w * a.z + c.z,
    w: w * base.w - dot(a, base),
  });
}

/// 引擎算圓角圓柱的重量只看裡面那一層，改照外圍的大圓柱算；`density` 已含實際體積的修正。
export function weigh(collider, roll, density) {
  if (!roll?.border || !density) return;
  const { radius, half } = roll;
  const mass = density * Math.PI * radius ** 2 * half * 2;
  const across = mass * (radius ** 2 / 4 + half ** 2 / 3);
  const inertia = { x: across, y: (mass * radius ** 2) / 2, z: across };
  collider.setMassProperties(mass, { x: 0, y: 0, z: 0 }, inertia, { x: 0, y: 0, z: 0, w: 1 });
}

/// 剛換上圓柱外形：放好位置並更新重心，不然要到下一步才知道重心在哪。
export function mount(b, roll) {
  if (!roll?.axis) return;
  seat(b, roll);
  b.rb.recomputeMassPropertiesFromColliders();
}

/// 步進前：把圓柱的外形轉開一點。
export function refresh(b, step) {
  const { rb } = b;
  const { radius, axis } = b.roll;
  if (!axis || rb.isSleeping()) return;
  const q = rb.rotation();
  if (Math.abs(dot(rb.angvel(), turned(q, axis))) * radius < CREEP) return;
  seat(b, b.roll, (step % 2 ? TURN : -TURN) - 2 * Math.atan2(dot(q, axis), q.w));
}

/// 步進後：碰著東西的慢下來。
export function resist({ rb, roll: { radius, axis } }, gravity, dt) {
  if (rb.isSleeping()) return;
  const w = rb.angvel();
  const n = axis && turned(rb.rotation(), axis);
  const spin = n ? dot(w, n) : Math.hypot(w.x, w.y, w.z);
  if (!spin) return;
  const pull = Math.hypot(gravity.x, gravity.y, gravity.z) * rb.gravityScale();
  // 轉動慣量：圓球 2/5、圓柱 1/2 乘 m·r²
  const lost = (RESIST * pull * dt) / ((n ? 0.5 : 0.4) * radius);
  const k = Math.min(lost / Math.abs(spin), 1);
  const cut = n ? { x: n.x * spin, y: n.y * spin, z: n.z * spin } : w;
  rb.setAngvel({ x: w.x - cut.x * k, y: w.y - cut.y * k, z: w.z - cut.z * k }, false);
}

/// 動能加位能（每公斤的兩倍）。
function energy({ rb, roll: { radius, half, axis } }, gravity) {
  const [v, w] = [rb.linvel(), rb.angvel()];
  const spin = dot(w, turned(rb.rotation(), axis));
  const across = radius ** 2 / 4 + half ** 2 / 3;
  const moving = dot(v, v) + (radius ** 2 / 2) * spin ** 2 + across * Math.max(dot(w, w) - spin ** 2, 0);
  return { moving, all: moving - 2 * dot(gravity, rb.worldCom()) };
}

export const before = (b, gravity) => (b.roll.axis && !b.rb.isSleeping() ? energy(b, gravity).all : null);

/// 慢到不重算接觸時會被落後的接觸點推，單精度算出的接觸方向每步也差一點；碰著不動的東西時能量不能變多。
export function settle(b, was, gravity) {
  if (was === null || b.rb.isSleeping()) return;
  const { moving, all } = energy(b, gravity);
  if (all <= was || !moving) return;
  const k = Math.sqrt(Math.max(1 - (all - was) / moving, 0));
  const [v, w] = [b.rb.linvel(), b.rb.angvel()];
  b.rb.setLinvel({ x: v.x * k, y: v.y * k, z: v.z * k }, false);
  b.rb.setAngvel({ x: w.x * k, y: w.y * k, z: w.z * k }, false);
}
