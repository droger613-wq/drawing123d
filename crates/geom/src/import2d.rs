//! L0 2D 向量匯入（SVG／DXF）→ 草圖圖元；移植自 V16 `core/import2d.ts`。
//! 全部為封閉輪廓時視為「面」（附輪廓），含開放線段時視為「草圖」；結果一律置中到原點。
use crate::sketch::{dist2, new_entity_id, sample_entity};
use crate::{SketchEntity, Vec2};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

const CHAIN_TOL: f64 = 1e-2;
const DEDUP_TOL: f64 = 1e-4;

#[derive(Clone, Debug, PartialEq)]
pub struct Import2d {
    /// true＝「面」（`contours` 可直接拉伸）；false＝一般草圖。
    pub face: bool,
    pub reason: String,
    pub entities: Vec<SketchEntity>,
    pub contours: Vec<Vec<Vec2>>,
    pub closed_count: usize,
    pub open_count: usize,
    /// 匯入後的實際寬、高（mm）。
    pub size: [f64; 2],
}

/// 建立 SVG 的應用程式（決定無單位數值的換算比例）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgSource {
    /// Illustrator、VectorCraft、Autodesk Graphic：72 DPI。
    Illustrator,
    /// Inkscape：96 DPI（0.91 版前 90 DPI）。
    Inkscape,
    /// 已是實際尺寸：1 單位＝1 mm。
    Actual,
}

#[derive(Default)]
struct Items {
    seq: u64,
    entities: Vec<SketchEntity>,
    closed: Vec<Vec<Vec2>>,
    open: Vec<Vec<Vec2>>,
}

impl Items {
    fn id(&mut self) -> String {
        new_entity_id(&mut self.seq)
    }

    fn lines(&mut self, pts: &[Vec2], closed: bool) {
        let n = pts.len();
        let count = if closed { n } else { n.saturating_sub(1) };
        for i in 0..count {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            if dist2(a, b) > 1e-6 {
                let id = self.id();
                self.entities.push(SketchEntity::Line { id, a, b });
            }
        }
    }

    /// 封閉折線輪廓（點列不含重複的終點）。
    fn ring(&mut self, ring: Vec<Vec2>) {
        if ring.len() >= 3 {
            self.lines(&ring, true);
            self.closed.push(ring);
        }
    }

    fn chain(&mut self, pts: Vec<Vec2>) {
        if pts.len() >= 2 {
            self.lines(&pts, false);
            self.open.push(pts);
        }
    }

    fn line(&mut self, a: Vec2, b: Vec2) {
        if dist2(a, b) > 1e-6 {
            self.chain(vec![a, b]);
        }
    }

    /// 單一解析圖元，並附上取樣出的封閉輪廓。
    fn closed_entity(&mut self, e: SketchEntity, contour: Vec<Vec2>) {
        self.entities.push(e);
        self.closed.push(contour);
    }

    /// 已去重的折線：首尾相接或指定封閉時視為輪廓。
    fn polyline(&mut self, mut pts: Vec<Vec2>, closed: bool) {
        if pts.len() < 2 {
            return;
        }
        let joined = dist2(pts[0], pts[pts.len() - 1]) <= CHAIN_TOL;
        if closed || (pts.len() >= 3 && joined) {
            if joined {
                pts.pop();
            }
            self.ring(pts);
        } else {
            self.chain(pts);
        }
    }
}

fn dedup(pts: &[Vec2]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_none_or(|&l| dist2(l, p) > DEDUP_TOL) {
            out.push(p);
        }
    }
    out
}

/// 以端點相接把開放折線串成迴路；回傳（封閉迴路, 仍開放的條數）。
fn chain_open(chains: &[Vec<Vec2>]) -> (Vec<Vec<Vec2>>, usize) {
    let mut closed = Vec::new();
    let mut open_pool = Vec::new();
    let is_loop = |c: &[Vec2]| c.len() >= 3 && dist2(c[0], c[c.len() - 1]) <= CHAIN_TOL;
    let push_loop = |closed: &mut Vec<Vec<Vec2>>, mut c: Vec<Vec2>| {
        c.pop();
        if c.len() >= 3 {
            closed.push(c);
        }
    };
    for c in chains.iter().map(|c| dedup(c)).filter(|c| c.len() >= 2) {
        if is_loop(&c) {
            push_loop(&mut closed, c);
        } else {
            open_pool.push(c);
        }
    }

    // 端點依格點分桶，避免大量散線時兩兩比對
    let cell = |p: Vec2| ((p[0] / CHAIN_TOL).floor() as i64, (p[1] / CHAIN_TOL).floor() as i64);
    let mut ends: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, c) in open_pool.iter().enumerate() {
        ends.entry(cell(c[0])).or_default().push(i);
        ends.entry(cell(c[c.len() - 1])).or_default().push(i);
    }
    let mut used = vec![false; open_pool.len()];
    // 找一條端點落在 `p` 的未使用折線；`prefer_head` 指定先比對它的起點或終點
    let find = |used: &[bool], p: Vec2, prefer_head: bool| -> Option<(usize, bool)> {
        let (cx, cy) = cell(p);
        let mut best: Option<(usize, bool)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &j in ends.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                    if used[j] || best.is_some_and(|(b, _)| b <= j) {
                        continue;
                    }
                    let c = &open_pool[j];
                    let head = dist2(p, c[0]) <= CHAIN_TOL;
                    let tail = dist2(p, c[c.len() - 1]) <= CHAIN_TOL;
                    if head || tail {
                        best = Some((j, if prefer_head { head } else { !tail }));
                    }
                }
            }
        }
        best
    };

    let mut open_count = 0;
    for i in 0..open_pool.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut cur = open_pool[i].clone();
        while !is_loop(&cur) {
            if let Some((j, at_head)) = find(&used, cur[cur.len() - 1], true) {
                used[j] = true;
                let mut cand = open_pool[j].clone();
                if !at_head {
                    cand.reverse();
                }
                cur.extend_from_slice(&cand[1..]);
            } else if let Some((j, at_head)) = find(&used, cur[0], false) {
                used[j] = true;
                let mut cand = open_pool[j].clone();
                if at_head {
                    cand.reverse();
                }
                cand.pop();
                cand.extend_from_slice(&cur);
                cur = cand;
            } else {
                break;
            }
        }
        if is_loop(&cur) {
            push_loop(&mut closed, cur);
        } else {
            open_count += 1;
        }
    }
    (closed, open_count)
}

