//! CPU 路徑追蹤算繪（0.36.0，R1）：BVH 加速、直接光陰影、漫反射與金屬反射反彈、
//! 環境漸層、ACES 色調映射。與 raster 共用 Scene 與正交取景，固定種子可重現。
//! 0.39.x：依核心數按列分執行緒，每個樣本種子只看像素與樣本，結果與單執行緒相同。

use crate::denoise::{Layers, Pixel, gloss};
use crate::raster::{Scene, TriMat};

pub(crate) type P3 = [f64; 3];
pub(crate) fn dot(a: P3, b: P3) -> f64 { a[0]*b[0]+a[1]*b[1]+a[2]*b[2] }
pub(crate) fn cross(a: P3, b: P3) -> P3 { [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]] }
pub(crate) fn sub(a: P3, b: P3) -> P3 { [a[0]-b[0], a[1]-b[1], a[2]-b[2]] }
pub(crate) fn add(a: P3, b: P3) -> P3 { [a[0]+b[0], a[1]+b[1], a[2]+b[2]] }
pub(crate) fn mul(a: P3, s: f64) -> P3 { [a[0]*s, a[1]*s, a[2]*s] }
pub(crate) fn norm(v: P3) -> P3 { let l = dot(v,v).sqrt(); if l < 1e-12 { [0.0;3] } else { mul(v, 1.0/l) } }

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub(crate) struct Node { pub lo: P3, pub hi: P3, pub left: Option<Box<Node>>, pub right: Option<Box<Node>>, pub tris: Vec<usize> }
pub(crate) fn build(scene: &Scene, mut idx: Vec<usize>, depth: usize) -> Node {
    let mut lo = [f64::INFINITY;3]; let mut hi = [f64::NEG_INFINITY;3];
    for &i in &idx { for v in &scene.triangles[i].0 { for k in 0..3 { lo[k]=lo[k].min(v[k]); hi[k]=hi[k].max(v[k]); } } }
    if idx.len() <= 8 || depth > 24 { return Node{lo,hi,left:None,right:None,tris:idx}; }
    let ext = sub(hi,lo);
    let axis = (0..3).max_by(|&a,&b| ext[a].partial_cmp(&ext[b]).unwrap()).unwrap();
    idx.sort_by(|&a,&b| {
        let ca = scene.triangles[a].0.iter().map(|v|v[axis]).sum::<f64>();
        let cb = scene.triangles[b].0.iter().map(|v|v[axis]).sum::<f64>();
        ca.partial_cmp(&cb).unwrap()
    });
    let mid = idx.len()/2;
    let right = idx.split_off(mid);
    Node{lo,hi,left:Some(Box::new(build(scene,idx,depth+1))),right:Some(Box::new(build(scene,right,depth+1))),tris:Vec::new()}
}
fn ray_box(n: &Node, o: P3, d: P3, tmax: f64) -> bool {
    let (mut t0, mut t1) = (0.0f64, tmax);
    for k in 0..3 {
        if d[k].abs() < 1e-12 { if o[k] < n.lo[k] || o[k] > n.hi[k] { return false; } }
        else {
            let inv = 1.0/d[k];
            let (mut a, mut b) = ((n.lo[k]-o[k])*inv, (n.hi[k]-o[k])*inv);
            if a > b { std::mem::swap(&mut a,&mut b); }
            t0 = t0.max(a); t1 = t1.min(b);
            if t0 > t1 { return false; }
        }
    }
    true
}
fn hit_tri(v: &[P3;3], o: P3, d: P3) -> Option<f64> {
    let e1 = sub(v[1],v[0]); let e2 = sub(v[2],v[0]);
    let p = cross(d,e2); let det = dot(e1,p);
    if det.abs() < 1e-12 { return None; }
    let inv = 1.0/det; let tv = sub(o,v[0]);
    let u = dot(tv,p)*inv; if !(0.0..=1.0).contains(&u) { return None; }
    let q = cross(tv,e1); let w = dot(d,q)*inv;
    if w < 0.0 || u+w > 1.0 { return None; }
    let t = dot(e2,q)*inv;
    (t > 1e-6).then_some(t)
}
fn intersect(scene: &Scene, n: &Node, o: P3, d: P3, best: &mut Option<(f64,usize)>) {
    let tmax = best.map(|(t,_)|t).unwrap_or(f64::INFINITY);
    if !ray_box(n,o,d,tmax) { return; }
    for &i in &n.tris {
        if let Some(t) = hit_tri(&scene.triangles[i].0,o,d) {
            if best.is_none_or(|(bt,_)| t < bt) { *best = Some((t,i)); }
        }
    }
    if let Some(l) = &n.left { intersect(scene,l,o,d,best); }
    if let Some(r) = &n.right { intersect(scene,r,o,d,best); }
}
fn env(d: P3) -> P3 {
    let t = 0.5 + 0.5*d[2].clamp(-1.0,1.0);
    [0.35+0.45*t, 0.38+0.45*t, 0.42+0.46*t]
}
pub(crate) fn srgb(c: u8) -> f64 { let c=c as f64/255.0; if c<=0.04045 {c/12.92} else {((c+0.055)/1.055).powf(2.4)} }
/// 一條射線看到的東西，拆成直接的光和反彈來的光（降噪只處理後者）。
#[derive(Default)]
struct Seen { direct: P3, indirect: P3, normal: P3, albedo: P3, depth: f64, gloss: f32, hit: bool }

