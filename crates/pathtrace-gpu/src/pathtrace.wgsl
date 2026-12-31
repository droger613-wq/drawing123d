// GPU 路徑追蹤（compute shader）：與 automation/src/pathtrace.rs 的 CPU 版同一套
// 光照模型——BVH 加速、平行光直接光＋陰影、漫反射／金屬反射、玻璃、亮光漆、環境漸層。
// 每次 dispatch 只算一批樣本，累加到 accum；色調映射在 CPU 端做（與 CPU 版共用）。

struct Params {
    cam_r: vec4<f32>,   // xyz 右方，w 每 mm 像素數
    cam_u: vec4<f32>,   // xyz 上方，w 射線起點沿 dir 的距離
    cam_d: vec4<f32>,   // xyz 指向相機的方向，w 起點偏移 eps
    light: vec4<f32>,   // xyz 指向光源
    center: vec4<f32>,  // xy 畫面中心在 (r, u) 的投影
    dims: vec4<u32>,    // 寬、高、本批起始樣本、本批樣本數
    info: vec4<u32>,    // 總樣本數、節點數、三角形數、要不要記降噪用的分層
};

struct Node {
    lo: vec3<f32>,
    a: u32,
    hi: vec3<f32>,
    count: u32,
};

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> nodes: array<Node>;
@group(0) @binding(2) var<storage, read> tris: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> mats: array<vec4<f32>>;
// 不降噪時只有 accum（全部的光）；要降噪時分成四層，意義同 automation/src/denoise.rs 的 Pixel
@group(0) @binding(4) var<storage, read_write> accum: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> indirect: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> normals: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> albedos: array<vec4<f32>>;

// 第一個打到的表面
var<private> first_light: vec3<f32>;
var<private> first_normal: vec4<f32>;
var<private> first_albedo: vec4<f32>;
var<private> first_depth: f32;

var<private> rng_state: u32;

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn rnd() -> f32 {
    rng_state = pcg(rng_state);
    return f32(rng_state >> 8u) / 16777216.0;
}

// 方向的倒數；方向是 0 的軸換成很大的數
fn inverse(d: vec3<f32>) -> vec3<f32> {
    let big = select(vec3<f32>(1e12), vec3<f32>(-1e12), d < vec3<f32>(0.0));
    let zero = abs(d) < vec3<f32>(1e-12);
    return select(vec3<f32>(1.0) / select(d, vec3<f32>(1.0), zero), big, zero);
}

fn ray_box(n: Node, o: vec3<f32>, inv: vec3<f32>, tmax: f32) -> bool {
    let a = (n.lo - o) * inv;
    let b = (n.hi - o) * inv;
    let lo = min(a, b);
    let hi = max(a, b);
    let t0 = max(max(lo.x, lo.y), max(lo.z, 0.0));
    let t1 = min(min(hi.x, hi.y), min(hi.z, tmax));
    // 留一點誤差，剛好在盒子邊上的才不會漏掉
    return t0 <= t1 * 1.000001;
}

// 內部節點的右子樹；最高兩個位元是切的方向
fn right_of(n: Node) -> u32 {
    return n.a & 0x3fffffffu;
}

// 射線從大的那一側過來，右子樹比較近
fn from_right(n: Node, d: vec3<f32>) -> bool {
    return d[n.a >> 30u] < 0.0;
}

// Möller–Trumbore；沒打到回 -1
fn hit_tri(ti: u32, o: vec3<f32>, d: vec3<f32>) -> f32 {
    let v0 = tris[ti * 3u].xyz;
    let e1 = tris[ti * 3u + 1u].xyz - v0;
    let e2 = tris[ti * 3u + 2u].xyz - v0;
    let p = cross(d, e2);
    let det = dot(e1, p);
    if (abs(det) < 1e-20) { return -1.0; }
    let inv = 1.0 / det;
    let tv = o - v0;
    let u = dot(tv, p) * inv;
    if (u < 0.0 || u > 1.0) { return -1.0; }
    let q = cross(tv, e1);
    let w = dot(d, q) * inv;
    if (w < 0.0 || u + w > 1.0) { return -1.0; }
    let t = dot(e2, q) * inv;
    if (t > P.cam_d.w * 0.01) { return t; }
    return -1.0;
}

struct Hit {
    t: f32,
    i: u32,
    ok: bool,
};

