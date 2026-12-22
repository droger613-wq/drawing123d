//! `collision`：P1 碰撞預覽＋工程干涉檢查（0.33.0）。
//!
//! P1a 動畫碰撞預覽：給一段動畫，逐對實體找首次接觸時間（Parry 距離
//! 剪枝＋非線性掃掠／區間細分，見 `sim` crate）。P1b 工程干涉檢查：
//! 在指定姿態（靜態或動畫某一秒）以 OCCT 布林交集複核體積重疊，
//! 距離容差（mm）與體積容差（mm³）分開；幾何核心失敗、開放網格或
//! 查詢不支援一律回報「無法判定」，不得報為無干涉。
//! 只報告、不改文件。CLI／MCP 走 `Api::collision`，面板 in-memory 呼叫
//! `check_doc`。

mod stops;
pub use stops::{StopHit, StopOutcome, resolve_stops};

use crate::args::CollisionArgs;
use crate::project;
use crate::topology::round6;
use crate::{Api, ApiError, ApiResult, Code};
use doc::Doc;
use geom::anim::eval::Evaluator;
use geom::anim::timing::clip_duration;
use geom::{BoolOp, Geom};
use glam::{DMat4, DVec3};
use kernel_api::GeometryKernel;
use serde::Serialize;
use serde_json::{Value, json};
use sim::MeshShape;
pub use sim::{Control, ShapeMode};
use std::sync::Arc;
use std::collections::{HashMap, HashSet};

/// 碰撞檢查選項。
#[derive(Clone, Debug)]
pub struct CollisionOptions {
    /// 動畫段落 id 或名稱；`None` 只做靜態干涉檢查。
    pub clip: Option<String>,
    /// 干涉複核的姿態時間（秒）；有段落時預設 0，沒段落忽略。
    pub t: Option<f64>,
    /// 接觸容差（mm）：距離 ≤ 此值視為接觸。
    pub tolerance_mm: f64,
    /// 體積容差（mm³）：交集體積 ≤ 此值視為接觸而非干涉。
    pub volume_tolerance_mm3: f64,
    /// 忽略的配對（"idA:idB" 或名稱，順序不限）。
    pub ignore: Vec<String>,
    /// 只找首次接觸就停（P1a 找到最早一筆後不再查其他配對）。
    pub stop_at_contact: bool,
    /// 碰撞形狀策略：mesh（預設）／hull 凸包／convex 凸形組合。
    pub shape_mode: ShapeMode,
    /// 取消與進度（桌面背景工作用；CLI／MCP 不給）。
    pub control: Option<Arc<sim::Control>>,
}

impl Default for CollisionOptions {
    fn default() -> Self {
        Self {
            clip: None,
            t: None,
            tolerance_mm: 0.0,
            volume_tolerance_mm3: 1e-6,
            ignore: Vec::new(),
            stop_at_contact: false,
            shape_mode: ShapeMode::Mesh,
            control: None,
        }
    }
}

impl CollisionOptions {
    fn from_args(a: &CollisionArgs) -> Result<Self, ApiError> {
        let d = Self::default();
        let opts = Self {
            clip: a.clip.clone(),
            t: a.t,
            tolerance_mm: a.tolerance_mm.unwrap_or(d.tolerance_mm),
            volume_tolerance_mm3: a.volume_tolerance_mm3.unwrap_or(d.volume_tolerance_mm3),
            ignore: a.ignore.clone(),
            stop_at_contact: a.stop_at_contact,
            shape_mode: match &a.shape_mode {
                Some(m) => ShapeMode::parse(m).ok_or_else(|| {
                    ApiError::new(
                        Code::Usage,
                        format!("shape_mode must be mesh, hull or convex, got {m}"),
                    )
                    .with_field("shape_mode")
                })?,
                None => d.shape_mode,
            },
            control: None,
        };
        for (field, v) in [
            ("tolerance_mm", opts.tolerance_mm),
            ("volume_tolerance_mm3", opts.volume_tolerance_mm3),
        ] {
            if !v.is_finite() || v < 0.0 {
                return Err(ApiError::new(
                    Code::Usage,
                    format!("{field} must be a finite number >= 0"),
                )
                .with_field(field));
            }
        }
        if let Some(t) = opts.t
            && !t.is_finite()
        {
            return Err(ApiError::new(Code::Usage, "t must be a finite number").with_field("t"));
        }
        Ok(opts)
    }
}

