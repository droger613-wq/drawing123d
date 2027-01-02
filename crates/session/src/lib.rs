//! L4 中央指令註冊表與工作階段（Everything is a Command）。
//! 所有建模修改一律經由 Command 執行並記錄 Undo/Redo，支援 GUI、CLI 與未來的無頭／AI 驅動。
//! 指令定義在 command.rs、執行依領域在 exec/、編輯場景狀態在
//! edit_state.rs；本檔只留 Session 結構、execute 守門與分派、重新匯出。
use doc::{Doc, History, SceneNode};
use geom::{BoolOp, Geom, geom_key};
use glam::DMat4;
use kernel_api::GeometryKernel;
use std::collections::HashSet;
#[cfg(test)]
use doc::annot::AnnotationKind;
#[cfg(test)]
use doc::pattern::Pattern;
#[cfg(test)]
use doc::{HoleDepth, HoleTarget, SharedHoleTarget};
#[cfg(test)]
use geom::align::AlignHandle;
#[cfg(test)]
use geom::face_prim::FacePrimKind;
#[cfg(test)]
use geom::{Axis3D, BBox, CustomMaterial, EndPoint, MaterialSpec, PointRef, PrimKind, ProfileRef, SketchConstraint, SketchEntity, StepAssembly, StepImport, Transform};
#[cfg(test)]
use glam::DVec3;

mod command;
mod edit_state;
mod exec;
mod extrude_cut;
mod visit;

use exec::build::is_build_command;
use exec::marks::is_mark_command;
use exec::open::{is_open_command, needs_closed};

pub use command::{Command, FeatureBoolMode, HoleSpecScope, ShellDir};
pub use exec::face_sketch::outline_matrix;
pub use exec::sections::SectionEdit;
pub use exec::sheets::SheetEdit;
pub use exec::storeys::StoreyEdit;
pub use extrude_cut::SketchSweep;
pub use edit_state::{PartEditState, SharedHoleEditState};

#[derive(Default)]
pub struct Session {
    pub doc: Doc,
    pub history: History,
    pub selection: Vec<String>,
    pub dirty: bool,
    pub clipboard: Vec<SceneNode>,
    /// 目前剪貼簿內容已貼上幾次（決定位移量）。
    pub(crate) paste_count: u32,
    /// 零件編輯進行中時為 `Some`（見 `PartEditState`）。
    pub part_edit: Option<PartEditState>,
    /// 共用孔草圖編輯進行中時為 `Some`（見 `SharedHoleEditState`）。
    pub shared_hole_edit: Option<SharedHoleEditState>,
    /// 試玩走進別的場景時，使用者自己的文件放在這裡（見 `visit.rs`）。
    home: Option<Box<Doc>>,
}

impl Session {
    pub(crate) fn copy_to_clipboard(&mut self, ids: &[String]) -> Result<usize, String> {
        let nodes = self.doc.copy_nodes(ids);
        if nodes.is_empty() {
            return Err("請先選取要複製的物體".into());
        }
        self.clipboard = nodes;
        self.paste_count = 0;
        Ok(self.clipboard.len())
    }

    pub(crate) fn paste_clipboard(&mut self) -> Result<String, String> {
        if self.clipboard.is_empty() {
            return Err("剪貼簿是空的，請先複製".into());
        }
        self.history.push(&self.doc.to_data());
        self.paste_count += 1;
        let off = 10.0 * f64::from(self.paste_count);
        self.selection = self.doc.paste(&self.clipboard, [off, off, 0.0]);
        self.dirty = true;
        Ok(format!("已貼上 {} 個物體", self.selection.len()))
    }

