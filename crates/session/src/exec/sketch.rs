//! 草圖與約束指令執行。
use doc::SceneNode;
use geom::sketch::entity_id;
use geom::sketch_auto::auto_constrain;
use geom::{SketchConstraint, Transform};
use crate::command::*;
use crate::Session;
use super::helpers::{face_name_key};

impl Session {
    // 草圖與約束按 arm 分組；尺寸更新、約束啟用與參考設定分開，
    // 避免抽共用段落時動到約束求解與 Undo 的先後順序。
    pub(crate) fn exec_sketch(&mut self, cmd: Command) -> Result<String, String> {
        if matches!(
            cmd,
            Command::AddSketch { .. } |
            Command::AddSketches { .. } |
            Command::AddFacePrim { .. } |
            Command::SetSketchEntities { .. } |
            Command::DivideFace { .. } |
            Command::SetRegionFill { .. }
        ) {
            return self.exec_sketch_create(cmd);
        }
        if matches!(
            cmd,
            Command::AddConstraint { .. } |
            Command::RemoveConstraint { .. }
        ) {
            return self.exec_sketch_constraint_add_remove(cmd);
        }
        if let Command::Erase { ids, sketch_entities } = cmd {
            return self.exec_erase(ids, sketch_entities);
        }
        if let Command::AutoConstrain { sketch_id, tolerance } = cmd {
            return self.exec_auto_constrain(&sketch_id, tolerance);
        }
        if matches!(
            cmd,
            Command::UpdateDimension { .. }
        ) {
            return self.exec_sketch_update_dimension(cmd);
        }
        if matches!(
            cmd,
            Command::StretchSketchEdge { .. } |
            Command::MoveSketchPoint { .. }
        ) {
            return self.exec_sketch_move(cmd);
        }
        if matches!(
            cmd,
            Command::SetConstraintEnabled { .. }
        ) {
            return self.exec_sketch_constraint_enabled(cmd);
        }
        if matches!(
            cmd,
            Command::SetConstraintReference { .. }
        ) {
            return self.exec_sketch_constraint_reference(cmd);
        }
        if matches!(
            cmd,
            Command::AddConstraintReplacing { .. } |
            Command::Import2d { .. } |
            Command::FaceToSketch { .. }
        ) {
            return self.exec_sketch_replace_import_face(cmd);
        }
        unreachable!("exec_sketch 只接受分派給它的指令")
    }

