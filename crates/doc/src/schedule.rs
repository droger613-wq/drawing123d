//! 數量表計算與 CSV 匯出：牆／樓板／門窗／樓梯／屋頂讀參數，零件與一般物件依名稱／尺寸歸類。

use crate::{Doc, SceneNode};
use geom::build::Build;
use geom::{Geom, LengthUnit, PrimKind};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleKind {
    Wall,
    Slab,
    Door,
    Window,
    Stairs,
    Roof,
    Part,
    Object,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshMeasure {
    pub size_mm: [f64; 3],
    pub volume_mm3: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduleOpts {
    pub group_by_storey: bool,
    /// `None` = 全部；`Some("")` = 未標記；`Some(id)` = 指定標記 id。
    pub tag: Option<String>,
    /// `None` = 跟隨 `doc.display_unit`。
    pub unit: Option<LengthUnit>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScheduleRow {
    pub kind: ScheduleKind,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_key: Option<String>,
    pub spec: String,
    pub dims_mm: Vec<f64>,
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_mm2: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_mm3: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storey_name: Option<String>,
    pub node_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScheduleReport {
    pub unit: LengthUnit,
    pub group_by_storey: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag_filter: Option<String>,
    pub rows: Vec<ScheduleRow>,
    pub total_count: usize,
    pub wall_area_mm2: f64,
    pub wall_volume_mm3: f64,
    pub slab_area_mm2: f64,
    pub slab_volume_mm3: f64,
    pub total_volume_mm3: f64,
}

pub struct CsvLabels<'a> {
    pub storey: &'a str,
    pub category: &'a str,
    pub name: &'a str,
    pub spec: &'a str,
    pub count: &'a str,
    pub length: &'a str,
    pub area: &'a str,
    pub volume: &'a str,
    pub unassigned_storey: &'a str,
    pub kind: &'a dyn Fn(ScheduleKind) -> &'a str,
    pub translate: Option<&'a dyn Fn(&str) -> Option<String>>,
}

impl CsvLabels<'static> {
    pub fn zh_tw() -> Self {
        Self {
            storey: "樓層",
            category: "類別",
            name: "名稱",
            spec: "規格",
            count: "數量",
            length: "長度",
            area: "面積",
            volume: "體積",
            unassigned_storey: "未指定",
            kind: &|k| match k {
                ScheduleKind::Wall => "牆",
                ScheduleKind::Slab => "樓板",
                ScheduleKind::Door => "門",
                ScheduleKind::Window => "窗",
                ScheduleKind::Stairs => "樓梯",
                ScheduleKind::Roof => "屋頂",
                ScheduleKind::Part => "零件",
                ScheduleKind::Object => "物件",
            },
            translate: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct GroupKey {
    storey_ord: usize,
    storey_id: Option<String>,
    kind: ScheduleKind,
    name_id: String,
    dims_q: Vec<i64>,
}

struct Item<'a> {
    kind: ScheduleKind,
    name: String,
    name_key: Option<String>,
    name_id: String,
    spec: String,
    dims_mm: Vec<f64>,
    dims_q: Vec<i64>,
    length_mm: Option<f64>,
    area_mm2: Option<f64>,
    volume_mm3: Option<f64>,
    top_id: &'a str,
    storey_id: Option<&'a str>,
}

struct Ctx<'a> {
    doc: &'a Doc,
    unit: LengthUnit,
    by_storey: bool,
    tag_filter: Option<&'a str>,
    storey_ord: BTreeMap<&'a str, usize>,
    storey_name: BTreeMap<&'a str, &'a str>,
    rows: BTreeMap<GroupKey, ScheduleRow>,
}

impl<'a> Ctx<'a> {
    fn tag_ok(&self, eff: Option<&str>) -> bool {
        match self.tag_filter {
            None => true,
            Some("") => eff.is_none(),
            Some(t) => eff == Some(t),
        }
    }

    fn push(&mut self, item: Item<'a>) {
        let sid = if self.by_storey { item.storey_id } else { None };
        let ord = sid.and_then(|s| self.storey_ord.get(s).copied()).unwrap_or(usize::MAX);
        let key = GroupKey {
            storey_ord: ord,
            storey_id: sid.map(str::to_owned),
            kind: item.kind,
            name_id: item.name_id,
            dims_q: item.dims_q,
        };
        let row = match self.rows.entry(key) {
            std::collections::btree_map::Entry::Vacant(v) => v.insert(ScheduleRow {
                kind: item.kind,
                name: item.name,
                name_key: item.name_key,
                spec: item.spec,
                dims_mm: item.dims_mm,
                count: 0,
                length_mm: None,
                area_mm2: None,
                volume_mm3: None,
                storey_id: sid.map(str::to_owned),
                storey_name: sid.and_then(|s| self.storey_name.get(s).map(|&n| n.to_owned())),
                node_ids: Vec::new(),
            }),
            std::collections::btree_map::Entry::Occupied(o) => {
                let r = o.into_mut();
                if r.spec.is_empty() && !item.spec.is_empty() {
                    r.spec = item.spec;
                    r.dims_mm = item.dims_mm;
                }
                r
            }
        };
        row.count += 1;
        add_opt(&mut row.length_mm, item.length_mm);
        add_opt(&mut row.area_mm2, item.area_mm2);
        add_opt(&mut row.volume_mm3, item.volume_mm3);
        if !row.node_ids.iter().any(|id| id == item.top_id) {
            row.node_ids.push(item.top_id.to_owned());
        }
    }
}

pub fn build_schedule(
    doc: &Doc,
    opts: &ScheduleOpts,
    mesh_of: &mut dyn FnMut(&str) -> Option<MeshMeasure>,
) -> ScheduleReport {
    let unit = opts.unit.unwrap_or(doc.display_unit);
    let storeys = doc.storeys().list();
    let by_storey = opts.group_by_storey && !storeys.is_empty();
    let mut ctx = Ctx {
        doc,
        unit,
        by_storey,
        tag_filter: opts.tag.as_deref(),
        storey_ord: storeys.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect(),
        storey_name: storeys.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect(),
        rows: BTreeMap::new(),
    };
    for node in &doc.nodes {
        visit(&mut ctx, node, node.id(), node.mark().storey.as_deref(), None, mesh_of);
    }
    let rows: Vec<ScheduleRow> = ctx.rows.into_values().collect();
    let (mut total_count, mut wall_a, mut wall_v, mut slab_a, mut slab_v, mut total_v) =
        (0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for r in &rows {
        total_count += r.count;
        total_v += r.volume_mm3.unwrap_or(0.0);
        if r.kind == ScheduleKind::Wall {
            wall_a += r.area_mm2.unwrap_or(0.0);
            wall_v += r.volume_mm3.unwrap_or(0.0);
        } else if r.kind == ScheduleKind::Slab {
            slab_a += r.area_mm2.unwrap_or(0.0);
            slab_v += r.volume_mm3.unwrap_or(0.0);
        }
    }
    ScheduleReport {
        unit,
        group_by_storey: by_storey,
        tag_filter: opts.tag.clone(),
        rows,
        total_count,
        wall_area_mm2: wall_a,
        wall_volume_mm3: wall_v,
        slab_area_mm2: slab_a,
        slab_volume_mm3: slab_v,
        total_volume_mm3: total_v,
    }
}

fn visit<'a>(
    ctx: &mut Ctx<'a>,
    node: &'a SceneNode,
    top_id: &'a str,
    storey: Option<&'a str>,
    parent_tag: Option<&'a str>,
    mesh_of: &mut dyn FnMut(&str) -> Option<MeshMeasure>,
) {
    let eff_tag = node.mark().tag.as_deref().or(parent_tag);
    match node {
        SceneNode::Sketch(_) => {}
        SceneNode::Group(g) => visit_group(ctx, node, g, top_id, storey, eff_tag, mesh_of),
        SceneNode::Solid(s) if ctx.tag_ok(eff_tag) => {
            ctx.push(solid_item(ctx.doc, node, s, ctx.unit, top_id, storey, mesh_of));
        }
        SceneNode::Solid(_) => {}
        SceneNode::Instance(i) if ctx.tag_ok(eff_tag) => {
            let name = ctx.doc.part(&i.part_id).map(|p| p.name.clone()).unwrap_or_else(|| i.name.clone());
            let m = mesh_of(&i.id);
            ctx.push(part_item(name, i.part_id.clone(), m, ctx.unit, top_id, storey));
        }
        SceneNode::Instance(_) => {}
        SceneNode::Assembly(a) if ctx.tag_ok(eff_tag) => visit_assembly(ctx, a, top_id, storey, mesh_of),
        SceneNode::Assembly(_) => {}
    }
}

fn visit_group<'a>(
    ctx: &mut Ctx<'a>,
    node: &'a SceneNode,
    g: &'a crate::GroupNode,
    top_id: &'a str,
    storey: Option<&'a str>,
    eff_tag: Option<&'a str>,
    mesh_of: &mut dyn FnMut(&str) -> Option<MeshMeasure>,
) {
    if let Some(o) = &g.opening {
        if !ctx.tag_ok(eff_tag) {
            return;
        }
        let (name, name_key) = base_name(node);
        let name_id = name_key.clone().unwrap_or_else(|| name.clone());
        let kind = match o.kind {
            geom::build::OpeningKind::Door => ScheduleKind::Door,
            geom::build::OpeningKind::Window => ScheduleKind::Window,
        };
        let u = ctx.unit;
        ctx.push(Item {
            kind,
            name,
            name_key,
            name_id,
            spec: format!("{}×{} {}", u.format_mm(o.w), u.format_mm(o.h), u.code()),
            dims_mm: vec![o.w, o.h],
            dims_q: vec![quant(o.w), quant(o.h)],
            length_mm: None,
            area_mm2: Some((o.w * o.h).max(0.0)),
            volume_mm3: None,
            top_id,
            storey_id: storey,
        });
        return;
    }
    if has_special(ctx.doc, &g.children) {
        for c in &g.children {
            visit(ctx, c, top_id, storey, eff_tag, mesh_of);
        }
    } else if has_solid(&g.children) && ctx.tag_ok(eff_tag) {
        let (name, name_key) = base_name(node);
        let name_id = name_key.clone().unwrap_or_else(|| name.clone());
        let m = mesh_of(&g.id);
        let (dims_mm, dims_q, spec, vol) = mesh_fields(m, ctx.unit);
        ctx.push(Item {
            kind: ScheduleKind::Object,
            name,
            name_key,
            name_id,
            spec,
            dims_mm,
            dims_q,
            length_mm: None,
            area_mm2: None,
            volume_mm3: vol,
            top_id,
            storey_id: storey,
        });
    }
}

fn visit_assembly<'a>(
    ctx: &mut Ctx<'a>,
    a: &'a crate::AssemblyNode,
    top_id: &'a str,
    storey: Option<&'a str>,
    mesh_of: &mut dyn FnMut(&str) -> Option<MeshMeasure>,
) {
    for inst in &a.instances {
        let (key, name) = match inst.part_id.as_deref() {
            Some(pid) => {
                let n = ctx.doc.part(pid).map(|p| p.name.clone()).or_else(|| inst.name.clone());
                (pid.to_owned(), n.unwrap_or_else(|| format!("{} #{}", a.name, inst.proto_id + 1)))
            }
            None => {
                let proto = a.protos.iter().find(|p| p.proto_id == inst.proto_id).and_then(|p| p.name.as_deref());
                let n = inst.name.as_deref().or(proto).map(str::to_owned);
                (
                    format!("asm:{}:{}", a.id, inst.proto_id),
                    n.unwrap_or_else(|| format!("{} #{}", a.name, inst.proto_id + 1)),
                )
            }
        };
        let m = mesh_of(&inst.id);
        ctx.push(part_item(name, key, m, ctx.unit, top_id, storey));
    }
}

fn solid_item<'a>(
    doc: &Doc,
    node: &'a SceneNode,
    s: &'a crate::SolidNode,
    unit: LengthUnit,
    top_id: &'a str,
    storey: Option<&'a str>,
    mesh_of: &mut dyn FnMut(&str) -> Option<MeshMeasure>,
) -> Item<'a> {
    let (name, name_key) = base_name(node);
    let name_id = name_key.clone().unwrap_or_else(|| name.clone());
    let unscaled = s.t.s.iter().all(|v| (*v - 1.0).abs() < 1e-6);
    if unscaled && let Some(b) = doc.live_build(&s.id) {
        return build_item(b, name, name_key, name_id, unit, top_id, storey);
    }
    let m = mesh_of(&s.id).or_else(|| box_fallback(&s.geom, s.t.s));
    let (dims_mm, dims_q, spec, vol) = mesh_fields(m, unit);
    Item {
        kind: ScheduleKind::Object,
        name,
        name_key,
        name_id,
        spec,
        dims_mm,
        dims_q,
        length_mm: None,
        area_mm2: None,
        volume_mm3: vol,
        top_id,
        storey_id: storey,
    }
}

