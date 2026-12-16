//! V17 行程內直連幾何核心（實作 kernel_api::GeometryKernel，零 wire 編解碼負擔）與背景執行緒工作佇列。
use crate::{CACHE_LIMIT, HEAVY_FACES, mesh_bool, mesh_volume, prim};
use cadrum::d123::Shape;
use geom::sketch::{arc_from_3, classify_contours, dist2, encode_loops};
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

impl OcctManifoldKernel {
    pub fn new() -> Self {
        Self::default()
    }

    /// 將目前視圖投影為 2D SVG／DXF 文字；回傳（內容, 尺寸 mm）。
    pub fn export_view_2d(
        &mut self,
        solids: &[([f64; 16], Geom)],
        sketches: &[geom::view2d::ViewSketch],
        cam: ([f64; 3], [f64; 3], [f64; 3]),
        dxf: bool,
        unit: geom::LengthUnit,
    ) -> Result<(String, [f64; 2]), String> {
        let mut meshes = Vec::with_capacity(solids.len());
        for (world, g) in solids {
            meshes.push((self.mesh(g)?.mesh, *world));
        }
        let view_solids: Vec<geom::view2d::ViewSolid> = meshes
            .iter()
            .map(|(mesh, world)| geom::view2d::ViewSolid {
                mesh,
                world: *world,
            })
            .collect();
        let p = geom::view2d::project_view_2d(
            &view_solids,
            sketches,
            cam.0,
            cam.1,
            cam.2,
            geom::view2d::ProjectOpts::default(),
        );
        if p.is_empty() {
            return Err("目前視角沒有可投影的線段".into());
        }
        let text = if dxf {
            geom::view2d::format_view_dxf(&p, unit)
        } else {
            geom::view2d::format_view_svg(&p, 2.0, unit)
        };
        Ok((text, p.size))
    }

    fn cache_shape(&mut self, key: String, s: Shape) {
        if self.shapes.len() >= CACHE_LIMIT
            && let Some(oldest) = self
                .shapes
                .iter()
                .min_by_key(|(_, (_, u))| *u)
                .map(|(k, _)| k.clone())
        {
            self.shapes.remove(&oldest);
        }
        self.tick += 1;
        self.shapes.insert(key, (s, self.tick));
    }

    fn load_assembly_protos(
        &mut self,
        data: &[u8],
        hash: &str,
    ) -> Result<(Vec<Shape>, Vec<StepAssemblyInstance>), String> {
        let guard = step_lock();
        let (protos, raw_instances) = Shape::read_step_assembly(data)
            .map_err(|e| format!("無法讀取這個 STEP 檔（格式不正確或已損壞）：{e}"))?;
        drop(guard);
        for (i, p) in protos.iter().enumerate() {
            self.cache_shape(format!("step({hash}#p{i})"), p.clone());
        }
        let instances = raw_instances
            .into_iter()
            .map(|it| StepAssemblyInstance {
                proto_id: it.proto_id,
                matrix: it.matrix,
                color: it.color.map(rgb_to_hex),
                // 名稱／階層讀取鏈不擴充（規劃 2.4 備案）：預留欄位先填 None
                name: None,
                parent: None,
            })
            .collect();
        Ok((protos, instances))
    }

    fn build_geom(&mut self, geom: &Geom) -> Result<Shape, String> {
        self.build_geom_degrade(geom, false)
    }

    /// `degrade`：內螺紋牙溝刀具（Thread profile=2/3）退回底孔圓柱；
    /// 差集切削失敗時自動重試（比照 engine lib.rs 的 wire 路徑）。
    fn build_geom_degrade(&mut self, geom: &Geom, degrade: bool) -> Result<Shape, String> {
        let key = if degrade {
            format!("{}#tap", geom_key(geom))
        } else {
            geom_key(geom)
        };
        if let Some((s, used)) = self.shapes.get_mut(&key) {
            self.tick += 1;
            *used = self.tick;
            return Ok(s.clone());
        }
        let s = match geom {
            Geom::Prim { kind, params } => {
                if degrade
                    && *kind == geom::PrimKind::Thread
                    && matches!(params.get("profile"), Some(&2.0) | Some(&3.0))
                {
                    let d = params.get("d").copied().unwrap_or(0.0);
                    let clr = params.get("clearance").copied().unwrap_or(0.0);
                    let h = params.get("h").copied().unwrap_or(0.0);
                    prim(2, &[d / 2.0 - clr, h])?
                } else {
                    let defaults = kind.default_params();
                    let vals: Vec<f64> = kind
                        .param_names()
                        .iter()
                        .map(|name| {
                            params
                                .get(*name)
                                .or_else(|| defaults.get(*name))
                                .copied()
                                .unwrap_or(0.0)
                        })
                        .collect();
                    prim(kind.id(), &vals)?
                }
            }
            Geom::Bool { op, groups } => match self.build_bool_geom(*op, groups, degrade) {
                Ok(s) => s,
                Err(e)
                    if *op == BoolOp::Cut
                        && !degrade
                        && groups
                            .iter()
                            .flatten()
                            .any(|o| geom_has_internal_thread(&o.geom)) =>
                {
                    let _ = e;
                    self.build_bool_geom(*op, groups, true)?
                }
                Err(e) => return Err(e),
            },
            Geom::Imported {
                data, hash, part, ..
            } => {
                if let Some(pid) = part {
                    let (protos, _) = self.load_assembly_protos(data.as_bytes(), hash)?;
                    protos
                        .get(*pid as usize)
                        .cloned()
                        .ok_or_else(|| "裝配體零件編號超出範圍".to_owned())?
                } else {
                    read_step(data.as_bytes())?
                }
            }
            Geom::Mesh { data, .. } => {
                let m = decode_mesh_b64(data)?;
                solid_from_mesh(&m, 2)?.0
            }
            Geom::FaceExtrude {
                base,
                face,
                dist,
                draft,
                ..
            } => self
                .build_geom_degrade(base, degrade)?
                .face_extrude(*face, *dist, *draft)?,
            Geom::Fillet { base, edges, r, .. } => self
                .build_geom_degrade(base, degrade)?
                .blend(edges, *r, false)?,
            Geom::Chamfer { base, edges, d, .. } => self
                .build_geom_degrade(base, degrade)?
                .blend(edges, *d, true)?,
            Geom::Shell {
                base,
                faces,
                t,
                dir,
                ..
            } => {
                let dir_code = match dir.as_deref() {
                    Some("out") => 1,
                    Some("both") => 2,
                    _ => 0,
                };
                self.build_geom_degrade(base, degrade)?
                    .shell(faces, *t, dir_code)?
            }
            Geom::EdgeTweak {
                base,
                edges,
                points,
                delta,
                ..
            } => {
                let pts: Vec<f64> = points.iter().flat_map(|p| p.iter().copied()).collect();
                self.build_geom_degrade(base, degrade)?
                    .edge_tweak(edges, &pts, *delta)?
            }
            Geom::Extrude {
                profile,
                dist,
                draft,
            } => {
                let loops = encode_loops(&profile.entities);
                Shape::extrude(&loops, profile.point, *dist, *draft)?
            }
            Geom::Revolve {
                profile,
                axis,
                angle,
            } => {
                let dlen =
                    (axis.d[0] * axis.d[0] + axis.d[1] * axis.d[1] + axis.d[2] * axis.d[2]).sqrt();
                if dlen < 1e-9 {
                    return Err("旋轉軸方向向量不可為零".into());
                }
                let loops = encode_loops(&profile.entities);
                let ax6 = [
                    axis.p[0],
                    axis.p[1],
                    axis.p[2],
                    axis.d[0] / dlen,
                    axis.d[1] / dlen,
                    axis.d[2] / dlen,
                ];
                Shape::revolve(&loops, profile.point, &ax6, *angle)?
            }
            Geom::TextExtrude {
                contours,
                dist,
                embed,
                ..
            } => {
                let (z, height, data) = encode_text_data(contours, *dist, *embed)?;
                Shape::text(&data, z, height)?
            }
            // 開放曲面不是實體，直接回報；封口曲面寫成 STEP 後走既有的讀取流程（同一把 STEP_LOCK）
            Geom::Nurbs { capped: false, .. } => {
                return Err("開放曲面不是實體，無法做布林、特徵或匯出 STEP".into());
            }
            Geom::Nurbs { surface, .. } => {
                read_step(geom::nurbs_step::solid_step(surface)?.as_bytes())?
            }
        };
        self.cache_shape(key, s.clone());
        Ok(s)
    }

