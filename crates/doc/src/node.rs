//! 場景節點型別（Solid/Group/Sketch/Assembly/SceneNode）、攤平型別，
//! 以及 Doc 的命名、查詢與新增節點方法。
use crate::face_link::{FaceLink, RegionFill};
use crate::mark::Mark;
use geom::{BoolOp, Geom, MaterialSpec, SketchEntity, Transform, Vec2, Vec3};
use geom::sketch_constraints::SketchConstraint;
use glam::DMat4;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::{DEFAULT_COLOR, new_id, t_to_mat, HoleFeature, SharedHoleFeature, InstanceNode, Doc};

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
pub(crate) const NODE_AUTO_KEYS: &[&str] = &[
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
    "panel.node.wall",
    "panel.node.slab",
    "panel.node.door",
    "panel.node.window",
];

/// 布林結果的翻譯 key（與 `BoolOp::display_name` 的中文對應）。
pub(crate) fn bool_name_key(op: BoolOp) -> &'static str {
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
    #[serde(default, skip_serializing_if = "crate::mark::Mark::is_empty")]
    pub mark: crate::mark::Mark,
    pub t: Transform,
    pub geom: Geom,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mat: Option<MaterialSpec>,
    /// 個別的面自己的材質。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paints: Vec<geom::FacePaint>,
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
    /// 在人物裡怎麼跟著骨架動（骨架在群組的 `rig`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<geom::figure::Skin>,
    /// 自訂屬性（見 props.rs）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<crate::props::Prop>,
    /// 牆、樓板的參數；形狀被別的工具改過之後不再使用（見 `Doc::live_build`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<geom::build::Build>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupNode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoName>,
    #[serde(default, skip_serializing_if = "crate::mark::Mark::is_empty")]
    pub mark: crate::mark::Mark,
    pub t: Transform,
    pub children: Vec<SceneNode>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// 有值的群組是人物，指向 `Doc::rigs`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// 有值的群組是門窗。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<geom::build::Opening>,
    /// 自訂屬性（見 props.rs）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<crate::props::Prop>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchNode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoName>,
    #[serde(default, skip_serializing_if = "crate::mark::Mark::is_empty")]
    pub mark: crate::mark::Mark,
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
    /// 線條會不會在交點互相切開成幾塊。以前的檔案沒有這個欄位（false），形狀照舊。
    #[serde(default, skip_serializing_if = "is_false")]
    pub split: bool,
    /// 貼在 `host_id` 的哪一面，面的輪廓是這張草圖的邊界。
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "onFace")]
    pub on_face: Option<FaceLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<RegionFill>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}

pub(crate) fn is_zero(v: &f64) -> bool {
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
    #[serde(default, skip_serializing_if = "crate::mark::Mark::is_empty")]
    pub mark: crate::mark::Mark,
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
    /// 自訂屬性（見 props.rs）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<crate::props::Prop>,
}


// 節點樹的單一 enum：serde 以 kind 標籤區分，.d123 格式就長這樣；
// 新增節點種類＝新 variant＋舊檔相容處理，不另開平行樹。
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

    pub(crate) fn set_id(&mut self, id: String) {
        match self {
            Self::Solid(s) => s.id = id,
            Self::Group(g) => g.id = id,
            Self::Sketch(sk) => sk.id = id,
            Self::Assembly(a) => a.id = id,
            Self::Instance(i) => i.id = id,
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

    /// 看不看得到：自己隱藏，或標記關掉了。
    pub fn hidden(&self) -> bool {
        self.mark().off || self.hidden_itself()
    }

    /// 只看物件自己的隱藏，不管標記。
    pub fn hidden_itself(&self) -> bool {
        match self {
            Self::Solid(s) => s.hidden,
            Self::Group(g) => g.hidden,
            Self::Sketch(sk) => sk.hidden,
            Self::Assembly(a) => a.hidden,
            Self::Instance(i) => i.hidden,
        }
    }

    pub fn mark(&self) -> &Mark {
        match self {
            Self::Solid(s) => &s.mark,
            Self::Group(g) => &g.mark,
            Self::Sketch(sk) => &sk.mark,
            Self::Assembly(a) => &a.mark,
            Self::Instance(i) => &i.mark,
        }
    }

    pub(crate) fn mark_mut(&mut self) -> &mut Mark {
        match self {
            Self::Solid(s) => &mut s.mark,
            Self::Group(g) => &mut g.mark,
            Self::Sketch(sk) => &mut sk.mark,
            Self::Assembly(a) => &mut a.mark,
            Self::Instance(i) => &mut i.mark,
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
    pub paints: &'a [geom::FacePaint],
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


// Doc 方法依領域分 impl 區塊散在各檔：這裡是命名、查詢、新增節點；
// 零件庫在 library.rs、孔在 hole_ops.rs、編輯在 edit.rs、
// 攤平在 flatten.rs、存讀檔在 serde_io.rs。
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
            build: None,
            mark: Default::default(),
            id: id.clone(),
            name,
            auto,
            t,
            geom,
            color: color.unwrap_or(DEFAULT_COLOR).to_owned(),
            mat: None,
            paints: Vec::new(),
            hidden: false,
            holes: Vec::new(),
            shared_holes: Vec::new(),
            skin: None,
            props: Vec::new(),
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
            mark: Default::default(),
            id: id.clone(),
            name,
            auto,
            t,
            entities,
            constraints: Vec::new(),
            face_contours: None,
            host_id,
            split: false,
            on_face: None,
            fills: Vec::new(),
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
            mark: Default::default(),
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
            props: Vec::new(),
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

}