fn trace(scene:&Scene, root:&Node, o:P3, d:P3, light:P3, depth:usize, rng:&mut Rng) -> P3 {
    let s = look(scene,root,o,d,light,depth,rng);
    add(s.direct,s.indirect)
}
fn look(scene:&Scene, root:&Node, o:P3, d:P3, light:P3, depth:usize, rng:&mut Rng) -> Seen {
    let mut best = None;
    intersect(scene,root,o,d,&mut best);
    let Some((t,i)) = best else { return Seen { direct: env(d), ..Default::default() } };
    let (v,color,mat): &([P3;3],[u8;3],TriMat) = &scene.triangles[i];
    let mut n = norm(cross(sub(v[1],v[0]),sub(v[2],v[0])));
    if dot(n,d) > 0.0 { n = mul(n,-1.0); }
    let p = add(o,mul(d,t));
    let base = color.map(srgb);
    let metal = (mat.metalness as f64).clamp(0.0,1.0);
    let rough = (mat.roughness as f64).clamp(0.03,1.0);
    // 直接光＋陰影
    let mut shadow_best = None;
    intersect(scene,root,add(p,mul(n,1e-4)),light,&mut shadow_best);
    let lit = if shadow_best.is_none() { dot(n,light).max(0.0)*1.6 } else { 0.0 };
    let mut out = [0.0;3];
    for k in 0..3 { out[k] = base[k]*(1.0-metal)*(lit + 0.25) + mat.emissive[k] as f64; }
    let albedo = if metal > 0.5 { base } else { mul(base,1.0-metal) };
    let mut seen = Seen { direct: out, indirect: [0.0;3], normal: n, albedo, depth: t, gloss: gloss(metal > 0.5, rough as f32), hit: true };
    if depth == 0 { return seen; }
    // 反彈：金屬鏡面（粗糙擾動）或漫反射半球
    let refl = sub(d, mul(n, 2.0*dot(d,n)));
    let jitter = |rng:&mut Rng| (rng.next()-0.5)*2.0;
    let bounce = if metal > 0.5 {
        norm(add(refl, mul([jitter(rng),jitter(rng),jitter(rng)], rough*0.5)))
    } else {
        let a = if n[2].abs() < 0.9 { [0.0,0.0,1.0] } else { [1.0,0.0,0.0] };
        let t1 = norm(cross(a,n)); let t2 = cross(n,t1);
        let (r1,r2) = (rng.next(), rng.next());
        let phi = 2.0*std::f64::consts::PI*r1; let sr = r2.sqrt();
        norm(add(add(mul(t1,phi.cos()*sr), mul(t2,phi.sin()*sr)), mul(n,(1.0-r2).sqrt())))
    };
    if dot(bounce,n) <= 0.0 { return seen; }
    let incoming = trace(scene,root,add(p,mul(n,1e-4)),bounce,light,depth-1,rng);
    let weight = if metal > 0.5 { 0.9 } else { 0.55 };
    for k in 0..3 { seen.indirect[k] = incoming[k]*albedo[k]*weight; }
    seen
}
fn aces(x:f64)->f64{(x*(2.51*x+0.03)/(x*(2.43*x+0.59)+0.14)).clamp(0.0,1.0)}
pub(crate) fn to_srgb(c:f64)->u8{let c=aces(c*1.05);let s=if c<=0.0031308{c*12.92}else{1.055*c.powf(1.0/2.4)-0.055};(s*255.0).round().clamp(0.0,255.0) as u8}