    /// 指令入口：編輯場景守門集中在這裡（分派後各領域不重複檢查），
    /// 再依領域分派到 exec/ 的 exec_* 方法。Undo/Redo 留在本函式，
    /// 因為它們是交易邊界本身，不屬於任何建模領域。
    pub fn execute(&mut self, cmd: Command) -> Result<String, String> {
        if self.visiting() {
            return Err("正在試玩別的場景，請先停止試玩".into());
        }
        self.guard_part_edit(&cmd)?;
        self.guard_shared_hole_edit(&cmd)?;
        if is_open_command(&cmd) {
            return self.exec_open(cmd);
        }
        if needs_closed(&cmd) {
            self.doc.close_groups();
        }
        self.guard_locked(&cmd)?;
        self.run(cmd)
    }

    /// 執行並收尾；守門檢查由呼叫端先做。
    fn run(&mut self, cmd: Command) -> Result<String, String> {
        let cmd = self.with_openings(cmd);
        // 場景指令、復原與重做換的是整份內容；編輯零件或共用孔時文件是暫時的
        let whole = is_scene_command(&cmd) || matches!(cmd, Command::Undo | Command::Redo) || self.editing_part();
        let models = (!whole).then(|| self.doc.model_frames());
        let hosts = (!whole).then(|| self.doc.host_frames());
        let builds = (!whole).then(|| self.doc.build_frames());
        let storeys = (!whole).then(|| self.doc.storey_frames());
        let msg = self.dispatch(cmd)?;
        if let Some(storeys) = storeys.filter(|_| !self.editing_part()) {
            self.doc.settle_storeys(&storeys);
        }
        if let Some(hosts) = hosts {
            self.doc.follow_hosts(&hosts);
        }
        if let Some(builds) = builds {
            self.doc.settle_openings(&builds);
        }
        if let Some(models) = models.filter(|_| !self.editing_part()) {
            self.doc.sync_models(&models);
        }
        // 刪除、合併或重新匯入都可能讓節點的物件消失
        self.doc.prune_interact();
        Ok(msg)
    }

    fn editing_part(&self) -> bool {
        self.part_edit.is_some() || self.shared_hole_edit.is_some()
    }

    fn dispatch(&mut self, cmd: Command) -> Result<String, String> {
        if is_interact_command(&cmd) {
            return self.exec_interact(cmd);
        }
        if is_scene_command(&cmd) {
            return self.exec_scenes(cmd);
        }
        if is_mark_command(&cmd) {
            return self.exec_marks(cmd);
        }
        if let Command::Storey(edit) = cmd {
            return self.exec_storeys(edit);
        }
        if let Command::Section(edit) = cmd {
            return self.exec_sections(edit);
        }
        if let Command::Sheet(edit) = cmd {
            return self.exec_sheets(edit);
        }
        if is_build_command(&cmd) {
            return self.exec_build(cmd);
        }
        if is_io_command(&cmd) {
            return self.exec_io(cmd);
        }
        if is_assembly_command(&cmd) {
            return self.exec_assembly(cmd);
        }
        if is_library_command(&cmd) {
            return self.exec_library(cmd);
        }
        if is_holes_command(&cmd) {
            return self.exec_holes(cmd);
        }
        if is_modeling_command(&cmd) {
            return self.exec_modeling(cmd);
        }
        if is_sketch_command(&cmd) {
            return self.exec_sketch(cmd);
        }
        if is_feature_command(&cmd) {
            return self.exec_feature(cmd);
        }
        match cmd {
            Command::Undo => {
                let prev = self
                    .history
                    .undo(&self.doc.to_data())
                    .ok_or("沒有可復原的操作")?;
                // 顯示單位不進 Undo：復原幾何時保留目前單位，不被快照改掉
                let unit = self.doc.display_unit;
                self.load_keeping_open(prev);
                self.doc.display_unit = unit;
                self.selection
                    .retain(|id| self.doc.get(id).is_some_and(|n| !n.hidden()));
                self.dirty = true;
                Ok("已復原".into())
            }
            Command::Redo => {
                let next = self
                    .history
                    .redo(&self.doc.to_data())
                    .ok_or("沒有可重做的操作")?;
                let unit = self.doc.display_unit;
                self.load_keeping_open(next);
                self.doc.display_unit = unit;
                self.selection
                    .retain(|id| self.doc.get(id).is_some_and(|n| !n.hidden()));
                self.dirty = true;
                Ok("已重做".into())
            }
            _ => unreachable!("所有指令都應已被分派"),
        }
    }

