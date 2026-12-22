//! 網格轉實體的背景工作：在獨立執行緒與獨立核心上轉換，不佔用常駐幾何核心的佇列。

use crate::bezier_solid::{bezier_solid, SEW_TOL_RATIO};
use crate::direct::{write_step, OcctManifoldKernel};
use geom::recognize::{plan_rebuild, validate_reconstruction, Accepted, RebuildKind};
use geom::mesh_prep::{non_manifold_edge_count, remove_slivers, PrepStats, ShapeStats};
use geom::stl::{fill_small_holes, mesh_volume, open_edge_count};
use geom::{decode_mesh_b64, hash_text, Geom, WeldedMesh};
use kernel_api::{GeometryKernel, MeshOutput};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

/// 單一網格的轉換結果。`geom` 是可直接取代原網格的 STEP 實體。
#[derive(Debug)]
pub struct Converted {
    pub geom: Geom,
    pub mesh: MeshOutput,
    pub faces: u32,
    pub solids: u32,
    pub planes: u32,
    pub cylinders: u32,
    /// 原生轉換還原出的其他解析曲面數（圓錐／球／圓環；智慧重建成功時為 0）。
    pub curved: u32,
    /// 原網格（補洞後）的體積。
    pub source_volume: f64,
    /// 智慧特徵辨識重建成功時的種類與誤差。
    pub recognized: Option<Recognized>,
    /// 智慧辨識中偵測到特徵、但重建失敗或沒通過守門員的原因；有機路線退回多面體時也放原因。
    pub rejected: Vec<String>,
    /// 實際走的轉換路線。
    pub track: Track,
    /// 有機路線的平滑曲面做不出來，改成減面後的多面體實體。
    pub fallback: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Recognized {
    pub kind: RebuildKind,
    pub gate: Accepted,
}

impl Converted {
    /// 轉換後與原網格的體積相對差（0.01＝1%）。
    pub fn volume_error(&self) -> f64 {
        (self.mesh.mesh.volume - self.source_volume).abs() / self.source_volume.max(1e-9)
    }
}

/// 先做智慧特徵辨識重建，沒通過再用 [`NATIVE_MODE`] 轉換。
pub const SMART_MODE: u32 = 3;
/// 原生核心的還原平面與曲面。
pub const NATIVE_MODE: u32 = 2;

/// 轉換路線。第三種「網格改模」不轉換，只在面板上，所以不在這裡。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Track {
    #[default]
    Mechanical,
    Organic,
}

/// 清理後的網格與統計。`repaired` 表示有呼叫過 mesh_repair（不論成功與否）。
pub struct Prepared {
    pub mesh: WeldedMesh,
    pub stats: PrepStats,
    pub repaired: bool,
}

/// 所有轉換共用的前置清理：移除零面積三角形 → 補小洞 → 仍有開放邊或非流形邊才交給 mesh_repair。
/// mesh_repair 失敗不算錯：保留補洞後的網格繼續走（與舊行為相同）。
pub fn prepare_mesh<K: GeometryKernel>(kernel: &mut K, m: &WeldedMesh) -> Result<Prepared, String> {
    let (cleaned, removed) = remove_slivers(m);
    let filled = fill_small_holes(&cleaned).mesh;
    let open = open_edge_count(&filled.indices) as u32;
    let non_manifold = non_manifold_edge_count(&filled.indices) as u32;
    let stats = PrepStats { removed_slivers: removed, open_edges: open, non_manifold_edges: non_manifold };
    if open == 0 && non_manifold == 0 {
        return Ok(Prepared { mesh: filled, stats, repaired: false });
    }
    let mesh = match kernel.mesh_repair(&filled) {
        Ok(r) => WeldedMesh { positions: r.positions, indices: r.indices },
        Err(_) => filled,
    };
    Ok(Prepared { mesh, stats, repaired: true })
}

/// 依形狀統計建議路線（面板預設用）。任一條成立就判機械，全部不成立才判有機：
/// - 平面面積比 > 0.3：有大平面的一定是機械件（方塊、板件、柱體的端面）。
/// - 銳利邊比例 > 0.1：有明顯稜線。32 個樣本裡有機樣本最高 0.021；機械樣本中唯一需要靠這條判的
///   是加雜訊的圓柱（0.36），它的曲面分塊有 32 塊，光靠分塊數會誤判。
/// - 曲面分塊數 ≤ 8：球、環、圓錐、圓柱這類「面很規則」的曲面只會切出少數分塊。
///   有機樣本是 11 與 67 塊；11 塊離門檻只差 3，是這條規則最脆弱的地方。
/// 門檻是依 `track_table`（ignore 測試）那 32 個樣本挑的，不是從理論推出來的。
pub fn suggest_track(s: &ShapeStats) -> Track {
    if s.planar_area_ratio > 0.3 || s.sharp_edge_ratio > 0.1 || s.curved_blocks <= 8 {
        Track::Mechanical
    } else {
        Track::Organic
    }
}

