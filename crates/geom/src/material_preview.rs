//! 0.31.2 材質預覽：在方塊或球上用 CPU 畫出材質的樣子（匯入對話框用）。
//!
//! 不靠 GPU，桌面版與網頁版一樣畫得出來。正交投影、光線直接打
//! 解析形狀（球／立方體），取樣底色、金屬粗糙度、法線、自發光、
//! 遮蔽貼圖，用和視窗相近的 PBR 算法（GGX＋天空漸層環境光），
//! 最後 ACES 色調對應轉 sRGB。背景透明，由介面自己的底色襯。

use crate::CustomMaterial;
use crate::texture::{DecodedTexture, TextureSlots};

/// 預覽用的形狀。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewShape {
    #[default]
    Sphere,
    Cube,
}

impl PreviewShape {
    /// 這個形狀的預設視角（yaw, pitch，弧度）：方塊斜看才看得到三個面。
    pub fn default_view(self) -> (f32, f32) {
        match self {
            PreviewShape::Sphere => (0.0, 0.25),
            PreviewShape::Cube => (0.6, 0.45),
        }
    }
}

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn hadamard(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-8 { mul(a, 1.0 / l) } else { a }
}
fn mix(a: V3, b: V3, t: f32) -> V3 {
    add(mul(a, 1.0 - t), mul(b, t))
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}
fn aces(x: f32) -> f32 {
    (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

/// 雙線性取樣（重複貼），回 0..1 的 RGBA。
fn sample(t: &DecodedTexture, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (t.width.max(1) as usize, t.height.max(1) as usize);
    if t.rgba.len() < w * h * 4 {
        return [1.0; 4];
    }
    let fx = u.rem_euclid(1.0) * w as f32 - 0.5;
    let fy = v.rem_euclid(1.0) * h as f32 - 0.5;
    let x0 = fx.floor();
    let y0 = fy.floor();
    let (tx, ty) = (fx - x0, fy - y0);
    let wrap = |i: f32, n: usize| (i as isize).rem_euclid(n as isize) as usize;
    let (x0i, x1i) = (wrap(x0, w), wrap(x0 + 1.0, w));
    let (y0i, y1i) = (wrap(y0, h), wrap(y0 + 1.0, h));
    let px = |x: usize, y: usize, c: usize| t.rgba[(y * w + x) * 4 + c] as f32 / 255.0;
    let mut out = [0.0; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let a = px(x0i, y0i, c) * (1.0 - tx) + px(x1i, y0i, c) * tx;
        let b = px(x0i, y1i, c) * (1.0 - tx) + px(x1i, y1i, c) * tx;
        *o = a * (1.0 - ty) + b * ty;
    }
    out
}

/// 打到形狀的一點：物件空間的位置、法線、切線、副切線與 UV。
struct Hit {
    n: V3,
    t: V3,
    b: V3,
    uv: (f32, f32),
}

const SPHERE_R: f32 = 0.82;
const CUBE_H: f32 = 0.5;

fn hit_sphere(o: V3, d: V3) -> Option<Hit> {
    // d 為單位向量
    let bq = dot(o, d);
    let c = dot(o, o) - SPHERE_R * SPHERE_R;
    let disc = bq * bq - c;
    if disc < 0.0 {
        return None;
    }
    let s = -bq - disc.sqrt();
    let p = add(o, mul(d, s));
    let n = norm(p);
    let up = [0.0, 1.0, 0.0];
    let b = norm(sub(up, mul(n, dot(n, up))));
    let t = cross(b, n);
    let u = 0.5 + n[0].atan2(n[2]) / std::f32::consts::TAU;
    let v = n[1].clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
    // 球周長是高的兩倍，橫向貼兩次比例才對
    Some(Hit {
        n,
        t,
        b,
        uv: (u * 2.0, v),
    })
}

fn hit_cube(o: V3, d: V3) -> Option<Hit> {
    let mut tmin = f32::NEG_INFINITY;
    let mut tmax = f32::INFINITY;
    let mut axis = 0;
    for i in 0..3 {
        if d[i].abs() < 1e-8 {
            if o[i].abs() > CUBE_H {
                return None;
            }
            continue;
        }
        let t1 = (-CUBE_H - o[i]) / d[i];
        let t2 = (CUBE_H - o[i]) / d[i];
        let (a, b) = if t1 < t2 { (t1, t2) } else { (t2, t1) };
        if a > tmin {
            tmin = a;
            axis = i;
        }
        tmax = tmax.min(b);
    }
    if tmin > tmax {
        return None;
    }
    let p = add(o, mul(d, tmin));
    let mut n = [0.0; 3];
    n[axis] = if d[axis] > 0.0 { -1.0 } else { 1.0 };
    // 側面貼圖的上方朝 +Y；上下面的上方朝 -Z
    let b = if axis == 1 {
        [0.0, 0.0, -n[1]]
    } else {
        [0.0, 1.0, 0.0]
    };
    let t = cross(b, n);
    let u = dot(p, t) / (2.0 * CUBE_H) + 0.5;
    let v = 0.5 - dot(p, b) / (2.0 * CUBE_H);
    Some(Hit {
        n,
        t,
        b,
        uv: (u, v),
    })
}

/// 繞 Y 轉 yaw、再繞 X 轉 pitch（物件→視角）。
fn rotate(v: V3, yaw: f32, pitch: f32) -> V3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let x = v[0] * cy + v[2] * sy;
    let z = -v[0] * sy + v[2] * cy;
    let y = v[1];
    [x, y * cp - z * sp, y * sp + z * cp]
}

/// 視角→物件（rotate 的反向）。
fn unrotate(v: V3, yaw: f32, pitch: f32) -> V3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let y = v[1] * cp + v[2] * sp;
    let z = -v[1] * sp + v[2] * cp;
    let x = v[0];
    [x * cy - z * sy, y, x * sy + z * cy]
}