/// 一個參與檢查的實體（網格只算一次，姿態隨時間換）。
struct Solid {
    key: String,
    id: String,
    name: String,
    geom: Geom,
    shape: Option<MeshShape>,
    /// 網格不可靠的原因（開放網格、壞面、mesh 失敗）。
    mesh_problem: Option<String>,
    rest_world: [f64; 16],
}

#[derive(Clone, Debug, Serialize)]
pub struct PairReport {
    pub a: String,
    pub a_name: String,
    pub b: String,
    pub b_name: String,
    /// "separated" | "touching" | "interference" | "undetermined"
    pub status: String,
    pub distance_mm: Option<f64>,
    pub overlap_volume_mm3: Option<f64>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ContactReport {
    pub a: String,
    pub a_name: String,
    pub b: String,
    pub b_name: String,
    pub time: f64,
    /// 接觸時 a 相對段落起點轉過的角度（度，近似）。
    pub angle_deg: f64,
    pub point: [f64; 3],
    /// 起始就體積重疊（深度超過容差）。
    pub initial_overlap: bool,
    /// 起始已貼合（允許的配合面，不算碰撞）。
    pub initial_touch: bool,
    pub depth_mm: Option<f64>,
    pub method: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CollisionReport {
    pub clip: Option<Value>,
    pub duration: Option<f64>,
    pub checked_at_t: f64,
    pub tolerance_mm: f64,
    pub volume_tolerance_mm3: f64,
    pub solids: usize,
    pub pairs: Vec<PairReport>,
    pub contacts: Vec<ContactReport>,
    pub first_contact: Option<ContactReport>,
    pub undetermined: Vec<String>,
    pub shape_mode: String,
    pub cancelled: bool,
    pub summary: Value,
}

impl Api {
    pub fn collision(&mut self, a: &CollisionArgs) -> ApiResult {
        let opts = CollisionOptions::from_args(a)?;
        let loaded = project::load(&self.paths, &a.file)?;
        let report = check_doc(&loaded.session.doc, &mut self.kernel, &opts)?;
        let mut v = serde_json::to_value(&report)
            .map_err(|e| ApiError::new(Code::Io, format!("report encode: {e}")))?;
        v["file"] = json!(loaded.path.display().to_string());
        Ok(v)
    }
}

/// 核心檢查（只讀 doc、借 kernel 量測）。面板與 CLI 共用。
pub fn check_doc<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    opts: &CollisionOptions,
) -> Result<CollisionReport, ApiError> {
    let clip = find_clip(doc, opts)?;
    let duration = clip.map(clip_duration);
    let t_check = opts.t.unwrap_or(0.0);

    let solids = collect_solids(doc, kernel, opts);

    // 姿態函式：有段落時依時間求值，否則靜態。
    let scene = clip.map(|_| doc.anim_scene());
    let evaluator = match (clip, &scene) {
        (Some(c), Some(s)) => Some(Evaluator::new(s, c)),
        _ => None,
    };
    let pose = CollisionPose {
        doc,
        evaluator: evaluator.as_ref(),
        scene: scene.as_ref(),
    };

    let ignored = ignored_pairs(opts);

    let worlds_check = pose.worlds_at(t_check);
    let (pairs, contacts, undetermined, cancelled) = check_all_pairs(
        &pose,
        &ignored,
        &solids,
        &worlds_check,
        duration,
        opts,
        kernel,
    );

    Ok(collision_report(
        clip,
        duration,
        t_check,
        opts,
        solids.len(),
        pairs,
        contacts,
        undetermined,
        cancelled,
    ))
}

fn find_clip<'a>(
    doc: &'a Doc,
    opts: &CollisionOptions,
) -> Result<Option<&'a geom::anim::AnimClip>, ApiError> {
    Ok(match &opts.clip {
        Some(id) => Some(
            doc.anim_clips
                .iter()
                .find(|c| &c.id == id || &c.name == id)
                .ok_or_else(|| {
                    ApiError::new(Code::NotFound, format!("找不到動畫段落：{id}"))
                        .with_hint("先用 query --anim 查目前的段落 id")
                        .with_field("clip")
                })?,
        ),
        None => None,
    })
}

