//! 一條相機射線在場景裡怎麼走：漫反射、金屬、玻璃（折射與反射）、亮光漆、太陽的亮點。
//! GPU 版（pathtrace-gpu 的 `pathtrace.wgsl`）是同一套規則，改這裡要一起改。
//!
//! 從相機看過去的第一個表面分開記（[`Seen`]），給降噪認邊緣用；隔著透明玻璃時記的是
//! 玻璃後面的東西。玻璃和漆面上的倒影另外走一條射線，不和底下的顏色混在一起降噪。

use crate::denoise::{FROST, gloss};
use crate::pathtrace::{Node, P3, Rng, add, cross, dot, env, hit_tri, intersect, mul, norm, ray_box, srgb, sub};
use crate::raster::{Scene, TriMat};
use crate::smooth::{curve, outward, toward};
use crate::sunlight::{POWER, PROBE, Sun, highlight};

/// 漫反射、金屬反射最多彈幾次。
const BOUNCES: usize = 3;
/// 最多穿過幾個玻璃面。
const PASSES: usize = 8;
/// 玻璃和漆面的倒影最多另外走幾條。
const SIDES: usize = 3;
/// 玻璃的折射率。
const GLASS: f64 = 1.5;
const EPS: f64 = 1e-4;

/// 一條射線看到的東西，拆成直接的光和反彈來的光（降噪只處理後者）。
#[derive(Default)]
pub(crate) struct Seen {
    pub direct: P3,
    pub indirect: P3,
    pub normal: P3,
    pub albedo: P3,
    pub depth: f64,
    pub gloss: f32,
    pub hit: bool,
}

/// 三角形材質換成算光用的線性數值。
pub(crate) struct Surface {
    base: P3,
    metalness: f64,
    rough: f64,
    coat: f64,
    coat_rough: f64,
    emissive: P3,
    opacity: f64,
    glass: bool,
}

impl Surface {
    pub(crate) fn new(color: [u8; 3], mat: &TriMat) -> Self {
        let unit = |v: f32| f64::from(v).clamp(0.0, 1.0);
        Self {
            base: color.map(srgb),
            metalness: unit(mat.metalness),
            rough: unit(mat.roughness).max(0.03),
            coat: unit(mat.clearcoat),
            coat_rough: unit(mat.coat_roughness),
            emissive: mat.emissive.map(f64::from),
            opacity: unit(mat.opacity),
            glass: mat.is_glass(),
        }
    }

    fn metal(&self) -> bool {
        self.metalness > 0.5
    }

    /// 穿過一面玻璃後剩下的顏色；越不透明染得越深。
    fn tint(&self) -> P3 {
        self.base.map(|c| c.powf(self.opacity))
    }

    /// 玻璃本身看起來像實體的比例；不透明度一半以下完全是玻璃。
    fn body(&self) -> f64 {
        (self.opacity * 2.0 - 1.0).max(0.0)
    }

    /// 影子裡穿過這一面後剩下的光。
    fn shade(&self) -> P3 {
        if self.glass { mul(self.tint(), 0.96 * (1.0 - self.body())) } else { [0.0; 3] }
    }
}

struct Side {
    from: P3,
    to: P3,
    weight: P3,
    haze: f64,
}

struct Hit {
    at: P3,
    /// 圓滑過的方向，朝向射線來的那一側；照光、反射、折射用。
    n: P3,
    /// 小平面真正的方向；分裡外、移開起點用。
    face: P3,
    /// 影子從這裡開始算。
    open: P3,
    depth: f64,
    /// 從外面打到（不是從玻璃裡面出去）。
    front: bool,
    tri: usize,
    surface: Surface,
}

pub(crate) struct Walker<'a> {
    pub scene: &'a Scene,
    pub root: &'a Node,
    pub sun: Sun,
    pub rng: Rng,
}

impl Hit {
    fn outside(&self) -> P3 {
        add(self.at, mul(self.face, EPS))
    }

    fn inside(&self) -> bool {
        self.surface.glass && !self.front
    }

