//! L2 文件模型：節點樹、.d123 v1/v2/v3 存讀檔、Undo/Redo、群組與實體運算建立（純 Rust，不依賴核心）。
//! 節點型別在 node.rs、編輯方法在 edit.rs、零件庫在 library.rs、
//! 孔在 holes.rs/thread.rs/hole_ops.rs、攤平與爆炸在 flatten.rs、
//! 存讀檔與 History 在 serde_io.rs；本檔只留 Doc 結構、id 與變換
//! 輔助、重新匯出。公開路徑一律走根目錄（`doc::SceneNode` 等）。
pub mod anim;
pub mod anim_export;
pub mod annot;
mod build;
mod build_settle;
pub mod construction;
pub mod face_link;
mod face_paints;
pub mod pattern;

mod edit;
mod figure;
mod flatten;
mod hole_ops;
mod holes;
mod interact;
mod library;
mod logic;
mod mark;
mod node;
mod open;
mod places;
mod props;
mod scenes;
pub mod scenes_export;
pub mod schedule;
mod section_view;
mod sheet;
mod guide;
mod guide_export;
mod serde_io;
mod storey;
mod thread;
mod world_axes;

pub use build::BuildFrames;
pub use flatten::{EXPLODE_PERCENT_MAX, ExplodeOverride};
pub use face_link::{FaceLink, HostFrames, RegionFill, StaleFace};
pub use figure::{Figure, FigurePlan};
pub use guide::StepLook;
pub use holes::{HoleCountersink, HoleDepth, HoleFeature, HoleTarget,
                SharedHole, SharedHoleFeature, SharedHoleTarget};
pub use mark::{Mark, Tag};
pub use storey::{Storey, Storeys};
pub use library::{InstanceNode, PartLibrary, PartLibraryEntry};
pub use logic::{LOGIC_AXES, logic_axes, logic_object};
pub use node::{AssemblyInstance, AssemblyNode, AssemblyProto, AutoName,
               FlatSketch, FlatSolid, GroupNode, SceneNode, SketchNode,
               SolidNode};
pub use places::{Route, RouteBy, entry_key};
pub use props::Prop;
pub use scenes::{DEFAULT_SCENE_NAME, MAIN_SCENE, ModelFrames, SceneContent, SceneSet, SceneSlot, SceneView};
pub use section_view::SectionView;
pub use sheet::{Paper, Sheet, SheetDim, SheetDir, SheetView, SheetViewKind};
pub use serde_io::{DocData, History, ProjectFile};
pub use thread::{FALLBACK_THREAD_TURNS, HoleSpec, ThreadCut, ThreadPreset,
                 ThreadProfile, THREAD_PRESETS, suggested_thread_turns,
                 thread_preset};
pub(crate) use holes::{apply_holes, apply_shared_holes, clone_holes_fresh,
                       clone_shared_holes_fresh, entities_bbox_center,
                       transform_hole, transform_shared_hole,
                       translate_entities};
pub(crate) use node::{NODE_AUTO_KEYS, bool_name_key, is_false, is_zero};

use crate::annot::Annotation;
use geom::{CustomMaterial, LengthUnit, Quat, StoredTexture, Transform, Vec2, Vec3};
use glam::{DMat4, DQuat, DVec3, EulerRot};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use geom::{BoolOp, Geom, MaterialSpec, Operand, ProfileRef, SketchEntity};
#[cfg(test)]
use geom::sketch_constraints::SketchConstraint;
#[cfg(test)]
use std::collections::HashSet;

pub const DEFAULT_COLOR: &str = "#8aa4c2";

pub(crate) static ID_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn new_id(prefix: &str) -> String {
    let n = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{n}")
}


pub fn t_to_mat(t: &Transform) -> DMat4 {
    DMat4::from_scale_rotation_translation(
        DVec3::from_array(t.s),
        DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize(),
        DVec3::from_array(t.p),
    )
}

pub fn mat_to_t(m: DMat4) -> Transform {
    let (s, q, p) = m.to_scale_rotation_translation();
    let rnd = |v: f64| {
        if (v - v.round()).abs() < 1e-9 {
            v.round()
        } else {
            v
        }
    };
    Transform {
        p: [rnd(p.x), rnd(p.y), rnd(p.z)],
        q: [q.x, q.y, q.z, q.w] as Quat,
        s: [rnd(s.x), rnd(s.y), rnd(s.z)],
    }
}