    fn exec_sketch_create(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddSketch {
                t,
                host_id,
                name,
                entities,
            } => {
                self.history.push(&self.doc.to_data());
                let id = self.doc.add_sketch(t, host_id, name.as_deref(), entities);
                self.doc.set_sketch_split(&id);
                self.selection = vec![id];
                self.dirty = true;
                Ok("已建立 2D 草圖".into())
            }
            Command::AddSketches { sketches, constrain } => {
                if sketches.is_empty() {
                    return Err("沒有可建立的草圖".into());
                }
                self.history.push(&self.doc.to_data());
                let mut added = 0;
                self.selection = Vec::new();
                for (t, entities) in sketches {
                    // 加不上約束不影響建立草圖
                    let auto = constrain.and_then(|tol| auto_constrain(&entities, &[], tol).ok());
                    let (entities, constraints) = match auto {
                        Some(a) => (a.entities, a.added),
                        None => (entities, Vec::new()),
                    };
                    added += constraints.len();
                    let id = self.doc.add_sketch(t, None, None, entities);
                    self.doc.set_sketch_constraints(&id, constraints);
                    self.selection.push(id);
                }
                self.dirty = true;
                Ok(if added > 0 { format!("已建立 2D 草圖，自動加上 {added} 條約束") } else { "已建立 2D 草圖".into() })
            }
            Command::AddFacePrim {
                kind,
                params,
                t,
                host_id,
            } => {
                let entities = kind.entities(&params)?;
                self.history.push(&self.doc.to_data());
                let id = self.doc.add_auto_sketch(
                    t,
                    host_id,
                    face_name_key(kind),
                    kind.display_name(),
                    entities,
                );
                self.doc.set_sketch_split(&id);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已建立{}", kind.display_name()))
            }
            Command::SetSketchEntities { id, entities } => {
                let prev = self.doc.to_data();
                if !self.doc.set_sketch_entities(&id, entities) {
                    return Err("找不到要更新的草圖".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已更新草圖內容".into())
            }
            Command::DivideFace { id, entities, outline, face } => self.exec_divide_face(&id, entities, outline, face),
            Command::SetRegionFill { id, points, color } => self.exec_region_fill(&id, points, color),
            _ => unreachable!("exec_sketch 只接受分派給它的指令"),
        }
    }

    fn exec_erase(
        &mut self,
        mut ids: Vec<String>,
        sketch_entities: Vec<(String, Vec<String>)>,
    ) -> Result<String, String> {
        ids.retain(|id| self.doc.get(id).is_some());
        let prev = self.doc.to_data();
        let mut lines = 0;
        for (sketch_id, gone) in sketch_entities {
            // 整張草圖本來就要刪，不必再逐條擦
            if ids.contains(&sketch_id) {
                continue;
            }
            let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else { continue };
            let before = sk.entities.len();
            sk.entities.retain(|e| !gone.iter().any(|g| g == entity_id(e)));
            if sk.entities.len() == before {
                continue;
            }
            lines += before - sk.entities.len();
            sk.constraints.retain(|c| !c.entity_ids().iter().any(|e| gone.iter().any(|g| g == e)));
            sk.face_contours = None;
            if sk.entities.is_empty() && self.doc.get(&sketch_id).is_some() {
                ids.push(sketch_id);
            }
        }
        if ids.is_empty() && lines == 0 {
            return Err("沒有擦到任何東西".into());
        }
        self.history.push(&prev);
        self.doc.remove(&ids);
        self.selection.retain(|s| !ids.contains(s));
        self.dirty = true;
        Ok("已擦除".into())
    }

    fn exec_auto_constrain(&mut self, sketch_id: &str, tolerance: f64) -> Result<String, String> {
        let Some(SceneNode::Sketch(sk)) = self.doc.get(sketch_id) else {
            return Err("找不到要加約束的草圖".into());
        };
        let out = auto_constrain(&sk.entities, &sk.constraints, tolerance)?;
        let count = out.added.len();
        let prev = self.doc.to_data();
        let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(sketch_id) else {
            return Err("找不到要加約束的草圖".into());
        };
        sk.entities = out.entities;
        sk.constraints.extend(out.added);
        self.history.push(&prev);
        self.dirty = true;
        Ok(format!("已自動加上 {count} 條約束"))
    }

    fn exec_sketch_constraint_add_remove(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddConstraint {
                sketch_id,
                constraint,
            } => {
                let (mut entities, mut constraints) = match self.doc.get(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("找不到要加約束的草圖".into()),
                };
                if constraints.iter().any(|c| c.id() == constraint.id()) {
                    return Err(format!("約束 {} 已存在", constraint.id()));
                }
                if geom::sketch_constraints::would_conflict(&entities, &constraints, &constraint) {
                    return Err("這個約束跟現有的約束打架，已跳過".into());
                }
                constraints.push(constraint);
                let r = geom::sketch_constraints::solve(&mut entities, &constraints);
                if !r.converged {
                    return Err("加了這個約束後求解不收斂，已跳過".into());
                }
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要加約束的草圖".into());
                };
                sk.entities = entities;
                sk.constraints = constraints;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已新增約束".into())
            }
            Command::RemoveConstraint {
                sketch_id,
                constraint_id,
            } => {
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要刪約束的草圖".into());
                };
                let before = sk.constraints.len();
                sk.constraints.retain(|c| c.id() != constraint_id);
                if sk.constraints.len() == before {
                    return Err(format!("找不到約束 {constraint_id}"));
                }
                // 刪約束不動圖元、不重解，只把約束拿掉。
                self.history.push(&prev);
                self.dirty = true;
                Ok("已刪除約束".into())
            }
            _ => unreachable!("exec_sketch 只接受分派給它的指令"),
        }
    }

    fn exec_sketch_update_dimension(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::UpdateDimension {
                sketch_id,
                constraint_id,
                value,
            } => {
                let (mut entities, mut constraints) = match self.doc.get(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("找不到要改尺寸的草圖".into()),
                };
                let Some(c) = constraints.iter_mut().find(|c| c.id() == constraint_id) else {
                    return Err(format!("找不到約束 {constraint_id}"));
                };
                if c.is_reference() {
                    return Err("參考尺寸只顯示量到的值，要改值請先改回驅動尺寸".into());
                }
                // 先擋無意義的值（求解器端也會擋一次，雙層防呆）。
                match c {
                    SketchConstraint::Distance { value: v, .. }
                    | SketchConstraint::Radius { value: v, .. } => {
                        if value <= 0.0 {
                            return Err("尺寸必須大於 0".into());
                        }
                        *v = value;
                    }
                    SketchConstraint::Angle { value: v, .. } => {
                        if !(0.0..=std::f64::consts::PI).contains(&value) {
                            return Err("角度要在 0~180 度之間".into());
                        }
                        *v = value;
                    }
                    _ => return Err("這個約束不是尺寸約束".into()),
                }
                let r = geom::sketch_constraints::solve(&mut entities, &constraints);
                if !r.converged {
                    return Err("改了這個尺寸後求解不收斂，已還原".into());
                }
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要改尺寸的草圖".into());
                };
                sk.entities = entities;
                sk.constraints = constraints;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已更新尺寸".into())
            }
            _ => unreachable!("exec_sketch 只接受分派給它的指令"),
        }
    }

    fn exec_sketch_move(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::StretchSketchEdge {
                sketch_id,
                entity_id,
                length,
                moving,
            } => {
                let (mut entities, mut constraints) = match self.doc.get(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("找不到要拉伸邊長的草圖".into()),
                };
                geom::sketch_constraints::stretch_line(
                    &mut entities,
                    &mut constraints,
                    &entity_id,
                    length,
                    moving,
                )?;
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要拉伸邊長的草圖".into());
                };
                sk.entities = entities;
                sk.constraints = constraints;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已拉伸邊長".into())
            }
            Command::MoveSketchPoint {
                sketch_id,
                point,
                to,
            } => {
                let (mut entities, constraints) = match self.doc.get(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("找不到要移動端點的草圖".into()),
                };
                geom::sketch_constraints::move_point_solved(
                    &mut entities,
                    &constraints,
                    &point,
                    to,
                )?;
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要移動端點的草圖".into());
                };
                sk.entities = entities;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已移動草圖端點".into())
            }
            _ => unreachable!("exec_sketch 只接受分派給它的指令"),
        }
    }

    fn exec_sketch_constraint_enabled(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::SetConstraintEnabled {
                sketch_id,
                constraint_id,
                enabled,
            } => {
                let (mut entities, mut constraints) = match self.doc.get(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("找不到要設定約束的草圖".into()),
                };
                let Some(c) = constraints.iter_mut().find(|c| c.id() == constraint_id) else {
                    return Err(format!("找不到約束 {constraint_id}"));
                };
                if c.is_enabled() == enabled {
                    // 已經是這個狀態：不寫入、不記歷程。
                    return Ok(if enabled {
                        "已啟用約束".into()
                    } else {
                        "已停用約束".into()
                    });
                }
                c.set_enabled(enabled);
                if enabled {
                    // 重新啟用：先在副本上試解，收斂才寫入，失敗不留殘留。
                    let r = geom::sketch_constraints::solve(&mut entities, &constraints);
                    if !r.converged {
                        return Err("啟用這個約束後求解不收斂，已還原".into());
                    }
                }
                // 停用不動圖元、不重解，只把開關關掉。
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要設定約束的草圖".into());
                };
                sk.entities = entities;
                sk.constraints = constraints;
                self.history.push(&prev);
                self.dirty = true;
                Ok(if enabled {
                    "已啟用約束".into()
                } else {
                    "已停用約束".into()
                })
            }
            _ => unreachable!("exec_sketch 只接受分派給它的指令"),
        }
    }

    fn exec_sketch_constraint_reference(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::SetConstraintReference {
                sketch_id,
                constraint_id,
                reference,
            } => {
                let (entities, mut constraints) = match self.doc.get(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("找不到要設定尺寸的草圖".into()),
                };
                let Some(idx) = constraints.iter().position(|c| c.id() == constraint_id) else {
                    return Err(format!("找不到約束 {constraint_id}"));
                };
                if !constraints[idx].is_dimension() {
                    return Err("只有尺寸約束能改成參考尺寸".into());
                }
                if constraints[idx].is_reference() == reference {
                    return Ok(if reference {
                        "已改為參考尺寸".into()
                    } else {
                        "已改為驅動尺寸".into()
                    });
                }
                if !reference {
                    // 改回驅動：值對齊目前量到的值，圖形不動；已被決定的就不准。
                    let others: Vec<SketchConstraint> = constraints
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != idx)
                        .map(|(_, c)| c.clone())
                        .collect();
                    if constraints[idx].is_enabled()
                        && geom::sketch_diagnosis::overconstraint(
                            &entities,
                            &others,
                            &constraints[idx],
                        )
                        .is_some()
                    {
                        return Err("這個尺寸已經被其他約束決定了，只能當參考尺寸".into());
                    }
                    let Some(m) = geom::sketch_constraints::measure(&entities, &constraints[idx])
                    else {
                        return Err("量不到這個尺寸".into());
                    };
                    if m <= 1e-9 {
                        return Err("尺寸必須大於 0".into());
                    }
                    match &mut constraints[idx] {
                        SketchConstraint::Distance { value, .. }
                        | SketchConstraint::Angle { value, .. }
                        | SketchConstraint::Radius { value, .. } => *value = m,
                        _ => {}
                    }
                }
                constraints[idx].set_reference(reference);
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要設定尺寸的草圖".into());
                };
                sk.constraints = constraints;
                self.history.push(&prev);
                self.dirty = true;
                Ok(if reference {
                    "已改為參考尺寸".into()
                } else {
                    "已改為驅動尺寸".into()
                })
            }
            _ => unreachable!("exec_sketch 只接受分派給它的指令"),
        }
    }

    fn exec_sketch_replace_import_face(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddConstraintReplacing {
                sketch_id,
                constraint,
                disable,
            } => {
                let (mut entities, mut constraints) = match self.doc.get(&sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("找不到要加約束的草圖".into()),
                };
                if constraints.iter().any(|c| c.id() == constraint.id()) {
                    return Err(format!("約束 {} 已存在", constraint.id()));
                }
                for id in &disable {
                    let Some(c) = constraints.iter_mut().find(|c| c.id() == id) else {
                        return Err(format!("找不到約束 {id}"));
                    };
                    c.set_enabled(false);
                }
                if geom::sketch_constraints::would_conflict(&entities, &constraints, &constraint) {
                    return Err("停用之後這個約束還是跟現有的約束打架，已跳過".into());
                }
                constraints.push(constraint);
                let r = geom::sketch_constraints::solve(&mut entities, &constraints);
                if !r.converged {
                    return Err("加了這個約束後求解不收斂，已跳過".into());
                }
                let prev = self.doc.to_data();
                let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&sketch_id) else {
                    return Err("找不到要加約束的草圖".into());
                };
                sk.entities = entities;
                sk.constraints = constraints;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已新增約束並停用衝突的約束".into())
            }
            Command::Import2d {
                name,
                entities,
                contours,
            } => {
                if entities.is_empty() {
                    return Err("檔案中沒有可匯入的 2D 幾何".into());
                }
                let contours = contours.filter(|c| !c.is_empty());
                let prev = self.doc.to_data();
                let id = self
                    .doc
                    .add_sketch(Transform::default(), None, Some(&name), entities);
                if let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&id) {
                    sk.face_contours = contours;
                }
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已匯入「{name}」"))
            }
            Command::FaceToSketch { id } => {
                if !matches!(self.doc.find(&id), Some(SceneNode::Sketch(sk)) if sk.face_contours.is_some())
                {
                    return Err("請先選取 2D 面".into());
                }
                let prev = self.doc.to_data();
                if let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(&id) {
                    sk.face_contours = None;
                }
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok("已轉為可編輯草圖".into())
            }
            _ => unreachable!("exec_sketch 只接受分派給它的指令"),
        }
    }
}