/// 正交相機與光源（CPU 與 GPU 共用同一取景）。
pub(crate) struct Cam { pub f: P3, pub r: P3, pub u: P3, pub center: [f64;2], pub scale: f64, pub dmax: f64, pub light: P3 }

pub(crate) fn camera(scene:&Scene, dir:P3, up:P3, w:usize, h:usize, fit:Option<[[f64;2];2]>) -> Cam {
    let f = mul(dir,-1.0);
    let r = norm(cross(f,up)); let u = cross(r,f);
    let (lo,hi) = match fit {
        Some([lo,hi]) => (lo,hi),
        None => {
            let mut lo=[f64::INFINITY;2]; let mut hi=[f64::NEG_INFINITY;2];
            for (v,_,_) in &scene.triangles { for p in v { lo[0]=lo[0].min(dot(*p,r)); hi[0]=hi[0].max(dot(*p,r)); lo[1]=lo[1].min(dot(*p,u)); hi[1]=hi[1].max(dot(*p,u)); } }
            (lo,hi)
        }
    };
    let span = |k:usize| { let s=hi[k]-lo[k]; if s>1e-9 {s} else {1.0} };
    let scale = (w as f64*0.9/span(0)).min(h as f64*0.9/span(1));
    let center = [(lo[0]+hi[0])/2.0,(lo[1]+hi[1])/2.0];
    // 場景深度範圍決定射線起點（沿 dir 拉遠）
    let mut dmax = f64::NEG_INFINITY;
    for (v,_,_) in &scene.triangles { for p in v { dmax=dmax.max(dot(*p,dir)); } }
    let light = norm(add(add(dir,mul(u,0.4)),mul(r,0.3)));
    Cam { f, r, u, center, scale, dmax, light }
}

/// CPU 路徑追蹤一格。`spp` 每像素取樣數（1..=256），正交相機與 raster 同取景。
/// 依 CPU 核心數分執行緒算（WASM 單執行緒），結果與單執行緒逐位元相同。
pub fn render_pathtraced(scene:&Scene, dir:P3, up:P3, width:u32, height:u32, fit:Option<[[f64;2];2]>, spp:u32) -> Vec<u8> {
    render_pathtraced_threads(scene, dir, up, width, height, fit, spp, worker_count(height as usize))
}

/// 指定執行緒數的版本（測試比對、量速度用）。
#[allow(clippy::too_many_arguments)]
pub fn render_pathtraced_threads(scene:&Scene, dir:P3, up:P3, width:u32, height:u32, fit:Option<[[f64;2];2]>, spp:u32, threads:usize) -> Vec<u8> {
    let (w,h) = (width as usize, height as usize);
    let mut rgba = vec![255u8; w*h*4];
    if scene.triangles.is_empty() { return rgba; }
    let shot = Shot::new(scene, camera(scene, dir, up, w, h, fit), w, h, spp);
    let spp = shot.spp;
    let shade_row = |py: usize, row: &mut [u8]| {
        for px in 0..w {
            let mut acc=[0.0;3];
            for s in 0..spp {
                let seen = shot.sample(px, py, s);
                let c = add(seen.direct,seen.indirect);
                for k in 0..3 { acc[k]+=c[k]/spp as f64; }
            }
            let i=px*4;
            row[i]=to_srgb(acc[0]); row[i+1]=to_srgb(acc[1]); row[i+2]=to_srgb(acc[2]); row[i+3]=255;
        }
    };
    for_rows_parallel(&mut rgba, w*4, threads.clamp(1, h.max(1)), &shade_row);
    rgba
}

