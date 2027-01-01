//! 草圖特徵（擠出／旋轉／文字／面）與修飾指令執行。
use doc::{SceneNode, mat_to_t};
use geom::sketch::sorted_unique_u32;
use geom::{BoolOp, Geom, ProfileRef, Transform, hash_text};
use glam::{DQuat, DVec3};
use crate::command::*;
use crate::Session;
use super::helpers::{commit_sketch_feature_solid, apply_solid_feature};

impl Session {
    // 特徵按 arm 分組；擠出的幾何建構（含 embed 調整）與提交分開，
    // history.push 留在提交段，建構失敗不進 Undo 歷程。
    pub(crate) fn exec_feature(&mut self, cmd: Command) -> Result<String, String> {
        if let Command::ExtrudeLines { sketch_id, lines, connected, dist } = &cmd {
            return self.exec_extrude_lines(sketch_id, lines, *connected, *dist);
        }
        if matches!(
            cmd,
            Command::ExtrudeSketch { .. }
        ) {
            return self.exec_feature_extrude(cmd);
        }
        if matches!(
            cmd,
            Command::RevolveSketch { .. }
        ) {
            return self.exec_feature_revolve(cmd);
        }
        if matches!(
            cmd,
            Command::TextExtrude { .. }
        ) {
            return self.exec_feature_text(cmd);
        }
        if matches!(
            cmd,
            Command::FaceExtrude { .. }
        ) {
            return self.exec_feature_face_extrude(cmd);
        }
        if matches!(
            cmd,
            Command::Fillet { .. } |
            Command::Chamfer { .. }
        ) {
            return self.exec_feature_edge_round(cmd);
        }
        if matches!(
            cmd,
            Command::Shell { .. } |
            Command::EdgeTweak { .. }
        ) {
            return self.exec_feature_shell_edge(cmd);
        }
        if matches!(
            cmd,
            Command::AddAnnotation { .. } |
            Command::RemoveAnnotation { .. } |
            Command::ClearAnnotations |
            Command::ClearConstruct |
            Command::AddNurbs { .. } |
            Command::SetNurbs { .. }
        ) {
            return self.exec_feature_annotation_nurbs(cmd);
        }
        unreachable!("exec_feature 只接受分派給它的指令")
    }

