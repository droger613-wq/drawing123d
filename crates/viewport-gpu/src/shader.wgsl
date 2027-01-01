struct CameraUniform {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>, // xyz = 鏡頭, w = 格線的高度
    flags: vec4<f32>, // x = show_grid, y = target_w, z = target_h, w = has_selection
    render: vec4<f32>, // x = 渲染預覽 (0/1), y = 曝光, z = 全白背景 (0/1)
    light_view_proj: mat4x4<f32>,
    view_mat: mat4x4<f32>,
    shadow: vec4<f32>, // x = 陰影開, y = SSAO 開, z = 環境序號, w = 地面 z
};

struct InstanceUniform {
    model: mat4x4<f32>,
    normal_mat: mat4x4<f32>,
    color_sel: vec4<f32>,  // rgb = 底色 / Gizmo 顏色, a = 選取狀態或透明度
    mat_params: vec4<f32>, // x = metalness, y = roughness, z = opacity, w = clearcoat
    mat_extra: vec4<f32>,  // x = texture_kind (0..3), y = hover (0/1), z = 0, w = 0
    emissive: vec4<f32>,   // rgb = 自發光 (linear)
    tex_params: vec4<f32>, // x = triplanar 比例 mm, y = 用 UV, z = 槽位旗標, w = alpha cutoff
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(1) @binding(0) var<uniform> inst: InstanceUniform;
// 程序 IBL cubemap：mesh 管線綁 group2、sky 背景綁 group1（同一貼圖）
@group(2) @binding(0) var env_tex: texture_cube<f32>;
@group(2) @binding(1) var env_samp: sampler;
@group(1) @binding(0) var env_sky_tex: texture_cube<f32>;
@group(1) @binding(1) var env_sky_samp: sampler;
// 陰影貼圖與 IBL 同一 bind group（binding2）：Web 的 downlevel limits
// max_bind_groups 只有 4，mesh 管線 cam/inst/env+shadow/mat 剛好四組；
// 階段 C 若把材質貼圖另開 group4 會變五組，WASM 啟動即 validation 失敗。
// mesh 綁 group2、sky（地面）綁 group1（同一貼圖）
@group(2) @binding(2) var shadow_mesh_tex: texture_depth_2d;
// 陰影比較取樣器：depth texture 只能用 textureSampleCompareLevel 取樣
// （textureLoad 讀 depth 在 GLSL/WebGL2 不支援、textureSampleLevel 對
// depth 是 naga invalid type，兩者都讓 WASM 啟動即失敗）。
@group(2) @binding(3) var shadow_mesh_samp: sampler_comparison;
// 材質貼圖五槽位（0.3 階段 C，mesh group3）
@group(3) @binding(0) var mat_base_tex: texture_2d<f32>;
@group(3) @binding(1) var mat_mr_tex: texture_2d<f32>;
@group(3) @binding(2) var mat_normal_tex: texture_2d<f32>;
@group(3) @binding(3) var mat_emissive_tex: texture_2d<f32>;
@group(3) @binding(4) var mat_occlusion_tex: texture_2d<f32>;
@group(3) @binding(5) var mat_samp: sampler;
@group(1) @binding(2) var shadow_sky_tex: texture_depth_2d;
@group(1) @binding(3) var shadow_sky_samp: sampler_comparison;
// SSAO G-buffer（group1，fs_ssao 專用）：rg = 八面體編碼視空間法向、
// ba = 16-bit 深度（+1 偏移，0 = 背景）。depth texture 無法合法取樣
// 讀值（見上），深度改編碼進顏色通道，nearest 取樣避免插值污染。
@group(1) @binding(0) var g_normal_tex: texture_2d<f32>;
@group(1) @binding(1) var g_samp: sampler;

const SHADOW_SIZE: f32 = 2048.0;

/// 陰影因子 0..1（1 = 全亮）：3x3 PCF，textureSampleCompareLevel
/// 硬體比較（ref <= 陰影深度回 1），無衍生量、任何控制流可呼叫。
fn shadow_pcf(tex: texture_depth_2d, samp: sampler_comparison, world_pos: vec3<f32>, bias: f32) -> f32 {
    if cam.shadow.x < 0.5 {
        return 1.0;
    }
    let clip = cam.light_view_proj * vec4<f32>(world_pos, 1.0);
    if clip.w <= 0.0 {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0 {
        return 1.0;
    }
    let center = vec2<i32>(uv * SHADOW_SIZE);
    var lit = 0.0;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let c = clamp(center + vec2<i32>(dx, dy), vec2<i32>(0), vec2<i32>(i32(SHADOW_SIZE) - 1));
            lit += textureSampleCompareLevel(tex, samp, (vec2<f32>(c) + 0.5) / SHADOW_SIZE, ndc.z - bias);
        }
    }
    return lit / 9.0;
}

const ENV_SCALE: f32 = 4.0;
const ENV_MAX_LOD: f32 = 6.0;

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// ---------- 1. 背景漸層＋無限毫米格線＋工作區底板＋XY 軸 ----------
struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = pts[vid];
    var out: SkyOut;
    out.pos = vec4<f32>(p, 0.9999, 1.0);
    out.ndc = p;
    return out;
}