/// 面貼齊：旋轉使來源面外法向 `from_normal` 與目標面外法向 `to_normal` 相反，
/// 再平移使來源點與目標點重合（行為對齊 V16 `snapFaceToFace`）。
pub fn snap_face_to_face(
    t: &Transform,
    from_point: Vec3,
    from_normal: Vec3,
    to_point: Vec3,
    to_normal: Vec3,
) -> Transform {
    let from = DVec3::from_array(from_normal).normalize_or(DVec3::Z);
    let to = -DVec3::from_array(to_normal).normalize_or(DVec3::Z);
    let w = from.dot(to) + 1.0;
    let r = if w < 1e-9 {
        // 兩向量恰好相反：繞固定的垂直軸轉 180°
        let axis = if from.x.abs() > from.z.abs() {
            DVec3::new(-from.y, from.x, 0.0)
        } else {
            DVec3::new(0.0, -from.z, from.y)
        };
        DQuat::from_axis_angle(axis.normalize(), std::f64::consts::PI)
    } else {
        let c = from.cross(to);
        DQuat::from_xyzw(c.x, c.y, c.z, w).normalize()
    };
    let p =
        r * (DVec3::from_array(t.p) - DVec3::from_array(from_point)) + DVec3::from_array(to_point);
    let q = (r * DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize()).normalize();
    Transform {
        p: p.to_array(),
        q: [q.x, q.y, q.z, q.w],
        s: t.s,
    }
}

pub fn euler_deg_to_quat(deg: Vec3) -> Quat {
    let q = DQuat::from_euler(
        EulerRot::XYZ,
        deg[0].to_radians(),
        deg[1].to_radians(),
        deg[2].to_radians(),
    )
    .normalize();
    [q.x, q.y, q.z, q.w]
}

pub fn quat_to_euler_deg(q: Quat) -> Vec3 {
    let dq = DQuat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
    let (rx, ry, rz) = dq.to_euler(EulerRot::XYZ);
    let clean = |v: f64| {
        let d = v.to_degrees();
        if d.abs() < 1e-6 {
            0.0
        } else {
            (d * 1000.0).round() / 1000.0
        }
    };
    [clean(rx), clean(ry), clean(rz)]
}


// Doc 是文件唯一狀態根：節點樹＋零件庫＋孔規格庫＋共用孔定義＋標註。
// 編輯一律經 session 的 Command 進來（Undo 以整份 Doc 快照為單位），
// UI 不直接改 Doc 欄位（repo AGENTS.md 耦合規則）。
#[derive(Clone, Default)]
pub struct Doc {
    pub nodes: Vec<SceneNode>,
    pub annotations: Vec<Annotation>,
    pub part_library: PartLibrary,
    /// 共用孔規格庫（V0.20 階段 4），存 `.d123`，見 `DocData::hole_specs`。
    pub hole_specs: Vec<HoleSpec>,
    /// 爆炸百分比 0..=100（V0.19 階段 3），存 `.d123`，見 `DocData::explode_percent`。
    pub explode_percent: f64,
    /// 參與爆炸的一般物件 id，見 `DocData::explode_ids`。
    pub explode_ids: Vec<String>,
    /// 一般物件的爆炸方向覆寫，見 `DocData::explode_overrides`。
    pub explode_overrides: BTreeMap<String, ExplodeOverride>,
    /// 標記清單，跨場景（見 mark.rs）。
    pub tags: Vec<Tag>,
    /// 顯示單位（0.26.0），見 `DocData::display_unit`。
    pub display_unit: LengthUnit,
    /// 自訂材質定義（0.29.0），見 `DocData::custom_materials`。
    pub custom_materials: Vec<CustomMaterial>,
    /// 保留貼圖本體（0.29.0），見 `DocData::textures`。
    pub textures: Vec<StoredTexture>,
    /// 動畫段落（0.32.0），見 `DocData::anim_clips`。
    pub anim_clips: Vec<geom::anim::AnimClip>,
    /// 剛體物理設定（0.35.0），見 `DocData::physics`。
    pub physics: geom::physics::PhysicsSetup,
    /// 互動節點，見 `DocData::interact`。
    pub interact: geom::interact::InteractSetup,
    /// 解說步驟，跨場景（見 guide.rs）。
    pub guide: geom::guide::Guide,
    /// 人物的骨架與動作，跨場景（見 figure.rs）。
    pub rigs: Vec<std::sync::Arc<geom::figure::Rig>>,
    /// 場景清單與沒在編輯的場景（見 scenes.rs）；`guide` 以上欄位是正在編輯的場景。
    pub(crate) scenes: SceneSet,
    /// 正在編輯的場景裡共用模型的物件，見 scenes/links.rs。
    pub(crate) links: scenes::Links,
    /// 正在編輯的場景的樓層，見 storey.rs。
    pub(crate) storeys: Storeys,
    /// 正在編輯的場景存檔的剖面，見 section_view.rs。
    pub(crate) sections: Vec<SectionView>,
    /// 正在編輯的場景的圖紙，見 sheet.rs。
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) counters: HashMap<String, u32>,
    /// 打開編輯中的群組，由外到內；不存檔（見 open.rs）。
    pub(crate) open: Vec<open::Opened>,
}

pub fn vec2_zero() -> Vec2 {
    [0.0, 0.0]
}

#[cfg(test)]
mod tests;