fn step_geom(text: String, name: &Option<String>) -> Geom {
    let hash = hash_text(&text);
    Geom::Imported { format: "step".into(), data: text, hash, name: name.clone(), part: None }
}

/// 依序嘗試旋轉體、螺旋扣件、擠出輪廓；回傳第一個通過守門員的重建結果。
fn recognize<K: GeometryKernel>(kernel: &mut K, mesh: &WeldedMesh, name: &Option<String>, rejected: &mut Vec<String>) -> Option<Converted> {
    let closed = fill_small_holes(mesh).mesh;
    for kind in RebuildKind::ALL {
        let attempt = catch_unwind(AssertUnwindSafe(|| -> Result<Option<Converted>, String> {
            let Some(plan) = plan_rebuild(&closed, kind) else { return Ok(None) };
            let text = kernel.rebuild_to_step(plan.kind.id(), &plan.data, &plan.matrix)?;
            let geom = step_geom(text, name);
            // 守門員檢查的是讀回的 STEP，也就是實際會存下的實體
            let out = kernel.mesh(&geom)?;
            if out.bad_faces > 0 {
                return Err(format!("重建結果有 {} 個面無法網格化", out.bad_faces));
            }
            let faces = out.mesh.faces.len();
            let gate = validate_reconstruction(&closed, &out.mesh, out.solids, faces)?;
            Ok(Some(Converted {
                geom,
                faces: faces as u32,
                solids: out.solids,
                planes: 0,
                cylinders: 0,
                curved: 0,
                source_volume: mesh_volume(&closed.positions, &closed.indices),
                recognized: Some(Recognized { kind, gate }),
                rejected: Vec::new(),
                track: Track::Mechanical,
                fallback: false,
                mesh: out,
            }))
        }));
        match attempt {
            Ok(Ok(Some(c))) => return Some(c),
            Ok(Ok(None)) => {}
            Ok(Err(e)) => rejected.push(format!("{}：{e}", kind.label())),
            Err(_) => rejected.push(format!("{}：辨識程序發生內部錯誤", kind.label())),
        }
    }
    None
}

/// 轉換選項。`mode` 只給機械路線用，`target_faces` 只給有機路線用。
#[derive(Clone, Copy, Debug)]
pub struct ConvertOptions {
    pub mode: u32,
    pub track: Track,
    pub target_faces: u32,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self { mode: SMART_MODE, track: Track::Mechanical, target_faces: 1500 }
    }
}

/// 有機路線減面目標的上下限：太少會失去形狀，太多則 STEP 過大、開檔太慢。
const ORGANIC_FACES: (u32, u32) = (200, 20_000);
/// 有機路線容許的體積相對差。
const ORGANIC_VOLUME_TOLERANCE: f64 = 0.05;
/// 退回多面體時用的模式：只合併共面。
const FALLBACK_MODE: u32 = 1;

/// 有機路線建出的實體（已讀回過一次）。
struct Built {
    geom: Geom,
    mesh: MeshOutput,
    faces: u32,
}