// 不透明的面讓玻璃先：玻璃貼著桌面放時兩個面一樣遠。skip 是剛穿過、不要再打到的那一面
fn intersect(o: vec3<f32>, d: vec3<f32>, skip: u32) -> Hit {
    var best = Hit(1e30, 0u, false);
    var order = 1e30;
    let behind = P.cam_d.w * 2.0;
    let inv = inverse(d);
    var stack: array<u32, 64>;
    var sp = 1u;
    stack[0] = 0u;
    loop {
        if (sp == 0u) { break; }
        sp = sp - 1u;
        let ni = stack[sp];
        let n = nodes[ni];
        if (!ray_box(n, o, inv, order)) { continue; }
        if (n.count > 0u) {
            for (var k = 0u; k < n.count; k = k + 1u) {
                let ti = n.a + k;
                if (ti == skip) { continue; }
                let t = hit_tri(ti, o, d);
                if (t > 0.0 && t < order) {
                    var key = t + behind;
                    if (is_glass(mats[ti * 3u + 2u].x, mats[ti * 3u].w)) { key = t; }
                    if (key < order) {
                        order = key;
                        best = Hit(t, ti, true);
                    }
                }
            }
        } else if (sp + 2u <= 64u) {
            // 近的先走，找到以後遠的就能略過
            let swap = from_right(n, d);
            stack[sp] = select(right_of(n), ni + 1u, swap);
            stack[sp + 1u] = select(ni + 1u, right_of(n), swap);
            sp = sp + 2u;
        }
    }
    return best;
}

fn env(d: vec3<f32>) -> vec3<f32> {
    let t = 0.5 + 0.5 * clamp(d.z, -1.0, 1.0);
    return vec3<f32>(0.35 + 0.45 * t, 0.38 + 0.45 * t, 0.42 + 0.46 * t);
}

fn safe_norm(v: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    if (l < 1e-30) { return vec3<f32>(0.0); }
    return v / l;
}

fn vmax(v: vec3<f32>) -> f32 {
    return max(v.x, max(v.y, v.z));
}

// ---- 以下與 automation 的 light_path.rs、sunlight.rs、smooth.rs 同一套規則，改一邊要一起改另一邊 ----

const BOUNCES = 3u;
const PASSES = 8u;
const SIDES = 3u;
const GLASS = 1.5;
const NONE = 4294967295u;
const TAU = 6.283185307179586;
const SUN_RADIUS = 0.05;
const POWER = 1.6;
const POINTS = 64u;
const PROBE = 4u;

// 這個像素在太陽圓盤上的起點、這是第幾個樣本、每個樣本取幾個點、換過幾個表面
var<private> sun_start: vec2<f32>;
var<private> sun_side: array<vec3<f32>, 2>;
var<private> sun_sample: u32;
var<private> sun_rays: u32;
var<private> sun_turn: u32;

struct Surface {
    p: vec3<f32>,
    n: vec3<f32>,       // 圓滑過的方向，朝向射線來的那一側；照光、反射、折射用
    face: vec3<f32>,    // 小平面真正的方向；分裡外、移開起點用
    open: vec3<f32>,    // 影子從這裡開始算
    front: bool,        // 從外面打到（不是從玻璃裡面出去）
    base: vec3<f32>,
    metalness: f32,
    emissive: vec3<f32>,
    rough: f32,
    opacity: f32,
    coat: f32,
    coat_rough: f32,
};

struct Side {
    o: vec3<f32>,
    d: vec3<f32>,
    weight: vec3<f32>,
    haze: f32,
};

// 玻璃和漆面上的倒影另外走的射線
var<private> sides: array<Side, 3>;
var<private> side_count: u32;
// 還沒走到從相機看過去的第一個表面
var<private> first: bool;

// 八面體展開的法線，見 pathtrace_prep.rs 的 pack
fn unpack(v: f32) -> vec3<f32> {
    let i = u32(v) - 1u;
    let x = f32(i % 4095u) / 4094.0 * 2.0 - 1.0;
    let y = f32(i / 4095u) / 4094.0 * 2.0 - 1.0;
    let z = 1.0 - abs(x) - abs(y);
    let t = max(-z, 0.0);
    return safe_norm(vec3<f32>(x + select(t, -t, x >= 0.0), y + select(t, -t, y >= 0.0), z));
}

