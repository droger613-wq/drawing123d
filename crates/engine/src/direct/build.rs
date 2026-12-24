//! 由 `Geom` 建立 OCCT 形體（含快取、布林）、視圖投影與 123dx 匯入。

use super::*;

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

    pub(super) fn cache_shape(&mut self, key: String, s: Shape) {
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

    pub(super) fn load_assembly_protos(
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

    pub(super) fn build_geom(&mut self, geom: &Geom) -> Result<Shape, String> {
        self.build_geom_degrade(geom, false)
    }

    /// `degrade`：內螺紋牙溝刀具（Thread profile=2/3）退回底孔圓柱；
    /// 差集切削失敗時自動重試。
    pub(super) fn build_geom_degrade(&mut self, geom: &Geom, degrade: bool) -> Result<Shape, String> {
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
                outward,
                ..
            } => self
                .build_geom_degrade(base, degrade)?
                .face_extrude(*face, *dist, *draft, *outward)?,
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
                let mut loops = encode_loops(&profile.entities);
                let axis = snap_loops_to_axis(&mut loops, axis);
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

    pub(super) fn build_bool_geom(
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