struct SkyFragOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn grid_line(coord: vec2<f32>, scale: f32) -> f32 {
    let p = coord / scale;
    let d = abs(fract(p - 0.5) - 0.5) / max(fwidth(p), vec2<f32>(1e-5));
    let m = min(d.x, d.y);
    // 一個像素跨過整格時線條已糊成色塊，淡出
    let fw = fwidth(p);
    let sharp = 1.0 - smoothstep(1.0, 2.0, max(fw.x, fw.y));
    return (1.0 - clamp(m, 0.0, 1.0)) * sharp;
}

@fragment
fn fs_sky(in: SkyOut) -> SkyFragOut {
    var out: SkyFragOut;
    let t_bg = clamp((in.ndc.y + 1.0) * 0.5, 0.0, 1.0);
    let bg_bot = vec3<f32>(0.875, 0.906, 0.937);
    let bg_mid = vec3<f32>(0.933, 0.953, 0.973);
    let bg_top = vec3<f32>(0.992, 0.996, 1.000);
    var col = select(mix(bg_bot, bg_mid, t_bg / 0.45), mix(bg_mid, bg_top, (t_bg - 0.45) / 0.55), t_bg > 0.45);
    // 背景放在最遠處，遠方的實體才不會被背景蓋掉
    out.depth = 1.0;

    // fwidth 只能在 uniform control flow 呼叫（Tint 嚴格驗證，部分 Chrome
    // 會讓整個 ShaderModule invalid → 畫面全黑）。所以交點、格線、軸線
    // 全部無條件先算好（分母給安全值避免除以零），分支只決定套不套用。
    let near_h = cam.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_h = cam.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near_p = near_h.xyz / near_h.w;
    let far_p = far_h.xyz / far_h.w;
    let dir = far_p - near_p;
    let dir_z_safe = select(dir.z, 1.0, abs(dir.z) <= 1e-6);
    let hit_t = (cam.cam_pos.w - near_p.z) / dir_z_safe;
    let p = near_p + dir * hit_t;
    let dist = length(p - cam.cam_pos.xyz);
    let clip = cam.view_proj * vec4<f32>(p, 1.0);
    let cam_d = length(cam.cam_pos.xyz - vec3<f32>(100.0, 100.0, cam.cam_pos.w));

    let plate_fade = 1.0 - smoothstep(cam_d * 1.5, cam_d * 4.0, dist);
    let minor_alpha = grid_line(p.xy, 1.0) * 0.28 * (1.0 - smoothstep(cam_d * 0.5, cam_d * 1.4, dist));
    let major_alpha = grid_line(p.xy, 10.0) * 0.55 * (1.0 - smoothstep(cam_d * 1.2, cam_d * 3.5, dist));
    let px_x = abs(p.y) / max(fwidth(p.y), 1e-4);
    let px_y = abs(p.x) / max(fwidth(p.x), 1e-4);
    let axis_fade = 1.0 - smoothstep(cam_d * 1.8, cam_d * 5.0, dist);

    if cam.render.x > 0.5 {
        // 渲染預覽背景＝程序環境本身（與 IBL 同一 cubemap），ACES＋曝光
        let env = textureSampleLevel(env_sky_tex, env_sky_samp, normalize(dir), 0.0).rgb * ENV_SCALE;
        col = linear_to_srgb(aces_tonemap(env * cam.render.y));
        if cam.render.z > 0.5 {
            col = vec3<f32>(1.0);
        }
        // 地面接觸陰影（階段 B）：射線打到地面平面（場景最低 z），
        // 以環境地面色著色並乘陰影因子，遠處淡出回環境背景。
        if cam.shadow.x > 0.5 && abs(dir.z) > 1e-6 {
            let gt = (cam.shadow.w - near_p.z) / dir.z;
            if gt > 0.0 {
                let gp = near_p + dir * gt;
                let gdist = length(gp - cam.cam_pos.xyz);
                let fade = 1.0 - smoothstep(cam_d * 1.2, cam_d * 3.2, gdist);
                if fade > 0.003 {
                    var ground = vec3<f32>(0.30, 0.29, 0.27);
                    if cam.shadow.z > 1.5 {
                        ground = vec3<f32>(0.26, 0.19, 0.13);
                    } else if cam.shadow.z > 0.5 {
                        ground = vec3<f32>(0.20, 0.30, 0.16);
                    }
                    let sf = shadow_pcf(shadow_sky_tex, shadow_sky_samp, gp, 0.0006);
                    let lit_ground = ground * (0.35 + 0.85 * sf);
                    var gcol = linear_to_srgb(aces_tonemap(lit_ground * cam.render.y));
                    if cam.render.z > 0.5 {
                        // 全白背景：白地板只留陰影（亮處純白、影處灰）
                        gcol = vec3<f32>(0.55 + 0.45 * sf);
                    }
                    col = mix(col, gcol, fade);
                    let gclip = cam.view_proj * vec4<f32>(gp, 1.0);
                    out.depth = clamp(gclip.z / gclip.w + 0.0002, 0.0, 1.0);
                }
            }
        }
        out.color = vec4<f32>(col, 1.0);
        return out;
    }
    if cam.flags.x > 0.5 && abs(dir.z) > 1e-6 && hit_t > 0.0 && hit_t < 1.0 {
        // 格面深度往後推一點：實體底面常與格面共面（z=0），
        // 不推會 z-fighting 成黑白條紋（下視圖最明顯）
        out.depth = clamp(clip.z / clip.w + 0.0002, 0.0, 1.0);

        if p.x >= 0.0 && p.x <= 200.0 && p.y >= 0.0 && p.y <= 200.0 {
            col = mix(col, vec3<f32>(0.957, 0.976, 1.0), 0.52 * plate_fade);
        }

        let minor_col = vec3<f32>(0.68, 0.78, 0.88);
        let major_col = vec3<f32>(0.53, 0.65, 0.78);
        col = mix(col, minor_col, minor_alpha);
        col = mix(col, major_col, major_alpha);

        if p.x >= -1.0 && px_x < 1.4 {
            col = mix(col, vec3<f32>(0.86, 0.24, 0.24), clamp(1.4 - px_x, 0.0, 1.0) * 0.85 * axis_fade);
        }
        if p.y >= -1.0 && px_y < 1.4 {
            col = mix(col, vec3<f32>(0.16, 0.72, 0.30), clamp(1.4 - px_y, 0.0, 1.0) * 0.85 * axis_fade);
        }
    }
    out.color = vec4<f32>(col, 1.0);
    return out;
}