// 三角形上一點離三個頂點的比重
fn weights(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>) -> vec3<f32> {
    let aa = dot(a, a);
    let ab = dot(a, b);
    let bb = dot(b, b);
    let ca = dot(c, a);
    let cb = dot(c, b);
    let area = aa * bb - ab * ab;
    if (area < 1e-20) { return vec3<f32>(1.0, 0.0, 0.0); }
    let y = clamp((bb * ca - ab * cb) / area, 0.0, 1.0);
    let z = clamp((aa * cb - ab * ca) / area, 0.0, 1.0 - y);
    return vec3<f32>(1.0 - y - z, y, z);
}

// 法線背對眼睛時（曲面邊緣）轉到剛好看得到
fn toward(n: vec3<f32>, view: vec3<f32>) -> vec3<f32> {
    let c = dot(n, view);
    if (c >= 0.02) { return n; }
    return safe_norm(n + view * (0.02 - c));
}

// 反彈的方向鑽進表面時翻回外面
fn outward(d: vec3<f32>, face: vec3<f32>) -> vec3<f32> {
    let c = dot(d, face);
    if (c > 0.0) { return d; }
    return d - face * (2.0 * c - 1e-3);
}

fn surface_at(h: Hit, o: vec3<f32>, d: vec3<f32>) -> Surface {
    let v0 = tris[h.i * 3u].xyz;
    let v1 = tris[h.i * 3u + 1u].xyz;
    let v2 = tris[h.i * 3u + 2u].xyz;
    let m0 = mats[h.i * 3u];
    let m1 = mats[h.i * 3u + 1u];
    let m2 = mats[h.i * 3u + 2u];
    let outer = safe_norm(cross(v1 - v0, v2 - v0));
    let front = dot(outer, d) <= 0.0;
    var side = 1.0;
    if (!front) { side = -1.0; }
    let face = outer * side;
    let p = o + d * h.t;
    var n = face;
    var open = p;
    if (tris[h.i * 3u].w > 0.0) {
        let w = weights(v1 - v0, v2 - v0, p - v0);
        let n0 = unpack(tris[h.i * 3u].w) * side;
        let n1 = unpack(tris[h.i * 3u + 1u].w) * side;
        let n2 = unpack(tris[h.i * 3u + 2u].w) * side;
        n = safe_norm(n0 * w.x + n1 * w.y + n2 * w.z);
        open = p - n0 * (min(dot(p - v0, n0), 0.0) * w.x)
            - n1 * (min(dot(p - v1, n1), 0.0) * w.y)
            - n2 * (min(dot(p - v2, n2), 0.0) * w.z);
    }
    n = toward(n, -d);
    open = open + face * P.cam_d.w;
    return Surface(p, n, face, open, front, m0.xyz, m0.w, m1.xyz, m1.w, m2.x, m2.y, m2.z);
}

fn is_glass(opacity: f32, metalness: f32) -> bool {
    return opacity < 0.99 && metalness <= 0.5;
}

fn glass_tint(base: vec3<f32>, opacity: f32) -> vec3<f32> {
    return pow(max(base, vec3<f32>(1e-6)), vec3<f32>(opacity));
}

fn glass_body(opacity: f32) -> f32 {
    return max(opacity * 2.0 - 1.0, 0.0);
}

// 往 d 看太陽，剩下多少光：被擋住是 0，隔著玻璃會變暗、染色
fn clear_to(o: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let inv = inverse(d);
    var light = vec3<f32>(1.0);
    var stack: array<u32, 64>;
    var sp = 1u;
    stack[0] = 0u;
    loop {
        if (sp == 0u) { break; }
        sp = sp - 1u;
        let ni = stack[sp];
        let n = nodes[ni];
        if (!ray_box(n, o, inv, 1e30)) { continue; }
        if (n.count > 0u) {
            for (var k = 0u; k < n.count; k = k + 1u) {
                let ti = n.a + k;
                if (hit_tri(ti, o, d) > 0.0) {
                    let m0 = mats[ti * 3u];
                    let opacity = mats[ti * 3u + 2u].x;
                    if (!is_glass(opacity, m0.w)) { return vec3<f32>(0.0); }
                    light = light * glass_tint(m0.xyz, opacity) * (0.96 * (1.0 - glass_body(opacity)));
                }
            }
            if (vmax(light) <= 0.0) { return light; }
        } else if (sp + 2u <= 64u) {
            stack[sp] = right_of(n);
            stack[sp + 1u] = ni + 1u;
            sp = sp + 2u;
        }
    }
    return light;
}