/// 減面網格 → PN 曲面 → Bézier 實體，讀回後檢查；任一步不合格就回傳原因。
fn try_bezier<K: GeometryKernel>(kernel: &mut K, d: &meshfit::Decimated, name: &Option<String>, source_volume: f64) -> Result<Built, String> {
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in d.positions.chunks_exact(3) {
        for c in 0..3 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let diagonal = (0..3).map(|c| (hi[c] - lo[c]).powi(2)).sum::<f64>().sqrt();
    let patches = meshfit::pn_patches(&d.positions, &d.normals, &d.indices);
    let shape = bezier_solid(&patches, diagonal * SEW_TOL_RATIO)?;
    let faces = shape.face_count();
    let text = String::from_utf8(write_step(&shape)?).map_err(|_| "STEP 文字編碼無效".to_owned())?;
    let geom = step_geom(text, name);
    let mesh = kernel.mesh(&geom)?;
    if mesh.bad_faces > 0 {
        return Err(format!("平滑曲面有 {} 個面無法網格化", mesh.bad_faces));
    }
    if mesh.solids != 1 {
        return Err(format!("平滑曲面讀回後有 {} 個實體", mesh.solids));
    }
    let error = (mesh.mesh.volume - source_volume).abs() / source_volume.max(1e-9);
    if error > ORGANIC_VOLUME_TOLERANCE {
        return Err(format!("平滑曲面的體積和原網格差 {:.1}%", error * 100.0));
    }
    Ok(Built { geom, mesh, faces })
}

/// 平滑曲面做不出來時的退路：減面後的網格建成多面體實體。
fn polyhedral_fallback<K: GeometryKernel>(kernel: &mut K, d: &meshfit::Decimated, name: &Option<String>) -> Result<Built, String> {
    let mesh = WeldedMesh { positions: d.positions.iter().map(|&x| x as f32).collect(), indices: d.indices.clone() };
    let r = kernel.mesh_to_step(&mesh, FALLBACK_MODE)?;
    if r.faces == 0 {
        return Err("轉換結果沒有任何面".into());
    }
    let geom = step_geom(r.step_text, name);
    let mesh = kernel.mesh(&geom)?;
    Ok(Built { geom, mesh, faces: r.faces })
}

/// 有機路線：減面 → 平滑曲面實體，失敗退回多面體實體。`mesh` 是清理過的網格。
fn convert_organic<K: GeometryKernel>(kernel: &mut K, mesh: &WeldedMesh, name: &Option<String>, target_faces: u32) -> Result<Converted, String> {
    let source_volume = mesh_volume(&mesh.positions, &mesh.indices);
    let target = target_faces.clamp(ORGANIC_FACES.0, ORGANIC_FACES.1);
    let decimated = meshfit::decimate(&mesh.positions, &mesh.indices, target as usize);
    let mut rejected = Vec::new();
    let attempt = catch_unwind(AssertUnwindSafe(|| try_bezier(kernel, &decimated, name, source_volume)));
    let smooth = match attempt {
        Ok(Ok(built)) => Some(built),
        Ok(Err(e)) => {
            rejected.push(e);
            None
        }
        Err(_) => {
            rejected.push("建立平滑實體時發生內部錯誤".to_owned());
            None
        }
    };
    let fallback = smooth.is_none();
    let built = match smooth {
        Some(built) => built,
        None => polyhedral_fallback(kernel, &decimated, name)?,
    };
    Ok(Converted {
        geom: built.geom,
        faces: built.faces,
        solids: built.mesh.solids,
        planes: 0,
        cylinders: 0,
        curved: 0,
        source_volume,
        recognized: None,
        rejected,
        track: Track::Organic,
        fallback,
        mesh: built.mesh,
    })
}

/// mode：0＝保留三角面、1＝合併共面、2＝再還原圓柱（圓角、孔）、3＝智慧辨識重建（[`SMART_MODE`]）。
pub fn convert_mesh<K: GeometryKernel>(kernel: &mut K, source: &Geom, mode: u32) -> Result<Converted, String> {
    convert_mesh_with(kernel, source, &ConvertOptions { mode, ..Default::default() })
}

/// 依 `opts.track` 走機械或有機路線。
pub fn convert_mesh_with<K: GeometryKernel>(kernel: &mut K, source: &Geom, opts: &ConvertOptions) -> Result<Converted, String> {
    let Geom::Mesh { data, name, .. } = source else {
        return Err("僅支援網格物件".into());
    };
    let welded = prepare_mesh(kernel, &decode_mesh_b64(data)?)?.mesh;
    if opts.track == Track::Organic {
        return convert_organic(kernel, &welded, name, opts.target_faces);
    }
    let mode = opts.mode;
    let mut rejected = Vec::new();
    let native_mode = if mode == SMART_MODE {
        if let Some(c) = recognize(kernel, &welded, name, &mut rejected) {
            return Ok(c);
        }
        NATIVE_MODE
    } else {
        mode
    };
    let (r, curved) = match kernel.mesh_to_step_hinted(&welded, native_mode) {
        Ok(ok) => ok,
        Err(_) => (kernel.mesh_to_step(&welded, native_mode)?, 0),
    };
    if r.faces == 0 {
        return Err("轉換結果沒有任何面".into());
    }
    let geom = step_geom(r.step_text, name);
    // 讀回一次：確認存下的 STEP 能開啟，同時取得顯示網格
    let mesh = kernel.mesh(&geom)?;
    Ok(Converted {
        geom,
        mesh,
        faces: r.faces,
        solids: r.solids,
        planes: r.planes,
        cylinders: r.cylinders,
        curved,
        source_volume: r.volume,
        recognized: None,
        rejected,
        track: Track::Mechanical,
        fallback: false,
    })
}

/// 依序轉換多個網格，每完成一個就送出（索引、結果）。丟棄本物件會讓尚未開始的項目不再執行。
pub struct ConvertJob {
    rx: mpsc::Receiver<(usize, Result<Converted, String>)>,
    cancel: Arc<AtomicBool>,
}

impl ConvertJob {
    pub fn spawn(sources: Vec<Geom>, mode: u32) -> Self {
        Self::spawn_with(sources, ConvertOptions { mode, ..Default::default() })
    }

    pub fn spawn_with(sources: Vec<Geom>, opts: ConvertOptions) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let mut kernel = OcctManifoldKernel::new();
            for (i, source) in sources.iter().enumerate() {
                if stop.load(Ordering::Relaxed) || tx.send((i, convert_mesh_with(&mut kernel, source, &opts))).is_err() {
                    break;
                }
            }
        });
        #[cfg(target_arch = "wasm32")]
        {
            let mut kernel = OcctManifoldKernel::new();
            for (i, source) in sources.iter().enumerate() {
                if stop.load(Ordering::Relaxed) || tx.send((i, convert_mesh_with(&mut kernel, source, &opts))).is_err() {
                    break;
                }
            }
        }
        Self { rx, cancel }
    }

    pub fn try_recv(&self) -> Result<(usize, Result<Converted, String>), mpsc::TryRecvError> {
        self.rx.try_recv()
    }
}