    fn build_bool_geom(
        &mut self,
        op: BoolOp,
        groups: &[Vec<geom::Operand>],
        degrade: bool,
    ) -> Result<Shape, String> {
        // 每組運算元先逐支聯集、再依 op 與前組布林（c7b4032 前的
        // 行為）。多刀具 compound 一次切不作常規路徑：compound 刀具
        // 彼此重疊／共面（牙型＋底孔同軸、共平面一般布林）時 OCCT
        // 結果拓撲與先聯集不同（退化邊、面數改變、共平面結果為
        // 空），而且不報錯、無法靠失敗退回涵蓋；面索引又被
        // FaceExtrude 等特徵引用，拓撲必須穩定。
        // 例外：含內螺紋牙溝刀具的差集若逐支聯集路徑失敗，在呼叫
        // 端退回底孔圓柱（牙溝全失）之前，先以 compound 刀具重試
        // 一次，拓撲略異也勝過整段螺紋消失。牙型超過 40 圈時改
        // 分段逐支單刀切：牙刀切成每段 32 圈（段界在整數螺距、
        // 牙溝相位連續），逐段差集，不聯集同軸刀具、不用
        // compound 刀具，也不靠單支長牙刀的掃掠／聯集／裁切
        // 一次成功（100 圈時多切量曾為 0：prim() 的 60 圈有效
        // 上限把牙刀靜默退成底孔圓柱，compound 與聯集都救不
        // 回來）。段與段恰好相接、不重疊：重疊半圈會讓下一段
        // 的螺旋面與已切出的孔壁完全重合，OCCT 共面布林會回
        // 傳損壞的實體（100 圈實測多切 189332mm³，遠超過刀具
        // 與宿主重疊體積上限 π·3²·100≈2827，段位置再錯也切
        // 不出這個量）。同理同軸底孔補切圓柱只切牙刀末端之後
        // 的部分（見 shifted_tap）：全長切會讓圓柱面與牙刀芯
        // 部孔壁全長重合，且貫穿刀具長達 10000mm。結果再以
        // 體積合理性驗證（移除量不可超過刀具與宿主外框交集
        // 體積和），不合理就換 compound／聯集退路，全失敗才
        // 由呼叫端退回底孔。40 圈以下維持逐支聯集的既有拓
        // 撲。一般布林完全不走 compound／分段。
        let thread_cutter = op == BoolOp::Cut
            && !degrade
            && groups
                .iter()
                .skip(1)
                .flatten()
                .any(|o| geom_has_internal_thread(&o.geom));
        let thread_turns = groups
            .iter()
            .skip(1)
            .flatten()
            .map(|o| geom_internal_thread_turns(&o.geom))
            .fold(0.0, f64::max);
        let long_thread = thread_cutter && thread_turns > 40.0;
        let mut built: Vec<Vec<Shape>> = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            // 本組可分段的長牙刀（矩陣、小徑半徑、牙長），供同軸
            // 底孔補切圓柱比對平移用
            let threads: Vec<([f64; 16], f64, f64)> = if long_thread && gi > 0 {
                g.iter()
                    .filter_map(|o| long_thread_info(&o.geom).map(|(r, h)| (o.m, r, h)))
                    .collect()
            } else {
                Vec::new()
            };
            let mut parts = Vec::new();
            for operand in g {
                // 長牙型刀具展開成分段刀具（僅差集的刀具組、頂層
                // Thread prim；巢狀子樹維持原樣靠 prim 上限放寬）
                let segments = if long_thread && gi > 0 {
                    thread_cutter_segments(&operand.geom, &operand.m)
                } else {
                    None
                };
                match segments {
                    Some(segs) => {
                        for (geom, m) in &segs {
                            parts.push(self.build_geom_degrade(geom, degrade)?.transform(m)?);
                        }
                    }
                    None => match shifted_tap(&operand.geom, &operand.m, &threads) {
                        // 底孔補切全在牙長內：牙刀芯部已涵蓋，略過
                        Some(None) => {}
                        Some(Some((geom, m))) => {
                            parts.push(self.build_geom_degrade(&geom, degrade)?.transform(&m)?);
                        }
                        None => {
                            parts.push(
                                self.build_geom_degrade(&operand.geom, degrade)?
                                    .transform(&operand.m)?,
                            );
                        }
                    },
                }
            }
            if parts.is_empty() {
                return Err("沒有運算元".into());
            }
            built.push(parts);
        }
        let fuse_all = |parts: &[Shape]| -> Result<Shape, String> {
            let mut it = parts.iter();
            let mut acc = it.next().ok_or("沒有運算元")?.clone();
            for part in it {
                acc = acc.boolean(0, part)?;
            }
            Ok(acc)
        };
        // mode：0 逐支聯集後布林、1 compound 刀具一次布林、
        // 2 逐支單刀依序布林（長牙分段用）
        let run = |mode: u8| -> Result<Shape, String> {
            let mut groups_it = built.iter();
            let mut acc = fuse_all(groups_it.next().ok_or("沒有運算元")?)?;
            for parts in groups_it {
                if mode == 2 {
                    for part in parts {
                        acc = acc.boolean(u32::from(op.id()), part)?;
                    }
                } else {
                    let tool = if mode == 1 && parts.len() > 1 {
                        Shape::compound(parts)
                    } else {
                        fuse_all(parts)?
                    };
                    acc = acc.boolean(u32::from(op.id()), &tool)?;
                }
            }
            Ok(acc)
        };
        let attempts: &[u8] = if long_thread {
            &[2, 1, 0]
        } else if thread_cutter && thread_turns > 48.0 {
            &[1, 0]
        } else if thread_cutter {
            &[0, 1]
        } else {
            &[0]
        };
        // 長牙結果體積驗證：移除量不可超過各刀具與宿主外框交集
        // 的體積和。OCCT 共面布林損壞時不報錯、體積卻差好幾個
        // 量級（見上），靠這個擋下並換退路。算不出界限（外框／
        // 交集失敗）就不驗證，維持原行為。
        let (host_vol, removal_bound) = if long_thread {
            let host = fuse_all(&built[0]).ok();
            let host_vol = host.as_ref().and_then(|s| s.volume().ok());
            let bound = host.as_ref().and_then(|s| {
                let b = s.bbox(false)?;
                let (dx, dy, dz) = (b[3] - b[0], b[4] - b[1], b[5] - b[2]);
                if dx <= 0.0 || dy <= 0.0 || dz <= 0.0 {
                    return None;
                }
                let mut m = [0.0; 16];
                m[0] = 1.0;
                m[5] = 1.0;
                m[10] = 1.0;
                m[15] = 1.0;
                m[12] = (b[0] + b[3]) / 2.0;
                m[13] = (b[1] + b[4]) / 2.0;
                m[14] = b[2];
                let bbox_shape = prim(0, &[dx, dy, dz]).ok()?.transform(&m).ok()?;
                let mut sum = 0.0;
                for part in built.iter().skip(1).flatten() {
                    sum += part.boolean(2, &bbox_shape).ok()?.volume().ok()?.abs();
                }
                Some(sum)
            });
            (host_vol, bound)
        } else {
            (None, None)
        };
        let plausible = |shape: &Shape| -> bool {
            let (Some(hv), Some(bound)) = (host_vol, removal_bound) else {
                return true;
            };
            let Ok(v) = shape.volume() else { return false };
            let tol = 5.0 + 0.05 * bound;
            v >= -tol && v <= hv + tol && hv - v <= bound + tol
        };
        let mut last_err = String::new();
        for &mode in attempts {
            match run(mode) {
                Ok(shape) if !long_thread || plausible(&shape) => return Ok(shape),
                Ok(_) => last_err = "長牙型差集結果體積不合理（共面布林損壞）".into(),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    /// 讀取舊版 123D Design（`.123dx`）：轉換為 STEP、解析裝配與預先網格化（累計無法網格化的面數）。
    pub fn import_123dx(&mut self, bytes: &[u8], base_name: &str) -> Result<Imported123dx, String> {
        let raw_parts = geom::dx123::read_123dx(bytes, base_name)?;
        let mut parts = Vec::with_capacity(raw_parts.len());
        let mut meshes = Vec::new();
        let mut skipped = Vec::new();
        let mut bad_faces = 0u32;

        for p in raw_parts {
            skipped.extend(p.skipped);
            let hash = hash_text(&p.step);
            let asm = match self.step_assembly(p.step.as_bytes(), &hash) {
                Ok(a) => a,
                Err(e) => {
                    skipped.push(format!("{}：{e}", p.name));
                    continue;
                }
            };
            if asm.instances.len() > 1 {
                let mut seen_protos = HashSet::new();
                let mut ok_any = false;
                for inst in &asm.instances {
                    if !seen_protos.insert(inst.proto_id) {
                        continue;
                    }
                    let g = Geom::Imported {
                        format: "step".into(),
                        data: p.step.clone(),
                        hash: hash.clone(),
                        name: Some(p.name.clone()),
                        part: Some(inst.proto_id),
                    };
                    match self.mesh(&g) {
                        Ok(out) => {
                            bad_faces = bad_faces.saturating_add(out.bad_faces);
                            meshes.push((geom_key(&g), out.mesh));
                            ok_any = true;
                        }
                        Err(e) => skipped.push(format!("{}_{}：{e}", p.name, inst.proto_id + 1)),
                    }
                }
                if !ok_any {
                    continue;
                }
            } else {
                let g = Geom::Imported {
                    format: "step".into(),
                    data: p.step.clone(),
                    hash: hash.clone(),
                    name: Some(p.name.clone()),
                    part: None,
                };
                match self.mesh(&g) {
                    Ok(out) => {
                        bad_faces = bad_faces.saturating_add(out.bad_faces);
                        meshes.push((geom_key(&g), out.mesh));
                    }
                    Err(e) => {
                        skipped.push(format!("{}：{e}", p.name));
                        continue;
                    }
                }
            }
            parts.push(StepImport {
                name: p.name,
                data: p.step,
                hash,
                color: p.color,
                asm,
            });
        }

        if parts.is_empty() {
            return Err(if skipped.is_empty() {
                "檔案中沒有可匯入的實體".into()
            } else {
                skipped.join("；")
            });
        }
        Ok(Imported123dx {
            parts,
            meshes,
            skipped,
            bad_faces,
        })
    }
}

/// `.123dx` 匯入完成結果（含預先產生的顯示網格、略過項目與壞面累計）。
pub struct Imported123dx {
    pub parts: Vec<StepImport>,
    pub meshes: Vec<(String, DisplayMesh)>,
    pub skipped: Vec<String>,
    pub bad_faces: u32,
}

/// 子樹裡有沒有內螺紋牙溝刀具（Thread prim profile=2）。
fn geom_has_internal_thread(g: &Geom) -> bool {
    match g {
        Geom::Prim { kind, params } => {
            *kind == geom::PrimKind::Thread
                && matches!(params.get("profile"), Some(&2.0) | Some(&3.0))
        }
        Geom::Bool { groups, .. } => groups
            .iter()
            .flatten()
            .any(|o| geom_has_internal_thread(&o.geom)),
        Geom::FaceExtrude { base, .. }
        | Geom::Fillet { base, .. }
        | Geom::Chamfer { base, .. }
        | Geom::EdgeTweak { base, .. }
        | Geom::Shell { base, .. } => geom_has_internal_thread(base),
        _ => false,
    }
}

/// 子樹裡內螺紋牙溝刀具的最大圈數（h / pitch；沒有牙刀回 0）。
fn geom_internal_thread_turns(g: &Geom) -> f64 {
    match g {
        Geom::Prim { kind, params }
            if *kind == geom::PrimKind::Thread
                && matches!(params.get("profile"), Some(&2.0) | Some(&3.0)) =>
        {
            let h = params.get("h").copied().unwrap_or(0.0);
            let pitch = params.get("pitch").copied().unwrap_or(0.0);
            if pitch > 0.0 && h > 0.0 {
                h / pitch
            } else {
                0.0
            }
        }
        Geom::Bool { groups, .. } => groups
            .iter()
            .flatten()
            .map(|o| geom_internal_thread_turns(&o.geom))
            .fold(0.0, f64::max),
        Geom::FaceExtrude { base, .. }
        | Geom::Fillet { base, .. }
        | Geom::Chamfer { base, .. }
        | Geom::EdgeTweak { base, .. }
        | Geom::Shell { base, .. } => geom_internal_thread_turns(base),
        _ => 0.0,
    }
}

/// 可分段的長牙刀資訊：頂層內螺紋 Thread prim 且圈數 > 40 時
/// 回傳（小徑半徑, 牙長），否則 None。
fn long_thread_info(g: &Geom) -> Option<(f64, f64)> {
    let Geom::Prim { kind, params } = g else {
        return None;
    };
    if *kind != geom::PrimKind::Thread || !matches!(params.get("profile"), Some(&2.0) | Some(&3.0))
    {
        return None;
    }
    let pitch = params.get("pitch").copied().unwrap_or(0.0);
    let h = params.get("h").copied().unwrap_or(0.0);
    let minor_r = params.get("d").copied().unwrap_or(0.0) / 2.0
        - params.get("clearance").copied().unwrap_or(0.0);
    (pitch > 0.0 && h > 40.0 * pitch).then_some((minor_r, h))
}

/// 同軸底孔補切圓柱平移：與某支長牙刀同矩陣、半徑＝小徑半徑
/// 的圓柱，牙長內的部份已被牙刀芯部涵蓋，只保留牙刀末端之後
/// 的部份（起點沿局部 +Z 平移牙長、長度扣牙長），幾何等價但
/// 圓柱面不再與牙刀芯部孔壁全長重合。全在牙長內回 Some(None)
/// 表示整支略過；不是這種圓柱回 None 維持原樣。
fn shifted_tap(
    g: &Geom,
    m: &[f64; 16],
    threads: &[([f64; 16], f64, f64)],
) -> Option<Option<(Geom, [f64; 16])>> {
    let Geom::Prim { kind, params } = g else {
        return None;
    };
    if *kind != geom::PrimKind::Cylinder {
        return None;
    }
    let r = params.get("r").copied()?;
    let h = params.get("h").copied()?;
    let &(_, _, thread_h) = threads.iter().find(|(tm, minor_r, _)| {
        (r - minor_r).abs() < 1e-6 && tm.iter().zip(m.iter()).all(|(a, b)| (a - b).abs() < 1e-9)
    })?;
    if h <= thread_h + 1e-9 {
        return Some(None);
    }
    let mut p = params.clone();
    p.insert("h".into(), h - thread_h);
    let mut sm = *m;
    sm[12] += thread_h * m[8];
    sm[13] += thread_h * m[9];
    sm[14] += thread_h * m[10];
    Some(Some((
        Geom::Prim {
            kind: *kind,
            params: p,
        },
        sm,
    )))
}

/// 長牙型刀具分段：頂層內螺紋 Thread prim 且圈數 > 40 時，切成
/// 每段 32 圈、恰好相接不重疊的段刀具。段界偏移是整數螺距，
/// 螺旋牙溝相位與原刀具完全連續、段端面截形相同；每段的掃
/// 掠／聯集／裁切都在已驗證的短牙範圍內。不重疊是刻意的：
/// 重疊段的螺旋面會與已切出的孔壁重合而損壞 OCCT 布林結果
/// （見 build_bool_geom）。回傳 (段幾何, 段矩陣＝原矩陣∘沿刀
/// 具局部 +Z 平移段偏移)。不符合分段條件回 None。
fn thread_cutter_segments(g: &Geom, m: &[f64; 16]) -> Option<Vec<(Geom, [f64; 16])>> {
    let Geom::Prim { kind, params } = g else {
        return None;
    };
    if *kind != geom::PrimKind::Thread || !matches!(params.get("profile"), Some(&2.0) | Some(&3.0))
    {
        return None;
    }
    let pitch = params.get("pitch").copied().unwrap_or(0.0);
    let h = params.get("h").copied().unwrap_or(0.0);
    if pitch <= 0.0 || h <= 40.0 * pitch {
        return None;
    }
    let seg = 32.0 * pitch;
    let mut out = Vec::new();
    let mut offset = 0.0;
    while offset < h - 1e-9 {
        let len = seg.min(h - offset);
        let mut p = params.clone();
        p.insert("h".into(), len);
        let mut sm = *m;
        sm[12] += offset * m[8];
        sm[13] += offset * m[9];
        sm[14] += offset * m[10];
        out.push((
            Geom::Prim {
                kind: *kind,
                params: p,
            },
            sm,
        ));
        if offset + len >= h - 1e-9 {
            break;
        }
        offset += seg;
    }
    (out.len() > 1).then_some(out)
}

fn counts_to_ranges(counts: &[u32]) -> Vec<FaceRange> {
    let mut start = 0u32;
    counts
        .iter()
        .map(|&count| {
            let r = FaceRange { start, count };
            start += count;
            r
        })
        .collect()
}

impl GeometryKernel for OcctManifoldKernel {
    fn mesh(&mut self, geom: &Geom) -> Result<MeshOutput, String> {
        if let Geom::Mesh { data, uv, .. } = geom {
            let t0 = Instant::now();
            let welded = decode_mesh_b64(data)?;
            // UV（0.29 保留）展開到顯示頂點供貼圖渲染（0.3 階段 C）
            let uv_vals: Option<Vec<f32>> = uv.as_deref().and_then(|b64| {
                let bytes = geom::b64::decode(b64).ok()?;
                Some(
                    bytes
                        .chunks_exact(4)
                        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                        .collect(),
                )
            });
            let dm = mesh_display_data_uv(&welded, 35.0, uv_vals.as_deref());
            return Ok(MeshOutput {
                mesh: dm,
                solids: 1,
                bad_faces: 0,
                repaired_faces: 0,
                read_sec: 0.0,
                mesh_sec: t0.elapsed().as_secs_f64(),
            });
        }

        // 開放曲面沒有實體，OCCT 讀不進來，直接用 NURBS 網格化
        if let Geom::Nurbs {
            surface,
            capped: false,
            ..
        } = geom
        {
            let t0 = Instant::now();
            let mesh = nurbs::tessellate(surface, nurbs::DISPLAY_TOLERANCE)?;
            return Ok(MeshOutput {
                mesh,
                solids: 0,
                bad_faces: 0,
                repaired_faces: 0,
                read_sec: 0.0,
                mesh_sec: t0.elapsed().as_secs_f64(),
            });
        }

        let t_read = Instant::now();
        let shape = self.build_geom(geom)?;
        let read_sec = t_read.elapsed().as_secs_f64();

        let t_mesh = Instant::now();
        let fc = shape.face_count();
        let heavy = fc > HEAVY_FACES;
        let b = shape.bbox(!heavy).ok_or("無法計算外框")?;
        let (mut lo, mut hi) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let diag = (0..3).map(|c| (hi[c] - lo[c]).powi(2)).sum::<f64>().sqrt();
        let (linear, angular, check_planes) = if fc <= HEAVY_FACES {
            ((diag * 0.0015).clamp(0.005, 0.5), 0.25, true)
        } else if fc <= 2000 {
            ((diag * 0.0025).clamp(0.01, 1.0), 0.35, false)
        } else {
            ((diag * 0.004).clamp(0.02, 2.0), 0.5, false)
        };
        let m = shape.mesh(linear, angular, check_planes)?;
        if heavy && !m.positions.is_empty() {
            lo = [f64::INFINITY; 3];
            hi = [f64::NEG_INFINITY; 3];
        }
        let slack = diag * 1e-5;
        for p in m.positions.chunks_exact(3) {
            for c in 0..3 {
                let v = p[c] as f64;
                if v < lo[c] - slack {
                    lo[c] = v;
                }
                if v > hi[c] + slack {
                    hi[c] = v;
                }
            }
        }
        let volume = if heavy {
            mesh_volume(&m.positions, &m.indices)
        } else {
            shape.volume()?
        };
        let mesh_sec = t_mesh.elapsed().as_secs_f64();

        let faces = counts_to_ranges(&m.face_tris);
        let edge_ranges = counts_to_ranges(&m.edge_segs);
        Ok(MeshOutput {
            mesh: DisplayMesh {
                positions: m.positions,
                normals: m.normals,
                uv: Vec::new(),
                indices: m.indices,
                faces,
                edges: m.edge_points,
                edge_ranges,
                volume,
                bbox: BBox { min: lo, max: hi },
            },
            solids: shape.solid_count(),
            bad_faces: m.bad_faces,
            repaired_faces: m.repaired_faces,
            read_sec,
            mesh_sec,
        })
    }

    fn step_assembly(&mut self, data: &[u8], hash: &str) -> Result<StepAssembly, String> {
        let (protos, instances) = self.load_assembly_protos(data, hash)?;
        Ok(StepAssembly {
            proto_count: protos.len() as u32,
            instances,
        })
    }

    fn mesh_boolean(
        &mut self,
        op: BoolOp,
        groups: &[Vec<([f64; 16], Geom)>],
    ) -> Result<MeshBoolResult, String> {
        let mut m_groups = Vec::with_capacity(groups.len());
        for g in groups {
            let mut m_grp = Vec::with_capacity(g.len());
            for (matrix, geom) in g {
                let man = if let Geom::Mesh { data, .. } = geom {
                    let wm = decode_mesh_b64(data)?;
                    mesh_bool::manifold_from_mesh(&wm.positions, &wm.indices, matrix)?
                } else {
                    let shape = self.build_geom(geom)?;
                    let heavy = shape.face_count() > HEAVY_FACES;
                    let b = shape.bbox(!heavy).ok_or("無法計算外框")?;
                    let diag = (0..3)
                        .map(|c| (b[c + 3] - b[c]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    let linear = (diag * 0.0015).clamp(0.005, 0.2);
                    let dm = shape.mesh(linear, 0.2, false)?;
                    mesh_bool::manifold_from_mesh(&dm.positions, &dm.indices, matrix)?
                };
                m_grp.push(man);
            }
            m_groups.push(m_grp);
        }
        let (positions, indices, volume) = mesh_bool::mesh_boolean(op.id(), &m_groups)?;
        Ok(MeshBoolResult {
            positions,
            indices,
            volume,
        })
    }

    fn mesh_repair(&mut self, mesh: &WeldedMesh) -> Result<MeshBoolResult, String> {
        let (positions, indices, volume) = mesh_bool::mesh_repair(&mesh.positions, &mesh.indices)?;
        Ok(MeshBoolResult {
            positions,
            indices,
            volume,
        })
    }

    fn mesh_to_step(&mut self, mesh: &WeldedMesh, mode: u32) -> Result<MeshToStepResult, String> {
        let (shape, filled, planes, cylinders) = solid_from_mesh(mesh, mode)?;
        let volume = mesh_volume(&filled.positions, &filled.indices);
        let bytes = write_step(&shape)?;
        let step_text = String::from_utf8(bytes).map_err(|_| "STEP 文字編碼無效".to_owned())?;
        Ok(MeshToStepResult {
            step_text,
            faces: shape.face_count(),
            solids: shape.solid_count(),
            planes,
            cylinders,
            volume,
        })
    }

    fn rebuild_to_step(
        &mut self,
        kind: u32,
        data: &[f64],
        matrix: &[f64; 16],
    ) -> Result<String, String> {
        let shape = Shape::rebuild(kind, data)?.transform(matrix)?;
        String::from_utf8(write_step(&shape)?).map_err(|_| "STEP 文字編碼無效".to_owned())
    }

    fn export_step(&mut self, items: &[([f64; 16], Geom)]) -> Result<Vec<u8>, String> {
        let mut shapes = Vec::with_capacity(items.len());
        for (m, g) in items {
            shapes.push(self.build_geom(g)?.transform(m)?);
        }
        if shapes.is_empty() {
            return Err("沒有可匯出的物體".into());
        }
        if shapes.len() == 1 {
            write_step(&shapes[0])
        } else {
            write_step(&Shape::compound(&shapes))
        }
    }

    fn export_stl(&mut self, items: &[([f64; 16], Geom)], linear: f64) -> Result<Vec<f32>, String> {
        let mut tris = Vec::new();
        for (m, g) in items {
            // 網格物件已是三角形，直接套用矩陣輸出；轉成實體再網格化既慢（大網格）又多一次誤差
            if let Geom::Mesh { data, .. } = g {
                let wm = decode_mesh_b64(data)?;
                // 鏡像（行列式為負）時三角形繞向會反過來，交換第 2、3 個頂點保持朝外
                let det = m[0] * (m[5] * m[10] - m[9] * m[6]) - m[4] * (m[1] * m[10] - m[9] * m[2])
                    + m[8] * (m[1] * m[6] - m[5] * m[2]);
                let mirrored = det < 0.0;
                for t in wm.indices.chunks_exact(3) {
                    let order = if mirrored {
                        [t[0], t[2], t[1]]
                    } else {
                        [t[0], t[1], t[2]]
                    };
                    for &i in &order {
                        let k = i as usize * 3;
                        let p = [
                            f64::from(wm.positions[k]),
                            f64::from(wm.positions[k + 1]),
                            f64::from(wm.positions[k + 2]),
                        ];
                        for r in 0..3 {
                            tris.push(
                                (m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
                                    as f32,
                            );
                        }
                    }
                }
                continue;
            }
            // 開放曲面直接網格化後套用矩陣（欄主序），不經過 OCCT
            if let Geom::Nurbs {
                surface,
                capped: false,
                ..
            } = g
            {
                let dm = nurbs::tessellate(surface, nurbs::DISPLAY_TOLERANCE)?;
                for &i in &dm.indices {
                    let k = i as usize * 3;
                    let p = [
                        f64::from(dm.positions[k]),
                        f64::from(dm.positions[k + 1]),
                        f64::from(dm.positions[k + 2]),
                    ];
                    for r in 0..3 {
                        tris.push(
                            (m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]) as f32,
                        );
                    }
                }
                continue;
            }
            let s = self.build_geom(g)?.transform(m)?;
            let dm = s.mesh(linear, 0.2, s.face_count() <= HEAVY_FACES)?;
            for &i in &dm.indices {
                let k = i as usize * 3;
                tris.extend_from_slice(&dm.positions[k..k + 3]);
            }
        }
        Ok(tris)
    }

    fn sketch_regions(&mut self, entities: &[SketchEntity]) -> Result<Vec<SketchRegion>, String> {
        let loops = encode_loops(entities);
        if loops.first().copied().unwrap_or(0.0) < 1.0 {
            return Ok(Vec::new());
        }
        let raw = Shape::regions(&loops)?;
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let n = raw[0] as usize;
        let mut o = 1usize;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            if o + 4 > raw.len() {
                break;
            }
            let area = raw[o];
            let x = raw[o + 1];
            let y = raw[o + 2];
            let m = raw[o + 3] as usize;
            o += 4;
            let need = m * 6;
            if o + need > raw.len() {
                break;
            }
            let tris = raw[o..o + need].iter().map(|&v| v as f32).collect();
            o += need;
            out.push(SketchRegion {
                area,
                point: [x, y],
                tris,
            });
        }
        Ok(out)
    }

    fn project_face(
        &mut self,
        geom: &Geom,
        face: u32,
        matrix: &[f64; 16],
    ) -> Result<Vec<SketchEntity>, String> {
        let shape = self.build_geom(geom)?;
        let raw = shape.project(face, matrix)?;
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let count = raw[0] as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let o = 1 + i * 31;
            if o + 31 > raw.len() {
                break;
            }
            let kind = raw[o];
            let cx = raw[o + 1];
            let cy = raw[o + 2];
            let r = raw[o + 3];
            let full = raw[o + 4];
            let pt = |k: usize| -> Vec2 { [raw[o + 5 + k * 2], raw[o + 6 + k * 2]] };
            if (kind - 0.0).abs() < 1e-6 {
                out.push(SketchEntity::Line {
                    id: next_proj_id(),
                    a: pt(0),
                    b: pt(12),
                });
            } else if (kind - 1.0).abs() < 1e-6 {
                if full != 0.0 {
                    out.push(SketchEntity::Circle {
                        id: next_proj_id(),
                        c: [cx, cy],
                        r,
                    });
                } else if let Some(arc) = arc_from_3(pt(0), pt(12), pt(6), next_proj_id()) {
                    out.push(arc);
                } else {
                    let pts: Vec<Vec2> = (0..13).map(pt).collect();
                    out.push(SketchEntity::Spline {
                        id: next_proj_id(),
                        pts,
                        closed: false,
                    });
                }
            } else {
                let mut pts: Vec<Vec2> = (0..13).map(pt).collect();
                let closed = dist2(pts[0], pts[12]) < 1e-6;
                if closed {
                    pts.pop();
                }
                out.push(SketchEntity::Spline {
                    id: next_proj_id(),
                    pts,
                    closed,
                });
            }
        }
        Ok(out)
    }
}

/// 在專屬背景執行緒執行幾何運算與 I/O，避免阻塞 egui 繪圖迴圈。
pub enum WorkerTask {
    Mesh {
        key: String,
        geom: Geom,
    },
    FeaturePreview {
        request_id: u64,
        geom: Geom,
    },
    VerifyGeoms {
        request_id: u64,
        geoms: Vec<Geom>,
    },
    SketchRegions {
        sig: String,
        entities: Vec<SketchEntity>,
    },
    ProjectFace {
        sketch_id: String,
        geom: Geom,
        face: u32,
        matrix: [f64; 16],
    },
    OcctBoolean {
        request_id: u64,
        op: BoolOp,
        ids: Vec<String>,
        geom: Geom,
        t: Transform,
        color: String,
    },
    MeshBoolean {
        request_id: u64,
        op: BoolOp,
        groups: Vec<Vec<([f64; 16], Geom)>>,
        ids: Vec<String>,
    },
    ImportStep {
        name: String,
        text: String,
        hash: String,
    },
    Import123dx {
        file: String,
        base: String,
        bytes: Vec<u8>,
    },
    Export2dView {
        path: PathBuf,
        dxf: bool,
        unit: geom::LengthUnit,
        solids: Vec<([f64; 16], Geom)>,
        sketches: Vec<geom::view2d::ViewSketch>,
        cam: ([f64; 3], [f64; 3], [f64; 3]),
    },
    ExportStep {
        path: PathBuf,
        items: Vec<([f64; 16], Geom)>,
    },
    /// 實體存成零件庫幾何：以 `matrix` 把擺放烘進幾何後匯出 STEP，
    /// 並解析回來驗證是單一實體，回傳 (STEP 文字, 雜湊, 解析結果)。
    /// 納入零件庫時 matrix 是單位矩陣（擺放留在 Instance 的 Transform，
    /// 之後加入的 Instance 從原點開始）；零件編輯存回時 matrix 是編輯
    /// 實體的世界擺放（移動／智慧縮放都烘進零件幾何）。
    SolidPartStep {
        request_id: u64,
        geom: Geom,
        matrix: [f64; 16],
    },
    ExportStl {
        path: PathBuf,
        items: Vec<([f64; 16], Geom)>,
        linear: f64,
        unit: geom::LengthUnit,
    },
    /// 匯出 3MF（0.29.0）：逐物件網格＋名稱＋顏色，mm 宣告、無單位對話框。
    Export3mf {
        path: PathBuf,
        items: Vec<ExportItem>,
        linear: f64,
    },
    /// 匯出 GLB（0.29.0）：逐物件網格＋名稱＋PBR 材質，公尺 Y-up 宣告、無單位對話框。
    ExportGlb {
        path: PathBuf,
        items: Vec<ExportItem>,
        linear: f64,
    },
    /// 含動畫的 GLB，或包成離線單檔 HTML（0.32.0）。節點階層與關鍵
    /// 影格由文件層 `Doc::anim_export_plan` 先算好。
    ExportAnim {
        path: PathBuf,
        meshes: Vec<ExportItem>,
        nodes: Vec<geom::glb::GlbSceneNode>,
        animations: Vec<geom::glb::GlbAnimation>,
        linear: f64,
        html: Option<crate::anim_export::HtmlOpts>,
    },
    /// 動畫碰撞預覽（0.50.0 P1a）。三角化在背景工作做，沿時間軸的搜尋
    /// 桌面版另開執行緒跑，不擋後面的三角化；網頁版在同一處依序跑。
    Collide {
        request_id: u64,
        plan: std::sync::Arc<geom::collide_plan::CollidePlan>,
        opts: collide::CollideOpts,
        ctl: std::sync::Arc<collide::Control>,
    },
}

pub enum WorkerDone {
    Mesh {
        key: String,
        result: Result<MeshOutput, String>,
    },
    FeaturePreview {
        request_id: u64,
        geom: Geom,
        result: Result<MeshOutput, String>,
    },
    VerifiedGeoms {
        request_id: u64,
        result: Result<Vec<(String, DisplayMesh)>, String>,
    },
    SketchRegions {
        sig: String,
        result: Result<Vec<SketchRegion>, String>,
    },
    ProjectFace {
        sketch_id: String,
        result: Result<Vec<SketchEntity>, String>,
    },
    OcctBoolean {
        request_id: u64,
        op: BoolOp,
        ids: Vec<String>,
        geom: Geom,
        t: Transform,
        color: String,
        result: Result<MeshOutput, String>,
    },
    MeshBoolean {
        request_id: u64,
        op: BoolOp,
        ids: Vec<String>,
        result: Result<MeshBoolResult, String>,
    },
    ImportStep {
        name: String,
        text: String,
        hash: String,
        result: Result<StepAssembly, String>,
    },
    Import123dx {
        file: String,
        result: Result<Imported123dx, String>,
    },
    ExportFinished {
        message: Result<String, String>,
    },
    SolidPartStep {
        request_id: u64,
        result: Result<(String, String, StepAssembly), String>,
    },
    #[cfg(target_arch = "wasm32")]
    ExportBytes {
        filename: String,
        bytes: Vec<u8>,
        message: String,
    },
    Collide {
        request_id: u64,
        result: Result<collide::CollideReport, String>,
    },
}

pub struct KernelWorker {
    #[cfg(not(target_arch = "wasm32"))]
    tx: mpsc::Sender<WorkerTask>,
    #[cfg(not(target_arch = "wasm32"))]
    rx: mpsc::Receiver<WorkerDone>,
    #[cfg(target_arch = "wasm32")]
    kernel: OcctManifoldKernel,
    #[cfg(target_arch = "wasm32")]
    queue: std::collections::VecDeque<WorkerDone>,
    #[cfg(target_arch = "wasm32")]
    shapes: collide::run::ShapeCache,
    pending: usize,
}

/// 碰撞預覽的第一步（三角化、建形狀），需要幾何核心；回傳之後在別處跑的搜尋。
fn collide_prepare(
    kernel: &mut OcctManifoldKernel,
    cache: &mut collide::run::ShapeCache,
    request_id: u64,
    plan: std::sync::Arc<geom::collide_plan::CollidePlan>,
    opts: collide::CollideOpts,
    ctl: std::sync::Arc<collide::Control>,
) -> Result<impl FnOnce() -> WorkerDone + Send + 'static, WorkerDone> {
    match collide::run::prepare(kernel, &plan, &opts, &ctl, cache) {
        Ok(prep) => Ok(move || WorkerDone::Collide {
            request_id,
            result: Ok(collide::run::run_prepared(&plan, prep, &opts, &ctl)),
        }),
        Err(e) => Err(WorkerDone::Collide {
            request_id,
            result: Err(e),
        }),
    }
}

fn run_worker_task(kernel: &mut OcctManifoldKernel, task: WorkerTask) -> WorkerDone {
    match task {
        WorkerTask::Mesh { key, geom } => WorkerDone::Mesh {
            key,
            result: kernel.mesh(&geom),
        },
        WorkerTask::FeaturePreview { request_id, geom } => {
            let result = kernel.mesh(&geom);
            WorkerDone::FeaturePreview {
                request_id,
                geom,
                result,
            }
        }
        WorkerTask::VerifyGeoms { request_id, geoms } => {
            let mut out = Vec::with_capacity(geoms.len());
            let mut err = None;
            for g in &geoms {
                match kernel.mesh(g) {
                    Ok(m) => out.push((geom_key(g), m.mesh)),
                    Err(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
            let result = match err {
                Some(e) => Err(e),
                None => Ok(out),
            };
            WorkerDone::VerifiedGeoms { request_id, result }
        }
        WorkerTask::SketchRegions { sig, entities } => WorkerDone::SketchRegions {
            sig,
            result: kernel.sketch_regions(&entities),
        },
        WorkerTask::ProjectFace {
            sketch_id,
            geom,
            face,
            matrix,
        } => WorkerDone::ProjectFace {
            sketch_id,
            result: kernel.project_face(&geom, face, &matrix),
        },
        WorkerTask::OcctBoolean {
            request_id,
            op,
            ids,
            geom,
            t,
            color,
        } => {
            let result = kernel.mesh(&geom);
            WorkerDone::OcctBoolean {
                request_id,
                op,
                ids,
                geom,
                t,
                color,
                result,
            }
        }
        WorkerTask::MeshBoolean {
            request_id,
            op,
            groups,
            ids,
        } => WorkerDone::MeshBoolean {
            request_id,
            op,
            ids,
            result: kernel.mesh_boolean(op, &groups),
        },
        WorkerTask::ImportStep { name, text, hash } => {
            let result = kernel.step_assembly(text.as_bytes(), &hash);
            WorkerDone::ImportStep {
                name,
                text,
                hash,
                result,
            }
        }
        WorkerTask::Import123dx { file, base, bytes } => {
            let result = kernel.import_123dx(&bytes, &base);
            WorkerDone::Import123dx { file, result }
        }
        WorkerTask::Export2dView {
            path,
            dxf,
            unit,
            solids,
            sketches,
            cam,
        } => {
            let kind = if dxf { "DXF" } else { "SVG" };
            #[cfg(not(target_arch = "wasm32"))]
            {
                let message = kernel
                    .export_view_2d(&solids, &sketches, cam, dxf, unit)
                    .and_then(|(text, size)| {
                        std::fs::write(&path, text)
                            .map_err(|e| format!("寫入 {kind} 失敗：{e}"))?;
                        Ok(format!(
                            "已匯出目前視圖為 2D {kind}（{:.1}×{:.1} mm）：{}",
                            size[0],
                            size[1],
                            path.display()
                        ))
                    });
                WorkerDone::ExportFinished { message }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(if dxf { "view.dxf" } else { "view.svg" })
                    .to_owned();
                match kernel.export_view_2d(&solids, &sketches, cam, dxf, unit) {
                    Ok((text, size)) => WorkerDone::ExportBytes {
                        message: format!(
                            "已匯出目前視圖為 2D {kind}（{:.1}×{:.1} mm）：{filename}",
                            size[0], size[1]
                        ),
                        filename,
                        bytes: text.into_bytes(),
                    },
                    Err(e) => WorkerDone::ExportFinished { message: Err(e) },
                }
            }
        }
        WorkerTask::ExportStep { path, items } => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let message = kernel
                    .export_step(&items)
                    .and_then(|bytes| {
                        std::fs::write(&path, bytes).map_err(|e| format!("寫入 STEP 失敗：{e}"))
                    })
                    .map(|()| format!("已匯出 STEP：{}", path.display()));
                WorkerDone::ExportFinished { message }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("model.step")
                    .to_owned();
                match kernel.export_step(&items) {
                    Ok(bytes) => WorkerDone::ExportBytes {
                        message: format!("已匯出 STEP：{filename}"),
                        filename,
                        bytes,
                    },
                    Err(e) => WorkerDone::ExportFinished { message: Err(e) },
                }
            }
        }
        WorkerTask::SolidPartStep {
            request_id,
            geom,
            matrix,
        } => {
            // matrix 烘進幾何（export_step 內 BRepBuilderAPI_Transform copy），
            // 解析回來的實例擺放應為單位矩陣，session 才會接受
            let result = kernel
                .export_step(&[(matrix, geom)])
                .and_then(|bytes| {
                    String::from_utf8(bytes).map_err(|_| "STEP 文字編碼無效".to_owned())
                })
                .and_then(|text| {
                    let hash = hash_text(&text);
                    let asm = kernel.step_assembly(text.as_bytes(), &hash)?;
                    if asm.proto_count != 1 || asm.instances.len() != 1 {
                        return Err(
                            "這個實體包含多個分離的實體，無法存成單一零件；請先合併成單一實體"
                                .to_owned(),
                        );
                    }
                    Ok((text, hash, asm))
                });
            WorkerDone::SolidPartStep { request_id, result }
        }
        WorkerTask::ExportStl {
            path,
            items,
            linear,
            unit,
        } => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let message = kernel
                    .export_stl(&items, linear)
                    .map(|tris| write_binary_stl_unit(&tris, unit))
                    .and_then(|bytes| {
                        std::fs::write(&path, bytes).map_err(|e| format!("寫入 STL 失敗：{e}"))
                    })
                    .map(|()| format!("已匯出 STL：{}", path.display()));
                WorkerDone::ExportFinished { message }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("model.stl")
                    .to_owned();
                match kernel
                    .export_stl(&items, linear)
                    .map(|tris| write_binary_stl_unit(&tris, unit))
                {
                    Ok(bytes) => WorkerDone::ExportBytes {
                        message: format!("已匯出 STL：{filename}"),
                        filename,
                        bytes,
                    },
                    Err(e) => WorkerDone::ExportFinished { message: Err(e) },
                }
            }
        }
        WorkerTask::Export3mf {
            path,
            items,
            linear,
        } => {
            // 逐物件取三角形（世界座標烘入），名稱與實際顯示色一起寫入
            let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
            let mut result: Result<Vec<u8>, String> = Ok(Vec::new());
            for item in &items {
                match kernel.export_stl(&export_pairs(std::slice::from_ref(item)), linear) {
                    Ok(tris) => tris_list.push(tris),
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            if result.is_ok() {
                let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
                let mf_items: Vec<geom::mesh3mf::ThreeMfItem<'_>> = items
                    .iter()
                    .zip(&tris_list)
                    .zip(&colors)
                    .map(|((item, tris), color)| geom::mesh3mf::ThreeMfItem {
                        tris,
                        name: &item.name,
                        color: Some(color.as_str()),
                    })
                    .collect();
                result = geom::mesh3mf::write_3mf_items(&mf_items);
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let message = result
                    .and_then(|bytes| {
                        std::fs::write(&path, bytes).map_err(|e| format!("寫入 3MF 失敗：{e}"))
                    })
                    .map(|()| format!("已匯出 3MF：{}", path.display()));
                WorkerDone::ExportFinished { message }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("model.3mf")
                    .to_owned();
                match result {
                    Ok(bytes) => WorkerDone::ExportBytes {
                        message: format!("已匯出 3MF：{filename}"),
                        filename,
                        bytes,
                    },
                    Err(e) => WorkerDone::ExportFinished { message: Err(e) },
                }
            }
        }
        WorkerTask::ExportGlb {
            path,
            items,
            linear,
        } => {
            // 逐物件取三角形（世界座標烘入），名稱與 PBR 材質一起寫入
            let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
            let mut uv_list: Vec<Option<Vec<f32>>> = Vec::with_capacity(items.len());
            let mut result: Result<Vec<u8>, String> = Ok(Vec::new());
            for item in &items {
                // 含 UV 的網格走 soup＋UV 路徑保留 TEXCOORD_0，其餘走 kernel
                if let Some((tris, uv)) = geom::glb::mesh_uv_soup(item) {
                    tris_list.push(tris);
                    uv_list.push(Some(uv));
                    continue;
                }
                match kernel.export_stl(&export_pairs(std::slice::from_ref(item)), linear) {
                    Ok(tris) => {
                        tris_list.push(tris);
                        uv_list.push(None);
                    }
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            if result.is_ok() {
                let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
                let glb_items: Vec<geom::glb::GlbItem<'_>> = items
                    .iter()
                    .zip(&tris_list)
                    .zip(&uv_list)
                    .zip(&colors)
                    .map(|(((item, tris), uv), color)| geom::glb::GlbItem {
                        tris,
                        name: &item.name,
                        color: color.as_str(),
                        mat: item.mat.as_ref(),
                        custom: item.custom.as_ref(),
                        double_sided: matches!(&item.geom, Geom::Nurbs { capped: false, .. }),
                        uv: uv.as_deref(),
                        textures: &item.textures,
                    })
                    .collect();
                result = geom::glb::write_glb(&glb_items);
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let message = result
                    .and_then(|bytes| {
                        std::fs::write(&path, bytes).map_err(|e| format!("寫入 GLB 失敗：{e}"))
                    })
                    .map(|()| format!("已匯出 GLB：{}", path.display()));
                WorkerDone::ExportFinished { message }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("model.glb")
                    .to_owned();
                match result {
                    Ok(bytes) => WorkerDone::ExportBytes {
                        message: format!("已匯出 GLB：{filename}"),
                        filename,
                        bytes,
                    },
                    Err(e) => WorkerDone::ExportFinished { message: Err(e) },
                }
            }
        }
        WorkerTask::ExportAnim {
            path,
            meshes,
            nodes,
            animations,
            linear,
            html,
        } => {
            let result = crate::anim_export::scene_export(
                kernel,
                &meshes,
                &nodes,
                &animations,
                linear,
                html.as_ref(),
            );
            #[cfg(not(target_arch = "wasm32"))]
            {
                let kind = if html.is_some() { "HTML" } else { "GLB" };
                let message = result
                    .and_then(|bytes| {
                        std::fs::write(&path, bytes).map_err(|e| format!("寫入 {kind} 失敗：{e}"))
                    })
                    .map(|()| match html {
                        Some(_) => format!("已匯出 HTML：{}", path.display()),
                        None => format!("已匯出 GLB：{}", path.display()),
                    });
                WorkerDone::ExportFinished { message }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let filename = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(if html.is_some() { "animation.html" } else { "model.glb" })
                    .to_owned();
                match result {
                    Ok(bytes) => WorkerDone::ExportBytes {
                        message: match html {
                            Some(_) => format!("已匯出 HTML：{filename}"),
                            None => format!("已匯出 GLB：{filename}"),
                        },
                        filename,
                        bytes,
                    },
                    Err(e) => WorkerDone::ExportFinished { message: Err(e) },
                }
            }
        }
        // 正常由 `KernelWorker` 先攔下（要長期快取、桌面另開執行緒）；這裡只是讓
        // 直接呼叫也能得到結果。
        WorkerTask::Collide {
            request_id,
            plan,
            opts,
            ctl,
        } => {
            let mut cache = collide::run::ShapeCache::default();
            match collide_prepare(kernel, &mut cache, request_id, plan, opts, ctl) {
                Ok(run) => run(),
                Err(done) => done,
            }
        }
    }
}

impl KernelWorker {
    pub fn spawn() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, req_rx) = mpsc::channel::<WorkerTask>();
            let (res_tx, rx) = mpsc::channel::<WorkerDone>();
            std::thread::spawn(move || {
                let mut kernel = OcctManifoldKernel::new();
                let mut shapes = collide::run::ShapeCache::default();
                while let Ok(task) = req_rx.recv() {
                    let done = match task {
                        WorkerTask::Collide {
                            request_id,
                            plan,
                            opts,
                            ctl,
                        } => match collide_prepare(
                            &mut kernel,
                            &mut shapes,
                            request_id,
                            plan,
                            opts,
                            ctl,
                        ) {
                            Ok(run) => {
                                let tx = res_tx.clone();
                                std::thread::spawn(move || {
                                    let _ = tx.send(run());
                                });
                                continue;
                            }
                            Err(done) => done,
                        },
                        task => run_worker_task(&mut kernel, task),
                    };
                    if res_tx.send(done).is_err() {
                        break;
                    }
                }
            });
            Self { tx, rx, pending: 0 }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                kernel: OcctManifoldKernel::new(),
                queue: std::collections::VecDeque::new(),
                shapes: collide::run::ShapeCache::default(),
                pending: 0,
            }
        }
    }