fn sun_begin(pix: u32, sample: u32, spp: u32) {
    let keep = rng_state;
    rng_state = pcg(pix ^ 0x4f6cdd1du);
    sun_start.x = rnd();
    sun_start.y = rnd();
    rng_state = keep;
    let dir = P.light.xyz;
    var a = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(dir.z) < 0.9) { a = vec3<f32>(0.0, 0.0, 1.0); }
    sun_side[0] = safe_norm(cross(a, dir));
    sun_side[1] = cross(dir, sun_side[0]);
    sun_sample = sample;
    sun_rays = max(POINTS / max(spp, 1u), 1u);
    sun_turn = 0u;
}

// 太陽圓盤上的第 index 個點（R2 數列）
fn sun_point(index: u32, turn: u32) -> vec3<f32> {
    let at = fract(sun_start + f32(index) * vec2<f32>(0.7548776662, 0.5698402910)
        + f32(turn) * vec2<f32>(0.6180339887, 0.4142135624));
    let r = sqrt(at.x) * SUN_RADIUS;
    let phi = at.y * TAU;
    return safe_norm(P.light.xyz + sun_side[0] * (cos(phi) * r) + sun_side[1] * (sin(phi) * r));
}

// 這一點照得到多少太陽。從相機看到的第一個表面多取幾個點，影子邊緣才乾淨。
// 函式會整份展開，clear_to 只呼叫一處；迴圈只留一個出口：中途 return 的寫法在
// Mesa 的模擬顯示卡（llvmpipe）會當掉
fn sun(s: Surface, inside: bool) -> vec3<f32> {
    if (inside || dot(s.n, P.light.xyz) <= 0.0) { return vec3<f32>(0.0); }
    var rays = 1u;
    var index = sun_sample;
    var turn = 0u;
    if (first) {
        rays = sun_rays;
        index = sun_sample * sun_rays;
    } else {
        sun_turn = sun_turn + 1u;
        turn = sun_turn;
    }
    var start = vec3<f32>(0.0);
    var sum = vec3<f32>(0.0);
    var same = true;
    var k = 0u;
    loop {
        if (k >= rays || (k == PROBE && same)) { break; }
        let one = clear_to(s.open, sun_point(index + k, turn));
        if (k == 0u) { start = one; }
        same = same && all(one == start);
        sum = sum + one;
        k = k + 1u;
    }
    return sum / f32(k);
}

// 太陽在表面上的亮點（GGX）
fn highlight(n: vec3<f32>, view: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let dir = P.light.xyz;
    let nl = dot(n, dir);
    let nv = dot(n, view);
    if (nl <= 0.0 || nv <= 0.0) { return vec3<f32>(0.0); }
    let halfway = safe_norm(view + dir);
    let nh = min(dot(n, halfway), 1.0);
    let a = min(rough * rough + SUN_RADIUS * 0.5, 1.0);
    let spread = nh * nh * (a * a - 1.0) + 1.0;
    let k = a * 0.5;
    let mask = (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k);
    let peak = a * a / (spread * spread) / mask * 0.25 * nl * POWER;
    let edge = pow(1.0 - clamp(dot(view, halfway), 0.0, 1.0), 5.0);
    return (f0 + (vec3<f32>(1.0) - f0) * edge) * peak;
}

// haze 是沿路反射、散射累積的模糊，1 是完全散開：那種情況亮點只會變成雜點，不算
fn gleam(s: Surface, inside: bool, view: vec3<f32>, haze: f32) -> vec3<f32> {
    if (haze >= 1.0 || inside) { return vec3<f32>(0.0); }
    let clear_f0 = vec3<f32>(0.04);
    if (is_glass(s.opacity, s.metalness)) {
        var rough = s.rough;
        if (rough < 0.1) { rough = 0.0; }
        return highlight(s.n, view, min(rough + haze, 1.0), clear_f0);
    }
    var f0 = clear_f0;
    var share = 1.0 - s.coat;
    if (s.metalness > 0.5) {
        f0 = s.base;
        share = 0.9;
    }
    var light = highlight(s.n, view, min(s.rough + haze, 1.0), f0) * share;
    if (s.coat > 0.0) {
        light = light + highlight(s.n, view, min(s.coat_rough + haze, 1.0), clear_f0) * s.coat;
    }
    return light;
}

fn lit(s: Surface, shine: vec3<f32>) -> vec3<f32> {
    let facing = max(dot(s.n, P.light.xyz), 0.0) * POWER;
    return s.base * (1.0 - s.metalness) * (shine * facing + 0.25) + s.emissive;
}