fn shift(e: &mut SketchEntity, d: Vec2) {
    let sh = |p: &mut Vec2| {
        p[0] -= d[0];
        p[1] -= d[1];
    };
    match e {
        SketchEntity::Line { a, b, .. } => {
            sh(a);
            sh(b);
        }
        SketchEntity::Circle { c, .. } | SketchEntity::Arc { c, .. } | SketchEntity::Ellipse { c, .. } => sh(c),
        SketchEntity::Spline { pts, .. } => pts.iter_mut().for_each(sh),
    }
}

fn evaluate(items: Items) -> Result<Import2d, String> {
    let Items { mut entities, mut closed, open, .. } = items;
    if entities.is_empty() && closed.is_empty() && open.is_empty() {
        return Err("檔案中沒有可匯入的 2D 幾何".into());
    }
    let (chained, open_count) = chain_open(&open);
    closed.extend(chained);

    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let sampled = entities.iter().flat_map(|e| sample_entity(e, 32));
    for p in closed.iter().flatten().copied().chain(sampled) {
        if p[0].is_finite() && p[1].is_finite() {
            for k in 0..2 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
    }
    if !min[0].is_finite() {
        return Err("檔案中沒有有效的 2D 座標".into());
    }
    let center = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
    entities.iter_mut().for_each(|e| shift(e, center));
    for p in closed.iter_mut().flatten() {
        p[0] -= center[0];
        p[1] -= center[1];
    }

    let closed_count = closed.len();
    let face = closed_count > 0 && open_count == 0;
    let reason = if face {
        format!("全部為封閉輪廓（共 {closed_count} 個），自動匯入為「面」")
    } else if closed_count > 0 {
        format!("含 {open_count} 條開放線段與 {closed_count} 個封閉輪廓，自動匯入為「草圖」")
    } else {
        format!("含 {open_count} 條開放線段，自動匯入為「草圖」")
    };
    Ok(Import2d {
        face,
        reason,
        entities,
        contours: closed,
        closed_count,
        open_count,
        size: [max[0] - min[0], max[1] - min[1]],
    })
}

// ====================== SVG ======================

/// 仿射矩陣 `[a, b, c, d, e, f]` 代表 `[a c e; b d f; 0 0 1]`。
type Mat2 = [f64; 6];
const ID2: Mat2 = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn mul_mat(m: Mat2, n: Mat2) -> Mat2 {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

fn apply_mat(m: Mat2, p: Vec2) -> Vec2 {
    [m[0] * p[0] + m[2] * p[1] + m[4], m[1] * p[0] + m[3] * p[1] + m[5]]
}

/// 讀出 `s` 開頭的一個數字，回傳（值, 佔用位元組數）。
fn number_at(s: &[u8]) -> Option<(f64, usize)> {
    let digits = |mut i: usize| {
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let start = usize::from(matches!(s.first(), Some(b'+' | b'-')));
    let mut end = digits(start);
    let mut has_digit = end > start;
    if s.get(end) == Some(&b'.') {
        let frac = digits(end + 1);
        has_digit |= frac > end + 1;
        end = frac;
    }
    if !has_digit {
        return None;
    }
    if matches!(s.get(end), Some(b'e' | b'E')) {
        let sign = end + 1 + usize::from(matches!(s.get(end + 1), Some(b'+' | b'-')));
        let exp = digits(sign);
        if exp > sign {
            end = exp;
        }
    }
    let v: f64 = std::str::from_utf8(&s[..end]).ok()?.parse().ok()?;
    v.is_finite().then_some((v, end))
}

/// 以空白或逗號分隔的數列（也接受 `1-2`、`.5.5` 這類緊接寫法）。
fn numbers(s: &str) -> Vec<f64> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match number_at(&b[i..]) {
            Some((v, n)) => {
                out.push(v);
                i += n;
            }
            None => i += 1,
        }
    }
    out
}

struct SvgLength {
    value: f64,
    unit: Option<&'static str>,
    mm: f64,
}

fn svg_length(val: Option<&String>) -> Option<SvgLength> {
    let s = val?.trim();
    let (value, n) = number_at(s.as_bytes())?;
    let rest = s[n..].trim().to_ascii_lowercase();
    let (unit, mul) = match rest.as_str() {
        "" => (None, 25.4 / 96.0),
        "mm" => (Some("mm"), 1.0),
        "cm" => (Some("cm"), 10.0),
        "in" => (Some("in"), 25.4),
        "m" => (Some("m"), 1_000.0),
        "km" => (Some("km"), 1_000_000.0),
        "ft" => (Some("ft"), 304.8),
        "mi" => (Some("mi"), 1_609_344.0),
        "pt" => (Some("pt"), 25.4 / 72.0),
        "pc" => (Some("pc"), 25.4 / 6.0),
        "px" => (Some("px"), 25.4 / 96.0),
        _ => return None,
    };
    Some(SvgLength { value, unit, mm: value * mul })
}

/// 解析標籤內的 `名稱="值"`；名稱一律轉小寫。
fn attrs(raw: &str) -> HashMap<String, String> {
    let b = raw.as_bytes();
    let name_byte = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'.' | b'-');
    let mut out = HashMap::new();
    let mut i = 0;
    while i < b.len() {
        if !name_byte(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && name_byte(b[i]) {
            i += 1;
        }
        let name = raw[start..i].to_ascii_lowercase();
        let mut j = i;
        while b.get(j).is_some_and(u8::is_ascii_whitespace) {
            j += 1;
        }
        if b.get(j) != Some(&b'=') {
            continue;
        }
        j += 1;
        while b.get(j).is_some_and(u8::is_ascii_whitespace) {
            j += 1;
        }
        let Some(&q @ (b'"' | b'\'')) = b.get(j) else {
            i = j;
            continue;
        };
        let Some(len) = b[j + 1..].iter().position(|&c| c == q) else {
            break;
        };
        out.insert(name, raw[j + 1..j + 1 + len].to_owned());
        i = j + len + 2;
    }
    out
}

struct Tag<'a> {
    closing: bool,
    self_close: bool,
    /// 小寫、去掉命名空間前綴。
    name: String,
    body: &'a str,
}

