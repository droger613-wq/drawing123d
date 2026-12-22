//! Drawing123D 幾何引擎。指令（回應格式在各函式說明）：
//!   2＝建形體並網格化；3＝匯出 STEP；4＝匯出 STL 用的三角形；5＝草圖區域；6＝面邊界投影。
//! 每個要求開頭是匯入檔／網格資料：u32 n，n×(hash 字串、u32 長度、內容)。
//! 引擎沒有某個匯入檔時回傳錯誤 "NEED_BLOB <hash>"，畫面端附上資料重送。
pub mod anim_export;
pub mod direct;
mod bezier_solid;
mod mesh_bool;
pub mod mesh_convert;
mod mesh_hint;
mod wire;
#[cfg(not(target_arch = "wasm32"))]
mod worker_guard;

use cadrum::d123::Shape;
use std::collections::HashMap;
use web_time::Instant;
use wire::{Kind, Node, Reader};

pub const CMD_MESH: u32 = 2;
pub const CMD_STEP: u32 = 3;
pub const CMD_STL: u32 = 4;
pub const CMD_REGIONS: u32 = 5;
pub const CMD_PROJECT: u32 = 6;
pub const CMD_MESH_TO_STEP: u32 = 7;
pub const CMD_STEP_ASSEMBLY: u32 = 8;
pub const CMD_MESH_BOOL: u32 = 9;
pub const CMD_MESH_REPAIR: u32 = 10;

/// WASM 啟動時必須在首次呼叫 OCCT 前執行一次，初始化 cadrum 的 C++ 靜態建構子。
#[cfg(target_arch = "wasm32")]
pub fn init_wasm() {
    cadrum::__anchor_wasi_stub();
    unsafe extern "C" {
        fn __wasm_call_ctors();
    }
    unsafe { __wasm_call_ctors() };
}

/// 和 V15 kernel.ts 相同：面數超過這個值就用粗略外框、由網格算體積
pub(crate) const HEAVY_FACES: u32 = 300;
pub(crate) const CACHE_LIMIT: usize = 400;

#[derive(Default)]
pub struct Engine {
    shapes: HashMap<String, (Shape, u64)>,
    tick: u64,
    blobs: HashMap<String, Vec<u8>>,
}

impl Engine {
    pub fn handle(&mut self, cmd: u32, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut r = Reader(payload);
        for _ in 0..r.u32()? {
            let hash = r.str()?.to_owned();
            let n = r.u32()? as usize;
            self.blobs.insert(hash, r.bytes(n)?.to_vec());
        }
        match cmd {
            CMD_MESH => {
                let node = Node::read(&mut r, 0)?;
                self.mesh(&node)
            }
            CMD_STEP => {
                let items = self.items(&mut r)?;
                step(&items)
            }
            CMD_STL => {
                let linear = r.f64()?;
                let items = self.items(&mut r)?;
                stl(&items, linear)
            }
            CMD_REGIONS => {
                // 要求：u32 n、f64×n 輪廓；回應：f64 陣列
                let data = Shape::regions(&r.vec_f64()?)?;
                Ok(f64_bytes(&data))
            }
            CMD_PROJECT => {
                // 要求：節點、u32 面、f64×16 矩陣；回應：f64 陣列
                let node = Node::read(&mut r, 0)?;
                let face = r.u32()?;
                let m = r.matrix()?;
                Ok(f64_bytes(&self.build(&node)?.project(face, &m)?))
            }
            CMD_MESH_TO_STEP => {
                // 要求：網格 hash（字串）、u8 mode；回應格式見 mesh_to_step
                let hash = r.str()?.to_owned();
                let mode = u32::from(r.u8()?);
                let data = self.blobs.get(&hash).ok_or_else(|| format!("NEED_BLOB {hash}"))?.clone();
                let out = mesh_to_step(&data, mode);
                self.blobs.remove(&hash);
                out
            }
            CMD_STEP_ASSEMBLY => {
                // 要求：STEP hash（字串）；回應：u32 原型數、u32 實例數、每筆 (u32 proto_id, f64×16 m, u32 has_color, f32×3 rgb)
                let hash = r.str()?.to_owned();
                self.step_assembly(&hash)
            }
            CMD_MESH_BOOL => self.cmd_mesh_bool(&mut r),
            CMD_MESH_REPAIR => {
                let hash = r.str()?.to_owned();
                let data = self.blobs.get(&hash).ok_or_else(|| format!("NEED_BLOB {hash}"))?;
                let (positions, indices, filled) = parse_mesh(data)?;
                let use_idx = if filled.is_empty() { &indices } else { &filled };
                let (pos, idx, vol) = mesh_bool::mesh_repair(&positions, use_idx)?;
                Ok(pack_mesh_bool(&pos, &idx, vol))
            }
            _ => Err(format!("未知的指令 {cmd}")),
        }
    }

