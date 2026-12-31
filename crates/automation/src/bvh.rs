//! 光線找三角形用的樹（BVH）。CPU 直接走這棵樹，GPU 版拿同一棵攤平上傳。
//!
//! 切的時候比較各種切法「射線平均要檢查幾個東西」（表面積估計，分格近似，Wald 2007），
//! 挑最省的；走的時候先走靠近射線起點的那一半，找到近的以後遠的就能略過。

use crate::pathtrace::{P3, cross, dot, sub};
use crate::raster::Scene;

/// 每個方向分成幾格來比較切法。
const BINS: usize = 16;
/// 一個葉節點最多幾個三角形。
const LEAF: usize = 8;
/// 超過這個深度就對半切，樹才不會深到走訪的堆疊放不下。
const DEEP: u32 = 32;
/// 走訪堆疊的大小；深度最多 `DEEP` 加上對半切的層數，不會超過。
const STACK: usize = 64;
/// 不透明的面讓玻璃先：玻璃貼著桌面放時，兩個面一樣遠，每次都要先穿出玻璃。
const GLASS_FIRST: f64 = 2e-4;

/// `count > 0` 是葉節點，三角形是 `tris[a..a+count]`；否則左邊緊接在後，右邊是 `a`，
/// `axis` 是切的方向（左邊在小的那一側）。
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub lo: P3,
    pub hi: P3,
    pub a: u32,
    pub count: u32,
    pub axis: u8,
}

/// 照葉節點順序排好的三角形，只留找交點要用的。
struct Tri {
    corner: P3,
    e1: P3,
    e2: P3,
    glass: bool,
    id: u32,
}

pub(crate) struct Bvh {
    pub nodes: Vec<Node>,
    tris: Vec<Tri>,
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: P3,
    hi: P3,
}

impl Bounds {
    const NONE: Self = Self { lo: [f64::INFINITY; 3], hi: [f64::NEG_INFINITY; 3] };

    fn grow(&mut self, p: P3) {
        for k in 0..3 {
            self.lo[k] = self.lo[k].min(p[k]);
            self.hi[k] = self.hi[k].max(p[k]);
        }
    }

    fn join(&mut self, o: &Self) {
        for k in 0..3 {
            self.lo[k] = self.lo[k].min(o.lo[k]);
            self.hi[k] = self.hi[k].max(o.hi[k]);
        }
    }

    /// 表面積的一半；射線碰到這個盒子的機會和它成正比。
    fn area(&self) -> f64 {
        let [x, y, z] = sub(self.hi, self.lo);
        if x < 0.0 { 0.0 } else { x * y + y * z + z * x }
    }
}

struct Item {
    id: u32,
    mid: P3,
    bounds: Bounds,
}

/// 一條射線；`inv` 是方向的倒數，方向是 0 的軸換成很大的數。
struct Ray {
    o: P3,
    d: P3,
    inv: P3,
}

impl Ray {
    fn new(o: P3, d: P3) -> Self {
        let inv = d.map(|v| if v.abs() < 1e-12 { 1e12_f64.copysign(v) } else { 1.0 / v });
        Self { o, d, inv }
    }