    fn guard_part_edit(&self, cmd: &Command) -> Result<(), String> {
        // 零件編輯期間：原文件收起來了，零件庫／組裝管理與開新文件
        // 不能在編輯場景裡做（做了會被丟掉或對不上原文件），先擋下。
        // 一般建模指令（基本形體、草圖、布林、特徵、智慧縮放、Undo…）
        // 照常可用。共用孔／螺紋孔也能用（0.23.1）：編輯場景種入了
        // 原文件的孔規格／共用孔定義（同 id）與零件模板孔，打的孔在
        // 完成編輯時同步回零件定義與全部連結零件（見 SavePartEdit）；
        // 只有刪規格／刪共用孔定義擋下——原文件其他宿主可能還引用
        // 它，編輯場景看不到那些引用，刪了會變孤兒引用。
        if self.part_edit.is_some()
            && self.shared_hole_edit.is_none()
            && matches!(
                cmd,
                Command::DeleteHoleSpec { .. } | Command::DeleteSharedHole { .. }
            )
        {
            return Err(
                "編輯零件期間不能刪除孔規格或共用孔定義（原文件可能還有孔引用），請完成或取消編輯後再刪"
                    .into(),
            );
        }
        if self.part_edit.is_some() && is_scene_command(cmd) {
            return Err("正在編輯零件，請先完成或取消零件編輯".into());
        }
        if self.part_edit.is_some()
            && matches!(
                cmd,
                Command::NewDoc
                    | Command::ImportAssembly { .. }
                    | Command::ReimportAssembly { .. }
                    | Command::SetInstanceHidden { .. }
                    | Command::SetExplode { .. }
                    | Command::SetExplodeObjects { .. }
                    | Command::SetExplodeOverride { .. }
                    | Command::UpsertAnimClip { .. }
                    | Command::SetInstanceMatrix { .. }
                    | Command::DeleteAnimClip { .. }
                    | Command::MoveAnimClip { .. }
                    | Command::ApplyAnimPose { .. }
                    | Command::SetPhysics { .. }
                    | Command::UpsertInteractNode { .. }
                    | Command::DeleteInteractNode { .. }
                    | Command::ApplyInteractPose { .. }
                    | Command::SetInteractCamera { .. }
                    | Command::SetInteractPlaces { .. }
                    | Command::SetGuide { .. }
                    | Command::SetRig { .. }
                    | Command::BuildFigure { .. }
                    | Command::AddPartToLibrary { .. }
                    | Command::AddSolidToLibrary { .. }
                    | Command::RenamePart { .. }
                    | Command::SetPartColor { .. }
                    | Command::DeletePart { .. }
                    | Command::DeleteCustomMaterial { .. }
                    | Command::UpsertCustomMaterial { .. }
                    | Command::AddInstance { .. }
                    | Command::ReimportPart { .. }
                    | Command::BeginPartEdit { .. }
            )
        {
            return Err("正在編輯零件，請先完成或取消零件編輯".into());
        }
        Ok(())
    }