fn collect_solids<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    opts: &CollisionOptions,
) -> Vec<Solid> {
    // 實體清單（可見）＋網格（同幾何共用快取）。
    let flats = doc.flatten(false);
    let mut solids: Vec<Solid> = Vec::new();
    let mut mesh_cache: HashMap<String, Result<(MeshShape, Option<String>), String>> =
        HashMap::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for flat in &flats {
        let base_key = match flat.instance_id {
            Some(inst) => format!("inst:{inst}"),
            None => format!("node:{}", flat.id),
        };
        let n = seen.entry(base_key.clone()).or_insert(0);
        let key = format!("{base_key}#{n}");
        *n += 1;
        let geom_owned = flat.geom.clone().into_owned();
        let cache_key = geom::geom_key(&geom_owned);
        let entry = mesh_cache.entry(cache_key).or_insert_with(|| {
            kernel.mesh(&geom_owned).map(|out| {
                let problem = if out.solids != 1 {
                    Some(format!(
                        "meshes as {} solids (open or disjoint)",
                        out.solids
                    ))
                } else if out.bad_faces > 0 {
                    Some(format!("{} bad faces", out.bad_faces))
                } else {
                    None
                };
                (
                    MeshShape::from_flat(&out.mesh.positions, &out.mesh.indices),
                    problem,
                )
            })
        });
        let (shape, mesh_problem) = match entry {
            Ok((shape, problem)) => (Some(shape.clone()), problem.clone()),
            Err(e) => (None, Some(format!("mesh failed: {e}"))),
        };
        solids.push(Solid {
            key,
            id: flat.id.to_owned(),
            name: flat.name.clone().into_owned(),
            geom: geom_owned,
            shape: shape.map(|sh| sh.with_mode(opts.shape_mode)),
            mesh_problem,
            rest_world: flat.world.to_cols_array(),
        });
    }
    solids
}

/// 姿態求值上下文：有段落時依時間求值，否則靜態。
/// 姿態求值集中在 CollisionPose：干涉複核與首次接觸共用同一套
/// 實體 key 對應規則，避免兩處各自組 key 而漂移不一致。
struct CollisionPose<'a> {
    doc: &'a Doc,
    evaluator: Option<&'a Evaluator<'a>>,
    scene: Option<&'a geom::anim::AnimScene>,
}

impl CollisionPose<'_> {
    fn worlds_at(&self, t: f64) -> HashMap<String, [f64; 16]> {
        let mut out: HashMap<String, [f64; 16]> = HashMap::new();
        let posed = match (self.evaluator, self.scene) {
            (Some(ev), Some(s)) => {
                let poses = ev.eval(t);
                self.doc.flatten_posed(false, s, &poses)
            }
            _ => self.doc.flatten(false),
        };
        let mut seen: HashMap<String, usize> = HashMap::new();
        for flat in &posed {
            let base_key = match flat.instance_id {
                Some(inst) => format!("inst:{inst}"),
                None => format!("node:{}", flat.id),
            };
            let n = seen.entry(base_key.clone()).or_insert(0);
            out.insert(format!("{base_key}#{n}"), flat.world.to_cols_array());
            *n += 1;
        }
        out
    }
}

fn ignored_pairs(opts: &CollisionOptions) -> HashSet<(String, String)> {
    opts
        .ignore
        .iter()
        .filter_map(|s| {
            let (x, y) = s.split_once(':')?;
            Some((x.trim().to_owned(), y.trim().to_owned()))
        })
        .collect()
}

fn is_ignored(ignored: &HashSet<(String, String)>, a: &Solid, b: &Solid) -> bool {
    ignored.contains(&(a.id.clone(), b.id.clone()))
        || ignored.contains(&(b.id.clone(), a.id.clone()))
        || ignored.contains(&(a.name.clone(), b.name.clone()))
        || ignored.contains(&(b.name.clone(), a.name.clone()))
}