    pub fn submit(&mut self, task: WorkerTask) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.tx.send(task).is_ok() {
            self.pending += 1;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let done = match task {
                WorkerTask::Collide {
                    request_id,
                    plan,
                    opts,
                    ctl,
                } => match collide_prepare(
                    &mut self.kernel,
                    &mut self.shapes,
                    request_id,
                    plan,
                    opts,
                    ctl,
                ) {
                    Ok(run) => run(),
                    Err(done) => done,
                },
                task => run_worker_task(&mut self.kernel, task),
            };
            self.queue.push_back(done);
            self.pending += 1;
        }
    }

    pub fn try_recv(&mut self) -> Option<WorkerDone> {
        #[cfg(not(target_arch = "wasm32"))]
        match self.rx.try_recv() {
            Ok(done) => {
                self.pending = self.pending.saturating_sub(1);
                Some(done)
            }
            Err(_) => None,
        }
        #[cfg(target_arch = "wasm32")]
        {
            let done = self.queue.pop_front()?;
            self.pending = self.pending.saturating_sub(1);
            Some(done)
        }
    }

    pub fn is_busy(&self) -> bool {
        self.pending > 0
    }
}

#[cfg(test)]
mod direct_tests {
    use super::*;
    use geom::encode_mesh_b64;
    use geom::stl::check_watertight;