/// 依序切出所有元素標籤（略過註解、宣告與 CDATA；引號內的 `>` 不算結尾）。
fn tags(text: &str) -> Vec<Tag<'_>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = text[i..].find('<') {
        let at = i + off;
        let rest = &text[at..];
        let skip = [("<!--", "-->"), ("<![CDATA[", "]]>")].iter().find(|(open, _)| rest.starts_with(open));
        if let Some((_, close)) = skip {
            match rest.find(close) {
                Some(end) => i = at + end + close.len(),
                None => break,
            }
            continue;
        }
        let mut j = at + 1;
        let mut quote = None;
        while j < b.len() {
            match (quote, b[j]) {
                (Some(q), c) if c == q => quote = None,
                (None, c @ (b'"' | b'\'')) => quote = Some(c),
                (None, b'>') => break,
                _ => {}
            }
            j += 1;
        }
        if j >= b.len() {
            break;
        }
        i = j + 1;
        let mut inner = text[at + 1..j].trim();
        if inner.starts_with(['!', '?']) {
            continue;
        }
        let closing = inner.starts_with('/');
        if closing {
            inner = inner[1..].trim_start();
        }
        let self_close = inner.ends_with('/');
        if self_close {
            inner = &inner[..inner.len() - 1];
        }
        let end = inner.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inner.len());
        let full = &inner[..end];
        if full.is_empty() {
            continue;
        }
        let name = full.rsplit(':').next().unwrap_or(full).to_ascii_lowercase();
        out.push(Tag { closing, self_close, name, body: &inner[end..] });
    }
    out
}

/// 推測 SVG 的來源應用程式（供匯入對話框的預設值）。
pub fn detect_svg_source(text: &str) -> SvgSource {
    let low = text.to_ascii_lowercase();
    let compact: String = low.chars().filter(|c| !c.is_whitespace()).map(|c| if c == '\'' { '"' } else { c }).collect();
    let actual_marks = ["data-generator=\"drawing123d\"", "data-generator=\"design123\"", "inkscape:document-units=\"mm\"", "coreldraw", "tinkercad", "123ddesign"];
    if actual_marks.iter().any(|m| compact.contains(m)) {
        return SvgSource::Actual;
    }
    if let Some(root) = tags(text).into_iter().find(|t| !t.closing && t.name == "svg") {
        let a = attrs(root.body);
        let physical = |k: &str| svg_length(a.get(k)).and_then(|l| l.unit).is_some_and(|u| matches!(u, "mm" | "cm" | "in" | "m" | "km" | "ft" | "mi"));
        if physical("width") || physical("height") {
            return SvgSource::Actual;
        }
    }
    if ["xmlns:inkscape", "inkscape:version", "figma"].iter().any(|m| low.contains(m)) {
        return SvgSource::Inkscape;
    }
    SvgSource::Illustrator
}

fn unitless_scale(source: SvgSource, text: &str) -> f64 {
    match source {
        SvgSource::Actual => 1.0,
        SvgSource::Illustrator => 25.4 / 72.0,
        SvgSource::Inkscape => {
            let old = text.find("inkscape:version").is_some_and(|i| {
                let v = text[i + "inkscape:version".len()..].trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '=' | '"' | '\''));
                v.strip_prefix("0.")
                    .and_then(|m| m.get(..2))
                    .and_then(|m| m.parse::<u32>().ok())
                    .is_some_and(|minor| minor <= 91)
            });
            25.4 / if old { 90.0 } else { 96.0 }
        }
    }
}

fn svg_transform(s: Option<&String>) -> Mat2 {
    let mut m = ID2;
    let Some(s) = s else { return m };
    let mut rest = s.as_str();
    while let Some(open) = rest.find('(') {
        let head = rest[..open].trim_end().to_ascii_lowercase();
        let Some(len) = rest[open + 1..].find(')') else { break };
        let a = numbers(&rest[open + 1..open + 1 + len]);
        rest = &rest[open + 2 + len..];
        let cur = if head.ends_with("translate") && !a.is_empty() {
            [1.0, 0.0, 0.0, 1.0, a[0], a.get(1).copied().unwrap_or(0.0)]
        } else if head.ends_with("scale") && !a.is_empty() {
            [a[0], 0.0, 0.0, a.get(1).copied().unwrap_or(a[0]), 0.0, 0.0]
        } else if head.ends_with("rotate") && !a.is_empty() {
            let (sn, cs) = a[0].to_radians().sin_cos();
            let r = [cs, sn, -sn, cs, 0.0, 0.0];
            if a.len() >= 3 {
                mul_mat([1.0, 0.0, 0.0, 1.0, a[1], a[2]], mul_mat(r, [1.0, 0.0, 0.0, 1.0, -a[1], -a[2]]))
            } else {
                r
            }
        } else if head.ends_with("matrix") && a.len() >= 6 {
            [a[0], a[1], a[2], a[3], a[4], a[5]]
        } else {
            ID2
        };
        m = mul_mat(m, cur);
    }
    m
}