/// P1a 單一配對的首次接觸；回傳 true 表示已取消（呼叫端停止配對迴圈）。
fn check_first_contact(
    pose: &CollisionPose<'_>,
    a: &Solid,
    b: &Solid,
    dur: f64,
    opts: &CollisionOptions,
    contacts: &mut Vec<ContactReport>,
    undetermined: &mut Vec<String>,
) -> bool {
    if opts.stop_at_contact && contacts.iter().any(|c| !c.initial_touch) {
        return false;
    }
    match (&a.shape, &b.shape) {
        (Some(sa), Some(sb)) => {
            let pose_at = |t: f64| {
                let w = pose.worlds_at(t);
                (
                    w.get(&a.key).copied().unwrap_or(a.rest_world),
                    w.get(&b.key).copied().unwrap_or(b.rest_world),
                )
            };
            match sim::first_contact_ctl(sa, sb, &pose_at, 0.0, dur, opts.tolerance_mm, opts.control.as_deref()) {
                Ok(Some(c)) => {
                    let w0 = pose.worlds_at(0.0);
                    let wc = pose.worlds_at(c.time);
                    let angle = rotation_angle_deg(
                        w0.get(&a.key).copied().unwrap_or(a.rest_world),
                        wc.get(&a.key).copied().unwrap_or(a.rest_world),
                    );
                    contacts.push(ContactReport {
                        a: a.id.clone(),
                        a_name: a.name.clone(),
                        b: b.id.clone(),
                        b_name: b.name.clone(),
                        time: round6(c.time),
                        angle_deg: round6(angle),
                        point: c.point.map(round6),
                        initial_overlap: c.initial_overlap,
                        initial_touch: c.initial_touch,
                        depth_mm: c.depth_mm.map(round6),
                        method: c.method.to_owned(),
                    });
                }
                Ok(None) => {}
                Err(e) if e == "cancelled" => {
                    undetermined
                        .push("collision check cancelled by user".to_string());
                    return true;
                }
                Err(e) => undetermined.push(format!(
                    "collision preview '{}' / '{}': {e}",
                    a.name, b.name
                )),
            }
        }
        _ => undetermined.push(format!(
            "collision preview '{}' / '{}': mesh unavailable",
            a.name, b.name
        )),
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn check_all_pairs<K: GeometryKernel>(
    pose: &CollisionPose<'_>,
    ignored: &HashSet<(String, String)>,
    solids: &[Solid],
    worlds_check: &HashMap<String, [f64; 16]>,
    duration: Option<f64>,
    opts: &CollisionOptions,
    kernel: &mut K,
) -> (Vec<PairReport>, Vec<ContactReport>, Vec<String>, bool) {
    let mut pairs: Vec<PairReport> = Vec::new();
    let mut contacts: Vec<ContactReport> = Vec::new();
    let mut undetermined: Vec<String> = Vec::new();

    let total_pairs = solids.len() * solids.len().saturating_sub(1) / 2;
    if let Some(ctl) = &opts.control {
        ctl.total
            .store(total_pairs, std::sync::atomic::Ordering::Relaxed);
        ctl.done.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    let mut cancelled = false;
    'pairs: for i in 0..solids.len() {
        for j in (i + 1)..solids.len() {
            if opts.control.as_ref().is_some_and(|c| c.cancelled()) {
                cancelled = true;
                undetermined.push("collision check cancelled by user".to_string());
                break 'pairs;
            }
            if let Some(ctl) = &opts.control {
                ctl.done
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            let (a, b) = (&solids[i], &solids[j]);
            if is_ignored(ignored, a, b) {
                continue;
            }
            let wa = worlds_check.get(&a.key).copied().unwrap_or(a.rest_world);
            let wb = worlds_check.get(&b.key).copied().unwrap_or(b.rest_world);
            pairs.push(check_pair(a, &wa, b, &wb, kernel, opts, &mut undetermined));


            // P1a：動畫首次接觸。
            if let Some(dur) = duration
                && dur > 0.0
                && check_first_contact(
                    pose,
                    a,
                    b,
                    dur,
                    opts,
                    &mut contacts,
                    &mut undetermined,
                )
            {
                cancelled = true;
                break 'pairs;
            }
        }
    }
    (pairs, contacts, undetermined, cancelled)
}

#[allow(clippy::too_many_arguments)]
fn collision_report(
    clip: Option<&geom::anim::AnimClip>,
    duration: Option<f64>,
    t_check: f64,
    opts: &CollisionOptions,
    solids_count: usize,
    pairs: Vec<PairReport>,
    mut contacts: Vec<ContactReport>,
    undetermined: Vec<String>,
    cancelled: bool,
) -> CollisionReport {
    contacts.sort_by(|x, y| x.time.total_cmp(&y.time));
    let first_contact = contacts.iter().find(|c| !c.initial_touch).cloned();
    let interference = pairs.iter().filter(|p| p.status == "interference").count();
    let touching = pairs.iter().filter(|p| p.status == "touching").count();
    let undet_pairs = pairs.iter().filter(|p| p.status == "undetermined").count();
    let summary = json!({
        "pairs_checked": pairs.len(),
        "interference": interference,
        "touching": touching,
        "undetermined_pairs": undet_pairs,
        "contacts": contacts.iter().filter(|c| !c.initial_touch).count(),
        "initial_touch": contacts.iter().filter(|c| c.initial_touch).count(),
        "undetermined": undetermined.len(),
        "cancelled": cancelled,
    });
    CollisionReport {
        clip: clip.map(|c| json!({ "id": c.id, "name": c.name })),
        duration: duration.map(round6),
        checked_at_t: round6(t_check),
        tolerance_mm: opts.tolerance_mm,
        volume_tolerance_mm3: opts.volume_tolerance_mm3,
        solids: solids_count,
        pairs,
        contacts,
        first_contact,
        undetermined,
        shape_mode: opts.shape_mode.name().to_owned(),
        cancelled,
        summary,
    }
}

/// P1b 單一配對：bbox 預篩 → Parry 距離 → OCCT 布林交集複核。
fn check_pair<K: GeometryKernel>(
    a: &Solid,
    wa: &[f64; 16],
    b: &Solid,
    wb: &[f64; 16],
    kernel: &mut K,
    opts: &CollisionOptions,
    undetermined: &mut Vec<String>,
) -> PairReport {
    let base = |status: &str,
                distance_mm: Option<f64>,
                overlap_volume_mm3: Option<f64>,
                reason: Option<String>| PairReport {
        a: a.id.clone(),
        a_name: a.name.clone(),
        b: b.id.clone(),
        b_name: b.name.clone(),
        status: status.to_owned(),
        distance_mm: distance_mm.map(round6),
        overlap_volume_mm3: overlap_volume_mm3.map(round6),
        reason,
    };
    let (Some(sa), Some(sb)) = (&a.shape, &b.shape) else {
        let reason = format!(
            "mesh unavailable: {} / {}",
            a.mesh_problem.as_deref().unwrap_or("?"),
            b.mesh_problem.as_deref().unwrap_or("?")
        );
        undetermined.push(format!(
            "interference '{}' / '{}': {reason}",
            a.name, b.name
        ));
        return base("undetermined", None, None, Some(reason));
    };
    // 世界 bbox 預篩：不重疊就不必布林，距離用 Parry 量。
    let (alo, ahi) = world_bbox(sa, wa);
    let (blo, bhi) = world_bbox(sb, wb);
    let bbox_overlap = (0..3).all(|k| alo[k].max(blo[k]) < ahi[k].min(bhi[k]) - 1e-9);
    let distance = sim::distance_at(sa, wa, sb, wb).ok();
    if !bbox_overlap {
        return match distance {
            Some(d) if d <= opts.tolerance_mm => base("touching", Some(d), Some(0.0), None),
            Some(d) => base("separated", Some(d), Some(0.0), None),
            None => {
                let reason = "distance query unsupported".to_string();
                undetermined.push(format!(
                    "interference '{}' / '{}': {reason}",
                    a.name, b.name
                ));
                base("undetermined", None, None, Some(reason))
            }
        };
    }
    // bbox 重疊：OCCT 布林交集複核（含完全包覆的情形）。
    let groups = vec![vec![(*wa, a.geom.clone())], vec![(*wb, b.geom.clone())]];
    match kernel.mesh_boolean(BoolOp::Common, &groups) {
        Ok(res) if res.volume > opts.volume_tolerance_mm3 => {
            base("interference", distance, Some(res.volume), None)
        }
        Ok(res) => {
            // 交集體積近零：接觸或僅 bbox 重疊。網格不可靠時不能斷言。
            if a.mesh_problem.is_some() || b.mesh_problem.is_some() {
                let reason = format!(
                    "unreliable mesh: {} / {}",
                    a.mesh_problem.as_deref().unwrap_or("ok"),
                    b.mesh_problem.as_deref().unwrap_or("ok")
                );
                undetermined.push(format!(
                    "interference '{}' / '{}': {reason}",
                    a.name, b.name
                ));
                return base("undetermined", distance, Some(res.volume), Some(reason));
            }
            match distance {
                Some(d) if d <= opts.tolerance_mm => {
                    base("touching", Some(d), Some(res.volume), None)
                }
                Some(d) => base("separated", Some(d), Some(res.volume), None),
                None => base("separated", None, Some(res.volume), None),
            }
        }
        Err(e) => {
            let reason = format!("boolean failed: {e}");
            undetermined.push(format!(
                "interference '{}' / '{}': {reason}",
                a.name, b.name
            ));
            base("undetermined", distance, None, Some(reason))
        }
    }
}

fn world_bbox(shape: &MeshShape, m: &[f64; 16]) -> ([f64; 3], [f64; 3]) {
    let mat = DMat4::from_cols_array(m);
    let (lo, hi) = shape.bbox();
    let mut wlo = [f64::INFINITY; 3];
    let mut whi = [f64::NEG_INFINITY; 3];
    for x in [lo[0], hi[0]] {
        for y in [lo[1], hi[1]] {
            for z in [lo[2], hi[2]] {
                let p = mat.transform_point3(DVec3::new(x, y, z)).to_array();
                for k in 0..3 {
                    wlo[k] = wlo[k].min(p[k]);
                    whi[k] = whi[k].max(p[k]);
                }
            }
        }
    }
    (wlo, whi)
}

fn rotation_angle_deg(m0: [f64; 16], m1: [f64; 16]) -> f64 {
    let (_, q0, _) = DMat4::from_cols_array(&m0).to_scale_rotation_translation();
    let (_, q1, _) = DMat4::from_cols_array(&m1).to_scale_rotation_translation();
    q0.angle_between(q1).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Paths;

    fn doc_with(ops: &[Value]) -> (Api, Doc) {
        let mut api = Api::new(Paths::unrestricted());
        let dir = crate::test_dir(&format!(
            "collision-{:?}",
            std::thread::current().id()
        ));
        let file = dir.join("a.d123");
        api.create(&crate::NewArgs {
            file: file.display().to_string(),
            force: true,
        })
        .unwrap();
        api.run(&crate::RunArgs {
            file: file.display().to_string(),
            ops: ops.to_vec(),
            out: None,
            in_place: true,
            dry_run: false,
            force: false,
        })
        .unwrap();
        let loaded = project::load(&api.paths, &file.display().to_string()).unwrap();
        (api, loaded.session.doc)
    }

    #[test]
    fn interference_and_separated() {
        let (mut api, doc) = doc_with(&[
            json!({"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":20},"pos":[0,0,0],"as":"a"}),
            json!({"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":20},"pos":[10,0,0],"as":"b"}),
            json!({"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":20},"pos":[100,0,0],"as":"c"}),
        ]);
        let report = check_doc(&doc, &mut api.kernel, &CollisionOptions::default()).unwrap();
        let ab = report
            .pairs
            .iter()
            .find(|p| p.status == "interference")
            .unwrap();
        assert_eq!(ab.status, "interference", "{ab:?}");
        assert!(ab.overlap_volume_mm3.unwrap() > 1000.0);
        let ac = report
            .pairs
            .iter()
            .find(|p| p.status == "separated")
            .unwrap();
        assert_eq!(ac.status, "separated", "{ac:?}");
    }

    #[test]
    fn stop_applies_per_action() {
        use geom::anim::{AnimClip, TouchStop};
        let (mut api, doc) = doc_with(&[
            json!({"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":20},"pos":[0,0,0],"as":"a"}),
            json!({"op":"add_prim","kind":"box","params":{"w":20,"d":20,"h":20},"pos":[60,0,0],"as":"b"}),
        ]);
        let id = |i: usize| doc.flatten(false)[i].id.to_owned();
        let clip: AnimClip = serde_json::from_value(json!({
            "id": "c", "name": "C",
            "actions": [{
                "id": "m1", "targets": [{"kind": "node", "id": id(0)}],
                "kind": {"type": "move", "delta": [80.0, 0.0, 0.0]}, "duration": 2.0,
                "stop": {}
            }]
        }))
        .unwrap();
        let out = resolve_stops(&doc, &mut api.kernel, &clip, &CollisionOptions::default()).unwrap();
        // 兩盒間隙 40 mm，80 mm / 2 s 的移動在第 1 秒碰到。
        let at = out.clip.actions[0].stop.and_then(|s| s.at).unwrap();
        assert!((at - 1.0).abs() < 0.02, "at={at}");
        assert_eq!(out.hits.len(), 1);

        let mut off = clip.clone();
        off.actions[0].stop = None;
        let out = resolve_stops(&doc, &mut api.kernel, &off, &CollisionOptions::default()).unwrap();
        assert!(out.hits.is_empty());
        assert_eq!(out.clip.actions[0].stop, None::<TouchStop>);
    }
}