    /// u32 n，n×(f64×16 世界矩陣、節點)
    fn items(&mut self, r: &mut Reader) -> Result<Vec<Shape>, String> {
        let n = r.u32()?;
        let mut out = Vec::new();
        for _ in 0..n {
            let m = r.matrix()?;
            let node = Node::read(r, 0)?;
            out.push(self.build(&node)?.transform(&m)?);
        }
        if out.is_empty() {
            return Err("沒有可匯出的物體".into());
        }
        Ok(out)
    }

    fn cache_shape(&mut self, key: String, s: Shape) {
        if self.shapes.len() >= CACHE_LIMIT {
            if let Some(oldest) = self.shapes.iter().min_by_key(|(_, (_, u))| *u).map(|(k, _)| k.clone()) {
                self.shapes.remove(&oldest);
            }
        }
        self.tick += 1;
        self.shapes.insert(key, (s, self.tick));
    }

    fn load_assembly_protos(&mut self, hash: &str) -> Result<(Vec<Shape>, Vec<cadrum::d123::AssemblyInstance>), String> {
        let data = self.blobs.get(hash).ok_or_else(|| format!("NEED_BLOB {hash}"))?.clone();
        let (protos, instances) = Shape::read_step_assembly(&data)
            .map_err(|e| format!("無法讀取這個 STEP 檔（格式不正確或已損壞）：{e}"))?;
        for (i, p) in protos.iter().enumerate() {
            self.cache_shape(format!("step({hash}#p{i})"), p.clone());
        }
        if protos.len() < CACHE_LIMIT {
            self.blobs.remove(hash);
        }
        Ok((protos, instances))
    }

    fn cmd_mesh_bool(&mut self, r: &mut Reader) -> Result<Vec<u8>, String> {
        let op = r.u8()?;
        let ng = r.u32()? as usize;
        let mut groups = Vec::with_capacity(ng);
        for _ in 0..ng {
            let no = r.u32()? as usize;
            let mut grp = Vec::with_capacity(no);
            for _ in 0..no {
                let m = r.matrix()?;
                let kind = r.u8()?;
                let man = if kind == 0 {
                    let hash = r.str()?.to_owned();
                    let data = self.blobs.get(&hash).ok_or_else(|| format!("NEED_BLOB {hash}"))?;
                    let (positions, indices, filled) = parse_mesh(data)?;
                    let use_idx = if filled.is_empty() { &indices } else { &filled };
                    mesh_bool::manifold_from_mesh(&positions, use_idx, &m)?
                } else {
                    let node = Node::read(r, 0)?;
                    let shape = self.build(&node)?;
                    let heavy = shape.face_count() > HEAVY_FACES;
                    let b = shape.bbox(!heavy).ok_or("無法計算外框")?;
                    let diag = (0..3).map(|c| (b[c + 3] - b[c]).powi(2)).sum::<f64>().sqrt();
                    let linear = (diag * 0.0015).clamp(0.005, 0.2);
                    let dm = shape.mesh(linear, 0.2, false)?;
                    mesh_bool::manifold_from_mesh(&dm.positions, &dm.indices, &m)?
                };
                grp.push(man);
            }
            groups.push(grp);
        }
        let (pos, idx, vol) = mesh_bool::mesh_boolean(op, &groups)?;
        Ok(pack_mesh_bool(&pos, &idx, vol))
    }