fn build_item<'a>(
    b: &Build,
    name: String,
    name_key: Option<String>,
    name_id: String,
    u: LengthUnit,
    top_id: &'a str,
    storey: Option<&'a str>,
) -> Item<'a> {
    match b {
        Build::Wall(w) => Item {
            kind: ScheduleKind::Wall,
            name,
            name_key,
            name_id,
            spec: format!("{}×{} {}", u.format_mm(w.t), u.format_mm(w.h), u.code()),
            dims_mm: vec![w.t, w.h],
            dims_q: vec![quant(w.t), quant(w.h)],
            length_mm: Some(w.total_length()),
            area_mm2: Some(w.face_area()),
            volume_mm3: Some(w.volume()),
            top_id,
            storey_id: storey,
        },
        Build::Slab(sl) => Item {
            kind: ScheduleKind::Slab,
            name,
            name_key,
            name_id,
            spec: format!("t={} {}", u.format_mm(sl.t), u.code()),
            dims_mm: vec![sl.t],
            dims_q: vec![quant(sl.t)],
            length_mm: None,
            area_mm2: Some(sl.area()),
            volume_mm3: Some(sl.volume()),
            top_id,
            storey_id: storey,
        },
        Build::Stairs(st) => Item {
            kind: ScheduleKind::Stairs,
            name,
            name_key,
            name_id,
            spec: format!("{}×{} {} ({})", u.format_mm(st.w), u.format_mm(st.h), u.code(), st.steps),
            dims_mm: vec![st.w, st.h, st.steps as f64],
            dims_q: vec![quant(st.w), quant(st.h), st.steps as i64],
            length_mm: None,
            area_mm2: Some(st.area()),
            volume_mm3: Some(st.volume()),
            top_id,
            storey_id: storey,
        },
        Build::Roof(rf) => Item {
            kind: ScheduleKind::Roof,
            name,
            name_key,
            name_id,
            spec: format!(
                "{}×{}×{} {} ({}°)",
                u.format_mm(rf.w),
                u.format_mm(rf.d),
                u.format_mm(rf.t),
                u.code(),
                fmt_dec(rf.angle, 1)
            ),
            dims_mm: vec![rf.w, rf.d, rf.t],
            dims_q: vec![quant(rf.w), quant(rf.d), quant(rf.angle), quant(rf.t)],
            length_mm: None,
            area_mm2: Some(rf.area()),
            volume_mm3: Some(rf.volume()),
            top_id,
            storey_id: storey,
        },
    }
}

