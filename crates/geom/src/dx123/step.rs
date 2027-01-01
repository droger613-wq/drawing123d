//! ASM B-rep → STEP（AP214）文字。支援平面、圓柱、圓錐、球、環、B 樣條曲面；直線、圓、橢圓、B 樣條曲線。
use super::asm::{AsmModel, Rec, Tok};
use super::bspline::{find_curve, find_surface, BsCurve, BsSurface, SubtypeTable};
use std::collections::{HashMap, HashSet};

type V3 = [f64; 3];
/// 所有實體共通的 attrib、tag、history 三欄；其後才是各類資料。
const B: usize = 3;
const MAX_LOOP: usize = 100_000;

pub struct Converted {
    pub step: String,
    pub faces: usize,
    pub bodies: usize,
    pub skipped: Vec<String>,
}

pub(crate) fn num(x: f64) -> Result<String, String> {
    if !x.is_finite() {
        return Err("座標不是有限數".into());
    }
    let rounded: f64 = format!("{x:.10}").parse().unwrap_or(x);
    let s = if rounded == 0.0 { "0".to_owned() } else { rounded.to_string() };
    Ok(if s.contains(['.', 'e', 'E']) { s.replace('e', "E") } else { s + "." })
}

pub(crate) fn nums_list(v: &[f64]) -> Result<String, String> {
    Ok(v.iter().map(|&x| num(x)).collect::<Result<Vec<_>, _>>()?.join(","))
}

pub(crate) fn ints_list(v: &[usize]) -> String {
    v.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
}

pub(crate) fn refs_list(ids: &[usize]) -> String {
    ids.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",")
}

pub(crate) fn flag(b: bool) -> &'static str {
    if b { ".T." } else { ".F." }
}

fn len3(v: V3) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn norm3(v: V3) -> V3 {
    let l = len3(v);
    let l = if l > 0.0 { l } else { 1.0 };
    [v[0] / l, v[1] / l, v[2] / l]
}

#[derive(Default)]
pub(crate) struct Out {
    lines: Vec<String>,
}

impl Out {
    pub(crate) fn add(&mut self, body: impl AsRef<str>) -> usize {
        let id = self.lines.len() + 1;
        self.lines.push(format!("#{id}={};", body.as_ref()));
        id
    }

    pub(crate) fn cartesian(&mut self, p: V3) -> Result<usize, String> {
        let c = nums_list(&p)?;
        Ok(self.add(format!("CARTESIAN_POINT('',({c}))")))
    }

    pub(crate) fn direction(&mut self, d: V3) -> Result<usize, String> {
        let c = nums_list(&norm3(d))?;
        Ok(self.add(format!("DIRECTION('',({c}))")))
    }

    /// 座標系；`x` 不與 `z` 垂直時修正。
    pub(crate) fn placement(&mut self, o: V3, z: V3, x: V3) -> Result<usize, String> {
        let z = norm3(z);
        let dot = x[0] * z[0] + x[1] * z[1] + x[2] * z[2];
        let mut x = [x[0] - dot * z[0], x[1] - dot * z[1], x[2] - dot * z[2]];
        if len3(x) < 1e-12 {
            x = if z[0].abs() < 0.9 { norm3([0.0, z[2], -z[1]]) } else { norm3([-z[2], 0.0, z[0]]) };
        }
        let o = self.cartesian(o)?;
        let z = self.direction(z)?;
        let x = self.direction(x)?;
        Ok(self.add(format!("AXIS2_PLACEMENT_3D('',#{o},#{z},#{x})")))
    }

    pub(crate) fn line(&mut self, origin: V3, dir: V3) -> Result<usize, String> {
        let o = self.cartesian(origin)?;
        let d = self.direction(dir)?;
        let v = self.add(format!("VECTOR('',#{d},1.)"));
        Ok(self.add(format!("LINE('',#{o},#{v})")))
    }
}

/// body 的仿射變換與單位縮放（ACIS 為列向量：p' = p·R·s + t）。
struct Affine {
    r: [f64; 9],
    t: V3,
    k: f64,
    scale: f64,
}

impl Affine {
    fn vector(&self, v: V3) -> V3 {
        let r = &self.r;
        [0, 1, 2].map(|i| v[0] * r[i] + v[1] * r[3 + i] + v[2] * r[6 + i])
    }

    fn point(&self, p: V3) -> V3 {
        let v = self.vector(p);
        [0, 1, 2].map(|i| v[i] * self.k + self.t[i] * self.scale)
    }
}