    fn guard_shared_hole_edit(&self, cmd: &Command) -> Result<(), String> {
        // 共用孔草圖編輯期間：原文件收起來了，零件庫／孔／組裝管理與
        // 開新文件都不能在編輯場景裡做；草圖編輯指令照常可用。
        if self.shared_hole_edit.is_some() && is_scene_command(cmd) {
            return Err("正在編輯共用孔草圖，請先完成或取消編輯".into());
        }
        if self.shared_hole_edit.is_some()
            && matches!(
                cmd,
                Command::NewDoc
                    | Command::ImportAssembly { .. }
                    | Command::ReimportAssembly { .. }
                    | Command::SetInstanceHidden { .. }
                    | Command::SetExplode { .. }
                    | Command::SetExplodeObjects { .. }
                    | Command::SetExplodeOverride { .. }
                    | Command::UpsertAnimClip { .. }
                    | Command::SetInstanceMatrix { .. }
                    | Command::DeleteAnimClip { .. }
                    | Command::MoveAnimClip { .. }
                    | Command::ApplyAnimPose { .. }
                    | Command::SetPhysics { .. }
                    | Command::UpsertInteractNode { .. }
                    | Command::DeleteInteractNode { .. }
                    | Command::ApplyInteractPose { .. }
                    | Command::SetInteractCamera { .. }
                    | Command::SetInteractPlaces { .. }
                    | Command::SetGuide { .. }
                    | Command::SetRig { .. }
                    | Command::BuildFigure { .. }
                    | Command::AddPartToLibrary { .. }
                    | Command::AddSolidToLibrary { .. }
                    | Command::RenamePart { .. }
                    | Command::SetPartColor { .. }
                    | Command::DeletePart { .. }
                    | Command::DeleteCustomMaterial { .. }
                    | Command::UpsertCustomMaterial { .. }
                    | Command::AddInstance { .. }
                    | Command::ReimportPart { .. }
                    | Command::BeginPartEdit { .. }
                    // 共用孔草圖編輯可以巢狀在零件編輯裡（0.23.1）：
                    // 完成／取消零件編輯要等草圖編輯結束，免得還原
                    // 順序把兩個編輯場景的原文件弄混
                    | Command::SavePartEdit { .. }
                    | Command::CancelPartEdit
                    | Command::AddHoleSpec { .. }
                    | Command::UpdateHoleSpec { .. }
                    | Command::DeleteHoleSpec { .. }
                    | Command::AddHole { .. }
                    | Command::DeleteHole { .. }
                    | Command::SetHoleSpec { .. }
                    | Command::ReplaceHoleSpec { .. }
                    | Command::CaptureSharedHole { .. }
                    | Command::RenameSharedHole { .. }
                    | Command::DeleteSharedHole { .. }
                    | Command::ApplySharedHole { .. }
                    | Command::DeleteSharedHoleUse { .. }
                    | Command::UpdateSharedHole { .. }
                    | Command::BeginSharedHoleEdit { .. }
            )
        {
            return Err("正在編輯共用孔草圖，請先完成或取消編輯".into());
        }
        Ok(())
    }

    /// 演練用的複本：內容一樣，沒有復原紀錄。
    fn rehearsal(&self) -> Session {
        Session {
            doc: self.doc.clone(),
            history: History::default(),
            selection: self.selection.clone(),
            dirty: self.dirty,
            clipboard: self.clipboard.clone(),
            paste_count: self.paste_count,
            part_edit: None,
            shared_hole_edit: None,
            home: None,
        }
    }

    /// 預先演練指令會產生的新增或修改幾何（不修改當前工作階段狀態）。
    pub fn preview_geoms_for(&self, cmd: &Command) -> Result<Vec<Geom>, String> {
        Ok(self
            .preview_solids_for(cmd)?
            .into_iter()
            .map(|(g, _)| g)
            .collect())
    }

    /// 同 `preview_geoms_for`，但連同每個幾何的世界矩陣一起回傳。
    /// 布林結果的幾何在 host 座標系，渲染必須用這個 world，不能套草圖矩陣。
    pub fn preview_solids_for(&self, cmd: &Command) -> Result<Vec<(Geom, DMat4)>, String> {
        let existing: HashSet<String> = self
            .doc
            .flatten(true)
            .into_iter()
            .map(|f| geom_key(&f.geom))
            .collect();
        let mut staging = self.rehearsal();
        staging.execute(cmd.clone())?;
        Ok(staging
            .doc
            .flatten(false)
            .into_iter()
            .filter(|f| !existing.contains(&geom_key(&f.geom)))
            .map(|f| (f.geom.clone().into_owned(), f.world))
            .collect())
    }

