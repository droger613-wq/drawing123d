//! 把每個 `Op` 對應到 `session::Command`。檢查失敗在這裡回傳 `ApiError`，不會進到文件。

use super::{
    anim, assembly, combine, create, check_param_keys, extra, feature, freeform, holes, import, interact, is_hex_color, logic, modeling, section, require_any,
    require_top, run_checked, shared_holes, sketch, Op,
};
use crate::{ApiError, Code, Kernel, Paths};
use doc::{euler_deg_to_quat, SceneNode};
use geom::{Geom, Transform};
use session::{Command, Session};
use std::collections::BTreeSet;

/// Op 分派依操作領域分組；新增 Op 要同時加進對應組的 arm 與 predicate，
/// 漏加 predicate 會 unreachable（刻意讓漏接在測試期爆出來，而非默默忽略）。
/// Undo/Redo 留在最後一組：復原與重做不經驗算，理由見該組 arm 註解。
pub fn apply(session: &mut Session, kernel: &mut Kernel, paths: &Paths, op: &Op) -> Result<String, ApiError> {
    if is_basic_a_op(op) {
        apply_basic_a(session, kernel, paths, op)
    } else if is_basic_b_op(op) {
        apply_basic_b(session, kernel, paths, op)
    } else if super::build::is_build_op(op) {
        super::build::apply(session, kernel, op)
    } else if super::storeys::is_storey_op(op) {
        super::storeys::apply(session, kernel, op)
    } else if super::sections::is_section_op(op) {
        super::sections::apply(session, kernel, op)
    } else if super::sheets::is_sheet_op(op) {
        super::sheets::apply(session, kernel, paths, op)
    } else if is_create_feature_op(op) {
        apply_create_feature(session, kernel, paths, op)
    } else if is_sketch_op(op) {
        apply_sketch(session, kernel, paths, op)
    } else if is_assembly_op(op) {
        apply_assembly(session, kernel, paths, op)
    } else if is_holes_op(op) {
        apply_holes(session, kernel, paths, op)
    } else if is_shared_extra_op(op) {
        apply_shared_extra(session, kernel, paths, op)
    } else if is_sketch_anim_op(op) {
        apply_sketch_anim(session, kernel, paths, op)
    } else if is_anim_path_op(op) {
        apply_anim_path(session, kernel, paths, op)
    } else if is_anim_a_op(op) {
        apply_anim_a(session, kernel, paths, op)
    } else if is_interact_op(op) {
        apply_interact(session, kernel, paths, op)
    } else if let Some(cmd) = super::scenes::command(&session.doc, op) {
        anim::exec(session, cmd)
    } else {
        apply_anim_b(session, kernel, paths, op)
    }
}

fn is_basic_a_op(op: &Op) -> bool {
    matches!(
        op,
        Op::AddPrim { .. } | Op::Translate { .. } | Op::Rotate { .. } | Op::Scale { .. } |
        Op::SetTransform { .. } | Op::SetParams { .. }
    )
}

fn is_basic_b_op(op: &Op) -> bool {
    matches!(
        op,
        Op::SetColor { .. } | Op::SetHidden { .. } | Op::Rename { .. } | Op::SetProps { .. } | Op::Delete { .. } |
        Op::SetTag { .. } | Op::EditTag { .. } | Op::SetLocked { .. } |
        Op::Group { .. } | Op::Ungroup { .. } | Op::OpenGroup { .. } | Op::CloseGroup { .. } | Op::Duplicate { .. }
    )
}

fn is_create_feature_op(op: &Op) -> bool {
    matches!(
        op,
        Op::AddFace { .. } | Op::AddSketch { .. } | Op::Extrude { .. } | Op::Revolve { .. } |
        Op::Import { .. } | Op::ConvertMesh { .. } | Op::Boolean { .. } | Op::Pattern { .. } |
        Op::Align { .. } | Op::Fillet { .. } | Op::Chamfer { .. } | Op::Shell { .. } |
        Op::MeshDecimate { .. } | Op::MeshShell { .. } | Op::MeshBevel { .. } | Op::MeshSubsurf { .. } |
        Op::MeshSection { .. } |
        Op::FaceExtrude { .. }
    )
}

fn is_sketch_op(op: &Op) -> bool {
    matches!(
        op,
        Op::AddConstraint { .. } | Op::AutoConstrain { .. } | Op::RemoveConstraint { .. } | Op::UpdateDimension { .. } | Op::SetConstraintEnabled { .. } |
        Op::StretchSketchEdge { .. } | Op::MoveSketchPoint { .. } | Op::SketchSmartScale { .. }
    )
}