struct Loop {
    edges: Vec<usize>,
    start: Option<usize>,
}

struct Builder<'a> {
    recs: &'a [Rec],
    table: SubtypeTable,
    out: Out,
    cache: HashMap<(u8, i64), i64>,
    /// 曲面本身法向反向的記錄
    flip_surf: HashSet<i64>,
    /// 曲線方向與儲存方向相反的記錄
    curve_rev: HashSet<i64>,
    /// STEP 頂點 id → 座標
    vertex_pos: HashMap<usize, V3>,
    /// STEP 邊 id → [起點, 終點]
    edge_verts: HashMap<usize, [usize; 2]>,
}

fn pointer(r: &Rec, i: usize) -> Result<i64, String> {
    r.f.get(i)
        .and_then(Tok::word)
        .and_then(|w| w.strip_prefix('$'))
        .and_then(|w| w.parse().ok())
        .ok_or_else(|| format!("{} 預期為指標欄位", r.kind))
}

fn numbers<const N: usize>(r: &Rec, from: usize) -> Result<[f64; N], String> {
    let mut out = [0.0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = r.f.get(from + i).and_then(Tok::num).ok_or_else(|| format!("{} 欄位不完整", r.kind))?;
    }
    Ok(out)
}

fn word(r: &Rec, i: usize) -> Option<&str> {
    r.f.get(i).and_then(Tok::word)
}

