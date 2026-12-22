//! 環境光、預濾波 cube map 資料與陰影光源矩陣。

use super::*;

// ---------- 程序 IBL 環境（0.3 階段 A，D-R1） ----------
// CPU 生成 cubemap：天空漸層＋兩面窗光 softbox＋地面反彈；
// 每個 mip 以 roughness 錐角積分預濾波，shader 以 roughness 取 lod。
// 8-bit 儲存、值除以 ENV_SCALE 編碼（窗光峰值 >1 不被截斷），
// 相容 WebGL2（不需 float 線性過濾）。
pub const ENV_SIZE: u32 = 64;
pub const ENV_MIPS: u32 = 7; // 64..1
pub const ENV_SCALE: f32 = 4.0;

/// 主方向光（朝向光源）：環境窗光、PBR 直接光與陰影共用同一方向。
pub const KEY_LIGHT_DIR: Vec3 = Vec3::new(0.45, -0.55, 0.70);

pub(super) fn env_radiance(dir: Vec3, env: RenderEnvironment) -> Vec3 {
    let d = dir.normalize_or(Vec3::Z);
    let key = KEY_LIGHT_DIR.normalize();
    let kd = d.dot(key).max(0.0);
    let fill = Vec3::new(-0.60, 0.50, 0.35).normalize();
    let fd = d.dot(fill).max(0.0);
    match env {
        RenderEnvironment::Studio => {
            let horizon = Vec3::new(0.85, 0.90, 0.97);
            let zenith = Vec3::new(0.38, 0.55, 0.92);
            let ground = Vec3::new(0.24, 0.22, 0.20);
            let mut col = if d.z >= 0.0 {
                horizon.lerp(zenith, d.z.powf(0.65))
            } else {
                horizon.lerp(ground, (-d.z).powf(0.6))
            };
            // 主窗光（暖白 softbox＋亮核）與副窗光（冷色）
            col += Vec3::new(1.0, 0.96, 0.90) * (kd.powf(14.0) * 2.4 + kd.powf(220.0) * 5.0);
            col += Vec3::new(0.75, 0.85, 1.0) * fd.powf(10.0) * 0.9;
            col += Vec3::new(0.30, 0.27, 0.23) * (-d.z).max(0.0).powf(1.5) * 0.5;
            col
        }
        RenderEnvironment::Outdoor => {
            // 藍天＋太陽亮核＋草地反彈
            let horizon = Vec3::new(0.78, 0.87, 0.98);
            let zenith = Vec3::new(0.16, 0.38, 0.85);
            let ground = Vec3::new(0.20, 0.32, 0.16);
            let mut col = if d.z >= 0.0 {
                horizon.lerp(zenith, d.z.powf(0.55))
            } else {
                horizon.lerp(ground, (-d.z).powf(0.5))
            };
            col += Vec3::new(1.0, 0.97, 0.92) * (kd.powf(60.0) * 2.0 + kd.powf(900.0) * 7.0);
            col += Vec3::new(0.35, 0.45, 0.30) * (-d.z).max(0.0).powf(1.2) * 0.7;
            col
        }
        RenderEnvironment::Indoor => {
            // 暖色牆面＋天花板燈面＋木地板反彈，整體較暗較暖
            let wall = Vec3::new(0.52, 0.46, 0.40);
            let ceiling = Vec3::new(0.72, 0.68, 0.62);
            let floor = Vec3::new(0.30, 0.21, 0.14);
            let mut col = if d.z >= 0.0 {
                wall.lerp(ceiling, d.z.powf(0.8))
            } else {
                wall.lerp(floor, (-d.z).powf(0.6))
            };
            // 天花板主燈（朝上方向亮面）＋側窗暖光
            col += Vec3::new(1.0, 0.93, 0.82) * d.z.max(0.0).powf(6.0) * 1.6;
            col += Vec3::new(1.0, 0.90, 0.76) * (kd.powf(10.0) * 1.5 + kd.powf(160.0) * 3.0);
            col += Vec3::new(0.85, 0.75, 0.65) * fd.powf(8.0) * 0.5;
            col += Vec3::new(0.32, 0.22, 0.14) * (-d.z).max(0.0).powf(1.5) * 0.5;
            col
        }
    }
}