    /// 在 `far` 以前碰得到盒子。
    fn meets(&self, n: &Node, far: f64) -> bool {
        let (mut t0, mut t1) = (0.0_f64, far);
        for k in 0..3 {
            let (a, b) = ((n.lo[k] - self.o[k]) * self.inv[k], (n.hi[k] - self.o[k]) * self.inv[k]);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
        // 留一點誤差，剛好在盒子邊上的才不會漏掉
        t0 <= t1 * (1.0 + 8.0 * f64::EPSILON) + 1e-9
    }

    fn hit(&self, t: &Tri) -> Option<f64> {
        let p = cross(self.d, t.e2);
        let det = dot(t.e1, p);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let tv = sub(self.o, t.corner);
        let u = dot(tv, p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = cross(tv, t.e1);
        let w = dot(self.d, q) * inv;
        if w < 0.0 || u + w > 1.0 {
            return None;
        }
        let far = dot(t.e2, q) * inv;
        (far > 1e-6).then_some(far)
    }
}

impl Bvh {
    pub(crate) fn new(scene: &Scene) -> Self {
        let mut items: Vec<Item> = scene
            .triangles
            .iter()
            .enumerate()
            .map(|(id, (v, _, _))| {
                let mut bounds = Bounds::NONE;
                v.iter().for_each(|p| bounds.grow(*p));
                let mid = std::array::from_fn(|k| (bounds.lo[k] + bounds.hi[k]) * 0.5);
                Item { id: id as u32, mid, bounds }
            })
            .collect();
        let mut out = Self { nodes: Vec::with_capacity(items.len()), tris: Vec::with_capacity(items.len()) };
        if !items.is_empty() {
            out.add(scene, &mut items, 0);
        }
        out
    }

    /// 每個葉節點位置放的是場景裡第幾個三角形。
    pub(crate) fn order(&self) -> impl Iterator<Item = usize> {
        self.tris.iter().map(|t| t.id as usize)
    }

    fn add(&mut self, scene: &Scene, items: &mut [Item], depth: u32) {
        let mut all = Bounds::NONE;
        items.iter().for_each(|i| all.join(&i.bounds));
        let at = self.nodes.len();
        let (lo, hi) = (all.lo, all.hi);
        self.nodes.push(Node { lo, hi, a: self.tris.len() as u32, count: items.len() as u32, axis: 0 });
        let Some((axis, mid)) = split(items, &all, depth) else {
            self.tris.extend(items.iter().map(|i| {
                let (v, _, mat) = &scene.triangles[i.id as usize];
                Tri { corner: v[0], e1: sub(v[1], v[0]), e2: sub(v[2], v[0]), glass: mat.is_glass(), id: i.id }
            }));
            return;
        };
        let (left, right) = items.split_at_mut(mid);
        self.add(scene, left, depth + 1);
        let second = self.nodes.len() as u32;
        self.add(scene, right, depth + 1);
        self.nodes[at] = Node { lo, hi, a: second, count: 0, axis: axis as u8 };
    }

    /// 由近到遠走過碰得到的葉節點。`leaf` 回傳之後只要看多遠以內，負的就是不用找了。
    fn walk(&self, ray: &Ray, mut leaf: impl FnMut(&[Tri]) -> f64) {
        let mut far = f64::INFINITY;
        let mut stack = [0u32; STACK];
        let mut top = usize::from(!self.nodes.is_empty());
        while top > 0 {
            top -= 1;
            let at = stack[top];
            let n = &self.nodes[at as usize];
            if !ray.meets(n, far) {
                continue;
            }
            if n.count > 0 {
                far = leaf(&self.tris[n.a as usize..(n.a + n.count) as usize]);
                if far < 0.0 {
                    return;
                }
                continue;
            }
            let (near, later) = if ray.d[n.axis as usize] < 0.0 { (n.a, at + 1) } else { (at + 1, n.a) };
            stack[top] = later;
            stack[top + 1] = near;
            top += 2;
        }
    }

    /// 最近的一面：`(距離, 第幾個三角形)`；`skip` 是剛穿過、不要再打到的那一面。
    /// 一樣遠時取編號小的，結果和樹怎麼切無關。
    pub(crate) fn nearest(&self, o: P3, d: P3, skip: Option<usize>) -> Option<(f64, usize)> {
        let ray = Ray::new(o, d);
        let skip = skip.map_or(u32::MAX, |s| s as u32);
        let mut best = (f64::INFINITY, 0.0, u32::MAX);
        self.walk(&ray, |tris| {
            for t in tris.iter().filter(|t| t.id != skip) {
                let Some(depth) = ray.hit(t) else { continue };
                let order = if t.glass { depth } else { depth + GLASS_FIRST };
                if order < best.0 || (order == best.0 && t.id < best.2) {
                    best = (order, depth, t.id);
                }
            }
            best.0
        });
        (best.2 != u32::MAX).then_some((best.1, best.2 as usize))
    }

    /// 沿路每一面都交給 `each`，回傳 false 就不用再找。
    pub(crate) fn through(&self, o: P3, d: P3, mut each: impl FnMut(usize) -> bool) {
        let ray = Ray::new(o, d);
        self.walk(&ray, |tris| {
            let go = tris.iter().all(|t| ray.hit(t).is_none() || each(t.id as usize));
            if go { f64::INFINITY } else { -1.0 }
        });
    }
}

/// 怎麼切最省：回傳方向和左邊幾個（已經排好），不值得切為 None。
fn split(items: &mut [Item], all: &Bounds, depth: u32) -> Option<(usize, usize)> {
    let n = items.len();
    if n <= 1 {
        return None;
    }
    let mut mids = Bounds::NONE;
    items.iter().for_each(|i| mids.grow(i.mid));
    let wide = sub(mids.hi, mids.lo);
    let longest = (0..3).fold(0, |a, k| if wide[k] > wide[a] { k } else { a });
    let half = |items: &mut [Item]| {
        items.select_nth_unstable_by(n / 2, |a, b| a.mid[longest].total_cmp(&b.mid[longest]));
        Some((longest, n / 2))
    };
    if depth >= DEEP {
        return if n <= LEAF { None } else { half(items) };
    }
    let best = (0..3)
        .filter(|k| wide[*k] > 1e-12)
        .map(|k| cheapest(items, k, mids.lo[k], wide[k]))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((cost, axis, cut)) = best else {
        return if n <= LEAF { None } else { half(items) };
    };
    // 切開要多檢查兩個盒子，約等於一個三角形
    if n <= LEAF && cost / all.area().max(1e-30) + 1.0 >= n as f64 {
        return None;
    }
    let (lo, size) = (mids.lo[axis], wide[axis]);
    let mut left = 0;
    for i in 0..n {
        if bin(items[i].mid[axis], lo, size) < cut {
            items.swap(i, left);
            left += 1;
        }
    }
    if left == 0 || left == n { half(items) } else { Some((axis, left)) }
}

fn bin(v: f64, lo: f64, size: f64) -> usize {
    (((v - lo) / size * BINS as f64) as usize).min(BINS - 1)
}

/// 沿一個方向切哪一格最省：`(兩邊面積乘數量的和, 方向, 第幾格開始歸右邊)`。
fn cheapest(items: &[Item], axis: usize, lo: f64, size: f64) -> (f64, usize, usize) {
    let mut bins = [(Bounds::NONE, 0u32); BINS];
    for i in items {
        let b = &mut bins[bin(i.mid[axis], lo, size)];
        b.0.join(&i.bounds);
        b.1 += 1;
    }
    let cost = |b: &(Bounds, u32)| if b.1 == 0 { 0.0 } else { b.0.area() * f64::from(b.1) };
    // right[i] 是第 i 格以後全部的代價
    let mut right = [0.0; BINS + 1];
    let mut sum = (Bounds::NONE, 0);
    for i in (0..BINS).rev() {
        sum.0.join(&bins[i].0);
        sum.1 += bins[i].1;
        right[i] = cost(&sum);
    }
    let mut left = (Bounds::NONE, 0);
    let mut best = (f64::INFINITY, axis, 1);
    for i in 1..BINS {
        left.0.join(&bins[i - 1].0);
        left.1 += bins[i - 1].1;
        let total = cost(&left) + right[i];
        if total < best.0 {
            best = (total, axis, i);
        }
    }
    best
}

#[cfg(test)]
#[path = "bvh_tests.rs"]
mod tests;