    const ID: [f64; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];

    #[test]
    fn export_view_2d_projects_real_solid_and_rejects_empty() {
        let mut k = OcctManifoldKernel::new();
        let cyl = Geom::Prim {
            kind: geom::PrimKind::Cylinder,
            params: [("r".into(), 5.0), ("h".into(), 12.0)].into(),
        };
        let top = ([0.0, 0.0, 100.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let (svg, size) = k
            .export_view_2d(&[(ID, cyl.clone())], &[], top, false, geom::LengthUnit::Mm)
            .unwrap();
        // 正上方看圓柱：直徑 10 的圓，1:1 mm
        assert!(
            (size[0] - 10.0).abs() < 0.05 && (size[1] - 10.0).abs() < 0.05,
            "{size:?}"
        );
        assert!(svg.contains("<g id=\"VISIBLE\">"));
        // 側面看：寬 10、高 12 的長方形，虛線（頂底圓邊）不重複輸出
        let front = ([0.0, -100.0, 6.0], [0.0, 0.0, 6.0], [0.0, 0.0, 1.0]);
        let (dxf, size) = k
            .export_view_2d(&[(ID, cyl)], &[], front, true, geom::LengthUnit::Mm)
            .unwrap();
        assert!(
            (size[0] - 10.0).abs() < 0.05 && (size[1] - 12.0).abs() < 0.05,
            "{size:?}"
        );
        assert!(dxf.contains("$INSUNITS") && dxf.ends_with("EOF"));
        assert!(
            k.export_view_2d(&[], &[], top, false, geom::LengthUnit::Mm)
                .is_err()
        );
    }

    #[test]
    fn direct_prim_and_manifold_mesh_bool() {
        let mut k = OcctManifoldKernel::new();
        let box_g = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: [("w".into(), 10.0), ("d".into(), 10.0), ("h".into(), 10.0)].into(),
        };
        let m = k.mesh(&box_g).unwrap();
        assert!((m.mesh.volume - 1000.0).abs() < 1e-4);

        let cube_data = encode_mesh_b64(&WeldedMesh {
            positions: vec![
                -5.0, -5.0, 0.0, 5.0, -5.0, 0.0, 5.0, 5.0, 0.0, -5.0, 5.0, 0.0, -5.0, -5.0, 10.0,
                5.0, -5.0, 10.0, 5.0, 5.0, 10.0, -5.0, 5.0, 10.0,
            ],
            indices: vec![
                0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3,
                4, 7, 1, 2, 6, 1, 6, 5,
            ],
        });
        let m_geom = Geom::Mesh {
            data: cube_data.clone(),
            hash: hash_text(&cube_data),
            name: Some("box".into()),
            uv: None,
        };
        let cyl = Geom::Prim {
            kind: geom::PrimKind::Cylinder,
            params: [("r".into(), 2.0), ("h".into(), 12.0)].into(),
        };
        let res = k
            .mesh_boolean(BoolOp::Cut, &[vec![(ID, m_geom)], vec![(ID, cyl)]])
            .unwrap();
        assert!((res.volume - (1000.0 - std::f64::consts::PI * 4.0 * 10.0)).abs() < 2.0);
        let mut tris = Vec::with_capacity(res.indices.len() * 3);
        for &i in &res.indices {
            tris.extend_from_slice(&res.positions[i as usize * 3..i as usize * 3 + 3]);
        }
        assert!(check_watertight(&tris, 1e-4).watertight);
    }

    #[test]
    fn internal_thread_cutter_cuts_more_than_tap_drill() {
        // 內螺紋真牙型：M6×1.0、底孔 Ø5、盲孔深 6（刀具長 6.5 含 margin），
        // 從 20×20×10 方塊頂面往下切。真牙體積小於僅底孔、面數增加，
        // 且切削量符合牙溝量級（多切約 21mm³，盲孔底在深 6 處）。
        let mut k = OcctManifoldKernel::new();
        let host = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: [("w".into(), 20.0), ("d".into(), 20.0), ("h".into(), 10.0)].into(),
        };
        // 刀具局部 +Z 朝下（繞 X 轉 180°）、原點在頂面上方 0.5
        let m: [f64; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 10.5, 1.0,
        ];
        let cut = |cutter: Geom| Geom::Bool {
            op: BoolOp::Cut,
            groups: vec![
                vec![geom::Operand {
                    geom: host.clone(),
                    m: ID,
                }],
                vec![geom::Operand { geom: cutter, m }],
            ],
        };
        let tap = Geom::Prim {
            kind: geom::PrimKind::Cylinder,
            params: [("r".into(), 2.5), ("h".into(), 6.5)].into(),
        };
        let thread = Geom::Prim {
            kind: geom::PrimKind::Thread,
            params: [
                ("d".into(), 6.0),
                ("pitch".into(), 1.0),
                ("h".into(), 6.5),
                ("clearance".into(), 0.5),
                ("profile".into(), 2.0),
                ("hand".into(), 1.0),
                ("leadIn".into(), 0.0),
            ]
            .into(),
        };
        let tap_mesh = k.mesh(&cut(tap)).unwrap();
        let thread_mesh = k.mesh(&cut(thread)).unwrap();
        let tap_expected = 4000.0 - std::f64::consts::PI * 2.5 * 2.5 * 6.0;
        assert!(
            (tap_mesh.mesh.volume - tap_expected).abs() < 1.0,
            "底孔體積 {}",
            tap_mesh.mesh.volume
        );
        let extra = tap_mesh.mesh.volume - thread_mesh.mesh.volume;
        assert!(
            extra > 5.0 && extra < 40.0,
            "牙溝多切量 {extra}（預期約 21）"
        );
        assert!(
            thread_mesh.mesh.faces.len() > tap_mesh.mesh.faces.len() + 2,
            "真牙面數 {} 應多於底孔 {}",
            thread_mesh.mesh.faces.len(),
            tap_mesh.mesh.faces.len()
        );
        // 盲孔深度正確：牙型刀具本身體積 ≈ 底孔圓柱（Ø5×6.5）＋牙溝（約 6.5 圈）
        let cutter_only = Geom::Prim {
            kind: geom::PrimKind::Thread,
            params: [
                ("d".into(), 6.0),
                ("pitch".into(), 1.0),
                ("h".into(), 6.5),
                ("clearance".into(), 0.5),
                ("profile".into(), 2.0),
                ("hand".into(), 1.0),
                ("leadIn".into(), 0.0),
            ]
            .into(),
        };
        let cm = k.mesh(&cutter_only).unwrap();
        let cyl_vol = std::f64::consts::PI * 2.5 * 2.5 * 6.5;
        assert!(
            cm.mesh.volume > cyl_vol + 5.0,
            "刀具體積 {} vs 底孔圓柱 {cyl_vol}",
            cm.mesh.volume
        );
        assert!(
            (cm.mesh.bbox.max[2] - 6.5).abs() < 0.01,
            "刀具長即盲孔深＋margin：{:?}",
            cm.mesh.bbox
        );
    }