/// SVG 橢圓弧參數轉點列（不含起點）。
fn arc_points(from: Vec2, radius: Vec2, rot_deg: f64, large: bool, sweep: bool, to: Vec2) -> Vec<Vec2> {
    if dist2(from, to) < 1e-9 {
        return Vec::new();
    }
    let (mut rx, mut ry) = (radius[0].abs(), radius[1].abs());
    if rx < 1e-9 || ry < 1e-9 {
        return vec![to];
    }
    let (sp, cp) = rot_deg.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) * 0.5, (from[1] - to[1]) * 0.5);
    let (xp, yp) = (cp * dx + sp * dy, -sp * dx + cp * dy);
    let lam = xp * xp / (rx * rx) + yp * yp / (ry * ry);
    if lam > 1.0 {
        rx *= lam.sqrt();
        ry *= lam.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * yp * yp - ry * ry * xp * xp).max(0.0);
    let den = rx * rx * yp * yp + ry * ry * xp * xp;
    let coef = if large == sweep { -1.0 } else { 1.0 } * if den > 1e-12 { (num / den).sqrt() } else { 0.0 };
    let (cxp, cyp) = (coef * rx * yp / ry, -coef * ry * xp / rx);
    let cx = cp * cxp - sp * cyp + (from[0] + to[0]) * 0.5;
    let cy = sp * cxp + cp * cyp + (from[1] + to[1]) * 0.5;
    let u = [(xp - cxp) / rx, (yp - cyp) / ry];
    let v = [(-xp - cxp) / rx, (-yp - cyp) / ry];
    let theta = u[1].atan2(u[0]);
    let mut delta = (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]);
    if !sweep && delta > 0.0 {
        delta -= TAU;
    }
    if sweep && delta < 0.0 {
        delta += TAU;
    }
    let steps = (delta.abs() / (PI / 16.0)).ceil().max(6.0) as usize;
    (1..=steps)
        .map(|i| {
            let t = theta + delta * i as f64 / steps as f64;
            let (px, py) = (rx * t.cos(), ry * t.sin());
            [cx + cp * px - sp * py, cy + sp * px + cp * py]
        })
        .collect()
}

struct PathScan<'a> {
    b: &'a [u8],
    i: usize,
}

impl PathScan<'_> {
    fn skip(&mut self) {
        while self.b.get(self.i).is_some_and(|&c| !(c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-'))) {
            self.i += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.b.get(self.i)?;
        c.is_ascii_alphabetic().then(|| {
            self.i += 1;
            c
        })
    }

    fn num(&mut self) -> Option<f64> {
        self.skip();
        let (v, n) = number_at(&self.b[self.i.min(self.b.len())..])?;
        self.i += n;
        Some(v)
    }

    /// 弧線旗標可能黏在一起（如 `011`），故逐字元讀取。
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.b.get(self.i)?;
        matches!(c, b'0' | b'1').then(|| {
            self.i += 1;
            c == b'1'
        })
    }

    fn pair(&mut self, origin: Vec2) -> Option<Vec2> {
        let x = self.num()?;
        let y = self.num()?;
        Some([x + origin[0], y + origin[1]])
    }
}

#[derive(Default)]
struct PathState {
    subs: Vec<(Vec<Vec2>, bool)>,
    cur: Vec<Vec2>,
    pos: Vec2,
    start: Vec2,
    cubic: Option<Vec2>,
    quad: Option<Vec2>,
}

impl PathState {
    fn flush(&mut self, closed: bool) {
        let cur = std::mem::take(&mut self.cur);
        if cur.len() >= 2 {
            self.subs.push((cur, closed));
        }
    }

    fn push(&mut self, p: Vec2) {
        // Z 之後直接接繪圖指令時，從上一個子路徑起點開始
        if self.cur.is_empty() {
            self.cur.push(self.pos);
        }
        self.cur.push(p);
        self.pos = p;
    }

    fn bezier(&mut self, ctrl: &[Vec2], segs: usize) {
        if self.cur.is_empty() {
            self.cur.push(self.pos);
        }
        let mut pts = vec![self.pos];
        pts.extend_from_slice(ctrl);
        for s in 1..=segs {
            let t = s as f64 / segs as f64;
            let mut w = pts.clone();
            for n in (1..w.len()).rev() {
                for k in 0..n {
                    w[k] = [w[k][0] + (w[k + 1][0] - w[k][0]) * t, w[k][1] + (w[k + 1][1] - w[k][1]) * t];
                }
            }
            self.cur.push(w[0]);
        }
        self.pos = ctrl[ctrl.len() - 1];
    }
}

/// 處理一個路徑指令；參數不足時回傳 None（停止解析）。
fn path_step(scan: &mut PathScan, st: &mut PathState, cmd: u8) -> Option<()> {
    let origin = if cmd.is_ascii_lowercase() { st.pos } else { [0.0, 0.0] };
    let mirror = |c: Option<Vec2>, p: Vec2| c.map_or(p, |c| [2.0 * p[0] - c[0], 2.0 * p[1] - c[1]]);
    let (prev_cubic, prev_quad) = (st.cubic.take(), st.quad.take());
    match cmd.to_ascii_uppercase() {
        b'M' => {
            let p = scan.pair(origin)?;
            st.flush(false);
            st.pos = p;
            st.start = p;
            st.cur = vec![p];
        }
        b'L' => {
            let p = scan.pair(origin)?;
            st.push(p);
        }
        b'H' => {
            let x = scan.num()? + origin[0];
            st.push([x, st.pos[1]]);
        }
        b'V' => {
            let y = scan.num()? + origin[1];
            st.push([st.pos[0], y]);
        }
        c @ (b'C' | b'S') => {
            let c1 = if c == b'C' { scan.pair(origin)? } else { mirror(prev_cubic, st.pos) };
            let c2 = scan.pair(origin)?;
            let end = scan.pair(origin)?;
            st.bezier(&[c1, c2, end], 8);
            st.cubic = Some(c2);
        }
        c @ (b'Q' | b'T') => {
            let c1 = if c == b'Q' { scan.pair(origin)? } else { mirror(prev_quad, st.pos) };
            let end = scan.pair(origin)?;
            st.bezier(&[c1, end], 6);
            st.quad = Some(c1);
        }
        b'A' => {
            let radius = scan.pair([0.0, 0.0])?;
            let rot = scan.num()?;
            let large = scan.flag()?;
            let sweep = scan.flag()?;
            let end = scan.pair(origin)?;
            for p in arc_points(st.pos, radius, rot, large, sweep, end) {
                st.push(p);
            }
            st.pos = end;
        }
        _ => return None,
    }
    Some(())
}

/// 解析路徑資料為多個子路徑（點列, 是否以 Z 封閉）。
fn svg_path(d: &str) -> Vec<(Vec<Vec2>, bool)> {
    let mut scan = PathScan { b: d.as_bytes(), i: 0 };
    let mut st = PathState::default();
    let mut last = 0u8;
    loop {
        scan.skip();
        if scan.i >= scan.b.len() {
            break;
        }
        let cmd = match scan.command() {
            Some(c) => c,
            None => match last {
                b'M' => b'L',
                b'm' => b'l',
                0 | b'Z' | b'z' => break,
                c => c,
            },
        };
        if cmd.eq_ignore_ascii_case(&b'Z') {
            st.flush(true);
            st.pos = st.start;
            st.cubic = None;
            st.quad = None;
        } else if path_step(&mut scan, &mut st, cmd).is_none() {
            break;
        }
        last = cmd;
    }
    st.flush(false);
    st.subs
}

