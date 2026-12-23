// GPU 路徑追蹤（compute shader）：與 automation/src/pathtrace.rs 的 CPU 版同一套
// 光照模型——BVH 加速、平行光直接光＋陰影、漫反射／金屬反射反彈 3 次、環境漸層。
// 每次 dispatch 只算一批樣本，累加到 accum；色調映射在 CPU 端做（與 CPU 版共用）。

struct Params {
    cam_r: vec4<f32>,   // xyz 右方，w 每 mm 像素數
    cam_u: vec4<f32>,   // xyz 上方，w 射線起點沿 dir 的距離
    cam_d: vec4<f32>,   // xyz 指向相機的方向，w 起點偏移 eps
    light: vec4<f32>,   // xyz 指向光源
    center: vec4<f32>,  // xy 畫面中心在 (r, u) 的投影
    dims: vec4<u32>,    // 寬、高、本批起始樣本、本批樣本數
    info: vec4<u32>,    // 總樣本數、節點數、三角形數、0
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
@group(0) @binding(4) var<storage, read_write> accum: array<vec4<f32>>;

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

fn slab(o: f32, d: f32, lo: f32, hi: f32, t: ptr<function, vec2<f32>>) -> bool {
    if (abs(d) < 1e-12) {
        return o >= lo && o <= hi;
    }
    let inv = 1.0 / d;
    var a = (lo - o) * inv;
    var b = (hi - o) * inv;
    if (a > b) {
        let tmp = a;
        a = b;
        b = tmp;
    }
    (*t).x = max((*t).x, a);
    (*t).y = min((*t).y, b);
    return (*t).x <= (*t).y;
}

fn ray_box(n: Node, o: vec3<f32>, d: vec3<f32>, tmax: f32) -> bool {
    var t = vec2<f32>(0.0, tmax);
    if (!slab(o.x, d.x, n.lo.x, n.hi.x, &t)) { return false; }
    if (!slab(o.y, d.y, n.lo.y, n.hi.y, &t)) { return false; }
    if (!slab(o.z, d.z, n.lo.z, n.hi.z, &t)) { return false; }
    return true;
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

// shadow 為 true（陰影）時打到任何東西就回
fn intersect(o: vec3<f32>, d: vec3<f32>, shadow: bool) -> Hit {
    var best = Hit(1e30, 0u, false);
    var stack: array<u32, 64>;
    var sp = 1u;
    stack[0] = 0u;
    loop {
        if (sp == 0u) { break; }
        sp = sp - 1u;
        let ni = stack[sp];
        let n = nodes[ni];
        if (!ray_box(n, o, d, best.t)) { continue; }
        if (n.count > 0u) {
            for (var k = 0u; k < n.count; k = k + 1u) {
                let ti = n.a + k;
                let t = hit_tri(ti, o, d);
                if (t > 0.0 && t < best.t) {
                    best = Hit(t, ti, true);
                    if (shadow) { return best; }
                }
            }
        } else if (sp + 2u <= 64u) {
            stack[sp] = n.a;          // 右子樹後做
            stack[sp + 1u] = ni + 1u; // 左子樹先做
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

fn trace(o0: vec3<f32>, d0: vec3<f32>) -> vec3<f32> {
    var o = o0;
    var d = d0;
    var col = vec3<f32>(0.0);
    var thr = vec3<f32>(1.0);
    let light = P.light.xyz;
    let eps = P.cam_d.w;
    for (var depth = 3i; depth >= 0i; depth = depth - 1i) {
        let h = intersect(o, d, false);
        if (!h.ok) {
            col = col + thr * env(d);
            break;
        }
        let v0 = tris[h.i * 3u].xyz;
        let v1 = tris[h.i * 3u + 1u].xyz;
        let v2 = tris[h.i * 3u + 2u].xyz;
        var n = safe_norm(cross(v1 - v0, v2 - v0));
        if (dot(n, d) > 0.0) { n = -n; }
        let p = o + d * h.t;
        let m0 = mats[h.i * 2u];
        let m1 = mats[h.i * 2u + 1u];
        let base = m0.xyz;
        let metal = m0.w;
        let rough = m1.w;
        let po = p + n * eps;
        // 直接光＋陰影
        var lit = 0.0;
        if (!intersect(po, light, true).ok) {
            lit = max(dot(n, light), 0.0) * 1.6;
        }
        col = col + thr * (base * (1.0 - metal) * (lit + 0.25) + m1.xyz);
        if (depth == 0i) { break; }
        // 反彈：金屬鏡面（粗糙擾動）或漫反射半球
        let refl = d - n * (2.0 * dot(d, n));
        var bounce: vec3<f32>;
        let is_metal = metal > 0.5;
        if (is_metal) {
            let j = vec3<f32>(rnd() - 0.5, rnd() - 0.5, rnd() - 0.5) * 2.0;
            bounce = safe_norm(refl + j * (rough * 0.5));
        } else {
            var a = vec3<f32>(1.0, 0.0, 0.0);
            if (abs(n.z) < 0.9) { a = vec3<f32>(0.0, 0.0, 1.0); }
            let t1 = safe_norm(cross(a, n));
            let t2 = cross(n, t1);
            let r1 = rnd();
            let r2 = rnd();
            let phi = 6.283185307179586 * r1;
            let sr = sqrt(r2);
            bounce = safe_norm(t1 * (cos(phi) * sr) + t2 * (sin(phi) * sr) + n * sqrt(1.0 - r2));
        }
        if (dot(bounce, n) <= 0.0) { break; }
        var albedo = base * (1.0 - metal);
        var weight = 0.55;
        if (is_metal) {
            albedo = base;
            weight = 0.9;
        }
        thr = thr * albedo * weight;
        o = po;
        d = bounce;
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
    var acc = vec3<f32>(0.0);
    for (var s = 0u; s < P.dims.w; s = s + 1u) {
        let si = P.dims.z + s;
        rng_state = pcg(pix ^ pcg(si * 2654435769u + 2246822507u));
        var jx = 0.0;
        var jy = 0.0;
        if (spp > 1u) {
            jx = rnd() - 0.5;
            jy = rnd() - 0.5;
        }
        let sx = P.center.x + (f32(gid.x) + 0.5 + jx - f32(w) * 0.5) / scale;
        let sy = P.center.y + (f32(h) * 0.5 - (f32(gid.y) + 0.5 + jy)) / scale;
        let origin = P.cam_r.xyz * sx + P.cam_u.xyz * sy + P.cam_d.xyz * P.cam_u.w;
        acc = acc + trace(origin, -P.cam_d.xyz);
    }
    accum[pix] = accum[pix] + vec4<f32>(acc, 0.0);
}