    #[test]
    fn thread_cutter_segments_split_long_cutter() {
        let thread = Geom::Prim {
            kind: geom::PrimKind::Thread,
            params: [
                ("d".into(), 6.0),
                ("pitch".into(), 1.0),
                ("h".into(), 101.5),
                ("clearance".into(), 0.5),
                ("profile".into(), 2.0),
                ("hand".into(), 1.0),
                ("leadIn".into(), 0.0),
            ]
            .into(),
        };
        let segs = thread_cutter_segments(&thread, &ID).unwrap();
        let lens: Vec<f64> = segs
            .iter()
            .map(|(g, _)| match g {
                Geom::Prim { params, .. } => params["h"],
                _ => panic!("段應為 Prim"),
            })
            .collect();
        // 恰好相接不重疊：重疊段螺旋面與孔壁重合會損壞布林
        assert_eq!(lens, vec![32.0, 32.0, 32.0, 5.5]);
        let offsets: Vec<f64> = segs.iter().map(|(_, m)| m[14]).collect();
        assert_eq!(offsets, vec![0.0, 32.0, 64.0, 96.0]);
        // 40 圈以下不分段，維持既有路徑
        let short = Geom::Prim {
            kind: geom::PrimKind::Thread,
            params: [
                ("d".into(), 6.0),
                ("pitch".into(), 1.0),
                ("h".into(), 40.0),
                ("clearance".into(), 0.5),
                ("profile".into(), 2.0),
                ("hand".into(), 1.0),
                ("leadIn".into(), 0.0),
            ]
            .into(),
        };
        assert!(thread_cutter_segments(&short, &ID).is_none());
    }