fn fresnel(c: f32) -> f32 {
    return 0.04 + 0.96 * pow(1.0 - clamp(c, 0.0, 1.0), 5.0);
}

fn scatter(d: vec3<f32>, rough: f32) -> vec3<f32> {
    if (rough <= 0.0) { return d; }
    let x = rnd() - 0.5;
    let y = rnd() - 0.5;
    let z = rnd() - 0.5;
    return safe_norm(d + vec3<f32>(x, y, z) * rough);
}

fn gloss(metal: bool, rough: f32) -> f32 {
    if (!metal) { return 0.0; }
    if (rough < 0.1) { return 4.0; }
    return 1.0;
}

// 表面一部分反光、一部分繼續往下走。第一層兩邊都算（倒影另外走一條）；之後隨機選一邊。
// 回傳要不要繼續往下走，不要就是改走倒影。
fn split(o: vec3<f32>, d: vec3<f32>, shine: f32, haze: f32, left: ptr<function, vec3<f32>>) -> bool {
    if (!first) { return rnd() >= shine; }
    if (side_count < SIDES) {
        sides[side_count] = Side(o, d, *left * shine, haze);
        side_count = side_count + 1u;
        *left = *left * (1.0 - shine);
    }
    return true;
}

fn note(n: vec3<f32>, far: f32, albedo: vec3<f32>, kind: f32) {
    first_normal = vec4<f32>(n, 1.0);
    first_albedo = vec4<f32>(albedo, kind);
    first_depth = far;
    first = false;
}

fn bounce(s: Surface, d: vec3<f32>) -> vec3<f32> {
    let n = s.n;
    if (s.metalness > 0.5) { return outward(scatter(reflect(d, n), s.rough), s.face); }
    var a = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(n.z) < 0.9) { a = vec3<f32>(0.0, 0.0, 1.0); }
    let t1 = safe_norm(cross(a, n));
    let t2 = cross(n, t1);
    let phi = TAU * rnd();
    let r2 = rnd();
    let flat_dir = t1 * cos(phi) + t2 * sin(phi);
    return outward(safe_norm(flat_dir * sqrt(r2) + n * sqrt(1.0 - r2)), s.face);
}

// 沿路收集光。first 為真時，第一個表面（含）以前的光加進 first_light，回傳之後反彈來的
fn walk(o0: vec3<f32>, d0: vec3<f32>, left0: vec3<f32>, haze0: f32) -> vec3<f32> {
    var o = o0;
    var d = d0;
    var left = left0;
    var haze = haze0;
    var sum = vec3<f32>(0.0);
    var bounces = BOUNCES;
    var passes = PASSES;
    var far = 0.0;
    var crossed = NONE;
    let eps = P.cam_d.w;
    loop {
        var h = Hit(1e30, 0u, false);
        if (passes > 0u) { h = intersect(o, d, crossed); }
        crossed = NONE;
        if (!h.ok) {
            if (first) {
                first_light = first_light + left * env(d);
            } else {
                sum = sum + left * env(d);
            }
            break;
        }
        far = far + h.t;
        let s = surface_at(h, o, d);
        let outside = s.p + s.face * eps;
        let facing = -dot(d, s.n);
        let inside = is_glass(s.opacity, s.metalness) && !s.front;
        let shine = sun(s, inside);
        let bright = left * shine * gleam(s, inside, -d, haze);
        if (first) {
            first_light = first_light + bright;
        } else {
            sum = sum + bright;
        }
        if (is_glass(s.opacity, s.metalness)) {
            passes = passes - 1u;
            var eta = GLASS;
            if (s.front) { eta = 1.0 / GLASS; }
            let k = 1.0 - eta * eta * (1.0 - facing * facing);
            if (k < 0.0) { // 全反射
                if (s.rough >= 0.1) { haze = haze + s.rough; }
                o = outside;
                d = outward(reflect(d, s.n), s.face);
                continue;
            }
            var rough = s.rough;
            if (rough < 0.1) { rough = 0.0; }
            if (s.front) {
                let mirror = outward(scatter(reflect(d, s.n), rough), s.face);
                if (!split(outside, mirror, fresnel(facing), rough, &left)) {
                    haze = haze + rough;
                    o = outside;
                    d = mirror;
                    continue;
                }
                let body = glass_body(s.opacity);
                if (body > 0.0) {
                    let glow = left * (lit(s, shine) + s.base * env(s.n) * 0.55) * body;
                    if (first) {
                        first_light = first_light + glow;
                    } else {
                        sum = sum + glow;
                    }
                }
                left = left * (1.0 - body);
            }
            left = left * glass_tint(s.base, s.opacity);
            let bent = safe_norm(d * eta + s.n * (eta * facing - sqrt(k)));
            d = -outward(-scatter(bent, rough), s.face);
            haze = haze + rough;
            // 起點退一點點，緊貼在玻璃後面的東西才打得到；這一面自己由 skip 略過
            o = s.p - d * eps;
            crossed = h.i;
            // 磨砂玻璃本身就是要降噪的表面，後面的東西本來就是糊的
            if (first && s.front && rough > 0.0) { note(s.n, far, left, -1.0); }
            continue;
        }
        if (s.coat > 0.0) {
            let mirror = outward(scatter(reflect(d, s.n), s.coat_rough), s.face);
            if (!split(outside, mirror, s.coat * fresnel(facing), haze + s.coat_rough, &left)) {
                if (bounces == 0u) { break; }
                bounces = bounces - 1u;
                haze = haze + s.coat_rough;
                o = outside;
                d = mirror;
                continue;
            }
        }
        let direct = left * lit(s, shine);
        let is_metal = s.metalness > 0.5;
        var albedo = s.base * (1.0 - s.metalness);
        var weight = 0.55;
        if (is_metal) {
            albedo = s.base;
            weight = 0.9;
        }
        if (first) {
            first_light = first_light + direct;
            note(s.n, far, left * albedo, gloss(is_metal, s.rough));
        } else {
            sum = sum + direct;
        }
        if (bounces == 0u) { break; }
        bounces = bounces - 1u;
        let next = bounce(s, d);
        left = left * albedo * weight;
        if (is_metal) {
            haze = haze + s.rough;
        } else {
            haze = 1.0;
        }
        o = outside;
        d = next;
    }
    return sum;
}