fn is_assembly_op(op: &Op) -> bool {
    matches!(
        op,
        Op::ImportAssembly { .. } | Op::ReimportAssembly { .. } | Op::SetInstanceHidden { .. } | Op::AddPartToLibrary { .. } |
        Op::AddSolidToLibrary { .. } | Op::RenamePart { .. } | Op::SetPartColor { .. } | Op::DeletePart { .. } |
        Op::AddInstance { .. } | Op::ReimportPart { .. } | Op::SetExplode { .. } | Op::SetExplodeOverride { .. }
    )
}

fn is_holes_op(op: &Op) -> bool {
    matches!(
        op,
        Op::AddHoleSpec { .. } | Op::UpdateHoleSpec { .. } | Op::DeleteHoleSpec { .. } | Op::AddHole { .. } |
        Op::DeleteHole { .. } | Op::SetHoleSpec { .. } | Op::ReplaceHoleSpec { .. }
    )
}

fn is_shared_extra_op(op: &Op) -> bool {
    matches!(
        op,
        Op::CaptureSharedHole { .. } | Op::RenameSharedHole { .. } | Op::DeleteSharedHole { .. } | Op::ApplySharedHole { .. } |
        Op::DeleteSharedHoleUse { .. } | Op::UpdateSharedHole { .. } | Op::Nurbs { .. } | Op::SetNurbsPoints { .. } |
        Op::SnapFace { .. } | Op::SmartScale { .. } | Op::TextExtrude { .. } | Op::FaceToSketch { .. } |
        Op::EdgeTweak { .. } | Op::SetMaterial { .. } | Op::ShowAll { .. } | Op::SetSketchEntities { .. } |
        Op::PaintFace { .. } | Op::DivideFace { .. } | Op::FillRegion { .. } |
        Op::SetExplodeObjects { .. } | Op::AddAnnotation { .. } | Op::RemoveAnnotation { .. } | Op::ClearAnnotations { .. }
    )
}

fn is_sketch_anim_op(op: &Op) -> bool {
    matches!(
        op,
        Op::SetConstraintReference { .. } | Op::AddConstraintReplacing { .. } | Op::AnimClipAdd { .. } | Op::AnimActionAdd { .. }
    )
}

fn is_anim_path_op(op: &Op) -> bool {
    matches!(
        op,
        Op::AnimPathAdd { .. }
    )
}

fn is_anim_a_op(op: &Op) -> bool {
    matches!(
        op,
        Op::AnimActionEdit { .. } | Op::AnimActionDelete { .. } | Op::AnimActionMove { .. } | Op::AnimActionReverse { .. } |
        Op::AnimActionCopy { .. } | Op::AnimGroup { .. } | Op::AnimUngroup { .. } | Op::AnimClipRename { .. } |
        Op::AnimClipCopy { .. }
    )
}

fn is_interact_op(op: &Op) -> bool {
    matches!(
        op,
        Op::InteractNodeSet { .. } | Op::InteractTrackSet { .. } | Op::InteractNodeDelete { .. } |
        Op::InteractPoseApply { .. } | Op::InteractLogicSet { .. } | Op::InteractCameraSet { .. } |
        Op::InteractPlacesSet { .. } | Op::InteractRouteAdd { .. } | Op::GuideSet { .. } |
        Op::FigureMotionsSet { .. } | Op::FigureBuild { .. } | Op::FigureMotionAdd { .. }
    )
}

