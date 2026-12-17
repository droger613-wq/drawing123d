//! L2 文件模型：節點樹、.d123 v1/v2/v3 存讀檔、Undo/Redo、群組與實體運算建立（純 Rust，不依賴核心）。
pub mod anim;
pub mod anim_export;
pub mod annot;
pub mod pattern;

use annot::{Annotation, AnnotationKind};
use geom::{
    BoolOp, CustomMaterial, Geom, LengthUnit, MaterialSpec, Operand, PrimKind, ProfileRef, Quat,
    SketchEntity, StoredTexture, Transform, Vec2, Vec3, sketch_constraints::SketchConstraint,
};
use glam::{DMat4, DQuat, DVec3, EulerRot};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

pub const DEFAULT_COLOR: &str = "#8aa4c2";

static ID_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn new_id(prefix: &str) -> String {
    let n = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{n}")
}

/// 把流水號推到檔內所有 `前綴_號碼` 之後，之後的 `new_id` 不會撞到已載入的物體。
fn reserve_ids(nodes: &[SceneNode]) {
    for n in nodes {
        reserve_id(n.id());
        match n {
            SceneNode::Group(g) => reserve_ids(&g.children),
            SceneNode::Assembly(a) => {
                for inst in &a.instances {
                    reserve_id(&inst.id);
                    for hole in &inst.holes {
                        reserve_id(&hole.id);
                    }
                    for hole in &inst.shared_holes {
                        reserve_id(&hole.id);
                    }
                }
            }
            SceneNode::Instance(i) => {
                for hole in &i.holes {
                    reserve_id(&hole.id);
                }
                for hole in &i.shared_holes {
                    reserve_id(&hole.id);
                }
            }
            SceneNode::Solid(sol) => {
                for hole in &sol.holes {
                    reserve_id(&hole.id);
                }
                for hole in &sol.shared_holes {
                    reserve_id(&hole.id);
                }
            }
            _ => {}
        }
    }
}

fn reserve_id(id: &str) {
    // 異常大的號碼流水號永遠走不到，忽略以免溢位
    if let Some((_, num)) = id.rsplit_once('_')
        && let Ok(v) = num.parse::<u64>()
        && v < u64::MAX / 2
    {
        ID_SEQ.fetch_max(v + 1, Ordering::Relaxed);
    }
}

/// 孔 id 與節點 id 共用同一命名空間：重複或空白的孔換新號；回傳換號數量。
fn dedupe_hole_ids(holes: &mut [HoleFeature], seen: &mut HashSet<String>) -> usize {
    let mut fixed = 0;
    for hole in holes {
        if hole.id.is_empty() || !seen.insert(hole.id.clone()) {
            hole.id = new_id("hole");
            seen.insert(hole.id.clone());
            fixed += 1;
        }
    }
    fixed
}

/// 共用孔已挖洞 id 比照孔 id：重複或空白換新號；回傳換號數量。
fn dedupe_shared_hole_ids(holes: &mut [SharedHoleFeature], seen: &mut HashSet<String>) -> usize {
    let mut fixed = 0;
    for hole in holes {
        if hole.id.is_empty() || !seen.insert(hole.id.clone()) {
            hole.id = new_id("shole");
            seen.insert(hole.id.clone());
            fixed += 1;
        }
    }
    fixed
}

/// 重複的 id 只保留第一個（依樹的先序，草圖宿主仍指向它），其餘換新號；回傳換號數量。
fn dedupe_ids(nodes: &mut [SceneNode], seen: &mut HashSet<String>) -> usize {
    let mut fixed = 0;
    for n in nodes {
        let (id, prefix) = match n {
            SceneNode::Solid(s) => (&mut s.id, "s"),
            SceneNode::Group(g) => (&mut g.id, "g"),
            SceneNode::Sketch(k) => (&mut k.id, "k"),
            SceneNode::Assembly(a) => (&mut a.id, "asm"),
            SceneNode::Instance(i) => (&mut i.id, "i"),
        };
        if !seen.insert(id.clone()) {
            *id = new_id(prefix);
            seen.insert(id.clone());
            fixed += 1;
        }
        match n {
            SceneNode::Group(g) => fixed += dedupe_ids(&mut g.children, seen),
            SceneNode::Assembly(a) => {
                // 實例 id 與節點 id 共用同一命名空間：重複或空白的實例換新號。
                // parent 指向舊 id 時仍指向第一個保留原 id 的實例，不需改寫。
                for inst in &mut a.instances {
                    if inst.id.is_empty() || !seen.insert(inst.id.clone()) {
                        inst.id = new_id("i");
                        seen.insert(inst.id.clone());
                        fixed += 1;
                    }
                    fixed += dedupe_hole_ids(&mut inst.holes, seen);
                    fixed += dedupe_shared_hole_ids(&mut inst.shared_holes, seen);
                }
            }
            SceneNode::Instance(i) => {
                fixed += dedupe_hole_ids(&mut i.holes, seen);
                fixed += dedupe_shared_hole_ids(&mut i.shared_holes, seen);
            }
            SceneNode::Solid(sol) => {
                fixed += dedupe_hole_ids(&mut sol.holes, seen);
                fixed += dedupe_shared_hole_ids(&mut sol.shared_holes, seen);
            }
            _ => {}
        }
    }
    fixed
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

/// 自動產生的名稱：翻譯 key 與編號。`name` 欄位仍保留產生當下的文字（給舊版讀檔與匯出用），
/// 顯示時改依目前語系查 `key`，所以切換語系後名稱會跟著變；改名後此欄位清除。
/// 這是場景節點既有機制（0.21.0 前就有）；零件庫條目／共用孔／孔規格
/// 不用它——預設名稱在建立當下以當時語言寫進 `name`、之後不隨語系變。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoName {
    pub key: String,
    pub index: u32,
}

impl AutoName {
    pub fn new(key: &str, index: u32) -> Self {
        Self {
            key: key.to_owned(),
            index,
        }
    }
}

/// 場景節點 auto 會用到的翻譯 key（基底型：「{基底} {編號}」）。
/// 0.21.1 曾把零件庫／共用孔／孔規格與 Instance 名稱也存成 auto token
/// （`panel.node.instance_of`、`panel.assembly.part`、
/// `panel.shared.default_name`、`panel.holes.default_name`、
/// `panel.holes.default_thread_name`，還帶 `arg` 欄位）；0.21.2 還原後
/// 載入這類檔案時，非本清單的節點 auto 一律清掉、只留 `name` 裡
/// 建立當下的實際名稱文字（零件庫等欄位的 `auto` 則由 serde 直接
/// 忽略未知欄位，同樣只留 `name`），存檔後回到原格式、不壞檔。
const NODE_AUTO_KEYS: &[&str] = &[
    "tool.prim_box.label",
    "tool.prim_sphere.label",
    "tool.prim_cylinder.label",
    "tool.prim_cone.label",
    "tool.prim_torus.label",
    "tool.prim_wedge.label",
    "tool.prim_prism.label",
    "tool.prim_pyramid.label",
    "tool.prim_hemisphere.label",
    "tool.prim_thread.label",
    "tool.face_rect.label",
    "tool.face_circle.label",
    "tool.face_ellipse.label",
    "tool.face_polygon.label",
    "panel.node.union_solid",
    "panel.node.cut_solid",
    "panel.node.common_solid",
    "panel.node.pushpull_solid",
    "panel.node.text_solid",
    "panel.node.extrude",
    "panel.node.revolve",
    "panel.node.sketch",
    "panel.node.group",
    "panel.node.nurbs",
];

/// 布林結果的翻譯 key（與 `BoolOp::display_name` 的中文對應）。
fn bool_name_key(op: BoolOp) -> &'static str {
    match op {
        BoolOp::Union => "panel.node.union_solid",
        BoolOp::Cut => "panel.node.cut_solid",
        BoolOp::Common => "panel.node.common_solid",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolidNode {
    pub id: String,
    pub name: String,
    /// 自動名稱（有值時顯示依語系查表）；沒有值表示匯入的名稱或使用者改過的名稱。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoName>,
    pub t: Transform,
    pub geom: Geom,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mat: Option<MaterialSpec>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// 螺紋孔（V0.21.2 起一般實體也能打，不必先變零件）：host-local，
    /// 只影響這個實體；規格引用共用 HoleSpec，深度可逐顆覆寫
    /// （見 `HoleFeature::depth_override`）。舊檔沒有此欄位時為空。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<HoleFeature>,
    /// 共用孔（草圖外型）已挖洞（V0.21）：host-local，只影響這個實體；
    /// 外型引用零件庫的共用孔定義，改定義全部一起重挖。舊檔沒有此欄位時為空。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_holes: Vec<SharedHoleFeature>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupNode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoName>,
    pub t: Transform,
    pub children: Vec<SceneNode>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchNode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoName>,
    pub t: Transform,
    pub entities: Vec<SketchEntity>,
    /// 2D 草圖約束（v0.18）。舊檔沒有此欄位時以空陣列補齊；空陣列不寫入檔案。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<SketchConstraint>,
    /// 匯入的「2D 面」封閉輪廓（可直接拉伸）；編輯圖元後即轉為一般草圖。
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "faceContours"
    )]
    pub face_contours: Option<Vec<Vec<Vec2>>>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "hostId")]
    pub host_id: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// STEP 組裝的原型（共用幾何定義）：實例以 `proto_id` 引用，STEP 資料只在節點存一份。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssemblyProto {
    pub proto_id: u32,
    /// 預留：名稱讀取鏈尚未擴充，目前為 `None`，顯示時用 proto_id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// STEP 組裝的一個實例：引用原型並帶自己的擺放矩陣（column-major，同 `StepAssemblyInstance`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssemblyInstance {
    pub id: String,
    pub proto_id: u32,
    pub matrix: [f64; 16],
    /// 預留：名稱讀取鏈尚未擴充，目前為 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 預留：父實例的 id（階層讀取鏈尚未擴充，目前為 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// 納入零件庫後連結到 `PartLibraryEntry`；flatten 時幾何／預設色改讀零件庫條目，
    /// 所以到零件庫編輯一次，全部連結的實例一起變。`None` 表示只用組裝自己的原型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_id: Option<String>,
    /// 孔特徵（階段 4 預留）：instance-local，只影響這個實例。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<HoleFeature>,
    /// 共用孔已挖洞（V0.21）：instance-local（原型座標），見 `SolidNode::shared_holes`。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_holes: Vec<SharedHoleFeature>,
    /// 爆炸方向覆寫（V0.19 階段 3，世界座標，不必是單位向量，顯示時正規化）；
    /// `None` 用預設方向（組裝中心 → 自己位置）。舊檔沒有此欄位時為 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explode_dir: Option<Vec3>,
    /// 爆炸最大距離覆寫（mm，100% 時的位移量）；`None` 用預設距離。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explode_dist: Option<f64>,
}

/// STEP 組裝節點（V0.19）：STEP blob 只存一份，實例共用原型，
/// 不像舊路徑每個實例各複製一份 STEP 資料成獨立 Solid。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssemblyNode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoName>,
    pub t: Transform,
    pub source_name: String,
    pub source_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// STEP 原始內容（整份組裝只存這一份）。
    pub data: String,
    pub protos: Vec<AssemblyProto>,
    pub instances: Vec<AssemblyInstance>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

/// 單顆螺孔的深度選擇（打孔當下選，比照共用孔每次挖時選）：
/// `Through` 貫穿、`Blind(mm)` 盲孔深（自打孔面起算）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleDepth {
    Through,
    Blind(f64),
}

impl HoleDepth {
    /// 換成刀具用的深度：`None` 貫穿、`Some(mm)` 盲孔。
    pub fn to_option(self) -> Option<f64> {
        match self {
            Self::Through => None,
            Self::Blind(d) => Some(d),
        }
    }

    fn is_valid(self) -> bool {
        match self {
            Self::Through => true,
            Self::Blind(d) => d.is_finite() && d > 0.0,
        }
    }
}

/// 孔特徵（V0.20 階段 4；V0.21.2 起一般實體也能打）：位置／方向是
/// 宿主局部座標（一般實體是實體局部、Instance 是原型局部），
/// `direction` 是打孔面的外法線；規格只引用共用 HoleSpec，不存孔徑
/// 等參數。因此孔只影響這一個宿主，改規格或批次換規格才會一次
/// 影響多顆孔。`depth_override` 是這顆孔自己的深度選擇（打孔當下
/// 選，預設帶規格值）：有值時以它為準、之後改規格深度不影響這顆；
/// `None`（舊檔的孔）用規格深度。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleFeature {
    pub id: String,
    pub position: Vec3,
    pub direction: Vec3,
    pub spec_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_override: Option<HoleDepth>,
}

impl HoleFeature {
    /// 這顆孔實際切削的深度：自己的覆寫優先，沒有覆寫用規格深度。
    /// `None` 貫穿、`Some(mm)` 盲孔。
    pub fn effective_depth(&self, spec: &HoleSpec) -> Option<f64> {
        match self.depth_override {
            Some(d) => d.to_option(),
            None => spec.depth,
        }
    }
}

/// 共用孔定義（V0.21，草圖外型）：零件庫不預先有孔數據——先在實體上
/// 以草圖擠出差集挖好孔，選該實體按「共用孔」把差集擠出的草圖外型
/// 擷取進零件庫（或選一張草圖直接擷取）。庫裡存的是平面草圖外型
/// （圖元＋約束＋區域選取點＋拔模角），不是圓孔參數，所以圓／矩形／
/// 異形都行。原點基準：擷取時把圖元平移到區域選取點（擠出 profile 的
/// `point`；草圖擷取用圖元外框中心）為原點，`point` 因此固定 `[0, 0]`，
/// 應用時草圖原點對到點擊點。編輯草圖存回後，全部引用它的已挖洞
/// 依新外型重新挖（flatten 時現組刀具，見 `apply_shared_holes`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedHole {
    pub id: String,
    pub name: String,
    pub entities: Vec<SketchEntity>,
    /// 草圖約束（擠出擷取時原約束已不在幾何裡，為空；草圖擷取／編輯後保留）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<SketchConstraint>,
    /// 區域選取點（擷取正規化後為原點 `[0, 0]`；編輯草圖不改它）。
    pub point: Vec2,
    /// 擠出拔模角（度）；擷取自差集擠出時沿用原值，草圖擷取為 0。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub draft: f64,
}

impl SharedHole {
    /// 檢查定義內容；錯誤訊息是中文，session 直接回傳給使用者。
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("共用孔名稱不可空白".into());
        }
        if self.entities.is_empty() {
            return Err("共用孔草圖沒有圖元，無法挖洞".into());
        }
        if self.point.iter().any(|v| !v.is_finite())
            || !self.draft.is_finite()
            || self.draft.abs() >= 89.0
        {
            return Err("共用孔草圖外型不正確".into());
        }
        if !entities_finite(&self.entities) {
            return Err("共用孔草圖外型不正確".into());
        }
        Ok(())
    }
}

/// 圖元座標／尺寸是否都是有限數值（壞檔防呆）。
fn entities_finite(entities: &[SketchEntity]) -> bool {
    entities.iter().all(|e| match e {
        SketchEntity::Line { a, b, .. } => a.iter().chain(b).all(|v| v.is_finite()),
        SketchEntity::Circle { c, r, .. } => {
            c.iter().all(|v| v.is_finite()) && r.is_finite() && *r > 0.0
        }
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            c.iter().all(|v| v.is_finite())
                && r.is_finite()
                && *r > 0.0
                && a0.is_finite()
                && a1.is_finite()
        }
        SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
            c.iter().all(|v| v.is_finite())
                && rx.is_finite()
                && *rx > 0.0
                && ry.is_finite()
                && *ry > 0.0
                && rot.is_finite()
        }
        SketchEntity::Spline { pts, .. } => {
            pts.len() >= 2 && pts.iter().flatten().all(|v| v.is_finite())
        }
    })
}

/// 把圖元整體平移 `d`（擷取正規化：區域選取點移到原點）。
fn translate_entities(entities: &mut [SketchEntity], d: Vec2) {
    fn mv(p: &mut Vec2, d: Vec2) {
        p[0] += d[0];
        p[1] += d[1];
    }
    for e in entities {
        match e {
            SketchEntity::Line { a, b, .. } => {
                mv(a, d);
                mv(b, d);
            }
            SketchEntity::Circle { c, .. }
            | SketchEntity::Arc { c, .. }
            | SketchEntity::Ellipse { c, .. } => mv(c, d),
            SketchEntity::Spline { pts, .. } => {
                for p in pts {
                    mv(p, d);
                }
            }
        }
    }
}

/// 圖元外框中心（草圖擷取的原點基準）；算不出來回 `None`。
fn entities_bbox_center(entities: &[SketchEntity]) -> Option<Vec2> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut grow = |p: Vec2| {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    };
    for e in entities {
        match e {
            SketchEntity::Line { a, b, .. } => {
                grow(*a);
                grow(*b);
            }
            SketchEntity::Circle { c, r, .. } | SketchEntity::Arc { c, r, .. } => {
                grow([c[0] - r, c[1] - r]);
                grow([c[0] + r, c[1] + r]);
            }
            SketchEntity::Ellipse { c, rx, ry, .. } => {
                let r = rx.max(*ry);
                grow([c[0] - r, c[1] - r]);
                grow([c[0] + r, c[1] + r]);
            }
            SketchEntity::Spline { pts, .. } => {
                for p in pts {
                    grow(*p);
                }
            }
        }
    }
    if lo.iter().chain(&hi).all(|v| v.is_finite()) {
        Some([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0])
    } else {
        None
    }
}

/// 圖元外框半寬／半高的較大者（刀具 margin 縮放用）；算不出來回 `None`。
fn entities_bbox_half_extent(entities: &[SketchEntity]) -> Option<f64> {
    let center = entities_bbox_center(entities)?;
    let mut extent = 0.0f64;
    for e in entities {
        let (c, r) = match e {
            SketchEntity::Line { a, b, .. } => {
                extent = extent
                    .max((a[0] - center[0]).abs())
                    .max((a[1] - center[1]).abs());
                extent = extent
                    .max((b[0] - center[0]).abs())
                    .max((b[1] - center[1]).abs());
                continue;
            }
            SketchEntity::Circle { c, r, .. } | SketchEntity::Arc { c, r, .. } => (*c, *r),
            SketchEntity::Ellipse { c, rx, ry, .. } => (*c, rx.max(*ry)),
            SketchEntity::Spline { pts, .. } => {
                for p in pts {
                    extent = extent
                        .max((p[0] - center[0]).abs())
                        .max((p[1] - center[1]).abs());
                }
                continue;
            }
        };
        extent = extent
            .max((c[0] - center[0]).abs() + r)
            .max((c[1] - center[1]).abs() + r);
    }
    Some(extent)
}

/// 共用孔的已挖洞（V0.21）：記來源共用孔 id＋位置／方向／面內基準／
/// 深度模式，編輯定義後依此重新挖。位置／方向是宿主局部座標
/// （一般實體是實體局部、Instance 是原型局部，與 `HoleFeature` 一致）；
/// `position` 是打孔面上的點（擷取的原孔是擠出起點平面上的區域點，
/// 可能在表面外側 embed 距離處，深度以此起算、孔底位置不變）；
/// `direction` 是打孔面外法線，`x_dir` 是草圖 +X 在宿主局部座標的
/// 方向（面內旋轉基準，存入時正交化）；`depth=None` 貫穿、
/// `Some(mm)` 盲孔深（自 `position` 起算，每次挖時選，不存進定義）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedHoleFeature {
    pub id: String,
    pub shared_id: String,
    pub position: Vec3,
    pub direction: Vec3,
    pub x_dir: Vec3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
}

/// 共用孔已挖洞的宿主：一般實體、Instance 節點、或組裝內實例。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedHoleTarget {
    Solid(String),
    Instance {
        assembly_id: Option<String>,
        instance_id: String,
    },
}

/// 螺紋孔的宿主（V0.21.2）：一般實體、Instance 節點、或組裝內實例，
/// 與 `SharedHoleTarget` 同形狀。舊的 `(assembly_id, instance_id)`
/// 簽名保留為 Instance 宿主的包裝（見 `Doc::holes_for` 等）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoleTarget {
    Solid(String),
    Instance {
        assembly_id: Option<String>,
        instance_id: String,
    },
}

impl HoleTarget {
    /// 舊簽名的 `(assembly_id, instance_id)` 換成 Instance 宿主。
    fn instance(assembly_id: Option<&str>, instance_id: &str) -> Self {
        Self::Instance {
            assembly_id: assembly_id.map(str::to_owned),
            instance_id: instance_id.to_owned(),
        }
    }
}

/// 沉孔／埋頭：`conical=false` 是平底沉孔（counterbore），
/// `true` 是錐形埋頭（countersink）；直徑是表面開口直徑。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleCountersink {
    pub diameter: f64,
    pub depth: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub conical: bool,
}

/// 螺紋牙型：實體螺紋（外螺紋）與螺紋孔（內螺紋牙溝）共用。
/// `Triangle` 是 60° 三角牙（公制 M／UNC／UNF），`Trapezoid`
/// 是 30° 梯形牙（Tr）。存進 `HoleSpec.profile` 時序列化為
/// `"triangle"`／`"trapezoid"`；舊檔沒有此欄位＝三角牙（見
/// `HoleSpec::effective_profile`，標示是 Tr 預設時推導梯形牙）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadProfile {
    #[default]
    Triangle,
    Trapezoid,
}

impl ThreadProfile {
    /// 實體螺紋 Thread prim 的 `profile` 參數值（0 三角／1 梯形）。
    pub fn external_param(self) -> f64 {
        match self {
            Self::Triangle => 0.0,
            Self::Trapezoid => 1.0,
        }
    }

    /// 內螺紋牙溝刀具 Thread prim 的 `profile` 參數值
    /// （2 三角牙溝／3 梯形牙溝，見 cadrum `internal_thread_cutter`）。
    pub fn internal_param(self) -> f64 {
        match self {
            Self::Triangle => 2.0,
            Self::Trapezoid => 3.0,
        }
    }

    /// CLI／automation 用的名稱（`"triangle"`／`"trapezoid"`）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Triangle => "triangle",
            Self::Trapezoid => "trapezoid",
        }
    }

    /// 由 CLI／automation 名稱解析；不認得回 `None`。
    pub fn from_str_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "triangle" => Some(Self::Triangle),
            "trapezoid" => Some(Self::Trapezoid),
            _ => None,
        }
    }
}

/// 內建螺紋規格：螺紋孔與實體螺紋共用同一份預設表
/// （`THREAD_PRESETS`），兩邊下拉項目一致。`nominal_diameter`
/// 是公稱徑（實體螺紋的外徑、螺孔牙溝切到的大徑），
/// `tap_drill_diameter` 是螺孔攻牙底孔徑（內螺紋小徑）建議值，
/// 選規格時自動帶入孔徑與螺距，使用者可再改孔徑。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreadPreset {
    /// 規格代號，例如 `M6`、`Tr12`、`#8-32`、`1/4-20`
    /// （CLI `preset` 與查表用，大小寫不敏感）。
    pub designation: &'static str,
    /// 下拉顯示與螺孔標示用的完整名稱，例如 `M6 × 1.0`、
    /// `Tr12 × 3`、`#8-32 UNC (4.17mm)`。兩邊下拉共用此字串。
    pub label: &'static str,
    /// 螺紋公稱直徑（mm）：實體外徑／螺孔大徑。
    pub nominal_diameter: f64,
    /// 螺距（mm）。
    pub pitch: f64,
    /// 攻牙底孔徑建議值（mm），即螺孔切削孔徑的預設值。
    pub tap_drill_diameter: f64,
    /// 牙型（M／UNC／UNF 三角牙，Tr 梯形牙）。
    pub profile: ThreadProfile,
}

impl ThreadPreset {
    /// 完整標示（下拉項目文字），例如 `M6 × 1.0`、`Tr12 × 3`。
    pub fn label(&self) -> String {
        self.label.to_owned()
    }

    /// 指定螺距的標示（選內建規格後改螺距時用），例如 `M6 × 0.75`；
    /// 螺距等於預設值時回完整標示（UNC／UNF 的 `(4.17mm)` 保留）。
    pub fn label_with_pitch(&self, pitch: f64) -> String {
        if (pitch - self.pitch).abs() < 1e-9 {
            self.label()
        } else {
            format!("{} × {}", self.designation, trim_pitch(pitch))
        }
    }
}

/// 螺距顯示：至少一位小數（1.0 不寫成 1），尾隨 0 去掉（1.25 保留）。
fn trim_pitch(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0');
    let s = if s.ends_with('.') {
        format!("{s}0")
    } else {
        s.to_owned()
    };
    s
}

/// 內建螺紋規格表（螺孔與實體螺紋共用，順序即兩邊下拉順序）：
/// M3–M20 粗牙、Tr 梯形牙、UNC／UNF（原實體螺紋表已有，
/// 共用後螺孔下拉一併出現，不刪減實體既有項目）。
///
/// 底孔徑：M 粗牙用標準攻牙底孔（約公稱徑−螺距，M14×2.0→12.0、
/// M16×2.0→14.0、M20×2.5→17.5）；Tr 梯形牙用內螺紋小徑
/// D1＝公稱徑−螺距（ISO 2901／DIN 103：Tr8×2→6.0、Tr10×2→8.0、
/// Tr12×3→9.0、Tr16×4→12.0、Tr20×4→16.0）；UNC／UNF 用標準
/// 75% 牙高攻牙底孔（#8-32→3.45、#10-24→3.80、1/4-20→5.11、
/// 5/16-18→6.53、3/8-16→7.94、1/2-13→10.72、1/4-28→5.41、
/// 3/8-24→8.43）。
pub const THREAD_PRESETS: [ThreadPreset; 23] = [
    ThreadPreset {
        designation: "M3",
        label: "M3 × 0.5",
        nominal_diameter: 3.0,
        pitch: 0.5,
        tap_drill_diameter: 2.5,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M4",
        label: "M4 × 0.7",
        nominal_diameter: 4.0,
        pitch: 0.7,
        tap_drill_diameter: 3.3,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M5",
        label: "M5 × 0.8",
        nominal_diameter: 5.0,
        pitch: 0.8,
        tap_drill_diameter: 4.2,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M6",
        label: "M6 × 1.0",
        nominal_diameter: 6.0,
        pitch: 1.0,
        tap_drill_diameter: 5.0,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M8",
        label: "M8 × 1.25",
        nominal_diameter: 8.0,
        pitch: 1.25,
        tap_drill_diameter: 6.8,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M10",
        label: "M10 × 1.5",
        nominal_diameter: 10.0,
        pitch: 1.5,
        tap_drill_diameter: 8.5,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M12",
        label: "M12 × 1.75",
        nominal_diameter: 12.0,
        pitch: 1.75,
        tap_drill_diameter: 10.2,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M14",
        label: "M14 × 2.0",
        nominal_diameter: 14.0,
        pitch: 2.0,
        tap_drill_diameter: 12.0,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M16",
        label: "M16 × 2.0",
        nominal_diameter: 16.0,
        pitch: 2.0,
        tap_drill_diameter: 14.0,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "M20",
        label: "M20 × 2.5",
        nominal_diameter: 20.0,
        pitch: 2.5,
        tap_drill_diameter: 17.5,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "Tr8",
        label: "Tr8 × 2",
        nominal_diameter: 8.0,
        pitch: 2.0,
        tap_drill_diameter: 6.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr10",
        label: "Tr10 × 2",
        nominal_diameter: 10.0,
        pitch: 2.0,
        tap_drill_diameter: 8.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr12",
        label: "Tr12 × 3",
        nominal_diameter: 12.0,
        pitch: 3.0,
        tap_drill_diameter: 9.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr16",
        label: "Tr16 × 4",
        nominal_diameter: 16.0,
        pitch: 4.0,
        tap_drill_diameter: 12.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "Tr20",
        label: "Tr20 × 4",
        nominal_diameter: 20.0,
        pitch: 4.0,
        tap_drill_diameter: 16.0,
        profile: ThreadProfile::Trapezoid,
    },
    ThreadPreset {
        designation: "#8-32",
        label: "#8-32 UNC (4.17mm)",
        nominal_diameter: 4.166,
        pitch: 0.794,
        tap_drill_diameter: 3.45,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "#10-24",
        label: "#10-24 UNC (4.83mm)",
        nominal_diameter: 4.826,
        pitch: 1.058,
        tap_drill_diameter: 3.80,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "1/4-20",
        label: "1/4\"-20 UNC (6.35mm)",
        nominal_diameter: 6.35,
        pitch: 1.27,
        tap_drill_diameter: 5.11,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "5/16-18",
        label: "5/16\"-18 UNC (7.94mm)",
        nominal_diameter: 7.938,
        pitch: 1.411,
        tap_drill_diameter: 6.53,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "3/8-16",
        label: "3/8\"-16 UNC (9.53mm)",
        nominal_diameter: 9.525,
        pitch: 1.588,
        tap_drill_diameter: 7.94,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "1/2-13",
        label: "1/2\"-13 UNC (12.7mm)",
        nominal_diameter: 12.7,
        pitch: 1.954,
        tap_drill_diameter: 10.72,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "1/4-28",
        label: "1/4\"-28 UNF (6.35mm)",
        nominal_diameter: 6.35,
        pitch: 0.907,
        tap_drill_diameter: 5.41,
        profile: ThreadProfile::Triangle,
    },
    ThreadPreset {
        designation: "3/8-24",
        label: "3/8\"-24 UNF (9.53mm)",
        nominal_diameter: 9.525,
        pitch: 1.058,
        tap_drill_diameter: 8.43,
        profile: ThreadProfile::Triangle,
    },
];

/// 以代號或完整標示查內建規格（大小寫不敏感，`m6`、`Tr12`、
/// `Tr12 × 3`、`#8-32` 都可）；查不到回 `None`。
pub fn thread_preset(designation: &str) -> Option<&'static ThreadPreset> {
    let d = designation.trim();
    THREAD_PRESETS
        .iter()
        .find(|p| p.designation.eq_ignore_ascii_case(d) || p.label.eq_ignore_ascii_case(d))
}

/// 螺紋孔規格（V0.21 起 HoleSpec 改為螺紋專用；V0.20 是一般圓孔規格）：
/// 一份命名規格可被全檔案多顆孔引用，先設定好存起來，之後按命名孔
/// 點實體或 Instance 的面就照規格鑽。`diameter` 是攻牙底孔徑（內螺紋
/// 小徑），`thread` 是螺紋標示（例如 `M6 × 1.0`），`pitch` 是螺距（mm）。
/// 切削切真螺旋牙型：底孔為小徑，牙溝往外切到公稱徑
/// （大徑）附近；牙型（60° 三角／30° 梯形）與旋向（右／左）
/// 與實體螺紋對齊，存 `profile`／`left_hand`。公稱徑推導與
/// 退回底孔的條件見 `thread_profile`。實體螺紋的上下導角
/// （leadIn）不適用螺孔：導角是外螺紋兩端倒角方便旋入，
/// 螺孔入口倒角已由沉孔／埋頭（`countersink`）涵蓋，牙溝
/// 刀具在孔口外有 margin、孔底由深度決定，不另設導角。
/// `depth=None` 是貫穿，`Some(mm)` 是盲孔深（自打孔面起算）。
/// 沉孔／埋頭保留（螺孔也可加沉孔）。改這裡的內容，全部引用它的孔一起變。
///
/// 相容：不升 `.d123` 版本。舊檔規格只要有 `pitch`，
/// 載入後既有孔自動變真牙型（幾何會變，這是本版的預期行為）；
/// `pitch=None` 的舊檔遷移客製規格（螺距未知）維持只切底孔，
/// 編輯規格補上螺距後即切真牙。`max_turns` 是後加的可選欄位
/// （比照 `pitch`）：舊檔沒有＝自動（依需要長度÷螺距算建議圈數），
/// 舊版 app 讀新檔會忽略它、照舊用固定上限切，不會拒絕檔案
/// （存回時自訂值遺失，與 `pitch` 的既有取捨相同）。
/// `profile`／`left_hand` 同理是後加可選欄位：舊檔沒有＝
/// 三角牙右旋（標示為 Tr 預設時推導梯形牙），不升版；
/// 舊版 app 讀含梯形／左旋規格的新檔會忽略兩欄、照三角牙
/// 右旋切（幾何不同但不拒絕檔案，存回時兩欄遺失）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleSpec {
    pub id: String,
    pub name: String,
    /// 攻牙底孔徑（mm），內螺紋小徑。
    pub diameter: f64,
    /// 螺紋標示（例如 `M6 × 1.0`）；舊檔遷移後為客製標示，不再為空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// 螺距（mm）；`None` 是舊檔遷移的客製規格（螺距未知）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countersink: Option<HoleCountersink>,
    /// 牙型切削圈數上限（自訂）：`None`＝自動，依這顆孔需要的
    /// 牙長（盲孔用深度、貫穿用估計宿主厚度）÷螺距算建議圈數
    /// （見 `suggested_thread_turns`／`effective_max_turns`）。
    /// 存規格而非全域設定：上限跟著命名規格走、隨 `.d123` 保存，
    /// 改規格全部引用孔一起變，與深度／螺距同一套語義。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<f64>,
    /// 牙型：`None`＝舊檔／未指定，依標示推導（Tr 預設→梯形牙，
    /// 其餘三角牙，見 `effective_profile`）；新建／編輯規格時
    /// UI／CLI 寫入明確值。舊檔沒有此欄位照常載入切削。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<ThreadProfile>,
    /// 左旋螺紋；`false`（舊檔缺欄位）＝右旋。
    #[serde(default, skip_serializing_if = "is_false")]
    pub left_hand: bool,
}

/// 真牙型切削參數（`HoleSpec::thread_profile` 回傳）：
/// 公稱徑（大徑）、螺距、牙型與旋向。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreadCut {
    pub nominal_diameter: f64,
    pub pitch: f64,
    pub profile: ThreadProfile,
    pub left_hand: bool,
}

/// 牙長估不出來時的圈數上限退路：貫穿孔估不出宿主厚度
/// （STEP 匯入等，見 `apply_holes`）且規格沒自訂上限時，
/// 牙型切前 `FALLBACK_THREAD_TURNS` 圈，之後的孔壁是底孔徑。
/// 160 圈涵蓋 100mm 厚 M6×1.0 貫穿（100 圈）這類常見厚件；
/// 估得出厚度／盲孔深度時上限改依建議值（自動）或自訂值，
/// 不再被這個固定值封頂。
pub const FALLBACK_THREAD_TURNS: f64 = 160.0;

/// 建議牙型圈數：需要的牙長（盲孔深度或貫穿宿主厚度，mm）
/// 除以螺距、無條件進位到整圈（至少 1 圈）。長度或螺距
/// 不合法（非有限、≤0）回 `None`，呼叫端退回
/// `FALLBACK_THREAD_TURNS`。UI 顯示建議值與自動上限共用此函式，
/// 保證畫面數字與實際切削一致。
pub fn suggested_thread_turns(length_mm: f64, pitch: f64) -> Option<f64> {
    if !length_mm.is_finite() || length_mm <= 0.0 || !pitch.is_finite() || pitch <= 0.0 {
        return None;
    }
    Some((length_mm / pitch).ceil().max(1.0))
}

impl HoleSpec {
    /// 公稱徑（大徑，mm）推導：優先對照內建規格表（標示等於
    /// 預設標示／代號，或以代號開頭，例如 `M6 × 0.75`、
    /// `Tr12 × 3`、`#8-32 UNC (4.17mm)`）；再解析標示開頭的
    /// `M<數字>`／`Tr<數字>`（`M10x1.5`、`m8`、`Tr16` 都可）；
    /// 標示沒有公稱徑（客製標示）時用「底孔徑＋螺距」——標準
    /// 攻牙底孔約為公稱徑減一個螺距（M6：5.0＋1.0＝6.0、
    /// Tr12：9.0＋3.0＝12.0）。螺距未知且標示也沒有公稱徑時
    /// 回 `None`。
    pub fn nominal_diameter(&self) -> Option<f64> {
        if let Some(thread) = &self.thread {
            let t = thread.trim();
            if let Some(p) = THREAD_PRESETS.iter().find(|p| {
                t.eq_ignore_ascii_case(p.label)
                    || t.eq_ignore_ascii_case(p.designation)
                    || t.get(..p.designation.len()).is_some_and(|head| {
                        head.eq_ignore_ascii_case(p.designation)
                            && t[p.designation.len()..]
                                .chars()
                                .next()
                                .is_some_and(|c| !c.is_ascii_digit() && c != '.')
                    })
            }) {
                return Some(p.nominal_diameter);
            }
            let rest = t
                .strip_prefix(['M', 'm'])
                .or_else(|| t.strip_prefix("Tr"))
                .or_else(|| t.strip_prefix("tr"))
                .or_else(|| t.strip_prefix("TR"));
            if let Some(rest) = rest {
                let num: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if let Ok(v) = num.parse::<f64>()
                    && v.is_finite()
                    && v > 0.0
                {
                    return Some(v);
                }
            }
        }
        self.pitch
            .filter(|p| p.is_finite() && *p > 0.0)
            .map(|p| self.diameter + p)
    }

    /// 生效牙型：規格明確存了 `profile` 用它；沒有（舊檔）
    /// 依標示推導——對照內建表（Tr 預設→梯形牙）或 `Tr` 開頭
    /// →梯形牙，其餘三角牙。
    pub fn effective_profile(&self) -> ThreadProfile {
        if let Some(profile) = self.profile {
            return profile;
        }
        if let Some(thread) = &self.thread {
            let t = thread.trim();
            if let Some(p) = thread_preset(t) {
                return p.profile;
            }
            if t.starts_with("Tr") || t.starts_with("tr") || t.starts_with("TR") {
                return ThreadProfile::Trapezoid;
            }
        }
        ThreadProfile::Triangle
    }

    /// 真牙型切削參數；`None` 表示退回只切底孔。
    /// 退回條件：螺距未知、公稱徑推不出來、底孔徑不小於公稱徑
    /// （牙高 ≤ 0）、牙高（(公稱徑−底孔徑)/2）超過 0.7 個螺距
    /// （底孔太小，牙溝截面會自交）、或螺距大於底孔徑（螺旋升角
    /// 過大，掃掠不穩）。ISO 粗牙與 Tr 梯形牙的牙高約 0.5 個
    /// 螺距，都在範圍內。
    pub fn thread_profile(&self) -> Option<ThreadCut> {
        let pitch = self.pitch.filter(|p| p.is_finite() && *p > 0.0)?;
        let nominal = self.nominal_diameter()?;
        let height = (nominal - self.diameter) / 2.0;
        if height <= 0.01 || height > 0.7 * pitch || pitch > self.diameter || self.diameter <= 0.4 {
            return None;
        }
        Some(ThreadCut {
            nominal_diameter: nominal,
            pitch,
            profile: self.effective_profile(),
            left_hand: self.left_hand,
        })
    }

    /// 這顆孔實際生效的牙型圈數上限：規格自訂值優先；自動
    /// （`max_turns=None`）依需要牙長 `needed_len`（盲孔深度／
    /// 貫穿估計宿主厚度，mm）算建議圈數；需要長度未知
    /// （貫穿估不出厚度）退回 `FALLBACK_THREAD_TURNS`。
    /// 實際切削圈數 = min(需要圈數, 本上限)，見 `apply_holes`。
    pub fn effective_max_turns(&self, needed_len: Option<f64>, pitch: f64) -> f64 {
        if let Some(turns) = self.max_turns.filter(|t| t.is_finite() && *t > 0.0) {
            return turns;
        }
        needed_len
            .and_then(|len| suggested_thread_turns(len, pitch))
            .unwrap_or(FALLBACK_THREAD_TURNS)
    }

    /// 牙型未切／只切前段時的中文提示（session 串在操作訊息後，
    /// core_msg 同步翻譯）；真牙型完整切削時回 `None`。
    /// `depth` 是這顆孔的實際深度（`None` 貫穿：宿主厚度未知，
    /// 不因牙數上限提示，限制寫在 help）。自動上限等於建議圈數，
    /// 盲孔永遠切滿、不提示；只有自訂上限小於需要圈數才提示。
    pub fn thread_notice(&self, depth: Option<f64>) -> Option<&'static str> {
        match self.thread_profile() {
            None => Some(if self.pitch.is_none() {
                "螺距未知，牙型未切削，僅切底孔（編輯規格補上螺距即可切真牙型）"
            } else {
                "底孔徑與公稱徑／螺距不合，牙型未切削，僅切底孔"
            }),
            Some(cut) => depth
                .filter(|d| *d > self.effective_max_turns(depth, cut.pitch) * cut.pitch)
                .map(|_| "牙數超過上限，牙型只切前段，其餘為底孔"),
        }
    }

    /// 檢查規格內容；錯誤訊息是中文，session 直接回傳給使用者。
    /// 不強制 `thread`／`pitch` 有值：舊檔遷移的客製規格螺距未知，
    /// 仍須能切削；新建／編輯走 `normalized` 會補上標示。
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("孔規格名稱不可空白".into());
        }
        if !self.diameter.is_finite() || self.diameter <= 0.0 {
            return Err("孔徑必須大於 0".into());
        }
        if let Some(thread) = &self.thread {
            if thread.trim().is_empty() {
                return Err("螺紋規格不可空白".into());
            }
            if thread.chars().count() > 80 {
                return Err("螺紋規格太長".into());
            }
        }
        if self.pitch.is_some_and(|p| !p.is_finite() || p <= 0.0) {
            return Err("螺距必須大於 0".into());
        }
        if self.depth.is_some_and(|d| !d.is_finite() || d <= 0.0) {
            return Err("孔深必須大於 0".into());
        }
        if self.max_turns.is_some_and(|t| !t.is_finite() || t <= 0.0) {
            return Err("牙型圈數上限必須大於 0".into());
        }
        if let Some(cs) = self.countersink {
            if !cs.diameter.is_finite() || cs.diameter <= self.diameter {
                return Err("沉孔直徑必須大於孔徑".into());
            }
            if !cs.depth.is_finite() || cs.depth <= 0.0 {
                return Err("沉孔深度必須大於 0".into());
            }
            if self.depth.is_some_and(|d| cs.depth >= d) {
                return Err("沉孔深度必須小於孔深".into());
            }
        }
        Ok(())
    }

    /// 客製螺紋標示存語言中立 token：有螺距寫 `custom × {螺距}`，
    /// 沒有（舊檔遷移）寫 `custom Ø{底孔徑}`；顯示時由 UI 依語系組字，
    /// 不把中文寫進檔案（英文介面才不會顯示中文標示）。
    fn custom_label(&self) -> String {
        match self.pitch {
            Some(pitch) => format!("custom × {}", trim_pitch(pitch)),
            None => {
                let d = format!("{:.3}", self.diameter);
                let d = d.trim_end_matches('0').trim_end_matches('.');
                format!("custom Ø{d}")
            }
        }
    }

    /// 舊檔已存的中文客製標示（`客製螺紋 × …`／`客製螺紋 Ø…`）
    /// 轉成語言中立 token；不是客製標示回 `None`（使用者自填標示不動）。
    fn canonical_custom_label(thread: &str) -> Option<String> {
        let rest = thread.strip_prefix("客製螺紋")?.trim_start();
        if rest.starts_with('×') || rest.starts_with('Ø') {
            Some(format!("custom {rest}"))
        } else {
            None
        }
    }

    fn normalized(mut self) -> Self {
        self.name = self.name.trim().to_owned();
        self.thread = self
            .thread
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        if let Some(canonical) = self
            .thread
            .as_deref()
            .and_then(Self::canonical_custom_label)
        {
            self.thread = Some(canonical);
        }
        if self.thread.is_none() {
            // 螺紋專用：沒有標示就補客製標示（舊檔遷移也走這裡）
            self.thread = Some(self.custom_label());
        }
        self
    }

    /// 舊檔遷移：一般孔規格（無螺紋標示）轉客製螺紋規格，
    /// 孔徑／深度／沉孔不動；螺距未知，牙型不切、僅切底孔。
    pub(crate) fn migrate_legacy(&mut self) {
        if self.thread.as_deref().is_none_or(|t| t.trim().is_empty()) {
            self.thread = Some(self.custom_label());
        } else if let Some(canonical) = self
            .thread
            .as_deref()
            .and_then(Self::canonical_custom_label)
        {
            // 舊檔存的中文客製標示轉語言中立 token，顯示時依語系組字
            self.thread = Some(canonical);
        }
    }
}

/// 孔座標套一個矩陣（編輯零件存回：實體世界擺放烘進幾何時，
/// 孔跟著換到原型座標）。位置套完整矩陣、方向套線性部分後
/// 正規化；盲孔深度沿孔軸的縮放倍率調整（等比縮放時精確，
/// 非等比時以孔軸方向的倍率近似）。
fn transform_hole(hole: &HoleFeature, m: DMat4) -> HoleFeature {
    if m == DMat4::IDENTITY {
        return hole.clone();
    }
    let dir = m.transform_vector3(DVec3::from_array(hole.direction));
    let scale = dir.length();
    HoleFeature {
        position: m
            .transform_point3(DVec3::from_array(hole.position))
            .to_array(),
        direction: dir.normalize_or_zero().to_array(),
        depth_override: hole.depth_override.map(|d| match d {
            HoleDepth::Through => HoleDepth::Through,
            HoleDepth::Blind(v) => HoleDepth::Blind(v * scale),
        }),
        ..hole.clone()
    }
}

/// 共用孔已挖洞座標套一個矩陣（比照 `transform_hole`，面內
/// 基準 `x_dir` 一併套並正交化回打孔面內）。
fn transform_shared_hole(hole: &SharedHoleFeature, m: DMat4) -> SharedHoleFeature {
    if m == DMat4::IDENTITY {
        return hole.clone();
    }
    let dir = m.transform_vector3(DVec3::from_array(hole.direction));
    let scale = dir.length();
    let direction = dir.normalize_or_zero();
    let x = m.transform_vector3(DVec3::from_array(hole.x_dir));
    let x_dir = (x - direction * x.dot(direction)).normalize_or_zero();
    SharedHoleFeature {
        position: m
            .transform_point3(DVec3::from_array(hole.position))
            .to_array(),
        direction: direction.to_array(),
        x_dir: if x_dir.length_squared() > 1e-18 {
            x_dir.to_array()
        } else {
            hole.x_dir
        },
        depth: hole.depth.map(|v| v * scale),
        ..hole.clone()
    }
}

/// 複製螺紋孔並換新 id（模板→Instance、實體→模板時用，
/// 避免與來源的孔 id 重複）。
fn clone_holes_fresh(holes: &[HoleFeature]) -> Vec<HoleFeature> {
    holes
        .iter()
        .map(|h| HoleFeature {
            id: new_id("hole"),
            ..h.clone()
        })
        .collect()
}

/// 複製共用孔已挖洞並換新 id（模板→Instance、實體→模板時用，
/// 避免與來源的洞 id 重複）。
fn clone_shared_holes_fresh(holes: &[SharedHoleFeature]) -> Vec<SharedHoleFeature> {
    holes
        .iter()
        .map(|h| SharedHoleFeature {
            id: new_id("shole"),
            ..h.clone()
        })
        .collect()
}

/// 零件庫的一個零件：單一實體定義，所有引用它的 Instance 共用這一份幾何。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartLibraryEntry {
    pub part_id: String,
    /// 顯示名稱（使用者可改）。
    pub name: String,
    /// 來源 STEP 檔名。
    pub source_name: String,
    pub source_step_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_step_path: Option<String>,
    pub proto_id: u32,
    /// STEP 原始內容。與規劃 3.1「幾何不複製進 .d123」的出入：階段 1 已把 blob 存進
    /// Assembly 節點，engine 快取是執行期暫存、不存檔就重開遺失；零件庫條目自帶一份
    /// blob 才能在來源組裝被刪後仍可用。每個零件只存一份，所有 Instance 共用引用，
    /// 不逐 Instance 複製。
    pub data: String,
    /// 預設顏色（hex）；`None` 沿用原型／預設色。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// 變零件當下實體上的螺紋孔模板（原型座標）：比照下面的共用孔
    /// 模板，零件 STEP 只存原始幾何、螺孔是 flatten 時現切的，不存
    /// 模板的話新 Instance 只剩 STEP 裡原有的孔。新增 Instance 時
    /// 複製一份（換新 id）繼承，改規格／批次換規格仍全部一起變。
    /// 舊檔沒有此欄位時為空（舊版一般實體不能打螺孔，不會有來源
    /// 實體的孔要繼承）；在 Instance 上另外打的孔是 instance-local，
    /// 不進模板、不被新 Instance 繼承。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<HoleFeature>,
    /// 變零件當下實體上的共用孔已挖洞模板（原型座標）：零件 STEP 只存
    /// 原始幾何、共用孔是 flatten 時現切的，不存模板的話新 Instance
    /// 只剩 STEP 裡原有的孔。新增 Instance 時複製一份（換新 id）繼承，
    /// 編輯共用孔草圖仍全部一起重挖。舊檔沒有此欄位時為空，
    /// `add_instance` 退回複製既有 Instance 的已挖洞。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_holes: Vec<SharedHoleFeature>,
}

/// 零件庫：一個 .d123 檔一份。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PartLibrary {
    pub parts: Vec<PartLibraryEntry>,
    /// 共用孔定義（V0.21 草圖外型）：與零件條目同在零件庫、呈現時以
    /// 標籤區分。舊檔沒有此欄位時為空；空清單不寫入檔案。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_holes: Vec<SharedHole>,
}

impl PartLibrary {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.shared_holes.is_empty()
    }

    pub fn get(&self, part_id: &str) -> Option<&PartLibraryEntry> {
        self.parts.iter().find(|p| p.part_id == part_id)
    }

    pub fn shared_hole(&self, shared_id: &str) -> Option<&SharedHole> {
        self.shared_holes.iter().find(|h| h.id == shared_id)
    }
}

/// 零件庫實例節點：指向零件庫零件，只存自己的擺放（Transform，與其他場景節點一致，
/// 可用既有移動／旋轉工具；規劃寫 matrix，改用 Transform 是與場景節點一致的最小做法）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstanceNode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoName>,
    pub t: Transform,
    pub part_id: String,
    /// 顏色覆寫；`None` 沿用零件預設色。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// 孔特徵（階段 4 預留）：instance-local，只影響這個 Instance。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<HoleFeature>,
    /// 共用孔已挖洞（V0.21）：instance-local（原型座標），見 `SolidNode::shared_holes`。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_holes: Vec<SharedHoleFeature>,
    /// 爆炸方向覆寫（V0.19 階段 3，世界座標）；`None` 用預設方向。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explode_dir: Option<Vec3>,
    /// 爆炸最大距離覆寫（mm）；`None` 用預設距離。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explode_dist: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SceneNode {
    Solid(SolidNode),
    Group(GroupNode),
    Sketch(SketchNode),
    Assembly(AssemblyNode),
    Instance(InstanceNode),
}

impl SceneNode {
    pub fn id(&self) -> &str {
        match self {
            Self::Solid(s) => &s.id,
            Self::Group(g) => &g.id,
            Self::Sketch(sk) => &sk.id,
            Self::Assembly(a) => &a.id,
            Self::Instance(i) => &i.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Solid(s) => &s.name,
            Self::Group(g) => &g.name,
            Self::Sketch(sk) => &sk.name,
            Self::Assembly(a) => &a.name,
            Self::Instance(i) => &i.name,
        }
    }

    pub fn transform(&self) -> &Transform {
        match self {
            Self::Solid(s) => &s.t,
            Self::Group(g) => &g.t,
            Self::Sketch(sk) => &sk.t,
            Self::Assembly(a) => &a.t,
            Self::Instance(i) => &i.t,
        }
    }

    pub fn transform_mut(&mut self) -> &mut Transform {
        match self {
            Self::Solid(s) => &mut s.t,
            Self::Group(g) => &mut g.t,
            Self::Sketch(sk) => &mut sk.t,
            Self::Assembly(a) => &mut a.t,
            Self::Instance(i) => &mut i.t,
        }
    }

    pub fn hidden(&self) -> bool {
        match self {
            Self::Solid(s) => s.hidden,
            Self::Group(g) => g.hidden,
            Self::Sketch(sk) => sk.hidden,
            Self::Assembly(a) => a.hidden,
            Self::Instance(i) => i.hidden,
        }
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        match self {
            Self::Solid(s) => s.hidden = hidden,
            Self::Group(g) => g.hidden = hidden,
            Self::Sketch(sk) => sk.hidden = hidden,
            Self::Assembly(a) => a.hidden = hidden,
            Self::Instance(i) => i.hidden = hidden,
        }
    }

    pub fn auto(&self) -> Option<&AutoName> {
        match self {
            Self::Solid(s) => s.auto.as_ref(),
            Self::Group(g) => g.auto.as_ref(),
            Self::Sketch(sk) => sk.auto.as_ref(),
            Self::Assembly(a) => a.auto.as_ref(),
            Self::Instance(i) => i.auto.as_ref(),
        }
    }

    pub fn set_auto(&mut self, auto: Option<AutoName>) {
        match self {
            Self::Solid(s) => s.auto = auto,
            Self::Group(g) => g.auto = auto,
            Self::Sketch(sk) => sk.auto = auto,
            Self::Assembly(a) => a.auto = auto,
            Self::Instance(i) => i.auto = auto,
        }
    }

    pub fn set_name(&mut self, name: String) {
        match self {
            Self::Solid(s) => s.name = name,
            Self::Group(g) => g.name = name,
            Self::Sketch(sk) => sk.name = name,
            Self::Assembly(a) => a.name = name,
            Self::Instance(i) => i.name = name,
        }
    }
}

/// 一般物件（實體／草圖／群組）的爆炸方向覆寫（0.33.5）：方向單位向量與
/// 最大距離 mm（`None` = 用預設距離）。組裝實例／零件的覆寫存在實例本身。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExplodeOverride {
    pub dir: Vec3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dist: Option<f64>,
}

/// 爆炸百分比上限（0.33.5 起可超過 100% 放大爆炸範圍）。
pub const EXPLODE_PERCENT_MAX: f64 = 300.0;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DocData {
    #[serde(default)]
    pub nodes: Vec<SceneNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    /// 零件庫（V0.19 階段 2）。舊檔沒有此欄位時為空；空零件庫不寫入檔案。
    #[serde(default, skip_serializing_if = "PartLibrary::is_empty")]
    pub part_library: PartLibrary,
    /// 共用孔規格庫（V0.20 階段 4）。舊檔沒有此欄位時為空；空庫不寫入檔案。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hole_specs: Vec<HoleSpec>,
    /// 爆炸百分比（V0.19 階段 3）：0 = 組裝位置，100 = 最大爆炸距離。
    /// 全文件共用一條滑桿，組裝實例與零件庫 Instance 一起爆炸；
    /// 舊檔沒有此欄位時為 0（不突然炸開），0 時不寫入檔案。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub explode_percent: f64,
    /// 參與爆炸的一般物件（頂層實體、草圖或群組的 id，0.24.1）：除了組裝實例與
    /// 零件，使用者選取兩個以上物件也能爆炸。空 = 只有組裝實例與零件爆炸；
    /// 舊檔沒有此欄位時為空，空時不寫入檔案。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explode_ids: Vec<String>,
    /// 一般物件的爆炸方向覆寫（0.33.5），key 是物件 id。空時不寫入。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub explode_overrides: BTreeMap<String, ExplodeOverride>,
    /// 顯示單位（0.26.0）：只影響顯示與輸入解讀，內部座標永遠是 mm。
    /// 舊檔沒有此欄位時為 mm；mm 時不寫入檔案，舊版程式讀新檔不受影響。
    #[serde(default, skip_serializing_if = "LengthUnit::is_mm")]
    pub display_unit: LengthUnit,
    /// 自訂材質定義（0.29.0，GLB 匯入 PBR）：文件級、多物件共用 id。
    /// 舊檔沒有此欄位時為空；空時不寫入。含此資料升版 9 保護。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_materials: Vec<CustomMaterial>,
    /// 保留貼圖本體（0.29.0，base64 原樣）：自訂材質槽位以 id 引用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<StoredTexture>,
    /// 動畫段落（0.32.0）：錄下的動作與起始姿態，不改模型位置。
    /// 舊檔沒有此欄位時為空；空時不寫入。含此資料升版 10 保護。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anim_clips: Vec<geom::anim::AnimClip>,
    /// 剛體物理設定（0.35.0）：固定／運動學／動態角色、關節限位與馬達。
    /// 舊檔沒有此欄位時為空；空時不寫入。含此資料或取樣烘焙段落升版 11。
    #[serde(default, skip_serializing_if = "geom::physics::PhysicsSetup::is_empty")]
    pub physics: geom::physics::PhysicsSetup,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectFile {
    pub format: String,
    pub version: u32,
    pub units: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    pub doc: DocData,
}

/// 攤平後的一個可繪製／可運算實體：一般 Solid 或組裝實例。
/// 組裝實例的 `geom` 是現組的 `Geom::Imported { part: Some(proto_id), .. }`（Owned），
/// 一般 Solid 則借用節點本身的 geom（Borrowed）。
#[derive(Clone, Debug)]
pub struct FlatSolid<'a> {
    /// Solid 節點 id，或組裝實例 id。
    pub id: &'a str,
    /// 物件名稱（匯出 3MF/GLB 用）：一般 Solid/Instance 用節點名；
    /// 組裝實例用實例名、原型名，缺則「零件 #n」。
    pub name: std::borrow::Cow<'a, str>,
    pub geom: std::borrow::Cow<'a, Geom>,
    pub color: std::borrow::Cow<'a, str>,
    pub mat: Option<&'a MaterialSpec>,
    pub world: DMat4,
    pub top_id: &'a str,
    /// `Some` 表示這是組裝實例（值同 `id`）；`None` 表示一般 Solid。
    pub instance_id: Option<&'a str>,
    /// 葉節點自身的隱藏狀態（Solid 的 hidden，或組裝節點／實例任一隱藏）；
    /// 不含祖先群組的隱藏（與舊 `node.hidden` 語義一致，供 automation query 回報）。
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub struct FlatSketch<'a> {
    pub node: &'a SketchNode,
    pub world: DMat4,
    pub top_id: &'a str,
}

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
    counters: HashMap<String, u32>,
}

impl Doc {
    pub fn next_name(&mut self, base: &str) -> String {
        let n = self.counters.entry(base.to_owned()).or_insert(0);
        *n += 1;
        format!("{base} {n}")
    }

    /// 自動名稱的編號。同時參考 key 與文字基底的計數並同步寫回，
    /// 讓舊檔裡已有的「方塊 5」之後產生的是「方塊 6」，不會重號。
    pub fn next_auto(&mut self, key: &str, base: &str) -> (String, AutoName) {
        let n = self
            .counters
            .get(key)
            .copied()
            .unwrap_or(0)
            .max(self.counters.get(base).copied().unwrap_or(0))
            + 1;
        self.counters.insert(key.to_owned(), n);
        self.counters.insert(base.to_owned(), n);
        (format!("{base} {n}"), AutoName::new(key, n))
    }

    pub fn get(&self, id: &str) -> Option<&SceneNode> {
        self.nodes.iter().find(|n| n.id() == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut SceneNode> {
        self.nodes.iter_mut().find(|n| n.id() == id)
    }

    pub fn find(&self, id: &str) -> Option<&SceneNode> {
        fn walk<'a>(list: &'a [SceneNode], id: &str) -> Option<&'a SceneNode> {
            for n in list {
                if n.id() == id {
                    return Some(n);
                }
                if let SceneNode::Group(g) = n
                    && let Some(hit) = walk(&g.children, id)
                {
                    return Some(hit);
                }
            }
            None
        }
        walk(&self.nodes, id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut SceneNode> {
        fn walk<'a>(list: &'a mut [SceneNode], id: &str) -> Option<&'a mut SceneNode> {
            for n in list {
                if n.id() == id {
                    return Some(n);
                }
                if let SceneNode::Group(g) = n
                    && let Some(hit) = walk(&mut g.children, id)
                {
                    return Some(hit);
                }
            }
            None
        }
        walk(&mut self.nodes, id)
    }

    pub fn top_of(&self, id: &str) -> Option<&SceneNode> {
        fn contains(n: &SceneNode, id: &str) -> bool {
            n.id() == id
                || match n {
                    SceneNode::Group(g) => g.children.iter().any(|c| contains(c, id)),
                    // 組裝實例 id 也算在該組裝（或其祖先群組）底下
                    SceneNode::Assembly(a) => a.instances.iter().any(|i| i.id == id),
                    _ => false,
                }
        }
        self.nodes.iter().find(|n| contains(n, id))
    }

    pub fn world_of(&self, id: &str) -> Option<DMat4> {
        fn walk(list: &[SceneNode], parent: DMat4, id: &str) -> Option<DMat4> {
            for n in list {
                let w = parent * t_to_mat(n.transform());
                if n.id() == id {
                    return Some(w);
                }
                match n {
                    SceneNode::Group(g) => {
                        if let Some(hit) = walk(&g.children, w, id) {
                            return Some(hit);
                        }
                    }
                    SceneNode::Assembly(a) => {
                        if let Some(inst) = a.instances.iter().find(|i| i.id == id) {
                            return Some(w * DMat4::from_cols_array(&inst.matrix));
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        walk(&self.nodes, DMat4::IDENTITY, id)
    }

    /// 非自動名稱的物體（匯入的檔名等）。
    pub fn add_solid(
        &mut self,
        geom: Geom,
        t: Transform,
        base_name: &str,
        color: Option<&str>,
    ) -> String {
        let name = self.next_name(base_name);
        self.push_solid(name, None, geom, t, color)
    }

    /// 自動名稱的物體（基本形體、草圖拉伸等）：`key` 是翻譯 key，`base_name` 是產生當下的文字。
    pub fn add_auto_solid(
        &mut self,
        geom: Geom,
        t: Transform,
        key: &str,
        base_name: &str,
        color: Option<&str>,
    ) -> String {
        let (name, auto) = self.next_auto(key, base_name);
        self.push_solid(name, Some(auto), geom, t, color)
    }

    fn push_solid(
        &mut self,
        name: String,
        auto: Option<AutoName>,
        geom: Geom,
        t: Transform,
        color: Option<&str>,
    ) -> String {
        let id = new_id("s");
        self.nodes.push(SceneNode::Solid(SolidNode {
            id: id.clone(),
            name,
            auto,
            t,
            geom,
            color: color.unwrap_or(DEFAULT_COLOR).to_owned(),
            mat: None,
            hidden: false,
            holes: Vec::new(),
            shared_holes: Vec::new(),
        }));
        id
    }

    /// `custom_name` 有值時用它（非自動）；沒有值時用自動的「草圖」名稱。
    pub fn add_sketch(
        &mut self,
        t: Transform,
        host_id: Option<String>,
        custom_name: Option<&str>,
        entities: Vec<SketchEntity>,
    ) -> String {
        match custom_name {
            Some(name) => self.push_sketch(name.to_owned(), None, t, host_id, entities),
            None => self.add_auto_sketch(t, host_id, "panel.node.sketch", "草圖", entities),
        }
    }

    /// 自動名稱的草圖（平面基本形體等）。
    pub fn add_auto_sketch(
        &mut self,
        t: Transform,
        host_id: Option<String>,
        key: &str,
        base_name: &str,
        entities: Vec<SketchEntity>,
    ) -> String {
        let (name, auto) = self.next_auto(key, base_name);
        self.push_sketch(name, Some(auto), t, host_id, entities)
    }

    fn push_sketch(
        &mut self,
        name: String,
        auto: Option<AutoName>,
        t: Transform,
        host_id: Option<String>,
        entities: Vec<SketchEntity>,
    ) -> String {
        let id = new_id("k");
        self.nodes.push(SceneNode::Sketch(SketchNode {
            id: id.clone(),
            name,
            auto,
            t,
            entities,
            constraints: Vec::new(),
            face_contours: None,
            host_id,
            hidden: false,
        }));
        id
    }

    /// 新增 STEP 組裝節點（V0.19）。`name` 是名稱基底，走 `next_name` 編號
    /// （同 `add_solid` 的非自動名稱慣例）；回傳節點 id（`asm_…`）。
    /// 實例 id：呼叫端已填的保留（session 產生，才能同時把 parent 索引換成 id），
    /// 空字串的在這裡補 `new_id("i")`；parent 指向不存在的實例時清為 `None`。
    /// UI 之後從 `assembly(id).instances` 讀實例 id 清單。
    pub fn add_assembly(
        &mut self,
        name: &str,
        source_name: String,
        source_hash: String,
        source_path: Option<String>,
        data: String,
        protos: Vec<AssemblyProto>,
        mut instances: Vec<AssemblyInstance>,
    ) -> String {
        for inst in &mut instances {
            if inst.id.is_empty() {
                inst.id = new_id("i");
            }
        }
        let known: HashSet<String> = instances.iter().map(|i| i.id.clone()).collect();
        for inst in &mut instances {
            if inst.parent.as_deref().is_some_and(|p| !known.contains(p)) {
                inst.parent = None;
            }
        }
        let id = new_id("asm");
        let name = self.next_name(name);
        self.nodes.push(SceneNode::Assembly(AssemblyNode {
            id: id.clone(),
            name,
            auto: None,
            t: Transform::default(),
            source_name,
            source_hash,
            source_path,
            data,
            protos,
            instances,
            hidden: false,
        }));
        id
    }

    /// 重新匯入組裝：保留節點 id／t／hidden／name／auto，換掉來源與原型／實例清單。
    /// 同 index 且同 proto_id 的實例保留舊的 hidden／color／name（與 id，讓選取與
    /// parent 引用不斷）；其餘實例用新資料（id 空白時補新號）。找不到組裝回 `false`。
    pub fn reimport_assembly(
        &mut self,
        id: &str,
        source_name: String,
        source_hash: String,
        source_path: Option<String>,
        data: String,
        protos: Vec<AssemblyProto>,
        mut instances: Vec<AssemblyInstance>,
    ) -> bool {
        let Some(old) = self.assembly(id).map(|a| a.instances.clone()) else {
            return false;
        };
        // 先決定每個新實例的最終 id（同 index+proto 沿用舊 id），parent 再依此 remap
        let mut id_map: HashMap<String, String> = HashMap::new();
        for (idx, inst) in instances.iter_mut().enumerate() {
            if inst.id.is_empty() {
                inst.id = new_id("i");
            }
            if let Some(prev) = old.get(idx).filter(|p| p.proto_id == inst.proto_id) {
                inst.hidden = prev.hidden;
                inst.color = prev.color.clone();
                inst.name = prev.name.clone();
                // 零件庫連結與孔特徵也保留（規劃 2.3：重新匯入保留零件庫連結）
                inst.part_id = prev.part_id.clone();
                inst.holes = prev.holes.clone();
                inst.shared_holes = prev.shared_holes.clone();
                // 爆炸方向／距離覆寫也保留（重新匯入不重置爆炸設定）
                inst.explode_dir = prev.explode_dir;
                inst.explode_dist = prev.explode_dist;
                id_map.insert(inst.id.clone(), prev.id.clone());
                inst.id = prev.id.clone();
            } else {
                id_map.insert(inst.id.clone(), inst.id.clone());
            }
        }
        for inst in &mut instances {
            inst.parent = inst.parent.as_ref().and_then(|p| id_map.get(p).cloned());
        }
        let Some(SceneNode::Assembly(a)) = self.find_mut(id) else {
            return false;
        };
        a.source_name = source_name;
        a.source_hash = source_hash;
        a.source_path = source_path;
        a.data = data;
        a.protos = protos;
        a.instances = instances;
        true
    }

    /// 設定單一組裝實例的隱藏狀態；組裝或實例不存在回 `false`。
    pub fn set_instance_hidden(
        &mut self,
        assembly_id: &str,
        instance_id: &str,
        hidden: bool,
    ) -> bool {
        let Some(SceneNode::Assembly(a)) = self.find_mut(assembly_id) else {
            return false;
        };
        let Some(inst) = a.instances.iter_mut().find(|i| i.id == instance_id) else {
            return false;
        };
        inst.hidden = hidden;
        true
    }

    /// 查詢組裝節點（遞迴進群組）；id 不是組裝時回 `None`。
    pub fn assembly(&self, id: &str) -> Option<&AssemblyNode> {
        match self.find(id) {
            Some(SceneNode::Assembly(a)) => Some(a),
            _ => None,
        }
    }

    /// 查詢零件庫條目；不存在回 `None`。
    pub fn part(&self, part_id: &str) -> Option<&PartLibraryEntry> {
        self.part_library.get(part_id)
    }

    /// 以來源 STEP 雜湊＋原型編號查零件庫（判斷這個原型是否已納入零件庫）。
    pub fn part_for_proto(
        &self,
        source_step_hash: &str,
        proto_id: u32,
    ) -> Option<&PartLibraryEntry> {
        self.part_library
            .parts
            .iter()
            .find(|p| p.source_step_hash == source_step_hash && p.proto_id == proto_id)
    }

    /// 引用這個零件的 Instance 數：Instance 節點＋所有組裝（遞迴群組）中
    /// `part_id` 指向它的組裝實例。
    pub fn part_ref_count(&self, part_id: &str) -> usize {
        fn walk(nodes: &[SceneNode], part_id: &str) -> usize {
            nodes
                .iter()
                .map(|n| match n {
                    SceneNode::Instance(i) => usize::from(i.part_id == part_id),
                    SceneNode::Assembly(a) => a
                        .instances
                        .iter()
                        .filter(|i| i.part_id.as_deref() == Some(part_id))
                        .count(),
                    SceneNode::Group(g) => walk(&g.children, part_id),
                    _ => 0,
                })
                .sum()
        }
        walk(&self.nodes, part_id)
    }

    /// 把組裝的一個原型納入零件庫，並把所有組裝（遞迴群組）中同來源雜湊、
    /// 同原型的實例連結到新條目（一改全變的關鍵）；回傳新 `part_id`。
    /// 名稱空白、組裝／原型不存在、或已在零件庫中時回 `Err`（不改文件）。
    pub fn add_part_from_assembly(
        &mut self,
        assembly_id: &str,
        proto_id: u32,
        name: &str,
    ) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("零件名稱不可空白".into());
        }
        let Some(asm) = self.assembly(assembly_id) else {
            return Err("找不到要納入零件庫的組裝".into());
        };
        let Some(proto) = asm.protos.iter().find(|p| p.proto_id == proto_id) else {
            return Err("找不到要納入零件庫的零件原型".into());
        };
        if self.part_for_proto(&asm.source_hash, proto_id).is_some() {
            return Err("已在零件庫中".into());
        }
        let entry = PartLibraryEntry {
            part_id: new_id("part"),
            name: name.to_owned(),
            source_name: asm.source_name.clone(),
            source_step_hash: asm.source_hash.clone(),
            source_step_path: asm.source_path.clone(),
            proto_id,
            data: asm.data.clone(),
            color: proto.color.clone(),
            holes: Vec::new(),
            shared_holes: Vec::new(),
        };
        let part_id = entry.part_id.clone();
        let source_hash = entry.source_step_hash.clone();
        self.part_library.parts.push(entry);
        fn link(nodes: &mut [SceneNode], source_hash: &str, proto_id: u32, part_id: &str) {
            for n in nodes {
                match n {
                    SceneNode::Assembly(a) if a.source_hash == source_hash => {
                        for inst in &mut a.instances {
                            if inst.proto_id == proto_id {
                                inst.part_id = Some(part_id.to_owned());
                            }
                        }
                    }
                    SceneNode::Group(g) => link(&mut g.children, source_hash, proto_id, part_id),
                    _ => {}
                }
            }
        }
        link(&mut self.nodes, &source_hash, proto_id, &part_id);
        Ok(part_id)
    }

    /// 把自己畫的一般實體納入零件庫：幾何已由呼叫端匯出成 STEP blob
    /// （與組裝零件同一種存法，`proto_id` 一律 0），原 Solid 節點就地
    /// 轉成 Instance 節點（遞迴群組也找得到），id／名稱／擺放／隱藏
    /// 保留，顏色存成零件預設色、Instance 不覆寫，之後改預設色它會跟著
    /// 變。參數化定義（基本形體參數、擠出輪廓等）與材質不保留，編輯
    /// 幾何走零件庫的重新匯入。回傳 `(part_id, 是否新建條目)`；同
    /// STEP 雜湊的條目已存在時直接連結既有條目、不重複建。名稱空白、
    /// blob 空白、節點不存在或不是一般實體時回 `Err` 且不改文件。
    pub fn add_part_from_solid(
        &mut self,
        solid_id: &str,
        name: &str,
        data: String,
        hash: String,
        source_name: String,
    ) -> Result<(String, bool), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("零件名稱不可空白".into());
        }
        if data.trim().is_empty() || hash.trim().is_empty() {
            return Err("實體幾何轉換失敗，無法納入零件庫".into());
        }
        let (node_name, auto, t, color, hidden, holes, shared_holes) = match self.find(solid_id) {
            Some(SceneNode::Solid(s)) => (
                s.name.clone(),
                s.auto.clone(),
                s.t.clone(),
                s.color.clone(),
                s.hidden,
                // 螺紋孔跟著轉到 Instance（座標同為局部，規格連結保留）
                s.holes.clone(),
                // 共用孔已挖洞跟著轉到 Instance（座標同為局部，孔保留連結）
                s.shared_holes.clone(),
            ),
            Some(SceneNode::Group(_)) => {
                return Err("只能把單一實體納入零件庫，群組請先解除群組或選取群組內的實體".into());
            }
            Some(_) => return Err("只能把單一實體納入零件庫".into()),
            None => return Err("找不到要納入零件庫的實體".into()),
        };
        let (part_id, created) = match self.part_for_proto(&hash, 0) {
            Some(entry) => {
                let part_id = entry.part_id.clone();
                // 既有條目還沒有模板時補上這顆實體的螺孔／共用孔已挖洞，
                // 之後新增的 Instance 才繼得到孔
                let hole_template = (entry.holes.is_empty() && !holes.is_empty())
                    .then(|| clone_holes_fresh(&holes));
                let shared_template = (entry.shared_holes.is_empty() && !shared_holes.is_empty())
                    .then(|| clone_shared_holes_fresh(&shared_holes));
                if hole_template.is_some() || shared_template.is_some() {
                    if let Some(e) = self
                        .part_library
                        .parts
                        .iter_mut()
                        .find(|p| p.part_id == part_id)
                    {
                        if let Some(template) = hole_template {
                            e.holes = template;
                        }
                        if let Some(template) = shared_template {
                            e.shared_holes = template;
                        }
                    }
                }
                (part_id, false)
            }
            None => {
                let entry = PartLibraryEntry {
                    part_id: new_id("part"),
                    name: name.to_owned(),
                    source_name,
                    source_step_hash: hash,
                    source_step_path: None,
                    proto_id: 0,
                    data,
                    color: Some(color),
                    // 螺孔／共用孔已挖洞存成模板：STEP 只有原始幾何，
                    // 不存的話新 Instance 的孔會不見（只剩 STEP 原有孔）
                    holes: clone_holes_fresh(&holes),
                    shared_holes: clone_shared_holes_fresh(&shared_holes),
                };
                let part_id = entry.part_id.clone();
                self.part_library.parts.push(entry);
                (part_id, true)
            }
        };
        // 前面已驗證節點存在且是 Solid，這裡就地換成 Instance（id 不變，
        // 選取與群組位置都不受影響）
        if let Some(node) = self.find_mut(solid_id) {
            *node = SceneNode::Instance(InstanceNode {
                id: solid_id.to_owned(),
                name: node_name,
                auto,
                t,
                part_id: part_id.clone(),
                color: None,
                hidden,
                holes,
                shared_holes,
                explode_dir: None,
                explode_dist: None,
            });
        }
        Ok((part_id, created))
    }

    /// 改零件顯示名稱；名稱空白或零件不存在回 `false`。
    pub fn rename_part(&mut self, part_id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(entry) = self
            .part_library
            .parts
            .iter_mut()
            .find(|p| p.part_id == part_id)
        else {
            return false;
        };
        entry.name = name.to_owned();
        true
    }

    /// 設定零件預設顏色（`None` 清除，沿用原型／預設色）；
    /// 未設顏色覆寫的 Instance 跟著變，已覆寫的不受影響。零件不存在回 `false`。
    pub fn set_part_color(&mut self, part_id: &str, color: Option<String>) -> bool {
        let Some(entry) = self
            .part_library
            .parts
            .iter_mut()
            .find(|p| p.part_id == part_id)
        else {
            return false;
        };
        entry.color = color;
        true
    }

    /// 重新匯入零件幾何：更新條目的來源與原型，連結的 Instance 不動、
    /// 幾何跟著條目一起變。`color` 有值才覆寫預設色，`None` 保留舊預設色。
    /// 零件不存在回 `false`。
    #[allow(clippy::too_many_arguments)]
    pub fn reimport_part(
        &mut self,
        part_id: &str,
        data: String,
        hash: String,
        source_name: String,
        source_path: Option<String>,
        proto_id: u32,
        color: Option<String>,
    ) -> bool {
        let Some(entry) = self
            .part_library
            .parts
            .iter_mut()
            .find(|p| p.part_id == part_id)
        else {
            return false;
        };
        entry.data = data;
        entry.source_step_hash = hash;
        entry.source_name = source_name;
        entry.source_step_path = source_path;
        entry.proto_id = proto_id;
        if color.is_some() {
            entry.color = color;
        }
        true
    }

    /// 刪除零件庫條目。仍被引用時回 `Err(引用數)`（不允許孤兒引用）；
    /// 零件不存在回 `Err(0)`，呼叫端先查存在性以給不同訊息。
    pub fn delete_part(&mut self, part_id: &str) -> Result<(), usize> {
        if self.part(part_id).is_none() {
            return Err(0);
        }
        let count = self.part_ref_count(part_id);
        if count > 0 {
            return Err(count);
        }
        self.part_library.parts.retain(|p| p.part_id != part_id);
        Ok(())
    }

    /// 從零件庫加入一個 Instance 節點（名稱以零件名編號）；零件不存在回 `None`。
    /// 回傳新節點 id。
    pub fn add_instance(&mut self, part_id: &str, t: Transform) -> Option<String> {
        let entry = self.part(part_id)?;
        let base = entry.name.clone();
        // 繼承變零件當下的螺孔模板（只認模板：在 Instance 上另外打的
        // 孔是 instance-local，不被新 Instance 繼承）；共用孔已挖洞
        // 模板同理，舊檔條目沒有模板時退回複製既有同零件 Instance
        // 的已挖洞（原實體轉成的那顆）
        fn find_shared(nodes: &[SceneNode], part_id: &str) -> Option<Vec<SharedHoleFeature>> {
            for n in nodes {
                match n {
                    SceneNode::Instance(i)
                        if i.part_id == part_id && !i.shared_holes.is_empty() =>
                    {
                        return Some(i.shared_holes.clone());
                    }
                    SceneNode::Group(g) => {
                        if let Some(v) = find_shared(&g.children, part_id) {
                            return Some(v);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        let hole_template = entry.holes.clone();
        let template = if !entry.shared_holes.is_empty() {
            entry.shared_holes.clone()
        } else {
            find_shared(&self.nodes, part_id).unwrap_or_default()
        };
        let name = self.next_name(&base);
        let id = new_id("i");
        self.nodes.push(SceneNode::Instance(InstanceNode {
            id: id.clone(),
            name,
            auto: None,
            t,
            part_id: part_id.to_owned(),
            color: None,
            hidden: false,
            holes: clone_holes_fresh(&hole_template),
            shared_holes: clone_shared_holes_fresh(&template),
            explode_dir: None,
            explode_dist: None,
        }));
        Some(id)
    }

    // ---------- 編輯零件場景的孔存回（0.23.1） ----------

    /// 把編輯零件場景裡的孔規格／共用孔定義合併回原文件：以 id
    /// upsert（編輯場景種入的是原文件定義的複本、同 id；新增的
    /// 定義 id 不在原文件，補進去；改過的內容覆寫原定義，所以改
    /// 規格／改共用孔外型比照一般語義，全部引用一起變）。編輯期間
    /// 不准刪定義（session 擋下），所以這裡不處理刪除——原文件
    /// 其他宿主引用的定義不會被編輯場景的刪除弄成孤兒引用。
    pub fn merge_part_edit_hole_defs(&mut self, specs: Vec<HoleSpec>, shared: Vec<SharedHole>) {
        for spec in specs {
            match self.hole_specs.iter_mut().find(|s| s.id == spec.id) {
                Some(slot) => *slot = spec,
                None => self.hole_specs.push(spec),
            }
        }
        for def in shared {
            match self
                .part_library
                .shared_holes
                .iter_mut()
                .find(|h| h.id == def.id)
            {
                Some(slot) => *slot = def,
                None => self.part_library.shared_holes.push(def),
            }
        }
    }

    /// 編輯零件存回時，把編輯場景實體上的孔同步成零件定義：
    /// `old_*` 是進入編輯時種進場景的模板孔（id 與模板相同），
    /// `new_*` 是完成編輯時場景實體上的孔（實體局部座標），
    /// `world` 是該實體的世界擺放（幾何存回時烘進 STEP 的矩陣，
    /// 孔座標要跟著換到烘完的原型座標）。做法：
    ///
    /// - 模板換成 `new_*`（座標套 `world`），之後新增的零件繼承
    ///   這份；新打的孔、刪掉的模板孔、改規格的孔都算數。
    /// - 全部連結的零件（Instance 節點＋組裝實例）依 id 差異同步：
    ///   新增的孔補一份（已有完全相同孔的零件不重複補）、刪掉的
    ///   模板孔移除對應的那顆、改過的孔更新對應的那顆。對應關係
    ///   用孔的屬性比對（Instance 的孔 id 是繼承時換的新 id）。
    /// - 各零件自己的 instance-local 孔（不在模板裡的）保留，
    ///   只跟著 `world` 換座標，讓孔留在幾何的相對位置上。
    ///
    /// 零件不存在回 `false` 且不改文件。舊檔相容：不新增欄位，
    /// 模板本來就是既有欄位；舊版 app 讀到同步後的檔案照常顯示。
    pub fn apply_part_edit_holes(
        &mut self,
        part_id: &str,
        old_holes: &[HoleFeature],
        old_shared: &[SharedHoleFeature],
        new_holes: &[HoleFeature],
        new_shared: &[SharedHoleFeature],
        world: DMat4,
    ) -> bool {
        if self.part(part_id).is_none() {
            return false;
        }
        fn same_hole(a: &HoleFeature, b: &HoleFeature) -> bool {
            a.position == b.position
                && a.direction == b.direction
                && a.spec_id == b.spec_id
                && a.depth_override == b.depth_override
        }
        fn same_shared(a: &SharedHoleFeature, b: &SharedHoleFeature) -> bool {
            a.shared_id == b.shared_id
                && a.position == b.position
                && a.direction == b.direction
                && a.x_dir == b.x_dir
                && a.depth == b.depth
        }
        // 一個宿主的孔清單依差異同步（先在編輯局部座標比對，
        // 最後整份套 world 換到原型座標）
        fn sync_holes(
            list: &mut Vec<HoleFeature>,
            old: &[HoleFeature],
            new: &[HoleFeature],
            world: DMat4,
        ) {
            for o in old {
                match new.iter().find(|n| n.id == o.id) {
                    // 模板孔被刪：移除宿主上對應的那顆（只移除一顆，
                    // 宿主自己另外打的相同孔保留）
                    None => {
                        if let Some(i) = list.iter().position(|h| same_hole(h, o)) {
                            list.remove(i);
                        }
                    }
                    // 模板孔改過（換規格等）：更新對應的那顆，id 保留
                    Some(n) if !same_hole(n, o) => {
                        if let Some(h) = list.iter_mut().find(|h| same_hole(h, o)) {
                            let id = h.id.clone();
                            *h = HoleFeature { id, ..n.clone() };
                        } else if !list.iter().any(|h| same_hole(h, n)) {
                            list.push(HoleFeature {
                                id: new_id("hole"),
                                ..n.clone()
                            });
                        }
                    }
                    Some(_) => {}
                }
            }
            // 編輯場景新打的孔：每個連結零件補一份
            for n in new.iter().filter(|n| !old.iter().any(|o| o.id == n.id)) {
                if !list.iter().any(|h| same_hole(h, n)) {
                    list.push(HoleFeature {
                        id: new_id("hole"),
                        ..n.clone()
                    });
                }
            }
            for h in list.iter_mut() {
                *h = transform_hole(h, world);
            }
        }
        fn sync_shared(
            list: &mut Vec<SharedHoleFeature>,
            old: &[SharedHoleFeature],
            new: &[SharedHoleFeature],
            world: DMat4,
        ) {
            for o in old {
                match new.iter().find(|n| n.id == o.id) {
                    None => {
                        if let Some(i) = list.iter().position(|h| same_shared(h, o)) {
                            list.remove(i);
                        }
                    }
                    Some(n) if !same_shared(n, o) => {
                        if let Some(h) = list.iter_mut().find(|h| same_shared(h, o)) {
                            let id = h.id.clone();
                            *h = SharedHoleFeature { id, ..n.clone() };
                        } else if !list.iter().any(|h| same_shared(h, n)) {
                            list.push(SharedHoleFeature {
                                id: new_id("shole"),
                                ..n.clone()
                            });
                        }
                    }
                    Some(_) => {}
                }
            }
            for n in new.iter().filter(|n| !old.iter().any(|o| o.id == n.id)) {
                if !list.iter().any(|h| same_shared(h, n)) {
                    list.push(SharedHoleFeature {
                        id: new_id("shole"),
                        ..n.clone()
                    });
                }
            }
            for h in list.iter_mut() {
                *h = transform_shared_hole(h, world);
            }
        }
        fn walk(
            nodes: &mut [SceneNode],
            part_id: &str,
            old_holes: &[HoleFeature],
            old_shared: &[SharedHoleFeature],
            new_holes: &[HoleFeature],
            new_shared: &[SharedHoleFeature],
            world: DMat4,
        ) {
            for n in nodes {
                match n {
                    SceneNode::Instance(i) if i.part_id == part_id => {
                        sync_holes(&mut i.holes, old_holes, new_holes, world);
                        sync_shared(&mut i.shared_holes, old_shared, new_shared, world);
                    }
                    SceneNode::Assembly(a) => {
                        for inst in &mut a.instances {
                            if inst.part_id.as_deref() == Some(part_id) {
                                sync_holes(&mut inst.holes, old_holes, new_holes, world);
                                sync_shared(&mut inst.shared_holes, old_shared, new_shared, world);
                            }
                        }
                    }
                    SceneNode::Group(g) => walk(
                        &mut g.children,
                        part_id,
                        old_holes,
                        old_shared,
                        new_holes,
                        new_shared,
                        world,
                    ),
                    _ => {}
                }
            }
        }
        walk(
            &mut self.nodes,
            part_id,
            old_holes,
            old_shared,
            new_holes,
            new_shared,
            world,
        );
        if let Some(entry) = self
            .part_library
            .parts
            .iter_mut()
            .find(|p| p.part_id == part_id)
        {
            entry.holes = new_holes.iter().map(|h| transform_hole(h, world)).collect();
            entry.shared_holes = new_shared
                .iter()
                .map(|h| transform_shared_hole(h, world))
                .collect();
        }
        true
    }

    // ---------- 挖孔與共用孔規格（V0.20 階段 4） ----------

    /// 查詢共用孔規格；不存在回 `None`。
    pub fn hole_spec(&self, spec_id: &str) -> Option<&HoleSpec> {
        self.hole_specs.iter().find(|s| s.id == spec_id)
    }

    /// 引用這個規格的孔數（一般實體＋組裝實例＋Instance 節點，
    /// 遞迴群組；零件模板也計入，刪掉規格會讓之後新增的 Instance
    /// 繼承到指向不存在規格的孔）。
    pub fn hole_spec_ref_count(&self, spec_id: &str) -> usize {
        fn walk(nodes: &[SceneNode], spec_id: &str) -> usize {
            nodes
                .iter()
                .map(|n| match n {
                    SceneNode::Solid(sol) => {
                        sol.holes.iter().filter(|h| h.spec_id == spec_id).count()
                    }
                    SceneNode::Assembly(a) => a
                        .instances
                        .iter()
                        .flat_map(|i| &i.holes)
                        .filter(|h| h.spec_id == spec_id)
                        .count(),
                    SceneNode::Instance(i) => {
                        i.holes.iter().filter(|h| h.spec_id == spec_id).count()
                    }
                    SceneNode::Group(g) => walk(&g.children, spec_id),
                    SceneNode::Sketch(_) => 0,
                })
                .sum()
        }
        let template = self
            .part_library
            .parts
            .iter()
            .flat_map(|p| &p.holes)
            .filter(|h| h.spec_id == spec_id)
            .count();
        walk(&self.nodes, spec_id) + template
    }

    /// 新增螺紋孔規格（牙型／旋向未指定：依標示推導、右旋）；
    /// 內容不正確時回 `Err` 且不改文件。回傳新 `spec_id`。
    #[allow(clippy::too_many_arguments)]
    pub fn add_hole_spec(
        &mut self,
        name: String,
        diameter: f64,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<HoleCountersink>,
        max_turns: Option<f64>,
    ) -> Result<String, String> {
        self.add_hole_spec_full(
            name,
            diameter,
            thread,
            pitch,
            depth,
            countersink,
            max_turns,
            None,
            false,
        )
    }

    /// 新增螺紋孔規格（含牙型 `profile` 與旋向 `left_hand`，
    /// 與實體螺紋對齊）；`profile=None` 依標示推導。
    #[allow(clippy::too_many_arguments)]
    pub fn add_hole_spec_full(
        &mut self,
        name: String,
        diameter: f64,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<HoleCountersink>,
        max_turns: Option<f64>,
        profile: Option<ThreadProfile>,
        left_hand: bool,
    ) -> Result<String, String> {
        let spec = HoleSpec {
            id: new_id("spec"),
            name,
            diameter,
            thread,
            pitch,
            depth,
            countersink,
            max_turns,
            profile,
            left_hand,
        }
        .normalized();
        spec.validate()?;
        let id = spec.id.clone();
        self.hole_specs.push(spec);
        Ok(id)
    }

    /// 編輯螺紋孔規格內容（牙型／旋向未指定：依標示推導、右旋）；
    /// 全部引用它的孔在下一次 flatten 一起變。
    /// 規格不存在或內容不正確時回 `Err` 且不改文件。
    #[allow(clippy::too_many_arguments)]
    pub fn update_hole_spec(
        &mut self,
        spec_id: &str,
        name: String,
        diameter: f64,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<HoleCountersink>,
        max_turns: Option<f64>,
    ) -> Result<(), String> {
        self.update_hole_spec_full(
            spec_id,
            name,
            diameter,
            thread,
            pitch,
            depth,
            countersink,
            max_turns,
            None,
            false,
        )
    }

    /// 編輯螺紋孔規格內容（含牙型／旋向）；全部引用它的孔一起變。
    #[allow(clippy::too_many_arguments)]
    pub fn update_hole_spec_full(
        &mut self,
        spec_id: &str,
        name: String,
        diameter: f64,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<HoleCountersink>,
        max_turns: Option<f64>,
        profile: Option<ThreadProfile>,
        left_hand: bool,
    ) -> Result<(), String> {
        if self.hole_spec(spec_id).is_none() {
            return Err("找不到孔規格".into());
        }
        let next = HoleSpec {
            id: spec_id.to_owned(),
            name,
            diameter,
            thread,
            pitch,
            depth,
            countersink,
            max_turns,
            profile,
            left_hand,
        }
        .normalized();
        next.validate()?;
        let Some(spec) = self.hole_specs.iter_mut().find(|s| s.id == spec_id) else {
            return Err("找不到孔規格".into());
        };
        *spec = next;
        Ok(())
    }

    /// 刪除共用孔規格。仍被引用時回 `Err(引用數)`，不無聲刪掉使用中的規格；
    /// 規格不存在回 `Err(0)`，呼叫端先查存在性以給不同訊息。
    pub fn delete_hole_spec(&mut self, spec_id: &str) -> Result<(), usize> {
        if self.hole_spec(spec_id).is_none() {
            return Err(0);
        }
        let count = self.hole_spec_ref_count(spec_id);
        if count > 0 {
            return Err(count);
        }
        self.hole_specs.retain(|s| s.id != spec_id);
        Ok(())
    }

    fn hole_list(&self, target: &HoleTarget) -> Option<&[HoleFeature]> {
        match target {
            HoleTarget::Solid(id) => match self.find(id) {
                Some(SceneNode::Solid(sol)) => Some(sol.holes.as_slice()),
                _ => None,
            },
            HoleTarget::Instance {
                assembly_id,
                instance_id,
            } => match assembly_id {
                Some(aid) => self
                    .assembly(aid)?
                    .instances
                    .iter()
                    .find(|i| &i.id == instance_id)
                    .map(|i| i.holes.as_slice()),
                None => match self.find(instance_id) {
                    Some(SceneNode::Instance(i)) => Some(i.holes.as_slice()),
                    _ => None,
                },
            },
        }
    }

    fn hole_list_mut(&mut self, target: &HoleTarget) -> Option<&mut Vec<HoleFeature>> {
        match target {
            HoleTarget::Solid(id) => match self.find_mut(id) {
                Some(SceneNode::Solid(sol)) => Some(&mut sol.holes),
                _ => None,
            },
            HoleTarget::Instance {
                assembly_id,
                instance_id,
            } => match assembly_id {
                Some(aid) => match self.find_mut(aid) {
                    Some(SceneNode::Assembly(a)) => a
                        .instances
                        .iter_mut()
                        .find(|i| &i.id == instance_id)
                        .map(|i| &mut i.holes),
                    _ => None,
                },
                None => match self.find_mut(instance_id) {
                    Some(SceneNode::Instance(i)) => Some(&mut i.holes),
                    _ => None,
                },
            },
        }
    }

    /// 某宿主的螺孔清單（複本，UI 顯示用）；宿主不存在回 `None`。
    pub fn holes_for_target(&self, target: &HoleTarget) -> Option<Vec<HoleFeature>> {
        self.hole_list(target).map(<[HoleFeature]>::to_vec)
    }

    /// 某個 Instance 的孔清單（複本，UI 顯示用）；目標不存在回 `None`。
    /// `assembly_id` 有值時指組裝內實例，`None` 時 `instance_id` 是 Instance 節點。
    /// 一般實體請用 `holes_for_target`。
    pub fn holes_for(
        &self,
        assembly_id: Option<&str>,
        instance_id: &str,
    ) -> Option<Vec<HoleFeature>> {
        self.holes_for_target(&HoleTarget::instance(assembly_id, instance_id))
    }

    /// 在宿主（一般實體／Instance／組裝實例）上打一顆螺孔（host-local，
    /// 不改零件庫定義，其他宿主不受影響）。位置／方向是宿主局部座標，
    /// 方向是打孔面外法線，會正規化後存入。`depth_override` 是這顆
    /// 孔自己的深度選擇（打孔當下選、預設帶規格值）；`None` 用規格
    /// 深度（舊呼叫的行為）。回傳新孔 id。
    pub fn add_hole_target(
        &mut self,
        target: &HoleTarget,
        position: Vec3,
        direction: Vec3,
        spec_id: &str,
        depth_override: Option<HoleDepth>,
    ) -> Result<String, String> {
        let Some(spec) = self.hole_spec(spec_id) else {
            return Err("找不到孔規格".into());
        };
        let dir = DVec3::from_array(direction);
        if position.iter().any(|v| !v.is_finite())
            || dir.to_array().iter().any(|v| !v.is_finite())
            || dir.length_squared() <= 1e-18
            || depth_override.is_some_and(|d| !d.is_valid())
        {
            return Err("孔的位置、方向或深度不正確".into());
        }
        // 盲孔覆寫比沉孔還淺時沉孔刀具會穿出孔底，先擋下（比照規格驗證）
        if let (Some(HoleDepth::Blind(d)), Some(cs)) = (depth_override, spec.countersink)
            && cs.depth >= d
        {
            return Err("沉孔深度必須小於孔深".into());
        }
        let Some(holes) = self.hole_list_mut(target) else {
            return Err("找不到要打孔的實體或零件".into());
        };
        let id = new_id("hole");
        holes.push(HoleFeature {
            id: id.clone(),
            position,
            direction: dir.normalize().to_array(),
            spec_id: spec_id.to_owned(),
            depth_override,
        });
        Ok(id)
    }

    /// 在單一 Instance 上打一顆孔（舊簽名，深度用規格值）。
    pub fn add_hole(
        &mut self,
        assembly_id: Option<&str>,
        instance_id: &str,
        position: Vec3,
        direction: Vec3,
        spec_id: &str,
    ) -> Result<String, String> {
        self.add_hole_target(
            &HoleTarget::instance(assembly_id, instance_id),
            position,
            direction,
            spec_id,
            None,
        )
    }

    /// 刪除宿主上的一顆螺孔；宿主或孔不存在回 `false`。
    pub fn delete_hole_target(&mut self, target: &HoleTarget, hole_id: &str) -> bool {
        let Some(holes) = self.hole_list_mut(target) else {
            return false;
        };
        let before = holes.len();
        holes.retain(|h| h.id != hole_id);
        holes.len() != before
    }

    /// 刪除單一 Instance 上的一顆孔（舊簽名）；目標或孔不存在回 `false`。
    pub fn delete_hole(
        &mut self,
        assembly_id: Option<&str>,
        instance_id: &str,
        hole_id: &str,
    ) -> bool {
        self.delete_hole_target(&HoleTarget::instance(assembly_id, instance_id), hole_id)
    }

    /// 只改一顆孔引用的規格；其他孔與其他宿主不受影響。
    /// 這顆孔的深度覆寫保留（換規格不改它打孔當下選的深度）。
    pub fn set_hole_spec_target(
        &mut self,
        target: &HoleTarget,
        hole_id: &str,
        spec_id: &str,
    ) -> Result<(), String> {
        if self.hole_spec(spec_id).is_none() {
            return Err("找不到孔規格".into());
        }
        let Some(holes) = self.hole_list_mut(target) else {
            return Err("找不到要打孔的實體或零件".into());
        };
        let Some(hole) = holes.iter_mut().find(|h| h.id == hole_id) else {
            return Err("找不到這顆孔".into());
        };
        hole.spec_id = spec_id.to_owned();
        Ok(())
    }

    /// 只改一顆孔引用的規格（舊簽名）；其他孔與其他 Instance 不受影響。
    pub fn set_hole_spec(
        &mut self,
        assembly_id: Option<&str>,
        instance_id: &str,
        hole_id: &str,
        spec_id: &str,
    ) -> Result<(), String> {
        self.set_hole_spec_target(
            &HoleTarget::instance(assembly_id, instance_id),
            hole_id,
            spec_id,
        )
    }

    /// 批次把引用 `from_spec_id` 的孔改指 `to_spec_id`。
    /// `scope=None` 是全檔案（含一般實體與零件模板，之後新增的
    /// Instance 繼承到的也是新規格）；`Some(target)` 只改該宿主內
    /// 的孔。回傳實際改指的孔數；驗證失敗不改文件。
    pub fn replace_hole_spec_target(
        &mut self,
        from_spec_id: &str,
        to_spec_id: &str,
        scope: Option<&HoleTarget>,
    ) -> Result<usize, String> {
        if self.hole_spec(from_spec_id).is_none() || self.hole_spec(to_spec_id).is_none() {
            return Err("找不到孔規格".into());
        }
        if from_spec_id == to_spec_id {
            return Err("批次更換前後規格相同".into());
        }
        fn replace_in(holes: &mut [HoleFeature], from: &str, to: &str) -> usize {
            let mut count = 0;
            for hole in holes {
                if hole.spec_id == from {
                    hole.spec_id = to.to_owned();
                    count += 1;
                }
            }
            count
        }
        if let Some(target) = scope {
            let Some(holes) = self.hole_list_mut(target) else {
                return Err("找不到要打孔的實體或零件".into());
            };
            return Ok(replace_in(holes, from_spec_id, to_spec_id));
        }
        fn walk(nodes: &mut [SceneNode], from: &str, to: &str) -> usize {
            let mut count = 0;
            for n in nodes {
                match n {
                    SceneNode::Solid(sol) => count += replace_in(&mut sol.holes, from, to),
                    SceneNode::Assembly(a) => {
                        for inst in &mut a.instances {
                            count += replace_in(&mut inst.holes, from, to);
                        }
                    }
                    SceneNode::Instance(i) => count += replace_in(&mut i.holes, from, to),
                    SceneNode::Group(g) => count += walk(&mut g.children, from, to),
                    SceneNode::Sketch(_) => {}
                }
            }
            count
        }
        let mut count = walk(&mut self.nodes, from_spec_id, to_spec_id);
        for part in &mut self.part_library.parts {
            count += replace_in(&mut part.holes, from_spec_id, to_spec_id);
        }
        Ok(count)
    }

    /// 批次把引用 `from_spec_id` 的孔改指 `to_spec_id`（舊簽名）。
    /// `scope=None` 是全檔案；`Some((assembly_id, instance_id))` 只改
    /// 單一 Instance 內的孔。回傳實際改指的孔數；驗證失敗不改文件。
    pub fn replace_hole_spec(
        &mut self,
        from_spec_id: &str,
        to_spec_id: &str,
        scope: Option<(Option<&str>, &str)>,
    ) -> Result<usize, String> {
        let target =
            scope.map(|(assembly_id, instance_id)| HoleTarget::instance(assembly_id, instance_id));
        self.replace_hole_spec_target(from_spec_id, to_spec_id, target.as_ref())
    }

    // ---------- 共用孔（V0.21 草圖外型） ----------

    /// 查詢共用孔定義；不存在回 `None`。
    pub fn shared_hole(&self, shared_id: &str) -> Option<&SharedHole> {
        self.part_library.shared_hole(shared_id)
    }

    /// 引用這個共用孔的已挖洞數（一般實體＋Instance＋組裝實例，遞迴群組）。
    pub fn shared_hole_ref_count(&self, shared_id: &str) -> usize {
        fn walk(nodes: &[SceneNode], shared_id: &str) -> usize {
            nodes
                .iter()
                .map(|n| match n {
                    SceneNode::Solid(sol) => sol
                        .shared_holes
                        .iter()
                        .filter(|h| h.shared_id == shared_id)
                        .count(),
                    SceneNode::Assembly(a) => a
                        .instances
                        .iter()
                        .flat_map(|i| &i.shared_holes)
                        .filter(|h| h.shared_id == shared_id)
                        .count(),
                    SceneNode::Instance(i) => i
                        .shared_holes
                        .iter()
                        .filter(|h| h.shared_id == shared_id)
                        .count(),
                    SceneNode::Group(g) => walk(&g.children, shared_id),
                    SceneNode::Sketch(_) => 0,
                })
                .sum()
        }
        // 零件模板也引用定義：刪掉定義會讓之後新增的 Instance 繼承到
        // 指向不存在定義的已挖洞，所以模板一併計入、擋下刪除
        let template = self
            .part_library
            .parts
            .iter()
            .flat_map(|p| &p.shared_holes)
            .filter(|h| h.shared_id == shared_id)
            .count();
        walk(&self.nodes, shared_id) + template
    }

    /// 新增共用孔定義（圖元已正規化、原點為區域選取點）；內容不正確回
    /// `Err` 且不改文件。回傳新共用孔 id。
    pub fn add_shared_hole(
        &mut self,
        name: String,
        entities: Vec<SketchEntity>,
        constraints: Vec<SketchConstraint>,
        point: Vec2,
        draft: f64,
    ) -> Result<String, String> {
        let def = SharedHole {
            id: new_id("shared"),
            name: name.trim().to_owned(),
            entities,
            constraints,
            point,
            draft,
        };
        def.validate()?;
        let id = def.id.clone();
        self.part_library.shared_holes.push(def);
        Ok(id)
    }

    /// 從一張草圖擷取共用孔外型：圖元＋約束整份複製，外框中心正規化為
    /// 原點（約束不引用原點，平移不影響）。原草圖不動、不產生已挖洞。
    /// 這是來源不是草圖擠出差集時的替代擷取方式。回傳新共用孔 id。
    pub fn add_shared_hole_from_sketch(
        &mut self,
        sketch_id: &str,
        name: &str,
    ) -> Result<String, String> {
        let (mut entities, constraints) = match self.find(sketch_id) {
            Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
            Some(_) => return Err("請選取一張草圖，或選取已用草圖擠出差集挖孔的實體".into()),
            None => return Err("找不到要擷取共用孔的草圖".into()),
        };
        if entities.is_empty() {
            return Err("這張草圖沒有圖元，無法擷取共用孔外型".into());
        }
        let center =
            entities_bbox_center(&entities).ok_or_else(|| "共用孔草圖外型不正確".to_owned())?;
        translate_entities(&mut entities, [-center[0], -center[1]]);
        self.add_shared_hole(name.to_owned(), entities, constraints, [0.0, 0.0], 0.0)
    }

    /// 從已挖孔的實體擷取共用孔：找最外層（最近一次）差集擠出刀具的
    /// 草圖 profile 存入零件庫，並把那個刀具從實體幾何移除、改記為
    /// 連結的已挖洞——原來那個孔也納入連結，之後編輯共用孔草圖它一起
    /// 重挖。深度沿用原擠出距離（盲孔；貫穿與否原幾何看不出來，使用者
    /// 之後挖新洞時再選）。來源不是草圖擠出差集（布林差集實體、面推拉、
    /// 基本形體等）回明確提示，請改選草圖擷取。回傳 `(共用孔 id, 已挖洞 id)`。
    pub fn capture_shared_hole(
        &mut self,
        solid_id: &str,
        name: &str,
    ) -> Result<(String, String), String> {
        if name.trim().is_empty() {
            return Err("共用孔名稱不可空白".into());
        }
        let geom = match self.find(solid_id) {
            Some(SceneNode::Solid(sol)) => sol.geom.clone(),
            Some(SceneNode::Sketch(_)) => {
                return Err("這是草圖：請用草圖擷取共用孔外型".into());
            }
            Some(_) => return Err("請選取已用草圖擠出差集挖孔的一般實體".into()),
            None => return Err("找不到要擷取共用孔的實體".into()),
        };
        let Geom::Bool {
            op: BoolOp::Cut,
            groups,
        } = &geom
        else {
            return Err(
                "這個實體最近一次操作不是草圖擠出差集，擷取不到孔外型；請先用草圖擠出差集挖孔，或選取草圖擷取外型"
                    .into(),
            );
        };
        // 最外層差集的刀具組（groups[0] 是被挖的實體）裡找最後一個擠出刀具
        let mut found: Option<(usize, usize)> = None;
        for (gi, group) in groups.iter().enumerate().skip(1) {
            for (oi, operand) in group.iter().enumerate() {
                if matches!(operand.geom, Geom::Extrude { .. }) {
                    found = Some((gi, oi));
                }
            }
        }
        let Some((gi, oi)) = found else {
            return Err(
                "這個孔不是草圖擠出差集挖的（例如布林差集實體），擷取不到草圖外型；請選取挖孔用的草圖擷取外型"
                    .into(),
            );
        };
        let operand = groups[gi][oi].clone();
        let Geom::Extrude {
            profile,
            dist,
            draft,
        } = &operand.geom
        else {
            unreachable!("已確認是擠出刀具");
        };
        if !dist.is_finite() || *dist >= -1e-9 {
            return Err(
                "這個差集擠出的方向不是往實體內挖（距離須為負），無法擷取；請改選草圖擷取外型"
                    .into(),
            );
        }
        // 刀具矩陣欄向量：X/Y 是草圖面內方向、Z 是草圖法向（外法線），
        // 平移是擠出起點平面原點（實體局部座標）
        let m = DMat4::from_cols_array(&operand.m);
        let x_axis = m.x_axis.truncate();
        let z_axis = m.z_axis.truncate();
        if !m.is_finite() || x_axis.length_squared() <= 1e-18 || z_axis.length_squared() <= 1e-18 {
            return Err("共用孔草圖外型不正確".into());
        }
        let direction = z_axis.normalize();
        // 草圖 +X 正交化到打孔面內（矩陣帶縮放／剪切時仍取面內方向）
        let x_dir = (x_axis - direction * x_axis.dot(direction)).normalize_or_zero();
        if x_dir.length_squared() <= 1e-18 {
            return Err("共用孔草圖外型不正確".into());
        }
        let position = m.transform_point3(DVec3::new(profile.point[0], profile.point[1], 0.0));
        let mut entities = profile.entities.clone();
        translate_entities(&mut entities, [-profile.point[0], -profile.point[1]]);
        // 先建定義（驗證失敗不改實體），再把原刀具換成連結的已挖洞
        let shared_id =
            self.add_shared_hole(name.to_owned(), entities, Vec::new(), [0.0, 0.0], *draft)?;
        let mut groups = groups.clone();
        groups[gi].remove(oi);
        groups.retain(|g| !g.is_empty());
        let base_geom = if groups.len() == 1 && groups[0].len() == 1 {
            let only = groups
                .into_iter()
                .next()
                .unwrap()
                .into_iter()
                .next()
                .unwrap();
            if only.m == DMat4::IDENTITY.to_cols_array() {
                only.geom
            } else {
                Geom::Bool {
                    op: BoolOp::Union,
                    groups: vec![vec![only]],
                }
            }
        } else {
            Geom::Bool {
                op: BoolOp::Cut,
                groups,
            }
        };
        let feature_id = new_id("shole");
        let Some(SceneNode::Solid(sol)) = self.find_mut(solid_id) else {
            return Err("找不到要擷取共用孔的實體".into());
        };
        sol.geom = base_geom;
        sol.shared_holes.push(SharedHoleFeature {
            id: feature_id.clone(),
            shared_id: shared_id.clone(),
            position: position.to_array(),
            direction: direction.to_array(),
            x_dir: x_dir.to_array(),
            depth: Some(dist.abs()),
        });
        Ok((shared_id, feature_id))
    }

    /// 改共用孔名稱；名稱空白或不存在回 `false`。
    pub fn rename_shared_hole(&mut self, shared_id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(def) = self
            .part_library
            .shared_holes
            .iter_mut()
            .find(|h| h.id == shared_id)
        else {
            return false;
        };
        def.name = name.to_owned();
        true
    }

    /// 編輯共用孔草圖存回：整份換圖元＋約束，全部已挖洞在下一次
    /// flatten 依新外型重新挖。定義不存在或內容不正確回 `Err` 且不改文件。
    pub fn update_shared_hole(
        &mut self,
        shared_id: &str,
        entities: Vec<SketchEntity>,
        constraints: Vec<SketchConstraint>,
    ) -> Result<(), String> {
        let Some(old) = self.shared_hole(shared_id).cloned() else {
            return Err("找不到共用孔".into());
        };
        let next = SharedHole {
            entities,
            constraints,
            ..old
        };
        next.validate()?;
        let Some(def) = self
            .part_library
            .shared_holes
            .iter_mut()
            .find(|h| h.id == shared_id)
        else {
            return Err("找不到共用孔".into());
        };
        *def = next;
        Ok(())
    }

    /// 刪除共用孔定義。仍被已挖洞引用時回 `Err(引用數)`（比照 HoleSpec）；
    /// 不存在回 `Err(0)`，呼叫端先查存在性以給不同訊息。
    pub fn delete_shared_hole(&mut self, shared_id: &str) -> Result<(), usize> {
        if self.shared_hole(shared_id).is_none() {
            return Err(0);
        }
        let count = self.shared_hole_ref_count(shared_id);
        if count > 0 {
            return Err(count);
        }
        self.part_library.shared_holes.retain(|h| h.id != shared_id);
        Ok(())
    }

    fn shared_hole_list(&self, target: &SharedHoleTarget) -> Option<&[SharedHoleFeature]> {
        match target {
            SharedHoleTarget::Solid(id) => match self.find(id) {
                Some(SceneNode::Solid(sol)) => Some(sol.shared_holes.as_slice()),
                _ => None,
            },
            SharedHoleTarget::Instance {
                assembly_id,
                instance_id,
            } => match assembly_id {
                Some(aid) => self
                    .assembly(aid)?
                    .instances
                    .iter()
                    .find(|i| &i.id == instance_id)
                    .map(|i| i.shared_holes.as_slice()),
                None => match self.find(instance_id) {
                    Some(SceneNode::Instance(i)) => Some(i.shared_holes.as_slice()),
                    _ => None,
                },
            },
        }
    }

    fn shared_hole_list_mut(
        &mut self,
        target: &SharedHoleTarget,
    ) -> Option<&mut Vec<SharedHoleFeature>> {
        match target {
            SharedHoleTarget::Solid(id) => match self.find_mut(id) {
                Some(SceneNode::Solid(sol)) => Some(&mut sol.shared_holes),
                _ => None,
            },
            SharedHoleTarget::Instance {
                assembly_id,
                instance_id,
            } => match assembly_id {
                Some(aid) => match self.find_mut(aid) {
                    Some(SceneNode::Assembly(a)) => a
                        .instances
                        .iter_mut()
                        .find(|i| &i.id == instance_id)
                        .map(|i| &mut i.shared_holes),
                    _ => None,
                },
                None => match self.find_mut(instance_id) {
                    Some(SceneNode::Instance(i)) => Some(&mut i.shared_holes),
                    _ => None,
                },
            },
        }
    }

    /// 某宿主的共用孔已挖洞清單（複本，UI 顯示用）；宿主不存在回 `None`。
    pub fn shared_holes_for(&self, target: &SharedHoleTarget) -> Option<Vec<SharedHoleFeature>> {
        self.shared_hole_list(target)
            .map(<[SharedHoleFeature]>::to_vec)
    }

    /// 用共用孔外型在宿主上挖一個洞：位置／方向／面內基準是宿主局部
    /// 座標（草圖原點對到 `position`），`depth=None` 貫穿、`Some` 盲孔。
    /// 方向與面內基準會正交化後存入。回傳新已挖洞 id。
    #[allow(clippy::too_many_arguments)]
    pub fn add_shared_hole_use(
        &mut self,
        target: &SharedHoleTarget,
        shared_id: &str,
        position: Vec3,
        direction: Vec3,
        x_dir: Vec3,
        depth: Option<f64>,
    ) -> Result<String, String> {
        if self.shared_hole(shared_id).is_none() {
            return Err("找不到共用孔".into());
        }
        let dir = DVec3::from_array(direction);
        let x = DVec3::from_array(x_dir);
        if position.iter().any(|v| !v.is_finite())
            || !dir.is_finite()
            || dir.length_squared() <= 1e-18
            || !x.is_finite()
            || depth.is_some_and(|d| !d.is_finite() || d <= 0.0)
        {
            return Err("共用孔的位置、方向或深度不正確".into());
        }
        let direction = dir.normalize();
        // 面內基準：x_dir 投影到打孔面；退化（與法線平行）時取任意垂直軸
        let mut x_dir = (x - direction * x.dot(direction)).normalize_or_zero();
        if x_dir.length_squared() <= 1e-18 {
            let helper = if direction.x.abs() <= direction.y.abs()
                && direction.x.abs() <= direction.z.abs()
            {
                DVec3::X
            } else if direction.y.abs() <= direction.z.abs() {
                DVec3::Y
            } else {
                DVec3::Z
            };
            x_dir = helper.cross(direction).normalize();
        }
        let Some(holes) = self.shared_hole_list_mut(target) else {
            return Err("找不到要挖共用孔的實體或零件".into());
        };
        let id = new_id("shole");
        holes.push(SharedHoleFeature {
            id: id.clone(),
            shared_id: shared_id.to_owned(),
            position,
            direction: direction.to_array(),
            x_dir: x_dir.to_array(),
            depth,
        });
        Ok(id)
    }

    /// 刪除宿主上的一個共用孔已挖洞；宿主或洞不存在回 `false`。
    pub fn delete_shared_hole_use(&mut self, target: &SharedHoleTarget, hole_id: &str) -> bool {
        let Some(holes) = self.shared_hole_list_mut(target) else {
            return false;
        };
        let before = holes.len();
        holes.retain(|h| h.id != hole_id);
        holes.len() != before
    }

    /// 是否有共用孔定義或任何已挖洞（決定 `.d123` 是否需要寫版本 7）。
    pub fn has_shared_hole_data(&self) -> bool {
        if !self.part_library.shared_holes.is_empty()
            || self
                .part_library
                .parts
                .iter()
                .any(|p| !p.shared_holes.is_empty())
        {
            return true;
        }
        fn walk(nodes: &[SceneNode]) -> bool {
            nodes.iter().any(|n| match n {
                SceneNode::Solid(sol) => !sol.shared_holes.is_empty(),
                SceneNode::Assembly(a) => a.instances.iter().any(|i| !i.shared_holes.is_empty()),
                SceneNode::Instance(i) => !i.shared_holes.is_empty(),
                SceneNode::Group(g) => walk(&g.children),
                SceneNode::Sketch(_) => false,
            })
        }
        walk(&self.nodes)
    }

    /// 是否有孔規格或任何螺孔（決定 `.d123` 是否需要寫版本 6）。
    pub fn has_hole_data(&self) -> bool {
        if !self.hole_specs.is_empty()
            || self.part_library.parts.iter().any(|p| !p.holes.is_empty())
        {
            return true;
        }
        fn walk(nodes: &[SceneNode]) -> bool {
            nodes.iter().any(|n| match n {
                SceneNode::Solid(sol) => !sol.holes.is_empty(),
                SceneNode::Assembly(a) => a.instances.iter().any(|i| !i.holes.is_empty()),
                SceneNode::Instance(i) => !i.holes.is_empty(),
                SceneNode::Group(g) => walk(&g.children),
                SceneNode::Sketch(_) => false,
            })
        }
        walk(&self.nodes)
    }

    /// 是否有舊版（0.21.1 以前）認不得的螺孔資料（決定 `.d123`
    /// 是否需要寫版本 8）：一般實體上的螺孔、零件模板螺孔、或
    /// 逐顆深度覆寫。舊版讀到會忽略這些欄位（實體孔整顆消失、
    /// 覆寫深度變回規格深度），存回就遺失，所以必須升 8 讓舊版
    /// 明確拒絕（比照版本 6 的孔、版本 7 的共用孔）。
    pub fn has_solid_hole_data(&self) -> bool {
        if self.part_library.parts.iter().any(|p| !p.holes.is_empty()) {
            return true;
        }
        fn any_override(holes: &[HoleFeature]) -> bool {
            holes.iter().any(|h| h.depth_override.is_some())
        }
        fn walk(nodes: &[SceneNode]) -> bool {
            nodes.iter().any(|n| match n {
                SceneNode::Solid(sol) => !sol.holes.is_empty(),
                SceneNode::Assembly(a) => a.instances.iter().any(|i| any_override(&i.holes)),
                SceneNode::Instance(i) => any_override(&i.holes),
                SceneNode::Group(g) => walk(&g.children),
                SceneNode::Sketch(_) => false,
            })
        }
        walk(&self.nodes)
    }

    pub fn set_sketch_entities(&mut self, id: &str, entities: Vec<SketchEntity>) -> bool {
        if let Some(SceneNode::Sketch(sk)) = self.find_mut(id) {
            sk.entities = entities;
            sk.face_contours = None;
            true
        } else {
            false
        }
    }

    /// 讀取草圖的 2D 約束清單（v0.18）。草圖不存在時回傳 `None`。
    pub fn sketch_constraints(&self, id: &str) -> Option<&[SketchConstraint]> {
        match self.find(id) {
            Some(SceneNode::Sketch(sk)) => Some(&sk.constraints),
            _ => None,
        }
    }

    /// 整份置換草圖的 2D 約束清單（v0.18）。Session 的 AddConstraint／RemoveConstraint／
    /// UpdateDimension 應走單條增刪（才能正確記歷程），不要直接調這個覆寫整份。
    pub fn set_sketch_constraints(&mut self, id: &str, constraints: Vec<SketchConstraint>) -> bool {
        if let Some(SceneNode::Sketch(sk)) = self.find_mut(id) {
            sk.constraints = constraints;
            true
        } else {
            false
        }
    }

    /// 草圖智慧縮放（v0.21.1）：倍率＋位移烘進圖元、約束尺寸與 2D 面
    /// 輪廓，草圖平面（`t` 的位置／方向／scale）不動。失敗不改文件。
    pub fn scale_sketch(&mut self, id: &str, factor: Vec2, offset: Vec2) -> Result<(), String> {
        let Some(SceneNode::Sketch(sk)) = self.find_mut(id) else {
            return Err("找不到要修改尺寸的草圖".into());
        };
        let (entities, constraints) =
            geom::sketch_constraints::scale_sketch(&sk.entities, &sk.constraints, factor, offset)?;
        if let Some(contours) = &mut sk.face_contours {
            for contour in contours.iter_mut() {
                for p in contour.iter_mut() {
                    *p = [factor[0] * p[0] + offset[0], factor[1] * p[1] + offset[1]];
                }
            }
        }
        sk.entities = entities;
        sk.constraints = constraints;
        Ok(())
    }

    pub fn replace_geom(&mut self, id: &str, geom: Geom) -> bool {
        if let Some(SceneNode::Solid(sol)) = self.find_mut(id) {
            sol.geom = geom;
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, ids: &[String]) {
        self.nodes.retain(|n| !ids.iter().any(|id| id == n.id()));
    }

    pub fn translate(&mut self, ids: &[String], delta: Vec3) {
        for id in ids {
            if let Some(n) = self.get_mut(id) {
                let p = &mut n.transform_mut().p;
                p[0] += delta[0];
                p[1] += delta[1];
                p[2] += delta[2];
            }
        }
    }

    /// 以世界空間樞軸與軸線旋轉（角度單位為弧度）。
    pub fn rotate(&mut self, ids: &[String], axis: Vec3, angle_rad: f64, pivot: Vec3) {
        let ax = DVec3::from_array(axis).normalize_or(DVec3::Z);
        let q = DQuat::from_axis_angle(ax, angle_rad);
        let pv = DVec3::from_array(pivot);
        for id in ids {
            if let Some(n) = self.get_mut(id) {
                let t = n.transform_mut();
                let p = pv + q * (DVec3::from_array(t.p) - pv);
                let nq =
                    (q * DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize()).normalize();
                t.p = [p.x, p.y, p.z];
                t.q = [nq.x, nq.y, nq.z, nq.w];
            }
        }
    }

    /// 沿物體局部軸向縮放；若指定 pivot，縮放後該世界座標保持固定。
    pub fn scale(&mut self, ids: &[String], factor: Vec3, pivot: Option<Vec3>) {
        let f = DVec3::from_array(factor);
        for id in ids {
            if let Some(n) = self.get_mut(id) {
                let t = n.transform_mut();
                t.s = [t.s[0] * f.x, t.s[1] * f.y, t.s[2] * f.z];
                if let Some(pv_arr) = pivot {
                    let pv = DVec3::from_array(pv_arr);
                    let q = DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize();
                    let rel = q.inverse() * (DVec3::from_array(t.p) - pv);
                    let scaled = DVec3::new(rel.x * f.x, rel.y * f.y, rel.z * f.z);
                    let new_p = pv + q * scaled;
                    t.p = [new_p.x, new_p.y, new_p.z];
                }
            }
        }
    }

    /// 智慧縮放：在最上層物體自身座標（不含縮放）中套用 `x' = factor * x + offset`。
    pub fn resize(&mut self, id: &str, factor: Vec3, offset: Vec3) -> bool {
        let Some(n) = self.get_mut(id) else {
            return false;
        };
        let t = n.transform_mut();
        let q = DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize();
        t.p = (DVec3::from_array(t.p) + q * DVec3::from_array(offset)).to_array();
        t.s = [t.s[0] * factor[0], t.s[1] * factor[1], t.s[2] * factor[2]];
        true
    }

    pub fn set_transform(&mut self, id: &str, t: Transform) -> bool {
        if let Some(n) = self.find_mut(id) {
            *n.transform_mut() = t;
            true
        } else {
            false
        }
    }

    pub fn set_color(&mut self, ids: &[String], color: &str) {
        fn walk(n: &mut SceneNode, c: &str) {
            match n {
                SceneNode::Solid(s) => {
                    s.color = c.to_owned();
                    if let Some(m) = &mut s.mat
                        && m.preset != "default"
                    {
                        m.overlay = true;
                    }
                }
                SceneNode::Group(g) => g.children.iter_mut().for_each(|ch| walk(ch, c)),
                // 組裝：所有實例一併改色（與群組遞迴語義一致）
                SceneNode::Assembly(a) => {
                    for inst in &mut a.instances {
                        inst.color = Some(c.to_owned());
                    }
                }
                // Instance：顏色覆寫（不改零件庫預設色，其他 Instance 不受影響）
                SceneNode::Instance(i) => i.color = Some(c.to_owned()),
                SceneNode::Sketch(_) => {}
            }
        }
        for id in ids {
            if let Some(n) = self.get_mut(id) {
                walk(n, color);
            }
        }
    }

    /// 設定材質（群組會套用到所有子實體）；若同時傳入 color 則一併更新顏色。
    pub fn set_material(&mut self, ids: &[String], mat: MaterialSpec, color: Option<&str>) {
        fn walk(n: &mut SceneNode, mat: &MaterialSpec, color: Option<&str>) {
            match n {
                SceneNode::Solid(s) => {
                    s.mat = Some(mat.clone());
                    if let Some(c) = color {
                        s.color = c.to_owned();
                    }
                }
                SceneNode::Group(g) => g.children.iter_mut().for_each(|ch| walk(ch, mat, color)),
                // 組裝實例與 Instance 沒有材質欄位，比照草圖不作用
                SceneNode::Assembly(_) | SceneNode::Instance(_) => {}
                SceneNode::Sketch(_) => {}
            }
        }
        for id in ids {
            if let Some(n) = self.get_mut(id) {
                walk(n, &mat, color);
            }
        }
    }

    /// 以 id 查自訂材質定義（0.29.0）。
    pub fn custom_material(&self, id: &str) -> Option<&CustomMaterial> {
        self.custom_materials.iter().find(|m| m.id == id)
    }

    /// 節點材質引用解析成自訂材質定義（沒有引用或定義不存在時 None）。
    pub fn resolve_custom<'a>(&'a self, mat: Option<&MaterialSpec>) -> Option<&'a CustomMaterial> {
        mat.and_then(|m| m.custom.as_deref())
            .and_then(|id| self.custom_material(id))
    }

    /// 引用某自訂材質的實體數（刪除前檢查用）。
    pub fn custom_material_ref_count(&self, id: &str) -> usize {
        fn walk(nodes: &[SceneNode], id: &str) -> usize {
            nodes
                .iter()
                .map(|n| match n {
                    SceneNode::Solid(s) => usize::from(
                        s.mat
                            .as_ref()
                            .is_some_and(|m| m.custom.as_deref() == Some(id)),
                    ),
                    SceneNode::Group(g) => walk(&g.children, id),
                    _ => 0,
                })
                .sum()
        }
        walk(&self.nodes, id)
    }

    /// 刪除自訂材質定義；仍被引用時回 Err(引用數)（存在性由呼叫端先查）。
    /// 連帶清掉不再被任何材質引用的保留貼圖。
    pub fn delete_custom_material(&mut self, id: &str) -> Result<(), usize> {
        let count = self.custom_material_ref_count(id);
        if count > 0 {
            return Err(count);
        }
        self.custom_materials.retain(|m| m.id != id);
        let used: HashSet<&str> = self
            .custom_materials
            .iter()
            .flat_map(|m| {
                [
                    m.textures.base_color.as_ref(),
                    m.textures.metallic_roughness.as_ref(),
                    m.textures.normal.as_ref(),
                    m.textures.emissive.as_ref(),
                    m.textures.occlusion.as_ref(),
                ]
            })
            .flatten()
            .map(|r| r.texture.as_str())
            .collect();
        self.textures.retain(|t| used.contains(t.id.as_str()));
        Ok(())
    }

    /// 是否有舊版認不得的自訂材質資料（決定 `.d123` 是否寫版本 9，0.29.0）：
    /// 自訂材質定義、保留貼圖、節點引用自訂材質、或網格含 UV。
    pub fn has_custom_material_data(&self) -> bool {
        if !self.custom_materials.is_empty() || !self.textures.is_empty() {
            return true;
        }
        self.nodes_need_custom_material_format()
    }

    /// 存檔要帶的自訂材質與貼圖（0.31.0）：只留仍被物體引用的定義，
    /// 以及這些定義引用的貼圖。沒用到的定義留在個人材質庫，不塞進檔案。
    /// 記憶體裡的文件不動（復原歷史照舊）。
    pub fn used_custom_material_data(&self) -> (Vec<CustomMaterial>, Vec<StoredTexture>) {
        let materials: Vec<CustomMaterial> = self
            .custom_materials
            .iter()
            .filter(|m| self.custom_material_ref_count(&m.id) > 0)
            .cloned()
            .collect();
        let used: HashSet<&str> = materials
            .iter()
            .flat_map(geom::material_lib::referenced_texture_ids)
            .collect();
        let textures = self
            .textures
            .iter()
            .filter(|t| used.contains(t.id.as_str()))
            .cloned()
            .collect();
        (materials, textures)
    }

    /// 節點引用自訂材質或網格帶 UV（版本 9 判斷的一半）。
    fn nodes_need_custom_material_format(&self) -> bool {
        fn walk(nodes: &[SceneNode]) -> bool {
            nodes.iter().any(|n| match n {
                SceneNode::Solid(s) => {
                    s.mat.as_ref().is_some_and(|m| m.custom.is_some()) || s.geom.has_uv()
                }
                SceneNode::Group(g) => walk(&g.children),
                _ => false,
            })
        }
        walk(&self.nodes)
    }

    pub fn set_prim_params(
        &mut self,
        id: &str,
        params: BTreeMap<String, f64>,
    ) -> Result<(), String> {
        let Some(SceneNode::Solid(s)) = self.find_mut(id) else {
            return Err("找不到對應的基本形體實體".into());
        };
        let Geom::Prim { kind, params: cur } = &mut s.geom else {
            return Err("此物體不是可調參數的基本形體".into());
        };
        let mut merged = cur.clone();
        for (k, v) in params {
            merged.insert(k, v);
        }
        kind.validate_params(&merged)?;
        *cur = merged;
        Ok(())
    }

    pub fn set_hidden(&mut self, ids: &[String], hidden: bool) {
        for id in ids {
            if let Some(n) = self.get_mut(id) {
                n.set_hidden(hidden);
            }
        }
    }

    pub fn show_all(&mut self) -> Vec<String> {
        let mut shown = Vec::new();
        for n in &mut self.nodes {
            if n.hidden() {
                n.set_hidden(false);
                shown.push(n.id().to_owned());
            }
        }
        shown
    }

    pub fn rename(&mut self, id: &str, name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(n) = self.find_mut(id) {
            n.set_name(trimmed.to_owned());
            // 改名後就不再是自動名稱，切換語系時不會被蓋掉
            n.set_auto(None);
            true
        } else {
            false
        }
    }

    pub fn group(&mut self, ids: &[String], custom_name: Option<&str>) -> Option<String> {
        let mut members = Vec::new();
        let mut first_idx = self.nodes.len();
        for (idx, n) in self.nodes.iter().enumerate() {
            if ids.iter().any(|id| id == n.id()) {
                members.push(n.clone());
                first_idx = first_idx.min(idx);
            }
        }
        if members.len() < 2 {
            return None;
        }
        let mut sum = [0.0; 3];
        for m in &members {
            let p = m.transform().p;
            sum[0] += p[0];
            sum[1] += p[1];
            sum[2] += p[2];
        }
        let k = members.len() as f64;
        let c = [sum[0] / k, sum[1] / k, sum[2] / k];
        for m in &mut members {
            let t = m.transform_mut();
            t.p[0] -= c[0];
            t.p[1] -= c[1];
            t.p[2] -= c[2];
        }
        self.remove(ids);
        let gid = new_id("g");
        let (name, auto) = match custom_name {
            Some(n) => (n.to_owned(), None),
            None => {
                let (n, a) = self.next_auto("panel.node.group", "群組");
                (n, Some(a))
            }
        };
        let g = SceneNode::Group(GroupNode {
            id: gid.clone(),
            name,
            auto,
            t: Transform {
                p: c,
                q: [0.0, 0.0, 0.0, 1.0],
                s: [1.0, 1.0, 1.0],
            },
            children: members,
            hidden: false,
        });
        let pos = first_idx.min(self.nodes.len());
        self.nodes.insert(pos, g);
        Some(gid)
    }

    pub fn ungroup(&mut self, id: &str) -> Vec<String> {
        let Some(idx) = self.nodes.iter().position(|n| n.id() == id) else {
            return Vec::new();
        };
        // 先確認是群組再移除，否則非群組物件會被直接刪掉
        if !matches!(self.nodes[idx], SceneNode::Group(_)) {
            return Vec::new();
        }
        let SceneNode::Group(g) = self.nodes.remove(idx) else {
            return Vec::new();
        };
        let gm = t_to_mat(&g.t);
        let mut kids_ids = Vec::with_capacity(g.children.len());
        for (off, mut ch) in g.children.into_iter().enumerate() {
            let wm = gm * t_to_mat(ch.transform_mut());
            *ch.transform_mut() = mat_to_t(wm);
            kids_ids.push(ch.id().to_owned());
            self.nodes.insert(idx + off, ch);
        }
        kids_ids
    }

    /// 取出最上層物體的副本（供剪貼簿使用），順序同 `ids`。
    pub fn copy_nodes(&self, ids: &[String]) -> Vec<SceneNode> {
        ids.iter().filter_map(|id| self.get(id).cloned()).collect()
    }

    /// 以新 id 與新名稱複製節點樹；一起複製的草圖改掛到複製出的宿主上。
    fn clone_fresh(&mut self, src: &[SceneNode]) -> Vec<SceneNode> {
        fn reid(n: &mut SceneNode, map: &mut HashMap<String, String>) {
            let prefix = match n {
                SceneNode::Solid(_) => "s",
                SceneNode::Group(_) => "g",
                SceneNode::Sketch(_) => "k",
                SceneNode::Assembly(_) => "asm",
                SceneNode::Instance(_) => "i",
            };
            let id = new_id(prefix);
            map.insert(n.id().to_owned(), id.clone());
            match n {
                SceneNode::Solid(s) => {
                    s.id = id;
                    for hole in &mut s.holes {
                        hole.id = new_id("hole");
                    }
                    for hole in &mut s.shared_holes {
                        hole.id = new_id("shole");
                    }
                }
                SceneNode::Sketch(k) => k.id = id,
                SceneNode::Group(g) => {
                    g.id = id;
                    for c in &mut g.children {
                        reid(c, map);
                    }
                }
                SceneNode::Assembly(a) => {
                    a.id = id;
                    // 實例全部換新 id，parent 指向舊實例 id 的 remap 到新 id，找不到清為 None
                    let mut inst_map: HashMap<String, String> = HashMap::new();
                    for inst in &mut a.instances {
                        let new = new_id("i");
                        inst_map.insert(inst.id.clone(), new.clone());
                        map.insert(inst.id.clone(), new.clone());
                        inst.id = new;
                    }
                    for inst in &mut a.instances {
                        inst.parent = inst.parent.as_ref().and_then(|p| inst_map.get(p).cloned());
                        // 孔換新 id（part_id 保留共用，副本仍指向同一零件庫條目）
                        for hole in &mut inst.holes {
                            hole.id = new_id("hole");
                        }
                        for hole in &mut inst.shared_holes {
                            hole.id = new_id("shole");
                        }
                    }
                }
                SceneNode::Instance(i) => {
                    i.id = id;
                    // part_id 保留共用（副本仍指向同一零件庫條目），孔換新 id
                    for hole in &mut i.holes {
                        hole.id = new_id("hole");
                    }
                    for hole in &mut i.shared_holes {
                        hole.id = new_id("shole");
                    }
                }
            }
        }
        fn rehost(n: &mut SceneNode, map: &HashMap<String, String>) {
            match n {
                SceneNode::Sketch(k) => {
                    if let Some(new) = k.host_id.as_ref().and_then(|h| map.get(h)) {
                        k.host_id = Some(new.clone());
                    }
                }
                SceneNode::Group(g) => g.children.iter_mut().for_each(|c| rehost(c, map)),
                // 組裝的 parent 已在 reid 時 remap
                SceneNode::Assembly(_) => {}
                SceneNode::Solid(_) | SceneNode::Instance(_) => {}
            }
        }
        let mut map = HashMap::new();
        let mut out = src.to_vec();
        for n in &mut out {
            reid(n, &mut map);
        }
        for n in &mut out {
            rehost(n, &map);
            let trimmed = n
                .name()
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .trim_end()
                .to_owned();
            match n.auto().map(|a| a.key.clone()) {
                // 自動名稱的副本沿用同一個 key，編號接在後面
                Some(key) => {
                    let (name, auto) = self.next_auto(&key, &trimmed);
                    n.set_name(name);
                    n.set_auto(Some(auto));
                }
                None => {
                    let base = trimmed.strip_suffix(" 副本").unwrap_or(&trimmed).to_owned();
                    let name = self.next_name(&base);
                    n.set_name(name);
                }
            }
            n.set_hidden(false);
        }
        out
    }

    /// 貼上剪貼簿內容並平移 `offset`，回傳新物體 id。
    pub fn paste(&mut self, clip: &[SceneNode], offset: Vec3) -> Vec<String> {
        let mut nodes = self.clone_fresh(clip);
        let ids: Vec<String> = nodes.iter().map(|n| n.id().to_owned()).collect();
        for n in &mut nodes {
            for (v, d) in n.transform_mut().p.iter_mut().zip(offset) {
                *v += d;
            }
        }
        self.nodes.append(&mut nodes);
        ids
    }

    /// 陣列／鏡射：每個世界變換各複製一份 `ids` 的最上層物體，回傳新物體 id（依「變換、物體」順序）。
    pub fn add_copies(&mut self, ids: &[String], matrices: &[DMat4]) -> Vec<String> {
        let src = self.copy_nodes(ids);
        let mut out = Vec::with_capacity(src.len() * matrices.len());
        for m in matrices {
            for mut n in self.clone_fresh(&src) {
                let t = mat_to_t(*m * t_to_mat(n.transform()));
                *n.transform_mut() = t;
                out.push(n.id().to_owned());
                self.nodes.push(n);
            }
        }
        out
    }

    pub fn flatten(&self, include_hidden: bool) -> Vec<FlatSolid<'_>> {
        fn walk<'a>(
            n: &'a SceneNode,
            lib: &'a PartLibrary,
            specs: &'a [HoleSpec],
            shared: &'a [SharedHole],
            parent: DMat4,
            top_id: &'a str,
            hidden: bool,
            include_hidden: bool,
            out: &mut Vec<FlatSolid<'a>>,
        ) {
            let h = hidden || n.hidden();
            if h && !include_hidden {
                return;
            }
            match n {
                SceneNode::Solid(s) => out.push(FlatSolid {
                    id: &s.id,
                    name: std::borrow::Cow::Borrowed(&s.name),
                    // 有螺孔／共用孔已挖洞時現組差集刀具（改規格／定義
                    // 即重挖）；都沒有時借用原幾何
                    geom: if s.holes.is_empty() && s.shared_holes.is_empty() {
                        std::borrow::Cow::Borrowed(&s.geom)
                    } else {
                        std::borrow::Cow::Owned(apply_shared_holes(
                            apply_holes(s.geom.clone(), &s.holes, specs),
                            &s.shared_holes,
                            shared,
                        ))
                    },
                    color: std::borrow::Cow::Borrowed(&s.color),
                    mat: s.mat.as_ref(),
                    world: parent * t_to_mat(&s.t),
                    top_id,
                    instance_id: None,
                    hidden: s.hidden,
                }),
                SceneNode::Group(g) => {
                    let w = parent * t_to_mat(&g.t);
                    for c in &g.children {
                        walk(c, lib, specs, shared, w, top_id, h, include_hidden, out);
                    }
                }
                SceneNode::Assembly(a) => {
                    let w = parent * t_to_mat(&a.t);
                    for inst in &a.instances {
                        if inst.hidden && !include_hidden {
                            continue;
                        }
                        // 連結零件庫的實例：幾何與預設色改讀零件庫條目（到零件庫編輯
                        // 一次，全部連結實例一起變）；找不到條目（孤兒引用）退回組裝
                        // 自己的原型幾何，不要讓實例消失。
                        let entry = inst.part_id.as_deref().and_then(|pid| lib.get(pid));
                        // data.clone() 是每個實例一份的執行期暫時複製：文件裡只存一份，
                        // geom_key 只看 hash+part、ensure_meshes 以 key 去重，不會重複算網格。
                        let geom = match entry {
                            Some(e) => Geom::Imported {
                                format: "step".into(),
                                data: e.data.clone(),
                                hash: e.source_step_hash.clone(),
                                name: Some(e.source_name.clone()),
                                part: Some(e.proto_id),
                            },
                            None => Geom::Imported {
                                format: "step".into(),
                                data: a.data.clone(),
                                hash: a.source_hash.clone(),
                                name: Some(a.source_name.clone()),
                                part: Some(inst.proto_id),
                            },
                        };
                        let geom = apply_shared_holes(
                            apply_holes(geom, &inst.holes, specs),
                            &inst.shared_holes,
                            shared,
                        );
                        let proto_color = a
                            .protos
                            .iter()
                            .find(|p| p.proto_id == inst.proto_id)
                            .and_then(|p| p.color.as_deref());
                        let entry_color = entry.and_then(|e| e.color.as_deref());
                        // 顏色優先序：實例覆寫 → 零件預設色 → 原型色 → 預設色
                        let color: &str = inst
                            .color
                            .as_deref()
                            .or(entry_color)
                            .or(proto_color)
                            .unwrap_or(DEFAULT_COLOR);
                        let proto_name = a
                            .protos
                            .iter()
                            .find(|p| p.proto_id == inst.proto_id)
                            .and_then(|p| p.name.as_deref());
                        let name: std::borrow::Cow<'a, str> =
                            match inst.name.as_deref().or(proto_name) {
                                Some(n) => std::borrow::Cow::Borrowed(n),
                                None => {
                                    std::borrow::Cow::Owned(format!("零件 #{}", inst.proto_id + 1))
                                }
                            };
                        out.push(FlatSolid {
                            id: &inst.id,
                            name,
                            geom: std::borrow::Cow::Owned(geom),
                            color: std::borrow::Cow::Borrowed(color),
                            mat: None,
                            world: w * DMat4::from_cols_array(&inst.matrix),
                            top_id,
                            instance_id: Some(&inst.id),
                            hidden: a.hidden || inst.hidden,
                        });
                    }
                }
                SceneNode::Instance(i) => {
                    // 找不到零件庫條目（孤兒引用）就跳過不輸出
                    if let Some(e) = lib.get(&i.part_id) {
                        let geom = Geom::Imported {
                            format: "step".into(),
                            data: e.data.clone(),
                            hash: e.source_step_hash.clone(),
                            name: Some(e.source_name.clone()),
                            part: Some(e.proto_id),
                        };
                        // 顏色優先序：Instance 覆寫 → 零件預設色 → 預設色
                        let geom = apply_shared_holes(
                            apply_holes(geom, &i.holes, specs),
                            &i.shared_holes,
                            shared,
                        );
                        let color: &str = i
                            .color
                            .as_deref()
                            .or(e.color.as_deref())
                            .unwrap_or(DEFAULT_COLOR);
                        out.push(FlatSolid {
                            id: &i.id,
                            name: std::borrow::Cow::Borrowed(&i.name),
                            geom: std::borrow::Cow::Owned(geom),
                            color: std::borrow::Cow::Borrowed(color),
                            mat: None,
                            world: parent * t_to_mat(&i.t),
                            top_id,
                            // 它本身就是頂層節點，3D 點選走一般節點選取
                            instance_id: None,
                            hidden: i.hidden,
                        });
                    }
                }
                SceneNode::Sketch(_) => {}
            }
        }
        let mut out = Vec::new();
        for n in &self.nodes {
            walk(
                n,
                &self.part_library,
                &self.hole_specs,
                &self.part_library.shared_holes,
                DMat4::IDENTITY,
                n.id(),
                false,
                include_hidden,
                &mut out,
            );
        }
        out
    }

    // ---------- 爆炸圖（V0.19 階段 3） ----------

    /// 是否有可爆炸的對象（組裝實例或零件庫 Instance，遞迴群組）。
    /// UI 用來決定要不要顯示爆炸滑桿。
    pub fn has_explodable(&self) -> bool {
        fn walk(nodes: &[SceneNode]) -> bool {
            nodes.iter().any(|n| match n {
                SceneNode::Assembly(a) => !a.instances.is_empty(),
                SceneNode::Instance(_) => true,
                SceneNode::Group(g) => walk(&g.children),
                _ => false,
            })
        }
        walk(&self.nodes)
    }

    /// 設定爆炸百分比（夾在 0..=100；非有限值不接受回 `false`）。
    /// 只改顯示狀態，不動任何實例的原始矩陣／Transform。
    pub fn set_explode_percent(&mut self, percent: f64) -> bool {
        if !percent.is_finite() {
            return false;
        }
        self.explode_percent = percent.clamp(0.0, EXPLODE_PERCENT_MAX);
        true
    }

    /// 設定參與爆炸的一般物件（頂層實體、草圖、群組；其他種類與不存在的 id 會被濾掉，
    /// 重複的只留一個）。回傳濾完後清單是否與原本不同。
    pub fn set_explode_ids(&mut self, ids: &[String]) -> bool {
        let mut next: Vec<String> = Vec::new();
        for id in ids {
            let ok = matches!(
                self.get(id),
                Some(SceneNode::Solid(_) | SceneNode::Sketch(_) | SceneNode::Group(_))
            );
            if ok && !next.contains(id) {
                next.push(id.clone());
            }
        }
        if next == self.explode_ids {
            return false;
        }
        self.explode_ids = next;
        true
    }

    /// 設定單一實例的爆炸方向／距離覆寫（兩者皆 `None` = 恢復預設）。
    /// `assembly_id` 有值時指組裝內的實例，`None` 時 `instance_id` 是
    /// Instance 節點 id。方向會正規化後存入；零向量／非有限值、距離為
    /// 負或非有限值時回 `false` 且不改文件。找不到實例也回 `false`。
    pub fn set_explode_override(
        &mut self,
        assembly_id: Option<&str>,
        instance_id: &str,
        dir: Option<Vec3>,
        dist: Option<f64>,
    ) -> bool {
        let dir = match dir {
            Some(d) => {
                let v = DVec3::from_array(d);
                if v.to_array().iter().any(|c| !c.is_finite()) || v.length_squared() <= 1e-18 {
                    return false;
                }
                Some(v.normalize().to_array())
            }
            None => None,
        };
        if dist.is_some_and(|d| !d.is_finite() || d < 0.0) {
            return false;
        }
        match assembly_id {
            Some(aid) => {
                let Some(SceneNode::Assembly(a)) = self.find_mut(aid) else {
                    return false;
                };
                let Some(inst) = a.instances.iter_mut().find(|i| i.id == instance_id) else {
                    return false;
                };
                inst.explode_dir = dir;
                inst.explode_dist = dist;
                true
            }
            None => {
                if matches!(self.get(instance_id), Some(SceneNode::Instance(_))) {
                    let Some(SceneNode::Instance(i)) = self.find_mut(instance_id) else {
                        return false;
                    };
                    i.explode_dir = dir;
                    i.explode_dist = dist;
                    return true;
                }
                // 一般物件（實體／草圖／群組，0.33.5）：覆寫存文件層 map。
                if !matches!(
                    self.get(instance_id),
                    Some(SceneNode::Solid(_) | SceneNode::Sketch(_) | SceneNode::Group(_))
                ) {
                    return false;
                }
                match dir {
                    Some(dir) => {
                        self.explode_overrides
                            .insert(instance_id.to_owned(), ExplodeOverride { dir, dist });
                    }
                    None => {
                        self.explode_overrides.remove(instance_id);
                    }
                }
                true
            }
        }
    }

    /// 某實例目前生效的爆炸方向（單位向量）與最大距離（mm），含預設值；
    /// 第三個值表示是否用了覆寫。找不到實例回 `None`。UI 編輯欄位用。
    pub fn explode_effective(
        &self,
        assembly_id: Option<&str>,
        instance_id: &str,
    ) -> Option<(Vec3, f64, bool)> {
        let items = self.explode_items();
        let (center, default_dist) = explode_center(&items);
        items
            .iter()
            .enumerate()
            .find(|(_, it)| it.id == instance_id && it.assembly_id.as_deref() == assembly_id)
            .map(|(idx, it)| {
                let (dir, dist) = it.effective(center, default_dist, idx, items.len());
                (dir.to_array(), dist, it.dir.is_some() || it.dist.is_some())
            })
    }

    /// 全部爆炸對象的生效方向（顯示方向箭頭用，0.33.5）：
    /// (組裝 id, 物件 id, 名稱, 世界位置, 單位方向, 最大距離 mm, 是否覆寫)。
    pub fn explode_arrows(&self) -> Vec<(Option<String>, String, String, Vec3, Vec3, f64, bool)> {
        let items = self.explode_items();
        let (center, default_dist) = explode_center(&items);
        items
            .iter()
            .enumerate()
            .map(|(idx, it)| {
                let (dir, dist) = it.effective(center, default_dist, idx, items.len());
                let name = match &it.assembly_id {
                    Some(aid) => self
                        .assembly(aid)
                        .and_then(|a| a.instances.iter().find(|i| i.id == it.id))
                        .and_then(|i| i.name.clone())
                        .unwrap_or_else(|| it.id.clone()),
                    None => self
                        .get(&it.id)
                        .map(|n| n.name().to_owned())
                        .unwrap_or_else(|| it.id.clone()),
                };
                (
                    it.assembly_id.clone(),
                    it.id.clone(),
                    name,
                    it.pos.to_array(),
                    dir.to_array(),
                    dist,
                    it.dir.is_some() || it.dist.is_some(),
                )
            })
            .collect()
    }

    /// 收集全部可爆炸實例（組裝實例＋零件庫 Instance，遞迴群組）與其
    /// 世界位置。隱藏中的也收集，讓爆炸中心不因隱藏／顯示而跳動；
    /// 孤兒 Instance（零件庫條目遺失、flatten 不輸出）不收集。
    fn explode_items(&self) -> Vec<ExplodeItem> {
        fn walk(nodes: &[SceneNode], lib: &PartLibrary, parent: DMat4, out: &mut Vec<ExplodeItem>) {
            for n in nodes {
                let w = parent * t_to_mat(n.transform());
                match n {
                    SceneNode::Group(g) => walk(&g.children, lib, w, out),
                    SceneNode::Assembly(a) => {
                        for inst in &a.instances {
                            let iw = w * DMat4::from_cols_array(&inst.matrix);
                            out.push(ExplodeItem {
                                id: inst.id.clone(),
                                assembly_id: Some(a.id.clone()),
                                pos: iw.transform_point3(DVec3::ZERO),
                                dir: inst.explode_dir,
                                dist: inst.explode_dist,
                            });
                        }
                    }
                    SceneNode::Instance(i) => {
                        if lib.get(&i.part_id).is_some() {
                            out.push(ExplodeItem {
                                id: i.id.clone(),
                                assembly_id: None,
                                pos: w.transform_point3(DVec3::ZERO),
                                dir: i.explode_dir,
                                dist: i.explode_dist,
                            });
                        }
                    }
                    SceneNode::Solid(_) | SceneNode::Sketch(_) => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.nodes, &self.part_library, DMat4::IDENTITY, &mut out);
        // 使用者選取的一般物件（實體／草圖／群組）：以節點原點當位置，和實例同一套規則
        for n in &self.nodes {
            if !self.explode_ids.iter().any(|id| id == n.id()) {
                continue;
            }
            if matches!(
                n,
                SceneNode::Solid(_) | SceneNode::Sketch(_) | SceneNode::Group(_)
            ) {
                let ov = self.explode_overrides.get(n.id());
                out.push(ExplodeItem {
                    id: n.id().to_owned(),
                    assembly_id: None,
                    pos: t_to_mat(n.transform()).transform_point3(DVec3::ZERO),
                    dir: ov.map(|o| o.dir),
                    dist: ov.and_then(|o| o.dist),
                });
            }
        }
        out
    }

    /// 各爆炸對象在給定百分比下的位移（key 是實例 id 或一般物件的頂層 id）。
    fn explode_offsets(&self, percent: f64) -> HashMap<String, DVec3> {
        if !percent.is_finite() || percent <= 0.0 {
            return HashMap::new();
        }
        let percent = percent.min(EXPLODE_PERCENT_MAX);
        let items = self.explode_items();
        if items.is_empty() {
            return HashMap::new();
        }
        let (center, default_dist) = explode_center(&items);
        items
            .iter()
            .enumerate()
            .map(|(idx, it)| {
                let (dir, dist) = it.effective(center, default_dist, idx, items.len());
                (it.id.clone(), dir * dist * percent / 100.0)
            })
            .collect()
    }

    /// 草圖的顯示用攤平：同 `sketches`，但爆炸對象的草圖世界矩陣再套上爆炸位移
    /// （實體走 `flatten_display_at`）。原始 Transform 不改。
    pub fn sketches_display_at(&self, include_hidden: bool, percent: f64) -> Vec<FlatSketch<'_>> {
        let mut out = self.sketches(include_hidden);
        let offsets = self.explode_offsets(percent);
        if offsets.is_empty() {
            return out;
        }
        for sk in &mut out {
            if let Some(off) = offsets.get(sk.top_id)
                && off.length_squared() > 0.0
            {
                sk.world = DMat4::from_translation(*off) * sk.world;
            }
        }
        out
    }

    /// 顯示用攤平：同 `flatten`，但組裝實例與零件庫 Instance 的世界矩陣
    /// 再套上爆炸位移（方向 × 最大距離 × 百分比）。原始矩陣／Transform
    /// 不改；匯出、布林、automation 等模型用途仍用 `flatten`（未爆炸）。
    pub fn flatten_display(&self, include_hidden: bool) -> Vec<FlatSolid<'_>> {
        self.flatten_display_at(include_hidden, self.explode_percent)
    }

    /// 同 `flatten_display`，但百分比用傳入值（滑桿拖動中的即時預覽，
    /// 放開才寫入文件並記一筆 Undo）。
    pub fn flatten_display_at(&self, include_hidden: bool, percent: f64) -> Vec<FlatSolid<'_>> {
        let mut out = self.flatten(include_hidden);
        let offsets = self.explode_offsets(percent);
        if offsets.is_empty() {
            return out;
        }
        for flat in &mut out {
            // 組裝實例 flat.id 是實例 id；Instance 節點 flat.id 是節點 id；
            // 使用者選取爆炸的一般物件則以頂層 id（實體本身或所屬群組）查位移。
            if let Some(off) = offsets.get(flat.id).or_else(|| offsets.get(flat.top_id))
                && off.length_squared() > 0.0
            {
                flat.world = DMat4::from_translation(*off) * flat.world;
            }
        }
        out
    }

    /// 草圖（含匯入的 2D 面、矩形面等）在世界座標下的外框；Z 厚度為 0 的草圖，外框也可能是平的。
    /// `id` 是草圖節點 id，或包著草圖的頂層群組 id；多張草圖取聯集，沒有圖元回 `None`。
    /// 對齊等「依外框擺放」的功能用它讓面和實體一樣參與。
    pub fn sketch_world_bbox(&self, id: &str) -> Option<geom::BBox> {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        let mut any = false;
        for sk in self.sketches(true) {
            if sk.node.id != id && sk.top_id != id {
                continue;
            }
            let mut bbox = geom::sketch::entities_bbox(&sk.node.entities);
            if let Some(contours) = &sk.node.face_contours {
                for p in contours.iter().flatten() {
                    bbox = Some(match bbox {
                        None => [p[0], p[1], p[0], p[1]],
                        Some(b) => [
                            b[0].min(p[0]),
                            b[1].min(p[1]),
                            b[2].max(p[0]),
                            b[3].max(p[1]),
                        ],
                    });
                }
            }
            let Some(b) = bbox else { continue };
            for (x, y) in [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])] {
                let w = sk.world.transform_point3(DVec3::new(x, y, 0.0));
                for (i, v) in [w.x, w.y, w.z].into_iter().enumerate() {
                    min[i] = min[i].min(v);
                    max[i] = max[i].max(v);
                }
                any = true;
            }
        }
        (any && min.iter().chain(&max).all(|v| v.is_finite())).then_some(geom::BBox { min, max })
    }

    pub fn sketches(&self, include_hidden: bool) -> Vec<FlatSketch<'_>> {
        fn walk<'a>(
            n: &'a SceneNode,
            parent: DMat4,
            top_id: &'a str,
            hidden: bool,
            include_hidden: bool,
            out: &mut Vec<FlatSketch<'a>>,
        ) {
            let h = hidden || n.hidden();
            if h && !include_hidden {
                return;
            }
            let w = parent * t_to_mat(n.transform());
            match n {
                SceneNode::Sketch(sk) => out.push(FlatSketch {
                    node: sk,
                    world: w,
                    top_id,
                }),
                SceneNode::Group(g) => {
                    for c in &g.children {
                        walk(c, w, top_id, h, include_hidden, out);
                    }
                }
                SceneNode::Solid(_) | SceneNode::Assembly(_) | SceneNode::Instance(_) => {}
            }
        }
        let mut out = Vec::new();
        for n in &self.nodes {
            walk(n, DMat4::IDENTITY, n.id(), false, include_hidden, &mut out);
        }
        out
    }

    pub fn make_boolean(
        &self,
        op: BoolOp,
        ids: &[String],
    ) -> Result<(Geom, Transform, String, Option<MaterialSpec>), String> {
        if ids.len() < 2 {
            return Err("請至少選取兩個物體".into());
        }
        let target = self.get(&ids[0]).ok_or("找不到目標物體")?;
        if matches!(target, SceneNode::Sketch(_)) {
            return Err("草圖不能直接合併".into());
        }
        let tgt_t = match target {
            SceneNode::Solid(s) => &s.t,
            SceneNode::Group(g) => &g.t,
            // 組裝以節點自身的 t 為布林座標系，實例由 flatten 展開成運算元
            SceneNode::Assembly(a) => &a.t,
            SceneNode::Instance(i) => &i.t,
            SceneNode::Sketch(_) => unreachable!(),
        };
        let frame = DMat4::from_rotation_translation(
            DQuat::from_xyzw(tgt_t.q[0], tgt_t.q[1], tgt_t.q[2], tgt_t.q[3]).normalize(),
            DVec3::from_array(tgt_t.p),
        );
        let inv = frame.inverse();

        let flat_all = self.flatten(false);
        let mut groups = Vec::with_capacity(ids.len());
        let mut color = DEFAULT_COLOR.to_owned();
        let mut mat = None;
        for (gi, id) in ids.iter().enumerate() {
            let n = self.get(id).ok_or("找不到選取的物體")?;
            if matches!(n, SceneNode::Sketch(_)) {
                return Err("草圖不能直接合併".into());
            }
            let grp: Vec<Operand> = flat_all
                .iter()
                .filter(|f| f.top_id == id)
                .map(|f| {
                    if gi == 0 && color == DEFAULT_COLOR {
                        color = f.color.clone().into_owned();
                        mat = f.mat.cloned();
                    }
                    let m = (inv * f.world).to_cols_array();
                    Operand {
                        geom: f.geom.clone().into_owned(),
                        m,
                    }
                })
                .collect();
            if grp.is_empty() {
                return Err("選取的物體中有隱藏或空的群組".into());
            }
            groups.push(grp);
        }
        Ok((
            Geom::Bool { op, groups },
            Transform {
                p: tgt_t.p,
                q: tgt_t.q,
                s: [1.0, 1.0, 1.0],
            },
            color,
            mat,
        ))
    }

    pub fn commit_boolean(
        &mut self,
        op: BoolOp,
        ids: &[String],
        geom: Geom,
        t: Transform,
        color: String,
        mat: Option<MaterialSpec>,
    ) -> String {
        let first_idx = self
            .nodes
            .iter()
            .position(|n| ids.iter().any(|id| id == n.id()))
            .unwrap_or(self.nodes.len());
        self.remove(ids);
        let sid = new_id("s");
        let (name, auto) = self.next_auto(bool_name_key(op), &format!("{}實體", op.display_name()));
        let pos = first_idx.min(self.nodes.len());
        self.nodes.insert(
            pos,
            SceneNode::Solid(SolidNode {
                id: sid.clone(),
                name,
                auto: Some(auto),
                t,
                geom,
                color,
                mat,
                hidden: false,
                holes: Vec::new(),
                shared_holes: Vec::new(),
            }),
        );
        sid
    }

    pub fn add_annotation(&mut self, kind: AnnotationKind) -> String {
        let id = new_id("a");
        self.annotations.push(Annotation {
            id: id.clone(),
            kind,
        });
        id
    }

    pub fn remove_annotation(&mut self, id: &str) -> bool {
        let before = self.annotations.len();
        self.annotations.retain(|x| x.id != id);
        self.annotations.len() != before
    }

    pub fn to_data(&self) -> DocData {
        DocData {
            nodes: self.nodes.clone(),
            annotations: self.annotations.clone(),
            part_library: self.part_library.clone(),
            hole_specs: self.hole_specs.clone(),
            explode_percent: self.explode_percent,
            explode_ids: self.explode_ids.clone(),
            explode_overrides: self.explode_overrides.clone(),
            display_unit: self.display_unit,
            custom_materials: self.custom_materials.clone(),
            textures: self.textures.clone(),
            anim_clips: self.anim_clips.clone(),
            physics: self.physics.clone(),
        }
    }

    /// 載入文件內容；回傳因 id 重複而換號的物體與標註數（舊版存出的檔可能有重複）。
    pub fn load_data(&mut self, data: DocData) -> usize {
        self.nodes = data.nodes;
        // 先換成新的標註清單再整理編號；原本整理的是載入前的舊清單，重複的編號沒被修掉
        self.annotations = data.annotations;
        self.part_library = data.part_library;
        self.hole_specs = data.hole_specs;
        // 舊檔一般孔規格遷移為客製螺紋規格（補標示，幾何不變，見 HoleSpec）
        for spec in &mut self.hole_specs {
            spec.migrate_legacy();
        }
        // 爆炸百分比夾在 0..=100；非有限值（壞檔）視為未爆炸
        self.explode_percent = if data.explode_percent.is_finite() {
            data.explode_percent.clamp(0.0, EXPLODE_PERCENT_MAX)
        } else {
            0.0
        };
        self.explode_ids = data.explode_ids;
        self.explode_ids
            .retain(|id| self.nodes.iter().any(|n| n.id() == id));
        self.explode_overrides = data.explode_overrides;
        self.explode_overrides
            .retain(|id, _| self.nodes.iter().any(|n| n.id() == id));
        // 顯示單位無條件覆寫：載入哪個檔案就用哪個檔案的單位（舊檔為 mm）
        self.display_unit = data.display_unit;
        self.custom_materials = data.custom_materials;
        self.textures = data.textures;
        self.anim_clips = data.anim_clips;
        self.physics = data.physics;
        reserve_ids(&self.nodes);
        for part in &self.part_library.parts {
            reserve_id(&part.part_id);
            for hole in &part.holes {
                reserve_id(&hole.id);
            }
            for hole in &part.shared_holes {
                reserve_id(&hole.id);
            }
        }
        for spec in &self.hole_specs {
            reserve_id(&spec.id);
        }
        for hole in &self.part_library.shared_holes {
            reserve_id(&hole.id);
        }
        for x in &self.annotations {
            reserve_id(&x.id);
        }
        for m in &self.custom_materials {
            reserve_id(&m.id);
        }
        for t in &self.textures {
            reserve_id(&t.id);
        }
        fn reserve_actions(list: &[geom::anim::AnimAction]) {
            for a in list {
                reserve_id(&a.id);
                if let geom::anim::ActionKind::Group { children } = &a.kind {
                    reserve_actions(children);
                }
            }
        }
        for c in &self.anim_clips {
            reserve_id(&c.id);
            reserve_actions(&c.actions);
        }
        let mut fixed = dedupe_ids(&mut self.nodes, &mut HashSet::new());
        // 零件模板的孔／已挖洞 id 比照節點：重複或空白換新號
        let mut seen_template = HashSet::new();
        for part in &mut self.part_library.parts {
            fixed += dedupe_hole_ids(&mut part.holes, &mut seen_template);
            fixed += dedupe_shared_hole_ids(&mut part.shared_holes, &mut seen_template);
        }
        // 孔規格 id 重複或空白時換新號（孔引用仍指向第一個保留原 id 的規格）
        let mut seen_specs = HashSet::new();
        for spec in &mut self.hole_specs {
            if spec.id.is_empty() || !seen_specs.insert(spec.id.clone()) {
                spec.id = new_id("spec");
                seen_specs.insert(spec.id.clone());
                fixed += 1;
            }
        }
        // 共用孔定義 id 重複或空白時換新號（已挖洞引用仍指向第一個保留原 id 的定義）
        let mut seen_shared = HashSet::new();
        for hole in &mut self.part_library.shared_holes {
            if hole.id.is_empty() || !seen_shared.insert(hole.id.clone()) {
                hole.id = new_id("shared");
                seen_shared.insert(hole.id.clone());
                fixed += 1;
            }
        }
        let mut seen = HashSet::new();
        for x in &mut self.annotations {
            if x.id.is_empty() || !seen.insert(x.id.clone()) {
                x.id = new_id("a");
                seen.insert(x.id.clone());
                fixed += 1;
            }
        }
        // 自訂材質／貼圖 id 重複或空白時換新號（引用仍指向第一個保留原 id 者）
        let mut seen_cm = HashSet::new();
        for m in &mut self.custom_materials {
            if m.id.is_empty() || !seen_cm.insert(m.id.clone()) {
                m.id = new_id("cm");
                seen_cm.insert(m.id.clone());
                fixed += 1;
            }
        }
        let mut seen_tex = HashSet::new();
        for t in &mut self.textures {
            if t.id.is_empty() || !seen_tex.insert(t.id.clone()) {
                t.id = new_id("tex");
                seen_tex.insert(t.id.clone());
                fixed += 1;
            }
        }
        // 0.21.1 相容：該版把零件庫／共用孔／孔規格與 Instance 名稱
        // 存成語言中立 auto token。還原後這些欄位已不存在，serde 讀檔
        // 時直接忽略、只留 `name` 裡建立當下的實際名稱；場景節點若帶
        // 非既有基底型 key 的 auto（instance_of 等 0.21.1 token，含
        // 已被忽略的 arg），在這裡清掉、保留 name 文字，顯示與存檔
        // 都回到原格式。既有節點 auto（方塊／差集實體等）不動。
        fn strip_foreign_auto(n: &mut SceneNode) {
            if n.auto()
                .is_some_and(|a| !NODE_AUTO_KEYS.contains(&a.key.as_str()))
            {
                n.set_auto(None);
            }
            if let SceneNode::Group(g) = n {
                for c in &mut g.children {
                    strip_foreign_auto(c);
                }
            }
        }
        for n in &mut self.nodes {
            strip_foreign_auto(n);
        }
        self.counters.clear();
        fn walk_names(n: &SceneNode, counters: &mut HashMap<String, u32>) {
            if let Some(a) = n.auto() {
                let e = counters.entry(a.key.clone()).or_insert(0);
                *e = (*e).max(a.index);
            }
            if let Some((base, num)) = n.name().rsplit_once(' ')
                && let Ok(v) = num.parse::<u32>()
            {
                let e = counters.entry(base.to_owned()).or_insert(0);
                *e = (*e).max(v);
            }
            if let SceneNode::Group(g) = n {
                for c in &g.children {
                    walk_names(c, counters);
                }
            }
        }
        for n in &self.nodes {
            walk_names(n, &mut self.counters);
        }
        fixed
    }

    pub fn to_project_json(&self) -> Result<String, String> {
        let solids = self.flatten(true);
        let nurbs = solids.iter().any(|f| f.geom.has_nurbs());
        let native = solids.iter().any(|f| f.geom.has_native_ids());
        fn needs_v5(nodes: &[SceneNode]) -> bool {
            nodes.iter().any(|n| match n {
                SceneNode::Assembly(_) | SceneNode::Instance(_) => true,
                SceneNode::Group(g) => needs_v5(&g.children),
                _ => false,
            })
        }
        // 版本 6 才認得孔與共用孔規格：0.19.1 讀到會忽略 hole_specs、
        // flatten 也不切孔，存回就遺失，所以含孔資料必須升 6 讓舊版明確拒絕。
        // V0.21 螺紋規格只多 pitch 可選欄位，舊版（0.20）讀新檔忽略 pitch、
        // 標示與底孔徑照常切削，不必升版讓舊版拒絕整個檔案。
        // 版本 5 認得組裝／Instance 節點與零件庫、4 認得自由曲面；
        // 都沒有時仍寫 2 或 3，舊版程式照樣能開。
        // 版本 7 才認得共用孔（草圖外型定義＋已挖洞）：舊版讀到會忽略
        // shared_holes、flatten 也不切外型刀具，孔會消失且存回遺失定義，
        // 所以含共用孔資料必須升 7 讓舊版明確拒絕（比照版本 6 的孔）。
        // 版本 8 才認得一般實體螺孔／零件模板螺孔／逐顆深度覆寫
        // （見 `has_solid_hole_data`），含這類資料升 8。
        // 版本 9 才認得自訂材質／保留貼圖／UV（0.29.0）：舊版讀到會忽略
        // custom_materials 與 uv、存回遺失，所以含這類資料升 9 讓舊版
        // 明確拒絕（比照版本 6/7/8）。
        // 0.31.0：只帶有用到的自訂材質（其餘在個人材質庫）
        let (used_materials, used_textures) = self.used_custom_material_data();
        let custom_data = !used_materials.is_empty()
            || !used_textures.is_empty()
            || self.nodes_need_custom_material_format();
        // 版本 11 才認得物理設定與取樣烘焙動作（0.35.0）：舊版讀到
        // physics 會忽略、Sampled 動作無法解析，所以含任一升 11。
        // 版本 10 才認得動畫段落（0.32.0）：舊版讀到會忽略 anim_clips、
        // 存回遺失錄下的動作，所以含段落升 10 讓舊版明確拒絕。
        let has_sampled = self.anim_clips.iter().any(|c| {
            c.actions
                .iter()
                .any(|a| matches!(a.kind, geom::anim::ActionKind::Sampled { .. }))
        });
        let version = if !self.physics.is_empty() || has_sampled {
            11
        } else if !self.anim_clips.is_empty() {
            10
        } else if custom_data {
            9
        } else if self.has_solid_hole_data() {
            8
        } else if self.has_shared_hole_data() {
            7
        } else if self.has_hole_data() {
            6
        } else if needs_v5(&self.nodes) || !self.part_library.is_empty() {
            5
        } else if nurbs {
            4
        } else if native {
            3
        } else {
            2
        };
        let proj = ProjectFile {
            format: "Drawing123D".into(),
            version,
            units: "mm".into(),
            created: None,
            doc: DocData {
                custom_materials: used_materials,
                textures: used_textures,
                ..self.to_data()
            },
        };
        serde_json::to_string(&proj).map_err(|e| format!("專案檔序列化失敗：{e}"))
    }

    pub fn parse_project_json(text: &str) -> Result<DocData, String> {
        let p: ProjectFile = serde_json::from_str(text)
            .map_err(|_| "檔案格式不正確（不是 Drawing123D 專案檔）".to_owned())?;
        if p.format != "Drawing123D" && p.format != "Design123" {
            return Err("檔案格式不正確（不是 Drawing123D 專案檔）".into());
        }
        if p.version > 11 {
            return Err("這個專案檔是較新版本建立的，無法開啟".into());
        }
        // 檔案內座標永遠是 mm（顯示單位存在 doc.display_unit）；
        // units 不是 mm 的檔案無法正確解讀，明確拒絕而不是默默縮放錯。
        if p.units != "mm" {
            return Err(format!("這個專案檔的單位是 {}，不是 mm，無法開啟", p.units));
        }
        Ok(p.doc)
    }
}

/// 孔刀具的擺放矩陣：圓柱／圓錐的局部 +Z 沿打孔方向（外法線的反向），
/// 原點在表面外側 `margin` 處，避免刀具端面與零件表面共面造成布林不穩。
fn hole_cutter_matrix(position: Vec3, outward: DVec3, margin: f64) -> [f64; 16] {
    let z = -outward;
    let helper = if z.x.abs() <= z.y.abs() && z.x.abs() <= z.z.abs() {
        DVec3::X
    } else if z.y.abs() <= z.z.abs() {
        DVec3::Y
    } else {
        DVec3::Z
    };
    let x = helper.cross(z).normalize();
    let y = z.cross(x);
    let origin = DVec3::from_array(position) + outward * margin;
    DMat4::from_cols(
        x.extend(0.0),
        y.extend(0.0),
        z.extend(0.0),
        origin.extend(1.0),
    )
    .to_cols_array()
}

/// 幾何的近似外框（宿主局部座標）：貫穿螺孔估宿主厚度用，只需
/// 保守（可高估、不可低估太多）。STEP 匯入／網格沒有參數可算，
/// 回 `None`（牙型退回切滿上限圈數）。
fn geom_bounds(g: &Geom) -> Option<(DVec3, DVec3)> {
    fn grow(acc: &mut Option<(DVec3, DVec3)>, p: DVec3) {
        if !p.is_finite() {
            return;
        }
        *acc = Some(match *acc {
            None => (p, p),
            Some((lo, hi)) => (lo.min(p), hi.max(p)),
        });
    }
    fn expand(b: (DVec3, DVec3), e: DVec3) -> (DVec3, DVec3) {
        (b.0 - e, b.1 + e)
    }
    match g {
        Geom::Prim { kind, params } => {
            let defs = kind.default_params();
            let get = |k: &str| {
                params
                    .get(k)
                    .or_else(|| defs.get(k))
                    .copied()
                    .unwrap_or(0.0)
            };
            let (lo, hi) = match kind {
                PrimKind::Box | PrimKind::Wedge => (
                    DVec3::new(-get("w") / 2.0, -get("d") / 2.0, 0.0),
                    DVec3::new(get("w") / 2.0, get("d") / 2.0, get("h")),
                ),
                PrimKind::Sphere | PrimKind::Hemisphere => {
                    let r = get("r");
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, 2.0 * r))
                }
                PrimKind::Cylinder | PrimKind::Prism | PrimKind::Pyramid => {
                    let r = get("r");
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, get("h")))
                }
                PrimKind::Cone => {
                    let r = get("r1").max(get("r2"));
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, get("h")))
                }
                PrimKind::Torus => {
                    let r = get("R") + get("r");
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, 2.0 * get("r")))
                }
                PrimKind::Thread => {
                    let r = get("d") / 2.0;
                    (DVec3::new(-r, -r, 0.0), DVec3::new(r, r, get("h")))
                }
            };
            (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
        }
        Geom::Bool { groups, .. } => {
            let mut acc = None;
            for op in groups.iter().flatten() {
                let b = geom_bounds(&op.geom)?;
                let m = DMat4::from_cols_array(&op.m);
                for x in [b.0.x, b.1.x] {
                    for y in [b.0.y, b.1.y] {
                        for z in [b.0.z, b.1.z] {
                            grow(&mut acc, m.transform_point3(DVec3::new(x, y, z)));
                        }
                    }
                }
            }
            acc
        }
        Geom::Extrude {
            profile,
            dist,
            draft,
        } => {
            let c = entities_bbox_center(&profile.entities)?;
            let e = entities_bbox_half_extent(&profile.entities)? + draft.abs() * dist.abs();
            Some((
                DVec3::new(c[0] - e, c[1] - e, dist.min(0.0)),
                DVec3::new(c[0] + e, c[1] + e, dist.max(0.0)),
            ))
        }
        Geom::Revolve { profile, axis, .. } => {
            let c = entities_bbox_center(&profile.entities)?;
            let e = entities_bbox_half_extent(&profile.entities)?;
            let center = DVec3::new(c[0], c[1], 0.0);
            let r = (center - DVec3::from_array(axis.p)).length() + e;
            let p = DVec3::from_array(axis.p);
            Some((p - DVec3::splat(r), p + DVec3::splat(r)))
        }
        Geom::FaceExtrude { base, dist, .. } => {
            geom_bounds(base).map(|b| expand(b, DVec3::splat(dist.abs())))
        }
        Geom::Fillet { base, .. } | Geom::Chamfer { base, .. } | Geom::Shell { base, .. } => {
            geom_bounds(base)
        }
        Geom::EdgeTweak { base, delta, .. } => {
            geom_bounds(base).map(|b| expand(b, DVec3::from_array(*delta).abs()))
        }
        Geom::TextExtrude {
            contours,
            dist,
            embed,
            ..
        } => {
            let mut acc = None;
            for p in contours.iter().flatten() {
                grow(
                    &mut acc,
                    DVec3::new(p[0], p[1], embed.map_or(0.0, |e| -e.abs())),
                );
                grow(&mut acc, DVec3::new(p[0], p[1], *dist));
            }
            acc
        }
        Geom::Nurbs { surface, .. } => {
            let mut acc = None;
            for p in &surface.points {
                grow(&mut acc, DVec3::from_array(*p));
            }
            acc
        }
        Geom::Imported { .. } | Geom::Mesh { .. } => None,
    }
}

/// 貫穿孔需要的牙型長度估計：打孔面沿鑽入方向到宿主外框遠側的
/// 距離（外框高估時牙型多切一點、差集自然只切到重疊部分）。
/// 估不出來回 `None`。
fn through_thread_depth(base: &Geom, position: Vec3, outward: DVec3) -> Option<f64> {
    let (lo, hi) = geom_bounds(base)?;
    let pos = DVec3::from_array(position);
    let into = -outward;
    let mut need = 0.0f64;
    for x in [lo.x, hi.x] {
        for y in [lo.y, hi.y] {
            for z in [lo.z, hi.z] {
                need = need.max((DVec3::new(x, y, z) - pos).dot(into));
            }
        }
    }
    (need.is_finite() && need > 0.0).then_some(need)
}

/// 把宿主的螺孔套到基礎幾何上：`Geom::Bool(Cut, [[base], [刀具…]])`。
/// 刀具參數與矩陣都進 `geom_key`，所以改規格、換規格、移動孔都會讓
/// 網格快取正確失效；沒有孔的 Instance 維持原本共用 proto 的 Imported 幾何。
/// 引用不存在或內容不正確的規格（壞檔）略過該孔，不讓實例消失。
fn apply_holes(base: Geom, holes: &[HoleFeature], specs: &[HoleSpec]) -> Geom {
    if holes.is_empty() {
        return base;
    }
    let mut cutters = Vec::new();
    for hole in holes {
        let Some(spec) = specs.iter().find(|s| s.id == hole.spec_id) else {
            continue;
        };
        if spec.validate().is_err()
            || hole.position.iter().any(|v| !v.is_finite())
            || hole.depth_override.is_some_and(|d| !d.is_valid())
        {
            continue;
        }
        let outward = DVec3::from_array(hole.direction);
        if outward.to_array().iter().any(|v| !v.is_finite()) || outward.length_squared() <= 1e-18 {
            continue;
        }
        let outward = outward.normalize();
        let margin = (spec.diameter * 0.1).clamp(0.1, 2.0);
        let m = hole_cutter_matrix(hole.position, outward, margin);
        // 貫穿孔用足夠長的刀具；盲孔深自打孔面起算（再加表面外 margin）。
        // 深度以這顆孔的覆寫優先，沒有覆寫用規格深度（舊檔的孔）
        let depth = hole.effective_depth(spec);
        let length = margin + depth.unwrap_or(10_000.0);
        let tap_cylinder = |h: f64| Operand {
            geom: Geom::Prim {
                kind: PrimKind::Cylinder,
                params: [("r".into(), spec.diameter / 2.0), ("h".into(), h)].into(),
            },
            m,
        };
        match spec.thread_profile() {
            // 真牙型刀具：Thread prim 的 profile=2/3 是內螺紋牙溝
            // 刀具（底孔圓柱＋螺旋三角／梯形牙溝，見 cadrum
            // d123.cpp），d=公稱徑、clearance=(公稱徑−底孔徑)/2
            // 即牙高，hand=-1 左旋（螺旋方向反轉）。導角不適用
            // 螺孔（入口倒角走沉孔／埋頭），leadIn 固定 0。
            // 實際切削圈數 = min(需要圈數, 上限)：上限是規格自訂
            // 值，或自動＝建議圈數（需要牙長÷螺距進位），需要
            // 長度未知（貫穿估不出宿主厚度，STEP 匯入等）才退回
            // FALLBACK_THREAD_TURNS。貫穿先估宿主厚度只切需要的
            // 牙長：薄宿主切滿固定上限是螺孔顯示慢的主因之一。
            // 超過上限的其餘孔壁由底孔圓柱刀具補切。
            Some(ThreadCut {
                nominal_diameter: nominal,
                pitch,
                profile,
                left_hand,
            }) => {
                let needed = match depth {
                    Some(d) => Some(d),
                    None => through_thread_depth(&base, hole.position, outward),
                };
                let cap = spec.effective_max_turns(needed, pitch) * pitch;
                let want = match needed {
                    Some(need) if depth.is_none() => need + pitch,
                    Some(need) => need,
                    None => cap,
                };
                let thread_len = margin + want.min(cap);
                cutters.push(Operand {
                    geom: Geom::Prim {
                        kind: PrimKind::Thread,
                        params: [
                            ("d".into(), nominal),
                            ("pitch".into(), pitch),
                            ("h".into(), thread_len),
                            ("clearance".into(), (nominal - spec.diameter) / 2.0),
                            ("profile".into(), profile.internal_param()),
                            ("hand".into(), if left_hand { -1.0 } else { 1.0 }),
                            ("leadIn".into(), 0.0),
                        ]
                        .into(),
                    },
                    m,
                });
                if want > cap || depth.is_none() {
                    // 貫穿一律補底孔圓柱確保打通（牙型估長可能略短）；
                    // 超深盲孔補切到孔底
                    cutters.push(tap_cylinder(length));
                }
            }
            // 退回底孔：螺距未知（舊檔遷移）或參數不合，見 thread_profile
            None => cutters.push(tap_cylinder(length)),
        }
        if let Some(cs) = spec.countersink {
            let cs_length = margin + cs.depth;
            let geom = if cs.conical {
                // 錐形埋頭：表面處半徑 = cs.diameter/2、深處收斂到孔半徑；
                // 刀具起點在表面外 margin，底半徑依斜率外推。
                let slope = (cs.diameter - spec.diameter) / (2.0 * cs.depth);
                Geom::Prim {
                    kind: PrimKind::Cone,
                    params: [
                        ("r1".into(), cs.diameter / 2.0 + slope * margin),
                        ("r2".into(), spec.diameter / 2.0),
                        ("h".into(), cs_length),
                    ]
                    .into(),
                }
            } else {
                Geom::Prim {
                    kind: PrimKind::Cylinder,
                    params: [("r".into(), cs.diameter / 2.0), ("h".into(), cs_length)].into(),
                }
            };
            cutters.push(Operand { geom, m });
        }
    }
    if cutters.is_empty() {
        return base;
    }
    Geom::Bool {
        op: BoolOp::Cut,
        groups: vec![
            vec![Operand {
                geom: base,
                m: DMat4::IDENTITY.to_cols_array(),
            }],
            cutters,
        ],
    }
}

/// 把共用孔已挖洞套到基礎幾何上：每洞一支草圖擠出刀具，
/// `Geom::Bool(Cut, [[base], [刀具…]])`。刀具 profile（定義圖元）與
/// 擺放矩陣都進 `geom_key`，所以編輯定義、改深度、移動洞都會讓網格
/// 快取正確失效，全部已挖洞一起重挖。刀具起點在打孔面外側 `margin`
/// 處避免共面布林不穩；盲孔深自 `position` 起算（刀具長度加 margin），
/// 貫穿用足夠長的刀具。引用不存在或內容不正確的定義（壞檔）略過該洞，
/// 不讓宿主消失；外型超出實體時差集自然只切到重疊部分。
fn apply_shared_holes(base: Geom, holes: &[SharedHoleFeature], defs: &[SharedHole]) -> Geom {
    if holes.is_empty() {
        return base;
    }
    let mut cutters = Vec::new();
    for hole in holes {
        let Some(def) = defs.iter().find(|d| d.id == hole.shared_id) else {
            continue;
        };
        if def.validate().is_err()
            || hole.position.iter().any(|v| !v.is_finite())
            || hole.depth.is_some_and(|d| !d.is_finite() || d <= 0.0)
        {
            continue;
        }
        let outward = DVec3::from_array(hole.direction);
        let x_in = DVec3::from_array(hole.x_dir);
        if !outward.is_finite() || outward.length_squared() <= 1e-18 || !x_in.is_finite() {
            continue;
        }
        let z = outward.normalize();
        let mut x = (x_in - z * x_in.dot(z)).normalize_or_zero();
        if x.length_squared() <= 1e-18 {
            let helper = if z.x.abs() <= z.y.abs() && z.x.abs() <= z.z.abs() {
                DVec3::X
            } else if z.y.abs() <= z.z.abs() {
                DVec3::Y
            } else {
                DVec3::Z
            };
            x = helper.cross(z).normalize();
        }
        let y = z.cross(x);
        // margin 依外型大小縮放（比照擠出 embed 的量級，避免蓋皮）：
        // 外框半寬／半高取大者（矩形 8×4 → 4 → margin 0.4）
        let size = entities_bbox_half_extent(&def.entities).unwrap_or(1.0);
        let margin = (size * 0.1).clamp(0.1, 2.0);
        let origin = DVec3::from_array(hole.position) + z * margin;
        let m = DMat4::from_cols(
            x.extend(0.0),
            y.extend(0.0),
            z.extend(0.0),
            origin.extend(1.0),
        )
        .to_cols_array();
        let length = margin + hole.depth.unwrap_or(10_000.0);
        cutters.push(Operand {
            geom: Geom::Extrude {
                profile: ProfileRef {
                    entities: def.entities.clone(),
                    point: def.point,
                },
                dist: -length,
                draft: def.draft,
            },
            m,
        });
    }
    if cutters.is_empty() {
        return base;
    }
    Geom::Bool {
        op: BoolOp::Cut,
        groups: vec![
            vec![Operand {
                geom: base,
                m: DMat4::IDENTITY.to_cols_array(),
            }],
            cutters,
        ],
    }
}

/// 一個可爆炸實例的計算輸入（`Doc::explode_items` 收集，僅供顯示計算）。
struct ExplodeItem {
    id: String,
    assembly_id: Option<String>,
    /// 世界位置（組裝實例矩陣／Instance Transform 的原點）。
    pos: DVec3,
    dir: Option<Vec3>,
    dist: Option<f64>,
}

impl ExplodeItem {
    /// 生效的爆炸方向（單位向量）與最大距離（mm）。
    ///
    /// 預設方向（規劃 5.2 選項二「質心連線方向」）：組裝中心 → 自己位置。
    /// 自己就在中心（或全部重合）時方向無定義，改用依序號散開的
    /// Fibonacci 球面方向，讓重合的實例也能分開；只有一個實例時不移動
    /// （預設距離 0，除非使用者自己設了覆寫）。
    /// 預設距離：全部實例到中心的最大距離（100% 時每顆往外移這麼多）；
    /// 全部重合時最大距離為 0，改用 50mm，否則滑桿拉了也不動。
    fn effective(
        &self,
        center: DVec3,
        default_dist: f64,
        idx: usize,
        count: usize,
    ) -> (DVec3, f64) {
        let dir = match self.dir {
            Some(d) => {
                let v = DVec3::from_array(d);
                if v.to_array().iter().all(|c| c.is_finite()) && v.length_squared() > 1e-18 {
                    v.normalize()
                } else {
                    default_explode_dir(self.pos, center, idx, count)
                }
            }
            None => default_explode_dir(self.pos, center, idx, count),
        };
        let dist = match self.dist {
            Some(d) if d.is_finite() && d >= 0.0 => d,
            _ if count <= 1 => 0.0,
            _ => default_dist,
        };
        (dir, dist)
    }
}

fn default_explode_dir(pos: DVec3, center: DVec3, idx: usize, count: usize) -> DVec3 {
    let v = pos - center;
    if v.length_squared() > 1e-12 {
        return v.normalize();
    }
    if count <= 1 {
        return DVec3::Z;
    }
    // Fibonacci 球面：第 idx 個方向，全部重合時均勻散開
    let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    let y = 1.0 - 2.0 * (idx as f64 + 0.5) / count as f64;
    let r = (1.0 - y * y).max(0.0).sqrt();
    let theta = golden * idx as f64;
    DVec3::new(theta.cos() * r, y, theta.sin() * r).normalize_or(DVec3::Z)
}

/// 爆炸中心（全部可爆炸實例位置的平均）與預設最大距離。
fn explode_center(items: &[ExplodeItem]) -> (DVec3, f64) {
    if items.is_empty() {
        return (DVec3::ZERO, 0.0);
    }
    let center = items.iter().fold(DVec3::ZERO, |acc, it| acc + it.pos) / items.len() as f64;
    let max_r = items
        .iter()
        .map(|it| (it.pos - center).length())
        .fold(0.0_f64, f64::max);
    let default_dist = if max_r > 1e-9 { max_r } else { 50.0 };
    (center, default_dist)
}

#[derive(Clone)]
pub struct History {
    undo_stack: Vec<String>,
    redo_stack: Vec<String>,
    limit: usize,
    /// 累計新增過幾步（到上限時 `undo_len` 不再增加，動畫錄製用這個判斷有沒有新步驟）。
    pushes: u64,
}

impl Default for History {
    fn default() -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            limit: 200,
            pushes: 0,
        }
    }
}

impl History {
    pub fn push(&mut self, doc: &DocData) {
        if let Ok(s) = serde_json::to_string(doc) {
            self.undo_stack.push(s);
            if self.undo_stack.len() > self.limit {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
            self.pushes += 1;
        }
    }

    pub fn undo(&mut self, current: &DocData) -> Option<DocData> {
        let prev = self.undo_stack.pop()?;
        if let Ok(cur) = serde_json::to_string(current) {
            self.redo_stack.push(cur);
        }
        serde_json::from_str(&prev).ok()
    }

    pub fn redo(&mut self, current: &DocData) -> Option<DocData> {
        let next = self.redo_stack.pop()?;
        if let Ok(cur) = serde_json::to_string(current) {
            self.undo_stack.push(cur);
        }
        serde_json::from_str(&next).ok()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// 可復原的步數（動畫錄製用來對應錄下的動作）。
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// 累計新增過的步數（只增不減，復原與重做不算）。
    pub fn pushes(&self) -> u64 {
        self.pushes
    }

    /// 丟掉第 `len` 步之後的歷程與重做（動畫錄製結束時收回錄製中的步驟）。
    pub fn truncate(&mut self, len: usize) {
        self.undo_stack.truncate(len);
        self.redo_stack.clear();
    }
}

pub fn vec2_zero() -> Vec2 {
    [0.0, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_unit_roundtrips_and_old_files_default_mm() {
        // mm 不寫入檔案（舊版程式讀新檔不受影響），舊檔無欄位預設 mm
        let mut doc = Doc::default();
        assert_eq!(doc.display_unit, LengthUnit::Mm);
        let json = doc.to_project_json().unwrap();
        assert!(!json.contains("display_unit"), "{json}");
        let mut back = Doc::default();
        back.display_unit = LengthUnit::In;
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.display_unit, LengthUnit::Mm, "載入舊檔要覆寫回 mm");

        // 非 mm 寫入並往返保留
        doc.display_unit = LengthUnit::In;
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"display_unit\":\"in\""), "{json}");
        assert!(
            json.contains("\"units\":\"mm\""),
            "檔案座標單位永遠是 mm：{json}"
        );
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.display_unit, LengthUnit::In);

        // units 不是 mm 的檔案明確拒絕
        let bad = json.replace("\"units\":\"mm\"", "\"units\":\"inch\"");
        assert!(Doc::parse_project_json(&bad).is_err());
    }

    #[test]
    fn sketch_world_bbox_follows_transform_and_scale() {
        let mut doc = Doc::default();
        let mut t = Transform::default();
        t.p = [100.0, 20.0, 5.0];
        t.s = [2.0, 3.0, 1.0];
        let id = doc.add_sketch(
            t,
            None,
            Some("矩形面"),
            vec![
                SketchEntity::Line {
                    id: "a".into(),
                    a: [0.0, 0.0],
                    b: [10.0, 0.0],
                },
                SketchEntity::Line {
                    id: "b".into(),
                    a: [10.0, 0.0],
                    b: [10.0, 4.0],
                },
            ],
        );
        let b = doc.sketch_world_bbox(&id).unwrap();
        assert_eq!(b.min, [100.0, 20.0, 5.0]);
        assert_eq!(b.max, [120.0, 32.0, 5.0]);
        assert!(doc.sketch_world_bbox("不存在").is_none());
    }

    fn all_ids(nodes: &[SceneNode], out: &mut Vec<String>) {
        for n in nodes {
            out.push(n.id().to_owned());
            if let SceneNode::Group(g) = n {
                all_ids(&g.children, out);
            }
        }
    }

    fn solid(id: &str) -> SceneNode {
        SceneNode::Solid(SolidNode {
            id: id.into(),
            name: "方塊 1".into(),
            auto: None,
            t: Transform::default(),
            geom: Geom::Prim {
                kind: geom::PrimKind::Box,
                params: [("w".into(), 10.0)].into(),
            },
            color: DEFAULT_COLOR.into(),
            mat: None,
            hidden: false,
            holes: Vec::new(),
            shared_holes: Vec::new(),
        })
    }

    fn auto_solid(doc: &mut Doc, key: &str, base: &str) -> String {
        doc.add_auto_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            key,
            base,
            None,
        )
    }

    #[test]
    fn auto_names_number_per_key_and_keep_fallback_text() {
        let mut doc = Doc::default();
        let a = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
        let b = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
        let na = doc.get(&a).unwrap();
        assert_eq!(na.name(), "方塊 1");
        assert_eq!(na.auto(), Some(&AutoName::new("tool.prim_box.label", 1)));
        assert_eq!(doc.get(&b).unwrap().name(), "方塊 2");
        assert_eq!(doc.get(&b).unwrap().auto().map(|x| x.index), Some(2));
    }

    #[test]
    fn rename_clears_auto_name() {
        let mut doc = Doc::default();
        let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
        assert!(doc.rename(&id, "底座"));
        let n = doc.get(&id).unwrap();
        assert_eq!(n.name(), "底座");
        assert!(n.auto().is_none());
    }

    #[test]
    fn copied_auto_name_keeps_key_and_takes_next_index() {
        let mut doc = Doc::default();
        let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
        let clip = vec![doc.get(&id).unwrap().clone()];
        let copy = doc.clone_fresh(&clip);
        assert_eq!(copy[0].name(), "方塊 2");
        assert_eq!(
            copy[0].auto(),
            Some(&AutoName::new("tool.prim_box.label", 2))
        );
    }

    #[test]
    fn loaded_auto_names_advance_counters() {
        let mut src = Doc::default();
        auto_solid(&mut src, "tool.prim_box.label", "方塊");
        auto_solid(&mut src, "tool.prim_box.label", "方塊");
        let mut doc = Doc::default();
        doc.load_data(src.to_data());
        let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
        assert_eq!(doc.get(&id).unwrap().name(), "方塊 3");
    }

    #[test]
    fn old_file_names_keep_numbering_after_auto_names() {
        // 舊版存的檔沒有 auto 欄位，只有中文名稱「方塊 1」
        let mut doc = Doc::default();
        doc.load_data(DocData {
            nodes: vec![solid("s_1")],
            annotations: Vec::new(),
            part_library: PartLibrary::default(),
            hole_specs: Vec::new(),
            explode_percent: 0.0,
            explode_ids: Vec::new(),
            explode_overrides: Default::default(),
            display_unit: LengthUnit::Mm,
            custom_materials: Vec::new(),
            textures: Vec::new(),
            anim_clips: Vec::new(),
            physics: Default::default(),
        });
        let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
        assert_eq!(doc.get(&id).unwrap().name(), "方塊 2");
    }

    #[test]
    fn default_names_keep_creation_language_text_and_rename_stays() {
        // 零件庫／共用孔／孔規格的預設名以建立當下語言寫入 name，
        // 不存語言中立 token；改名原樣保留、存檔往返不變。
        let mut doc = Doc::default();
        let id = auto_solid(&mut doc, "panel.node.cut_solid", "差集實體");
        let (part_id, created) = doc
            .add_part_from_solid(
                &id,
                "差集實體 1",
                "ISO-10303-21;".into(),
                "h".into(),
                "x.step".into(),
            )
            .unwrap();
        assert!(created);
        assert_eq!(doc.part(&part_id).unwrap().name, "差集實體 1");
        // 從零件庫加 Instance：名稱以零件名編號、無 auto（切語系不變）
        let inst_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        assert_eq!(doc.get(&inst_id).unwrap().name(), "差集實體 1 1");
        assert_eq!(doc.get(&inst_id).unwrap().auto(), None);
        // 改名保留
        assert!(doc.rename_part(&part_id, "底座"));
        assert_eq!(doc.part(&part_id).unwrap().name, "底座");

        let circle = vec![geom::SketchEntity::Circle {
            id: "e_1".into(),
            c: [0.0, 0.0],
            r: 2.0,
        }];
        let shared = doc
            .add_shared_hole("共用孔 1".into(), circle, Vec::new(), [0.0, 0.0], 0.0)
            .unwrap();
        assert_eq!(doc.shared_hole(&shared).unwrap().name, "共用孔 1");
        assert!(doc.rename_shared_hole(&shared, "圓孔"));
        assert_eq!(doc.shared_hole(&shared).unwrap().name, "圓孔");

        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!(doc.hole_spec(&spec).unwrap().name, "M6 螺孔");
        doc.update_hole_spec(
            &spec,
            "配底座的孔".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(doc.hole_spec(&spec).unwrap().name, "配底座的孔");

        // 存檔不出現零件庫／共用孔／孔規格的 auto token，往返名稱不變
        let json = doc.to_project_json().unwrap();
        assert!(!json.contains("instance_of"), "{json}");
        assert!(!json.contains("default_thread_name"), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.part(&part_id).unwrap().name, "底座");
        assert_eq!(back.shared_hole(&shared).unwrap().name, "圓孔");
        assert_eq!(back.hole_spec(&spec).unwrap().name, "配底座的孔");
        assert_eq!(back.get(&inst_id).unwrap().name(), "差集實體 1 1");
    }

    #[test]
    fn v0211_auto_token_file_loads_and_roundtrips_to_plain_names() {
        // 0.21.1 存的檔：零件／共用孔／孔規格帶 auto、Instance 帶
        // instance_of token（含 arg）。載入不壞檔，名稱取 name 裡
        // 建立當下的文字；存檔後 token 消失、回到原格式。
        let json = r##"{
            "format": "Drawing123D", "version": 7, "units": "mm",
            "doc": {
                "nodes": [{
                    "kind": "instance", "id": "i_1", "name": "差集實體 1 1",
                    "auto": {"key": "panel.node.instance_of", "index": 1, "arg": "panel.node.cut_solid|1|"},
                    "t": {"p": [0,0,0], "q": [0,0,0,1], "s": [1,1,1]},
                    "part_id": "part_1"
                }, {
                    "kind": "solid", "id": "s_1", "name": "方塊 1",
                    "auto": {"key": "tool.prim_box.label", "index": 1},
                    "t": {"p": [0,0,0], "q": [0,0,0,1], "s": [1,1,1]},
                    "geom": {"type": "prim", "kind": "box", "params": {}},
                    "color": "#888888"
                }],
                "part_library": {
                    "parts": [{
                        "part_id": "part_1", "name": "差集實體 1",
                        "auto": {"key": "panel.node.cut_solid", "index": 1},
                        "source_name": "x.step", "source_step_hash": "h",
                        "proto_id": 0, "data": "ISO-10303-21;"
                    }],
                    "shared_holes": [{
                        "id": "shared_1", "name": "共用孔 1",
                        "auto": {"key": "panel.shared.default_name", "index": 1},
                        "entities": [{"type": "circle", "id": "e_1", "c": [0,0], "r": 2}],
                        "point": [0,0]
                    }]
                },
                "hole_specs": [{
                    "id": "spec_1", "name": "M6 螺孔",
                    "auto": {"key": "panel.holes.default_thread_name", "index": 0, "arg": "M6"},
                    "diameter": 5.0, "thread": "M6 × 1.0", "pitch": 1.0
                }]
            }
        }"##;
        let mut doc = Doc::default();
        doc.load_data(Doc::parse_project_json(json).unwrap());
        assert_eq!(doc.part("part_1").unwrap().name, "差集實體 1");
        assert_eq!(doc.shared_hole("shared_1").unwrap().name, "共用孔 1");
        assert_eq!(doc.hole_spec("spec_1").unwrap().name, "M6 螺孔");
        // Instance 的 0.21.1 token 清除、保留建立當下名稱
        assert_eq!(doc.get("i_1").unwrap().name(), "差集實體 1 1");
        assert_eq!(doc.get("i_1").unwrap().auto(), None);
        // 既有節點 auto 保留（0.21.0 前機制）
        assert_eq!(
            doc.get("s_1").unwrap().auto(),
            Some(&AutoName::new("tool.prim_box.label", 1))
        );
        // 存檔往返：token 不再出現，名稱不變
        let out = doc.to_project_json().unwrap();
        assert!(!out.contains("instance_of"), "{out}");
        assert!(!out.contains("default_name"), "{out}");
        assert!(!out.contains("default_thread_name"), "{out}");
        assert!(!out.contains("\"arg\""), "{out}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&out).unwrap());
        assert_eq!(back.part("part_1").unwrap().name, "差集實體 1");
        assert_eq!(back.get("i_1").unwrap().name(), "差集實體 1 1");
    }

    #[test]
    fn auto_field_is_omitted_when_empty_and_optional_on_read() {
        // 沒有自動名稱的物體存檔時不出現 auto 欄位，舊版存的檔也能讀入
        let mut doc = Doc::default();
        let id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let mut v = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
        assert!(v.get("auto").is_none(), "{v}");
        v["auto"] = serde_json::json!({"key": "tool.prim_box.label", "index": 1});
        let back: SceneNode = serde_json::from_value(v).unwrap();
        assert_eq!(back.auto().map(|a| a.index), Some(1));
        let mut old = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("auto");
        let parsed: SceneNode = serde_json::from_value(old).unwrap();
        assert!(parsed.auto().is_none());
    }

    #[test]
    fn constraints_field_defaults_to_empty_for_old_files() {
        // v0.18 之前存的檔沒有 constraints 欄位，讀入後視為空陣列；空陣列不寫入檔案。
        // 寫入一條約束後重讀，內容一致；刪掉欄位的舊檔讀入不壞檔。
        use geom::sketch_constraints::SketchConstraint;
        let mut doc = Doc::default();
        let id = doc.add_sketch(
            Transform::default(),
            None,
            Some("草圖 1"),
            vec![geom::SketchEntity::Line {
                id: "e_1".into(),
                a: [0.0, 0.0],
                b: [10.0, 0.0],
            }],
        );
        let v = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
        assert!(v.get("constraints").is_none(), "{v}");
        let old: SceneNode = serde_json::from_value(v).unwrap();
        assert!(matches!(&old, SceneNode::Sketch(sk) if sk.constraints.is_empty()));
        let c = SketchConstraint::Horizontal {
            enabled: true,
            id: "c_1".into(),
            line: "e_1".into(),
        };
        assert!(doc.set_sketch_constraints(&id, vec![c.clone()]));
        let v = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
        assert_eq!(v["constraints"].as_array().unwrap().len(), 1);
        let back: SceneNode = serde_json::from_value(v).unwrap();
        assert!(matches!(&back, SceneNode::Sketch(sk) if sk.constraints == vec![c]));
        let mut old = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("constraints");
        let parsed: SceneNode = serde_json::from_value(old).unwrap();
        assert!(matches!(&parsed, SceneNode::Sketch(sk) if sk.constraints.is_empty()));
    }

    #[test]
    fn ungroup_leaves_non_group_untouched() {
        let mut doc = Doc::default();
        let id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        assert!(doc.ungroup(&id).is_empty());
        assert_eq!(doc.nodes.len(), 1);
        assert_eq!(doc.nodes[0].id(), id);
    }

    #[test]
    fn load_registers_annotation_ids_from_new_list() {
        use crate::annot::{Annotation, AnnotationKind};
        let mut doc = Doc::default();
        let dim = AnnotationKind::Dim {
            a: [0.0; 3],
            b: [1.0, 0.0, 0.0],
            offset: None,
            label: None,
        };
        let annotations = vec![
            Annotation {
                id: "a_900".into(),
                kind: dim.clone(),
            },
            Annotation {
                id: "a_900".into(),
                kind: dim.clone(),
            },
        ];
        // 同編號的第二筆要換號；換號後兩筆不同，之後新增的標註也不能撞到它們
        assert_eq!(
            doc.load_data(DocData {
                nodes: Vec::new(),
                annotations,
                part_library: PartLibrary::default(),
                hole_specs: Vec::new(),
                explode_percent: 0.0,
                explode_ids: Vec::new(),
                explode_overrides: Default::default(),
                display_unit: LengthUnit::Mm,
                custom_materials: Vec::new(),
                textures: Vec::new(),
                anim_clips: Vec::new(),
                physics: Default::default(),
            }),
            1
        );
        let ids: Vec<String> = doc.annotations.iter().map(|a| a.id.clone()).collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        let added = doc.add_annotation(dim);
        assert!(!ids.contains(&added), "{added}");
    }

    #[test]
    fn new_ids_never_collide_with_loaded_ids() {
        // 模擬開啟另一次執行時存的檔：id 流水號比目前的大
        let base = ID_SEQ.load(Ordering::Relaxed) + 1000;
        let mut doc = Doc::default();
        let loaded: Vec<SceneNode> = (base..base + 20)
            .map(|n| solid(&format!("s_{n}")))
            .collect();
        let mut nodes = vec![SceneNode::Group(GroupNode {
            id: format!("g_{}", base + 500),
            name: "群組 1".into(),
            auto: None,
            t: Transform::default(),
            children: loaded,
            hidden: false,
        })];
        // V16 格式與異常大的號碼都不可讓流水號出錯
        nodes.push(solid("slx2k9a1b7q"));
        nodes.push(solid(&format!("s_{}", u64::MAX)));
        assert_eq!(
            doc.load_data(DocData {
                nodes,
                annotations: Vec::new(),
                part_library: PartLibrary::default(),
                hole_specs: Vec::new(),
                explode_percent: 0.0,
                explode_ids: Vec::new(),
                explode_overrides: Default::default(),
                display_unit: LengthUnit::Mm,
                custom_materials: Vec::new(),
                textures: Vec::new(),
                anim_clips: Vec::new(),
                physics: Default::default(),
            }),
            0
        );
        let added = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let n: u64 = added.rsplit_once('_').unwrap().1.parse().unwrap();
        assert!(n > base + 500 && n < u64::MAX / 2, "{added}");
    }

    #[test]
    fn load_repairs_duplicate_ids() {
        let mut doc = Doc::default();
        let group = SceneNode::Group(GroupNode {
            id: "g_7".into(),
            name: "群組 1".into(),
            auto: None,
            t: Transform::default(),
            children: vec![solid("s_5"), solid("s_6")],
            hidden: false,
        });
        let sketch = SceneNode::Sketch(SketchNode {
            id: "k_8".into(),
            name: "草圖 1".into(),
            auto: None,
            t: Transform::default(),
            host_id: Some("s_5".into()),
            entities: Vec::new(),
            constraints: Vec::new(),
            face_contours: None,
            hidden: false,
        });
        let nodes = vec![group, solid("s_5"), solid("s_6"), solid("s_5"), sketch];
        assert_eq!(
            doc.load_data(DocData {
                nodes,
                annotations: Vec::new(),
                part_library: PartLibrary::default(),
                hole_specs: Vec::new(),
                explode_percent: 0.0,
                explode_ids: Vec::new(),
                explode_overrides: Default::default(),
                display_unit: LengthUnit::Mm,
                custom_materials: Vec::new(),
                textures: Vec::new(),
                anim_clips: Vec::new(),
                physics: Default::default(),
            }),
            3
        );
        let mut ids = Vec::new();
        all_ids(&doc.nodes, &mut ids);
        // 第一個出現者保留原 id（草圖宿主仍指向它）
        assert_eq!(&ids[..3], ["g_7", "s_5", "s_6"]);
        assert_eq!(
            ids.iter().collect::<std::collections::HashSet<_>>().len(),
            ids.len(),
            "{ids:?}"
        );
        assert!(
            matches!(doc.find("k_8"), Some(SceneNode::Sketch(k)) if k.host_id.as_deref() == Some("s_5"))
        );
    }

    #[test]
    fn save_keeps_only_custom_materials_in_use() {
        let mut doc = Doc::default();
        let b = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: geom::PrimKind::Box.default_params(),
        };
        let id = doc.add_solid(b, Transform::default(), "方塊", None);
        let tex = |id: &str| geom::StoredTexture {
            id: id.into(),
            mime: "image/png".into(),
            data: "aGVsbG8=".into(),
            name: None,
        };
        doc.textures.push(tex("tex_used"));
        doc.textures.push(tex("tex_unused"));
        let mat = |id: &str, t: &str| geom::CustomMaterial {
            id: id.into(),
            name: id.into(),
            textures: geom::MaterialTextures {
                base_color: Some(geom::TextureRef {
                    texture: t.into(),
                    tex_coord: 0,
                    transform: None,
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        doc.custom_materials.push(mat("cm_used", "tex_used"));
        doc.custom_materials.push(mat("cm_unused", "tex_unused"));
        // 都沒用到：檔案不帶自訂材質，版本維持舊版號
        let json = doc.to_project_json().unwrap();
        assert!(
            !json.contains("custom_materials") && json.contains("\"version\":2"),
            "{json}"
        );
        doc.set_material(
            std::slice::from_ref(&id),
            MaterialSpec {
                preset: "default".into(),
                overlay: false,
                custom: Some("cm_used".into()),
            },
            None,
        );
        let parsed = Doc::parse_project_json(&doc.to_project_json().unwrap()).unwrap();
        let ids: Vec<_> = parsed
            .custom_materials
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ids, ["cm_used"]);
        let tids: Vec<_> = parsed.textures.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(tids, ["tex_used"]);
        // 記憶體裡的文件不動
        assert_eq!(doc.custom_materials.len(), 2);
    }

    #[test]
    fn custom_material_roundtrip_uses_version_9_and_old_file_defaults() {
        let mut doc = Doc::default();
        let b = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: geom::PrimKind::Box.default_params(),
        };
        let id = doc.add_solid(b, Transform::default(), "方塊", None);
        // 無自訂材質時維持舊版號、欄位不寫入（舊版照開）
        let plain = doc.to_project_json().unwrap();
        assert!(plain.contains("\"version\":2"), "{plain}");
        assert!(!plain.contains("custom_materials"), "{plain}");
        let parsed_plain = Doc::parse_project_json(&plain).unwrap();
        assert!(parsed_plain.custom_materials.is_empty() && parsed_plain.textures.is_empty());

        doc.textures.push(geom::StoredTexture {
            id: "tex_1".into(),
            mime: "image/png".into(),
            data: "aGVsbG8=".into(),
            name: Some("wood".into()),
        });
        doc.custom_materials.push(geom::CustomMaterial {
            id: "cm_1".into(),
            name: "Imported Oak".into(),
            base_color: [0.5, 0.25, 0.1, 0.8],
            metallic: 0.1,
            roughness: 0.6,
            emissive: [0.01, 0.0, 0.0],
            double_sided: true,
            alpha_mode: geom::AlphaMode::Blend,
            clearcoat: 0.4,
            clearcoat_roughness: 0.2,
            textures: geom::MaterialTextures {
                base_color: Some(geom::TextureRef {
                    texture: "tex_1".into(),
                    tex_coord: 0,
                    transform: None,
                }),
                ..Default::default()
            },
            ..Default::default()
        });
        doc.set_material(
            std::slice::from_ref(&id),
            MaterialSpec {
                preset: "default".into(),
                overlay: false,
                custom: Some("cm_1".into()),
            },
            None,
        );
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":9"), "含自訂材質須升 9：{json}");
        let parsed = Doc::parse_project_json(&json).unwrap();
        assert_eq!(parsed.custom_materials.len(), 1);
        assert_eq!(parsed.custom_materials[0].name, "Imported Oak");
        assert_eq!(parsed.custom_materials[0].base_color, [0.5, 0.25, 0.1, 0.8]);
        assert_eq!(parsed.textures[0].data, "aGVsbG8=");
        // 版本 12（未來）明確拒絕
        let future = json.replace("\"version\":9", "\"version\":12");
        assert!(Doc::parse_project_json(&future).is_err());

        // 刪除保護：仍被引用擋下；解除引用後可刪且孤兒貼圖一併清掉
        assert_eq!(doc.delete_custom_material("cm_1"), Err(1));
        doc.set_material(
            std::slice::from_ref(&id),
            MaterialSpec {
                preset: "default".into(),
                overlay: false,
                custom: None,
            },
            None,
        );
        assert_eq!(doc.delete_custom_material("cm_1"), Ok(()));
        assert!(doc.custom_materials.is_empty() && doc.textures.is_empty());
        assert!(!doc.has_custom_material_data());
    }

    #[test]
    fn mesh_uv_roundtrip_uses_version_9() {
        let mut doc = Doc::default();
        let mesh = Geom::Mesh {
            data: "AAAA".into(),
            hash: "h".into(),
            name: Some("m".into()),
            uv: Some("AAAAAA==".into()),
        };
        doc.add_solid(mesh, Transform::default(), "網格", None);
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":9"), "含 UV 須升 9：{json}");
        let parsed = Doc::parse_project_json(&json).unwrap();
        match &parsed.nodes[0] {
            SceneNode::Solid(s) => match &s.geom {
                Geom::Mesh { uv, .. } => assert_eq!(uv.as_deref(), Some("AAAAAA==")),
                other => panic!("expected mesh, got {other:?}"),
            },
            other => panic!("expected solid, got {other:?}"),
        }
    }

    #[test]
    fn d123_roundtrip_and_undo_redo() {
        let mut doc = Doc::default();
        let mut hist = History::default();
        let b = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: [("w".into(), 10.0), ("d".into(), 20.0), ("h".into(), 30.0)].into(),
        };
        hist.push(&doc.to_data());
        let id = doc.add_solid(b, Transform::default(), "方塊", None);
        assert_eq!(doc.nodes.len(), 1);
        doc.translate(std::slice::from_ref(&id), [5.0, 0.0, 0.0]);
        let json = doc.to_project_json().unwrap();
        let parsed = Doc::parse_project_json(&json).unwrap();
        assert_eq!(parsed.nodes.len(), 1);

        let prev = hist.undo(&doc.to_data()).unwrap();
        doc.load_data(prev);
        assert_eq!(doc.nodes.len(), 0);
        let next = hist.redo(&doc.to_data()).unwrap();
        doc.load_data(next);
        assert_eq!(doc.nodes.len(), 1);
    }

    #[test]
    fn snap_face_makes_normals_opposite_and_points_coincide() {
        let t = Transform {
            p: [5.0, 6.0, 7.0],
            ..Default::default()
        };
        let local = t_to_mat(&t).inverse();
        // 一般角度，以及兩法向相同（需翻轉 180°）
        for to_normal in [
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            [0.6, 0.0, 0.8],
        ] {
            let (ps, ns, pt) = (
                DVec3::new(5.0, 6.0, 17.0),
                DVec3::Z,
                DVec3::new(40.0, 2.0, 3.0),
            );
            let out = snap_face_to_face(&t, ps.to_array(), ns.to_array(), pt.to_array(), to_normal);
            let m = t_to_mat(&out);
            let moved = m.transform_point3(local.transform_point3(ps));
            let n = m.transform_vector3(local.transform_vector3(ns));
            assert!((moved - pt).length() < 1e-9, "{moved:?}");
            assert!((n + DVec3::from_array(to_normal)).length() < 1e-9, "{n:?}");
        }
    }

    #[test]
    fn rotate_scale_material_and_prim_params() {
        let mut doc = Doc::default();
        let b = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: geom::PrimKind::Box.default_params(),
        };
        let id = doc.add_solid(
            b,
            Transform {
                p: [10.0, 0.0, 0.0],
                ..Default::default()
            },
            "方塊",
            None,
        );
        doc.rotate(
            std::slice::from_ref(&id),
            [0.0, 0.0, 1.0],
            std::f64::consts::FRAC_PI_2,
            [0.0, 0.0, 0.0],
        );
        let t = doc.get(&id).unwrap().transform();
        assert!(t.p[0].abs() < 1e-6 && (t.p[1] - 10.0).abs() < 1e-6);

        doc.scale(
            std::slice::from_ref(&id),
            [2.0, 1.0, 0.5],
            Some([0.0, 0.0, 0.0]),
        );
        let t2 = doc.get(&id).unwrap().transform();
        assert_eq!(t2.s, [2.0, 1.0, 0.5]);

        doc.set_material(
            std::slice::from_ref(&id),
            MaterialSpec {
                preset: "brushed-aluminum".into(),
                overlay: false,
                custom: None,
            },
            Some("#ff5500"),
        );
        if let SceneNode::Solid(s) = doc.get(&id).unwrap() {
            assert_eq!(s.mat.as_ref().unwrap().preset, "brushed-aluminum");
            assert_eq!(s.color, "#ff5500");
        } else {
            panic!("expected solid");
        }

        doc.set_prim_params(&id, [("w".into(), 35.0)].into())
            .unwrap();
        assert!(
            doc.set_prim_params(&id, [("w".into(), -5.0)].into())
                .is_err()
        );

        let deg = quat_to_euler_deg(euler_deg_to_quat([15.0, -30.0, 45.0]));
        assert!((deg[0] - 15.0).abs() < 1e-2);
        assert!((deg[1] + 30.0).abs() < 1e-2);
        assert!((deg[2] - 45.0).abs() < 1e-2);
    }

    fn assembly_instance(id: &str, proto_id: u32, tx: f64) -> AssemblyInstance {
        let mut matrix = [0.0; 16];
        matrix[0] = 1.0;
        matrix[5] = 1.0;
        matrix[10] = 1.0;
        matrix[12] = tx;
        matrix[15] = 1.0;
        AssemblyInstance {
            id: id.into(),
            proto_id,
            matrix,
            name: None,
            parent: None,
            color: None,
            hidden: false,
            part_id: None,
            holes: Vec::new(),
            shared_holes: Vec::new(),
            explode_dir: None,
            explode_dist: None,
        }
    }

    fn doc_with_assembly() -> (Doc, String) {
        let mut doc = Doc::default();
        let mut second = assembly_instance("", 1, 20.0);
        second.color = Some("#ff0000".into());
        let id = doc.add_assembly(
            "motor.step",
            "motor.step".into(),
            "hash1".into(),
            Some("/tmp/motor.step".into()),
            "ISO-10303-21;".into(),
            vec![
                AssemblyProto {
                    proto_id: 0,
                    name: None,
                    color: Some("#00ff00".into()),
                },
                AssemblyProto {
                    proto_id: 1,
                    name: None,
                    color: None,
                },
            ],
            vec![
                assembly_instance("", 0, 0.0),
                second,
                assembly_instance("", 0, 40.0),
            ],
        );
        (doc, id)
    }

    #[test]
    fn assembly_roundtrip_uses_version_5_and_keeps_fields() {
        let (doc, id) = doc_with_assembly();
        let asm = doc.assembly(&id).unwrap();
        assert_eq!(asm.name, "motor.step 1");
        assert_eq!(asm.instances.len(), 3);
        // 空白的實例 id 由 add_assembly 補上且不重複
        assert!(asm.instances.iter().all(|i| i.id.starts_with("i_")));
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":5"), "{json}");
        assert!(json.contains("\"kind\":\"assembly\""), "{json}");
        let data = Doc::parse_project_json(&json).unwrap();
        let mut back = Doc::default();
        back.load_data(data);
        let asm = back.assembly(&id).unwrap();
        assert_eq!(asm.source_name, "motor.step");
        assert_eq!(asm.source_hash, "hash1");
        assert_eq!(asm.source_path.as_deref(), Some("/tmp/motor.step"));
        assert_eq!(asm.data, "ISO-10303-21;");
        assert_eq!(asm.protos.len(), 2);
        assert_eq!(asm.protos[0].color.as_deref(), Some("#00ff00"));
        assert_eq!(asm.instances[1].color.as_deref(), Some("#ff0000"));
        assert_eq!(asm.instances[2].matrix[12], 40.0);

        // 沒有組裝時仍寫版本 2，舊檔（無組裝節點）照常可讀
        let mut plain = Doc::default();
        plain.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let json = plain.to_project_json().unwrap();
        assert!(json.contains("\"version\":2"), "{json}");
        assert_eq!(Doc::parse_project_json(&json).unwrap().nodes.len(), 1);
        // 比 11 更新的版本拒絕開啟
        let newer = json.replace("\"version\":2", "\"version\":12");
        assert!(Doc::parse_project_json(&newer).is_err());
    }

    #[test]
    fn assembly_flatten_expands_instances_and_skips_hidden() {
        let (mut doc, id) = doc_with_assembly();
        let flat = doc.flatten(false);
        assert_eq!(flat.len(), 3);
        assert!(
            flat.iter()
                .all(|f| f.top_id == id && f.instance_id == Some(f.id))
        );
        assert!(
            matches!(&*flat[0].geom, Geom::Imported { part: Some(0), hash, .. } if hash == "hash1")
        );
        // 顏色：實例色優先，其次原型色
        assert_eq!(&*flat[0].color, "#00ff00");
        assert_eq!(&*flat[1].color, "#ff0000");
        assert!((flat[1].world.transform_point3(DVec3::ZERO).x - 20.0).abs() < 1e-9);

        let inst_id = doc.assembly(&id).unwrap().instances[1].id.clone();
        assert!(doc.set_instance_hidden(&id, &inst_id, true));
        assert!(!doc.set_instance_hidden(&id, "i_nope", true));
        assert!(!doc.set_instance_hidden("asm_nope", &inst_id, true));
        assert_eq!(doc.flatten(false).len(), 2);
        let all = doc.flatten(true);
        assert_eq!(all.len(), 3);
        assert!(all.iter().find(|f| f.id == inst_id).unwrap().hidden);

        // 組裝本身隱藏時整棵跳過；ungroup 不會把組裝拆掉
        doc.set_hidden(std::slice::from_ref(&id), true);
        assert!(doc.flatten(false).is_empty());
        assert!(doc.ungroup(&id).is_empty());
        assert_eq!(doc.nodes.len(), 1);
    }

    #[test]
    fn reimport_assembly_keeps_hidden_color_name_and_id_by_index_and_proto() {
        let (mut doc, id) = doc_with_assembly();
        let first_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        assert!(doc.set_instance_hidden(&id, &first_id, true));
        doc.set_color(std::slice::from_ref(&id), "#123456");
        // 第二顆改名（直接寫欄位，模擬之後 UI 的實例改名）
        if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
            a.instances[1].name = Some("轉子".into());
        }
        let ok = doc.reimport_assembly(
            &id,
            "motor-v2.step".into(),
            "hash2".into(),
            None,
            "ISO-10303-21;v2".into(),
            vec![AssemblyProto {
                proto_id: 0,
                name: None,
                color: None,
            }],
            // index 0/1 同 proto；index 2 換了 proto，不保留舊狀態
            vec![
                assembly_instance("", 0, 1.0),
                assembly_instance("", 1, 2.0),
                assembly_instance("", 1, 3.0),
            ],
        );
        assert!(ok);
        let asm = doc.assembly(&id).unwrap();
        assert_eq!(asm.source_hash, "hash2");
        assert_eq!(asm.name, "motor.step 1");
        assert_eq!(asm.instances[0].id, first_id);
        assert!(asm.instances[0].hidden);
        assert_eq!(asm.instances[0].color.as_deref(), Some("#123456"));
        assert_eq!(asm.instances[1].name.as_deref(), Some("轉子"));
        assert_eq!(asm.instances[1].color.as_deref(), Some("#123456"));
        assert!(!asm.instances[2].hidden);
        assert_eq!(asm.instances[2].color, None);
        assert!(!doc.reimport_assembly(
            "asm_nope",
            "x".into(),
            "h".into(),
            None,
            "d".into(),
            Vec::new(),
            Vec::new()
        ));
    }

    #[test]
    fn assembly_clone_fresh_reids_instances_and_remaps_parent() {
        let mut doc = Doc::default();
        let mut child = assembly_instance("i_child", 0, 10.0);
        child.parent = Some("i_root".into());
        let mut orphan = assembly_instance("i_orphan", 0, 20.0);
        orphan.parent = Some("i_missing".into());
        let id = doc.add_assembly(
            "asm.step",
            "asm.step".into(),
            "h".into(),
            None,
            "data".into(),
            vec![AssemblyProto {
                proto_id: 0,
                name: None,
                color: None,
            }],
            vec![assembly_instance("i_root", 0, 0.0), child, orphan],
        );
        // parent 指向不存在實例的在 add_assembly 時已清掉
        assert_eq!(doc.assembly(&id).unwrap().instances[2].parent, None);
        let clip = doc.copy_nodes(std::slice::from_ref(&id));
        let pasted = doc.paste(&clip, [0.0, 0.0, 0.0]);
        let copy = doc.assembly(&pasted[0]).unwrap();
        let old_ids: Vec<&str> = doc
            .assembly(&id)
            .unwrap()
            .instances
            .iter()
            .map(|i| i.id.as_str())
            .collect();
        assert!(
            copy.instances
                .iter()
                .all(|i| !old_ids.contains(&i.id.as_str()))
        );
        assert_eq!(
            copy.instances[1].parent.as_deref(),
            Some(copy.instances[0].id.as_str())
        );
        assert_eq!(copy.instances[2].parent, None);
    }

    #[test]
    fn load_repairs_duplicate_instance_ids() {
        let (doc, _id) = doc_with_assembly();
        let mut data = doc.to_data();
        if let SceneNode::Assembly(a) = &mut data.nodes[0] {
            a.instances[1].id = a.instances[0].id.clone();
            a.instances[2].id = a.id.clone();
        }
        let mut back = Doc::default();
        assert_eq!(back.load_data(data), 2);
        let asm = match &back.nodes[0] {
            SceneNode::Assembly(a) => a,
            _ => panic!("expected assembly"),
        };
        let mut ids: Vec<&str> = vec![asm.id.as_str()];
        ids.extend(asm.instances.iter().map(|i| i.id.as_str()));
        assert_eq!(
            ids.iter().collect::<HashSet<_>>().len(),
            ids.len(),
            "{ids:?}"
        );
    }

    #[test]
    fn nurbs_project_roundtrip_uses_version_4() {
        let surface = geom::nurbs::NurbsSurfaceData {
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
        };
        let mut doc = Doc::default();
        doc.add_solid(
            Geom::nurbs(surface, false),
            Transform::default(),
            "自由曲面",
            None,
        );
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":4"));
        let data = Doc::parse_project_json(&json).unwrap();
        assert_eq!(data.nodes.len(), 1);

        let mut plain = Doc::default();
        plain.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        assert!(plain.to_project_json().unwrap().contains("\"version\":2"));
    }

    fn flat_imported(f: &FlatSolid) -> (String, Option<u32>) {
        match &*f.geom {
            Geom::Imported { hash, part, .. } => (hash.clone(), *part),
            other => panic!("expected imported geom, got {other:?}"),
        }
    }

    #[test]
    fn part_library_links_instances_and_edits_apply_to_all() {
        let (mut doc, id) = doc_with_assembly();
        // 名稱空白、組裝／原型不存在都失敗且不留殘留
        assert!(doc.add_part_from_assembly(&id, 0, "  ").is_err());
        assert!(doc.add_part_from_assembly("asm_nope", 0, "螺絲").is_err());
        assert!(doc.add_part_from_assembly(&id, 9, "螺絲").is_err());
        assert!(doc.part_library.is_empty());

        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        assert!(part_id.starts_with("part_"));
        // 重複納入被擋
        assert_eq!(
            doc.add_part_from_assembly(&id, 0, "螺絲").unwrap_err(),
            "已在零件庫中"
        );
        assert_eq!(doc.part_library.parts.len(), 1);
        assert_eq!(
            doc.part_for_proto("hash1", 0).map(|p| p.part_id.as_str()),
            Some(part_id.as_str())
        );
        // proto 0 的兩顆實例被連結，proto 1 的沒有
        let asm = doc.assembly(&id).unwrap();
        assert_eq!(asm.instances[0].part_id.as_deref(), Some(part_id.as_str()));
        assert_eq!(asm.instances[1].part_id, None);
        assert_eq!(asm.instances[2].part_id.as_deref(), Some(part_id.as_str()));
        assert_eq!(doc.part_ref_count(&part_id), 2);
        // 條目預設色取原型色
        assert_eq!(
            doc.part(&part_id).unwrap().color.as_deref(),
            Some("#00ff00")
        );

        // 改零件預設色：未覆寫的連結實例跟著變；先給第一顆覆寫色，它就不跟著變
        if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
            a.instances[0].color = Some("#111111".into());
        }
        assert!(doc.set_part_color(&part_id, Some("#0000ff".into())));
        let flat = doc.flatten(false);
        assert_eq!(&*flat[0].color, "#111111");
        assert_eq!(&*flat[1].color, "#ff0000");
        assert_eq!(&*flat[2].color, "#0000ff");

        // 重新匯入零件換幾何：全部連結實例的 hash 一起變，未連結的維持組裝 hash；
        // color 給 None 時保留舊預設色
        assert!(doc.reimport_part(
            &part_id,
            "ISO-10303-21;screw-v2".into(),
            "hash-screw-v2".into(),
            "screw-v2.step".into(),
            None,
            0,
            None,
        ));
        assert_eq!(
            doc.part(&part_id).unwrap().color.as_deref(),
            Some("#0000ff")
        );
        let flat = doc.flatten(false);
        assert_eq!(flat_imported(&flat[0]), ("hash-screw-v2".into(), Some(0)));
        assert_eq!(flat_imported(&flat[1]), ("hash1".into(), Some(1)));
        assert_eq!(flat_imported(&flat[2]), ("hash-screw-v2".into(), Some(0)));
        assert_eq!(&*flat[2].color, "#0000ff");
        assert!(!doc.reimport_part(
            "part_nope",
            "d".into(),
            "h".into(),
            "n".into(),
            None,
            0,
            None
        ));
    }

    #[test]
    fn add_instance_shares_part_and_delete_part_is_blocked_while_referenced() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        assert!(
            doc.add_instance("part_nope", Transform::default())
                .is_none()
        );

        let t = Transform {
            p: [100.0, 0.0, 0.0],
            ..Default::default()
        };
        let node_id = doc.add_instance(&part_id, t).unwrap();
        assert_eq!(doc.get(&node_id).unwrap().name(), "螺絲 1");
        assert_eq!(doc.part_ref_count(&part_id), 3);
        // flatten 多一個共用同一 hash+part 的實例，本身是頂層節點
        let flat = doc.flatten(false);
        assert_eq!(flat.len(), 4);
        let added = flat.iter().find(|f| f.id == node_id).unwrap();
        assert_eq!(flat_imported(added), ("hash1".into(), Some(0)));
        assert_eq!(added.top_id, node_id);
        assert_eq!(added.instance_id, None);
        assert!((added.world.transform_point3(DVec3::ZERO).x - 100.0).abs() < 1e-9);

        // 被引用時刪不掉，回報引用數；不存在回 Err(0)
        assert_eq!(doc.delete_part(&part_id), Err(3));
        assert_eq!(doc.delete_part("part_nope"), Err(0));
        // 刪掉 Instance 節點與組裝後引用歸零，可以刪
        doc.remove(&[node_id, id]);
        assert_eq!(doc.part_ref_count(&part_id), 0);
        // 來源組裝已刪，零件庫條目自帶 blob 仍可加入 Instance
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        assert_eq!(doc.flatten(false).len(), 1);
        doc.remove(std::slice::from_ref(&node_id));
        assert_eq!(doc.delete_part(&part_id), Ok(()));
        assert!(doc.part_library.is_empty());
    }

    #[test]
    fn apply_part_edit_holes_syncs_assembly_instances_empty_template() {
        // 組裝來源零件（模板為空，舊檔亦然）：連結的組裝實例各有
        // instance-local 孔，編輯場景新打的孔要補到全部連結實例、
        // 未連結實例不動、local 孔保留並跟著幾何換座標
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        let local = HoleFeature {
            id: "hole_local".into(),
            position: [1.0, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: "spec_1".into(),
            depth_override: None,
        };
        if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
            a.instances[0].holes.push(local.clone());
            a.instances[1].holes.push(local);
        }
        let new_hole = HoleFeature {
            id: "hole_new".into(),
            position: [-1.0, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: "spec_1".into(),
            depth_override: Some(HoleDepth::Blind(6.0)),
        };
        let world = DMat4::from_translation(DVec3::new(0.0, 0.0, 5.0));
        assert!(doc.apply_part_edit_holes(
            &part_id,
            &[],
            &[],
            std::slice::from_ref(&new_hole),
            &[],
            world,
        ));
        assert!(!doc.apply_part_edit_holes("part_nope", &[], &[], &[], &[], world));
        let asm = doc.assembly(&id).unwrap();
        // 連結實例 0：local 保留（z 10→15）＋新孔補入（z 15、盲孔深不變）
        assert_eq!(asm.instances[0].holes.len(), 2);
        assert!(asm.instances[0].holes.iter().all(|h| h.position[2] == 15.0));
        // 未連結實例 1：不動
        assert_eq!(asm.instances[1].holes.len(), 1);
        assert_eq!(asm.instances[1].holes[0].position[2], 10.0);
        // 連結實例 2：補新孔
        assert_eq!(asm.instances[2].holes.len(), 1);
        assert_eq!(asm.instances[2].holes[0].position, [-1.0, 0.0, 15.0]);
        // 模板換成新孔（原型座標），之後新增零件繼承
        let entry = doc.part(&part_id).unwrap();
        assert_eq!(entry.holes.len(), 1);
        assert_eq!(entry.holes[0].position, [-1.0, 0.0, 15.0]);
        assert_eq!(entry.holes[0].depth_override, Some(HoleDepth::Blind(6.0)));
    }

    #[test]
    fn instance_clone_fresh_reids_node_and_holes_but_keeps_part() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        if let Some(SceneNode::Instance(i)) = doc.find_mut(&node_id) {
            i.holes.push(HoleFeature {
                id: "hole_1".into(),
                position: [1.0, 2.0, 3.0],
                direction: [0.0, 0.0, -1.0],
                spec_id: "spec_1".into(),
                depth_override: None,
            });
        }
        let clip = doc.copy_nodes(std::slice::from_ref(&node_id));
        let pasted = doc.paste(&clip, [10.0, 0.0, 0.0]);
        assert_ne!(pasted[0], node_id);
        match doc.get(&pasted[0]) {
            Some(SceneNode::Instance(i)) => {
                assert_eq!(i.part_id, part_id);
                assert_eq!(i.holes.len(), 1);
                assert_ne!(i.holes[0].id, "hole_1");
                assert_eq!(i.t.p[0], 10.0);
            }
            other => panic!("expected instance node, got {other:?}"),
        }
        assert_eq!(doc.part_ref_count(&part_id), 4);
    }

    #[test]
    fn solid_to_part_library_converts_node_and_shares_geometry() {
        let mut doc = Doc::default();
        let t = Transform {
            p: [10.0, 20.0, 0.0],
            s: [2.0, 1.0, 1.0],
            ..Default::default()
        };
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            t.clone(),
            "底座",
            Some("#123456"),
        );
        // 失敗不留殘留：名稱空白、節點不存在、blob 空白
        assert!(
            doc.add_part_from_solid(&solid_id, "  ", "STEP".into(), "h".into(), "x.step".into())
                .is_err()
        );
        assert!(
            doc.add_part_from_solid("s_nope", "底座", "STEP".into(), "h".into(), "x.step".into())
                .is_err()
        );
        assert!(
            doc.add_part_from_solid(&solid_id, "底座", " ".into(), "h".into(), "x.step".into())
                .is_err()
        );
        assert!(doc.part_library.is_empty());
        assert!(matches!(doc.get(&solid_id), Some(SceneNode::Solid(_))));

        let (part_id, created) = doc
            .add_part_from_solid(
                &solid_id,
                "底座零件",
                "ISO-10303-21;base".into(),
                "hash-base".into(),
                "底座零件.step".into(),
            )
            .unwrap();
        assert!(created);
        // 原節點就地轉 Instance：id／名稱／擺放保留，顏色進零件預設色
        match doc.get(&solid_id) {
            Some(SceneNode::Instance(i)) => {
                assert_eq!(i.part_id, part_id);
                assert_eq!(i.name, "底座 1");
                assert_eq!(i.t, t);
                assert_eq!(i.color, None);
                assert!(!i.hidden);
            }
            other => panic!("expected instance node, got {other:?}"),
        }
        let entry = doc.part(&part_id).unwrap();
        assert_eq!(entry.name, "底座零件");
        assert_eq!(entry.proto_id, 0);
        assert_eq!(entry.color.as_deref(), Some("#123456"));
        assert_eq!(doc.part_ref_count(&part_id), 1);
        let flat = doc.flatten(false);
        assert_eq!(flat.len(), 1);
        assert_eq!(flat_imported(&flat[0]), ("hash-base".into(), Some(0)));
        assert_eq!(&*flat[0].color, "#123456");

        // 第二個 Instance 共用同一幾何；改預設色／重新匯入全部一起變
        let second = doc
            .add_instance(
                &part_id,
                Transform {
                    p: [50.0, 0.0, 0.0],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(doc.part_ref_count(&part_id), 2);
        assert!(doc.set_part_color(&part_id, Some("#00ff00".into())));
        assert!(doc.flatten(false).iter().all(|f| &*f.color == "#00ff00"));
        assert!(doc.reimport_part(
            &part_id,
            "ISO-10303-21;base-v2".into(),
            "hash-base-v2".into(),
            "base-v2.step".into(),
            None,
            0,
            None
        ));
        assert!(
            doc.flatten(false)
                .iter()
                .all(|f| flat_imported(f) == ("hash-base-v2".into(), Some(0)))
        );

        // 隱藏保留：藏起轉換後的 Instance，flatten 排除、含隱藏時仍在
        doc.set_hidden(std::slice::from_ref(&solid_id), true);
        assert_eq!(doc.flatten(false).len(), 1);
        assert_eq!(doc.flatten(true).len(), 2);

        // roundtrip：一般實體納入的條目與 STEP 零件同格式，寫版本 5
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":5"), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.part(&part_id).unwrap().name, "底座零件");
        assert_eq!(back.part_ref_count(&part_id), 2);
        assert!(matches!(back.get(&second), Some(SceneNode::Instance(i)) if i.part_id == part_id));

        // 同 STEP 雜湊的第二顆實體直接連結既有條目，不重複建
        let other = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "底座",
            None,
        );
        let (again, created) = doc
            .add_part_from_solid(
                &other,
                "別的名字",
                "ISO-10303-21;base-v2".into(),
                "hash-base-v2".into(),
                "x.step".into(),
            )
            .unwrap();
        assert_eq!(again, part_id);
        assert!(!created);
        assert_eq!(doc.part_library.parts.len(), 1);
        assert_eq!(doc.part_ref_count(&part_id), 3);
    }

    #[test]
    fn solid_in_group_converts_in_place_and_group_itself_is_rejected() {
        let mut doc = Doc::default();
        let a = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "甲",
            None,
        );
        let b = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Cylinder,
                params: Default::default(),
            },
            Transform {
                p: [30.0, 0.0, 0.0],
                ..Default::default()
            },
            "乙",
            None,
        );
        let group_id = doc.group(&[a.clone(), b.clone()], Some("組")).unwrap();
        // 群組本身不能整組納入，失敗不留殘留
        assert!(
            doc.add_part_from_solid(
                &group_id,
                "組零件",
                "STEP".into(),
                "h".into(),
                "g.step".into()
            )
            .is_err()
        );
        assert!(doc.part_library.is_empty());
        // 群組內的實體可以，就地轉 Instance、群組結構不變
        let (part_id, _) = doc
            .add_part_from_solid(
                &a,
                "甲零件",
                "ISO-10303-21;a".into(),
                "hash-a".into(),
                "甲零件.step".into(),
            )
            .unwrap();
        assert!(matches!(doc.find(&a), Some(SceneNode::Instance(i)) if i.part_id == part_id));
        assert!(matches!(doc.get(&group_id), Some(SceneNode::Group(g)) if g.children.len() == 2));
        assert_eq!(doc.flatten(false).len(), 2);
        assert_eq!(doc.part_ref_count(&part_id), 1);
    }

    #[test]
    fn part_library_roundtrip_version_5_and_old_file_without_field() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":5"), "{json}");
        assert!(json.contains("\"part_library\""), "{json}");
        assert!(json.contains("\"kind\":\"instance\""), "{json}");
        let data = Doc::parse_project_json(&json).unwrap();
        let mut back = Doc::default();
        back.load_data(data);
        assert_eq!(back.part_library.parts.len(), 1);
        assert_eq!(back.part(&part_id).unwrap().name, "螺絲");
        assert_eq!(back.part_ref_count(&part_id), 3);
        assert!(matches!(back.get(&node_id), Some(SceneNode::Instance(i)) if i.part_id == part_id));
        assert_eq!(back.flatten(false).len(), 4);

        // 只有零件庫、沒有組裝／Instance 節點時也寫版本 5
        back.remove(&[node_id, id]);
        let json = back.to_project_json().unwrap();
        assert!(json.contains("\"version\":5"), "{json}");

        // 舊檔 JSON 沒有 part_library 欄位：可讀且零件庫為空
        let mut plain = Doc::default();
        plain.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let json = plain.to_project_json().unwrap();
        assert!(!json.contains("part_library"), "{json}");
        let data = Doc::parse_project_json(&json).unwrap();
        assert!(data.part_library.is_empty());
    }

    #[test]
    fn orphan_part_reference_falls_back_to_assembly_proto() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        // 模擬零件庫條目遺失（孤兒引用）：組裝實例退回原型幾何、不消失；
        // Instance 節點則跳過不輸出
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        doc.part_library.parts.clear();
        let flat = doc.flatten(false);
        assert_eq!(flat.len(), 3);
        assert!(flat.iter().all(|f| f.id != node_id));
        assert_eq!(flat_imported(&flat[0]), ("hash1".into(), Some(0)));
        assert_eq!(&*flat[0].color, "#00ff00");
    }

    #[test]
    fn reimport_assembly_keeps_part_id_and_holes() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
            a.instances[0].holes.push(HoleFeature {
                id: "hole_1".into(),
                position: [0.0, 0.0, 0.0],
                direction: [0.0, 0.0, -1.0],
                spec_id: "spec_1".into(),
                depth_override: None,
            });
        }
        let ok = doc.reimport_assembly(
            &id,
            "motor-v2.step".into(),
            "hash2".into(),
            None,
            "ISO-10303-21;v2".into(),
            vec![
                AssemblyProto {
                    proto_id: 0,
                    name: None,
                    color: None,
                },
                AssemblyProto {
                    proto_id: 1,
                    name: None,
                    color: None,
                },
            ],
            vec![
                assembly_instance("", 0, 0.0),
                assembly_instance("", 1, 20.0),
                assembly_instance("", 0, 40.0),
            ],
        );
        assert!(ok);
        let asm = doc.assembly(&id).unwrap();
        assert_eq!(asm.instances[0].part_id.as_deref(), Some(part_id.as_str()));
        assert_eq!(asm.instances[0].holes.len(), 1);
        assert_eq!(asm.instances[0].holes[0].id, "hole_1");
        assert_eq!(asm.instances[2].part_id.as_deref(), Some(part_id.as_str()));
        assert_eq!(doc.part_ref_count(&part_id), 2);
    }

    fn hole_cutter_radius(f: &FlatSolid) -> f64 {
        match &*f.geom {
            Geom::Bool {
                op: BoolOp::Cut,
                groups,
            } => match &groups[1][0].geom {
                Geom::Prim {
                    kind: geom::PrimKind::Cylinder,
                    params,
                } => params["r"],
                // 真牙型刀具：小徑半徑 = 公稱徑/2 − 牙高（clearance）
                Geom::Prim {
                    kind: geom::PrimKind::Thread,
                    params,
                } => params["d"] / 2.0 - params["clearance"],
                other => panic!("expected hole cutter, got {other:?}"),
            },
            other => panic!("expected hole boolean, got {other:?}"),
        }
    }

    #[test]
    fn hole_is_instance_local_and_spec_edit_updates_all_referencing_holes() {
        let (mut doc, id) = doc_with_assembly();
        let ids: Vec<String> = doc
            .assembly(&id)
            .unwrap()
            .instances
            .iter()
            .map(|i| i.id.clone())
            .collect();
        let spec_a = doc
            .add_hole_spec(
                "孔 A：配 M6 螺絲".into(),
                6.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        // 只在 proto 0 的兩顆實例打孔；proto 1 那顆不打
        doc.add_hole(
            Some(&id),
            &ids[0],
            [1.0, 2.0, 10.0],
            [0.0, 0.0, 2.0],
            &spec_a,
        )
        .unwrap();
        doc.add_hole(
            Some(&id),
            &ids[2],
            [1.0, 2.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec_a,
        )
        .unwrap();
        // 方向正規化存入
        assert_eq!(
            doc.holes_for(Some(&id), &ids[0]).unwrap()[0].direction,
            [0.0, 0.0, 1.0]
        );
        let flat = doc.flatten(false);
        assert_eq!(hole_cutter_radius(&flat[0]), 3.0);
        // 沒打孔的實例維持共用 Imported 幾何，不受影響
        assert!(matches!(
            &*flat[1].geom,
            Geom::Imported { part: Some(1), .. }
        ));
        assert_eq!(hole_cutter_radius(&flat[2]), 3.0);
        let before = flat[0].geom.clone().into_owned();

        // 改規格內容：全部引用孔 A 的孔一起變徑，幾何（與 geom_key 輸入）跟著變
        doc.update_hole_spec(
            &spec_a,
            "孔 A：配 M6 螺絲".into(),
            10.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
        let flat = doc.flatten(false);
        assert_eq!(hole_cutter_radius(&flat[0]), 5.0);
        assert_eq!(hole_cutter_radius(&flat[2]), 5.0);
        assert_ne!(before, flat[0].geom.clone().into_owned());
        assert!(matches!(
            &*flat[1].geom,
            Geom::Imported { part: Some(1), .. }
        ));
        assert_eq!(doc.hole_spec_ref_count(&spec_a), 2);
    }

    #[test]
    fn hole_batch_and_single_spec_replace_and_delete_referenced_spec() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        let ids: Vec<String> = doc
            .assembly(&id)
            .unwrap()
            .instances
            .iter()
            .map(|i| i.id.clone())
            .collect();
        let spec_a = doc
            .add_hole_spec("孔 A".into(), 6.0, None, None, None, None, None)
            .unwrap();
        let spec_b = doc
            .add_hole_spec("孔 B".into(), 8.0, None, None, None, None, None)
            .unwrap();
        let hole0 = doc
            .add_hole(Some(&id), &ids[0], [0.0; 3], [0.0, 0.0, 1.0], &spec_a)
            .unwrap();
        doc.add_hole(Some(&id), &ids[2], [0.0; 3], [0.0, 0.0, 1.0], &spec_a)
            .unwrap();
        doc.add_hole(None, &node_id, [0.0; 3], [0.0, 0.0, 1.0], &spec_a)
            .unwrap();

        // 單顆改規格只影響那一顆
        doc.set_hole_spec(Some(&id), &ids[0], &hole0, &spec_b)
            .unwrap();
        assert_eq!(
            doc.holes_for(Some(&id), &ids[0]).unwrap()[0].spec_id,
            spec_b
        );
        assert_eq!(
            doc.holes_for(Some(&id), &ids[2]).unwrap()[0].spec_id,
            spec_a
        );
        assert_eq!(doc.holes_for(None, &node_id).unwrap()[0].spec_id, spec_a);

        // 單一 Instance 內批次換規格：只改該 Instance
        assert_eq!(
            doc.replace_hole_spec(&spec_a, &spec_b, Some((Some(&id), &ids[2])))
                .unwrap(),
            1
        );
        assert_eq!(
            doc.holes_for(Some(&id), &ids[2]).unwrap()[0].spec_id,
            spec_b
        );
        assert_eq!(doc.holes_for(None, &node_id).unwrap()[0].spec_id, spec_a);

        // 全檔案批次換規格：剩下的孔 A 一次改完
        assert_eq!(doc.replace_hole_spec(&spec_a, &spec_b, None).unwrap(), 1);
        assert_eq!(doc.hole_spec_ref_count(&spec_a), 0);
        assert_eq!(doc.hole_spec_ref_count(&spec_b), 3);

        // 被引用的規格刪不掉並回報引用數；沒被引用的可以刪；不存在回 Err(0)
        assert_eq!(doc.delete_hole_spec(&spec_b), Err(3));
        assert_eq!(doc.delete_hole_spec("spec_nope"), Err(0));
        assert_eq!(doc.delete_hole_spec(&spec_a), Ok(()));
        // 同規格批次更換與不存在的規格被擋
        assert!(doc.replace_hole_spec(&spec_b, &spec_b, None).is_err());
        assert!(doc.replace_hole_spec(&spec_b, "spec_nope", None).is_err());

        // 刪單顆孔
        assert!(doc.delete_hole(Some(&id), &ids[0], &hole0));
        assert!(doc.holes_for(Some(&id), &ids[0]).unwrap().is_empty());
        assert!(!doc.delete_hole(Some(&id), &ids[0], &hole0));
    }

    #[test]
    fn hole_blind_depth_and_countersink_cutters() {
        let (mut doc, id) = doc_with_assembly();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        let spec = doc
            .add_hole_spec(
                "沉孔 A".into(),
                6.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                Some(12.0),
                Some(HoleCountersink {
                    diameter: 11.0,
                    depth: 4.0,
                    conical: true,
                }),
                None,
            )
            .unwrap();
        doc.add_hole(
            Some(&id),
            &inst_id,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
        )
        .unwrap();
        let flat = doc.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("expected hole boolean");
        };
        assert_eq!(groups[1].len(), 2, "主孔刀具＋沉孔刀具");
        // margin = clamp(6*0.1, 0.1, 2) = 0.6；盲孔刀具長 = margin + 孔深
        let Geom::Prim { params, .. } = &groups[1][0].geom else {
            panic!("cylinder")
        };
        assert!((params["h"] - 12.6).abs() < 1e-9);
        // 錐形埋頭收斂到孔半徑，底半徑大於表面開口半徑（外推 margin）
        let Geom::Prim {
            kind: geom::PrimKind::Cone,
            params,
        } = &groups[1][1].geom
        else {
            panic!("cone countersink");
        };
        assert_eq!(params["r2"], 3.0);
        assert!(params["r1"] > 5.5);
        assert!((params["h"] - 4.6).abs() < 1e-9);

        // 改成平底沉孔：第二支刀具變圓柱
        doc.update_hole_spec(
            &spec,
            "沉孔 A".into(),
            6.0,
            None,
            None,
            Some(12.0),
            Some(HoleCountersink {
                diameter: 11.0,
                depth: 4.0,
                conical: false,
            }),
            None,
        )
        .unwrap();
        let flat = doc.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("boolean")
        };
        let Geom::Prim {
            kind: geom::PrimKind::Cylinder,
            params,
        } = &groups[1][1].geom
        else {
            panic!("counterbore cylinder");
        };
        assert_eq!(params["r"], 5.5);
    }

    #[test]
    fn hole_spec_validation_and_bad_hole_leave_no_residue() {
        let (mut doc, id) = doc_with_assembly();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        assert!(
            doc.add_hole_spec("  ".into(), 6.0, None, None, None, None, None)
                .is_err()
        );
        assert!(
            doc.add_hole_spec("孔".into(), 0.0, None, None, None, None, None)
                .is_err()
        );
        assert!(
            doc.add_hole_spec("孔".into(), 6.0, None, None, Some(-1.0), None, None)
                .is_err()
        );
        assert!(
            doc.add_hole_spec(
                "孔".into(),
                6.0,
                None,
                None,
                Some(5.0),
                Some(HoleCountersink {
                    diameter: 6.0,
                    depth: 2.0,
                    conical: false
                }),
                None
            )
            .is_err()
        );
        assert!(
            doc.add_hole_spec(
                "孔".into(),
                6.0,
                None,
                None,
                Some(5.0),
                Some(HoleCountersink {
                    diameter: 10.0,
                    depth: 5.0,
                    conical: false
                }),
                None
            )
            .is_err()
        );
        assert!(doc.hole_specs.is_empty());

        let spec = doc
            .add_hole_spec("孔 A".into(), 6.0, None, None, None, None, None)
            .unwrap();
        assert!(
            doc.add_hole(Some(&id), &inst_id, [0.0; 3], [0.0; 3], &spec)
                .is_err()
        );
        assert!(
            doc.add_hole(Some(&id), "i_nope", [0.0; 3], [0.0, 0.0, 1.0], &spec)
                .is_err()
        );
        assert!(
            doc.add_hole(Some(&id), &inst_id, [0.0; 3], [0.0, 0.0, 1.0], "spec_nope")
                .is_err()
        );
        assert!(doc.holes_for(Some(&id), &inst_id).unwrap().is_empty());
        // 更新成不正確內容不改原規格
        assert!(
            doc.update_hole_spec(&spec, "孔 A".into(), -1.0, None, None, None, None, None)
                .is_err()
        );
        assert_eq!(doc.hole_spec(&spec).unwrap().diameter, 6.0);
    }

    #[test]
    fn hole_roundtrip_uses_version_6_and_old_file_defaults_empty() {
        let (mut doc, id) = doc_with_assembly();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        // 只有規格、還沒打孔也要寫版本 6（舊版會把規格庫丟掉）
        let spec = doc
            .add_hole_spec(
                "孔 A：配 M6 螺絲".into(),
                6.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                Some(15.0),
                Some(HoleCountersink {
                    diameter: 11.0,
                    depth: 4.0,
                    conical: false,
                }),
                None,
            )
            .unwrap();
        assert!(doc.to_project_json().unwrap().contains("\"version\":6"));
        doc.add_hole(
            Some(&id),
            &inst_id,
            [1.0, 2.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
        )
        .unwrap();
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":6"), "{json}");
        assert!(json.contains("\"hole_specs\""), "{json}");
        assert!(json.contains("\"holes\""), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.hole_specs.len(), 1);
        assert_eq!(back.hole_spec(&spec).unwrap().name, "孔 A：配 M6 螺絲");
        assert_eq!(back.hole_spec(&spec).unwrap().depth, Some(15.0));
        assert_eq!(back.hole_spec(&spec).unwrap().pitch, Some(1.0));
        assert!(json.contains("\"pitch\":1.0"), "{json}");
        assert_eq!(back.holes_for(Some(&id), &inst_id).unwrap().len(), 1);
        assert_eq!(hole_cutter_radius(&back.flatten(false)[0]), 3.0);

        // 舊檔（版本 5、沒有 hole_specs 欄位）照常開啟，規格庫為空
        let (plain, _) = doc_with_assembly();
        let json = plain.to_project_json().unwrap();
        assert!(json.contains("\"version\":5"), "{json}");
        assert!(!json.contains("hole_specs"), "{json}");
        let data = Doc::parse_project_json(&json).unwrap();
        assert!(data.hole_specs.is_empty());
    }

    #[test]
    fn thread_presets_table_values() {
        // 共用規格表（螺孔與實體螺紋同一份）：代號、標示、公稱徑
        // （實體外徑）、螺距、攻牙底孔徑、牙型。順序即兩邊下拉順序。
        let table: Vec<(&str, &str, f64, f64, f64, ThreadProfile)> = THREAD_PRESETS
            .iter()
            .map(|p| {
                (
                    p.designation,
                    p.label,
                    p.nominal_diameter,
                    p.pitch,
                    p.tap_drill_diameter,
                    p.profile,
                )
            })
            .collect();
        use ThreadProfile::{Trapezoid, Triangle};
        assert_eq!(
            table,
            vec![
                ("M3", "M3 × 0.5", 3.0, 0.5, 2.5, Triangle),
                ("M4", "M4 × 0.7", 4.0, 0.7, 3.3, Triangle),
                ("M5", "M5 × 0.8", 5.0, 0.8, 4.2, Triangle),
                ("M6", "M6 × 1.0", 6.0, 1.0, 5.0, Triangle),
                ("M8", "M8 × 1.25", 8.0, 1.25, 6.8, Triangle),
                ("M10", "M10 × 1.5", 10.0, 1.5, 8.5, Triangle),
                ("M12", "M12 × 1.75", 12.0, 1.75, 10.2, Triangle),
                ("M14", "M14 × 2.0", 14.0, 2.0, 12.0, Triangle),
                ("M16", "M16 × 2.0", 16.0, 2.0, 14.0, Triangle),
                ("M20", "M20 × 2.5", 20.0, 2.5, 17.5, Triangle),
                ("Tr8", "Tr8 × 2", 8.0, 2.0, 6.0, Trapezoid),
                ("Tr10", "Tr10 × 2", 10.0, 2.0, 8.0, Trapezoid),
                ("Tr12", "Tr12 × 3", 12.0, 3.0, 9.0, Trapezoid),
                ("Tr16", "Tr16 × 4", 16.0, 4.0, 12.0, Trapezoid),
                ("Tr20", "Tr20 × 4", 20.0, 4.0, 16.0, Trapezoid),
                ("#8-32", "#8-32 UNC (4.17mm)", 4.166, 0.794, 3.45, Triangle),
                (
                    "#10-24",
                    "#10-24 UNC (4.83mm)",
                    4.826,
                    1.058,
                    3.80,
                    Triangle
                ),
                (
                    "1/4-20",
                    "1/4\"-20 UNC (6.35mm)",
                    6.35,
                    1.27,
                    5.11,
                    Triangle
                ),
                (
                    "5/16-18",
                    "5/16\"-18 UNC (7.94mm)",
                    7.938,
                    1.411,
                    6.53,
                    Triangle
                ),
                (
                    "3/8-16",
                    "3/8\"-16 UNC (9.53mm)",
                    9.525,
                    1.588,
                    7.94,
                    Triangle
                ),
                (
                    "1/2-13",
                    "1/2\"-13 UNC (12.7mm)",
                    12.7,
                    1.954,
                    10.72,
                    Triangle
                ),
                (
                    "1/4-28",
                    "1/4\"-28 UNF (6.35mm)",
                    6.35,
                    0.907,
                    5.41,
                    Triangle
                ),
                (
                    "3/8-24",
                    "3/8\"-24 UNF (9.53mm)",
                    9.525,
                    1.058,
                    8.43,
                    Triangle
                ),
            ]
        );
        assert_eq!(thread_preset("M6").unwrap().label(), "M6 × 1.0");
        assert_eq!(thread_preset("m8").unwrap().label(), "M8 × 1.25");
        assert_eq!(thread_preset("Tr12").unwrap().label(), "Tr12 × 3");
        assert_eq!(thread_preset("Tr12 × 3").unwrap().designation, "Tr12");
        assert_eq!(thread_preset("#8-32").unwrap().nominal_diameter, 4.166);
        assert!(thread_preset("M7").is_none());
        assert!(thread_preset("").is_none());
        // 改螺距標示跟著改；預設螺距保留完整標示
        assert_eq!(
            thread_preset("M6").unwrap().label_with_pitch(0.75),
            "M6 × 0.75"
        );
        assert_eq!(
            thread_preset("#8-32").unwrap().label_with_pitch(0.794),
            "#8-32 UNC (4.17mm)"
        );
    }

    #[test]
    fn preset_and_custom_thread_spec_drill_with_tap_drill_diameter() {
        let (mut doc, id) = doc_with_assembly();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        // 內建 M6：底孔徑 5.0、螺距 1.0，命名存起來後照規格鑽
        let preset = thread_preset("M6").unwrap();
        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                preset.tap_drill_diameter,
                Some(preset.label()),
                Some(preset.pitch),
                None,
                None,
                None,
            )
            .unwrap();
        doc.add_hole(
            Some(&id),
            &inst_id,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
        )
        .unwrap();
        assert_eq!(hole_cutter_radius(&doc.flatten(false)[0]), 2.5);
        // 客製規格：孔徑／螺距自填，沒給標示自動補客製標示
        let custom = doc
            .add_hole_spec(
                "客製細牙".into(),
                4.5,
                None,
                Some(0.75),
                Some(8.0),
                None,
                None,
            )
            .unwrap();
        let custom = doc.hole_spec(&custom).unwrap();
        assert_eq!(custom.thread.as_deref(), Some("custom × 0.75"));
        assert_eq!(custom.pitch, Some(0.75));
        assert_eq!(custom.depth, Some(8.0));
        // 螺距不合法擋下且不留殘留
        let before = doc.hole_specs.len();
        assert!(
            doc.add_hole_spec("壞".into(), 5.0, None, Some(0.0), None, None, None)
                .is_err()
        );
        assert!(
            doc.add_hole_spec("壞".into(), 5.0, None, Some(-0.5), None, None, None)
                .is_err()
        );
        assert_eq!(doc.hole_specs.len(), before);
    }

    #[test]
    fn legacy_hole_spec_migrates_to_custom_thread_spec() {
        // 舊檔（V0.20 一般孔規格：無 thread、無 pitch）開啟後遷移為
        // 客製螺紋規格，孔徑與既有孔實例不變，切削半徑相同
        let (mut doc, id) = doc_with_assembly();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        doc.hole_specs.push(HoleSpec {
            id: "spec_legacy".into(),
            name: "舊孔 A".into(),
            diameter: 6.0,
            thread: None,
            pitch: None,
            depth: Some(9.0),
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        });
        doc.hole_specs.push(HoleSpec {
            id: "spec_legacy2".into(),
            name: "舊孔 B".into(),
            diameter: 5.0,
            thread: Some("M6 × 1.0".into()),
            pitch: None,
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        });
        doc.hole_specs.push(HoleSpec {
            id: "spec_legacy3".into(),
            name: "舊孔 C".into(),
            diameter: 4.5,
            thread: Some("客製螺紋 × 0.75".into()),
            pitch: Some(0.75),
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        });
        doc.add_hole(
            Some(&id),
            &inst_id,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            "spec_legacy",
        )
        .unwrap();
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":6"), "{json}");
        // 只有本來就有螺距的 spec_legacy3 寫 pitch；無 pitch 的舊規格不寫欄位
        assert_eq!(
            json.matches("\"pitch\"").count(),
            1,
            "舊規格沒有 pitch 欄位：{json}"
        );
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        let migrated = back.hole_spec("spec_legacy").unwrap();
        assert_eq!(migrated.thread.as_deref(), Some("custom Ø6"));
        assert_eq!(migrated.pitch, None, "螺距未知不捏造");
        assert_eq!(migrated.diameter, 6.0);
        assert_eq!(migrated.depth, Some(9.0));
        // 舊檔已有螺紋標示者原樣保留
        assert_eq!(
            back.hole_spec("spec_legacy2").unwrap().thread.as_deref(),
            Some("M6 × 1.0")
        );
        // 舊檔已存中文客製標示者轉語言中立 token，顯示時依語系組字
        assert_eq!(
            back.hole_spec("spec_legacy3").unwrap().thread.as_deref(),
            Some("custom × 0.75")
        );
        // 舊孔實例保留、切削不變
        assert_eq!(back.holes_for(Some(&id), &inst_id).unwrap().len(), 1);
        assert_eq!(hole_cutter_radius(&back.flatten(false)[0]), 3.0);
        // 遷移後存回仍是版本 6，標示寫入檔案
        let json2 = back.to_project_json().unwrap();
        assert!(json2.contains("\"version\":6"), "{json2}");
        assert!(json2.contains("custom Ø6"), "{json2}");
        assert!(!json2.contains("客製螺紋"), "標示不存中文：{json2}");
    }

    fn flat_x(doc: &Doc, id: &str) -> f64 {
        doc.flatten_display(false)
            .iter()
            .find(|f| f.id == id)
            .unwrap()
            .world
            .transform_point3(DVec3::ZERO)
            .x
    }

    #[test]
    fn explode_moves_instances_outward_and_back() {
        // 三顆實例在 x = 0 / 20 / 40，中心 x=20，預設距離 = 最大半徑 20
        let (mut doc, id) = doc_with_assembly();
        let ids: Vec<String> = doc
            .assembly(&id)
            .unwrap()
            .instances
            .iter()
            .map(|i| i.id.clone())
            .collect();
        assert!(doc.has_explodable());
        assert_eq!(doc.explode_percent, 0.0);

        // 0%：顯示位置 = 組裝位置
        assert!((flat_x(&doc, &ids[0]) - 0.0).abs() < 1e-9);
        assert!((flat_x(&doc, &ids[2]) - 40.0).abs() < 1e-9);

        // 100%：兩端各往外移 20；正中央那顆方向無定義，用散開方向，
        // 但位移量同樣是 20（不留在原地被兩端包住）
        assert!(doc.set_explode_percent(100.0));
        assert!((flat_x(&doc, &ids[0]) + 20.0).abs() < 1e-9);
        assert!((flat_x(&doc, &ids[2]) - 60.0).abs() < 1e-9);
        let mid = doc
            .flatten_display(false)
            .into_iter()
            .find(|f| f.id == ids[1])
            .unwrap()
            .world
            .transform_point3(DVec3::ZERO);
        assert!(((mid - DVec3::new(20.0, 0.0, 0.0)).length() - 20.0).abs() < 1e-9);

        // 50%：位移減半；flatten（模型真值）永遠未爆炸
        assert!(doc.set_explode_percent(50.0));
        assert!((flat_x(&doc, &ids[0]) + 10.0).abs() < 1e-9);
        let model = doc.flatten(false);
        assert!((model[0].world.transform_point3(DVec3::ZERO).x - 0.0).abs() < 1e-9);
        // 原始矩陣不被爆炸改動
        assert_eq!(doc.assembly(&id).unwrap().instances[0].matrix[12], 0.0);

        // 歸位回 0%，並夾範圍／拒絕非有限值
        assert!(doc.set_explode_percent(0.0));
        assert!((flat_x(&doc, &ids[0]) - 0.0).abs() < 1e-9);
        assert!(doc.set_explode_percent(150.0));
        assert_eq!(doc.explode_percent, 150.0, "0.33.5 起可超過 100%");
        assert!(doc.set_explode_percent(999.0));
        assert_eq!(doc.explode_percent, EXPLODE_PERCENT_MAX);
        assert!(!doc.set_explode_percent(f64::NAN));
        assert_eq!(doc.explode_percent, EXPLODE_PERCENT_MAX);
    }

    #[test]
    fn explode_override_changes_only_that_instance() {
        let (mut doc, id) = doc_with_assembly();
        let ids: Vec<String> = doc
            .assembly(&id)
            .unwrap()
            .instances
            .iter()
            .map(|i| i.id.clone())
            .collect();
        doc.set_explode_percent(100.0);
        // 改第一顆距離為 5：只它變，其他不動
        assert!(doc.set_explode_override(Some(&id), &ids[0], None, Some(5.0)));
        assert!((flat_x(&doc, &ids[0]) + 5.0).abs() < 1e-9);
        assert!((flat_x(&doc, &ids[2]) - 60.0).abs() < 1e-9);
        // 改方向為 +Z（非單位向量也會正規化）：x 回到原位、z 移距離
        assert!(doc.set_explode_override(Some(&id), &ids[0], Some([0.0, 0.0, 2.0]), Some(5.0)));
        let p = doc
            .flatten_display(false)
            .into_iter()
            .find(|f| f.id == ids[0])
            .unwrap()
            .world
            .transform_point3(DVec3::ZERO);
        assert!((p.x - 0.0).abs() < 1e-9 && (p.z - 5.0).abs() < 1e-9);
        let (dir, dist, is_override) = doc.explode_effective(Some(&id), &ids[0]).unwrap();
        assert_eq!(dir, [0.0, 0.0, 1.0]);
        assert_eq!(dist, 5.0);
        assert!(is_override);
        // 恢復預設
        assert!(doc.set_explode_override(Some(&id), &ids[0], None, None));
        assert!((flat_x(&doc, &ids[0]) + 20.0).abs() < 1e-9);
        assert!(!doc.explode_effective(Some(&id), &ids[0]).unwrap().2);
        // 不正確的值與不存在的實例被擋下
        assert!(!doc.set_explode_override(Some(&id), &ids[0], Some([0.0, 0.0, 0.0]), None));
        assert!(!doc.set_explode_override(Some(&id), &ids[0], None, Some(-1.0)));
        assert!(!doc.set_explode_override(Some(&id), "i_nope", None, Some(1.0)));
        assert!(!doc.set_explode_override(None, &ids[0], None, Some(1.0)));
    }

    #[test]
    fn explode_includes_instance_nodes_and_hidden_keeps_center() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        // Instance 節點放在 x=80：四顆位置 0/20/40/80，中心 35，最大半徑 45
        let mut t = Transform::default();
        t.p = [80.0, 0.0, 0.0];
        let node_id = doc.add_instance(&part_id, t).unwrap();
        doc.set_explode_percent(100.0);
        assert!((flat_x(&doc, &node_id) - 125.0).abs() < 1e-9);
        // Instance 節點也能設覆寫
        assert!(doc.set_explode_override(None, &node_id, None, Some(10.0)));
        assert!((flat_x(&doc, &node_id) - 90.0).abs() < 1e-9);
        assert!(doc.set_explode_override(None, &node_id, None, None));

        // 隱藏一顆不改變中心：其他顆位置不跳，隱藏顆不輸出
        let ids: Vec<String> = doc
            .assembly(&id)
            .unwrap()
            .instances
            .iter()
            .map(|i| i.id.clone())
            .collect();
        let before = flat_x(&doc, &ids[0]);
        assert!(doc.set_instance_hidden(&id, &ids[2], true));
        assert!((flat_x(&doc, &ids[0]) - before).abs() < 1e-9);
        assert!(doc.flatten_display(false).iter().all(|f| f.id != ids[2]));
        assert_eq!(doc.flatten_display(true).len(), 4);
    }

    #[test]
    fn explode_moves_selected_free_objects_apart_and_back() {
        let mut doc = Doc::default();
        let at = |x: f64| Transform {
            p: [x, 0.0, 0.0],
            ..Default::default()
        };
        let a = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            at(-10.0),
            "方塊",
            None,
        );
        let b = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            at(10.0),
            "方塊",
            None,
        );
        let c = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            at(100.0),
            "方塊",
            None,
        );
        // 沒設定爆炸對象：滑桿拉到 100% 也不動
        assert!(
            doc.flatten_display_at(false, 100.0)
                .iter()
                .all(|f| f.world.w_axis.y.abs() < 1e-9
                    && (f.world.w_axis.x - doc.get(f.id).unwrap().transform().p[0]).abs() < 1e-9)
        );
        assert!(doc.set_explode_ids(&[a.clone(), b.clone(), "nope".into(), a.clone()]));
        assert_eq!(doc.explode_ids, vec![a.clone(), b.clone()]);
        assert!(
            !doc.set_explode_ids(&[a.clone(), b.clone()]),
            "內容相同不算變更"
        );
        let x_of = |doc: &Doc, id: &str, pct: f64| {
            doc.flatten_display_at(false, pct)
                .iter()
                .find(|f| f.id == id)
                .unwrap()
                .world
                .w_axis
                .x
        };
        // 兩個物件往中心的反方向分開，未選取的 c 不動
        assert!(x_of(&doc, &a, 100.0) < -10.0 - 1.0);
        assert!(x_of(&doc, &b, 100.0) > 10.0 + 1.0);
        assert!((x_of(&doc, &c, 100.0) - 100.0).abs() < 1e-9);
        // 一半百分比只移一半，0% 回到原位
        let full = x_of(&doc, &b, 100.0) - 10.0;
        assert!((x_of(&doc, &b, 50.0) - 10.0 - full / 2.0).abs() < 1e-9);
        assert!((x_of(&doc, &b, 0.0) - 10.0).abs() < 1e-9);
        // 原始 Transform 不被改
        assert_eq!(doc.get(&b).unwrap().transform().p[0], 10.0);
    }

    #[test]
    fn explode_free_objects_include_sketches_and_roundtrip() {
        let mut doc = Doc::default();
        let s = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        doc.nodes.push(SceneNode::Sketch(SketchNode {
            id: "sk_1".into(),
            name: "草圖 1".into(),
            auto: None,
            t: Transform {
                p: [40.0, 0.0, 0.0],
                ..Default::default()
            },
            entities: Vec::new(),
            constraints: Vec::new(),
            face_contours: None,
            host_id: None,
            hidden: false,
        }));
        assert!(doc.set_explode_ids(&[s.clone(), "sk_1".into()]));
        let moved = doc.sketches_display_at(true, 100.0);
        let base = doc.sketches(true);
        assert!(
            moved[0].world.w_axis.x > base[0].world.w_axis.x + 1.0,
            "草圖也要被推開"
        );
        // 存檔往返與舊檔預設
        let json = serde_json::to_string(&doc.to_data()).unwrap();
        assert!(json.contains("explode_ids"), "{json}");
        let mut back = Doc::default();
        back.load_data(serde_json::from_str(&json).unwrap());
        assert_eq!(back.explode_ids.len(), 2);
        doc.set_explode_ids(&[]);
        assert!(
            !serde_json::to_string(&doc.to_data())
                .unwrap()
                .contains("explode_ids")
        );
    }

    #[test]
    fn explode_coincident_and_single_instance() {
        // 全部重合（例如零件庫 Instance 都加在原點）：用散開方向＋50mm 分開
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        let a = doc.add_instance(&part_id, Transform::default()).unwrap();
        let b = doc.add_instance(&part_id, Transform::default()).unwrap();
        // 只留這兩顆 Instance（刪組裝）：兩顆都在原點
        doc.remove(&[id]);
        doc.set_explode_percent(100.0);
        let pa = doc
            .flatten_display(false)
            .into_iter()
            .find(|f| f.id == a)
            .unwrap()
            .world
            .transform_point3(DVec3::ZERO);
        let pb = doc
            .flatten_display(false)
            .into_iter()
            .find(|f| f.id == b)
            .unwrap()
            .world
            .transform_point3(DVec3::ZERO);
        assert!((pa.length() - 50.0).abs() < 1e-9);
        assert!((pb.length() - 50.0).abs() < 1e-9);
        assert!((pa - pb).length() > 1.0);

        // 只有一顆：預設不移動（中心就是自己）
        doc.remove(&[b]);
        let pa = doc
            .flatten_display(false)
            .into_iter()
            .find(|f| f.id == a)
            .unwrap()
            .world
            .transform_point3(DVec3::ZERO);
        assert!(pa.length() < 1e-9);
    }

    #[test]
    fn explode_state_roundtrip_and_old_file_defaults_zero() {
        let (mut doc, id) = doc_with_assembly();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        doc.set_explode_percent(50.0);
        assert!(doc.set_explode_override(Some(&id), &inst_id, Some([1.0, 0.0, 0.0]), Some(30.0)));
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":5"), "{json}");
        assert!(json.contains("\"explode_percent\":50.0"), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.explode_percent, 50.0);
        let inst = &back.assembly(&id).unwrap().instances[0];
        assert_eq!(inst.explode_dir, Some([1.0, 0.0, 0.0]));
        assert_eq!(inst.explode_dist, Some(30.0));
        // 存檔重開後爆炸位置一致
        assert!((flat_x(&back, &inst_id) - flat_x(&doc, &inst_id)).abs() < 1e-9);

        // 舊檔沒有 explode 欄位：百分比 0、不炸開；0% 也不寫欄位
        let (plain, _) = doc_with_assembly();
        let json = plain.to_project_json().unwrap();
        assert!(!json.contains("explode"), "{json}");
        let data = Doc::parse_project_json(&json).unwrap();
        assert_eq!(data.explode_percent, 0.0);
    }

    // ---------- 共用孔（草圖外型） ----------

    fn rect_entities(cx: f64, cy: f64, w: f64, h: f64) -> Vec<SketchEntity> {
        let (x0, x1, y0, y1) = (cx - w / 2.0, cx + w / 2.0, cy - h / 2.0, cy + h / 2.0);
        vec![
            SketchEntity::Line {
                id: "e1".into(),
                a: [x0, y0],
                b: [x1, y0],
            },
            SketchEntity::Line {
                id: "e2".into(),
                a: [x1, y0],
                b: [x1, y1],
            },
            SketchEntity::Line {
                id: "e3".into(),
                a: [x1, y1],
                b: [x0, y1],
            },
            SketchEntity::Line {
                id: "e4".into(),
                a: [x0, y1],
                b: [x0, y0],
            },
        ]
    }

    /// 方塊被矩形草圖擠出差集挖孔的幾何（比照 session ExtrudeSketch Cut 的形狀）：
    /// 刀具在 z=10 平面、profile 中心 (2,3)、往 -Z 挖 6mm。
    fn cut_box_geom(entities: Vec<SketchEntity>, point: Vec2) -> Geom {
        let mut m = DMat4::IDENTITY.to_cols_array();
        m[14] = 10.0;
        Geom::Bool {
            op: BoolOp::Cut,
            groups: vec![
                vec![Operand {
                    geom: Geom::Prim {
                        kind: geom::PrimKind::Box,
                        params: [("w".into(), 20.0)].into(),
                    },
                    m: DMat4::IDENTITY.to_cols_array(),
                }],
                vec![Operand {
                    geom: Geom::Extrude {
                        profile: ProfileRef { entities, point },
                        dist: -6.0,
                        draft: 0.0,
                    },
                    m,
                }],
            ],
        }
    }

    fn shared_cutter(flat: &FlatSolid<'_>) -> (Vec<SketchEntity>, f64, [f64; 16]) {
        let Geom::Bool {
            op: BoolOp::Cut,
            groups,
        } = &*flat.geom
        else {
            panic!("expected shared-hole boolean, got {:?}", flat.geom);
        };
        let operand = groups[1].last().unwrap();
        let Geom::Extrude { profile, dist, .. } = &operand.geom else {
            panic!("expected extrude cutter");
        };
        (profile.entities.clone(), *dist, operand.m)
    }

    #[test]
    fn capture_shared_hole_from_rect_cut_links_original_hole() {
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            cut_box_geom(rect_entities(2.0, 3.0, 8.0, 4.0), [2.0, 3.0]),
            Transform::default(),
            "方塊",
            None,
        );
        let (shared_id, hole_id) = doc.capture_shared_hole(&solid_id, "矩形孔").unwrap();
        // 定義：外型正規化到區域點為原點（矩形中心移到 0,0）
        let def = doc.shared_hole(&shared_id).unwrap();
        assert_eq!(def.point, [0.0, 0.0]);
        let SketchEntity::Line { a, b, .. } = &def.entities[0] else {
            panic!("line")
        };
        assert_eq!((*a, *b), ([-4.0, -2.0], [4.0, -2.0]));
        // 原孔納入連結：刀具從幾何移除、改記已挖洞（位置=區域點、深=原擠出距離）
        let holes = doc
            .shared_holes_for(&SharedHoleTarget::Solid(solid_id.clone()))
            .unwrap();
        assert_eq!(holes.len(), 1);
        assert_eq!(holes[0].id, hole_id);
        assert_eq!(holes[0].position, [2.0, 3.0, 10.0]);
        assert_eq!(holes[0].direction, [0.0, 0.0, 1.0]);
        assert_eq!(holes[0].depth, Some(6.0));
        assert_eq!(doc.shared_hole_ref_count(&shared_id), 1);
        // flatten 現組刀具：盲孔長 = margin + 6（外型半寬 4 → margin 0.4）
        let flat = doc.flatten(false);
        let (entities, dist, _m) = shared_cutter(&flat[0]);
        assert_eq!(entities.len(), 4);
        assert!((dist + 6.4).abs() < 1e-9, "dist={dist}");
        // 被引用時刪不掉並回報引用數
        assert_eq!(doc.delete_shared_hole(&shared_id), Err(1));
    }

    #[test]
    fn capture_shared_hole_circle_and_reject_non_sketch_cut() {
        let mut doc = Doc::default();
        let circle = vec![SketchEntity::Circle {
            id: "e1".into(),
            c: [5.0, 5.0],
            r: 3.0,
        }];
        let solid_id = doc.add_solid(
            cut_box_geom(circle, [5.0, 5.0]),
            Transform::default(),
            "方塊",
            None,
        );
        let (shared_id, _) = doc.capture_shared_hole(&solid_id, "圓孔").unwrap();
        let def = doc.shared_hole(&shared_id).unwrap();
        let SketchEntity::Circle { c, r, .. } = &def.entities[0] else {
            panic!("circle")
        };
        assert_eq!((*c, *r), ([0.0, 0.0], 3.0));

        // 布林差集實體（刀具是基本形體）：擷取不到，給明確提示且不留殘留
        let bool_cut = Geom::Bool {
            op: BoolOp::Cut,
            groups: vec![
                vec![Operand {
                    geom: Geom::Prim {
                        kind: geom::PrimKind::Box,
                        params: Default::default(),
                    },
                    m: DMat4::IDENTITY.to_cols_array(),
                }],
                vec![Operand {
                    geom: Geom::Prim {
                        kind: geom::PrimKind::Cylinder,
                        params: Default::default(),
                    },
                    m: DMat4::IDENTITY.to_cols_array(),
                }],
            ],
        };
        let other = doc.add_solid(bool_cut, Transform::default(), "方塊", None);
        let err = doc.capture_shared_hole(&other, "x").unwrap_err();
        assert!(err.contains("不是草圖擠出差集"), "{err}");
        // 一般實體（沒挖孔）也擷取不到
        let plain = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        assert!(doc.capture_shared_hole(&plain, "x").is_err());
        assert_eq!(doc.part_library.shared_holes.len(), 1);
    }

    #[test]
    fn capture_shared_hole_from_sketch_keeps_constraints() {
        let mut doc = Doc::default();
        let sketch_id = doc.add_sketch(
            Transform::default(),
            None,
            None,
            rect_entities(10.0, 10.0, 8.0, 4.0),
        );
        doc.set_sketch_constraints(
            &sketch_id,
            vec![SketchConstraint::Horizontal {
                id: "c1".into(),
                line: "e1".into(),
                enabled: true,
            }],
        );
        let shared_id = doc.add_shared_hole_from_sketch(&sketch_id, "方孔").unwrap();
        let def = doc.shared_hole(&shared_id).unwrap();
        assert_eq!(def.constraints.len(), 1);
        let SketchEntity::Line { a, .. } = &def.entities[0] else {
            panic!("line")
        };
        assert_eq!(*a, [-4.0, -2.0], "外框中心正規化為原點");
        // 草圖擷取不產生已挖洞
        assert_eq!(doc.shared_hole_ref_count(&shared_id), 0);
        assert_eq!(doc.delete_shared_hole(&shared_id), Ok(()));
    }

    #[test]
    fn apply_shared_hole_through_blind_and_edit_redigs_all() {
        let mut doc = Doc::default();
        let shared_id = doc
            .add_shared_hole(
                "矩形孔".into(),
                rect_entities(0.0, 0.0, 8.0, 4.0),
                Vec::new(),
                [0.0, 0.0],
                0.0,
            )
            .unwrap();
        let a = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let b = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        // 貫穿與盲孔各一；x_dir 給面內方向
        doc.add_shared_hole_use(
            &SharedHoleTarget::Solid(a.clone()),
            &shared_id,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            None,
        )
        .unwrap();
        doc.add_shared_hole_use(
            &SharedHoleTarget::Solid(b.clone()),
            &shared_id,
            [1.0, 1.0, 10.0],
            [0.0, 0.0, 2.0],
            [0.0, 1.0, 0.0],
            Some(5.0),
        )
        .unwrap();
        assert_eq!(doc.shared_hole_ref_count(&shared_id), 2);
        let flat = doc.flatten(false);
        let (_, dist_a, _) = shared_cutter(&flat[0]);
        assert!(dist_a < -10_000.0, "貫穿刀具夠長 dist={dist_a}");
        let (_, dist_b, m_b) = shared_cutter(&flat[1]);
        assert!((dist_b + 5.4).abs() < 1e-9, "盲孔 dist={dist_b}");
        // x_dir=[0,1,0]：刀具 X 欄向量沿 +Y（面內旋轉基準生效）
        assert!(
            (m_b[1] - 1.0).abs() < 1e-9 && m_b[0].abs() < 1e-9,
            "m={m_b:?}"
        );
        let before = flat[0].geom.clone().into_owned();

        // 編輯定義外型（改成圓）：全部已挖洞一起重挖，幾何跟著變
        doc.update_shared_hole(
            &shared_id,
            vec![SketchEntity::Circle {
                id: "e1".into(),
                c: [0.0, 0.0],
                r: 2.0,
            }],
            Vec::new(),
        )
        .unwrap();
        let flat = doc.flatten(false);
        for f in &flat {
            let (entities, _, _) = shared_cutter(f);
            assert!(matches!(entities[0], SketchEntity::Circle { r, .. } if r == 2.0));
        }
        assert_ne!(before, flat[0].geom.clone().into_owned());
        // 空外型編輯被擋、不留殘留
        assert!(
            doc.update_shared_hole(&shared_id, Vec::new(), Vec::new())
                .is_err()
        );
        assert_eq!(doc.shared_hole(&shared_id).unwrap().entities.len(), 1);
        // 刪洞後引用數下降；全刪完才能刪定義
        let hole_a = doc
            .shared_holes_for(&SharedHoleTarget::Solid(a.clone()))
            .unwrap()[0]
            .id
            .clone();
        assert!(doc.delete_shared_hole_use(&SharedHoleTarget::Solid(a), &hole_a));
        assert_eq!(doc.delete_shared_hole(&shared_id), Err(1));
    }

    #[test]
    fn shared_hole_on_instance_and_roundtrip_version_7() {
        let (mut doc, id) = doc_with_assembly();
        let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        let shared_id = doc
            .add_shared_hole(
                "圓孔".into(),
                vec![SketchEntity::Circle {
                    id: "e1".into(),
                    c: [0.0, 0.0],
                    r: 3.0,
                }],
                Vec::new(),
                [0.0, 0.0],
                0.0,
            )
            .unwrap();
        doc.add_shared_hole_use(
            &SharedHoleTarget::Instance {
                assembly_id: Some(id.clone()),
                instance_id: inst_id,
            },
            &shared_id,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            None,
        )
        .unwrap();
        doc.add_shared_hole_use(
            &SharedHoleTarget::Instance {
                assembly_id: None,
                instance_id: node_id.clone(),
            },
            &shared_id,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            Some(4.0),
        )
        .unwrap();
        // 同一個 Instance 同一面再挖第二個（連打）：引用數 3，
        // flatten 的刀具組有兩支刀具
        doc.add_shared_hole_use(
            &SharedHoleTarget::Instance {
                assembly_id: None,
                instance_id: node_id.clone(),
            },
            &shared_id,
            [5.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            Some(4.0),
        )
        .unwrap();
        assert_eq!(doc.shared_hole_ref_count(&shared_id), 3);
        let cutters = doc
            .flatten(false)
            .iter()
            .filter_map(|f| match &*f.geom {
                Geom::Bool { groups, .. } if groups.len() > 1 => Some(groups[1].len()),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        assert_eq!(cutters, 2, "同一 Instance 兩洞要有兩支刀具");
        // flatten：組裝實例與 Instance 都切了外型刀具
        let flat = doc.flatten(false);
        assert!(
            flat.iter()
                .filter(|f| matches!(&*f.geom, Geom::Bool { .. }))
                .count()
                >= 2
        );

        // 存檔：含共用孔寫版本 7，roundtrip 定義與已挖洞都在
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":7"), "{json}");
        assert!(json.contains("\"shared_holes\""), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.part_library.shared_holes.len(), 1);
        assert_eq!(back.shared_hole_ref_count(&shared_id), 3);
        // 版本 12（未來版）明確拒絕；舊檔（無 shared_holes）照常開啟
        let future = json.replace("\"version\":7", "\"version\":12");
        assert!(Doc::parse_project_json(&future).is_err());
        let (plain, _) = doc_with_assembly();
        let json = plain.to_project_json().unwrap();
        assert!(!json.contains("shared_holes"), "{json}");
        let data = Doc::parse_project_json(&json).unwrap();
        assert!(data.part_library.shared_holes.is_empty());
    }

    #[test]
    fn make_part_keeps_shared_holes_for_new_instances() {
        // 回歸：多共用孔實體變零件後，新 Instance 只剩 STEP 原有孔——
        // 共用孔已挖洞是 instance-local、STEP 只有原始幾何，模板沒存
        // 就繼承不到。變零件要把已挖洞存成零件模板，新增 Instance 複製。
        let mut doc = Doc::default();
        let shared_id = doc
            .add_shared_hole(
                "圓孔".into(),
                vec![SketchEntity::Circle {
                    id: "e1".into(),
                    c: [0.0, 0.0],
                    r: 1.5,
                }],
                Vec::new(),
                [0.0, 0.0],
                0.0,
            )
            .unwrap();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        for x in [-5.0, 0.0, 5.0] {
            doc.add_shared_hole_use(
                &SharedHoleTarget::Solid(solid_id.clone()),
                &shared_id,
                [x, 0.0, 10.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                None,
            )
            .unwrap();
        }
        let (part_id, created) = doc
            .add_part_from_solid(
                &solid_id,
                "多孔零件",
                "ISO-10303-21;".into(),
                "hash-multi".into(),
                "多孔零件.step".into(),
            )
            .unwrap();
        assert!(created);
        assert_eq!(
            doc.part(&part_id).unwrap().shared_holes.len(),
            3,
            "模板要存變零件當下的已挖洞"
        );

        // 新 Instance 繼承全部 3 孔（位置相同、id 換新），flatten 切 3 支刀具
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        let holes = doc
            .shared_holes_for(&SharedHoleTarget::Instance {
                assembly_id: None,
                instance_id: node_id.clone(),
            })
            .unwrap();
        assert_eq!(holes.len(), 3);
        let mut xs: Vec<f64> = holes.iter().map(|h| h.position[0]).collect();
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(xs, vec![-5.0, 0.0, 5.0]);
        let orig = doc
            .shared_holes_for(&SharedHoleTarget::Instance {
                assembly_id: None,
                instance_id: solid_id.clone(),
            })
            .unwrap();
        assert!(
            holes.iter().all(|h| orig.iter().all(|o| o.id != h.id)),
            "繼承的洞要換新 id"
        );
        let cutters = doc
            .flatten(false)
            .iter()
            .filter_map(|f| match &*f.geom {
                Geom::Bool { groups, .. } if groups.len() > 1 => Some(groups[1].len()),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        assert_eq!(cutters, 3, "新 Instance 要切 3 支共用孔刀具");
        // 模板引用定義：定義刪不掉
        assert!(doc.delete_shared_hole(&shared_id).is_err());

        // 存檔往返後模板還在，新 Instance 一樣繼承 3 孔
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":7"), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.part(&part_id).unwrap().shared_holes.len(), 3);
        let node2 = back.add_instance(&part_id, Transform::default()).unwrap();
        assert_eq!(
            back.shared_holes_for(&SharedHoleTarget::Instance {
                assembly_id: None,
                instance_id: node2
            })
            .unwrap()
            .len(),
            3
        );

        // 舊檔（條目沒有模板）：退回複製既有 Instance 的已挖洞
        back.part_library.parts[0].shared_holes.clear();
        let node3 = back.add_instance(&part_id, Transform::default()).unwrap();
        assert_eq!(
            back.shared_holes_for(&SharedHoleTarget::Instance {
                assembly_id: None,
                instance_id: node3
            })
            .unwrap()
            .len(),
            3,
            "舊檔無模板也要從原 Instance 繼承"
        );
    }
    #[test]
    fn solid_hole_through_blind_override_and_spec_depth() {
        // 一般實體直接打螺孔（不必先變零件）：同一規格（盲孔深 12）
        // 打三顆，深度逐顆選——貫穿覆寫、盲孔覆寫、無覆寫用規格深
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let target = HoleTarget::Solid(solid_id.clone());
        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                6.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                Some(12.0),
                None,
                None,
            )
            .unwrap();
        doc.add_hole_target(
            &target,
            [-5.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Through),
        )
        .unwrap();
        doc.add_hole_target(
            &target,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Blind(5.0)),
        )
        .unwrap();
        doc.add_hole_target(&target, [5.0, 0.0, 10.0], [0.0, 0.0, 2.0], &spec, None)
            .unwrap();
        assert_eq!(doc.hole_spec_ref_count(&spec), 3, "實體上的孔也計入引用數");
        assert_eq!(doc.delete_hole_spec(&spec), Err(3));
        let holes = doc.holes_for_target(&target).unwrap();
        assert_eq!(holes[2].direction, [0.0, 0.0, 1.0], "方向正規化存入");

        // flatten 現組三支刀具：margin = clamp(6*0.1, 0.1, 2) = 0.6
        let flat = doc.flatten(false);
        let Geom::Bool {
            op: BoolOp::Cut,
            groups,
        } = &*flat[0].geom
        else {
            panic!("expected hole boolean, got {:?}", flat[0].geom);
        };
        assert_eq!(groups[1].len(), 3);
        let heights: Vec<f64> = groups[1]
            .iter()
            .map(|op| match &op.geom {
                Geom::Prim {
                    kind: geom::PrimKind::Cylinder,
                    params,
                } => params["h"],
                other => panic!("expected cylinder cutter, got {other:?}"),
            })
            .collect();
        assert!(heights[0] > 10_000.0, "貫穿覆寫刀具夠長：{}", heights[0]);
        assert!(
            (heights[1] - 5.6).abs() < 1e-9,
            "盲孔覆寫深 5：{}",
            heights[1]
        );
        assert!(
            (heights[2] - 12.6).abs() < 1e-9,
            "無覆寫用規格深 12：{}",
            heights[2]
        );

        // 改規格深度只影響無覆寫的那顆，覆寫的兩顆不變
        doc.update_hole_spec(
            &spec,
            "M6 螺孔".into(),
            6.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            Some(8.0),
            None,
            None,
        )
        .unwrap();
        let flat = doc.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("boolean")
        };
        let heights: Vec<f64> = groups[1]
            .iter()
            .map(|op| match &op.geom {
                Geom::Prim { params, .. } => params["h"],
                other => panic!("cylinder: {other:?}"),
            })
            .collect();
        assert!(heights[0] > 10_000.0 && (heights[1] - 5.6).abs() < 1e-9);
        assert!(
            (heights[2] - 8.6).abs() < 1e-9,
            "規格深改 8：{}",
            heights[2]
        );

        // 單顆換規格（覆寫保留）、此宿主批次換規格、刪孔
        let spec_b = doc
            .add_hole_spec("孔 B".into(), 4.0, None, None, None, None, None)
            .unwrap();
        doc.set_hole_spec_target(&target, &holes[1].id, &spec_b)
            .unwrap();
        let holes = doc.holes_for_target(&target).unwrap();
        assert_eq!(holes[1].spec_id, spec_b);
        assert_eq!(
            holes[1].depth_override,
            Some(HoleDepth::Blind(5.0)),
            "換規格保留深度覆寫"
        );
        assert_eq!(
            doc.replace_hole_spec_target(&spec, &spec_b, Some(&target))
                .unwrap(),
            2,
            "只改此實體內引用舊規格的兩顆"
        );
        assert_eq!(doc.hole_spec_ref_count(&spec), 0);
        assert!(doc.delete_hole_target(&target, &holes[0].id));
        assert_eq!(doc.holes_for_target(&target).unwrap().len(), 2);
        // 不正確的深度覆寫／宿主被擋、不留殘留
        assert!(
            doc.add_hole_target(
                &target,
                [0.0; 3],
                [0.0, 0.0, 1.0],
                &spec_b,
                Some(HoleDepth::Blind(0.0))
            )
            .is_err()
        );
        assert!(
            doc.add_hole_target(
                &HoleTarget::Solid("s_nope".into()),
                [0.0; 3],
                [0.0, 0.0, 1.0],
                &spec_b,
                None
            )
            .is_err()
        );
        assert_eq!(doc.holes_for_target(&target).unwrap().len(), 2);
    }

    #[test]
    fn thread_profile_derivation_and_fallback() {
        let spec = |diameter: f64, thread: Option<&str>, pitch: Option<f64>| HoleSpec {
            id: "s".into(),
            name: "規格".into(),
            diameter,
            thread: thread.map(str::to_owned),
            pitch,
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        };
        // 內建粗牙：標示解析公稱徑，牙高約半個螺距，全部可切真牙
        for p in THREAD_PRESETS {
            let s = spec(p.tap_drill_diameter, Some(&p.label()), Some(p.pitch));
            assert_eq!(
                s.nominal_diameter(),
                Some(p.nominal_diameter),
                "{}",
                p.designation
            );
            assert_eq!(
                s.thread_profile(),
                Some(ThreadCut {
                    nominal_diameter: p.nominal_diameter,
                    pitch: p.pitch,
                    profile: p.profile,
                    left_hand: false,
                }),
                "{}",
                p.designation
            );
            assert_eq!(s.thread_notice(None), None);
        }
        // 客製標示沒有公稱徑：底孔徑＋螺距推導（M5×0.75 底孔 4.25 → 5.0）
        let custom = spec(4.25, Some("custom × 0.75"), Some(0.75));
        assert_eq!(custom.nominal_diameter(), Some(5.0));
        assert_eq!(
            custom.thread_profile(),
            Some(ThreadCut {
                nominal_diameter: 5.0,
                pitch: 0.75,
                profile: ThreadProfile::Triangle,
                left_hand: false
            })
        );
        // 舊檔遷移客製規格（螺距未知）：退回底孔並提示補螺距
        let legacy = spec(5.0, Some("custom Ø5"), None);
        assert_eq!(legacy.thread_profile(), None);
        assert!(legacy.thread_notice(None).unwrap().contains("螺距未知"));
        // 底孔徑等於公稱徑（牙高 0）或底孔太小（牙高 > 0.7 螺距）：退回底孔
        assert_eq!(
            spec(6.0, Some("M6 × 1.0"), Some(1.0)).thread_profile(),
            None
        );
        assert_eq!(
            spec(3.0, Some("M6 × 1.0"), Some(1.0)).thread_profile(),
            None
        );
        assert!(
            spec(6.0, Some("M6 × 1.0"), Some(1.0))
                .thread_notice(None)
                .unwrap()
                .contains("僅切底孔")
        );
        // 自動上限＝建議圈數：盲孔再深都切滿、不提示
        let m6 = spec(5.0, Some("M6 × 1.0"), Some(1.0));
        assert_eq!(m6.thread_notice(Some(500.0)), None);
        // 自訂上限小於需要圈數：提示牙型只切前段；上限內不提示
        let mut capped = m6.clone();
        capped.max_turns = Some(10.0);
        assert_eq!(capped.thread_notice(Some(10.0)), None);
        assert!(
            capped
                .thread_notice(Some(11.0))
                .unwrap()
                .contains("牙數超過上限")
        );
    }

    #[test]
    fn thread_cutters_blind_through_and_cap() {
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let target = HoleTarget::Solid(solid_id);
        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        // 盲孔 6（上限內）：一支真牙型刀具，長 = margin 0.5 + 6
        doc.add_hole_target(
            &target,
            [-5.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Blind(6.0)),
        )
        .unwrap();
        // 貫穿（宿主高 20、孔在 z=10）：估厚度 10，自動上限＝
        // 建議 10 圈，只切需要的牙長；底孔圓柱補確保打通
        doc.add_hole_target(
            &target,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Through),
        )
        .unwrap();
        // 盲孔 200（自動上限＝建議 200 圈，不再被固定 160 封頂）：
        // 牙型切滿 200mm，不必底孔圓柱補切
        doc.add_hole_target(
            &target,
            [5.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Blind(200.0)),
        )
        .unwrap();
        let flat = doc.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("boolean")
        };
        let kinds: Vec<(geom::PrimKind, f64)> = groups[1]
            .iter()
            .map(|op| match &op.geom {
                Geom::Prim { kind, params } => (*kind, params["h"]),
                other => panic!("prim cutter: {other:?}"),
            })
            .collect();
        assert_eq!(kinds.len(), 4, "{kinds:?}");
        assert_eq!(kinds[0], (geom::PrimKind::Thread, 6.5), "盲孔真牙型刀具");
        assert_eq!(
            kinds[1],
            (geom::PrimKind::Thread, 10.5),
            "貫穿只切估計厚度牙長"
        );
        assert!(
            kinds[2].0 == geom::PrimKind::Cylinder && kinds[2].1 > 10_000.0,
            "貫穿底孔補切"
        );
        assert_eq!(
            kinds[3],
            (geom::PrimKind::Thread, 200.5),
            "自動上限依深度算，超深盲孔切滿"
        );
        // 牙型刀具參數：d=公稱徑、clearance=牙高、profile=2 內螺紋
        let Geom::Prim { params, .. } = &groups[1][0].geom else {
            panic!("thread prim")
        };
        assert_eq!(params["d"], 6.0);
        assert_eq!(params["pitch"], 1.0);
        assert_eq!(params["clearance"], 0.5);
        assert_eq!(params["profile"], 2.0);
    }

    #[test]
    fn trapezoid_left_hand_cutter_and_legacy_json() {
        // Tr12×3 左旋規格：牙溝刀具 profile=3（梯形）、hand=-1、
        // d=公稱徑 12、clearance=牙高 (12-9)/2=1.5
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let preset = thread_preset("Tr12").unwrap();
        let spec = doc
            .add_hole_spec_full(
                "Tr12 左旋螺孔".into(),
                preset.tap_drill_diameter,
                Some(preset.label()),
                Some(preset.pitch),
                None,
                None,
                None,
                Some(preset.profile),
                true,
            )
            .unwrap();
        doc.add_hole_target(
            &HoleTarget::Solid(solid_id),
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Blind(12.0)),
        )
        .unwrap();
        let flat = doc.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("boolean")
        };
        let Geom::Prim { kind, params } = &groups[1][0].geom else {
            panic!("thread prim")
        };
        assert_eq!(*kind, geom::PrimKind::Thread);
        assert_eq!(params["d"], 12.0);
        assert_eq!(params["pitch"], 3.0);
        assert_eq!(params["clearance"], 1.5);
        assert_eq!(params["profile"], 3.0, "梯形牙溝");
        assert_eq!(params["hand"], -1.0, "左旋");
        assert_eq!(params["leadIn"], 0.0, "螺孔無導角");
        // 存檔往返保留 profile/left_hand
        let json = serde_json::to_string(doc.hole_spec(&spec).unwrap()).unwrap();
        assert!(json.contains("\"profile\":\"trapezoid\""), "{json}");
        assert!(json.contains("\"left_hand\":true"), "{json}");
        let back: HoleSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(back.effective_profile(), ThreadProfile::Trapezoid);
        assert!(back.left_hand);
        // 舊檔 JSON（無 profile/left_hand）：三角牙右旋照常切削；
        // 標示是 Tr 預設時推導梯形牙（手填標示的舊規格）
        let legacy: HoleSpec = serde_json::from_str(
            r#"{"id":"s1","name":"M6","diameter":5.0,"thread":"M6 × 1.0","pitch":1.0}"#,
        )
        .unwrap();
        assert_eq!(legacy.profile, None);
        assert!(!legacy.left_hand);
        assert_eq!(legacy.effective_profile(), ThreadProfile::Triangle);
        assert!(legacy.thread_profile().is_some());
        let legacy_tr: HoleSpec = serde_json::from_str(
            r#"{"id":"s2","name":"Tr12","diameter":9.0,"thread":"Tr12 × 3","pitch":3.0}"#,
        )
        .unwrap();
        assert_eq!(legacy_tr.effective_profile(), ThreadProfile::Trapezoid);
        assert_eq!(legacy_tr.nominal_diameter(), Some(12.0));
        // 右旋三角規格不寫 profile/left_hand 欄位（與舊檔同形）
        let plain_json = serde_json::to_string(&legacy).unwrap();
        assert!(!plain_json.contains("profile"), "{plain_json}");
        assert!(!plain_json.contains("left_hand"), "{plain_json}");
    }

    #[test]
    fn through_thread_covers_thick_host() {
        // bolt2.d123 回歸：100mm 方塊 M6×1.0 貫穿，舊上限 48 圈
        // 牙型只到一半；現在自動上限＝建議 100 圈，切滿 100mm。
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: [
                    ("w".into(), 100.0),
                    ("d".into(), 100.0),
                    ("h".into(), 100.0),
                ]
                .into(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        doc.add_hole_target(
            &HoleTarget::Solid(solid_id),
            [0.0, 0.0, 100.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Through),
        )
        .unwrap();
        let flat = doc.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("boolean")
        };
        let thread_h = groups[1]
            .iter()
            .find_map(|op| match &op.geom {
                Geom::Prim {
                    kind: geom::PrimKind::Thread,
                    params,
                } => Some(params["h"]),
                _ => None,
            })
            .expect("thread cutter");
        assert_eq!(thread_h, 100.5, "margin 0.5＋建議 100 圈×螺距 1");
    }

    #[test]
    fn thread_turn_suggestion_custom_cap_and_legacy_compat() {
        // 建議值：需要牙長÷螺距無條件進位、至少 1 圈；不合法回 None
        assert_eq!(suggested_thread_turns(100.0, 1.0), Some(100.0));
        assert_eq!(suggested_thread_turns(10.0, 1.25), Some(8.0));
        assert_eq!(suggested_thread_turns(10.1, 1.25), Some(9.0));
        assert_eq!(suggested_thread_turns(0.2, 1.0), Some(1.0));
        assert_eq!(suggested_thread_turns(0.0, 1.0), None);
        assert_eq!(suggested_thread_turns(10.0, 0.0), None);
        assert_eq!(suggested_thread_turns(f64::NAN, 1.0), None);

        // 自動預設：上限＝建議值；需要長度未知退回 160；自訂優先
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let target = HoleTarget::Solid(solid_id);
        let auto = doc
            .add_hole_spec(
                "M6 自動".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let auto_spec = doc.hole_spec(&auto).unwrap().clone();
        assert_eq!(auto_spec.max_turns, None, "預設自動");
        assert_eq!(auto_spec.effective_max_turns(Some(100.0), 1.0), 100.0);
        assert_eq!(
            auto_spec.effective_max_turns(None, 1.0),
            FALLBACK_THREAD_TURNS
        );

        // 自訂上限生效：實際圈數 = min(需要, 上限)，其餘底孔補切
        let capped = doc
            .add_hole_spec(
                "M6 上限10".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                Some(10.0),
            )
            .unwrap();
        assert_eq!(
            doc.hole_spec(&capped)
                .unwrap()
                .effective_max_turns(Some(100.0), 1.0),
            10.0
        );
        doc.add_hole_target(
            &target,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &capped,
            Some(HoleDepth::Blind(200.0)),
        )
        .unwrap();
        let flat = doc.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("boolean")
        };
        let kinds: Vec<(geom::PrimKind, f64)> = groups[1]
            .iter()
            .map(|op| match &op.geom {
                Geom::Prim { kind, params } => (*kind, params["h"]),
                other => panic!("prim cutter: {other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                (geom::PrimKind::Thread, 10.5),
                (geom::PrimKind::Cylinder, 200.5)
            ],
            "自訂 10 圈＋底孔補到孔底"
        );
        // 上限不合法擋下
        assert!(
            doc.add_hole_spec("壞".into(), 5.0, None, Some(1.0), None, None, Some(0.0))
                .is_err()
        );
        assert!(
            doc.add_hole_spec(
                "壞".into(),
                5.0,
                None,
                Some(1.0),
                None,
                None,
                Some(f64::INFINITY)
            )
            .is_err()
        );

        // 舊檔相容：沒有 max_turns 欄位的規格 JSON 載入為自動；
        // 自訂值存檔往返保留，自動不寫欄位
        let legacy: HoleSpec = serde_json::from_str(
            r#"{"id":"s1","name":"M6","diameter":5.0,"thread":"M6 × 1.0","pitch":1.0}"#,
        )
        .unwrap();
        assert_eq!(legacy.max_turns, None, "舊檔＝自動");
        let auto_json = serde_json::to_string(&legacy).unwrap();
        assert!(
            !auto_json.contains("max_turns"),
            "自動不寫欄位：{auto_json}"
        );
        let custom_json = serde_json::to_string(doc.hole_spec(&capped).unwrap()).unwrap();
        assert!(custom_json.contains("\"max_turns\":10.0"), "{custom_json}");
        let back: HoleSpec = serde_json::from_str(&custom_json).unwrap();
        assert_eq!(back.max_turns, Some(10.0));
    }

    #[test]
    fn old_file_holes_become_threaded_or_stay_tap_drill() {
        // 相容策略：不新增欄位、不升版。舊檔規格有 pitch → 既有孔
        // 載入後自動切真牙型；pitch 未知（舊檔遷移客製）→ 僅底孔。
        let build = |pitch: Option<f64>| {
            let mut doc = Doc::default();
            let solid_id = doc.add_solid(
                Geom::Prim {
                    kind: geom::PrimKind::Box,
                    params: Default::default(),
                },
                Transform::default(),
                "方塊",
                None,
            );
            let spec = doc
                .add_hole_spec(
                    "M6 螺孔".into(),
                    5.0,
                    Some("M6 × 1.0".into()),
                    pitch,
                    Some(6.0),
                    None,
                    None,
                )
                .unwrap();
            doc.add_hole_target(
                &HoleTarget::Solid(solid_id),
                [0.0, 0.0, 10.0],
                [0.0, 0.0, 1.0],
                &spec,
                None,
            )
            .unwrap();
            let json = doc.to_project_json().unwrap();
            assert!(json.contains("\"version\":8"), "不升版：{json}");
            let mut back = Doc::default();
            back.load_data(Doc::parse_project_json(&json).unwrap());
            let flat = back.flatten(false);
            let Geom::Bool { groups, .. } = &*flat[0].geom else {
                panic!("boolean")
            };
            groups[1]
                .iter()
                .map(|op| match &op.geom {
                    Geom::Prim { kind, .. } => *kind,
                    other => panic!("prim cutter: {other:?}"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            build(Some(1.0)),
            vec![geom::PrimKind::Thread],
            "有螺距的舊孔變真牙"
        );
        assert_eq!(
            build(None),
            vec![geom::PrimKind::Cylinder],
            "螺距未知的舊孔僅底孔"
        );
    }

    #[test]
    fn solid_hole_roundtrip_version_8_and_old_file_defaults() {
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let target = HoleTarget::Solid(solid_id.clone());
        doc.add_hole_target(
            &target,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Blind(6.0)),
        )
        .unwrap();
        // 一般實體螺孔是舊版認不得的欄位，含它必須寫版本 8
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":8"), "{json}");
        assert!(
            json.contains("\"depth_override\":{\"blind\":6.0}"),
            "{json}"
        );
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        let holes = back.holes_for_target(&target).unwrap();
        assert_eq!(holes.len(), 1);
        assert_eq!(holes[0].depth_override, Some(HoleDepth::Blind(6.0)));
        assert_eq!(back.hole_spec_ref_count(&spec), 1);
        // 未來版（12）明確拒絕
        let future = json.replace("\"version\":8", "\"version\":12");
        assert!(Doc::parse_project_json(&future).is_err());

        // 舊檔（實體沒有 holes 欄位）照常開啟、孔清單為空、版本不升
        let mut plain = Doc::default();
        let plain_id = plain.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let json = plain.to_project_json().unwrap();
        assert!(json.contains("\"version\":2"), "{json}");
        assert!(!json.contains("\"holes\""), "空孔清單不寫入：{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert!(
            back.holes_for_target(&HoleTarget::Solid(plain_id))
                .unwrap()
                .is_empty()
        );

        // 舊檔的 Instance 孔沒有 depth_override：用規格深度、版本維持 6
        let (mut doc, id) = doc_with_assembly();
        let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
        let spec = doc
            .add_hole_spec("孔 A".into(), 6.0, None, None, Some(9.0), None, None)
            .unwrap();
        doc.add_hole(
            Some(&id),
            &inst_id,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
        )
        .unwrap();
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":6"), "{json}");
        assert!(!json.contains("depth_override"), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        let hole = &back.holes_for(Some(&id), &inst_id).unwrap()[0];
        assert_eq!(hole.depth_override, None);
        assert_eq!(
            hole.effective_depth(back.hole_spec(&spec).unwrap()),
            Some(9.0)
        );
    }

    #[test]
    fn make_part_keeps_solid_holes_for_new_instances() {
        // 實體打好螺孔再變零件：原實體轉 Instance 保留孔，模板存一份，
        // 之後新增的 Instance 繼承（換新 id）；在 Instance 上另外打的
        // 孔是 instance-local，不被下一個新 Instance 繼承
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let target = HoleTarget::Solid(solid_id.clone());
        doc.add_hole_target(
            &target,
            [-5.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Through),
        )
        .unwrap();
        doc.add_hole_target(
            &target,
            [5.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Blind(4.0)),
        )
        .unwrap();
        let orig_ids: Vec<String> = doc
            .holes_for_target(&target)
            .unwrap()
            .iter()
            .map(|h| h.id.clone())
            .collect();

        let (part_id, created) = doc
            .add_part_from_solid(
                &solid_id,
                "多孔零件",
                "ISO-10303-21;".into(),
                "hash-holes".into(),
                "多孔零件.step".into(),
            )
            .unwrap();
        assert!(created);
        assert_eq!(
            doc.part(&part_id).unwrap().holes.len(),
            2,
            "模板要存變零件當下的螺孔"
        );
        // 原實體就地轉 Instance，孔保留（id 不變）
        let orig = doc
            .holes_for_target(&HoleTarget::Instance {
                assembly_id: None,
                instance_id: solid_id.clone(),
            })
            .unwrap();
        assert_eq!(
            orig.iter().map(|h| h.id.clone()).collect::<Vec<_>>(),
            orig_ids
        );

        // 新 Instance 繼承模板兩孔（位置／深度相同、id 換新）
        let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
        let holes = doc.holes_for(None, &node_id).unwrap();
        assert_eq!(holes.len(), 2);
        assert!(
            holes.iter().all(|h| !orig_ids.contains(&h.id)),
            "繼承的孔要換新 id"
        );
        assert_eq!(holes[0].depth_override, Some(HoleDepth::Through));
        assert_eq!(holes[1].depth_override, Some(HoleDepth::Blind(4.0)));
        // 引用數含模板：模板 2＋原 Instance 2＋新 Instance 2
        assert_eq!(doc.hole_spec_ref_count(&spec), 6);
        assert_eq!(doc.delete_hole_spec(&spec), Err(6));

        // 在新 Instance 上另外打一顆，下一個新 Instance 只繼承模板兩顆
        doc.add_hole(None, &node_id, [0.0, 0.0, 10.0], [0.0, 0.0, 1.0], &spec)
            .unwrap();
        let node2 = doc.add_instance(&part_id, Transform::default()).unwrap();
        assert_eq!(
            doc.holes_for(None, &node2).unwrap().len(),
            2,
            "instance-local 孔不進模板"
        );

        // 全檔案批次換規格含模板：之後新增的 Instance 繼承到的也是新規格
        let spec_b = doc
            .add_hole_spec("孔 B".into(), 4.0, None, None, None, None, None)
            .unwrap();
        let changed = doc.replace_hole_spec(&spec, &spec_b, None).unwrap();
        assert_eq!(changed, doc.hole_spec_ref_count(&spec_b));
        assert_eq!(doc.hole_spec_ref_count(&spec), 0);
        let node3 = doc.add_instance(&part_id, Transform::default()).unwrap();
        assert!(
            doc.holes_for(None, &node3)
                .unwrap()
                .iter()
                .all(|h| h.spec_id == spec_b)
        );

        // 存檔往返（版本 8）後模板還在，新 Instance 一樣繼承
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":8"), "{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        assert_eq!(back.part(&part_id).unwrap().holes.len(), 2);
        let node4 = back.add_instance(&part_id, Transform::default()).unwrap();
        assert_eq!(back.holes_for(None, &node4).unwrap().len(), 2);
    }

    #[test]
    fn duplicate_solid_reids_holes_and_load_dedupes_solid_hole_ids() {
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let spec = doc
            .add_hole_spec("孔 A".into(), 6.0, None, None, None, None, None)
            .unwrap();
        let target = HoleTarget::Solid(solid_id.clone());
        doc.add_hole_target(
            &target,
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            Some(HoleDepth::Blind(3.0)),
        )
        .unwrap();
        let orig_id = doc.holes_for_target(&target).unwrap()[0].id.clone();

        // 複製實體：副本的孔換新 id，規格引用保留
        let clip = doc.copy_nodes(std::slice::from_ref(&solid_id));
        let pasted = doc.paste(&clip, [20.0, 0.0, 0.0]);
        let copy_holes = doc
            .holes_for_target(&HoleTarget::Solid(pasted[0].clone()))
            .unwrap();
        assert_eq!(copy_holes.len(), 1);
        assert_ne!(copy_holes[0].id, orig_id);
        assert_eq!(copy_holes[0].spec_id, spec);
        assert_eq!(doc.hole_spec_ref_count(&spec), 2);

        // 載入時實體孔 id 重複／空白換新號（比照 Instance 孔）
        let mut data = doc.to_data();
        if let SceneNode::Solid(sol) = &mut data.nodes[0] {
            sol.holes[0].id = "hole_dup".into();
        }
        if let SceneNode::Solid(sol) = &mut data.nodes[1] {
            sol.holes[0].id = "hole_dup".into();
        }
        let mut back = Doc::default();
        let fixed = back.load_data(data);
        assert!(fixed >= 1, "重複孔 id 要換號");
        let a = back.holes_for_target(&target).unwrap()[0].id.clone();
        let b = back
            .holes_for_target(&HoleTarget::Solid(pasted[0].clone()))
            .unwrap()[0]
            .id
            .clone();
        assert_ne!(a, b);
    }
}