/// 天空漸層環境（視角空間方向）。
fn env(dir: V3) -> V3 {
    let sky = [1.05, 1.08, 1.15];
    let horizon = [0.62, 0.62, 0.64];
    let ground = [0.20, 0.19, 0.18];
    let y = dir[1];
    if y >= 0.0 {
        mix(horizon, sky, y.sqrt())
    } else {
        mix(horizon, ground, (-y).sqrt())
    }
}

fn ggx(n_h: f32, a: f32) -> f32 {
    let a2 = a * a;
    let d = n_h * n_h * (a2 - 1.0) + 1.0;
    a2 / (std::f32::consts::PI * d * d).max(1e-6)
}

fn smith(n_v: f32, n_l: f32, r: f32) -> f32 {
    let k = (r + 1.0) * (r + 1.0) / 8.0;
    let g1 = |x: f32| x / (x * (1.0 - k) + k);
    g1(n_v) * g1(n_l)
}

fn fresnel(f0: V3, c: f32) -> V3 {
    let f = (1.0 - c).clamp(0.0, 1.0).powi(5);
    add(f0, mul(sub([1.0; 3], f0), f))
}

/// Karis 的環境 BRDF 近似（不用查表）。
fn env_brdf(f0: V3, n_v: f32, rough: f32) -> V3 {
    let c0 = [-1.0, -0.0275, -0.572, 0.022];
    let c1 = [1.0, 0.0425, 1.04, -0.04];
    let r = [
        rough * c0[0] + c1[0],
        rough * c0[1] + c1[1],
        rough * c0[2] + c1[2],
        rough * c0[3] + c1[3],
    ];
    let a004 = (r[0] * r[0]).min((-9.28 * n_v).exp2()) * r[0] + r[1];
    let a = a004 * -1.04 + r[2];
    let b = a004 * 1.04 + r[3];
    add(mul(f0, a), [b; 3])
}

struct Inputs<'a> {
    mat: &'a CustomMaterial,
    slots: &'a TextureSlots,
}