fn svg_shape(items: &mut Items, tag: &str, a: &HashMap<String, String>, m: Mat2) {
    // SVG Y 軸朝下 → CAD Y 軸朝上
    let cad = |p: Vec2| {
        let q = apply_mat(m, p);
        [q[0], -q[1]]
    };
    let num = |k: &str| a.get(k).and_then(|v| number_at(v.trim().as_bytes())).map_or(0.0, |(v, _)| v);
    let round = |c: Vec2, rx: f64, ry: f64| -> Vec<Vec2> {
        (0..64)
            .map(|i| {
                let t = i as f64 / 64.0 * TAU;
                cad([c[0] + rx * t.cos(), c[1] + ry * t.sin()])
            })
            .collect()
    };
    let (sx, sy) = (m[0].hypot(m[1]), m[2].hypot(m[3]));
    let dot = m[0] * m[2] + m[1] * m[3];
    match tag {
        "rect" => {
            let (x, y, w, h) = (num("x"), num("y"), num("width"), num("height"));
            if !(w > 0.0 && h > 0.0) {
                return;
            }
            let (ax, ay) = (num("rx"), num("ry"));
            let rx = (w / 2.0).min(if ax != 0.0 { ax } else { ay });
            let ry = (h / 2.0).min(if ay != 0.0 { ay } else { ax });
            let pts = if rx > 1e-4 && ry > 1e-4 {
                let d = format!(
                    "M{},{y} H{} A{rx},{ry} 0 0 1 {},{} V{} A{rx},{ry} 0 0 1 {},{} H{} A{rx},{ry} 0 0 1 {x},{} V{} A{rx},{ry} 0 0 1 {},{y} Z",
                    x + rx,
                    x + w - rx,
                    x + w,
                    y + ry,
                    y + h - ry,
                    x + w - rx,
                    y + h,
                    x + rx,
                    y + h - ry,
                    y + ry,
                    x + rx,
                );
                svg_path(&d).into_iter().next().map(|s| s.0).unwrap_or_default()
            } else {
                vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
            };
            let ring = dedup(&pts.into_iter().map(cad).collect::<Vec<_>>());
            items.polyline(ring, true);
        }
        "circle" => {
            let (c, r) = ([num("cx"), num("cy")], num("r"));
            if r > 0.0 {
                let contour = round(c, r, r);
                if sx > 1e-9 && (sx - sy).abs() <= 1e-5 * sx.max(1.0) && dot.abs() <= 1e-5 * sx * sy {
                    let id = items.id();
                    items.closed_entity(SketchEntity::Circle { id, c: cad(c), r: r * sx }, contour);
                } else {
                    items.ring(contour);
                }
            }
        }
        "ellipse" => {
            let (c, rx, ry) = ([num("cx"), num("cy")], num("rx"), num("ry"));
            if rx > 0.0 && ry > 0.0 {
                let contour = round(c, rx, ry);
                if dot.abs() < 1e-5 * sx * sy {
                    let id = items.id();
                    let e = SketchEntity::Ellipse { id, c: cad(c), rx: rx * sx, ry: ry * sy, rot: (-m[1]).atan2(m[0]) };
                    items.closed_entity(e, contour);
                } else {
                    items.ring(contour);
                }
            }
        }
        "line" => items.line(cad([num("x1"), num("y1")]), cad([num("x2"), num("y2")])),
        "polyline" | "polygon" => {
            let n = a.get("points").map(|p| numbers(p)).unwrap_or_default();
            let mut pts = dedup(&n.chunks_exact(2).map(|c| cad([c[0], c[1]])).collect::<Vec<_>>());
            if tag == "polygon" && pts.len() >= 3 {
                if dist2(pts[0], pts[pts.len() - 1]) <= DEDUP_TOL {
                    pts.pop();
                }
                items.ring(pts);
            } else {
                items.chain(pts);
            }
        }
        "path" => {
            for (pts, closed) in a.get("d").map(|d| svg_path(d)).unwrap_or_default() {
                let pts = dedup(&pts.into_iter().map(cad).collect::<Vec<_>>());
                items.polyline(pts, closed);
            }
        }
        _ => {}
    }
}

/// 解析 SVG；`source` 為 None 時自動偵測（此時帶 `px` 單位的尺寸一律視為 96 DPI）。
pub fn parse_svg(text: &str, source: Option<SvgSource>) -> Result<Import2d, String> {
    let unitless = unitless_scale(source.unwrap_or_else(|| detect_svg_source(text)), text);
    let mut stack = vec![ID2];
    let mut items = Items::default();
    let mut root_seen = false;
    let mut defs_depth = 0usize;
    for tag in tags(text) {
        let name = tag.name.as_str();
        let hidden_container = matches!(name, "defs" | "clippath" | "mask" | "symbol");
        let grouping = matches!(name, "svg" | "g");
        if tag.closing {
            if hidden_container && defs_depth > 0 {
                defs_depth -= 1;
            } else if defs_depth == 0 && grouping && stack.len() > 1 {
                stack.pop();
            }
            continue;
        }
        if hidden_container && !tag.self_close {
            defs_depth += 1;
            continue;
        }
        if defs_depth > 0 {
            continue;
        }
        let a = attrs(tag.body);
        let mut local = svg_transform(a.get("transform"));
        if name == "svg" && !root_seen {
            root_seen = true;
            let to_mm = |k: &str| {
                svg_length(a.get(k)).map(|l| match l.unit {
                    Some("px") if source.is_some() => l.value * unitless,
                    Some(_) => l.mm,
                    None => l.value * unitless,
                })
            };
            let w = to_mm("width").filter(|v| *v != 0.0);
            let h = to_mm("height").filter(|v| *v != 0.0);
            let vb = a.get("viewbox").map(|v| numbers(v)).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
            local = if let Some(vb) = vb {
                let sx = w.map(|w| w / vb[2]).or_else(|| h.map(|h| h / vb[3])).unwrap_or(unitless);
                let sy = h.map(|h| h / vb[3]).unwrap_or(sx);
                mul_mat([sx, 0.0, 0.0, sy, -vb[0] * sx, -vb[1] * sy], local)
            } else {
                mul_mat([unitless, 0.0, 0.0, unitless, 0.0, 0.0], local)
            };
        }
        let parent = stack.last().copied().unwrap_or(ID2);
        let cur = mul_mat(parent, local);
        if grouping && !tag.self_close {
            stack.push(cur);
        }
        svg_shape(&mut items, name, &a, cur);
    }
    evaluate(items)
}