fn part_item<'a>(
    name: String,
    name_id: String,
    m: Option<MeshMeasure>,
    unit: LengthUnit,
    top_id: &'a str,
    storey: Option<&'a str>,
) -> Item<'a> {
    let (dims_mm, _, spec, vol) = mesh_fields(m, unit);
    Item {
        kind: ScheduleKind::Part,
        name,
        name_key: None,
        name_id,
        spec,
        dims_mm,
        dims_q: Vec::new(),
        length_mm: None,
        area_mm2: None,
        volume_mm3: vol,
        top_id,
        storey_id: storey,
    }
}

fn mesh_fields(m: Option<MeshMeasure>, unit: LengthUnit) -> (Vec<f64>, Vec<i64>, String, Option<f64>) {
    let Some(m) = m else { return (Vec::new(), Vec::new(), String::new(), None) };
    // shortcut: general object size uses world AABB sorted descending, revisit if oriented bounding box is needed for angled objects
    let mut s = m.size_mm;
    s.sort_by(|a, b| b.total_cmp(a));
    let spec = format!("{}×{}×{} {}", unit.format_mm(s[0]), unit.format_mm(s[1]), unit.format_mm(s[2]), unit.code());
    let vol = (m.volume_mm3.is_finite() && m.volume_mm3 > 0.0).then_some(m.volume_mm3);
    (s.to_vec(), vec![quant(s[0]), quant(s[1]), quant(s[2])], spec, vol)
}