impl<'a> Builder<'a> {
    fn get(&self, i: i64) -> Option<&'a Rec> {
        usize::try_from(i).ok().and_then(|i| self.recs.get(i))
    }

    fn rec(&self, i: i64) -> Result<&'a Rec, String> {
        self.get(i).ok_or_else(|| "記錄指標超出範圍".to_owned())
    }

    /// 沿 `next` 指標走訪串列。
    fn chain(&self, first: i64) -> Result<Vec<i64>, String> {
        let mut out = Vec::new();
        let mut i = first;
        while i >= 0 {
            out.push(i);
            i = pointer(self.rec(i)?, B)?;
            if out.len() > self.recs.len() {
                return Err("記錄串列形成迴圈".into());
            }
        }
        Ok(out)
    }

    fn affine(&self, body: &Rec, scale: f64) -> Result<Affine, String> {
        let Some(r) = self.get(pointer(body, B + 2)?) else {
            return Ok(Affine { r: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], t: [0.0; 3], k: scale, scale });
        };
        let a: [f64; 13] = numbers(r, 2)?; // transform 沒有 history 欄
        let mut rot = [0.0; 9];
        rot.copy_from_slice(&a[..9]);
        Ok(Affine { r: rot, t: [a[9], a[10], a[11]], k: a[12] * scale, scale })
    }

    fn vertex(&mut self, aff: &Affine, vi: i64) -> Result<usize, String> {
        if let Some(&id) = self.cache.get(&(b'v', vi)) {
            return Ok(id as usize);
        }
        let v = self.get(vi).filter(|v| v.kind == "vertex").ok_or("頂點遺失")?;
        let pr = self.get(pointer(v, B + 2)?).filter(|p| p.kind == "point").ok_or("頂點沒有座標")?;
        let p = aff.point(numbers(pr, B)?);
        let c = self.out.cartesian(p)?;
        let id = self.out.add(format!("VERTEX_POINT('',#{c})"));
        self.vertex_pos.insert(id, p);
        self.cache.insert((b'v', vi), id as i64);
        Ok(id)
    }

    fn curve(&mut self, aff: &Affine, ci: i64) -> Result<usize, String> {
        if let Some(&id) = self.cache.get(&(b'c', ci)) {
            return Ok(id as usize);
        }
        let c = self.get(ci).ok_or("邊沒有曲線")?;
        let id = match c.kind.as_str() {
            "straight-curve" => {
                let a: [f64; 6] = numbers(c, B)?;
                self.out.line(aff.point([a[0], a[1], a[2]]), aff.vector([a[3], a[4], a[5]]))?
            }
            "ellipse-curve" => {
                let a: [f64; 10] = numbers(c, B)?;
                let normal = aff.vector([a[3], a[4], a[5]]);
                let major = aff.vector([a[6], a[7], a[8]]);
                let ratio = a[9];
                let r = len3(major) * aff.k;
                let pl = self.out.placement(aff.point([a[0], a[1], a[2]]), normal, major)?;
                let body = if (ratio - 1.0).abs() < 1e-9 {
                    format!("CIRCLE('',#{pl},{})", num(r)?)
                } else {
                    format!("ELLIPSE('',#{pl},{},{})", num(r)?, num(r * ratio)?)
                };
                self.out.add(body)
            }
            "intcurve-curve" => {
                let bs = match self.table.tokens(self.recs, ci as usize) {
                    Some(t) => find_curve(t)?,
                    None => None,
                };
                let bs = bs.ok_or("intcurve-curve 沒有可用的 B 樣條資料")?;
                if word(c, B) == Some("reversed") {
                    self.curve_rev.insert(ci);
                }
                self.bs_curve(aff, &bs)?
            }
            other => return Err(format!("不支援的曲線類型：{other}")),
        };
        self.cache.insert((b'c', ci), id as i64);
        Ok(id)
    }

    fn points(&mut self, aff: &Affine, pts: impl Iterator<Item = V3>) -> Result<Vec<usize>, String> {
        pts.map(|p| self.out.cartesian(aff.point(p))).collect()
    }

    fn bs_curve(&mut self, aff: &Affine, bs: &BsCurve) -> Result<usize, String> {
        let ids = self.points(aff, bs.pts.iter().copied())?;
        let (ptl, kn, mu, cl, d) = (refs_list(&ids), nums_list(&bs.knots)?, ints_list(&bs.mults), flag(bs.closed), bs.degree);
        let body = match &bs.w {
            None => format!("B_SPLINE_CURVE_WITH_KNOTS('',{d},({ptl}),.UNSPECIFIED.,{cl},.F.,({mu}),({kn}),.UNSPECIFIED.)"),
            Some(w) => format!(
                "( BOUNDED_CURVE() B_SPLINE_CURVE({d},({ptl}),.UNSPECIFIED.,{cl},.F.) B_SPLINE_CURVE_WITH_KNOTS(({mu}),({kn}),.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(({})) REPRESENTATION_ITEM('') )",
                nums_list(w)?
            ),
        };
        Ok(self.out.add(body))
    }

    fn bs_surface(&mut self, aff: &Affine, bs: &BsSurface) -> Result<usize, String> {
        let (mut rows, mut weights) = (Vec::new(), Vec::new());
        for i in 0..bs.nu {
            // ASM 的控制點 u 方向變化最快
            let ids = self.points(aff, (0..bs.nv).map(|j| bs.pts[j * bs.nu + i]))?;
            rows.push(format!("({})", refs_list(&ids)));
            if let Some(w) = &bs.w {
                let column: Vec<f64> = (0..bs.nv).map(|j| w[j * bs.nu + i]).collect();
                weights.push(format!("({})", nums_list(&column)?));
            }
        }
        let (rows, cu, cv) = (rows.join(","), flag(bs.closed_u), flag(bs.closed_v));
        let (mu, mv, ku, kv) = (ints_list(&bs.mu), ints_list(&bs.mv), nums_list(&bs.ku)?, nums_list(&bs.kv)?);
        let (du, dv) = (bs.du, bs.dv);
        let body = if bs.w.is_none() {
            format!("B_SPLINE_SURFACE_WITH_KNOTS('',{du},{dv},({rows}),.UNSPECIFIED.,{cu},{cv},.F.,({mu}),({mv}),({ku}),({kv}),.UNSPECIFIED.)")
        } else {
            format!(
                "( BOUNDED_SURFACE() B_SPLINE_SURFACE({du},{dv},({rows}),.UNSPECIFIED.,{cu},{cv},.F.) B_SPLINE_SURFACE_WITH_KNOTS(({mu}),({mv}),({ku}),({kv}),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({})) REPRESENTATION_ITEM('') SURFACE() )",
                weights.join(",")
            )
        };
        Ok(self.out.add(body))
    }

    fn surface(&mut self, aff: &Affine, si: i64) -> Result<usize, String> {
        if let Some(&id) = self.cache.get(&(b's', si)) {
            return Ok(id as usize);
        }
        let s = self.get(si).ok_or("面沒有曲面")?;
        let id = match s.kind.as_str() {
            "plane-surface" => {
                let a: [f64; 9] = numbers(s, B)?;
                let pl = self.out.placement(aff.point([a[0], a[1], a[2]]), aff.vector([a[3], a[4], a[5]]), aff.vector([a[6], a[7], a[8]]))?;
                self.out.add(format!("PLANE('',#{pl})"))
            }
            "cone-surface" => {
                // 中心3 軸3 主軸3 ratio，（ASM 219 起有兩個 'I' 佔位）sin cos …
                let a: [f64; 10] = numbers(s, B)?;
                let mut p = B + 10;
                while word(s, p) == Some("I") {
                    p += 1;
                }
                let [mut sin, mut cos]: [f64; 2] = numbers(s, p)?;
                if cos < 0.0 {
                    (sin, cos) = (-sin, -cos);
                    self.flip_surf.insert(si);
                }
                if (a[9] - 1.0).abs() > 1e-6 {
                    return Err("不支援橢圓錐／橢圓柱".into());
                }
                let origin = aff.point([a[0], a[1], a[2]]);
                let mut axis = aff.vector([a[3], a[4], a[5]]);
                let major = aff.vector([a[6], a[7], a[8]]);
                let r = num(len3(major) * aff.k)?;
                if sin.abs() < 1e-12 {
                    let pl = self.out.placement(origin, axis, major)?;
                    self.out.add(format!("CYLINDRICAL_SURFACE('',#{pl},{r})"))
                } else {
                    // 半徑沿 +軸的變化率 = sin/cos；STEP 半頂角須為正，否則把軸反向
                    let mut angle = sin.atan2(cos);
                    if angle < 0.0 {
                        angle = -angle;
                        axis = axis.map(|v| -v);
                    }
                    let pl = self.out.placement(origin, axis, major)?;
                    self.out.add(format!("CONICAL_SURFACE('',#{pl},{r},{})", num(angle)?))
                }
            }
            "sphere-surface" => {
                let a: [f64; 10] = numbers(s, B)?; // 中心3 半徑 u向量3 極軸3
                let pl = self.out.placement(aff.point([a[0], a[1], a[2]]), aff.vector([a[7], a[8], a[9]]), aff.vector([a[4], a[5], a[6]]))?;
                self.out.add(format!("SPHERICAL_SURFACE('',#{pl},{})", num(a[3].abs() * aff.k)?))
            }
            "torus-surface" => {
                let a: [f64; 11] = numbers(s, B)?; // 中心3 軸3 大半徑 小半徑 u向量3
                let (major, minor) = (a[6] * aff.k, a[7] * aff.k);
                let pl = self.out.placement(aff.point([a[0], a[1], a[2]]), aff.vector([a[3], a[4], a[5]]), aff.vector([a[8], a[9], a[10]]))?;
                if minor.abs() > major {
                    let body = format!("DEGENERATE_TOROIDAL_SURFACE('',#{pl},{},{},{})", num(major)?, num(minor.abs())?, flag(minor > 0.0));
                    self.out.add(body)
                } else {
                    if minor < 0.0 {
                        self.flip_surf.insert(si);
                    }
                    self.out.add(format!("TOROIDAL_SURFACE('',#{pl},{},{})", num(major)?, num(minor.abs())?))
                }
            }
            "spline-surface" => {
                let bs = match self.table.tokens(self.recs, si as usize) {
                    Some(t) => find_surface(t)?,
                    None => None,
                };
                let bs = bs.ok_or("spline-surface 沒有可用的 B 樣條資料")?;
                if word(s, B) == Some("reversed") {
                    self.flip_surf.insert(si);
                }
                self.bs_surface(aff, &bs)?
            }
            other => return Err(format!("不支援的曲面類型：{other}")),
        };
        self.cache.insert((b's', si), id as i64);
        Ok(id)
    }

    /// 回傳 None＝退化邊（例如圓錐頂點），STEP 不表示。
    fn edge(&mut self, aff: &Affine, ei: i64) -> Result<Option<usize>, String> {
        if let Some(&id) = self.cache.get(&(b'e', ei)) {
            return Ok(usize::try_from(id).ok());
        }
        let e = self.get(ei).filter(|e| e.kind == "edge").ok_or("邊遺失")?;
        let (sv, ev) = (pointer(e, B)?, pointer(e, B + 2)?);
        // 起點頂點、起點參數、終點頂點、終點參數、共邊、曲線、方向
        let ci = pointer(e, B + 5)?;
        if ci < 0 {
            self.cache.insert((b'e', ei), -1);
            return Ok(None);
        }
        let curve = self.curve(aff, ci)?;
        let same = (word(e, B + 6) != Some("reversed")) != self.curve_rev.contains(&ci);
        let a = self.vertex(aff, if sv >= 0 { sv } else { ev })?;
        let b = if ev >= 0 { self.vertex(aff, ev)? } else { a };
        let id = self.out.add(format!("EDGE_CURVE('',#{a},#{b},#{curve},{})", flag(same)));
        self.edge_verts.insert(id, [a, b]);
        self.cache.insert((b'e', ei), id as i64);
        Ok(Some(id))
    }

    fn oriented(&mut self, edge: usize, forward: bool) -> usize {
        self.out.add(format!("ORIENTED_EDGE('',*,*,#{edge},{})", flag(forward)))
    }

    /// 圓錐頂點等退化點：補一條接縫直線（底圓起點 → 頂點）。
    fn seam(&mut self, from: usize, apex: usize) -> Result<usize, String> {
        let missing = "找不到接縫頂點座標";
        let (p0, p1) = (*self.vertex_pos.get(&from).ok_or(missing)?, *self.vertex_pos.get(&apex).ok_or(missing)?);
        let line = self.out.line(p0, [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]])?;
        Ok(self.out.add(format!("EDGE_CURVE('',#{from},#{apex},#{line},.T.)")))
    }

    fn face(&mut self, aff: &Affine, f: &Rec) -> Result<usize, String> {
        let si = pointer(f, B + 4)?;
        let surface = self.surface(aff, si)?;
        let forward = (word(f, B + 5) != Some("reversed")) != self.flip_surf.contains(&si);
        let mut loops = Vec::new();
        let mut apexes = Vec::new(); // 只含退化邊的迴圈的頂點（圓錐頂點、球極點）
        for li in self.chain(pointer(f, B + 1)?)? {
            let first = pointer(self.rec(li)?, B + 1)?;
            let mut l = Loop { edges: Vec::new(), start: None };
            let mut degenerate = None;
            let mut ce = first;
            for step in 0.. {
                let c = self.get(ce).filter(|c| c.kind == "coedge").ok_or("迴圈損毀")?;
                let ei = pointer(c, B + 3)?;
                let forward = word(c, B + 4) != Some("reversed");
                match self.edge(aff, ei)? {
                    Some(edge) => {
                        if l.edges.is_empty() {
                            l.start = self.edge_verts.get(&edge).map(|v| v[usize::from(!forward)]);
                        }
                        let o = self.oriented(edge, forward);
                        l.edges.push(o);
                    }
                    None if degenerate.is_none() => {
                        if let Some(de) = self.get(ei).filter(|e| e.kind == "edge") {
                            let v = pointer(de, B)?;
                            if v >= 0 {
                                degenerate = Some(self.vertex(aff, v)?);
                            }
                        }
                    }
                    None => {}
                }
                ce = pointer(c, B)?;
                if step > MAX_LOOP {
                    return Err("迴圈過長".into());
                }
                if ce == first || ce < 0 {
                    break;
                }
            }
            if l.edges.is_empty() {
                apexes.extend(degenerate);
            } else {
                loops.push(l);
            }
        }
        // 單一退化頂點且只有一個一般迴圈時補接縫（OCCT 才分得出圓錐面的哪一側），否則用 VERTEX_LOOP
        let mut extra = Vec::new();
        for &apex in &apexes {
            match loops.first().and_then(|l| l.start).filter(|_| loops.len() == 1 && apexes.len() == 1) {
                Some(start) => {
                    let seam = self.seam(start, apex)?;
                    let there = self.oriented(seam, true);
                    let back = self.oriented(seam, false);
                    loops[0].edges.extend([there, back]);
                }
                None => {
                    let v = self.out.add(format!("VERTEX_LOOP('',#{apex})"));
                    extra.push(self.out.add(format!("FACE_BOUND('',#{v},.T.)")));
                }
            }
        }
        let mut bounds = Vec::new();
        for l in &loops {
            let id = self.out.add(format!("EDGE_LOOP('',({}))", refs_list(&l.edges)));
            let kind = if bounds.is_empty() { "FACE_OUTER_BOUND" } else { "FACE_BOUND" };
            bounds.push(self.out.add(format!("{kind}('',#{id},.T.)")));
        }
        bounds.extend(extra);
        Ok(self.out.add(format!("ADVANCED_FACE('',({}),#{surface},{})", refs_list(&bounds), flag(forward))))
    }

    /// 回傳（實體 id, 面數）。
    fn body(&mut self, body: &Rec, name: &str, scale: f64) -> Result<(Vec<usize>, usize), String> {
        let aff = self.affine(body, scale)?;
        self.vertex_pos.clear();
        self.edge_verts.clear();
        let (mut solids, mut count) = (Vec::new(), 0);
        for lump in self.chain(pointer(body, B)?)? {
            for shell in self.chain(pointer(self.rec(lump)?, B + 1)?)? {
                let mut faces = Vec::new();
                for fi in self.chain(pointer(self.rec(shell)?, B + 2)?)? {
                    let f = self.rec(fi)?;
                    if f.kind == "face" {
                        faces.push(self.face(&aff, f)?);
                    }
                }
                if !faces.is_empty() {
                    count += faces.len();
                    let shell = self.out.add(format!("CLOSED_SHELL('',({}))", refs_list(&faces)));
                    solids.push(self.out.add(format!("MANIFOLD_SOLID_BREP('{name}',#{shell})")));
                }
            }
        }
        Ok((solids, count))
    }
}