    /// 經由幾何核心驗證成功後再提交指令與 Undo 歷程（失敗時完全保持原狀）。
    pub fn execute_checked(
        &mut self,
        kernel: &mut dyn GeometryKernel,
        cmd: Command,
    ) -> Result<String, String> {
        let geoms = self.preview_geoms_for(&cmd)?;
        for g in &geoms {
            let _ = kernel_api::verified_mesh(kernel, g)?;
        }
        let msg = self.execute(cmd)?;
        self.refresh_faces(kernel);
        Ok(msg)
    }

    /// 同步執行的布林輔助（供無頭測試／CLI 使用；桌面端 UI 也可交給 KernelWorker 非同步算完再呼叫 Commit）。
    pub fn boolean_sync(
        &mut self,
        kernel: &mut dyn GeometryKernel,
        op: BoolOp,
        ids: Vec<String>,
    ) -> Result<String, String> {
        self.refuse_locked(&ids)?;
        let (geom, t, color, mat) = self.doc.make_boolean(op, &ids)?;
        if geom.has_mesh() {
            return Err("含網格物件請走 mesh_boolean 路徑".into());
        }
        // 嚴格布林（0.37.0）：結果超出運算元體積界限就回滾，文件不變。
        kernel_api::strict_boolean_mesh(kernel, op, &geom)?;
        self.history.push(&self.doc.to_data());
        let models = self.doc.model_frames();
        let nid = self.doc.commit_boolean(op, &ids, geom, t, color, mat);
        self.doc.sync_models(&models);
        self.selection = vec![nid];
        self.dirty = true;
        Ok(format!("{}完成", op.display_name()))
    }
}

// 分派 predicate 與 exec/ 各檔的 match arm 一一對應：新增 Command
// 要同步這裡與對應 exec_* 的路由清單，漏分派會在 execute unreachable。
fn is_io_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::NewDoc |
        Command::AddPrim { .. } |
        Command::AddMesh { .. } |
        Command::ReplaceMesh { .. } |
        Command::ImportGlb { .. } |
        Command::ConvertMeshes { .. } |
        Command::ImportStepSingle { .. } |
        Command::ImportStepAssembly { .. }
    )
}

fn is_assembly_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::ImportAssembly { .. } |
        Command::ReimportAssembly { .. } |
        Command::SetInstanceHidden { .. } |
        Command::SetExplode { .. } |
        Command::SetExplodeObjects { .. } |
        Command::UpsertAnimClip { .. } |
        Command::SetInstanceMatrix { .. } |
        Command::DeleteAnimClip { .. } |
        Command::MoveAnimClip { .. } |
        Command::ApplyAnimPose { .. } |
        Command::SetPhysics { .. } |
        Command::SetExplodeOverride { .. }
    )
}

fn is_interact_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::UpsertInteractNode { .. } |
        Command::DeleteInteractNode { .. } |
        Command::SetInteractLogic { .. } |
        Command::SetInteractCamera { .. } |
        Command::SetInteractPlaces { .. } |
        Command::SetGuide { .. } |
        Command::SetRig { .. } |
        Command::BuildFigure { .. } |
        Command::ApplyInteractPose { .. }
    )
}

fn is_scene_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::AddScene { .. } |
        Command::SetInScene { .. } |
        Command::UnshareModels { .. } |
        Command::DeleteScene { .. } |
        Command::RenameScene { .. } |
        Command::MoveScene { .. } |
        Command::SetStartScene { .. } |
        Command::SwitchScene { .. }
    )
}