    #[test]
    fn internal_thread_through_thick_host_full_depth() {
        // bolt2.d123 回歸：100mm 方塊 M6×1.0 貫穿，牙型刀具長
        // 101.5（100 圈）全程有牙；牙溝多切量約為深 6 盲孔
        // （約 21mm³）的 100/6 倍量級，遠大於只切 48 圈的量。
        let mut k = OcctManifoldKernel::new();
        let host = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: [
                ("w".into(), 100.0),
                ("d".into(), 100.0),
                ("h".into(), 100.0),
            ]
            .into(),
        };
        let m: [f64; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 100.5, 1.0,
        ];
        let cut = |cutters: Vec<Geom>| Geom::Bool {
            op: BoolOp::Cut,
            groups: vec![
                vec![geom::Operand {
                    geom: host.clone(),
                    m: ID,
                }],
                cutters
                    .into_iter()
                    .map(|geom| geom::Operand { geom, m })
                    .collect(),
            ],
        };
        let tap = Geom::Prim {
            kind: geom::PrimKind::Cylinder,
            params: [("r".into(), 2.5), ("h".into(), 10_000.5)].into(),
        };
        let thread = Geom::Prim {
            kind: geom::PrimKind::Thread,
            params: [
                ("d".into(), 6.0),
                ("pitch".into(), 1.0),
                ("h".into(), 101.5),
                ("clearance".into(), 0.5),
                ("profile".into(), 2.0),
                ("hand".into(), 1.0),
                ("leadIn".into(), 0.0),
            ]
            .into(),
        };
        let tap_mesh = k.mesh(&cut(vec![tap.clone()])).unwrap();
        let thread_mesh = k.mesh(&cut(vec![thread, tap])).unwrap();
        let extra = tap_mesh.mesh.volume - thread_mesh.mesh.volume;
        assert!(
            extra > 200.0 && extra < 600.0,
            "100 圈牙溝多切量 {extra}（預期約 350）"
        );
    }

    #[test]
    fn internal_thread_invalid_params_fall_back_to_tap_drill() {
        // 牙高超過 0.7 螺距（參數不合）：退回底孔圓柱，不報錯、不消失
        let mut k = OcctManifoldKernel::new();
        let bad = Geom::Prim {
            kind: geom::PrimKind::Thread,
            params: [
                ("d".into(), 6.0),
                ("pitch".into(), 1.0),
                ("h".into(), 6.0),
                ("clearance".into(), 2.0),
                ("profile".into(), 2.0),
                ("hand".into(), 1.0),
                ("leadIn".into(), 0.0),
            ]
            .into(),
        };
        let m = k.mesh(&bad).unwrap();
        // 退回小徑圓柱 r = 3 − 2 = 1、h = 6
        assert!(
            (m.mesh.volume - std::f64::consts::PI * 6.0).abs() < 0.1,
            "{}",
            m.mesh.volume
        );
    }

    #[test]
    fn direct_extrude_revolve_text_and_brep_features() {
        use geom::sketch::{new_entity_id, rect_entities};
        use geom::{Axis3D, PrimKind, ProfileRef, hash_text};

        let mut k = OcctManifoldKernel::new();
        let mut seq = 0u64;
        let mut mk_id = || new_entity_id(&mut seq);

        // 1. 草圖封閉區域＋擠出（含孔洞）
        let mut ents = rect_entities([-10.0, -10.0], [10.0, 10.0], &mut mk_id);
        ents.push(SketchEntity::Circle {
            id: mk_id(),
            c: [0.0, 0.0],
            r: 3.0,
        });
        let regs = k.sketch_regions(&ents).unwrap();
        assert_eq!(regs.len(), 2);

        let outer_pt = regs
            .iter()
            .max_by(|a, b| a.area.total_cmp(&b.area))
            .unwrap()
            .point;
        let ext = Geom::Extrude {
            profile: ProfileRef {
                entities: ents.clone(),
                point: outer_pt,
            },
            dist: 15.0,
            draft: 0.0,
        };
        let ext_mesh = k.mesh(&ext).unwrap();
        let expected_ext_vol = (400.0 - std::f64::consts::PI * 9.0) * 15.0;
        assert!((ext_mesh.mesh.volume - expected_ext_vol).abs() < 2.0);

        // 2. 旋轉成形（10x10 方形離軸距離 5mm 旋轉 360°）
        let rev_ents = rect_entities([5.0, 0.0], [15.0, 10.0], &mut mk_id);
        let rev_regs = k.sketch_regions(&rev_ents).unwrap();
        assert_eq!(rev_regs.len(), 1);
        let rev = Geom::Revolve {
            profile: ProfileRef {
                entities: rev_ents,
                point: rev_regs[0].point,
            },
            axis: Axis3D {
                p: [0.0, 0.0, 0.0],
                d: [0.0, 1.0, 0.0],
            },
            angle: 360.0,
        };
        let rev_mesh = k.mesh(&rev).unwrap();
        // Guldin 定理：面積 100 × 2π × 重心半徑 10 = 2000π
        assert!((rev_mesh.mesh.volume - 2000.0 * std::f64::consts::PI).abs() < 20.0);

        // 3. 拉伸文字（外框＋內孔）
        let outer_c = vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        let hole_c = vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
        let txt = Geom::TextExtrude {
            contours: vec![outer_c, hole_c],
            dist: 4.0,
            embed: Some(0.5),
            hash: hash_text("text_test"),
        };
        let txt_mesh = k.mesh(&txt).unwrap();
        let expected_txt_vol = (100.0 - 16.0) * 4.5;
        assert!((txt_mesh.mesh.volume - expected_txt_vol).abs() < 1e-2);

        // 4. B-rep 特徵：推拉面、圓角、倒角、抽殼、微調邊緣
        let base = Geom::Prim {
            kind: PrimKind::Box,
            params: PrimKind::Box.default_params(),
        };
        let base_mesh = k.mesh(&base).unwrap();
        let mut top_face = None;
        for (fi, fr) in base_mesh.mesh.faces.iter().enumerate() {
            let idx = base_mesh.mesh.indices[fr.start as usize * 3] as usize * 3;
            let nz = base_mesh.mesh.normals[idx + 2];
            if nz > 0.99 {
                top_face = Some(fi as u32);
                break;
            }
        }
        let top_face = top_face.unwrap();
        let pushed = Geom::FaceExtrude {
            native_ids: false,
            base: Box::new(base.clone()),
            face: top_face,
            dist: 5.0,
            draft: 0.0,
        };
        let pushed_mesh = k.mesh(&pushed).unwrap();
        assert!((pushed_mesh.mesh.volume - 2000.0).abs() < 1e-2);

        let filleted = Geom::Fillet {
            native_ids: false,
            base: Box::new(base.clone()),
            edges: vec![0, 1],
            r: 2.0,
        };
        let filleted_mesh = k.mesh(&filleted).unwrap();
        assert!(filleted_mesh.mesh.volume < 8000.0 && filleted_mesh.mesh.volume > 7000.0);

        let chamfered = Geom::Chamfer {
            native_ids: false,
            base: Box::new(base.clone()),
            edges: vec![0],
            d: 2.0,
        };
        let chamfered_mesh = k.mesh(&chamfered).unwrap();
        assert!((chamfered_mesh.mesh.volume - (8000.0 - 0.5 * 2.0 * 2.0 * 20.0)).abs() < 1e-2);

        let shelled = Geom::Shell {
            native_ids: false,
            base: Box::new(base.clone()),
            faces: vec![top_face],
            t: 2.0,
            dir: Some("in".into()),
        };
        let shelled_mesh = k.mesh(&shelled).unwrap();
        // 內腔 16 × 16 × 18 = 4608, 剩餘體積 8000 - 4608 = 3392
        assert!((shelled_mesh.mesh.volume - 3392.0).abs() < 2.0);

        let tweaked = Geom::EdgeTweak {
            native_ids: false,
            base: Box::new(base.clone()),
            edges: Vec::new(),
            points: vec![[10.0, 10.0, 20.0]],
            delta: [0.0, 0.0, 5.0],
        };
        let tweaked_mesh = k.mesh(&tweaked).unwrap();
        assert!(tweaked_mesh.mesh.volume > 8000.0);

        // 邊選取微調：只給邊編號、points 留空，頂邊整條上移 5mm
        // （舊 UI 誤把世界座標點擊點塞進 points，核心比對不到頂點而失敗）。
        // 只移動一條頂邊，增加三角柱 0.5×20×5×20=1000，體積 8000+1000=9000。
        let top_edge = base_mesh
            .mesh
            .edge_ranges
            .iter()
            .enumerate()
            .find_map(|(ei, er)| {
                let a = er.start as usize * 6;
                let b = (er.start + er.count - 1) as usize * 6 + 3;
                ((base_mesh.mesh.edges[a + 2] - 20.0).abs() < 1e-4
                    && (base_mesh.mesh.edges[b + 2] - 20.0).abs() < 1e-4)
                    .then_some(ei as u32)
            })
            .unwrap();
        let edge_tweaked = Geom::EdgeTweak {
            native_ids: false,
            base: Box::new(base.clone()),
            edges: vec![top_edge],
            points: Vec::new(),
            delta: [0.0, 0.0, 5.0],
        };
        let edge_tweaked_mesh = k.mesh(&edge_tweaked).unwrap();
        assert!(
            (edge_tweaked_mesh.mesh.volume - 9000.0).abs() < 1e-2,
            "vol={}",
            edge_tweaked_mesh.mesh.volume
        );

        // 5. 面邊界投影
        let id_mat = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        let proj = k.project_face(&base, top_face, &id_mat).unwrap();
        assert_eq!(proj.len(), 4);
    }

    #[test]
    fn import_123dx_fixture_box() {
        const BOX: &[u8] = include_bytes!("../../geom/src/dx123/testdata/box.123dx");
        let mut k = OcctManifoldKernel::new();
        let imp = k.import_123dx(BOX, "box").unwrap();
        assert_eq!(imp.parts.len(), 1);
        assert_eq!(imp.meshes.len(), 1);
        assert_eq!(imp.bad_faces, 0);
        assert!(imp.skipped.is_empty());
        let dm = &imp.meshes[0].1;
        assert_eq!(dm.faces.len(), 6);
        assert!((dm.volume - 8000.0).abs() < 1e-3, "vol={}", dm.volume);
        assert!((dm.bbox.min[0] - (-65.0)).abs() < 1e-3);
        assert!((dm.bbox.max[0] - (-45.0)).abs() < 1e-3);
        assert!((dm.bbox.min[1] - 70.0).abs() < 1e-3);
        assert!((dm.bbox.max[1] - 90.0).abs() < 1e-3);
        assert!((dm.bbox.min[2] - 0.0).abs() < 1e-3);
        assert!((dm.bbox.max[2] - 20.0).abs() < 1e-3);
    }

    #[test]
    fn import_123dx_partsbin_primitives() {
        let bin = std::path::Path::new("C:/Program Files/Autodesk/123D Design/PartsBin");
        if !bin.is_dir() {
            return;
        }
        let pi = std::f64::consts::PI;
        let cases = [
            ("shapes/cube.123dx", 8000.0),
            ("shapes/cylinder.123dx", 2000.0 * pi),
            ("shapes/cone.123dx", (2000.0 / 3.0) * pi),
            ("shapes/sphere.123dx", (4000.0 / 3.0) * pi),
        ];
        let mut k = OcctManifoldKernel::new();
        for (rel, expected_vol) in cases {
            let bytes = std::fs::read(bin.join(rel)).unwrap();
            let imp = k.import_123dx(&bytes, "x").unwrap();
            assert!(imp.skipped.is_empty(), "{rel}: {:?}", imp.skipped);
            let vol: f64 = imp.meshes.iter().map(|(_, m)| m.volume).sum();
            let rel_err = (vol - expected_vol).abs() / expected_vol;
            assert!(
                rel_err < 1e-3,
                "{rel}: vol={vol}, expected={expected_vol}, rel_err={rel_err}"
            );
            let mut bmin = [f64::INFINITY; 3];
            let mut bmax = [f64::NEG_INFINITY; 3];
            for (_, m) in &imp.meshes {
                for c in 0..3 {
                    bmin[c] = bmin[c].min(m.bbox.min[c]);
                    bmax[c] = bmax[c].max(m.bbox.max[c]);
                }
            }
            for c in 0..3 {
                let sz = bmax[c] - bmin[c];
                assert!((sz - 20.0).abs() < 0.05, "{rel} axis {c} size={sz}");
            }
        }
    }

    #[test]
    #[ignore = "全批 159 個 PartsBin 檔案需數分鐘，手動 -- --ignored 驗證"]
    fn import_123dx_partsbin_full_batch() {
        let bin = std::path::Path::new("C:/Program Files/Autodesk/123D Design/PartsBin");
        if !bin.is_dir() {
            return;
        }
        let mut k = OcctManifoldKernel::new();
        let mut total = 0usize;
        let mut ok = 0usize;
        let mut bad = Vec::new();
        for dir in std::fs::read_dir(bin).unwrap().flatten() {
            if !dir.path().is_dir() {
                continue;
            }
            for f in std::fs::read_dir(dir.path()).unwrap().flatten() {
                let p = f.path();
                if p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("123dx"))
                {
                    total += 1;
                    let bytes = std::fs::read(&p).unwrap();
                    if let Ok(imp) = k.import_123dx(&bytes, "x") {
                        let vol: f64 = imp.meshes.iter().map(|(_, m)| m.volume).sum();
                        if vol > 1e-6 {
                            ok += 1;
                        } else {
                            bad.push(format!("{} (vol={vol})", p.display()));
                        }
                    }
                }
            }
        }
        assert_eq!(total, 159);
        assert!(bad.is_empty(), "zero/neg volume: {bad:?}");
        assert!(ok >= 158, "ok={ok}/{total}");
    }

    fn nurbs_plane() -> geom::nurbs::NurbsSurfaceData {
        geom::nurbs::NurbsSurfaceData {
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: 2,
            count_v: 2,
            points: vec![
                [0.0, 0.0, 0.0],
                [0.0, 20.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 20.0, 0.0],
            ],
            weights: vec![1.0; 4],
        }
    }

    #[test]
    fn nurbs_open_surface_meshes_without_occt() {
        let mut k = OcctManifoldKernel::new();
        let out = k.mesh(&Geom::nurbs(nurbs_plane(), false)).unwrap();
        assert_eq!(out.solids, 0);
        assert!(out.mesh.faces[0].count >= 2);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(
            close(out.mesh.bbox.min[0], 0.0)
                && close(out.mesh.bbox.min[1], 0.0)
                && close(out.mesh.bbox.min[2], 0.0)
        );
        assert!(
            close(out.mesh.bbox.max[0], 10.0)
                && close(out.mesh.bbox.max[1], 20.0)
                && close(out.mesh.bbox.max[2], 0.0)
        );
        assert_eq!(out.mesh.volume, 0.0);
    }

    #[test]
    fn nurbs_open_surface_stl_applies_matrix() {
        let mut k = OcctManifoldKernel::new();
        let mut m = ID;
        m[14] = 5.0;
        let tris = k
            .export_stl(&[(m, Geom::nurbs(nurbs_plane(), false))], 0.1)
            .unwrap();
        assert!(!tris.is_empty());
        assert_eq!(tris.len() % 9, 0);
        for p in tris.chunks(3) {
            assert!((f64::from(p[2]) - 5.0).abs() < 1e-5, "z={}", p[2]);
        }
    }

    #[test]
    fn nurbs_open_surface_rejects_step() {
        let mut k = OcctManifoldKernel::new();
        let err = k
            .export_step(&[(ID, Geom::nurbs(nurbs_plane(), false))])
            .unwrap_err();
        assert!(err.contains("開放曲面"), "{err}");
    }

    /// 圓柱或圓台：底圓半徑 r0 在 z0，頂圓半徑 r1 在 z1；用圓的有理控制點放樣（u 沿斷面、v 沿高度）。
    fn nurbs_loft(r0: f64, r1: f64, z0: f64, z1: f64) -> geom::nurbs::NurbsSurfaceData {
        let circle = geom::nurbs::NurbsCurveData::from_entity(&geom::SketchEntity::Circle {
            id: "c".into(),
            c: [0.0, 0.0],
            r: r0,
        })
        .unwrap();
        let n = circle.points.len();
        let s = r1 / r0;
        let (mut points, mut weights) = (Vec::with_capacity(2 * n), Vec::with_capacity(2 * n));
        for (p, &w) in circle.points.iter().zip(&circle.weights) {
            points.push([p[0], p[1], z0]);
            points.push([p[0] * s, p[1] * s, z1]);
            weights.extend([w, w]);
        }
        geom::nurbs::NurbsSurfaceData {
            degree_u: circle.degree,
            degree_v: 1,
            knots_u: circle.knots.clone(),
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: n as u32,
            count_v: 2,
            points,
            weights,
        }
    }

    #[test]
    fn nurbs_cylinder_becomes_solid() {
        let mut k = OcctManifoldKernel::new();
        let out = k
            .mesh(&Geom::nurbs(nurbs_loft(10.0, 10.0, 0.0, 20.0), true))
            .unwrap();
        assert_eq!(out.solids, 1);
        assert_eq!(out.bad_faces, 0);
        assert_eq!(out.mesh.faces.len(), 3);
        let want = std::f64::consts::PI * 100.0 * 20.0;
        assert!(
            (out.mesh.volume - want).abs() < 10.0,
            "volume={}",
            out.mesh.volume
        );
    }

    #[test]
    fn nurbs_cylinder_reversed_direction_still_positive() {
        let mut k = OcctManifoldKernel::new();
        let out = k
            .mesh(&Geom::nurbs(
                nurbs_loft(10.0, 10.0, 0.0, 20.0).reversed_u(),
                true,
            ))
            .unwrap();
        assert_eq!((out.solids, out.bad_faces), (1, 0));
        let want = std::f64::consts::PI * 100.0 * 20.0;
        assert!(
            (out.mesh.volume - want).abs() < 10.0,
            "volume={}",
            out.mesh.volume
        );
    }

    #[test]
    fn nurbs_cylinder_downward_loft_still_positive() {
        let mut k = OcctManifoldKernel::new();
        // 底在上、頂在下：朝外的統一處理要讓體積仍為正
        let out = k
            .mesh(&Geom::nurbs(nurbs_loft(10.0, 10.0, 20.0, 0.0), true))
            .unwrap();
        assert_eq!((out.solids, out.bad_faces), (1, 0));
        let want = std::f64::consts::PI * 100.0 * 20.0;
        assert!(
            (out.mesh.volume - want).abs() < 10.0,
            "volume={}",
            out.mesh.volume
        );
    }

    #[test]
    fn nurbs_cone_frustum_volume() {
        let mut k = OcctManifoldKernel::new();
        let out = k
            .mesh(&Geom::nurbs(nurbs_loft(10.0, 5.0, 0.0, 20.0), true))
            .unwrap();
        assert_eq!((out.solids, out.bad_faces), (1, 0));
        // 圓台體積 π·h/3·(R²+Rr+r²)
        let want = std::f64::consts::PI * 20.0 / 3.0 * (100.0 + 50.0 + 25.0);
        assert!(
            (out.mesh.volume - want).abs() < 10.0,
            "volume={}",
            out.mesh.volume
        );
    }

    #[test]
    fn solid_part_step_roundtrip_is_single_identity_instance() {
        // 一般實體納入零件庫的幾何路徑：局部座標匯出 STEP 再解析，
        // 必須是單一原型、單一實例、單位矩陣，session 才會接受
        let mut k = OcctManifoldKernel::new();
        let boxed = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        };
        let bytes = k.export_step(&[(ID, boxed)]).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        let asm = k.step_assembly(text.as_bytes(), &hash_text(&text)).unwrap();
        assert_eq!(asm.proto_count, 1);
        assert_eq!(asm.instances.len(), 1);
        assert_eq!(asm.instances[0].proto_id, 0);
        assert!(
            asm.instances[0]
                .matrix
                .iter()
                .zip(ID)
                .all(|(v, e)| (v - e).abs() < 1e-9),
            "{:?}",
            asm.instances[0].matrix
        );
        // 解析回來的原型幾何可網格化且體積與原方塊一致
        let proto = Geom::Imported {
            format: "step".into(),
            data: text.clone(),
            hash: hash_text(&text),
            name: None,
            part: Some(0),
        };
        let out = k.mesh(&proto).unwrap();
        assert_eq!(out.solids, 1);
        assert!(out.mesh.volume > 0.0);
    }

    #[test]
    fn solid_part_step_bakes_world_transform_into_geometry() {
        // 零件編輯存回：編輯實體的世界擺放（移動＋智慧縮放）烘進幾何，
        // 解析回來仍是單一實例、單位矩陣，形狀已在新位置／新尺寸
        let mut k = OcctManifoldKernel::new();
        let boxed = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        };
        let base = k.mesh(&boxed).unwrap();
        // X 平移 100、X 放大 2 倍（column-major）
        let mut m = ID;
        m[0] = 2.0;
        m[12] = 100.0;
        let bytes = k.export_step(&[(m, boxed)]).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        let asm = k.step_assembly(text.as_bytes(), &hash_text(&text)).unwrap();
        assert_eq!(asm.proto_count, 1);
        assert_eq!(asm.instances.len(), 1);
        assert!(
            asm.instances[0]
                .matrix
                .iter()
                .zip(ID)
                .all(|(v, e)| (v - e).abs() < 1e-9),
            "擺放應已烘進幾何，實例矩陣為單位矩陣: {:?}",
            asm.instances[0].matrix
        );
        let proto = Geom::Imported {
            format: "step".into(),
            data: text.clone(),
            hash: hash_text(&text),
            name: None,
            part: Some(0),
        };
        let out = k.mesh(&proto).unwrap();
        assert_eq!(out.solids, 1);
        assert!(
            (out.mesh.volume - base.mesh.volume * 2.0).abs() < 1.0,
            "volume={}",
            out.mesh.volume
        );
        let min_x = out
            .mesh
            .positions
            .chunks_exact(3)
            .map(|p| p[0])
            .fold(f32::INFINITY, f32::min);
        assert!(min_x > 50.0, "形狀應已平移到 x≈100 附近，min_x={min_x}");
    }

    #[test]
    fn disjoint_union_exports_multiple_solids() {
        // 兩個不相交方塊聯集是複合體：匯出解析後多於一個實例，
        // 納入零件庫時會被擋下（只取 proto 0 會遺失另一顆）
        let mut k = OcctManifoldKernel::new();
        let boxed = || Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        };
        let mut shifted = ID;
        shifted[12] = 500.0;
        let union = Geom::Bool {
            op: BoolOp::Union,
            groups: vec![
                vec![geom::Operand {
                    geom: boxed(),
                    m: ID,
                }],
                vec![geom::Operand {
                    geom: boxed(),
                    m: shifted,
                }],
            ],
        };
        let bytes = k.export_step(&[(ID, union)]).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        let asm = k.step_assembly(text.as_bytes(), &hash_text(&text)).unwrap();
        assert!(asm.instances.len() > 1, "instances={}", asm.instances.len());
    }

    #[test]
    fn nurbs_solid_exports_step_and_boolean() {
        let mut k = OcctManifoldKernel::new();
        let step = k
            .export_step(&[(ID, Geom::nurbs(nurbs_loft(10.0, 10.0, 0.0, 20.0), true))])
            .unwrap();
        assert!(!step.is_empty());
        let boxed = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        };
        let union = Geom::Bool {
            op: BoolOp::Union,
            groups: vec![
                vec![geom::Operand {
                    geom: Geom::nurbs(nurbs_loft(10.0, 10.0, 0.0, 20.0), true),
                    m: ID,
                }],
                vec![geom::Operand { geom: boxed, m: ID }],
            ],
        };
        let out = k.mesh(&union).unwrap();
        assert_eq!(out.solids, 1);
        // 聯集至少包含整個圓柱
        assert!(out.mesh.volume > 6000.0, "volume={}", out.mesh.volume);
    }
}