/// 一點的顏色（線性、未色調對應）與不透明度。
fn shade(inp: &Inputs, hit: &Hit, yaw: f32, pitch: f32) -> (V3, f32) {
    let m = inp.mat;
    let s = inp.slots;
    let (u, v) = hit.uv;
    let mut base = [m.base_color[0], m.base_color[1], m.base_color[2]];
    let mut alpha = m.base_color[3];
    if let Some(t) = &s.base_color {
        let c = sample(t, u, v);
        base = hadamard(
            base,
            [
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
            ],
        );
        alpha *= c[3];
    }
    let mut metal = m.metallic;
    let mut rough = m.roughness;
    if let Some(t) = &s.metallic_roughness {
        let c = sample(t, u, v);
        rough *= c[1];
        metal *= c[2];
    }
    let metal = metal.clamp(0.0, 1.0);
    let rough = rough.clamp(0.04, 1.0);
    let ao = s.occlusion.as_ref().map_or(1.0, |t| sample(t, u, v)[0]);
    let mut emissive = m.emissive;
    if let Some(t) = &s.emissive {
        let c = sample(t, u, v);
        emissive = add(
            emissive,
            [
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
            ],
        );
    }
    let mut n_obj = hit.n;
    if let Some(t) = &s.normal {
        let c = sample(t, u, v);
        let tn = [c[0] * 2.0 - 1.0, c[1] * 2.0 - 1.0, c[2] * 2.0 - 1.0];
        n_obj = norm(add(
            add(mul(hit.t, tn[0]), mul(hit.b, tn[1])),
            mul(hit.n, tn[2].max(0.05)),
        ));
    }
    let n = rotate(n_obj, yaw, pitch);
    let view = [0.0, 0.0, 1.0];
    let n_v = dot(n, view).max(1e-3);
    let f0 = mix([0.04; 3], base, metal);
    let diffuse_col = mul(base, 1.0 - metal);

    // 主光（左上前）＋補光（右側較弱）
    let mut color = [0.0; 3];
    for (l, intensity) in [
        (norm([-0.55, 0.75, 0.65]), 2.6_f32),
        (norm([0.8, 0.1, 0.4]), 0.7),
    ] {
        let n_l = dot(n, l);
        if n_l <= 0.0 {
            continue;
        }
        let h = norm(add(l, view));
        let n_h = dot(n, h).max(0.0);
        let v_h = dot(view, h).max(0.0);
        let a = rough * rough;
        let f = fresnel(f0, v_h);
        let spec = mul(
            f,
            ggx(n_h, a) * smith(n_v, n_l, rough) / (4.0 * n_v * n_l).max(1e-4),
        );
        let kd = hadamard(sub([1.0; 3], f), diffuse_col);
        let lobe = add(mul(kd, 1.0 / std::f32::consts::PI), spec);
        let mut lit = mul(lobe, n_l * intensity);
        if m.clearcoat > 0.0 {
            let cr = m.clearcoat_roughness.clamp(0.04, 1.0);
            let fc = fresnel([0.04; 3], v_h)[0] * m.clearcoat;
            let cs = ggx(n_h, cr * cr) * smith(n_v, n_l, cr) / (4.0 * n_v * n_l).max(1e-4);
            lit = add(mul(lit, 1.0 - fc), [fc * cs * n_l * intensity; 3]);
        }
        color = add(color, lit);
    }
    // 環境光：漫射取法線方向，鏡面取反射方向；越粗糙越接近平均
    let r = sub(mul(n, 2.0 * dot(n, view)), view);
    let avg = [0.6, 0.6, 0.62];
    let spec_env = mix(env(r), avg, rough * rough);
    let irr = mix(env(n), avg, 0.5);
    let amb = add(
        hadamard(diffuse_col, mul(irr, 0.55)),
        hadamard(spec_env, env_brdf(f0, n_v, rough)),
    );
    color = add(color, mul(amb, ao));
    if m.clearcoat > 0.0 {
        let fc = fresnel([0.04; 3], n_v)[0] * m.clearcoat;
        color = add(mul(color, 1.0 - fc), mul(env(r), fc));
    }
    color = add(color, emissive);
    let alpha = match m.alpha_mode {
        crate::AlphaMode::Opaque => 1.0,
        crate::AlphaMode::Mask { cutoff } => {
            if alpha >= cutoff {
                1.0
            } else {
                0.0
            }
        }
        _ => alpha.clamp(0.0, 1.0),
    };
    (color, alpha)
}