/// 把 ASM 模型轉成 STEP。`scale`：ASM 單位 → mm；`only_body`：只轉第 N 個 body。
pub fn asm_to_step(model: &AsmModel, name: &str, scale: f64, only_body: Option<usize>, uncertainty: f64) -> Result<Converted, String> {
    // STEP 字串內只放安全字元（顯示名稱另外由文件節點保存）
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let recs = &model.recs[..];
    let mut b = Builder {
        recs,
        table: SubtypeTable::build(recs),
        out: Out::default(),
        cache: HashMap::new(),
        flip_surf: HashSet::new(),
        curve_rev: HashSet::new(),
        vertex_pos: HashMap::new(),
        edge_verts: HashMap::new(),
    };
    let bodies = recs.iter().filter(|r| r.kind == "body").enumerate().filter(|(i, _)| only_body.is_none_or(|o| o == *i));
    let (mut solids, mut faces, mut skipped) = (Vec::new(), 0, Vec::new());
    for (_, body) in bodies {
        match b.body(body, &name, scale) {
            Ok((s, n)) => {
                solids.extend(s);
                faces += n;
            }
            Err(e) => skipped.push(e),
        }
    }
    if solids.is_empty() {
        return Err(skipped.into_iter().next().unwrap_or_else(|| "檔案中沒有可匯入的實體".into()));
    }

    let step = finish_step(b.out, &name, &solids, uncertainty, "Drawing123D from 123dx")?;
    Ok(Converted { step, faces, bodies: solids.len(), skipped })
}