fn box_fallback(geom: &Geom, scale: [f64; 3]) -> Option<MeshMeasure> {
    let Geom::Prim { kind: PrimKind::Box, params } = geom else { return None };
    let defs = PrimKind::Box.default_params();
    let get = |k: &str| params.get(k).or_else(|| defs.get(k)).copied().unwrap_or(0.0).abs();
    let s = [get("w") * scale[0].abs(), get("d") * scale[1].abs(), get("h") * scale[2].abs()];
    Some(MeshMeasure { size_mm: s, volume_mm3: s[0] * s[1] * s[2] })
}

fn has_special(doc: &Doc, nodes: &[SceneNode]) -> bool {
    nodes.iter().any(|n| match n {
        SceneNode::Solid(s) => doc.live_build(&s.id).is_some(),
        SceneNode::Instance(_) | SceneNode::Assembly(_) => true,
        SceneNode::Group(g) => g.opening.is_some() || has_special(doc, &g.children),
        SceneNode::Sketch(_) => false,
    })
}

fn has_solid(nodes: &[SceneNode]) -> bool {
    nodes.iter().any(|n| match n {
        SceneNode::Solid(_) => true,
        SceneNode::Group(g) => has_solid(&g.children),
        _ => false,
    })
}

fn base_name(node: &SceneNode) -> (String, Option<String>) {
    let Some(auto) = node.auto() else { return (node.name().to_owned(), None) };
    let suffix = format!(" {}", auto.index);
    let stripped = node.name().strip_suffix(&suffix).unwrap_or(node.name());
    (stripped.to_owned(), Some(auto.key.clone()))
}