// ---------- 2. 實體著色管線（支援金屬／粗糙度／清漆／玻璃透明度與程式紋理） ----------
struct MeshIn {
    @location(0) pos: vec3<f32>,
    @location(1) norm: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct GizmoIn {
    @location(0) pos: vec3<f32>,
    @location(1) norm: vec3<f32>,
};

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_norm: vec3<f32>,
    @location(2) local_pos: vec3<f32>,
    @location(3) local_norm: vec3<f32>,
    @location(4) uv: vec2<f32>,
};

// 選取或滑鼠指到的物件染色；和別的物件有面重疊時讓它固定蓋在上面，
// 否則兩個顏色搶同一個深度，畫面出現三角形紋路。偏移量約視距的萬分之二。
fn lift_marked(clip: vec4<f32>) -> vec4<f32> {
    var c = clip;
    if inst.color_sel.w > 0.5 || inst.mat_extra.y > 0.5 {
        c.z -= 0.000002 * c.w;
    }
    return c;
}

@vertex
fn vs_mesh(in: MeshIn) -> MeshOut {
    let wp = inst.model * vec4<f32>(in.pos, 1.0);
    let wn = (inst.normal_mat * vec4<f32>(in.norm, 0.0)).xyz;
    var out: MeshOut;
    out.clip = lift_marked(cam.view_proj * wp);
    out.world_pos = wp.xyz;
    out.world_norm = wn;
    out.local_pos = in.pos;
    out.local_norm = in.norm;
    out.uv = in.uv;
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn triplanar_uv(pos: vec3<f32>, norm: vec3<f32>) -> vec2<f32> {
    let an = abs(norm);
    if an.z >= an.x && an.z >= an.y {
        return pos.xy;
    } else if an.x >= an.y {
        return pos.yz;
    }
    return pos.xz;
}

fn ggx_d(ndoth: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / max(3.14159265 * d * d, 1e-7);
}

fn smith_g(ndotv: f32, ndotl: f32, roughness: f32) -> f32 {
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let gv = ndotv / max(ndotv * (1.0 - k) + k, 1e-7);
    let gl = ndotl / max(ndotl * (1.0 - k) + k, 1e-7);
    return gv * gl;
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn env_sample(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    return textureSampleLevel(env_tex, env_samp, dir, roughness * ENV_MAX_LOD).rgb * ENV_SCALE;
}

/// 渲染預覽 PBR（0.3）：GGX 直接光＋程序 IBL＋ACES 曝光。
fn pbr_shade(base_srgb: vec3<f32>, n: vec3<f32>, v: vec3<f32>, world_pos: vec3<f32>, metalness: f32, roughness_in: f32, clearcoat: f32, occlusion: f32, emissive_tex: vec3<f32>) -> vec3<f32> {
    let albedo = srgb_to_linear(base_srgb);
    let roughness = clamp(roughness_in, 0.04, 1.0);
    let ndotv = max(dot(n, v), 1e-4);
    let f0 = mix(vec3<f32>(0.04), albedo, metalness);
    var lit = vec3<f32>(0.0);

    // 直接光（主窗／副窗／輪廓，與環境窗光方向一致）
    let light_dirs = array<vec3<f32>, 3>(
        normalize(vec3<f32>(0.45, -0.55, 0.70)),
        normalize(vec3<f32>(-0.60, 0.50, 0.35)),
        normalize(vec3<f32>(-0.20, 0.70, 0.65)),
    );
    var key_col = vec3<f32>(1.0, 0.96, 0.90) * 2.0;
    var fill_col = vec3<f32>(0.75, 0.85, 1.0) * 0.45;
    if cam.shadow.z > 1.5 {
        // 室內：暖光、較弱
        key_col = vec3<f32>(1.0, 0.90, 0.76) * 1.6;
        fill_col = vec3<f32>(0.85, 0.75, 0.65) * 0.4;
    } else if cam.shadow.z > 0.5 {
        // 戶外：日光較強、天空補光偏藍
        key_col = vec3<f32>(1.0, 0.97, 0.92) * 2.4;
        fill_col = vec3<f32>(0.55, 0.70, 1.0) * 0.55;
    }
    let light_cols = array<vec3<f32>, 3>(key_col, fill_col, vec3<f32>(0.9, 0.95, 1.0) * 0.55);
    // 主光陰影（法向偏移抗 acne）；副光不投射
    let ndotl_key = max(dot(n, light_dirs[0]), 0.0);
    let shadow_bias = mix(0.0022, 0.0004, ndotl_key);
    let key_shadow = shadow_pcf(shadow_mesh_tex, shadow_mesh_samp, world_pos + n * 0.35, shadow_bias);
    for (var i = 0; i < 3; i = i + 1) {
        let l = light_dirs[i];
        let ndotl = max(dot(n, l), 0.0);
        if ndotl <= 0.0 {
            continue;
        }
        let h = normalize(l + v);
        let ndoth = max(dot(n, h), 0.0);
        let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
        let spec = ggx_d(ndoth, roughness) * smith_g(ndotv, ndotl, roughness) * f
            / max(4.0 * ndotv * ndotl, 1e-7);
        let kd = (vec3<f32>(1.0) - f) * (1.0 - metalness);
        let sf = select(1.0, key_shadow, i == 0);
        lit += (kd * albedo / 3.14159265 + spec) * light_cols[i] * ndotl * sf;
        // 清漆層（固定低粗糙 GGX）
        if clearcoat > 0.0 {
            let cf = fresnel_schlick(max(dot(h, v), 0.0), vec3<f32>(0.04));
            let cspec = ggx_d(ndoth, 0.08) * smith_g(ndotv, ndotl, 0.08) * cf
                / max(4.0 * ndotv * ndotl, 1e-7);
            lit += cspec * clearcoat * light_cols[i] * ndotl * sf;
        }
    }

    // IBL：漫反射取最高 mip 近似 irradiance；鏡面依 roughness 取預濾波 mip
    let irradiance = env_sample(n, 1.0);
    lit += albedo * (1.0 - metalness) * irradiance * 0.85 * occlusion;
    let refl = reflect(-v, n);
    let prefiltered = env_sample(refl, roughness);
    let f_env = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - ndotv, 5.0);
    lit += prefiltered * f_env * (1.0 - roughness * 0.45);
    if clearcoat > 0.0 {
        let cf = fresnel_schlick(ndotv, vec3<f32>(0.04));
        lit += env_sample(refl, 0.08) * cf * clearcoat;
    }
    lit += inst.emissive.rgb + emissive_tex;
    return linear_to_srgb(aces_tonemap(lit * cam.render.y));
}

fn tex_flag(bit: u32) -> bool {
    return (u32(inst.tex_params.z + 0.5) & bit) != 0u;
}

/// triplanar 取樣（世界座標、法向權重混合，比例 mm／張）或 UV 取樣。
/// 衍生量（fwidth）無條件先算，分支只決定用哪組座標（Tint uniform flow）。
fn sample_mat(tex: texture_2d<f32>, world_pos: vec3<f32>, world_norm: vec3<f32>, uv: vec2<f32>) -> vec4<f32> {
    let scale = max(inst.tex_params.x, 0.01);
    let p = world_pos / scale;
    let w = pow(abs(normalize(world_norm)), vec3<f32>(4.0));
    let wn = w / max(w.x + w.y + w.z, 1e-5);
    let cx = textureSample(tex, mat_samp, p.yz);
    let cy = textureSample(tex, mat_samp, p.xz);
    let cz = textureSample(tex, mat_samp, p.xy);
    let tri = cx * wn.x + cy * wn.y + cz * wn.z;
    let uvs = textureSample(tex, mat_samp, uv);
    return select(tri, uvs, inst.tex_params.y > 0.5);
}

@fragment
fn fs_mesh(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var n = normalize(in.world_norm);
    if !front {
        n = -n;
    }
    let v = normalize(cam.cam_pos.xyz - in.world_pos);
    let key_dir = normalize(vec3<f32>(0.45, -0.55, 0.70));
    let fill_dir = normalize(vec3<f32>(-0.6, 0.5, 0.3));
    let rim_dir = normalize(vec3<f32>(-0.2, 0.7, 0.65));

    var base = inst.color_sel.rgb;
    let metalness = clamp(inst.mat_params.x, 0.0, 1.0);
    var roughness = clamp(inst.mat_params.y, 0.03, 1.0);
    let opacity = clamp(inst.mat_params.z, 0.05, 1.0);
    let clearcoat = clamp(inst.mat_params.w, 0.0, 1.0);
    let tex_kind = i32(inst.mat_extra.x + 0.5);

    let uv = triplanar_uv(in.local_pos, normalize(in.local_norm));
    if tex_kind == 1 {
        // 拉絲金屬條紋
        let streak = sin(uv.y * 5.2 + hash21(vec2<f32>(floor(uv.y * 4.0), floor(uv.x * 0.2))) * 1.4) * 0.5 + 0.5;
        base *= 0.90 + 0.16 * streak;
        roughness = clamp(roughness + (streak - 0.5) * 0.12, 0.08, 0.95);
    } else if tex_kind == 2 {
        // 天然木紋年輪
        let ring = sin(uv.y * 0.55 + sin(uv.x * 0.12) * 3.0) * 0.5 + 0.5;
        let grain = hash21(floor(uv * vec2<f32>(0.5, 3.0))) * 0.06;
        base *= 0.80 + 0.25 * ring - grain;
    } else if tex_kind == 3 {
        // 磨砂玻璃微粒
        let sparkle = hash21(floor(uv * 8.0)) * 0.08;
        base = clamp(base + vec3<f32>(sparkle), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // 貼圖槽位（0.3 階段 C）：base 乘底色、mr 改金屬/粗糙、
    // normal 擾動法向、emissive/occlusion 進 PBR；一般模式也套 base
    var eff_metalness = metalness;
    var occlusion = 1.0;
    var emissive_tex = vec3<f32>(0.0);
    var alpha = opacity;
    if tex_flag(1u) {
        let t = sample_mat(mat_base_tex, in.world_pos, n, in.uv);
        base *= t.rgb;
        alpha *= t.a;
    }
    // 注意：alpha cutoff 的 discard 必須放在所有 sample_mat 之後。
    // textureSample 用隱含衍生量，只能在 uniform control flow 呼叫；
    // discard 之後控制流變 non-uniform，Tint/naga 會讓整個 shader
    // module invalid，WASM 啟動即 panic 卡在載入畫面（0.3.1 實測）。
    if tex_flag(2u) {
        let mr = sample_mat(mat_mr_tex, in.world_pos, n, in.uv);
        roughness = clamp(roughness * mr.g, 0.03, 1.0);
        eff_metalness = clamp(metalness * mr.b, 0.0, 1.0);
    }
    if tex_flag(4u) {
        let nt = sample_mat(mat_normal_tex, in.world_pos, n, in.uv).rgb * 2.0 - 1.0;
        // 切線基底（世界空間近似；triplanar/UV 共用，強度保守）
        let helper = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.z) > 0.9);
        let tangent = normalize(helper - n * dot(helper, n));
        let bitangent = cross(n, tangent);
        n = normalize(tangent * nt.x + bitangent * nt.y + n * max(nt.z, 0.05));
    }
    if tex_flag(8u) {
        emissive_tex = sample_mat(mat_emissive_tex, in.world_pos, n, in.uv).rgb;
    }
    if tex_flag(16u) {
        occlusion = sample_mat(mat_occlusion_tex, in.world_pos, n, in.uv).r;
    }
    if inst.tex_params.w > 0.0 && alpha < inst.tex_params.w {
        discard;
    }

    if cam.render.x > 0.5 {
        var lit = pbr_shade(base, n, v, in.world_pos, eff_metalness, roughness, clearcoat, occlusion, emissive_tex);
        if inst.mat_extra.y > 0.5 && inst.color_sel.w < 0.5 {
            lit = mix(lit, vec3<f32>(0.16, 0.45, 0.24), 0.14);
        }
        if inst.color_sel.w > 0.5 {
            let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 2.2);
            lit = mix(lit, vec3<f32>(0.13, 0.88, 0.23), 0.08 + 0.28 * rim);
        }
        return vec4<f32>(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
    }

    let ndotv = max(dot(n, v), 0.0);
    let diff1 = max(dot(n, key_dir), 0.0);
    let diff2 = max(dot(n, fill_dir), 0.0);
    // 下方反彈光＋hemi 取絕對值：底面（n.z=-1）以前兩盞燈都打不到、
    // hemi=0，只剩 0.34 環境光變近黑；123D Design 下視預覽與上視
    // 一樣亮，這裡補到接近上視的亮度
    let under_dir = normalize(vec3<f32>(-0.35, 0.45, -0.65));
    let diff_under = max(dot(n, under_dir), 0.0);
    let hemi = 0.5 + 0.5 * abs(n.z);

    // 漫反射項（金屬物質漫反射極低，主要反映環境光與高光）
    let kd = base * (1.0 - eff_metalness * 0.86);
    let diffuse = kd * (0.34 + 0.22 * hemi + 0.54 * diff1 + 0.20 * diff2 + 0.38 * diff_under);

    // 環境反射模擬（讓金屬呈現立體天空／地面反射感）
    let refl = reflect(-v, n);
    let env_t = clamp(refl.z * 0.5 + 0.5, 0.0, 1.0);
    let env_col = mix(vec3<f32>(0.36, 0.42, 0.50), vec3<f32>(0.96, 0.98, 1.0), pow(env_t, 0.7));
    let f0 = mix(vec3<f32>(0.04), base, eff_metalness);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - ndotv, 4.2);

    let shininess = mix(140.0, 8.0, roughness * roughness);
    let h1 = normalize(key_dir + v);
    let h2 = normalize(rim_dir + v);
    let spec1 = pow(max(dot(n, h1), 0.0), shininess) * mix(0.85, 0.16, roughness);
    let spec2 = pow(max(dot(n, h2), 0.0), shininess * 0.6) * mix(0.35, 0.06, roughness);
    let specular = fresnel * (env_col * (0.35 + 0.55 * eff_metalness) * (1.0 - roughness * 0.65) + vec3<f32>(spec1 + spec2));

    let coat_spec = clearcoat * pow(max(dot(n, h1), 0.0), 96.0) * 0.45;
    var lit = diffuse + specular + vec3<f32>(coat_spec);

    if inst.mat_extra.y > 0.5 && inst.color_sel.w < 0.5 {
        lit = mix(lit, vec3<f32>(0.16, 0.45, 0.24), 0.14);
    }
    if inst.color_sel.w > 0.5 {
        let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 2.2);
        let sel_green = vec3<f32>(0.13, 0.88, 0.23);
        lit = mix(lit, sel_green, 0.08 + 0.28 * rim);
    }
    return vec4<f32>(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
}

