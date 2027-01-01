//! `schedule`：數量表計算與 CSV 匯出（共用 `doc::schedule`）。

use crate::args::ScheduleArgs;
use crate::topology::{world_bbox, world_volume};
use crate::{Api, ApiError, ApiResult, Code, project};
use doc::schedule::{CsvLabels, MeshMeasure, ScheduleOpts, build_schedule, schedule_csv};
use doc::{Doc, FlatSolid, SceneNode};
use geom::LengthUnit;
use kernel_api::GeometryKernel;
use serde_json::json;
use std::collections::HashMap;

impl Api {
    pub fn schedule(&mut self, a: &ScheduleArgs) -> ApiResult {
        let out_path = match &a.out {
            Some(out) => Some(self.paths.output(out, &["csv"], a.force)?),
            None => None,
        };
        let unit = match &a.unit {
            Some(s) => Some(LengthUnit::from_code(s).ok_or_else(|| {
                ApiError::new(Code::Usage, format!("不認得的單位「{s}」，可用：mm、cm、m、km、in、ft、mi"))
            })?),
            None => None,
        };
        let loaded = project::load(&self.paths, &a.file)?;
        let doc = &loaded.session.doc;
        let tag = resolve_tag(doc, a.tag.as_deref())?;
        let opts = ScheduleOpts { group_by_storey: a.by_storey, tag, unit };
        let flats = doc.flatten(true);
        let by_id: HashMap<&str, usize> = flats.iter().enumerate().map(|(i, f)| (f.id, i)).collect();
        let mut cache: HashMap<String, Option<MeshMeasure>> = HashMap::new();
        let kernel = &mut self.kernel;
        let mut mesh_of = |id: &str| measure_node(doc, &flats, &by_id, kernel, &mut cache, id);
        let report = build_schedule(doc, &opts, &mut mesh_of);

        let mut data = json!({
            "file": loaded.path.display().to_string(),
            "unit": report.unit.code(),
            "group_by_storey": report.group_by_storey,
            "tag_filter": report.tag_filter,
            "rows": report.rows,
            "totals": {
                "count": report.total_count,
                "wall_area_mm2": report.wall_area_mm2,
                "wall_volume_mm3": report.wall_volume_mm3,
                "slab_area_mm2": report.slab_area_mm2,
                "slab_volume_mm3": report.slab_volume_mm3,
                "volume_mm3": report.total_volume_mm3,
            },
        });
        if let Some(path) = out_path {
            let bytes = schedule_csv(&report, &CsvLabels::zh_tw());
            project::write_atomic(&path, &bytes)?;
            data["out"] = json!(path.display().to_string());
            data["bytes"] = json!(bytes.len());
        }
        Ok(data)
    }
}

fn resolve_tag(doc: &Doc, raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(t) = raw else { return Ok(None) };
    let t = t.trim();
    if t.is_empty() {
        return Ok(Some(String::new()));
    }
    doc.tags
        .iter()
        .find(|tag| tag.id == t || tag.name == t)
        .map(|tag| Some(tag.id.clone()))
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到標記：{t}")).with_hint("先用 info 查 tags"))
}

fn measure_node<K: GeometryKernel>(
    doc: &Doc,
    flats: &[FlatSolid<'_>],
    by_id: &HashMap<&str, usize>,
    kernel: &mut K,
    cache: &mut HashMap<String, Option<MeshMeasure>>,
    id: &str,
) -> Option<MeshMeasure> {
    if let Some(&idx) = by_id.get(id) {
        return measure_flat(&flats[idx], kernel, cache);
    }
    let node = doc.find(id)?;
    let mut ids = Vec::new();
    collect_solid_ids(node, &mut ids);
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut vol = 0.0;
    let mut any = false;
    for sid in ids {
        let Some(&idx) = by_id.get(sid.as_str()) else { continue };
        let f = &flats[idx];
        let Ok(out) = kernel.mesh(&f.geom) else { continue };
        let bb = world_bbox(&out.mesh, &f.world);
        for k in 0..3 {
            min[k] = min[k].min(bb.min[k]);
            max[k] = max[k].max(bb.max[k]);
        }
        vol += world_volume(&out.mesh, &f.world);
        any = true;
    }
    any.then(|| MeshMeasure {
        size_mm: [(max[0] - min[0]).max(0.0), (max[1] - min[1]).max(0.0), (max[2] - min[2]).max(0.0)],
        volume_mm3: vol,
    })
}

fn measure_flat<K: GeometryKernel>(
    f: &FlatSolid<'_>,
    kernel: &mut K,
    cache: &mut HashMap<String, Option<MeshMeasure>>,
) -> Option<MeshMeasure> {
    if let Some(hit) = cache.get(f.id) {
        return *hit;
    }
    let val = kernel.mesh(&f.geom).ok().map(|out| {
        let bb = world_bbox(&out.mesh, &f.world);
        MeshMeasure {
            size_mm: [(bb.max[0] - bb.min[0]).max(0.0), (bb.max[1] - bb.min[1]).max(0.0), (bb.max[2] - bb.min[2]).max(0.0)],
            volume_mm3: world_volume(&out.mesh, &f.world),
        }
    });
    cache.insert(f.id.to_owned(), val);
    val
}

fn collect_solid_ids(n: &SceneNode, out: &mut Vec<String>) {
    match n {
        SceneNode::Solid(s) => out.push(s.id.clone()),
        SceneNode::Group(g) => g.children.iter().for_each(|c| collect_solid_ids(c, out)),
        _ => {}
    }
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;