fn quant(v: f64) -> i64 {
    if v.is_finite() { (v * 10.0).round() as i64 } else { 0 }
}

fn add_opt(dst: &mut Option<f64>, val: Option<f64>) {
    if let Some(v) = val {
        *dst = Some(dst.unwrap_or(0.0) + v);
    }
}

pub fn format_area(unit: LengthUnit, mm2: f64) -> String {
    let k = unit.mm_per_unit();
    fmt_dec(mm2 / (k * k), area_vol_decimals(unit, false))
}

pub fn format_volume(unit: LengthUnit, mm3: f64) -> String {
    let k = unit.mm_per_unit();
    fmt_dec(mm3 / (k * k * k), area_vol_decimals(unit, true))
}

fn area_vol_decimals(unit: LengthUnit, vol: bool) -> usize {
    match (unit, vol) {
        (LengthUnit::Mm, _) => 0,
        (LengthUnit::Cm, _) => 2,
        (LengthUnit::M, false) => 2,
        (LengthUnit::M, true) => 3,
        _ => 4,
    }
}

fn fmt_dec(v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v:.decimals$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.to_owned() }
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

pub fn schedule_csv(report: &ScheduleReport, labels: &CsvLabels<'_>) -> Vec<u8> {
    let u = report.unit;
    let mut out = String::from("\u{FEFF}");
    let mut header = Vec::new();
    if report.group_by_storey {
        header.push(csv_cell(labels.storey));
    }
    let len_h = format!("{} ({})", labels.length, u.code());
    let area_h = format!("{} ({}²)", labels.area, u.code());
    let vol_h = format!("{} ({}³)", labels.volume, u.code());
    for h in [labels.category, labels.name, labels.spec, labels.count, &len_h, &area_h, &vol_h] {
        header.push(csv_cell(h));
    }
    out.push_str(&header.join(","));
    out.push_str("\r\n");
    for r in &report.rows {
        let mut cols = Vec::new();
        if report.group_by_storey {
            cols.push(csv_cell(r.storey_name.as_deref().unwrap_or(labels.unassigned_storey)));
        }
        let translated = r
            .name_key
            .as_deref()
            .and_then(|k| labels.translate.and_then(|f| f(k)));
        let name = translated.as_deref().unwrap_or(&r.name);
        cols.push(csv_cell((labels.kind)(r.kind)));
        cols.push(csv_cell(name));
        cols.push(csv_cell(&r.spec));
        cols.push(r.count.to_string());
        cols.push(r.length_mm.map_or_else(String::new, |v| u.format_mm(v)));
        cols.push(r.area_mm2.map_or_else(String::new, |v| format_area(u, v)));
        cols.push(r.volume_mm3.map_or_else(String::new, |v| format_volume(u, v)));
        out.push_str(&cols.join(","));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;