// ---------- 3. 銳邊線段管線 ----------
struct EdgeOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_edge(@location(0) pos: vec3<f32>) -> EdgeOut {
    let wp = inst.model * vec4<f32>(pos, 1.0);
    var clip = cam.view_proj * wp;
    clip.z -= 0.00025 * clip.w;
    var out: EdgeOut;
    out.clip = clip;
    return out;
}

@fragment
fn fs_edge() -> @location(0) vec4<f32> {
    if inst.color_sel.w > 0.5 {
        return vec4<f32>(0.09, 0.706, 0.165, 1.0);
    }
    return vec4<f32>(0.169, 0.227, 0.298, 1.0);
}

// ---------- 4. 選取輪廓遮罩 Pass（R = 整體輪廓, G = 未被遮擋可見輪廓） ----------
@vertex
fn vs_mask(in: MeshIn) -> @builtin(position) vec4<f32> {
    let wp = inst.model * vec4<f32>(in.pos, 1.0);
    // 深度要和 vs_mesh 一致，可見輪廓才比得過自己
    return lift_marked(cam.view_proj * wp);
}

@fragment
fn fs_mask_occluded() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}

@fragment
fn fs_mask_visible() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 1.0, 0.0, 1.0);
}

// ---------- 5. 3D 操作把手（Gizmo）管線 ----------
struct GizmoOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_norm: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
};