// 回傳反彈來的光；直接的光與倒影放在 first_light
fn trace(o: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    first_light = vec3<f32>(0.0);
    first_normal = vec4<f32>(0.0);
    first_albedo = vec4<f32>(0.0);
    first_depth = 0.0;
    side_count = 0u;
    first = true;
    // 先走主要的一條，再走倒影；walk 很大又會整份展開，只呼叫一處
    var next = Side(o, d, vec3<f32>(1.0), 0.0);
    var col = vec3<f32>(0.0);
    var i = 0u;
    loop {
        let light = walk(next.o, next.d, next.weight, next.haze);
        if (i == 0u) {
            col = light;
            first = false;
        } else {
            first_light = first_light + light;
        }
        if (i >= side_count) { break; }
        next = sides[i];
        i = i + 1u;
    }
    return col;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = P.dims.x;
    let h = P.dims.y;
    if (gid.x >= w || gid.y >= h) { return; }
    let pix = gid.y * w + gid.x;
    let spp = P.info.x;
    let scale = P.cam_r.w;
    var direct = vec4<f32>(0.0);
    var bounced = vec4<f32>(0.0);
    var normal = vec4<f32>(0.0);
    var albedo = vec4<f32>(0.0);
    for (var s = 0u; s < P.dims.w; s = s + 1u) {
        let si = P.dims.z + s;
        rng_state = pcg(pix ^ pcg(si * 2654435769u + 2246822507u));
        sun_begin(pix, si, spp);
        var jx = 0.0;
        var jy = 0.0;
        if (spp > 1u) {
            jx = rnd() - 0.5;
            jy = rnd() - 0.5;
        }
        let sx = P.center.x + (f32(gid.x) + 0.5 + jx - f32(w) * 0.5) / scale;
        let sy = P.center.y + (f32(h) * 0.5 - (f32(gid.y) + 0.5 + jy)) / scale;
        let origin = P.cam_r.xyz * sx + P.cam_u.xyz * sy + P.cam_d.xyz * P.cam_u.w;
        let c = trace(origin, -P.cam_d.xyz);
        let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
        direct = direct + vec4<f32>(first_light, l * l);
        bounced = bounced + vec4<f32>(c, first_depth);
        normal = normal + first_normal;
        albedo = albedo + first_albedo;
    }
    if (P.info.w == 0u) {
        accum[pix] = accum[pix] + vec4<f32>(direct.xyz + bounced.xyz, 0.0);
        return;
    }
    accum[pix] = accum[pix] + direct;
    indirect[pix] = indirect[pix] + bounced;
    normals[pix] = normals[pix] + normal;
    albedos[pix] = albedos[pix] + albedo;
}