/// 畫一張 `size`×`size` 的預覽（RGBA，sRGB，背景透明）。
/// `yaw`／`pitch` 是轉動角度（弧度），拖曳時改這兩個值重畫。
/// 每個像素取 2×2 個樣本，邊緣比較平滑。
pub fn render_preview(
    mat: &CustomMaterial,
    slots: &TextureSlots,
    shape: PreviewShape,
    size: u32,
    yaw: f32,
    pitch: f32,
) -> Vec<u8> {
    let size = size.max(1);
    let inp = Inputs { mat, slots };
    let mut out = vec![0u8; (size * size * 4) as usize];
    let d_obj = norm(unrotate([0.0, 0.0, -1.0], yaw, pitch));
    const SS: [f32; 2] = [0.25, 0.75];
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0.0f32; 3];
            let mut cover = 0.0f32;
            for sy in SS {
                for sx in SS {
                    let x = ((px as f32 + sx) / size as f32) * 2.0 - 1.0;
                    let y = 1.0 - ((py as f32 + sy) / size as f32) * 2.0;
                    let o_obj = unrotate([x, y, 3.0], yaw, pitch);
                    let hit = match shape {
                        PreviewShape::Sphere => hit_sphere(o_obj, d_obj),
                        PreviewShape::Cube => hit_cube(o_obj, d_obj),
                    };
                    if let Some(h) = hit {
                        let (c, a) = shade(&inp, &h, yaw, pitch);
                        // 色調對應後再平均，邊緣才不會發黑
                        let mapped = [
                            linear_to_srgb(aces(c[0])),
                            linear_to_srgb(aces(c[1])),
                            linear_to_srgb(aces(c[2])),
                        ];
                        acc = add(acc, mul(mapped, a));
                        cover += a;
                    }
                }
            }
            let i = ((py * size + px) * 4) as usize;
            if cover > 0.0 {
                // 預乘 alpha 還原成直通 alpha
                for c in 0..3 {
                    out[i + c] = ((acc[c] / cover) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                out[i + 3] = ((cover / 4.0) * 255.0).round() as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(img: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    fn solid(rgba: [u8; 4]) -> DecodedTexture {
        DecodedTexture {
            width: 2,
            height: 2,
            rgba: rgba.repeat(4),
        }
    }

    #[test]
    fn 球_中間有顏色_角落透明() {
        let mat = CustomMaterial::default();
        let img = render_preview(
            &mat,
            &TextureSlots::default(),
            PreviewShape::Sphere,
            64,
            0.0,
            0.0,
        );
        assert_eq!(img.len(), 64 * 64 * 4);
        assert_eq!(px(&img, 64, 32, 32)[3], 255);
        assert_eq!(px(&img, 64, 0, 0)[3], 0);
    }

    #[test]
    fn 方塊_斜看_中間有顏色() {
        let mat = CustomMaterial::default();
        let (yaw, pitch) = PreviewShape::Cube.default_view();
        let img = render_preview(
            &mat,
            &TextureSlots::default(),
            PreviewShape::Cube,
            64,
            yaw,
            pitch,
        );
        assert_eq!(px(&img, 64, 32, 32)[3], 255);
        assert_eq!(px(&img, 64, 1, 1)[3], 0);
    }

    #[test]
    fn 底色貼圖_關掉後顏色不同() {
        let mat = CustomMaterial {
            base_color: [1.0, 1.0, 1.0, 1.0],
            ..Default::default()
        };
        let red = TextureSlots {
            base_color: Some(solid([255, 0, 0, 255])),
            ..Default::default()
        };
        let with = render_preview(&mat, &red, PreviewShape::Sphere, 32, 0.0, 0.0);
        let without = render_preview(
            &mat,
            &TextureSlots::default(),
            PreviewShape::Sphere,
            32,
            0.0,
            0.0,
        );
        let a = px(&with, 32, 16, 18);
        let b = px(&without, 32, 16, 18);
        assert!(a[0] > a[1] + 60, "紅貼圖應偏紅：{a:?}");
        assert!(
            (b[0] as i32 - b[1] as i32).abs() < 20,
            "沒貼圖應偏灰白：{b:?}"
        );
    }

    #[test]
    fn 粗糙度貼圖_改變反光() {
        let mat = CustomMaterial {
            base_color: [0.5, 0.5, 0.5, 1.0],
            metallic: 1.0,
            roughness: 1.0,
            ..Default::default()
        };
        let smooth = TextureSlots {
            metallic_roughness: Some(solid([255, 20, 255, 255])),
            ..Default::default()
        };
        let rough = TextureSlots {
            metallic_roughness: Some(solid([255, 255, 255, 255])),
            ..Default::default()
        };
        let a = render_preview(&mat, &smooth, PreviewShape::Sphere, 48, 0.0, 0.0);
        let b = render_preview(&mat, &rough, PreviewShape::Sphere, 48, 0.0, 0.0);
        assert_ne!(a, b);
    }

    #[test]
    fn 轉動角度會改變畫面() {
        let mat = CustomMaterial::default();
        let stripes = TextureSlots {
            base_color: Some(DecodedTexture {
                width: 4,
                height: 1,
                rgba: [
                    [255, 0, 0, 255],
                    [0, 255, 0, 255],
                    [0, 0, 255, 255],
                    [255, 255, 0, 255],
                ]
                .concat(),
            }),
            ..Default::default()
        };
        let a = render_preview(&mat, &stripes, PreviewShape::Sphere, 32, 0.0, 0.0);
        let b = render_preview(&mat, &stripes, PreviewShape::Sphere, 32, 1.2, 0.0);
        assert_ne!(a, b);
    }
}