// ====================== DXF ======================

/// 由 `from` 到 `to` 的聚合線段（bulge＝tan(圓心角/4)）取樣，不含起點。
fn bulge_points(from: Vec2, to: Vec2, bulge: f64) -> Vec<Vec2> {
    let chord = dist2(from, to);
    if bulge.abs() < 1e-6 || chord < 1e-9 {
        return vec![to];
    }
    let theta = 4.0 * bulge.atan();
    let r = chord * (1.0 + bulge * bulge) / (4.0 * bulge.abs());
    let d = chord * (1.0 - bulge * bulge) / (4.0 * bulge);
    let (nx, ny) = (-(to[1] - from[1]) / chord, (to[0] - from[0]) / chord);
    let c = [(from[0] + to[0]) * 0.5 + d * nx, (from[1] + to[1]) * 0.5 + d * ny];
    let a0 = (from[1] - c[1]).atan2(from[0] - c[0]);
    let steps = (theta.abs() / (PI / 16.0)).ceil().max(4.0) as usize;
    (1..=steps)
        .map(|i| {
            let a = a0 + theta * i as f64 / steps as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

fn push_polyline(items: &mut Items, verts: &[(Vec2, f64)], closed: bool) {
    if verts.len() < 2 {
        return;
    }
    let mut pts = vec![verts[0].0];
    let count = if closed { verts.len() } else { verts.len() - 1 };
    for i in 0..count {
        pts.extend(bulge_points(verts[i].0, verts[(i + 1) % verts.len()].0, verts[i].1));
    }
    items.polyline(dedup(&pts), closed);
}

type Pair<'a> = (i32, &'a str);

fn real(v: &str) -> f64 {
    v.parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(0.0)
}

fn dxf_value(blk: &[Pair], code: i32) -> Option<f64> {
    blk.iter().find(|p| p.0 == code).and_then(|p| p.1.parse::<f64>().ok()).filter(|v| v.is_finite())
}

fn dxf_entity(items: &mut Items, kind: &str, blk: &[Pair], unit: f64) {
    let get = |code: i32| dxf_value(blk, code).unwrap_or(0.0);
    let point = |cx: i32, cy: i32| [get(cx) * unit, get(cy) * unit];
    let flags = get(70) as i64;
    match kind {
        "LINE" => items.line(point(10, 20), point(11, 21)),
        "CIRCLE" => {
            let (c, r) = (point(10, 20), get(40) * unit);
            if r > 0.0 {
                let e = SketchEntity::Circle { id: items.id(), c, r };
                let mut contour = sample_entity(&e, 64);
                contour.pop();
                items.closed_entity(e, contour);
            }
        }
        "ARC" => {
            let (c, r) = (point(10, 20), get(40) * unit);
            let a0 = get(50).to_radians();
            let mut a1 = get(51).to_radians();
            if a1 <= a0 {
                a1 = a0 + (a1 - a0).rem_euclid(TAU);
                if a1 - a0 < 1e-9 {
                    a1 = a0 + TAU;
                }
            }
            if r > 0.0 {
                let e = SketchEntity::Arc { id: items.id(), c, r, a0, a1 };
                items.open.push(sample_entity(&e, 48));
                items.entities.push(e);
            }
        }
        "ELLIPSE" => {
            let (c, major) = (point(10, 20), point(11, 21));
            let rx = major[0].hypot(major[1]);
            let ry = rx * dxf_value(blk, 40).unwrap_or(1.0);
            if rx > 0.0 && ry > 0.0 {
                let e = SketchEntity::Ellipse { id: items.id(), c, rx, ry, rot: major[1].atan2(major[0]) };
                let mut contour = sample_entity(&e, 64);
                contour.pop();
                items.closed_entity(e, contour);
            }
        }
        "LWPOLYLINE" => {
            let mut verts: Vec<(Vec2, f64)> = Vec::new();
            for &(code, v) in blk {
                match code {
                    10 => verts.push(([real(v) * unit, 0.0], 0.0)),
                    20 => {
                        if let Some(l) = verts.last_mut() {
                            l.0[1] = real(v) * unit;
                        }
                    }
                    42 => {
                        if let Some(l) = verts.last_mut() {
                            l.1 = real(v);
                        }
                    }
                    _ => {}
                }
            }
            push_polyline(items, &verts, flags & 1 != 0);
        }
        "SPLINE" => {
            let (mut fit, mut ctrl) = (Vec::new(), Vec::new());
            let (mut fx, mut cx) = (0.0, 0.0);
            for &(code, v) in blk {
                match code {
                    11 => fx = real(v) * unit,
                    21 => fit.push([fx, real(v) * unit]),
                    10 => cx = real(v) * unit,
                    20 => ctrl.push([cx, real(v) * unit]),
                    _ => {}
                }
            }
            let mut pts: Vec<Vec2> = if fit.len() >= 2 { fit } else { ctrl };
            if pts.len() < 2 {
                return;
            }
            let joined = dist2(pts[0], pts[pts.len() - 1]) <= CHAIN_TOL;
            let closed = flags & 1 != 0 || (pts.len() >= 3 && joined);
            if closed && joined {
                pts.pop();
            }
            let e = SketchEntity::Spline { id: items.id(), pts, closed };
            let mut sampled = sample_entity(&e, 48);
            if closed && sampled.len() >= 4 {
                sampled.pop();
                items.closed_entity(e, sampled);
            } else {
                items.open.push(sampled);
                items.entities.push(e);
            }
        }
        _ => {}
    }
}

pub fn parse_dxf(text: &str) -> Result<Import2d, String> {
    let lines: Vec<&str> = text.lines().collect();
    let pairs: Vec<Pair> = lines
        .chunks_exact(2)
        .filter_map(|c| Some((c[0].trim().parse::<i32>().ok()?, c[1].trim())))
        .collect();
    // $INSUNITS：1 英吋、2 英呎、3 英里、4 mm、5 cm、6 m、7 公里；其他一律當 mm
    let unit = pairs
        .windows(2)
        .find(|w| w[0] == (9, "$INSUNITS") && w[1].0 == 70)
        .map_or(1.0, |w| match w[1].1 {
            "1" => 25.4,
            "2" => 304.8,
            "3" => 1_609_344.0,
            "5" => 10.0,
            "6" => 1000.0,
            "7" => 1_000_000.0,
            _ => 1.0,
        });
    let start = pairs.iter().position(|&p| p == (2, "ENTITIES")).map_or(0, |i| i + 1);
    let end = pairs[start..].iter().position(|&p| p == (0, "ENDSEC")).map_or(pairs.len(), |i| start + i);

    // 依群組碼 0 切成區塊
    let mut blocks: Vec<(String, &[Pair])> = Vec::new();
    let mut i = start;
    while i < end {
        if pairs[i].0 != 0 {
            i += 1;
            continue;
        }
        let kind = pairs[i].1.to_ascii_uppercase();
        let from = i + 1;
        i = from;
        while i < end && pairs[i].0 != 0 {
            i += 1;
        }
        blocks.push((kind, &pairs[from..i]));
    }

    let mut items = Items::default();
    let mut it = blocks.into_iter().peekable();
    while let Some((kind, blk)) = it.next() {
        if kind != "POLYLINE" {
            dxf_entity(&mut items, &kind, blk, unit);
            continue;
        }
        let closed = dxf_value(blk, 70).unwrap_or(0.0) as i64 & 1 != 0;
        let mut verts = Vec::new();
        while let Some((_, v)) = it.next_if(|(k, _)| k == "VERTEX") {
            let get = |code: i32| dxf_value(v, code).unwrap_or(0.0);
            verts.push(([get(10) * unit, get(20) * unit], get(42)));
        }
        it.next_if(|(k, _)| k == "SEQEND");
        push_polyline(&mut items, &verts, closed);
    }
    evaluate(items)
}

/// 點是否落在「2D 面」的實心部分（奇偶規則，內孔不算）。
pub fn in_face(contours: &[Vec<Vec2>], p: Vec2) -> bool {
    let mut inside = false;
    for c in contours {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + c.len() - 1) % c.len()]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
                inside = !inside;
            }
        }
    }
    inside
}