    /// 太陽在這個表面上的亮點。`haze` 是沿路反射、散射累積的模糊，1 是完全散開：
    /// 那種情況亮點只會變成雜點，不算。
    fn gleam(&self, view: P3, sun: P3, haze: f64) -> P3 {
        let s = &self.surface;
        if haze >= 1.0 || self.inside() {
            return [0.0; 3];
        }
        let lobe = |rough: f64, f0: P3| highlight(self.n, view, sun, (rough + haze).min(1.0), f0);
        if s.glass {
            return lobe(if s.rough < 0.1 { 0.0 } else { s.rough }, [0.04; 3]);
        }
        let (f0, share) = if s.metal() { (s.base, 0.9) } else { ([0.04; 3], 1.0 - s.coat) };
        let under = mul(lobe(s.rough, f0), share);
        if s.coat > 0.0 { add(under, mul(lobe(s.coat_rough, [0.04; 3]), s.coat)) } else { under }
    }
}

fn scale(a: P3, b: P3) -> P3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

/// 斜看時反光變強（Schlick）；正面看反射 4%。
fn fresnel(cos: f64) -> f64 {
    0.04 + 0.96 * (1.0 - cos.clamp(0.0, 1.0)).powi(5)
}

fn reflect(d: P3, n: P3) -> P3 {
    sub(d, mul(n, 2.0 * dot(d, n)))
}

/// 折射後的方向；全反射時為 None。
fn refract(d: P3, n: P3, front: bool) -> Option<P3> {
    let eta = if front { 1.0 / GLASS } else { GLASS };
    let cos = -dot(d, n);
    let k = 1.0 - eta * eta * (1.0 - cos * cos);
    (k >= 0.0).then(|| norm(add(mul(d, eta), mul(n, eta * cos - k.sqrt()))))
}