fn is_library_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::AddPartToLibrary { .. } |
        Command::AddSolidToLibrary { .. } |
        Command::RenamePart { .. } |
        Command::SetPartColor { .. } |
        Command::DeletePart { .. } |
        Command::AddInstance { .. } |
        Command::ReimportPart { .. } |
        Command::BeginPartEdit { .. } |
        Command::SavePartEdit { .. } |
        Command::CancelPartEdit
    )
}

fn is_holes_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::AddHoleSpec { .. } |
        Command::UpdateHoleSpec { .. } |
        Command::DeleteHoleSpec { .. } |
        Command::AddHole { .. } |
        Command::DeleteHole { .. } |
        Command::SetHoleSpec { .. } |
        Command::ReplaceHoleSpec { .. } |
        Command::CaptureSharedHole { .. } |
        Command::RenameSharedHole { .. } |
        Command::DeleteSharedHole { .. } |
        Command::ApplySharedHole { .. } |
        Command::DeleteSharedHoleUse { .. } |
        Command::UpdateSharedHole { .. } |
        Command::BeginSharedHoleEdit { .. } |
        Command::SaveSharedHoleEdit |
        Command::CancelSharedHoleEdit
    )
}

fn is_modeling_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Import123dx { .. } |
        Command::Translate { .. } |
        Command::Rotate { .. } |
        Command::Scale { .. } |
        Command::SmartScale { .. } |
        Command::SmartScaleWorld { .. } |
        Command::SketchSmartScale { .. } |
        Command::SetTransform { .. } |
        Command::Align { .. } |
        Command::SnapFace { .. } |
        Command::SetPrimParams { .. } |
        Command::SetColor { .. } |
        Command::SetMaterial { .. } |
        Command::SetFacePaints { .. } |
        Command::DeleteCustomMaterial { .. } |
        Command::UpsertCustomMaterial { .. } |
        Command::SetHidden { .. } |
        Command::ShowAll |
        Command::Rename { .. } |
        Command::SetProps { .. } |
        Command::Delete { .. } |
        Command::Copy { .. } |
        Command::Paste |
        Command::Duplicate { .. } |
        Command::Pattern { .. } |
        Command::Group { .. } |
        Command::Ungroup { .. } |
        Command::CommitBooleanMesh { .. }
    )
}

fn is_sketch_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::AddSketch { .. } |
        Command::AddSketches { .. } |
        Command::AutoConstrain { .. } |
        Command::AddFacePrim { .. } |
        Command::SetSketchEntities { .. } |
        Command::DivideFace { .. } |
        Command::SetRegionFill { .. } |
        Command::Erase { .. } |
        Command::AddConstraint { .. } |
        Command::RemoveConstraint { .. } |
        Command::UpdateDimension { .. } |
        Command::StretchSketchEdge { .. } |
        Command::MoveSketchPoint { .. } |
        Command::SetConstraintEnabled { .. } |
        Command::SetConstraintReference { .. } |
        Command::AddConstraintReplacing { .. } |
        Command::Import2d { .. } |
        Command::FaceToSketch { .. }
    )
}

fn is_feature_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::ExtrudeSketch { .. } |
        Command::ExtrudeLines { .. } |
        Command::RevolveSketch { .. } |
        Command::TextExtrude { .. } |
        Command::FaceExtrude { .. } |
        Command::Fillet { .. } |
        Command::Chamfer { .. } |
        Command::Shell { .. } |
        Command::EdgeTweak { .. } |
        Command::AddAnnotation { .. } |
        Command::RemoveAnnotation { .. } |
        Command::ClearAnnotations |
        Command::ClearConstruct |
        Command::AddNurbs { .. } |
        Command::SetNurbs { .. }
    )
}

#[cfg(test)]
mod interact_tests;
#[cfg(test)]
mod erase_tests;
#[cfg(test)]
mod scenes_tests;
#[cfg(test)]
mod smart_scale_tests;
#[cfg(test)]
mod tests;