@vertex
fn vs_gizmo(in: GizmoIn) -> GizmoOut {
    let wp = inst.model * vec4<f32>(in.pos, 1.0);
    let wn = (inst.normal_mat * vec4<f32>(in.norm, 0.0)).xyz;
    var out: GizmoOut;
    out.clip = cam.view_proj * wp;
    out.world_norm = wn;
    out.world_pos = wp.xyz;
    return out;
}

@fragment
fn fs_gizmo(in: GizmoOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_norm);
    let v = normalize(cam.cam_pos.xyz - in.world_pos);
    let key_dir = normalize(vec3<f32>(0.45, -0.55, 0.70));
    let shade = 0.62 + 0.26 * abs(dot(n, v)) + 0.16 * max(dot(n, key_dir), 0.0);
    var base = inst.color_sel.rgb;
    if inst.mat_extra.y > 0.5 {
        base = vec3<f32>(1.0, 0.824, 0.122); // #ffd21f 高亮黃
    }
    return vec4<f32>(clamp(base * shade, vec3<f32>(0.0), vec3<f32>(1.0)), inst.color_sel.a);
}

// ---------- 6. 離屏解析貼圖＋選取高亮輪廓合成至 egui 畫面 ----------
@group(1) @binding(0) var blit_tex: texture_2d<f32>;
@group(1) @binding(1) var blit_samp: sampler;
@group(1) @binding(2) var sel_tex: texture_2d<f32>;
@group(1) @binding(3) var ssao_tex: texture_2d<f32>;