impl Walker<'_> {
    /// 從相機出發看到的東西。
    pub(crate) fn look(&mut self, from: P3, to: P3) -> Seen {
        let mut seen = Seen::default();
        let mut sides = Vec::new();
        let start = Side { from, to, weight: [1.0; 3], haze: 0.0 };
        seen.indirect = self.walk(start, Some((&mut seen, &mut sides)));
        for s in sides {
            let more = self.walk(s, None);
            seen.direct = add(seen.direct, more);
        }
        seen
    }

    /// 沿路收集光。`first` 有值時，第一個表面（含）以前的光記在裡面，回傳之後反彈來的。
    fn walk(&mut self, start: Side, mut first: Option<(&mut Seen, &mut Vec<Side>)>) -> P3 {
        let Side { from: mut o, to: mut d, weight: mut left, mut haze } = start;
        let mut sum = [0.0; 3];
        let (mut bounces, mut passes, mut far) = (BOUNCES, PASSES, 0.0);
        let mut crossed = None;
        loop {
            let hit = if passes == 0 { None } else { self.hit(o, d, crossed) };
            let Some(hit) = hit else {
                let sky = scale(left, env(d));
                let to = first.as_mut().map_or(&mut sum, |(seen, _)| &mut seen.direct);
                *to = add(*to, sky);
                return sum;
            };
            far += hit.depth;
            crossed = None;
            let sun = self.sun(&hit, first.is_some());
            let gleam = scale(scale(left, sun), hit.gleam(mul(d, -1.0), self.sun.dir, haze));
            let to = first.as_mut().map_or(&mut sum, |(seen, _)| &mut seen.direct);
            *to = add(*to, gleam);
            if hit.surface.glass {
                passes -= 1;
                let (glow, next, inside) = self.through(&hit, d, sun, &mut left, &mut first);
                crossed = inside.then_some(hit.tri);
                let to = first.as_mut().map_or(&mut sum, |(seen, _)| &mut seen.direct);
                *to = add(*to, glow);
                // 磨砂玻璃本身就是要降噪的表面，後面的東西本來就是糊的
                if hit.surface.rough >= 0.1 {
                    haze += hit.surface.rough;
                    if let Some((seen, _)) = first.take_if(|_| hit.front) {
                        note(seen, hit.n, far, left, FROST);
                    }
                }
                (o, d) = next;
                continue;
            }
            if hit.surface.coat > 0.0 {
                let shine = hit.surface.coat * fresnel(-dot(d, hit.n));
                let mirror = outward(self.scatter(reflect(d, hit.n), hit.surface.coat_rough), hit.face);
                let from = hit.outside();
                let side = Side { from, to: mirror, weight: [shine; 3], haze: haze + hit.surface.coat_rough };
                if !self.split(&mut first, &mut left, side, shine) {
                    if bounces == 0 {
                        return sum;
                    }
                    bounces -= 1;
                    haze += hit.surface.coat_rough;
                    (o, d) = (from, mirror);
                    continue;
                }
            }
            let direct = scale(left, self.lit(&hit, sun));
            let s = &hit.surface;
            let albedo = if s.metal() { s.base } else { mul(s.base, 1.0 - s.metalness) };
            match first.take() {
                Some((seen, _)) => {
                    seen.direct = add(seen.direct, direct);
                    note(seen, hit.n, far, scale(left, albedo), gloss(s.metal(), s.rough as f32));
                }
                None => sum = add(sum, direct),
            }
            if bounces == 0 {
                return sum;
            }
            bounces -= 1;
            let next = self.bounce(&hit, d);
            left = scale(left, mul(albedo, if s.metal() { 0.9 } else { 0.55 }));
            haze = if s.metal() { haze + s.rough } else { 1.0 };
            (o, d) = (hit.outside(), next);
        }
    }

    fn hit(&self, o: P3, d: P3, skip: Option<usize>) -> Option<Hit> {
        let mut best = None;
        intersect(self.scene, self.root, o, d, skip, &mut best);
        let (_, depth, i) = best?;
        let (v, color, mat) = &self.scene.triangles[i];
        let out = norm(cross(sub(v[1], v[0]), sub(v[2], v[0])));
        let front = dot(out, d) <= 0.0;
        let side = if front { 1.0 } else { -1.0 };
        let (at, face) = (add(o, mul(d, depth)), mul(out, side));
        let (n, open) = match &mat.normals {
            Some(normals) => curve(v, normals, at, side),
            None => (face, at),
        };
        let (n, open) = (toward(n, mul(d, -1.0)), add(open, mul(face, EPS)));
        Some(Hit { at, n, face, open, depth, front, tri: i, surface: Surface::new(*color, mat) })
    }

    /// 走進或走出玻璃：回傳玻璃本身的亮度、下一段射線、有沒有穿過去（不是反光），
    /// `left` 換成剩下的光。
    fn through(
        &mut self,
        hit: &Hit,
        d: P3,
        sun: P3,
        left: &mut P3,
        first: &mut Option<(&mut Seen, &mut Vec<Side>)>,
    ) -> (P3, (P3, P3), bool) {
        let s = &hit.surface;
        let outside = hit.outside();
        let Some(bent) = refract(d, hit.n, hit.front) else {
            return ([0.0; 3], (outside, outward(reflect(d, hit.n), hit.face)), false);
        };
        let mut glow = [0.0; 3];
        if hit.front {
            let shine = fresnel(-dot(d, hit.n));
            let rough = if s.rough < 0.1 { 0.0 } else { s.rough };
            let mirror = outward(self.scatter(reflect(d, hit.n), rough), hit.face);
            if !self.split(first, left, Side { from: outside, to: mirror, weight: [shine; 3], haze: rough }, shine) {
                return (glow, (outside, mirror), false);
            }
            let around = mul(scale(s.base, env(hit.n)), 0.55);
            glow = scale(*left, mul(add(self.lit(hit, sun), around), s.body()));
            *left = mul(*left, 1.0 - s.body());
        }
        *left = scale(*left, s.tint());
        let bent = if s.rough < 0.1 { bent } else { self.scatter(bent, s.rough) };
        let bent = mul(outward(mul(bent, -1.0), hit.face), -1.0);
        // 起點退一點點，緊貼在玻璃後面的東西才打得到；這一面自己由 `skip` 略過
        (glow, (sub(hit.at, mul(bent, EPS)), bent), true)
    }

    /// 表面一部分反光、一部分繼續往下走。從相機看到的第一層兩邊都算（倒影另外走一條）；
    /// 之後的反彈隨機選一邊。回傳要不要繼續往下走，不要就是改走倒影。
    fn split(
        &mut self,
        first: &mut Option<(&mut Seen, &mut Vec<Side>)>,
        left: &mut P3,
        side: Side,
        shine: f64,
    ) -> bool {
        match first {
            Some((_, sides)) if sides.len() < SIDES => {
                sides.push(Side { weight: scale(*left, side.weight), ..side });
                *left = mul(*left, 1.0 - shine);
                true
            }
            Some(_) => true,
            None => self.rng.next() >= shine,
        }
    }

    /// 直接照到的光與自發光；`sun` 是照得到多少太陽。
    fn lit(&self, hit: &Hit, sun: P3) -> P3 {
        let s = &hit.surface;
        let facing = dot(hit.n, self.sun.dir).max(0.0) * POWER;
        std::array::from_fn(|k| s.base[k] * (1.0 - s.metalness) * (sun[k] * facing + 0.25) + s.emissive[k])
    }

    /// 這一點照得到多少太陽：全被擋住是 0，隔著玻璃會變暗、染色。
    /// 從相機看到的第一個表面多取幾個點，影子邊緣才乾淨。
    fn sun(&mut self, hit: &Hit, first: bool) -> P3 {
        if hit.inside() || dot(hit.n, self.sun.dir) <= 0.0 {
            return [0.0; 3];
        }
        if !first {
            let to = self.sun.aim_next();
            return self.clear(hit.open, to);
        }
        let rays = self.sun.rays;
        let (start, mut sum, mut same) = (self.clear(hit.open, self.sun.aim(0)), [0.0; 3], true);
        for k in 0..rays {
            if k == PROBE && same {
                return start;
            }
            let one = if k == 0 { start } else { self.clear(hit.open, self.sun.aim(k)) };
            same &= one == start;
            sum = add(sum, one);
        }
        mul(sum, 1.0 / f64::from(rays))
    }

    /// 往 `to` 看太陽，剩下多少光。
    fn clear(&self, o: P3, to: P3) -> P3 {
        let mut light = [1.0; 3];
        self.shadow(self.root, o, to, &mut light);
        light
    }

    fn shadow(&self, node: &Node, o: P3, to: P3, light: &mut P3) {
        if *light == [0.0; 3] || !ray_box(node, o, to, f64::INFINITY) {
            return;
        }
        for &i in &node.tris {
            let (v, color, mat) = &self.scene.triangles[i];
            if hit_tri(v, o, to).is_some() {
                *light = scale(*light, Surface::new(*color, mat).shade());
            }
        }
        for child in [&node.left, &node.right].into_iter().flatten() {
            self.shadow(child, o, to, light);
        }
    }

    /// 方向隨粗糙度散開。
    fn scatter(&mut self, d: P3, rough: f64) -> P3 {
        if rough <= 0.0 {
            return d;
        }
        let mut jitter = || (self.rng.next() - 0.5) * 2.0;
        let off = [jitter(), jitter(), jitter()];
        norm(add(d, mul(off, rough * 0.5)))
    }

    /// 金屬往反射方向，其他表面往四面八方。
    fn bounce(&mut self, hit: &Hit, d: P3) -> P3 {
        let n = hit.n;
        if hit.surface.metal() {
            return outward(self.scatter(reflect(d, n), hit.surface.rough), hit.face);
        }
        let a = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let t1 = norm(cross(a, n));
        let t2 = cross(n, t1);
        let phi = 2.0 * std::f64::consts::PI * self.rng.next();
        let r2 = self.rng.next();
        let flat = add(mul(t1, phi.cos()), mul(t2, phi.sin()));
        outward(norm(add(mul(flat, r2.sqrt()), mul(n, (1.0 - r2).sqrt()))), hit.face)
    }
}

/// 記下降噪要認的表面；`far` 是從相機一路走來的距離。
fn note(seen: &mut Seen, n: P3, far: f64, albedo: P3, gloss: f32) {
    seen.normal = n;
    seen.albedo = albedo;
    seen.depth = far;
    seen.gloss = gloss;
    seen.hit = true;
}

#[cfg(test)]
#[path = "light_path_tests.rs"]
mod tests;