/// roughness 錐角積分近似預濾波（黃金螺旋取樣，確定性、無亂數）。
pub(super) fn env_prefilter(dir: Vec3, roughness: f32, env: RenderEnvironment) -> Vec3 {
    if roughness < 0.04 {
        return env_radiance(dir, env);
    }
    let n = dir.normalize_or(Vec3::Z);
    let tangent = if n.z.abs() < 0.9 {
        Vec3::Z.cross(n).normalize()
    } else {
        Vec3::X.cross(n).normalize()
    };
    let bitangent = n.cross(tangent);
    let spread = roughness * 1.25; // 錐半角（弧度）上限約 72°
    let samples = 48;
    let mut sum = Vec3::ZERO;
    let mut wsum = 0.0f32;
    for i in 0..samples {
        let fi = (i as f32 + 0.5) / samples as f32;
        let theta = spread * fi.sqrt();
        let phi = i as f32 * 2.399_963; // 黃金角
        let local = Vec3::new(
            theta.sin() * phi.cos(),
            theta.sin() * phi.sin(),
            theta.cos(),
        );
        let sdir = (tangent * local.x + bitangent * local.y + n * local.z).normalize();
        let w = local.z.max(0.0);
        sum += env_radiance(sdir, env) * w;
        wsum += w;
    }
    sum / wsum.max(1e-6)
}

pub(super) fn env_face_dir(face: u32, u: f32, v: f32) -> Vec3 {
    let sc = u * 2.0 - 1.0;
    let tc = v * 2.0 - 1.0;
    let d = match face {
        0 => Vec3::new(1.0, -tc, -sc),
        1 => Vec3::new(-1.0, -tc, sc),
        2 => Vec3::new(sc, 1.0, tc),
        3 => Vec3::new(sc, -1.0, -tc),
        4 => Vec3::new(sc, -tc, 1.0),
        _ => Vec3::new(-sc, -tc, -1.0),
    };
    d.normalize()
}

/// 產生單一 mip 的六面 RGBA8 資料（face-major），值以 ENV_SCALE 編碼。
pub(super) fn env_mip_data(mip: u32, env: RenderEnvironment) -> Vec<u8> {
    let size = (ENV_SIZE >> mip).max(1);
    let roughness = mip as f32 / (ENV_MIPS - 1) as f32;
    let mut data = Vec::with_capacity((size * size * 6 * 4) as usize);
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                let u = (x as f32 + 0.5) / size as f32;
                let v = (y as f32 + 0.5) / size as f32;
                let c = env_prefilter(env_face_dir(face, u, v), roughness, env) / ENV_SCALE;
                for ch in [c.x, c.y, c.z] {
                    data.push((ch.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
                data.push(255);
            }
        }
    }
    data
}

/// 陰影貼圖解析度（階段 B；只在渲染預覽繪製）。
pub const SHADOW_SIZE: u32 = 2048;

/// 方向光正交陰影相機：包住場景包圍球，深度 0..1（wgpu 慣例）。
pub(super) fn light_view_proj(center: Vec3, radius: f32) -> Mat4 {
    let dir = KEY_LIGHT_DIR.normalize();
    let eye = center + dir * (radius * 2.0 + 10.0);
    let f = (center - eye).normalize_or(Vec3::NEG_Z);
    let r = if f.z.abs() > 0.9999 {
        Vec3::X
    } else {
        f.cross(Vec3::Z).normalize_or(Vec3::X)
    };
    let u = r.cross(f);
    let view = Mat4::from_cols(
        glam::Vec4::new(r.x, u.x, -f.x, 0.0),
        glam::Vec4::new(r.y, u.y, -f.y, 0.0),
        glam::Vec4::new(r.z, u.z, -f.z, 0.0),
        glam::Vec4::new(-r.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    );
    let half = (radius * 1.15 + 5.0).max(1.0);
    let near = 1.0f32;
    let far = radius * 4.0 + 30.0;
    let nf = 1.0 / (near - far);
    let proj = Mat4::from_cols(
        glam::Vec4::new(1.0 / half, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 1.0 / half, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, nf, 0.0),
        glam::Vec4::new(0.0, 0.0, near * nf, 1.0),
    );
    proj * view
}