impl Drop for ConvertJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod feature_tests;
#[cfg(test)]
mod inventory_tests;
#[cfg(test)]
mod recognize_tests;
#[cfg(test)]
mod baseline_tests;
#[cfg(test)]
mod prep_tests;
#[cfg(test)]
mod organic_tests;
#[cfg(test)]
mod meshedit_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use geom::stl::weld_mesh;
    use geom::{encode_mesh_b64, PrimKind};

    fn mesh_of(kernel: &mut OcctManifoldKernel, kind: PrimKind, skip_triangles: usize) -> Geom {
        let prim = Geom::Prim { kind, params: kind.default_params() };
        let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let tris = kernel.export_stl(&[(identity, prim)], 0.01).unwrap();
        let mut welded = weld_mesh(&tris, 1e-4);
        welded.indices.drain(..skip_triangles * 3);
        let data = encode_mesh_b64(&welded);
        let hash = hash_text(&data);
        Geom::Mesh { data, hash, name: Some("m".into()), uv: None }
    }

    #[test]
    fn cylinder_mesh_becomes_an_analytic_solid() {
        let mut k = OcctManifoldKernel::new();
        let source = mesh_of(&mut k, PrimKind::Cylinder, 0);
        let c = convert_mesh(&mut k, &source, 2).unwrap();
        assert_eq!((c.faces, c.solids, c.cylinders), (3, 1, 1), "{c:?}");
        let exact = std::f64::consts::PI * 100.0 * 20.0;
        assert!((c.mesh.mesh.volume - exact).abs() / exact < 2e-3);
        assert!(c.volume_error() < 5e-3);
        // 保留三角面：面數遠多於解析結果
        let raw = convert_mesh(&mut k, &source, 0).unwrap();
        assert!(raw.faces > 20 && raw.solids == 1 && raw.cylinders == 0);
    }

    #[test]
    fn holed_box_mesh_is_patched_into_a_solid_in_a_background_job() {
        let mut k = OcctManifoldKernel::new();
        let source = mesh_of(&mut k, PrimKind::Box, 1);
        let job = ConvertJob::spawn(vec![source, Geom::Prim { kind: PrimKind::Box, params: Default::default() }], 2);
        let mut got = Vec::new();
        while got.len() < 2 {
            match job.try_recv() {
                Ok(r) => got.push(r),
                Err(mpsc::TryRecvError::Empty) => std::thread::yield_now(),
                Err(e) => panic!("{e}"),
            }
        }
        let c = got[0].1.as_ref().unwrap();
        assert_eq!((c.faces, c.solids), (6, 1));
        assert!((c.mesh.mesh.volume - 8000.0).abs() < 1e-2);
        assert!(got[1].1.is_err());
    }
}