struct BlitOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) vid: u32) -> BlitOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = pts[vid];
    var out: BlitOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_blit(in: BlitOut) -> @location(0) vec4<f32> {
    var col = textureSampleLevel(blit_tex, blit_samp, in.uv, 0.0).rgb;
    if cam.shadow.y > 0.5 {
        col *= textureSampleLevel(ssao_tex, blit_samp, in.uv, 0.0).r;
    }
    if cam.flags.w > 0.5 {
        let dims = vec2<f32>(textureDimensions(sel_tex));
        let texel = 1.0 / max(dims, vec2<f32>(1.0));
        let center = textureSampleLevel(sel_tex, blit_samp, in.uv, 0.0);
        if center.r < 0.45 {
            var max_r = 0.0;
            var max_g = 0.0;
            let dirs = array<vec2<f32>, 8>(
                vec2<f32>(1.0, 0.0),
                vec2<f32>(-1.0, 0.0),
                vec2<f32>(0.0, 1.0),
                vec2<f32>(0.0, -1.0),
                vec2<f32>(0.7071, 0.7071),
                vec2<f32>(-0.7071, 0.7071),
                vec2<f32>(0.7071, -0.7071),
                vec2<f32>(-0.7071, -0.7071),
            );
            for (var i = 0; i < 8; i = i + 1) {
                let s1 = textureSampleLevel(sel_tex, blit_samp, in.uv + dirs[i] * texel * 1.4, 0.0);
                let s2 = textureSampleLevel(sel_tex, blit_samp, in.uv + dirs[i] * texel * 2.5, 0.0);
                max_r = max(max_r, max(s1.r, s2.r * 0.82));
                max_g = max(max_g, max(s1.g, s2.g * 0.82));
            }
            if max_r > 0.08 {
                let vis_col = vec3<f32>(0.133, 0.878, 0.227);
                let hid_col = vec3<f32>(0.110, 0.561, 0.173);
                let edge_col = mix(hid_col, vis_col, clamp(max_g * 1.35, 0.0, 1.0));
                let alpha = smoothstep(0.08, 0.60, max_r);
                col = mix(col, edge_col, alpha);
            }
        }
    }
    return vec4<f32>(col, 1.0);
}

// ---------- 7. 面高亮／草圖封閉區域半透明疊加 ----------
struct FlatIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct FlatOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_flat(in: FlatIn) -> FlatOut {
    var out: FlatOut;
    out.clip = cam.view_proj * vec4<f32>(in.pos, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_flat(in: FlatOut) -> @location(0) vec4<f32> {
    return in.color;
}

// ---------- 8. 螢幕寬度粗線段（實例化展開 + 近平面裁剪） ----------
struct ThickLineIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) width_px: f32,
    @location(3) color: vec4<f32>,
};

struct ThickLineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) edge_v: f32,
    @location(2) half_w: f32,
};

