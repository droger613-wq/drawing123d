//! V17 行程內直連幾何核心（實作 kernel_api::GeometryKernel，零 wire 編解碼負擔）與背景執行緒工作佇列。
use crate::{CACHE_LIMIT, HEAVY_FACES, mesh_bool, mesh_volume, prim};
use cadrum::d123::Shape;
use geom::sketch::{arc_from_3, classify_contours, dist2, encode_loops, snap_loops_to_axis};
use geom::stl::{fill_small_holes, mesh_display_data_uv, write_binary_stl_unit};
use geom::{
    BBox, BoolOp, DisplayMesh, ExportItem, FaceRange, Geom, MeshBoolResult, SketchEntity,
    SketchRegion, StepAssembly, StepAssemblyInstance, StepImport, Transform, Vec2, WeldedMesh,
    decode_mesh_b64, export_pairs, geom_key, hash_text, rgb_to_hex,
};
use kernel_api::{GeometryKernel, MeshOutput, MeshToStepResult};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard};
use web_time::Instant;

static PROJ_ID_SEQ: AtomicU64 = AtomicU64::new(1);

/// OCCT 的 STEP 讀寫用到全域參數；背景網格轉換與常駐核心不可同時讀寫。
static STEP_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn step_lock() -> MutexGuard<'static, ()> {
    STEP_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn read_step(data: &[u8]) -> Result<Shape, String> {
    let _guard = step_lock();
    Shape::read_step(data).map_err(|e| format!("無法讀取這個 STEP 檔（格式不正確或已損壞）：{e}"))
}

pub(crate) fn write_step(shape: &Shape) -> Result<Vec<u8>, String> {
    let _guard = step_lock();
    shape.write_step()
}

/// 焊接網格 → 實體（先補小洞）。回傳（形體、補洞後網格、還原的平面數、圓柱數）。
fn solid_from_mesh(mesh: &WeldedMesh, mode: u32) -> Result<(Shape, WeldedMesh, u32, u32), String> {
    let filled = fill_small_holes(mesh).mesh;
    let (shape, planes, cylinders) =
        Shape::mesh_solid(&mesh.positions, &mesh.indices, &filled.indices, mode)?;
    Ok((shape, filled, planes, cylinders))
}

fn next_proj_id() -> String {
    let n = PROJ_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("p_{n}")
}

fn encode_text_data(
    contours: &[Vec<Vec2>],
    dist: f64,
    embed: Option<f64>,
) -> Result<(f64, f64, Vec<f64>), String> {
    if dist.abs() < 1e-6 {
        return Err("拉伸距離不可為 0".into());
    }
    let groups = classify_contours(contours);
    if groups.is_empty() {
        return Err("文字沒有可擠出的封閉輪廓".into());
    }
    let z0 = match embed {
        Some(e) if e.abs() > 0.0 => {
            if dist > 0.0 {
                -e
            } else {
                e
            }
        }
        _ => 0.0,
    };
    let z = z0.min(dist);
    let height = (dist - z0).abs();
    if height < 1e-6 {
        return Err("拉伸高度過小".into());
    }
    let mut data = Vec::new();
    data.push(groups.len() as f64);
    for grp in &groups {
        data.push((1 + grp.holes.len()) as f64);
        for pts in std::iter::once(&grp.outer).chain(grp.holes.iter()) {
            let mut clean: Vec<Vec2> = Vec::new();
            for &p in pts {
                if clean.last().is_none_or(|&last| dist2(last, p) > 1e-4) {
                    clean.push(p);
                }
            }
            if clean.len() > 2 && dist2(clean[0], *clean.last().unwrap()) <= 1e-4 {
                clean.pop();
            }
            data.push(clean.len() as f64);
            for p in clean {
                data.push(p[0]);
                data.push(p[1]);
            }
        }
    }
    Ok((z, height, data))
}

#[derive(Default)]
pub struct OcctManifoldKernel {
    shapes: HashMap<String, (Shape, u64)>,
    tick: u64,
}

/// `.123dx` 匯入完成結果（含預先產生的顯示網格、略過項目與壞面累計）。
pub struct Imported123dx {
    pub parts: Vec<StepImport>,
    pub meshes: Vec<(String, DisplayMesh)>,
    pub skipped: Vec<String>,
    pub bad_faces: u32,
}

mod build;
#[cfg(test)]
mod direct_tests;
#[cfg(test)]
mod face_extrude_tests;
mod export_tasks;
mod kernel;
mod tap_thread;
mod tasks;
mod worker;

use export_tasks::run_export_task;
use kernel::counts_to_ranges;
use tap_thread::*;
pub use tasks::{WorkerDone, WorkerTask};
pub use worker::KernelWorker;