/// 降噪要用的分層結果，樣本與 [`render_pathtraced`] 完全相同。
#[allow(clippy::too_many_arguments)]
pub fn render_layers(scene:&Scene, dir:P3, up:P3, width:u32, height:u32, fit:Option<[[f64;2];2]>, spp:u32, threads:usize) -> Layers {
    let (w,h) = (width as usize, height as usize);
    let cam = camera(scene, dir, up, w, h, fit);
    let axes = [cam.r, cam.u, dir].map(|a| a.map(|v| v as f32));
    let scale = cam.scale as f32;
    let shot = Shot::new(scene, cam, w, h, spp);
    let mut pixels = vec![Pixel::default(); w*h];
    for_rows_parallel(&mut pixels, w, threads.clamp(1, h.max(1)), &|py, row: &mut [Pixel]| {
        for (px, out) in row.iter_mut().enumerate() {
            for s in 0..shot.spp { shot.sample(px, py, s).add_to(out); }
        }
    });
    Layers { width: w, spp: shot.spp, axes, scale, pixels }
}

impl Seen {
    fn add_to(&self, p: &mut Pixel) {
        let light = self.indirect[0]*0.2126 + self.indirect[1]*0.7152 + self.indirect[2]*0.0722;
        let put = |to: &mut [f32;4], v: P3, w: f64| {
            for k in 0..3 { to[k] += v[k] as f32; }
            to[3] += w as f32;
        };
        put(&mut p.direct, self.direct, light*light);
        put(&mut p.indirect, self.indirect, self.depth);
        put(&mut p.normal, self.normal, f64::from(u8::from(self.hit)));
        put(&mut p.albedo, self.albedo, f64::from(self.gloss));
    }
}

/// 算一張圖要用的東西。
struct Shot<'a> { scene: &'a Scene, root: Node, cam: Cam, w: usize, h: usize, spp: u32 }

impl<'a> Shot<'a> {
    fn new(scene:&'a Scene, cam:Cam, w:usize, h:usize, spp:u32) -> Self {
        Self { scene, root: build(scene,(0..scene.triangles.len()).collect(),0), cam, w, h, spp: spp.clamp(1,256) }
    }

    /// 一個樣本；亂數種子只看 (像素, 樣本)，分執行緒不影響結果。
    fn sample(&self, px: usize, py: usize, s: u32) -> Seen {
        let Cam { f, r, u, center, scale, dmax, light } = &self.cam;
        let mut rng = Rng(0x9e3779b97f4a7c15 ^ ((py*self.w+px) as u64).wrapping_mul(0xbf58476d1ce4e5b9) ^ (s as u64).wrapping_mul(0x94d049bb133111eb));
        let jx = if self.spp>1 { rng.next()-0.5 } else { 0.0 };
        let jy = if self.spp>1 { rng.next()-0.5 } else { 0.0 };
        let sx = center[0] + (px as f64+0.5+jx - self.w as f64/2.0)/scale;
        let sy = center[1] + (self.h as f64/2.0 - (py as f64+0.5+jy))/scale;
        let origin = add(add(mul(*r,sx),mul(*u,sy)),mul(*f,-(dmax+1000.0)));
        look(self.scene,&self.root,origin,*f,*light,3,&mut rng)
    }
}