@vertex
fn vs_thick_line(@builtin(vertex_index) vid: u32, inst: ThickLineIn) -> ThickLineOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0,  1.0),
        vec2<f32>(0.0, -1.0),
        vec2<f32>(1.0,  1.0),
        vec2<f32>(0.0,  1.0),
    );
    let q = quad[vid];
    var out: ThickLineOut;
    out.color = inst.color;
    out.edge_v = q.y;
    out.half_w = max(inst.width_px * 0.5, 0.5);

    var ca = cam.view_proj * vec4<f32>(inst.a, 1.0);
    var cb = cam.view_proj * vec4<f32>(inst.b, 1.0);
    let near_w = 0.05;
    if ca.w < near_w && cb.w < near_w {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    if ca.w < near_w {
        let t = (near_w - ca.w) / max(cb.w - ca.w, 1e-5);
        ca = mix(ca, cb, t);
    } else if cb.w < near_w {
        let t = (near_w - cb.w) / max(ca.w - cb.w, 1e-5);
        cb = mix(cb, ca, t);
    }

    let vp_size = max(cam.flags.yz, vec2<f32>(1.0, 1.0));
    let sa = (ca.xy / ca.w) * vp_size * 0.5;
    let sb = (cb.xy / cb.w) * vp_size * 0.5;
    let delta = sb - sa;
    let len_px = length(delta);
    var dir = vec2<f32>(1.0, 0.0);
    if len_px > 1e-4 {
        dir = delta / len_px;
    }
    let perp = vec2<f32>(-dir.y, dir.x);
    let pad_hw = out.half_w + 0.65;
    let offset_px = perp * (q.y * pad_hw);
    var c = mix(ca, cb, q.x);
    let ndc_off = offset_px * (2.0 / vp_size);
    c.x = c.x + ndc_off.x * c.w;
    c.y = c.y + ndc_off.y * c.w;
    c.z = max(c.z - 0.00025 * c.w, 0.0);
    out.clip = c;
    return out;
}

@fragment
fn fs_thick_line(in: ThickLineOut) -> @location(0) vec4<f32> {
    let pad_hw = in.half_w + 0.65;
    let dist = abs(in.edge_v) * pad_hw;
    let cov = 1.0 - smoothstep(in.half_w - 0.5, in.half_w + 0.65, dist);
    if cov <= 0.01 {
        discard;
    }
    return vec4<f32>(in.color.rgb, in.color.a * cov);
}

// ---------- 9. 螢幕尺寸圓形節點標記 ----------
struct PointIn {
    @location(0) pos: vec3<f32>,
    @location(1) size_px: f32,
    @location(2) color: vec4<f32>,
};

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) radius_px: f32,
};

@vertex
fn vs_point(@builtin(vertex_index) vid: u32, inst: PointIn) -> PointOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let q = quad[vid];
    var out: PointOut;
    out.color = inst.color;
    out.radius_px = max(inst.size_px * 0.5, 1.5);
    out.uv = q * (out.radius_px + 0.8);

    var c = cam.view_proj * vec4<f32>(inst.pos, 1.0);
    if c.w < 0.05 {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    let vp_size = max(cam.flags.yz, vec2<f32>(1.0, 1.0));
    let ndc_off = out.uv * (2.0 / vp_size);
    c.x = c.x + ndc_off.x * c.w;
    c.y = c.y + ndc_off.y * c.w;
    c.z = max(c.z - 0.0003 * c.w, 0.0);
    out.clip = c;
    return out;
}

@fragment
fn fs_point(in: PointOut) -> @location(0) vec4<f32> {
    let r = length(in.uv);
    let cov = 1.0 - smoothstep(in.radius_px - 0.5, in.radius_px + 0.75, r);
    if cov <= 0.01 {
        discard;
    }
    return vec4<f32>(in.color.rgb, in.color.a * cov);
}

// ---------- 10. 陰影深度（階段 B，depth-only） ----------
@vertex
fn vs_shadow(@location(0) pos: vec3<f32>) -> @builtin(position) vec4<f32> {
    let wp = inst.model * vec4<f32>(pos, 1.0);
    return cam.light_view_proj * wp;
}

// ---------- 11. SSAO G-buffer＋AO（階段 B） ----------
struct GBufOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) view_norm: vec3<f32>,
};

@vertex
fn vs_gbuffer(in: MeshIn) -> GBufOut {
    let wp = inst.model * vec4<f32>(in.pos, 1.0);
    let wn = (inst.normal_mat * vec4<f32>(in.norm, 0.0)).xyz;
    var out: GBufOut;
    out.clip = cam.view_proj * wp;
    out.view_norm = (cam.view_mat * vec4<f32>(wn, 0.0)).xyz;
    return out;
}

fn oct_encode(n: vec3<f32>) -> vec2<f32> {
    let p = n / (abs(n.x) + abs(n.y) + abs(n.z));
    var xy = p.xy;
    if p.z < 0.0 {
        xy = (vec2<f32>(1.0) - abs(p.yx)) * sign(p.xy);
    }
    return xy * 0.5 + 0.5;
}

fn oct_decode(e: vec2<f32>) -> vec3<f32> {
    let f = e * 2.0 - 1.0;
    var n = vec3<f32>(f.x, f.y, 1.0 - abs(f.x) - abs(f.y));
    if n.z < 0.0 {
        let xy = (vec2<f32>(1.0) - abs(n.yx)) * sign(n.xy);
        n = vec3<f32>(xy.x, xy.y, n.z);
    }
    return normalize(n);
}