fn apply_interact(session: &mut Session, kernel: &mut Kernel, paths: &Paths, op: &Op) -> Result<String, ApiError> {
    let cmd = match op {
        Op::InteractNodeSet { target, pos, rot_deg, dofs, attach } => interact::node_set(
            &session.doc,
            interact::NodeSet { target, pos: *pos, rot_deg: *rot_deg, dofs, attach: attach.as_ref() },
        ),
        Op::InteractTrackSet { target, source_id, edge, face, entity_id, contact, follow, range } => interact::track_set(
            session,
            kernel,
            &interact::TrackSet {
                target,
                source: source_id,
                edge: *edge,
                face: *face,
                entity: entity_id.as_deref(),
                contact: *contact,
                follow: follow.unwrap_or(true),
                range: *range,
            },
        ),
        Op::InteractNodeDelete { id } => Ok(Command::DeleteInteractNode { id: id.clone() }),
        Op::InteractLogicSet { workspace } => Ok(logic::logic_set(workspace)),
        Op::InteractCameraSet { shots, start, lock_turn, lock_zoom } => {
            super::camera::camera_set(&session.doc, shots, start.as_deref(), *lock_turn, *lock_zoom)
        }
        Op::InteractPlacesSet { entries, zones, own_vars } => super::places::places_set(&session.doc, entries, zones, own_vars),
        Op::InteractRouteAdd { object, zone, scene_id, entry } => {
            super::places::route_add(&session.doc, object, zone.as_deref(), scene_id, entry.as_deref())
        }
        Op::GuideSet { steps, music } => super::guide::guide_set(&session.doc, paths, steps, music.as_ref()),
        Op::FigureBuild { ids, name, joints, parts } => {
            super::figure::build(session, kernel, &super::figure::BuildSpec { ids, name: name.as_deref(), joints, parts })
        }
        Op::FigureMotionAdd { id, name, preset, keys } => {
            super::figure::motion_add(&session.doc, id, name.as_deref(), preset.as_deref(), keys.as_deref())
        }
        Op::FigureMotionsSet { id, motions } => super::figure::motions_set(&session.doc, id, motions),
        Op::InteractPoseApply { id, values } => interact::pose_apply(&session.doc, id, values),
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    };
    anim::exec(session, cmd)
}