/// 副檔名或內容是否為 SVG。
pub fn is_svg(file_name: &str, text: &str) -> bool {
    file_name.to_ascii_lowercase().ends_with(".svg") || text.contains("<svg ") || text.contains("<svg>") || text.contains("<svg\n") || text.contains("<svg\r")
}

pub fn parse_2d(text: &str, file_name: &str, source: Option<SvgSource>) -> Result<Import2d, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if is_svg(file_name, text) {
        parse_svg(text, source)
    } else if file_name.to_ascii_lowercase().ends_with(".dxf") || text.contains("ENTITIES") {
        parse_dxf(text)
    } else {
        Err("不支援的 2D 檔案格式（僅支援 .svg 與 .dxf）".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3
    }

    fn svg(body: &str) -> String {
        format!(r#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">{body}</svg>"#)
    }

    #[test]
    fn svg_closed_shapes_become_a_centred_face() {
        let r = parse_2d(
            &svg(r#"<rect x="10" y="10" width="40" height="20"/><circle cx="70" cy="20" r="10"/><!-- <rect x="0" y="0" width="999" height="9"/> --><defs><circle r="500"/></defs>"#),
            "a.svg",
            None,
        )
        .unwrap();
        assert!(r.face);
        assert_eq!((r.closed_count, r.open_count, r.contours.len()), (2, 0, 2));
        assert!(near(r.size[0], 70.0) && near(r.size[1], 20.0), "{:?}", r.size);
        assert_eq!(r.entities.len(), 5);
        assert!(in_face(&r.contours, [-15.0, 0.0]) && !in_face(&r.contours, [10.0, 0.0]));
        let ring = vec![vec![[0.0, 0.0], [9.0, 0.0], [9.0, 9.0], [0.0, 9.0]], vec![[3.0, 3.0], [6.0, 3.0], [6.0, 6.0], [3.0, 6.0]]];
        assert!(in_face(&ring, [1.0, 1.0]) && !in_face(&ring, [4.5, 4.5]));
        assert!(matches!(r.entities[4], SketchEntity::Circle { c, r, .. } if near(c[0], 25.0) && near(c[1], 0.0) && near(r, 10.0)));
        let mut ids: Vec<&str> = r.entities.iter().map(crate::sketch::entity_id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5);
    }

    #[test]
    fn svg_open_segments_chain_into_loops_or_stay_a_sketch() {
        // 三條散線首尾相接（含反向）→ 一個封閉輪廓
        let tri = r#"<line x1="0" y1="0" x2="30" y2="0"/><line x1="30" y1="30" x2="30" y2="0"/><path d="M30 30 L0 0"/>"#;
        let r = parse_svg(&svg(tri), None).unwrap();
        assert!(r.face, "{}", r.reason);
        assert_eq!((r.closed_count, r.contours[0].len()), (1, 3));
        let r = parse_svg(&svg(&format!(r#"{tri}<polyline points="50,0 60,0 60,10"/>"#)), None).unwrap();
        assert!(!r.face);
        assert_eq!(r.reason, "含 1 條開放線段與 1 個封閉輪廓，自動匯入為「草圖」");
    }

    #[test]
    fn svg_path_commands_arcs_and_transforms() {
        // 相對指令、隱含重複、黏在一起的弧線旗標
        let r = parse_svg(&svg(r#"<g transform="translate(5,5) scale(2)"><path d="m0 0 10 0a5 5 0 0110 0v10h-20z"/></g>"#), None).unwrap();
        assert!(r.face);
        assert!(near(r.size[0], 40.0) && near(r.size[1], 30.0), "{:?}", r.size);
        let s = svg_path("M0,0C0,10 10,10 10,0S20,-10 20,0Q25,5 30,0T40,0");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].0.len(), 1 + 8 + 8 + 6 + 6);
        assert_eq!(numbers("1-2.5.5e1,3"), vec![1.0, -2.5, 5.0, 3.0]);
    }

    #[test]
    fn svg_source_detection_and_scale() {
        let raw = r#"<svg viewBox="0 0 72 72"><rect width="72" height="72"/></svg>"#;
        assert_eq!(detect_svg_source(raw), SvgSource::Illustrator);
        assert!(near(parse_svg(raw, None).unwrap().size[0], 25.4));
        assert!(near(parse_svg(raw, Some(SvgSource::Actual)).unwrap().size[0], 72.0));
        assert!(near(parse_svg(raw, Some(SvgSource::Inkscape)).unwrap().size[0], 19.05));
        let old = r#"<svg xmlns:inkscape="x" inkscape:version="0.91 r"><rect width="90" height="9"/></svg>"#;
        assert_eq!(detect_svg_source(old), SvgSource::Inkscape);
        assert!(near(parse_svg(old, None).unwrap().size[0], 25.4));
        assert_eq!(detect_svg_source(&svg("")), SvgSource::Actual);
        // m／ft 後綴的實體尺寸
        let m = r#"<svg width="0.0254m" height="0.0254m" viewBox="0 0 100 100"><rect width="100" height="100"/></svg>"#;
        assert!(near(parse_svg(m, None).unwrap().size[0], 25.4));
        let ft = r#"<svg width="1ft" height="1ft" viewBox="0 0 100 100"><rect width="100" height="100"/></svg>"#;
        assert!(near(parse_svg(ft, None).unwrap().size[0], 304.8));
        let px = r#"<svg width="96px" height="96px" viewBox="0 0 96 96"><rect width="96" height="96"/></svg>"#;
        assert!(near(parse_svg(px, None).unwrap().size[0], 25.4));
        assert!(near(parse_svg(px, Some(SvgSource::Illustrator)).unwrap().size[0], 96.0 * 25.4 / 72.0));
    }

    fn dxf(unit: &str, body: &[(i32, &str)]) -> String {
        let mut p: Vec<(i32, &str)> = vec![(0, "SECTION"), (2, "HEADER"), (9, "$INSUNITS"), (70, unit), (0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")];
        p.extend_from_slice(body);
        p.extend([(0, "ENDSEC"), (0, "EOF")]);
        p.iter().map(|(c, v)| format!("{c:>3}\r\n{v}\r\n")).collect()
    }

    #[test]
    fn dxf_polylines_units_and_bulge() {
        // 英吋；LWPOLYLINE 跑道形（兩段半圓 bulge=1）
        let t = dxf(
            "1",
            &[(0, "LWPOLYLINE"), (90, "4"), (70, "1"), (10, "0"), (20, "0"), (10, "2"), (20, "0"), (42, "1"), (10, "2"), (20, "1"), (10, "0"), (20, "1"), (42, "1")],
        );
        let r = parse_2d(&t, "a.dxf", None).unwrap();
        assert!(r.face, "{}", r.reason);
        assert!((r.size[0] - 3.0 * 25.4).abs() < 0.05 && near(r.size[1], 25.4), "{:?}", r.size);
        // 英里（3）與公里（7）：小座標換算成 mm
        let line = [(0, "LINE"), (10, "0"), (20, "0"), (11, "0.001"), (21, "0")];
        let r = parse_dxf(&dxf("3", &line)).unwrap();
        assert!((r.size[0] - 1609.344).abs() < 0.01, "{:?}", r.size);
        let r = parse_dxf(&dxf("7", &line)).unwrap();
        assert!((r.size[0] - 1000.0).abs() < 0.01, "{:?}", r.size);
        // 舊式 POLYLINE＋VERTEX
        let t = dxf("4", &[(0, "POLYLINE"), (70, "1"), (0, "VERTEX"), (10, "0"), (20, "0"), (0, "VERTEX"), (10, "10"), (20, "0"), (0, "VERTEX"), (10, "0"), (20, "10"), (0, "SEQEND")]);
        let r = parse_dxf(&t).unwrap();
        assert_eq!((r.face, r.entities.len()), (true, 3));
    }

    #[test]
    fn dxf_lines_arcs_and_curves() {
        // 一條線＋半圓弧串成封閉 D 形；另有圓、橢圓、封閉雲形線
        let t = dxf(
            "4",
            &[
                (0, "LINE"), (10, "-10"), (20, "0"), (11, "10"), (21, "0"),
                (0, "ARC"), (10, "0"), (20, "0"), (40, "10"), (50, "0"), (51, "180"),
                (0, "CIRCLE"), (10, "40"), (20, "0"), (40, "5"),
                (0, "ELLIPSE"), (10, "70"), (20, "0"), (11, "0"), (21, "8"), (40, "0.5"),
                (0, "SPLINE"), (70, "1"), (11, "100"), (21, "0"), (11, "110"), (21, "0"), (11, "105"), (21, "8"),
            ],
        );
        let r = parse_dxf(&t).unwrap();
        assert!(r.face, "{}", r.reason);
        assert_eq!((r.closed_count, r.entities.len()), (4, 5));
        let open = parse_dxf(&dxf("4", &[(0, "ARC"), (10, "0"), (20, "0"), (40, "10"), (50, "0"), (51, "90")])).unwrap();
        assert_eq!((open.face, open.open_count), (false, 1));
    }

    #[test]
    fn rejects_empty_and_unknown_files() {
        assert_eq!(parse_2d("<svg></svg>", "a.svg", None).unwrap_err(), "檔案中沒有可匯入的 2D 幾何");
        assert_eq!(parse_2d("hello", "a.txt", None).unwrap_err(), "不支援的 2D 檔案格式（僅支援 .svg 與 .dxf）");
        assert_eq!(parse_dxf("").unwrap_err(), "檔案中沒有可匯入的 2D 幾何");
    }
}