/// G-buffer ba 通道解 16-bit 深度；回傳 -1 表示背景（編碼 0）。
fn gbuf_depth(enc: vec4<f32>) -> f32 {
    let v = floor(enc.b * 255.0 + 0.5) * 256.0 + floor(enc.a * 255.0 + 0.5);
    if v < 0.5 {
        return -1.0;
    }
    return (v - 1.0) / 65534.0;
}

@fragment
fn fs_gbuffer(in: GBufOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var n = normalize(in.view_norm);
    if !front {
        n = -n;
    }
    // in.clip 即 fragment 的 @builtin(position)（GBufOut 已宣告，
    // 參數再加一處會 Built-in Position present more than once，
    // WASM 啟動 validation 失敗）；.z 為視窗深度。
    let v = clamp(in.clip.z, 0.0, 1.0) * 65534.0 + 1.0;
    let hi = floor(v / 256.0);
    let lo = v - hi * 256.0;
    return vec4<f32>(oct_encode(n), hi / 255.0, lo / 255.0);
}

fn world_from_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec3<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth);
    let h = cam.inv_view_proj * vec4<f32>(ndc, 1.0);
    return h.xyz / h.w;
}

@fragment
fn fs_ssao(in: BlitOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(g_normal_tex));
    let n_enc = textureSampleLevel(g_normal_tex, g_samp, in.uv, 0.0);
    let depth = gbuf_depth(n_enc);
    if depth < 0.0 {
        return vec4<f32>(1.0);
    }
    // 視空間法向轉回世界（view_mat 正交，轉置即逆）
    let vn = oct_decode(n_enc.rg);
    let n = normalize(vec3<f32>(
        cam.view_mat[0].x * vn.x + cam.view_mat[0].y * vn.y + cam.view_mat[0].z * vn.z,
        cam.view_mat[1].x * vn.x + cam.view_mat[1].y * vn.y + cam.view_mat[1].z * vn.z,
        cam.view_mat[2].x * vn.x + cam.view_mat[2].y * vn.y + cam.view_mat[2].z * vn.z,
    ));
    let world = world_from_depth(in.uv, depth);
    let dist = length(cam.cam_pos.xyz - world);
    let radius = clamp(dist * 0.06, 2.0, 60.0);
    // 切線基底＋像素雜湊旋轉（去條紋）
    let helper = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.z) > 0.9);
    var tangent = normalize(helper - n * dot(helper, n));
    let bitangent0 = cross(n, tangent);
    let ang = hash21(floor(in.uv * dims)) * 6.2831853;
    let ca = cos(ang);
    let sa = sin(ang);
    let t2 = tangent * ca + bitangent0 * sa;
    let b2 = cross(n, t2);
    tangent = t2;
    let bitangent = b2;
    let kernel = array<vec3<f32>, 16>(
        vec3<f32>(0.20, 0.10, 0.95), vec3<f32>(-0.35, 0.25, 0.90),
        vec3<f32>(0.55, -0.30, 0.78), vec3<f32>(-0.60, -0.45, 0.66),
        vec3<f32>(0.10, 0.70, 0.70), vec3<f32>(-0.15, -0.75, 0.64),
        vec3<f32>(0.80, 0.35, 0.48), vec3<f32>(-0.85, 0.15, 0.50),
        vec3<f32>(0.40, 0.80, 0.44), vec3<f32>(-0.45, -0.85, 0.28),
        vec3<f32>(0.95, -0.20, 0.24), vec3<f32>(-0.95, -0.30, 0.18),
        vec3<f32>(0.25, -0.95, 0.20), vec3<f32>(-0.25, 0.95, 0.16),
        vec3<f32>(0.70, 0.65, 0.30), vec3<f32>(-0.70, 0.60, 0.38),
    );
    let view_z = (cam.view_mat * vec4<f32>(world, 1.0)).z;
    var occlusion = 0.0;
    for (var i = 0; i < 16; i = i + 1) {
        let k = kernel[i];
        let scale = 0.25 + 0.75 * (f32(i) / 15.0);
        let sample_world = world + (tangent * k.x + bitangent * k.y + n * k.z) * radius * scale;
        let clip = cam.view_proj * vec4<f32>(sample_world, 1.0);
        if clip.w <= 0.0 {
            continue;
        }
        let sndc = clip.xyz / clip.w;
        let suv = vec2<f32>(sndc.x * 0.5 + 0.5, 0.5 - sndc.y * 0.5);
        if suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0 {
            continue;
        }
        let sdepth = gbuf_depth(textureSampleLevel(g_normal_tex, g_samp, clamp(suv, vec2<f32>(0.0), vec2<f32>(0.9999)), 0.0));
        if sdepth < 0.0 {
            continue;
        }
        let s_world = world_from_depth(suv, sdepth);
        let s_view_z = (cam.view_mat * vec4<f32>(s_world, 1.0)).z;
        let sample_view_z = (cam.view_mat * vec4<f32>(sample_world, 1.0)).z;
        let range_check = smoothstep(0.0, 1.0, radius / max(abs(view_z - s_view_z), 1e-3));
        // 視空間 z 向前為負：遮擋物比取樣點更靠近相機（z 較大）即遮蔽
        occlusion += select(0.0, 1.0, s_view_z >= sample_view_z + 0.08) * range_check;
    }
    let ao = clamp(1.0 - (occlusion / 16.0) * 0.65, 0.35, 1.0);
    return vec4<f32>(ao, ao, ao, 1.0);
}