    fn step_assembly(&mut self, hash: &str) -> Result<Vec<u8>, String> {
        let (protos, instances) = self.load_assembly_protos(hash)?;
        let mut out = Vec::with_capacity(8 + instances.len() * 148);
        put_u32(&mut out, protos.len() as u32);
        put_u32(&mut out, instances.len() as u32);
        for inst in instances {
            put_u32(&mut out, inst.proto_id);
            for v in inst.matrix {
                out.extend_from_slice(&v.to_le_bytes());
            }
            match inst.color {
                Some([r, g, b]) => {
                    put_u32(&mut out, 1);
                    put_f32s(&mut out, &[r, g, b]);
                }
                None => {
                    put_u32(&mut out, 0);
                    put_f32s(&mut out, &[0.0, 0.0, 0.0]);
                }
            }
        }
        Ok(out)
    }

    fn build(&mut self, node: &Node) -> Result<Shape, String> {
        self.build_degrade(node, false)
    }

    /// `degrade`：內螺紋牙溝刀具（Thread profile=2/3）退回底孔圓柱。
    /// 差集切削失敗且刀具含牙溝時自動以 degrade 重試一次（見 Bool 分支），
    /// 牙型切不動至少留下底孔，不讓宿主整顆消失。快取鍵加後綴區分。
    fn build_degrade(&mut self, node: &Node, degrade: bool) -> Result<Shape, String> {
        let key = if degrade { format!("{}#tap", node.key) } else { node.key.clone() };
        if let Some((s, used)) = self.shapes.get_mut(&key) {
            self.tick += 1;
            *used = self.tick;
            return Ok(s.clone());
        }
        let s = match &node.kind {
            Kind::Prim { kind, params } => {
                if degrade && *kind == 9 && matches!(params.get(4), Some(&2.0) | Some(&3.0)) {
                    prim(2, &[params[0] / 2.0 - params[3], params[2]])?
                } else {
                    prim(*kind, params)?
                }
            }
            Kind::Step { hash } => {
                let data = self.blobs.get(hash).ok_or_else(|| format!("NEED_BLOB {hash}"))?;
                let s = Shape::read_step(data).map_err(|e| format!("無法讀取這個 STEP 檔（格式不正確或已損壞）：{e}"))?;
                self.blobs.remove(hash); // 形體已快取；快取清掉後會再向畫面端要
                s
            }
            Kind::Bool { op, groups } => {
                match self.build_bool(*op, groups, degrade) {
                    Ok(s) => s,
                    // 牙型切削失敗退回底孔重試（只退這棵子樹的牙溝刀具）
                    Err(e) if *op == 1 && !degrade
                        && groups.iter().flatten().any(|(_, n)| node_has_internal_thread(n)) =>
                    {
                        let _ = e;
                        self.build_bool(*op, groups, true)?
                    }
                    Err(e) => return Err(e),
                }
            }
            Kind::Extrude { profile, dist, draft } => Shape::extrude(&profile.loops, profile.point, *dist, *draft)?,
            Kind::Revolve { profile, axis, angle } => Shape::revolve(&profile.loops, profile.point, axis, *angle)?,
            Kind::FaceExtrude { base, face, dist, draft } => self.build_degrade(base, degrade)?.face_extrude(*face, *dist, *draft)?,
            Kind::Blend { base, edges, value, chamfer } => self.build_degrade(base, degrade)?.blend(edges, *value, *chamfer)?,
            Kind::Shell { base, faces, t, dir } => self.build_degrade(base, degrade)?.shell(faces, *t, u32::from(*dir))?,
            Kind::Mesh { hash, merge } => {
                let data = self.blobs.get(hash).ok_or_else(|| format!("NEED_BLOB {hash}"))?;
                let s = mesh_solid(data, u32::from(*merge))?.0;
                self.blobs.remove(hash);
                s
            }
            Kind::Text { z, height, data } => Shape::text(data, *z, *height)?,
            Kind::EdgeTweak { base, edges, points, delta } => self.build_degrade(base, degrade)?.edge_tweak(edges, points, *delta)?,
            Kind::Rebuild { m, kind, data } => Shape::rebuild(u32::from(*kind), data)?.transform(m)?,
            Kind::StepPart { hash, part } => {
                let (protos, _) = self.load_assembly_protos(hash)?;
                protos.get(*part as usize).cloned().ok_or_else(|| "裝配體零件編號超出範圍".to_owned())?
            }
        };
        self.cache_shape(key, s.clone());
        Ok(s)
    }