/// 可用的算繪執行緒數（不超過列數）。WASM 沒有執行緒，固定 1。
/// 環境變數 `D123_RENDER_THREADS` 可指定（測試與量速度用）。
pub fn worker_count(rows: usize) -> usize {
    #[cfg(target_arch = "wasm32")]
    { let _ = rows; 1 }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let env = std::env::var("D123_RENDER_THREADS").ok().and_then(|s| s.parse::<usize>().ok());
        let n = env.unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1));
        n.clamp(1, rows.max(1))
    }
}

/// 把影像按列輪流分給 `threads` 條執行緒（第 t 條做第 t、t+n、t+2n… 列），
/// 上下複雜度不同的畫面也平均。`threads` 為 1 時不開執行緒。
pub(crate) fn for_rows_parallel<T, F>(buf: &mut [T], row_len: usize, threads: usize, f: &F)
where
    T: Send,
    F: Fn(usize, &mut [T]) + Sync,
{
    if threads <= 1 || row_len == 0 {
        for (y, row) in buf.chunks_mut(row_len.max(1)).enumerate() { f(y, row); }
        return;
    }
    let mut buckets: Vec<Vec<(usize, &mut [T])>> = (0..threads).map(|_| Vec::new()).collect();
    for (y, row) in buf.chunks_mut(row_len).enumerate() { buckets[y % threads].push((y, row)); }
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::scope(|s| {
        for bucket in buckets {
            s.spawn(move || { for (y, row) in bucket { f(y, row); } });
        }
    });
    #[cfg(target_arch = "wasm32")]
    for bucket in buckets { for (y, row) in bucket { f(y, row); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::TriMat;
    #[test]
    fn pathtrace_cube_face_lit() {
        let scene = Scene{ triangles: vec![
            ([[-10.0,-10.0,0.0],[10.0,-10.0,0.0],[10.0,10.0,0.0]],[200,50,50],TriMat::default()),
            ([[-10.0,-10.0,0.0],[10.0,10.0,0.0],[-10.0,10.0,0.0]],[200,50,50],TriMat::default()),
        ], lines: vec![], render: true };
        let img = render_pathtraced(&scene,[0.0,0.0,1.0],[0.0,1.0,0.0],32,32,None,4);
        let c = (16*32+16)*4;
        assert!(img[c] > img[c+1], "red face: {:?}", &img[c..c+3]);
        let img2 = render_pathtraced(&scene,[0.0,0.0,1.0],[0.0,1.0,0.0],32,32,None,4);
        assert_eq!(img,img2);
    }

    #[test]
    fn pathtrace_多執行緒與單執行緒逐位元相同() {
        let mat = TriMat { metalness: 0.8, roughness: 0.3, emissive: [0.0; 3] };
        let scene = Scene{ triangles: vec![
            ([[-10.0,-10.0,0.0],[10.0,-10.0,0.0],[10.0,10.0,0.0]],[200,50,50],TriMat::default()),
            ([[-10.0,-10.0,0.0],[10.0,10.0,0.0],[-10.0,10.0,0.0]],[200,50,50],TriMat::default()),
            ([[-4.0,-4.0,2.0],[4.0,-4.0,6.0],[0.0,5.0,4.0]],[180,180,190],mat),
        ], lines: vec![], render: true };
        let dir = [0.4,-0.5,0.75];
        let one = render_pathtraced_threads(&scene,dir,[0.0,0.0,1.0],37,23,None,3,1);
        for t in [2, 3, 8, 64] {
            let many = render_pathtraced_threads(&scene,dir,[0.0,0.0,1.0],37,23,None,3,t);
            assert_eq!(one, many, "threads={t}");
        }
    }

    #[test]
    fn for_rows_parallel_每列只處理一次() {
        let mut buf = vec![0u8; 7*5];
        for_rows_parallel(&mut buf, 5, 3, &|y: usize, row: &mut [u8]| { for b in row.iter_mut() { *b += y as u8 + 1; } });
        for (y, row) in buf.chunks(5).enumerate() { assert!(row.iter().all(|&b| b == y as u8 + 1), "row {y}: {row:?}"); }
    }
}