/// 補上單位、產品資訊與檔頭，組成完整 STEP 文字（ASM 轉換與 NURBS 轉換共用）。
pub(crate) fn finish_step(mut out: Out, name: &str, solids: &[usize], uncertainty: f64, description: &str) -> Result<String, String> {
    let lu = out.add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )");
    let au = out.add("( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) )");
    let su = out.add("( NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT() )");
    let un = out.add(format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({}),#{lu},'distance_accuracy_value','')", num(uncertainty)?));
    let ctx = out.add(format!(
        "( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{un})) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{lu},#{au},#{su})) REPRESENTATION_CONTEXT('','') )"
    ));
    let origin = out.cartesian([0.0; 3])?;
    let z = out.direction([0.0, 0.0, 1.0])?;
    let x = out.direction([1.0, 0.0, 0.0])?;
    let axis = out.add(format!("AXIS2_PLACEMENT_3D('',#{origin},#{z},#{x})"));
    let sr = out.add(format!("SHAPE_REPRESENTATION('{name}',(#{axis},{}),#{ctx})", refs_list(solids)));
    let app = out.add("APPLICATION_CONTEXT('automotive design')");
    out.add(format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
    let pc = out.add(format!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
    let product = out.add(format!("PRODUCT('{name}','{name}','',(#{pc}))"));
    let pf = out.add(format!("PRODUCT_DEFINITION_FORMATION('','',#{product})"));
    let pdc = out.add(format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"));
    let pd = out.add(format!("PRODUCT_DEFINITION('design','',#{pf},#{pdc})"));
    let pds = out.add(format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
    out.add(format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{sr})"));

    let head = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('{description}'),'2;1');\nFILE_NAME('{name}.step','',(''),(''),'Drawing123D','Drawing123D','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n"
    );
    Ok(format!("{head}{}\nENDSEC;\nEND-ISO-10303-21;\n", out.lines.join("\n")))
}