fn apply_basic_a(session: &mut Session, kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::AddPrim { kind, params, pos, rot_deg } => {
            check_param_keys(*kind, params)?;
            // 沒給的參數用預設值補齊
            let mut full = kind.default_params();
            full.extend(params.iter().map(|(k, v)| (k.clone(), *v)));
            let t = Transform { p: *pos, q: euler_deg_to_quat(*rot_deg), s: [1.0; 3] };
            run_checked(session, kernel, Command::AddPrim { kind: *kind, params: full, t })
        }
        Op::Translate { ids, delta } => {
            require_top(&session.doc, ids)?;
            run_checked(session, kernel, Command::Translate { ids: ids.clone(), delta: *delta })
        }
        Op::Rotate { ids, axis, angle_deg, pivot } => {
            require_top(&session.doc, ids)?;
            let axis = axis.vec();
            if axis.iter().all(|c| *c == 0.0) {
                return Err(ApiError::new(Code::Schema, "旋轉軸不能是零向量"));
            }
            run_checked(session, kernel, Command::Rotate { ids: ids.clone(), axis, angle_deg: *angle_deg, pivot: *pivot })
        }
        Op::Scale { ids, factor, pivot } => {
            require_top(&session.doc, ids)?;
            let f = factor.vec();
            if f.iter().any(|c| *c <= 0.0) {
                return Err(ApiError::new(Code::Schema, "倍率必須大於 0"));
            }
            run_checked(session, kernel, Command::Scale { ids: ids.clone(), factor: f, pivot: *pivot })
        }
        Op::SetTransform { id, pos, rot_deg, scale } => {
            require_any(&session.doc, id)?;
            // 只換掉有給的欄位，其餘沿用目前的值
            let cur = session.doc.find(id).map(|n| n.transform().clone()).unwrap_or_default();
            let t = Transform {
                p: pos.unwrap_or(cur.p),
                q: rot_deg.map(euler_deg_to_quat).unwrap_or(cur.q),
                s: scale.unwrap_or(cur.s),
            };
            run_checked(session, kernel, Command::SetTransform { id: id.clone(), t })
        }
        Op::SetParams { id, params } => {
            require_any(&session.doc, id)?;
            let (kind, cur) = match session.doc.find(id) {
                Some(SceneNode::Solid(s)) => match &s.geom {
                    Geom::Prim { kind, params } => (*kind, params.clone()),
                    _ => return Err(not_primitive(id)),
                },
                _ => return Err(not_primitive(id)),
            };
            check_param_keys(kind, params)?;
            let mut merged = cur;
            merged.extend(params.iter().map(|(k, v)| (k.clone(), *v)));
            run_checked(session, kernel, Command::SetPrimParams { id: id.clone(), params: merged })
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_basic_b(session: &mut Session, kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::SetColor { ids, color } => {
            require_top(&session.doc, ids)?;
            if !is_hex_color(color) {
                return Err(ApiError::new(Code::Schema, format!("顏色格式不正確：{color}")).with_hint("請用 #rrggbb"));
            }
            run_checked(session, kernel, Command::SetColor { ids: ids.clone(), color: color.clone() })
        }
        Op::SetHidden { ids, hidden } => {
            require_top(&session.doc, ids)?;
            run_checked(session, kernel, Command::SetHidden { ids: ids.clone(), hidden: *hidden })
        }
        Op::Rename { id, name } => {
            require_any(&session.doc, id)?;
            let name = name.trim();
            if name.is_empty() {
                return Err(ApiError::new(Code::Schema, "名稱不能是空的"));
            }
            run_checked(session, kernel, Command::Rename { id: id.clone(), name: name.to_owned() })
        }
        Op::SetProps { id, props } => {
            require_any(&session.doc, id)?;
            run_checked(session, kernel, super::props::command(id, props)?)
        }
        Op::SetTag { ids, tag } => super::tags::set(session, kernel, ids, tag),
        Op::EditTag { tag, name, hidden, delete } => {
            super::tags::edit(session, kernel, tag, name.as_deref(), *hidden, *delete)
        }
        Op::SetLocked { ids, locked } => {
            ids.iter().try_for_each(|id| require_any(&session.doc, id))?;
            run_checked(session, kernel, Command::SetLocked { ids: ids.clone(), locked: *locked })
        }
        Op::Delete { ids } => {
            require_top(&session.doc, ids)?;
            run_checked(session, kernel, Command::Delete { ids: ids.clone() })
        }
        Op::Group { ids } => {
            require_top(&session.doc, ids)?;
            let unique: BTreeSet<&String> = ids.iter().collect();
            if unique.len() < 2 {
                return Err(ApiError::new(Code::Schema, "群組至少要兩個不同的物件"));
            }
            run_checked(session, kernel, Command::Group { ids: ids.clone() })
        }
        Op::Ungroup { id } => {
            require_top(&session.doc, std::slice::from_ref(id))?;
            if !matches!(session.doc.get(id), Some(SceneNode::Group(_))) {
                return Err(ApiError::new(Code::Op, format!("物件 {id} 不是群組，不能解除")));
            }
            run_checked(session, kernel, Command::Ungroup { id: id.clone() })
        }
        Op::OpenGroup { id } => {
            require_top(&session.doc, std::slice::from_ref(id))?;
            run_checked(session, kernel, Command::OpenGroup { id: id.clone() })
        }
        Op::CloseGroup { all } => run_checked(session, kernel, Command::CloseGroup { all: *all }),
        Op::Duplicate { ids } => {
            require_top(&session.doc, ids)?;
            run_checked(session, kernel, Command::Duplicate { ids: ids.clone() })
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_create_feature(session: &mut Session, kernel: &mut Kernel, paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::AddFace { kind, params, pos, rot_deg, host } => {
            create::add_face(session, kernel, *kind, params, *pos, *rot_deg, host.as_deref())
        }
        Op::AddSketch { entities, pos, rot_deg, host, name } => {
            create::add_sketch(session, kernel, entities, *pos, *rot_deg, host.as_deref(), name.as_deref())
        }
        Op::Extrude { sketch, dist, draft_deg, mode, point, lines, connected } => {
            let plain = *draft_deg == 0.0 && point.is_none() && matches!(mode, super::Mode::Auto | super::Mode::New);
            match feature::lines_to_extrude(session, kernel, sketch, lines.as_deref(), plain)? {
                Some(lines) => feature::extrude_lines(session, kernel, sketch, lines, *connected, *dist),
                None => feature::extrude(session, kernel, sketch, *dist, *draft_deg, *mode, *point),
            }
        }
        Op::Revolve { sketch, axis, angle_deg, mode, point } => {
            feature::revolve(session, kernel, sketch, *axis, *angle_deg, *mode, *point)
        }
        Op::Import { path, unit } => import::import(session, kernel, paths, path, unit.as_deref()),
        Op::ConvertMesh { ids, mode } => import::convert_mesh(session, kernel, ids, *mode),
        Op::Boolean { kind, ids } => combine::boolean(session, kernel, *kind, ids),
        Op::Pattern { ids, pattern } => combine::pattern(session, kernel, ids, pattern),
        Op::Align { ids, axis, mode } => combine::align(session, kernel, ids, *axis, *mode),
        Op::Fillet { id, edges, r } => feature::fillet(session, kernel, id, edges, *r),
        Op::Chamfer { id, edges, d } => feature::chamfer(session, kernel, id, edges, *d),
        Op::Shell { id, faces, thickness, dir } => feature::shell(session, kernel, id, faces, *thickness, *dir),
        Op::MeshDecimate { id, target_faces, ratio } => {
            modeling::mesh_decimate(session, kernel, id, *target_faces, *ratio)
        }
        Op::MeshShell { id, thickness, open_top } => {
            modeling::mesh_shell(session, kernel, id, *thickness, *open_top)
        }
        Op::MeshBevel { id, width } => modeling::mesh_bevel(session, kernel, id, *width),
        Op::MeshSubsurf { id, levels } => modeling::mesh_subsurf(session, kernel, id, *levels),
        Op::MeshSection { id, plane, normal, point, at, to, count, tolerance, spline, constrain } => {
            let (plane, normal, point) = (plane.as_deref(), *normal, *point);
            let (at, to, count, tolerance) = (*at, *to, *count, *tolerance);
            let (spline, constrain) = (*spline, *constrain);
            let s = section::Section { id, plane, normal, point, at, to, count, tolerance, spline, constrain };
            section::mesh_section(session, kernel, &s)
        }
        Op::FaceExtrude { id, face, dist, draft_deg, mode } => {
            feature::face_extrude(session, kernel, id, face, *dist, *draft_deg, *mode)
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_sketch(session: &mut Session, kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::AddConstraint { sketch_id, constraint } => {
            sketch::add_constraint(session, kernel, sketch_id, constraint)
        }
        Op::AutoConstrain { sketch_id, tolerance } => sketch::auto_constrain(session, kernel, sketch_id, *tolerance),
        Op::RemoveConstraint { sketch_id, constraint_id } => {
            sketch::remove_constraint(session, sketch_id, constraint_id)
        }
        Op::UpdateDimension { sketch_id, constraint_id, value, value_deg } => {
            sketch::update_dimension(session, kernel, sketch_id, constraint_id, *value, *value_deg)
        }
        Op::SetConstraintEnabled { sketch_id, constraint_id, enabled } => {
            sketch::set_constraint_enabled(session, kernel, sketch_id, constraint_id, *enabled)
        }
        Op::StretchSketchEdge { sketch_id, entity_id, length, moving } => {
            sketch::stretch_sketch_edge(session, kernel, sketch_id, entity_id, *length, *moving)
        }
        Op::MoveSketchPoint { sketch_id, point, to } => {
            sketch::move_sketch_point(session, kernel, sketch_id, point, *to)
        }
        Op::SketchSmartScale { sketch_id, factor, offset } => {
            require_any(&session.doc, sketch_id)?;
            if !matches!(session.doc.find(sketch_id), Some(SceneNode::Sketch(_))) {
                return Err(ApiError::new(Code::Op, format!("物件 {sketch_id} 不是草圖，不能草圖智慧縮放")));
            }
            let f = factor.vec();
            if f.iter().any(|c| !c.is_finite() || *c <= 0.0) || offset.iter().any(|c| !c.is_finite()) {
                return Err(ApiError::new(Code::Schema, "倍率必須大於 0"));
            }
            run_checked(session, kernel, Command::SketchSmartScale { id: sketch_id.clone(), factor: f, offset: *offset })
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_assembly(session: &mut Session, kernel: &mut Kernel, paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::ImportAssembly { path } => assembly::import_assembly(session, kernel, paths, path),
        Op::ReimportAssembly { id, path } => {
            assembly::reimport_assembly(session, kernel, paths, id, path)
        }
        Op::SetInstanceHidden { assembly_id, instance_id, hidden } => {
            assembly::set_instance_hidden(session, assembly_id, instance_id, *hidden)
        }
        Op::AddPartToLibrary { assembly_id, proto_id, name } => {
            assembly::add_part_to_library(session, assembly_id, *proto_id, name)
        }
        Op::AddSolidToLibrary { id, name } => {
            assembly::add_solid_to_library(session, kernel, id, name)
        }
        Op::RenamePart { part_id, name } => assembly::rename_part(session, part_id, name),
        Op::SetPartColor { part_id, color } => {
            assembly::set_part_color(session, part_id, color.as_deref())
        }
        Op::DeletePart { part_id } => assembly::delete_part(session, part_id),
        Op::AddInstance { part_id, pos, rot_deg, scale } => {
            assembly::add_instance(session, kernel, part_id, *pos, *rot_deg, *scale)
        }
        Op::ReimportPart { part_id, path, proto_id } => {
            assembly::reimport_part(session, kernel, paths, part_id, path, *proto_id)
        }
        Op::SetExplode { percent } => assembly::set_explode(session, *percent),
        Op::SetExplodeOverride { assembly_id, instance_id, dir, dist } => {
            assembly::set_explode_override(session, assembly_id.as_deref(), instance_id, *dir, *dist)
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_holes(session: &mut Session, kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::AddHoleSpec { name, preset, diameter, thread, pitch, depth, countersink, max_turns, profile, left_hand } => {
            holes::add_hole_spec(
                session,
                name.as_deref(),
                preset.as_deref(),
                *diameter,
                thread.as_deref(),
                *pitch,
                *depth,
                *countersink,
                *max_turns,
                profile.as_deref(),
                *left_hand,
            )
        }
        Op::UpdateHoleSpec { spec_id, name, preset, diameter, thread, pitch, depth, countersink, max_turns, profile, left_hand } => {
            holes::update_hole_spec(
                session,
                kernel,
                spec_id,
                name,
                preset.as_deref(),
                *diameter,
                thread.as_deref(),
                *pitch,
                *depth,
                *countersink,
                *max_turns,
                profile.as_deref(),
                *left_hand,
            )
        }
        Op::DeleteHoleSpec { spec_id } => holes::delete_hole_spec(session, spec_id),
        Op::AddHole { solid_id, assembly_id, instance_id, position, direction, spec_id, through, depth } => {
            holes::add_hole(
                session,
                kernel,
                solid_id.as_deref(),
                assembly_id.as_deref(),
                instance_id.as_deref(),
                *position,
                *direction,
                spec_id,
                *through,
                *depth,
            )
        }
        Op::DeleteHole { solid_id, assembly_id, instance_id, hole_id } => holes::delete_hole(
            session,
            kernel,
            solid_id.as_deref(),
            assembly_id.as_deref(),
            instance_id.as_deref(),
            hole_id,
        ),
        Op::SetHoleSpec { solid_id, assembly_id, instance_id, hole_id, spec_id } => {
            holes::set_hole_spec(
                session,
                kernel,
                solid_id.as_deref(),
                assembly_id.as_deref(),
                instance_id.as_deref(),
                hole_id,
                spec_id,
            )
        }
        Op::ReplaceHoleSpec { from_spec_id, to_spec_id, scope } => {
            holes::replace_hole_spec(session, kernel, from_spec_id, to_spec_id, scope.as_ref())
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_shared_extra(session: &mut Session, kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::CaptureSharedHole { node_id, name } => {
            shared_holes::capture_shared_hole(session, kernel, node_id, name)
        }
        Op::RenameSharedHole { shared_id, name } => {
            shared_holes::rename_shared_hole(session, shared_id, name)
        }
        Op::DeleteSharedHole { shared_id } => shared_holes::delete_shared_hole(session, shared_id),
        Op::ApplySharedHole { solid_id, assembly_id, instance_id, shared_id, position, direction, x_dir, depth } => {
            shared_holes::apply_shared_hole(
                session,
                kernel,
                solid_id.as_deref(),
                assembly_id.as_deref(),
                instance_id.as_deref(),
                shared_id,
                *position,
                *direction,
                *x_dir,
                *depth,
            )
        }
        Op::DeleteSharedHoleUse { solid_id, assembly_id, instance_id, hole_id } => {
            shared_holes::delete_shared_hole_use(
                session,
                kernel,
                solid_id.as_deref(),
                assembly_id.as_deref(),
                instance_id.as_deref(),
                hole_id,
            )
        }
        Op::UpdateSharedHole { shared_id, entities } => {
            shared_holes::update_shared_hole(session, kernel, shared_id, entities)
        }
        Op::Nurbs { kind, sketch_ids, angle_deg, axis, capped } => {
            let spec = freeform::NurbsSpec { kind: *kind, sketch_ids, angle_deg: *angle_deg, axis: *axis, capped: *capped };
            freeform::add_nurbs(session, kernel, &spec)
        }
        Op::SetNurbsPoints { id, points } => freeform::set_nurbs_points(session, kernel, id, points),
        Op::SnapFace { id, from_point, from_normal, to_point, to_normal } => {
            extra::snap_face(session, kernel, id, *from_point, *from_normal, *to_point, *to_normal)
        }
        Op::SmartScale { id, factor, offset } => extra::smart_scale(session, kernel, id, *factor, *offset),
        Op::TextExtrude { text, size, dist, angle_deg, pos, rot_deg, host, mode } => extra::text_extrude(
            session,
            kernel,
            text,
            size.unwrap_or(20.0),
            *dist,
            *angle_deg,
            *pos,
            *rot_deg,
            host.as_deref(),
            *mode,
        ),
        Op::FaceToSketch { id } => extra::face_to_sketch(session, kernel, id),
        Op::EdgeTweak { id, edges, points, delta } => extra::edge_tweak(session, kernel, id, edges, points, *delta),
        Op::SetMaterial { ids, preset, overlay, color } => {
            extra::set_material(session, kernel, ids, preset, *overlay, color.as_deref())
        }
        Op::ShowAll {} => extra::show_all(session, kernel),
        Op::SetSketchEntities { id, entities } => extra::set_sketch_entities(session, kernel, id, entities),
        Op::PaintFace { id, face, color, preset, custom, offset, angle_deg, scale, clear } => {
            let place = geom::TexturePlace { offset: *offset, angle: *angle_deg, scale: scale.unwrap_or(1.0) };
            let look = (!clear).then_some(super::face_paint::Look { color: color.as_deref(), preset: preset.as_deref(), custom: custom.as_deref(), place });
            super::face_paint::paint_face(session, kernel, id, face, look)
        }
        Op::DivideFace { id, face, lines } => super::face_sketch::divide_face(session, kernel, id, face, lines),
        Op::FillRegion { id, point, color } => super::face_sketch::fill_region(session, kernel, id, *point, color.as_deref()),
        Op::SetExplodeObjects { ids, percent } => extra::set_explode_objects(session, kernel, ids, *percent),
        Op::AddAnnotation { annotation } => extra::add_annotation(session, kernel, annotation),
        Op::RemoveAnnotation { id } => extra::remove_annotation(session, kernel, id),
        Op::ClearAnnotations {} => extra::clear_annotations(session, kernel),
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_sketch_anim(session: &mut Session, kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::SetConstraintReference { sketch_id, constraint_id, reference } => {
            sketch::set_constraint_reference(session, kernel, sketch_id, constraint_id, *reference)
        }
        Op::AddConstraintReplacing { sketch_id, constraint, disable_ids } => {
            sketch::add_constraint_replacing(session, kernel, sketch_id, constraint, disable_ids)
        }
        Op::AnimClipAdd { name, loop_mode, export_repeats } => {
            let cmd = anim::clip_add(&session.doc, name, *loop_mode, *export_repeats);
            anim::exec(session, cmd)
        }
        Op::AnimActionAdd { clip_id, motion, targets, name, frame, duration, start, delay, easing, reversed } => {
            let cmd = anim::action_add(
                &session.doc,
                anim::ActionAdd {
                    clip_id,
                    motion,
                    targets,
                    name: name.as_deref(),
                    frame: *frame,
                    duration: *duration,
                    start: *start,
                    delay: *delay,
                    easing: *easing,
                    reversed: *reversed,
                },
            );
            anim::exec(session, cmd)
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_anim_path(session: &mut Session, kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::AnimPathAdd {
            clip_id,
            targets,
            segments,
            auto_extend,
            auto_orient,
            join_tol,
            closed_start,
            base,
            align_start,
            orient,
            name,
            duration,
            start,
            delay,
            easing,
            reversed,
        } => {
            let tgs: Vec<geom::anim::AnimTarget> = targets.iter().map(anim::TargetSpec::target).collect();
            // 沒指定走向的段落才自動判斷：任何一段寫了 reversed 就照使用者給的
            let explicit = segments
                .iter()
                .any(|s| matches!(s, anim::PathSegSpec::Entity { reversed: Some(_), .. }));
            let base_world = match base {
                Some(b) => *b,
                None => anim::default_base(&session.doc, &tgs, |f| {
                    let out = kernel_api::GeometryKernel::mesh(kernel, &f.geom).ok()?;
                    if out.mesh.positions.is_empty() {
                        return None;
                    }
                    let b = crate::topology::world_bbox(&out.mesh, &f.world);
                    Some((b.min, b.max))
                }),
            };
            let cmd = anim::path_add(
                &session.doc,
                anim::PathAdd {
                    clip_id,
                    build: anim::PathBuild {
                        targets: &tgs,
                        segments: segments.iter().map(anim::PathSegSpec::seg).collect(),
                        auto_orient: auto_orient.unwrap_or(!explicit),
                        auto_extend: *auto_extend,
                        join_tol: *join_tol,
                        closed_start: *closed_start,
                        base_world,
                        align_start: *align_start,
                        orient: orient.clone().unwrap_or_default(),
                    },
                    name: name.as_deref(),
                    duration: *duration,
                    start: *start,
                    delay: *delay,
                    easing: *easing,
                    reversed: *reversed,
                },
            );
            anim::exec(session, cmd)
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_anim_a(session: &mut Session, _kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::AnimActionEdit {
            clip_id,
            action_id,
            name,
            targets,
            motion,
            frame,
            duration,
            start,
            delay,
            easing,
            reversed,
            disabled,
        } => {
            let cmd = anim::action_edit(
                &session.doc,
                anim::ActionEdit {
                    clip_id,
                    action_id,
                    name: name.as_deref(),
                    targets: targets.as_deref(),
                    motion: motion.as_ref(),
                    frame: *frame,
                    duration: *duration,
                    start: *start,
                    delay: *delay,
                    easing: *easing,
                    reversed: *reversed,
                    disabled: *disabled,
                },
            );
            anim::exec(session, cmd)
        }
        Op::AnimActionDelete { clip_id, action_ids } => {
            let cmd = anim::action_delete(&session.doc, clip_id, action_ids);
            anim::exec(session, cmd)
        }
        Op::AnimActionMove { clip_id, action_id, index } => {
            let cmd = anim::action_move(&session.doc, clip_id, action_id, *index);
            anim::exec(session, cmd)
        }
        Op::AnimActionReverse { clip_id, action_ids } => {
            let cmd = anim::action_reverse(&session.doc, clip_id, action_ids);
            anim::exec(session, cmd)
        }
        Op::AnimActionCopy { clip_id, action_ids, to_clip_id, targets } => {
            let cmd = anim::action_copy(&session.doc, clip_id, action_ids, to_clip_id.as_deref(), targets.as_deref());
            anim::exec(session, cmd)
        }
        Op::AnimGroup { clip_id, action_ids, name } => {
            let cmd = anim::group(&session.doc, clip_id, action_ids, name.as_deref());
            anim::exec(session, cmd)
        }
        Op::AnimUngroup { clip_id, action_id } => {
            let cmd = anim::ungroup(&session.doc, clip_id, action_id);
            anim::exec(session, cmd)
        }
        Op::AnimClipRename { clip_id, name } => {
            let cmd = anim::clip_rename(&session.doc, clip_id, name);
            anim::exec(session, cmd)
        }
        Op::AnimClipCopy { clip_id, name } => {
            let cmd = anim::clip_copy(&session.doc, clip_id, name.as_deref());
            anim::exec(session, cmd)
        }
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn apply_anim_b(session: &mut Session, _kernel: &mut Kernel, _paths: &Paths, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::AnimClipDelete { clip_id } => {
            let cmd = anim::clip_delete(&session.doc, clip_id);
            anim::exec(session, cmd)
        }
        Op::AnimClipReorder { clip_id, index } => {
            let cmd = anim::clip_reorder(&session.doc, clip_id, *index);
            anim::exec(session, cmd)
        }
        Op::AnimClipReverse { clip_id, name } => {
            let planned = anim::clip_reverse(&session.doc, clip_id, name.as_deref());
            anim::exec_noted(session, planned)
        }
        Op::AnimClipPlay { clip_id, loop_mode, export_repeats } => {
            let cmd = anim::clip_play(&session.doc, clip_id, *loop_mode, *export_repeats);
            anim::exec(session, cmd)
        }
        Op::AnimClipUpdateStart { clip_id } => {
            let cmd = anim::clip_update_start(&session.doc, clip_id);
            anim::exec(session, cmd)
        }
        Op::AnimFromExplode { percent, duration, clip_id, name, action_id } => {
            let cmd = anim::from_explode(
                &session.doc,
                anim::FromExplode {
                    percent: *percent,
                    duration: *duration,
                    clip_id: clip_id.as_deref(),
                    name: name.as_deref(),
                    action_id: action_id.as_deref(),
                },
            );
            anim::exec(session, cmd)
        }
        Op::ApplyAnimPose { clip_id, t } => {
            let cmd = anim::apply_pose(&session.doc, clip_id, *t);
            anim::exec(session, cmd)
        }
        // 復原與重做不經驗算：驗算用的暫存工作階段沒有復原紀錄
        Op::Undo {} => session.execute(Command::Undo).map_err(|e| ApiError::new(Code::Op, e)),
        Op::Redo {} => session.execute(Command::Redo).map_err(|e| ApiError::new(Code::Op, e)),
        _ => unreachable!("apply predicate 與 arm 清單不一致"),
    }
}

fn not_primitive(id: &str) -> ApiError {
    ApiError::new(Code::Op, format!("物件 {id} 不是基本形體，不能設定參數"))
}

