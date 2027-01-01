//! `GeometryKernel` 的 OCCT／manifold 實作。

use super::*;

pub(super) fn counts_to_ranges(counts: &[u32]) -> Vec<FaceRange> {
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

    fn mesh_to_step_hinted(&mut self, mesh: &WeldedMesh, mode: u32) -> Result<(MeshToStepResult, u32), String> {
        self.mesh_to_step_hinted_with(mesh, mode, true)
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
            if geom::sketch::in_hollow(entities, [x, y]) {
                continue;
            }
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