    fn build_bool(&mut self, op: u8, groups: &[Vec<([f64; 16], Node)>], degrade: bool) -> Result<Shape, String> {
        // 每組先逐支聯集再布林（比照 direct 路徑）：多刀具 compound
        // 一次切在刀具重疊／共面時拓撲與先聯集不同且不報錯，不作
        // 常規路徑。例外同 direct：含內螺紋牙溝刀具的差集逐支聯集
        // 失敗時，在退回底孔圓柱前先以 compound 刀具重試一次；
        // 牙型超過 40 圈時分段（每段 32 圈、恰好相接不重疊）
        // 逐支單刀切，不聯集同軸刀具、不用 compound，也不靠
        // 單支長牙刀一次成功（100 圈多切量曾為 0：prim 60 圈
        // 上限靜默退底孔）。段重疊或同軸底孔圓柱全長切會讓刀
        // 具面與已切出的孔壁重合，OCCT 共面布林回傳損壞實體
        // （100 圈實測多切 189332mm³，遠超刀具與宿主重疊上限
        // π·3²·100≈2827）：底孔圓柱只切牙刀末端之後（見
        // node_shifted_tap），結果再驗證移除量不超過刀具與宿
        // 主外框交集體積和，不合理換 compound／聯集退路；其
        // 餘布林不走此路。比照 direct::build_bool_geom。
        let thread_cutter = op == 1
            && !degrade
            && groups
                .iter()
                .skip(1)
                .flatten()
                .any(|(_, n)| node_has_internal_thread(n));
        let thread_turns = groups
            .iter()
            .skip(1)
            .flatten()
            .map(|(_, n)| node_internal_thread_turns(n))
            .fold(0.0, f64::max);
        let long_thread = thread_cutter && thread_turns > 40.0;
        let mut built: Vec<Vec<Shape>> = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            // 本組可分段的長牙刀（矩陣、小徑半徑、牙長），供同軸
            // 底孔補切圓柱比對平移用
            let threads: Vec<([f64; 16], f64, f64)> = if long_thread && gi > 0 {
                g.iter()
                    .filter_map(|(m, n)| node_long_thread_info(n).map(|(r, h)| (*m, r, h)))
                    .collect()
            } else {
                Vec::new()
            };
            let mut parts = Vec::new();
            for (m, child) in g {
                let segments = if long_thread && gi > 0 {
                    node_thread_cutter_segments(child, m)
                } else {
                    None
                };
                match segments {
                    Some(segs) => {
                        for (node, sm) in &segs {
                            parts.push(self.build_degrade(node, degrade)?.transform(sm)?);
                        }
                    }
                    None => match node_shifted_tap(child, m, &threads) {
                        // 底孔補切全在牙長內：牙刀芯部已涵蓋，略過
                        Some(None) => {}
                        Some(Some((node, sm))) => {
                            parts.push(self.build_degrade(&node, degrade)?.transform(&sm)?);
                        }
                        None => {
                            parts.push(self.build_degrade(child, degrade)?.transform(m)?);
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
            for s in it {
                acc = acc.boolean(0, s)?;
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
                        acc = acc.boolean(u32::from(op), part)?;
                    }
                } else {
                    let tool = if mode == 1 && parts.len() > 1 {
                        Shape::compound(parts)
                    } else {
                        fuse_all(parts)?
                    };
                    acc = acc.boolean(u32::from(op), &tool)?;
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
        // 長牙結果體積驗證（比照 direct）：移除量不可超過各刀具
        // 與宿主外框交集的體積和，擋下不報錯的共面布林損壞。
        // 算不出界限就不驗證，維持原行為。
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

    /// 回應：u32×8（頂點數、索引數、面數、邊線浮點數、邊數、實體數、壞面數、補好的面數）、
    /// f64×9（體積、外框 min/max、建形體秒、網格秒）、positions f32、normals f32、indices u32、
    /// faces u32×2（起始三角形、數量）、edges f32、edgeRanges u32×2（起始線段、數量）
    fn mesh(&mut self, node: &Node) -> Result<Vec<u8>, String> {
        let t = Instant::now();
        let shape = self.build(node)?;
        let build_sec = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let fc = shape.face_count();
        let heavy = fc > HEAVY_FACES;
        let b = shape.bbox(!heavy).ok_or("無法計算外框")?;
        let (mut lo, mut hi) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let diag = (0..3).map(|c| (hi[c] - lo[c]).powi(2)).sum::<f64>().sqrt();
        // 顯示網格分級：一般零件維持細緻；大型／超大型模型放寬撓度與角度偏差以縮短首次顯示時間
        let (linear, angular, check_planes) = if fc <= HEAVY_FACES {
            ((diag * 0.0015).clamp(0.005, 0.5), 0.25, true)
        } else if fc <= 2000 {
            ((diag * 0.0025).clamp(0.01, 1.0), 0.35, false)
        } else {
            ((diag * 0.004).clamp(0.02, 2.0), 0.5, false)
        };
        let m = shape.mesh(linear, angular, check_planes)?;
        if heavy && !m.positions.is_empty() {
            // 由網格算外框與體積（和 V15 相同）；全壞面無頂點時保留原本的粗略外框，避免傳出 ±Infinity
            lo = [f64::INFINITY; 3];
            hi = [f64::NEG_INFINITY; 3];
        }
        // 精確外框對非等比縮放的曲面可能偏小（OCCT 8）；網格頂點在曲面上，超出誤差範圍時以網格補足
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
        let mesh_sec = t.elapsed().as_secs_f64();

        let mut out = Vec::with_capacity(104 + (m.positions.len() * 2 + m.indices.len() + m.edge_points.len() + m.face_tris.len() * 2 + m.edge_segs.len() * 2) * 4);
        for v in [m.positions.len() / 3, m.indices.len(), m.face_tris.len(), m.edge_points.len(), m.edge_segs.len(), shape.solid_count() as usize, m.bad_faces as usize, m.repaired_faces as usize] {
            put_u32(&mut out, v as u32);
        }
        for v in [volume, lo[0], lo[1], lo[2], hi[0], hi[1], hi[2], build_sec, mesh_sec] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        put_f32s(&mut out, &m.positions);
        put_f32s(&mut out, &m.normals);
        m.indices.iter().for_each(|&v| put_u32(&mut out, v));
        put_ranges(&mut out, &m.face_tris);
        put_f32s(&mut out, &m.edge_points);
        put_ranges(&mut out, &m.edge_segs);
        Ok(out)
    }
}

/// 尺寸都要大於 0（訊息同 V15）
fn positive(values: &[f64], names: &[&str]) -> Result<(), String> {
    match values.iter().zip(names).find(|&(&v, _)| v <= 0.0) {
        Some((_, name)) => Err(format!("尺寸「{name}」必須大於 0")),
        None => Ok(()),
    }
}

/// 子樹裡有沒有內螺紋牙溝刀具（Thread prim profile=2）。
fn node_has_internal_thread(node: &Node) -> bool {
    match &node.kind {
        Kind::Prim { kind, params } => *kind == 9 && matches!(params.get(4), Some(&2.0) | Some(&3.0)),
        Kind::Bool { groups, .. } => groups.iter().flatten().any(|(_, n)| node_has_internal_thread(n)),
        Kind::FaceExtrude { base, .. }
        | Kind::Blend { base, .. }
        | Kind::Shell { base, .. }
        | Kind::EdgeTweak { base, .. } => node_has_internal_thread(base),
        _ => false,
    }
}

/// 子樹裡內螺紋牙溝刀具的最大圈數（h / pitch；參數順序
/// d, pitch, h, clearance, profile, hand, leadIn；沒有牙刀回 0）。
fn node_internal_thread_turns(node: &Node) -> f64 {
    match &node.kind {
        Kind::Prim { kind, params } if *kind == 9 && matches!(params.get(4), Some(&2.0) | Some(&3.0)) => {
            let pitch = params.get(1).copied().unwrap_or(0.0);
            let h = params.get(2).copied().unwrap_or(0.0);
            if pitch > 0.0 && h > 0.0 { h / pitch } else { 0.0 }
        }
        Kind::Bool { groups, .. } => groups
            .iter()
            .flatten()
            .map(|(_, n)| node_internal_thread_turns(n))
            .fold(0.0, f64::max),
        Kind::FaceExtrude { base, .. }
        | Kind::Blend { base, .. }
        | Kind::Shell { base, .. }
        | Kind::EdgeTweak { base, .. } => node_internal_thread_turns(base),
        _ => 0.0,
    }
}

/// 可分段的長牙刀資訊（比照 direct::long_thread_info）：頂層
/// 內螺紋 prim（kind=9、profile=2/3，參數 d, pitch, h, clearance,
/// …）圈數 > 40 時回傳（小徑半徑, 牙長），否則 None。
fn node_long_thread_info(node: &Node) -> Option<(f64, f64)> {
    let Kind::Prim { kind, params } = &node.kind else { return None };
    if *kind != 9 || !matches!(params.get(4), Some(&2.0) | Some(&3.0)) {
        return None;
    }
    let pitch = params.get(1).copied().unwrap_or(0.0);
    let h = params.get(2).copied().unwrap_or(0.0);
    let minor_r = params.first().copied().unwrap_or(0.0) / 2.0
        - params.get(3).copied().unwrap_or(0.0);
    (pitch > 0.0 && h > 40.0 * pitch).then_some((minor_r, h))
}

/// 同軸底孔補切圓柱平移（比照 direct::shifted_tap）：與某支長
/// 牙刀同矩陣、半徑＝小徑半徑的圓柱（kind=2，參數 r, h）只保
/// 留牙刀末端之後的部份，幾何等價但圓柱面不再與牙刀芯部孔壁
/// 全長重合。全在牙長內回 Some(None) 整支略過；不是這種圓柱
/// 回 None 維持原樣。平移後節點換新快取鍵，避免與原圓柱混淆。
fn node_shifted_tap(
    node: &Node,
    m: &[f64; 16],
    threads: &[([f64; 16], f64, f64)],
) -> Option<Option<(Node, [f64; 16])>> {
    let Kind::Prim { kind, params } = &node.kind else { return None };
    if *kind != 2 {
        return None;
    }
    let r = params.first().copied()?;
    let h = params.get(1).copied()?;
    let &(_, _, thread_h) = threads.iter().find(|(tm, minor_r, _)| {
        (r - minor_r).abs() < 1e-6 && tm.iter().zip(m.iter()).all(|(a, b)| (a - b).abs() < 1e-9)
    })?;
    if h <= thread_h + 1e-9 {
        return Some(None);
    }
    let mut sm = *m;
    sm[12] += thread_h * m[8];
    sm[13] += thread_h * m[9];
    sm[14] += thread_h * m[10];
    Some(Some((
        Node {
            key: format!("{}#taprest", node.key),
            kind: Kind::Prim { kind: *kind, params: vec![r, h - thread_h] },
        },
        sm,
    )))
}

/// kind 與參數順序見 cadrum/src/d123.cpp；檢查條件和 V15 makePrim 相同
/// 長牙型刀具分段（比照 direct::thread_cutter_segments）：頂層
/// 內螺紋 prim（kind=9、profile=2/3，參數 d, pitch, h, …）圈數
/// > 40 時切成每段 32 圈、恰好相接不重疊（重疊段螺旋面與孔
/// 壁重合會損壞布林）；段界偏移為整數螺距，牙溝相位連續。
/// 段矩陣＝原矩陣∘沿刀具局部 +Z 平移。
fn node_thread_cutter_segments(node: &Node, m: &[f64; 16]) -> Option<Vec<(Node, [f64; 16])>> {
    let Kind::Prim { kind, params } = &node.kind else { return None };
    if *kind != 9 || !matches!(params.get(4), Some(&2.0) | Some(&3.0)) {
        return None;
    }
    let pitch = params.get(1).copied().unwrap_or(0.0);
    let h = params.get(2).copied().unwrap_or(0.0);
    if pitch <= 0.0 || h <= 40.0 * pitch {
        return None;
    }
    let seg = 32.0 * pitch;
    let mut out = Vec::new();
    let mut offset = 0.0;
    while offset < h - 1e-9 {
        let len = seg.min(h - offset);
        let mut p = params.clone();
        p[2] = len;
        let mut sm = *m;
        sm[12] += offset * m[8];
        sm[13] += offset * m[9];
        sm[14] += offset * m[10];
        out.push((
            Node {
                key: format!("{}#seg{}", node.key, out.len()),
                kind: Kind::Prim { kind: *kind, params: p },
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

pub(crate) fn prim(kind: u8, p: &[f64]) -> Result<Shape, String> {
    let need = [3, 1, 2, 3, 2, 3, 3, 3, 1, 7];
    if need.get(kind as usize) != Some(&p.len()) || p.iter().any(|v| !v.is_finite()) {
        return Err("形體參數不正確".into());
    }
    let mut p = p.to_vec();
    match kind {
        3 => {
            p[0] = p[0].max(0.0);
            p[1] = p[1].max(0.0);
            positive(&p[2..3], &["高"])?;
            if p[0] <= 0.0 && p[1] <= 0.0 {
                return Err("圓錐的底半徑與頂半徑不可同時為 0".into());
            }
        }
        6 | 7 => {
            p[0] = (p[0] + 0.5).floor();
            if !(3.0..=64.0).contains(&p[0]) {
                return Err("邊數必須介於 3 到 64".into());
            }
            positive(&p[1..3], &["半徑", "高"])?;
        }
        // 螺紋 d, pitch, h, clearance, profile, hand, leadIn：完整檢查（含訊息）在畫面端 validateThreadParams
        // profile=2/3 是內螺紋牙溝刀具（螺紋孔真牙型，2 三角／3 梯形）：d=公稱徑、clearance=牙高，
        // 小徑半徑 = d/2 − clearance；參數不合或掃掠失敗時退回底孔圓柱，
        // 不讓整顆宿主消失（退回條件與提示在 doc/session 層先擋一輪）。
        // 圈數上限 240 須涵蓋 doc 的 MAX_THREAD_TURNS=160＋margin／螺距：
        // 舊上限 60 會把 100 圈牙刀靜默退成底孔圓柱（多切量 0），
        // 長牙差集另由 build_bool 分段逐支切，不靠單支長刀一次成功。
        9 if p[4] == 2.0 || p[4] == 3.0 => {
            let minor_r = p[0] / 2.0 - p[3];
            let valid = p[0] > 0.0 && p[1] > 0.0 && p[2] > 0.0 && p[3] > 0.01
                && p[3] <= 0.7 * p[1] && p[2] / p[1] <= 240.0 && minor_r > 0.1
                && p[1] <= minor_r * 2.0;
            if valid {
                return Shape::prim(9, &p).or_else(|_| Shape::prim(2, &[minor_r, p[2]]));
            }
            if minor_r > 0.0 && p[2] > 0.0 {
                return Shape::prim(2, &[minor_r, p[2]]);
            }
            return Err("螺紋參數不正確".into());
        }
        9 => {
            let depth = if p[4] == 1.0 { 0.5 } else { 0.6134 } * p[1];
            if p[0] <= 0.0 || p[1] <= 0.0 || p[2] <= 0.0 || p[2] / p[1] > 60.0 || p[0] / 2.0 - p[3] - depth <= 0.1 {
                return Err("螺紋參數不正確".into());
            }
        }
        _ => {
            let names: &[&str] = match kind {
                0 => &["寬", "深", "高"],
                1 | 8 => &["半徑"],
                2 => &["半徑", "高"],
                4 => &["環半徑", "管半徑"],
                _ => &["長", "寬", "高"],
            };
            positive(&p, names)?;
            if kind == 4 && p[1] >= p[0] {
                return Err("圓環的管半徑必須小於環半徑".into());
            }
        }
    }
    Shape::prim(u32::from(kind), &p)
}

/// 回應：u32 n、u32×n（每個物件的實體數）、STEP 文字
fn step(items: &[Shape]) -> Result<Vec<u8>, String> {
    let all;
    let shape = if items.len() == 1 {
        &items[0]
    } else {
        all = Shape::compound(items);
        &all
    };
    let mut out = Vec::new();
    put_u32(&mut out, items.len() as u32);
    for s in items {
        put_u32(&mut out, s.solid_count());
    }
    out.extend_from_slice(&shape.write_step()?);
    Ok(out)
}

/// 回應：u32 三角形數、u32 壞面數、f32×9×三角形數
fn stl(items: &[Shape], linear: f64) -> Result<Vec<u8>, String> {
    let (mut tris, mut bad) = (Vec::<f32>::new(), 0);
    for s in items {
        let m = s.mesh(linear, 0.2, s.face_count() <= HEAVY_FACES)?;
        bad += m.bad_faces;
        for &i in &m.indices {
            let k = i as usize * 3;
            tris.extend_from_slice(&m.positions[k..k + 3]);
        }
    }
    let mut out = Vec::with_capacity(8 + tris.len() * 4);
    put_u32(&mut out, (tris.len() / 9) as u32);
    put_u32(&mut out, bad);
    put_f32s(&mut out, &tris);
    Ok(out)
}

/// 網格資料：u32 頂點數、索引數、補洞後索引數、f32×3×頂點數、u32×索引數、u32×補洞後索引數
type MeshArrays = (Vec<f32>, Vec<u32>, Vec<u32>);

fn parse_mesh(data: &[u8]) -> Result<MeshArrays, String> {
    let mut r = Reader(data);
    let (nv, ni, nf) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
    let words = |r: &mut Reader, n: usize| -> Result<Vec<[u8; 4]>, String> {
        Ok(r.bytes(n.checked_mul(4).ok_or("網格資料不正確")?)?.chunks_exact(4).map(|c| c.try_into().unwrap()).collect())
    };
    let positions: Vec<f32> = words(&mut r, nv.checked_mul(3).ok_or("網格資料不正確")?)?.into_iter().map(f32::from_le_bytes).collect();
    let indices: Vec<u32> = words(&mut r, ni)?.into_iter().map(u32::from_le_bytes).collect();
    let filled: Vec<u32> = words(&mut r, nf)?.into_iter().map(u32::from_le_bytes).collect();
    Ok((positions, indices, filled))
}

/// mode：0＝保留三角面、1＝合併共面、2＝再還原圓柱（圓角、孔）
fn mesh_solid(data: &[u8], mode: u32) -> Result<(Shape, u32, u32), String> {
    let (positions, indices, filled) = parse_mesh(data)?;
    Shape::mesh_solid(&positions, &indices, &filled, mode)
}

/// 網格直接轉成 STEP。回應：u32 面數、實體數、還原的平面數、還原的圓柱數，f64 網格體積，STEP 文字
fn mesh_to_step(data: &[u8], mode: u32) -> Result<Vec<u8>, String> {
    let (positions, indices, filled) = parse_mesh(data)?;
    let (shape, planes, cylinders) = Shape::mesh_solid(&positions, &indices, &filled, mode)?;
    let volume = mesh_volume(&positions, if filled.is_empty() { &indices } else { &filled });
    let mut out = Vec::new();
    for v in [shape.face_count(), shape.solid_count(), planes, cylinders] {
        put_u32(&mut out, v);
    }
    out.extend_from_slice(&volume.to_le_bytes());
    out.extend_from_slice(&shape.write_step()?);
    Ok(out)
}

fn f64_bytes(data: &[f64]) -> Vec<u8> {
    data.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub(crate) fn mesh_volume(positions: &[f32], indices: &[u32]) -> f64 {
    let at = |i: u32| {
        let k = i as usize * 3;
        [positions[k] as f64, positions[k + 1] as f64, positions[k + 2] as f64]
    };
    let sum: f64 = indices
        .chunks_exact(3)
        .map(|t| {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    sum.abs() / 6.0
}

fn pack_mesh_bool(positions: &[f32], indices: &[u32], volume: f64) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + (positions.len() + indices.len()) * 4);
    put_u32(&mut out, (positions.len() / 3) as u32);
    put_u32(&mut out, indices.len() as u32);
    out.extend_from_slice(&volume.to_le_bytes());
    put_f32s(&mut out, positions);
    indices.iter().for_each(|&v| put_u32(&mut out, v));
    out
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f32s(out: &mut Vec<u8>, a: &[f32]) {
    a.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
}
fn put_ranges(out: &mut Vec<u8>, counts: &[u32]) {
    let mut start = 0;
    for &n in counts {
        put_u32(out, start);
        put_u32(out, n);
        start += n;
    }
}