    fn exec_feature_extrude(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::ExtrudeSketch {
                sketch_id,
                point,
                dist,
                draft,
                mode,
                through,
            } => {
                if !dist.is_finite() || dist.abs() < 1e-6 {
                    return Err("擠出距離不可為 0".into());
                }
                if !draft.is_finite() || draft.abs() >= 89.0 {
                    return Err("拔模角度必須介於 -89° 到 89° 之間".into());
                }
                let (entities, face, host_id, world_t) = match self.doc.find(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => {
                        let w = self.doc.world_of(&sketch_id).ok_or("無法計算草圖座標")?;
                        (
                            sk.profile_at(point),
                            sk.face_contours.clone(),
                            sk.host_id.clone(),
                            mat_to_t(w),
                        )
                    }
                    _ => return Err("找不到指定的草圖".into()),
                };
                if entities.is_empty() {
                    return Err("草圖內沒有可擠出的圖元".into());
                }
                let (geom, world_t) = self.extrude_sketch_geom(
                    entities,
                    face,
                    host_id.as_deref(),
                    world_t,
                    point,
                    dist,
                    draft,
                    mode,
                );
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                let (res_id, eff_op) = commit_sketch_feature_solid(
                    &mut next_doc,
                    geom.clone(),
                    world_t.clone(),
                    host_id.as_deref(),
                    mode,
                    dist,
                    "擠出",
                    "panel.node.extrude",
                )?;
                let through = if eff_op == Some(BoolOp::Cut) { through } else { Vec::new() };
                for id in &through {
                    next_doc.cut_solid(id, &geom, &world_t)?;
                }
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![res_id];
                self.dirty = true;
                Ok(match eff_op {
                    Some(op) if !through.is_empty() => {
                        format!("擠出完成（{}，共 {} 個實體）", op.display_name(), through.len() + 1)
                    }
                    Some(op) => format!("擠出完成（{}）", op.display_name()),
                    None => "擠出完成（新建實體）".into(),
                })
            }
            _ => unreachable!("exec_feature 只接受分派給它的指令"),
        }
    }

    fn exec_feature_revolve(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::RevolveSketch {
                sketch_id,
                point,
                axis,
                angle_deg,
                mode,
            } => {
                if !angle_deg.is_finite() || angle_deg.abs() < 1e-6 {
                    return Err("旋轉角度不可為 0".into());
                }
                let dlen =
                    (axis.d[0] * axis.d[0] + axis.d[1] * axis.d[1] + axis.d[2] * axis.d[2]).sqrt();
                if !dlen.is_finite() || dlen < 1e-9 {
                    return Err("旋轉軸方向向量不可為零".into());
                }
                let (entities, host_id, world_t) = match self.doc.find(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => {
                        let w = self.doc.world_of(&sketch_id).ok_or("無法計算草圖座標")?;
                        (sk.profile_at(point), sk.host_id.clone(), mat_to_t(w))
                    }
                    _ => return Err("找不到指定的草圖".into()),
                };
                if entities.is_empty() {
                    return Err("草圖內沒有可旋轉的圖元".into());
                }
                let geom = Geom::Revolve {
                    profile: ProfileRef { entities, point },
                    axis,
                    angle: angle_deg,
                };
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                let (res_id, eff_op) = commit_sketch_feature_solid(
                    &mut next_doc,
                    geom,
                    world_t,
                    host_id.as_deref(),
                    mode,
                    1.0,
                    "旋轉成形",
                    "panel.node.revolve",
                )?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![res_id];
                self.dirty = true;
                Ok(match eff_op {
                    Some(op) => format!("旋轉成形完成（{}）", op.display_name()),
                    None => "旋轉成形完成（新建實體）".into(),
                })
            }
            _ => unreachable!("exec_feature 只接受分派給它的指令"),
        }
    }

    fn exec_feature_text(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::TextExtrude {
                contours,
                t,
                dist,
                embed,
                host_id,
                mode,
            } => {
                if !dist.is_finite() || dist.abs() < 1e-6 {
                    return Err("拉伸距離不可為 0".into());
                }
                if contours.is_empty() {
                    return Err("沒有可拉伸的文字輪廓".into());
                }
                let sig = serde_json::to_string(&contours).unwrap_or_default();
                let geom = Geom::TextExtrude {
                    contours,
                    dist,
                    embed,
                    hash: hash_text(&sig),
                };
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                let (res_id, eff_op) = commit_sketch_feature_solid(
                    &mut next_doc,
                    geom,
                    t,
                    host_id.as_deref(),
                    mode,
                    dist,
                    "拉伸文字",
                    "panel.node.text_solid",
                )?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![res_id];
                self.dirty = true;
                Ok(match eff_op {
                    Some(op) => format!("拉伸文字完成（{}）", op.display_name()),
                    None => "拉伸文字完成（新建實體）".into(),
                })
            }
            _ => unreachable!("exec_feature 只接受分派給它的指令"),
        }
    }

    fn exec_feature_face_extrude(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::FaceExtrude {
                id,
                face,
                dist,
                draft,
                mode,
            } => {
                if !dist.is_finite() || dist.abs() < 1e-6 {
                    return Err("推拉距離不可為 0".into());
                }
                if !draft.is_finite() || draft.abs() >= 89.0 {
                    return Err("拔模角度必須介於 -89° 到 89° 之間".into());
                }
                let (base, world_t, is_top) = match self.doc.find(&id) {
                    Some(SceneNode::Solid(sol)) => {
                        if matches!(sol.geom, Geom::Mesh { .. }) {
                            return Err(
                                "網格物件無法直接推拉面，請先用「修改」→「網格轉實體」".into()
                            );
                        }
                        let w = self.doc.world_of(&id).ok_or("無法計算實體座標")?;
                        (sol.geom.clone(), mat_to_t(w), self.doc.get(&id).is_some())
                    }
                    _ => return Err("找不到可推拉的實體物件".into()),
                };
                if !is_top && mode != FeatureBoolMode::New {
                    return Err("群組中的物體請先解除群組再進行推拉面".into());
                }
                let feat_geom = Geom::FaceExtrude {
                    native_ids: base.is_reordered(),
                    outward: true,
                    base: Box::new(base),
                    face,
                    dist,
                    draft,
                };
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                let host = is_top.then_some(id.as_str());
                let (res_id, eff_op) = commit_sketch_feature_solid(
                    &mut next_doc,
                    feat_geom,
                    world_t,
                    host,
                    mode,
                    dist,
                    "推拉",
                    "panel.node.pushpull_solid",
                )?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![res_id];
                self.dirty = true;
                Ok(match eff_op {
                    Some(op) => format!("推拉面完成（{}）", op.display_name()),
                    None => "推拉面完成（新建實體）".into(),
                })
            }
            _ => unreachable!("exec_feature 只接受分派給它的指令"),
        }
    }

    fn exec_feature_edge_round(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Fillet { id, edges, r } => {
                let edges = sorted_unique_u32(edges);
                if edges.is_empty() {
                    return Err("請先選取要圓角的邊".into());
                }
                if !r.is_finite() || r <= 0.0 {
                    return Err("圓角半徑必須大於 0".into());
                }
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                apply_solid_feature(&mut next_doc, &id, |base| {
                    let native_ids = base.is_reordered();
                    Ok(Geom::Fillet {
                        native_ids,
                        base: Box::new(base),
                        edges,
                        r,
                    })
                })?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![id];
                self.dirty = true;
                Ok("圓角完成".into())
            }
            Command::Chamfer { id, edges, d } => {
                let edges = sorted_unique_u32(edges);
                if edges.is_empty() {
                    return Err("請先選取要倒角的邊".into());
                }
                if !d.is_finite() || d <= 0.0 {
                    return Err("倒角距離必須大於 0".into());
                }
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                apply_solid_feature(&mut next_doc, &id, |base| {
                    let native_ids = base.is_reordered();
                    Ok(Geom::Chamfer {
                        native_ids,
                        base: Box::new(base),
                        edges,
                        d,
                    })
                })?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![id];
                self.dirty = true;
                Ok("倒角完成".into())
            }
            _ => unreachable!("exec_feature 只接受分派給它的指令"),
        }
    }

    fn exec_feature_shell_edge(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Shell { id, faces, t, dir } => {
                if !t.is_finite() || t <= 0.0 {
                    return Err("薄殼厚度必須大於 0".into());
                }
                let faces = sorted_unique_u32(faces);
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                apply_solid_feature(&mut next_doc, &id, |base| {
                    let native_ids = base.is_reordered();
                    Ok(Geom::Shell {
                        native_ids,
                        base: Box::new(base),
                        faces,
                        t,
                        dir: Some(dir.as_str().to_owned()),
                    })
                })?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![id];
                self.dirty = true;
                Ok("抽殼完成".into())
            }
            Command::EdgeTweak {
                id,
                edges,
                points,
                delta,
            } => {
                let edges = sorted_unique_u32(edges);
                if edges.is_empty() && points.is_empty() {
                    return Err("請先選取要微調的邊或端點".into());
                }
                if delta.iter().any(|v| !v.is_finite()) {
                    return Err("微調位移必須為有限數值".into());
                }
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                apply_solid_feature(&mut next_doc, &id, |base| {
                    let native_ids = base.is_reordered();
                    Ok(Geom::EdgeTweak {
                        native_ids,
                        base: Box::new(base),
                        edges,
                        points,
                        delta,
                    })
                })?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![id];
                self.dirty = true;
                Ok("微調邊緣完成".into())
            }
            _ => unreachable!("exec_feature 只接受分派給它的指令"),
        }
    }

    fn exec_feature_annotation_nurbs(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddAnnotation { kind } => {
                kind.validate()?;
                let name = kind.display_name();
                self.history.push(&self.doc.to_data());
                self.doc.add_annotation(kind);
                self.dirty = true;
                Ok(format!("已新增{name}"))
            }
            Command::RemoveAnnotation { id } => {
                let prev = self.doc.to_data();
                if !self.doc.remove_annotation(&id) {
                    return Err("找不到這個標註".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已刪除標註".into())
            }
            Command::ClearAnnotations => {
                if self.doc.annotations.iter().all(|a| a.kind.is_construct()) {
                    return Err("目前沒有標註".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.annotations.retain(|a| a.kind.is_construct());
                self.dirty = true;
                Ok("已清除全部標註".into())
            }
            Command::ClearConstruct => {
                if !self.doc.annotations.iter().any(|a| a.kind.is_construct()) {
                    return Err("目前沒有輔助線".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.annotations.retain(|a| !a.kind.is_construct());
                self.dirty = true;
                Ok("已清除全部輔助線".into())
            }
            Command::AddNurbs { surface, capped } => {
                surface.validate()?;
                if capped && !surface.can_cap() {
                    return Err("這個曲面無法封口成實體".into());
                }
                self.history.push(&self.doc.to_data());
                // 名稱存翻譯 key，介面依語系顯示；第四個參數是寫進檔案的後備名稱
                let id = self.doc.add_auto_solid(
                    Geom::nurbs(surface, capped),
                    Transform::default(),
                    "panel.node.nurbs",
                    "自由曲面",
                    None,
                );
                self.selection = vec![id];
                self.dirty = true;
                Ok("已建立自由曲面".into())
            }
            Command::SetNurbs { id, surface } => {
                surface.validate()?;
                let capped = match self.doc.find(&id) {
                    Some(SceneNode::Solid(s)) => match &s.geom {
                        Geom::Nurbs { capped, .. } => *capped,
                        _ => return Err("只有自由曲面可以編輯控制點".into()),
                    },
                    _ => return Err("找不到要修改的自由曲面".into()),
                };
                if capped && !surface.can_cap() {
                    return Err("修改後無法封口：端面必須保持封閉且在同一平面".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.replace_geom(&id, Geom::nurbs(surface, capped));
                self.dirty = true;
                Ok("已更新控制點".into())
            }
            _ => unreachable!("exec_feature 只接受分派給它的指令"),
        }
    }

    fn extrude_sketch_geom(
        &self,
        entities: Vec<geom::SketchEntity>,
        face: Option<Vec<Vec<geom::Vec2>>>,
        host_id: Option<&str>,
        world_t: Transform,
        point: geom::Vec2,
        dist: f64,
        draft: f64,
        mode: FeatureBoolMode,
    ) -> (Geom, Transform) {
        // 一般草圖擠出與 host 聯集／差集時也要 embed（比照文字／2D 面／孔規格）：
        // 貼面草圖的 f32 誤差可能讓入口落在面內側，cutter 被薄皮蓋住。
        // 草圖原點沿法向往反方向移 embed、距離加 embed，遠端與盲孔深度不變。
        let mut world_t = world_t;
        let geom = match face {
            // 2D 面：整組輪廓一起拉伸（不套用拔模角，比照 V16）
            Some(contours) => {
                let on_host = host_id
                    .as_deref()
                    .is_some_and(|h| matches!(self.doc.get(h), Some(SceneNode::Solid(_))));
                let joins = matches!(
                    mode.resolve(dist, on_host),
                    Some(BoolOp::Union | BoolOp::Cut)
                );
                let embed = joins.then(|| (dist.abs() * 0.1).clamp(0.05, 0.25));
                let sig = serde_json::to_string(&contours).unwrap_or_default();
                Geom::TextExtrude {
                    contours,
                    dist,
                    embed,
                    hash: hash_text(&sig),
                }
            }
            None => {
                let on_host = host_id
                    .as_deref()
                    .is_some_and(|h| matches!(self.doc.get(h), Some(SceneNode::Solid(_))));
                let joins = matches!(
                    mode.resolve(dist, on_host),
                    Some(BoolOp::Union | BoolOp::Cut)
                );
                let eff_dist = if joins {
                    let embed = (dist.abs() * 0.1).clamp(0.05, 0.25);
                    let sign = dist.signum();
                    let normal = DQuat::from_xyzw(
                        world_t.q[0],
                        world_t.q[1],
                        world_t.q[2],
                        world_t.q[3],
                    )
                    .normalize()
                        * DVec3::Z;
                    world_t.p =
                        (DVec3::from_array(world_t.p) - normal * (sign * embed)).to_array();
                    dist + sign * embed
                } else {
                    dist
                };
                Geom::Extrude {
                    profile: ProfileRef { entities, point },
                    dist: eff_dist,
                    draft,
                }
            }
        };
        (geom, world_t)
    }
}
