//! L4 中央指令註冊表與工作階段（Everything is a Command）。
//! 所有建模修改一律經由 Command 執行並記錄 Undo/Redo，支援 GUI、CLI 與未來的無頭／AI 驅動。
//! 測試獨立成 `tests.rs`（佔原檔一半以上）：先搬走，後續 exec 拆分
//! 的 diff 才只剩本體搬移、可逐行核對。lib 本體仍待下一批拆分。
use doc::annot::AnnotationKind;
use doc::pattern::Pattern;
use doc::{
    AssemblyInstance, AssemblyProto, Doc, History, HoleCountersink, HoleDepth, HoleTarget,
    SceneNode, SharedHoleTarget, mat_to_t, snap_face_to_face,
};
use geom::align::{AlignHandle, align_deltas};
use geom::face_prim::FacePrimKind;
use geom::material::normalize_hex;
use geom::sketch::sorted_unique_u32;
use geom::{
    Axis3D, BBox, BoolOp, CustomMaterial, EndPoint, Geom, MaterialSpec, PointRef, PrimKind,
    ProfileRef, SketchConstraint, SketchEntity, StepAssembly, StepImport, StoredTexture, Transform,
    Vec2, Vec3, geom_key, hash_text,
};
use glam::{DMat4, DQuat, DVec3};
use kernel_api::GeometryKernel;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FeatureBoolMode {
    Auto,
    New,
    Union,
    Cut,
    Common,
}

impl FeatureBoolMode {
    pub fn resolve(self, dist: f64, has_host: bool) -> Option<BoolOp> {
        match self {
            Self::Auto => {
                if !has_host {
                    None
                } else if dist < 0.0 {
                    Some(BoolOp::Cut)
                } else {
                    Some(BoolOp::Union)
                }
            }
            Self::New => None,
            Self::Union => Some(BoolOp::Union),
            Self::Cut => Some(BoolOp::Cut),
            Self::Common => Some(BoolOp::Common),
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "自動",
            Self::New => "新建實體",
            Self::Union => "聯集",
            Self::Cut => "差集",
            Self::Common => "交集",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShellDir {
    In,
    Out,
    Both,
}

impl ShellDir {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::Both => "both",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::In => "向內",
            Self::Out => "向外",
            Self::Both => "兩側",
        }
    }
}

/// 批次換孔規格的範圍：全檔案，或只改單一宿主（一般實體／
/// Instance／組裝實例）內的孔。`Instance` 是舊寫法，保留相容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoleSpecScope {
    All,
    Target(HoleTarget),
    Instance {
        assembly_id: Option<String>,
        instance_id: String,
    },
}

impl HoleSpecScope {
    /// 範圍換成宿主（`All` 回 `None`）。
    fn target(&self) -> Option<HoleTarget> {
        match self {
            Self::All => None,
            Self::Target(target) => Some(target.clone()),
            Self::Instance {
                assembly_id,
                instance_id,
            } => Some(HoleTarget::Instance {
                assembly_id: assembly_id.clone(),
                instance_id: instance_id.clone(),
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Command {
    NewDoc,
    AddPrim {
        kind: PrimKind,
        params: BTreeMap<String, f64>,
        t: Transform,
    },
    AddMesh {
        data: String,
        hash: String,
        name: String,
    },
    /// 網格造型（0.38.0 簡化／抽殼／倒角／細分）結果寫回同一物件，
    /// 保留名稱／顏色／材質／變換，單筆 Undo。UV 與孔特徵因拓撲改變清除。
    ReplaceMesh {
        id: String,
        data: String,
        hash: String,
    },
    /// 批次匯入 GLB（0.29.0）：每 primitive 一網格物件＋自訂材質/貼圖
    /// 定義，整批單筆 Undo、選取全部新物件。
    ImportGlb {
        import: geom::glb::GlbImport,
    },
    ImportStepSingle {
        data: String,
        hash: String,
        name: String,
        color: Option<String>,
    },
    ImportStepAssembly {
        data: String,
        hash: String,
        name: String,
        asm: StepAssembly,
    },
    /// 匯入 STEP 組裝成 Assembly 節點（V0.19）：STEP 資料只存一份、實例共用原型，單筆 Undo。
    ImportAssembly {
        data: String,
        hash: String,
        name: String,
        path: Option<String>,
        asm: StepAssembly,
    },
    /// 以新 STEP 內容重新匯入既有組裝節點（保留節點與同 index+proto 實例的狀態），單筆 Undo。
    ReimportAssembly {
        id: String,
        data: String,
        hash: String,
        name: String,
        path: Option<String>,
        asm: StepAssembly,
    },
    /// 隱藏／顯示單一組裝實例，單筆 Undo。
    SetInstanceHidden {
        assembly_id: String,
        instance_id: String,
        hidden: bool,
    },
    /// 設定爆炸百分比（V0.19 階段 3）：0 = 歸位。滑桿拖動中只預覽，
    /// 放開才送這個指令，所以整段拖動只記一筆 Undo。
    SetExplode {
        percent: f64,
    },
    /// 設定爆炸對象與百分比（0.24.1）：選取兩個以上一般物件（實體、草圖、群組）
    /// 也能爆炸。`ids` 只留頂層實體／草圖／群組，單筆 Undo；沒有任何變化不記歷程。
    SetExplodeObjects {
        ids: Vec<String>,
        percent: f64,
    },
    /// 設定單一實例的爆炸方向／距離覆寫（皆 `None` = 恢復預設），單筆 Undo。
    /// `assembly_id` 為 `None` 時 `instance_id` 指 Instance 節點。
    SetExplodeOverride {
        assembly_id: Option<String>,
        instance_id: String,
        dir: Option<Vec3>,
        dist: Option<f64>,
    },
    /// 新增或取代動畫段落（0.32.0）：停止錄製、編輯動作、反向、複製都整理成
    /// 完整段落後送這個指令，單筆 Undo。不改模型位置。
    UpsertAnimClip {
        clip: geom::anim::AnimClip,
    },
    /// 設定單一組裝實例在組裝中的擺放矩陣（0.32.0，動畫錄製移動單一零件），單筆 Undo。
    SetInstanceMatrix {
        assembly_id: String,
        instance_id: String,
        matrix: [f64; 16],
    },
    /// 刪除動畫段落，單筆 Undo。
    DeleteAnimClip {
        id: String,
    },
    /// 調整動畫段落順序（`index` 超出範圍時放到最後），單筆 Undo。
    MoveAnimClip {
        id: String,
        index: usize,
    },
    /// 把段落在時間 `t` 的姿態寫回模型位置（「設為目前位置」），單筆 Undo。
    ApplyAnimPose {
        clip_id: String,
        t: f64,
    },
    /// 取代整份剛體物理設定（0.35.0）：角色、關節、限位、馬達一次寫入，
    /// 單筆 Undo。不改模型位置；驗證失敗文件不變。
    SetPhysics {
        setup: geom::physics::PhysicsSetup,
    },
    /// 把組裝的一個原型納入零件庫（V0.19 階段 2）：同來源同原型的實例全部連結，單筆 Undo。
    AddPartToLibrary {
        assembly_id: String,
        proto_id: u32,
        name: String,
    },
    /// 把自己畫的一般實體納入零件庫：幾何已由呼叫端（UI 背景 worker／CLI）
    /// 匯出成 STEP 並解析回 `asm` 驗證（必須是單一實體、單一原型、擺放為
    /// 單位矩陣，否則轉換會遺失幾何或位置）；原 Solid 節點就地轉成
    /// Instance（id／擺放／隱藏保留），整批單筆 Undo。參數化定義不保留。
    AddSolidToLibrary {
        solid_id: String,
        name: String,
        data: String,
        hash: String,
        source_name: String,
        asm: StepAssembly,
    },
    /// 改零件庫零件的顯示名稱，單筆 Undo。
    RenamePart {
        part_id: String,
        name: String,
    },
    /// 設定零件預設顏色（`None` 清除）；未覆寫顏色的 Instance 跟著變，單筆 Undo。
    SetPartColor {
        part_id: String,
        color: Option<String>,
    },
    /// 刪除零件庫零件；仍被 Instance 引用時擋下，單筆 Undo。
    DeletePart {
        part_id: String,
    },
    /// 從零件庫加入一個 Instance 節點，單筆 Undo。
    AddInstance {
        part_id: String,
        t: Transform,
    },
    /// 以新 STEP 內容重新匯入零件庫零件的幾何：全部連結 Instance 一起更新，單筆 Undo。
    /// `name`／`path` 是來源 STEP 檔名與路徑，`proto_id` 是新檔中要用的原型編號。
    ReimportPart {
        part_id: String,
        data: String,
        hash: String,
        name: String,
        path: Option<String>,
        proto_id: u32,
        asm: StepAssembly,
    },
    /// 進入零件編輯：把零件幾何打開成一般實體的獨立編輯場景（原文件、
    /// 歷程、選取先收起來），智慧縮放／布林／特徵等一般實體工具都能用；
    /// 共用孔／螺紋孔也能用（場景種入原文件的孔規格／共用孔定義與
    /// 零件模板孔，見 `BeginPartEdit` 處理）。本身不改原文件、不記
    /// Undo；完成走 `SavePartEdit`、放棄走 `CancelPartEdit`。
    BeginPartEdit {
        part_id: String,
    },
    /// 完成零件編輯：編輯後幾何已由呼叫端（UI 背景 worker）匯出成 STEP
    /// 並解析回 `asm` 驗證（必須是單一實體、單一原型、擺放為單位矩陣，
    /// 擺放已烘進幾何）；存回零件庫條目，全部連結的 Instance 一起更新，
    /// 編輯場景打的共用孔／螺孔同步回零件模板與全部連結零件、新規格／
    /// 新共用孔定義合併回原文件，整批單筆 Undo。驗證失敗時留在編輯
    /// 場景、原文件不動。
    SavePartEdit {
        data: String,
        hash: String,
        asm: StepAssembly,
    },
    /// 取消零件編輯：丟掉編輯場景，回到進入編輯前的文件狀態，不記 Undo。
    CancelPartEdit,
    /// 新增命名螺紋孔規格（V0.21 螺紋專用）：`diameter` 是攻牙底孔徑，
    /// `thread` 是螺紋標示、`pitch` 是螺距（客製規格自填，內建規格
    /// 由 UI／CLI 帶入預設值）。`max_turns` 是牙型圈數上限，
    /// `None`＝自動（依需要牙長÷螺距算建議圈數）。`profile`
    /// 是牙型（三角／梯形，與實體螺紋對齊；`None` 依標示推導）、
    /// `left_hand` 左旋。單筆 Undo。
    AddHoleSpec {
        name: String,
        diameter: f64,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<HoleCountersink>,
        max_turns: Option<f64>,
        profile: Option<doc::ThreadProfile>,
        left_hand: bool,
    },
    /// 編輯命名螺紋孔規格內容：全部引用它的孔一起變，單筆 Undo。
    UpdateHoleSpec {
        spec_id: String,
        name: String,
        diameter: f64,
        thread: Option<String>,
        pitch: Option<f64>,
        depth: Option<f64>,
        countersink: Option<HoleCountersink>,
        max_turns: Option<f64>,
        profile: Option<doc::ThreadProfile>,
        left_hand: bool,
    },
    /// 刪除共用孔規格；仍被孔引用時擋下並提示引用數，單筆 Undo。
    DeleteHoleSpec {
        spec_id: String,
    },
    /// 在宿主（一般實體／Instance／組裝實例）上打螺孔（host-local，
    /// 一般實體不必先變零件）。位置／方向是宿主局部座標，方向是
    /// 打孔面外法線。`depth_override` 是這顆孔自己的深度選擇
    /// （打孔當下選貫穿／盲孔，預設帶規格值）；`None` 用規格深度。
    /// 單筆 Undo。
    AddHole {
        target: HoleTarget,
        position: Vec3,
        direction: Vec3,
        spec_id: String,
        depth_override: Option<HoleDepth>,
    },
    /// 刪除宿主上的一顆螺孔，單筆 Undo。
    DeleteHole {
        target: HoleTarget,
        hole_id: String,
    },
    /// 只改一顆孔引用的規格（深度覆寫保留），單筆 Undo。
    SetHoleSpec {
        target: HoleTarget,
        hole_id: String,
        spec_id: String,
    },
    /// 批次把引用 `from_spec_id` 的孔改指 `to_spec_id`（全檔案或單一
    /// 宿主），整批單筆 Undo。
    ReplaceHoleSpec {
        from_spec_id: String,
        to_spec_id: String,
        scope: HoleSpecScope,
    },
    /// 擷取共用孔（V0.21 草圖外型）：`node_id` 是已用草圖擠出差集挖孔的
    /// 一般實體（擷取最近一次差集擠出的 profile，原孔改記為連結的已挖洞）
    /// 或一張草圖（擷取圖元＋約束，不產生已挖洞）。單筆 Undo。
    CaptureSharedHole {
        node_id: String,
        name: String,
    },
    /// 改共用孔名稱，單筆 Undo。
    RenameSharedHole {
        shared_id: String,
        name: String,
    },
    /// 刪除共用孔定義；仍被已挖洞引用時擋下並提示引用數，單筆 Undo。
    DeleteSharedHole {
        shared_id: String,
    },
    /// 用共用孔外型在宿主（一般實體／Instance／組裝實例）上挖洞：
    /// 位置／方向／面內基準是宿主局部座標，草圖原點對到位置；
    /// `depth=None` 貫穿、`Some` 盲孔（每次挖時選）。單筆 Undo。
    ApplySharedHole {
        target: SharedHoleTarget,
        shared_id: String,
        position: Vec3,
        direction: Vec3,
        x_dir: Vec3,
        depth: Option<f64>,
    },
    /// 刪除宿主上的一個共用孔已挖洞，單筆 Undo。
    DeleteSharedHoleUse {
        target: SharedHoleTarget,
        hole_id: String,
    },
    /// 直接換共用孔草圖外型（CLI 編輯）：全部已挖洞一起重挖，單筆 Undo。
    UpdateSharedHole {
        shared_id: String,
        entities: Vec<SketchEntity>,
        constraints: Vec<SketchConstraint>,
    },
    /// 進入共用孔草圖編輯：把定義外型打開成一張草圖的獨立編輯場景
    /// （沿用草圖編輯器；原文件、歷程、選取先收起來）。本身不改原
    /// 文件、不記 Undo；完成走 `SaveSharedHoleEdit`、放棄走
    /// `CancelSharedHoleEdit`。選取會指向編輯場景的草圖 id。
    BeginSharedHoleEdit {
        shared_id: String,
    },
    /// 完成共用孔草圖編輯：把草圖圖元＋約束存回定義，全部已挖洞
    /// 一起重挖，整批單筆 Undo。外型不正確時留在編輯場景、原文件不動。
    SaveSharedHoleEdit,
    /// 取消共用孔草圖編輯：丟掉編輯場景，回到進入編輯前的文件狀態。
    CancelSharedHoleEdit,
    /// 匯入舊版 123D Design 檔的所有零件，整批為單筆 Undo。
    Import123dx {
        file: String,
        parts: Vec<StepImport>,
    },
    Translate {
        ids: Vec<String>,
        delta: Vec3,
    },
    Rotate {
        ids: Vec<String>,
        axis: Vec3,
        angle_deg: f64,
        pivot: Vec3,
    },
    Scale {
        ids: Vec<String>,
        factor: Vec3,
        pivot: Option<Vec3>,
    },
    SetTransform {
        id: String,
        t: Transform,
    },
    /// 網格轉實體：以轉換好的 STEP 實體取代網格物件，整批為單筆 Undo。
    ConvertMeshes {
        items: Vec<(String, Geom)>,
    },
    /// 智慧縮放：最上層物體在自身座標（不含縮放）中套用逐軸倍率與位移。
    SmartScale {
        id: String,
        factor: Vec3,
        offset: Vec3,
    },
    /// 草圖智慧縮放（v0.21.1）：倍率＋位移烘進圖元與約束尺寸，
    /// 草圖平面位置／方向不變，單筆 Undo。
    SketchSmartScale {
        id: String,
        factor: Vec2,
        offset: Vec2,
    },
    /// 依各最上層物體的世界外框沿單一軸對齊。
    Align {
        items: Vec<(String, BBox)>,
        handle: AlignHandle,
    },
    /// 面貼齊：移動最上層物體 `id`，讓來源面貼到目標面上（點與外法向皆為世界座標）。
    SnapFace {
        id: String,
        from_point: Vec3,
        from_normal: Vec3,
        to_point: Vec3,
        to_normal: Vec3,
    },
    SetPrimParams {
        id: String,
        params: BTreeMap<String, f64>,
    },
    SetColor {
        ids: Vec<String>,
        color: String,
    },
    SetMaterial {
        ids: Vec<String>,
        mat: MaterialSpec,
        color: Option<String>,
    },
    /// 刪除自訂材質定義（0.29.0）；仍被實體引用時擋下，單筆 Undo。
    DeleteCustomMaterial {
        id: String,
    },
    /// 新增／更新自訂材質定義（0.3 階段 C：內建貼圖套用、自訂貼圖
    /// 上傳、數值編輯）；`textures` 為新增的保留貼圖本體，
    /// `apply_ids` 非空時同時套用到這些物體，整批單筆 Undo。
    /// 改定義即連結更新全部已套用物體。
    UpsertCustomMaterial {
        material: CustomMaterial,
        textures: Vec<StoredTexture>,
        apply_ids: Vec<String>,
    },
    SetHidden {
        ids: Vec<String>,
        hidden: bool,
    },
    ShowAll,
    Rename {
        id: String,
        name: String,
    },
    Delete {
        ids: Vec<String>,
    },
    Group {
        ids: Vec<String>,
    },
    /// 複製到剪貼簿（不改模型、不記歷程）。
    Copy {
        ids: Vec<String>,
    },
    /// 貼上剪貼簿；第 n 次貼上沿 X、Y 位移 10n mm。
    Paste,
    /// 再製＝複製後立即貼上，單筆 Undo。
    Duplicate {
        ids: Vec<String>,
    },
    /// 陣列／鏡射選取的最上層物體，單筆 Undo。
    Pattern {
        ids: Vec<String>,
        pattern: Pattern,
    },
    Ungroup {
        id: String,
    },
    CommitBooleanMesh {
        op: BoolOp,
        ids: Vec<String>,
        t: Transform,
        geom: Geom,
        color: String,
    },
    AddSketch {
        t: Transform,
        host_id: Option<String>,
        name: Option<String>,
        entities: Vec<SketchEntity>,
    },
    /// 放置基本平面：以尺寸產生封閉輪廓的草圖。
    AddFacePrim {
        kind: FacePrimKind,
        params: BTreeMap<String, f64>,
        t: Transform,
        host_id: Option<String>,
    },
    SetSketchEntities {
        id: String,
        entities: Vec<SketchEntity>,
    },
    /// 2D 草圖約束（v0.18）：新增一條約束。寫入前先在副本上試解，衝突就不寫入。
    AddConstraint {
        sketch_id: String,
        constraint: SketchConstraint,
    },
    /// 2D 草圖約束（v0.18）：刪除一條約束（手動刪，或點自動約束旁的小圖示）。
    RemoveConstraint {
        sketch_id: String,
        constraint_id: String,
    },
    /// 2D 草圖約束（v0.18）：改驅動尺寸的值（Distance／Angle／Radius；Angle 用弧度）。
    UpdateDimension {
        sketch_id: String,
        constraint_id: String,
        value: f64,
    },
    /// 2D 草圖邊長拉伸：沿邊方向把 `moving` 那端移到新邊長、另一端固定，
    /// 連接圖元與約束即時求解；邊上有啟用的 Distance 尺寸約束時同步改值。
    /// 單筆 Undo（圖元＋約束一起還原）。
    StretchSketchEdge {
        sketch_id: String,
        entity_id: String,
        length: f64,
        moving: EndPoint,
    },
    /// 2D 草圖端點移動：把端點移到指定位置並即時求解（連接圖元跟著）。
    /// 單筆 Undo。
    MoveSketchPoint {
        sketch_id: String,
        point: PointRef,
        to: Vec2,
    },
    /// 2D 草圖約束：啟用／停用單一約束。停用不刪定義、不動圖元；
    /// 重新啟用時先在副本上試解，收斂才寫入（圖元可能被拉回約束狀態）。
    SetConstraintEnabled {
        sketch_id: String,
        constraint_id: String,
        enabled: bool,
    },
    /// 2D 草圖約束（v0.24）：尺寸在「驅動」與「參考（只顯示，不驅動）」之間切換。
    /// 改回驅動時，值設成目前量到的值（圖形不動）；已被其他約束決定的尺寸不能改回驅動。
    SetConstraintReference {
        sketch_id: String,
        constraint_id: String,
        reference: bool,
    },
    /// 2D 草圖約束（v0.24）：過度約束時「改用新的」——先停用 `disable` 那幾條，再加 `constraint`。
    /// 單筆 Undo。
    AddConstraintReplacing {
        sketch_id: String,
        constraint: SketchConstraint,
        disable: Vec<String>,
    },
    /// 匯入 2D 向量檔成草圖；`contours` 有值時為可直接拉伸的「2D 面」。單筆 Undo。
    Import2d {
        name: String,
        entities: Vec<SketchEntity>,
        contours: Option<Vec<Vec<Vec2>>>,
    },
    /// 「2D 面」轉為一般可編輯草圖。
    FaceToSketch {
        id: String,
    },
    ExtrudeSketch {
        sketch_id: String,
        point: Vec2,
        dist: f64,
        draft: f64,
        mode: FeatureBoolMode,
    },
    RevolveSketch {
        sketch_id: String,
        point: Vec2,
        axis: Axis3D,
        angle_deg: f64,
        mode: FeatureBoolMode,
    },
    TextExtrude {
        contours: Vec<Vec<Vec2>>,
        t: Transform,
        dist: f64,
        embed: Option<f64>,
        host_id: Option<String>,
        mode: FeatureBoolMode,
    },
    FaceExtrude {
        id: String,
        face: u32,
        dist: f64,
        draft: f64,
        mode: FeatureBoolMode,
    },
    Fillet {
        id: String,
        edges: Vec<u32>,
        r: f64,
    },
    Chamfer {
        id: String,
        edges: Vec<u32>,
        d: f64,
    },
    Shell {
        id: String,
        faces: Vec<u32>,
        t: f64,
        dir: ShellDir,
    },
    /// 微調邊緣／端點：`edges` 是實體局部拓撲邊編號（移動其全部端點），
    /// `points` 是要移動的頂點（實體局部座標，須與幾何頂點重合），
    /// `delta` 是實體局部座標位移。世界座標的選取／輸入須由呼叫端先換算。
    EdgeTweak {
        id: String,
        edges: Vec<u32>,
        points: Vec<Vec3>,
        delta: Vec3,
    },
    /// 新增 3D 永久標註（世界座標）。
    AddAnnotation {
        kind: AnnotationKind,
    },
    RemoveAnnotation {
        id: String,
    },
    ClearAnnotations,
    /// 建立自由曲面（控制點為世界座標）；`capped` 為真時必須能封口成實體。單筆 Undo。
    AddNurbs {
        surface: geom::nurbs::NurbsSurfaceData,
        capped: bool,
    },
    /// 修改自由曲面的控制點，單筆 Undo。
    SetNurbs {
        id: String,
        surface: geom::nurbs::NurbsSurfaceData,
    },
    Undo,
    Redo,
}

/// 基本形體的自動名稱翻譯 key（與工具列文字同一組 key，切換語系時名稱跟著變）。
/// 真牙型退回底孔／只切前段的提示後綴（以全形分號串在操作訊息後，
/// core_msg 逐句翻譯）；完整切真牙時為空字串。
fn thread_notice_suffix(spec: &doc::HoleSpec, depth: Option<f64>) -> String {
    spec.thread_notice(depth)
        .map(|n| format!("；{n}"))
        .unwrap_or_default()
}

fn prim_name_key(kind: PrimKind) -> &'static str {
    match kind {
        PrimKind::Box => "tool.prim_box.label",
        PrimKind::Sphere => "tool.prim_sphere.label",
        PrimKind::Cylinder => "tool.prim_cylinder.label",
        PrimKind::Cone => "tool.prim_cone.label",
        PrimKind::Torus => "tool.prim_torus.label",
        PrimKind::Wedge => "tool.prim_wedge.label",
        PrimKind::Prism => "tool.prim_prism.label",
        PrimKind::Pyramid => "tool.prim_pyramid.label",
        PrimKind::Hemisphere => "tool.prim_hemisphere.label",
        PrimKind::Thread => "tool.prim_thread.label",
    }
}

/// 平面基本形體的自動名稱翻譯 key。
fn face_name_key(kind: FacePrimKind) -> &'static str {
    match kind {
        FacePrimKind::Rect => "tool.face_rect.label",
        FacePrimKind::Circle => "tool.face_circle.label",
        FacePrimKind::Ellipse => "tool.face_ellipse.label",
        FacePrimKind::Polygon => "tool.face_polygon.label",
    }
}

fn commit_sketch_feature_solid(
    doc: &mut Doc,
    geom: Geom,
    world_t: Transform,
    host_id: Option<&str>,
    mode: FeatureBoolMode,
    dist_for_auto: f64,
    base_name: &str,
    name_key: &str,
) -> Result<(String, Option<BoolOp>), String> {
    let valid_host = host_id.filter(|hid| matches!(doc.get(hid), Some(SceneNode::Solid(_))));
    let eff = mode.resolve(dist_for_auto, valid_host.is_some());
    if let Some(op) = eff {
        let Some(hid) = valid_host else {
            // host 是組裝／零件庫 Instance 時指路，不要只說找不到實體
            let host_is_instance = host_id.is_some_and(|hid| {
                matches!(
                    doc.find(hid),
                    Some(SceneNode::Instance(_) | SceneNode::Assembly(_))
                ) || doc
                    .flatten(true)
                    .iter()
                    .any(|f| f.id == hid && f.instance_id.is_some())
            });
            if host_is_instance {
                return Err("草圖的主體是組裝實例／零件，不能直接套用布林特徵：打螺孔請改用命名螺紋孔規格，改形狀請到零件庫編輯零件幾何".into());
            }
            return Err(format!(
                "沒有可以{}的實體：請把草圖放在實體的面上，或改用「新建實體」",
                op.display_name()
            ));
        };
        let mut tmp = doc.clone();
        let target_color = match tmp.get(hid) {
            Some(SceneNode::Solid(s)) => s.color.clone(),
            _ => doc::DEFAULT_COLOR.to_owned(),
        };
        let nid = tmp.add_solid(geom, world_t, base_name, Some(&target_color));
        let (bool_geom, bool_t, color, mat) = tmp.make_boolean(op, &[hid.to_owned(), nid])?;
        let res_id = doc.commit_boolean(op, &[hid.to_owned()], bool_geom, bool_t, color, mat);
        Ok((res_id, Some(op)))
    } else {
        Ok((
            doc.add_auto_solid(geom, world_t, name_key, base_name, None),
            None,
        ))
    }
}

fn apply_solid_feature(
    doc: &mut Doc,
    id: &str,
    build: impl FnOnce(Geom) -> Result<Geom, String>,
) -> Result<String, String> {
    let base = match doc.find(id) {
        Some(SceneNode::Solid(sol)) => {
            if matches!(sol.geom, Geom::Mesh { .. }) {
                return Err(
                    "網格物件無法直接套用 B-rep 特徵，請先用「修改」→「網格轉實體」".into(),
                );
            }
            sol.geom.clone()
        }
        Some(SceneNode::Instance(_)) | Some(SceneNode::Assembly(_)) => {
            return Err("組裝實例／零件不能直接套用此特徵，請先納入零件庫，再到零件庫編輯零件幾何（全部零件一起更新）".into());
        }
        _ => {
            // 組裝內實例 id 不在節點樹上（flatten 才展開），也要給同樣明確的提示，
            // 不要誤報找不到端點／實體。
            if doc
                .flatten(true)
                .iter()
                .any(|f| f.id == id && f.instance_id.is_some())
            {
                return Err("組裝實例／零件不能直接套用此特徵，請先納入零件庫，再到零件庫編輯零件幾何（全部零件一起更新）".into());
            }
            return Err("找不到可編輯的實體物件".into());
        }
    };
    let next_geom = build(base)?;
    if !doc.replace_geom(id, next_geom) {
        return Err("更新實體特徵失敗".into());
    }
    Ok(id.to_owned())
}

/// 爆炸百分比的狀態訊息（0% 講「歸位」，其餘講百分比）。
fn explode_msg(percent: f64) -> String {
    if percent <= 0.0 {
        "已歸位（爆炸 0%）".into()
    } else {
        format!("爆炸圖 {percent:.0}%")
    }
}

/// 節點本身或其群組子孫是否含組裝／Instance（爆炸時擋對齊／面貼附用）。
fn node_has_explodable(doc: &Doc, id: &str) -> bool {
    fn walk(n: &SceneNode) -> bool {
        match n {
            SceneNode::Assembly(_) | SceneNode::Instance(_) => true,
            SceneNode::Group(g) => g.children.iter().any(walk),
            _ => false,
        }
    }
    doc.explode_ids.iter().any(|e| e == id) || doc.find(id).is_some_and(walk)
}

/// 零件編輯進行中的狀態：編輯場景是 `Session::doc` 本身（只有一顆
/// 一般實體），原文件與其歷程／選取／剪貼簿收在這裡，完成或取消時
/// 原樣還原。所以編輯期間原文件的 Instance、孔、零件庫都不會被動到，
/// 取消不留殘留；存回時才對原文件做一筆可 Undo 的幾何更新。
pub struct PartEditState {
    pub part_id: String,
    pub part_name: String,
    saved_doc: Doc,
    saved_history: History,
    saved_selection: Vec<String>,
    saved_dirty: bool,
    saved_clipboard: Vec<SceneNode>,
    saved_paste_count: u32,
}

/// 共用孔草圖編輯進行中的狀態：編輯場景是 `Session::doc` 本身（只有
/// 一張草圖，圖元＋約束是定義外型的複本），原文件與其歷程／選取／
/// 剪貼簿收在這裡，完成或取消時原樣還原（比照 `PartEditState`）。
pub struct SharedHoleEditState {
    pub shared_id: String,
    pub shared_name: String,
    pub sketch_id: String,
    saved_doc: Doc,
    saved_history: History,
    saved_selection: Vec<String>,
    saved_dirty: bool,
    saved_clipboard: Vec<SceneNode>,
    saved_paste_count: u32,
}

#[derive(Default)]
pub struct Session {
    pub doc: Doc,
    pub history: History,
    pub selection: Vec<String>,
    pub dirty: bool,
    pub clipboard: Vec<SceneNode>,
    /// 目前剪貼簿內容已貼上幾次（決定位移量）。
    paste_count: u32,
    /// 零件編輯進行中時為 `Some`（見 `PartEditState`）。
    pub part_edit: Option<PartEditState>,
    /// 共用孔草圖編輯進行中時為 `Some`（見 `SharedHoleEditState`）。
    pub shared_hole_edit: Option<SharedHoleEditState>,
}

impl Session {
    /// 零件編輯進行中時回傳 `(part_id, 零件名稱)`，否則 `None`。UI 橫幅用。
    pub fn part_editing(&self) -> Option<(&str, &str)> {
        self.part_edit
            .as_ref()
            .map(|e| (e.part_id.as_str(), e.part_name.as_str()))
    }

    /// 結束零件編輯並還原原文件狀態，回傳收起來的編輯狀態。
    /// 呼叫端負責在還原後決定要不要對原文件做更新（存回）或直接丟棄（取消）。
    fn end_part_edit(&mut self) -> Option<PartEditState> {
        let mut state = self.part_edit.take()?;
        self.doc = std::mem::replace(&mut state.saved_doc, Doc::default());
        self.history = std::mem::replace(&mut state.saved_history, History::default());
        self.selection = std::mem::take(&mut state.saved_selection);
        self.dirty = state.saved_dirty;
        self.clipboard = std::mem::take(&mut state.saved_clipboard);
        self.paste_count = state.saved_paste_count;
        Some(state)
    }

    /// 共用孔草圖編輯進行中時回傳 `(shared_id, 共用孔名稱)`，否則 `None`。UI 橫幅用。
    pub fn shared_hole_editing(&self) -> Option<(&str, &str)> {
        self.shared_hole_edit
            .as_ref()
            .map(|e| (e.shared_id.as_str(), e.shared_name.as_str()))
    }

    /// 結束共用孔草圖編輯並還原原文件狀態，回傳收起來的編輯狀態。
    fn end_shared_hole_edit(&mut self) -> Option<SharedHoleEditState> {
        let mut state = self.shared_hole_edit.take()?;
        self.doc = std::mem::replace(&mut state.saved_doc, Doc::default());
        self.history = std::mem::replace(&mut state.saved_history, History::default());
        self.selection = std::mem::take(&mut state.saved_selection);
        self.dirty = state.saved_dirty;
        self.clipboard = std::mem::take(&mut state.saved_clipboard);
        self.paste_count = state.saved_paste_count;
        Some(state)
    }

    fn copy_to_clipboard(&mut self, ids: &[String]) -> Result<usize, String> {
        let nodes = self.doc.copy_nodes(ids);
        if nodes.is_empty() {
            return Err("請先選取要複製的物體".into());
        }
        self.clipboard = nodes;
        self.paste_count = 0;
        Ok(self.clipboard.len())
    }

    fn paste_clipboard(&mut self) -> Result<String, String> {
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

    fn add_step_solid(
        &mut self,
        data: String,
        hash: String,
        name: &str,
        color: Option<&str>,
    ) -> String {
        let geom = Geom::Imported {
            format: "step".into(),
            data,
            hash,
            name: Some(name.to_owned()),
            part: None,
        };
        self.doc.add_solid(geom, Transform::default(), name, color)
    }

    /// 裝配體的每個實例各成一個物體並組成群組，回傳群組 id。
    fn add_step_assembly(
        &mut self,
        data: &str,
        hash: &str,
        name: &str,
        color: Option<&str>,
        asm: &StepAssembly,
    ) -> String {
        let mut child_ids = Vec::with_capacity(asm.instances.len());
        for inst in &asm.instances {
            let part_geom = Geom::Imported {
                format: "step".into(),
                data: data.to_owned(),
                hash: hash.to_owned(),
                name: Some(name.to_owned()),
                part: Some(inst.proto_id),
            };
            let t = mat_to_t(DMat4::from_cols_array(&inst.matrix));
            let color = color.or(inst.color.as_deref());
            child_ids.push(self.doc.add_solid(
                part_geom,
                t,
                &format!("{name}_{}", inst.proto_id + 1),
                color,
            ));
        }
        self.doc
            .group(&child_ids, Some(name))
            .unwrap_or_else(|| child_ids.first().cloned().unwrap_or_default())
    }

    /// 驗證組裝內容可匯入；失敗時呼叫端不改文件、不壓歷程。
    fn validate_assembly(asm: &StepAssembly) -> Result<(), String> {
        if asm.instances.is_empty() || asm.proto_count == 0 {
            return Err("STEP 檔中沒有可匯入的組裝實例".into());
        }
        if asm.instances.iter().any(|i| i.proto_id >= asm.proto_count) {
            return Err("STEP 組裝的原型編號不正確，無法匯入".into());
        }
        if asm
            .instances
            .iter()
            .any(|i| i.matrix.iter().any(|v| !v.is_finite()))
        {
            return Err("STEP 組裝的實例擺放矩陣不正確，無法匯入".into());
        }
        Ok(())
    }

    /// `StepAssembly` → doc 的原型／實例清單。原型顏色取該原型第一個有色實例的顏色；
    /// 實例 id 在這裡以 `doc::new_id("i")` 產生，才能把 parent 索引換成實例 id。
    fn assembly_parts(asm: &StepAssembly) -> (Vec<AssemblyProto>, Vec<AssemblyInstance>) {
        let protos = (0..asm.proto_count)
            .map(|proto_id| AssemblyProto {
                proto_id,
                name: None,
                color: asm
                    .instances
                    .iter()
                    .find(|i| i.proto_id == proto_id && i.color.is_some())
                    .and_then(|i| i.color.clone()),
            })
            .collect();
        let ids: Vec<String> = asm.instances.iter().map(|_| doc::new_id("i")).collect();
        let instances = asm
            .instances
            .iter()
            .zip(&ids)
            .map(|(inst, id)| AssemblyInstance {
                id: id.clone(),
                proto_id: inst.proto_id,
                matrix: inst.matrix,
                name: inst.name.clone(),
                parent: inst.parent.and_then(|p| ids.get(p as usize).cloned()),
                color: inst.color.clone(),
                hidden: false,
                part_id: None,
                holes: Vec::new(),
                shared_holes: Vec::new(),
                explode_dir: None,
                explode_dist: None,
            })
            .collect();
        (protos, instances)
    }

    pub fn execute(&mut self, cmd: Command) -> Result<String, String> {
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
        // 共用孔草圖編輯期間：原文件收起來了，零件庫／孔／組裝管理與
        // 開新文件都不能在編輯場景裡做；草圖編輯指令照常可用。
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
        match cmd {
            Command::NewDoc => {
                self.doc = Doc::default();
                self.history.clear();
                self.selection.clear();
                self.dirty = false;
                Ok("已開新空白工作區".into())
            }
            Command::AddPrim { kind, params, t } => {
                self.history.push(&self.doc.to_data());
                let full_params = if params.is_empty() {
                    kind.default_params()
                } else {
                    params
                };
                let id = self.doc.add_auto_solid(
                    Geom::Prim {
                        kind,
                        params: full_params,
                    },
                    t,
                    prim_name_key(kind),
                    kind.display_name(),
                    None,
                );
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已放置{}", kind.display_name()))
            }
            Command::AddMesh { data, hash, name } => {
                self.history.push(&self.doc.to_data());
                let geom = Geom::Mesh {
                    data,
                    hash,
                    name: Some(name.clone()),
                    uv: None,
                };
                let id = self.doc.add_solid(geom, Transform::default(), &name, None);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!(
                    "已匯入網格「{name}」。這是網格不是實體：要布林運算或匯出 STEP，請按「修改」→「網格轉實體」"
                ))
            }
            Command::ReplaceMesh { id, data, hash } => {
                let name = match self.doc.find(&id) {
                    Some(SceneNode::Solid(sol)) => sol.name.clone(),
                    _ => return Err(format!("找不到要套用網格造型的實體：{id}")),
                };
                self.history.push(&self.doc.to_data());
                if let Some(SceneNode::Solid(sol)) = self.doc.find_mut(&id) {
                    sol.geom = Geom::Mesh {
                        data,
                        hash,
                        name: Some(name.clone()),
                        uv: None,
                    };
                    sol.holes.clear();
                    sol.shared_holes.clear();
                }
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已套用網格造型到「{name}」"))
            }
            Command::ImportGlb { import } => {
                if import.items.is_empty() {
                    return Err("GLB 裡沒有可匯入的物件".into());
                }
                self.history.push(&self.doc.to_data());
                // 材質/貼圖 id 換成不衝突的新 id 並重映射引用
                let mut tex_ids: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                for tex in &import.textures {
                    let mut n = self.doc.textures.len() + tex_ids.len() + 1;
                    let mut id = format!("tex_{n}");
                    while self.doc.textures.iter().any(|t| t.id == id)
                        || tex_ids.values().any(|v| v == &id)
                    {
                        n += 1;
                        id = format!("tex_{n}");
                    }
                    tex_ids.insert(tex.id.clone(), id.clone());
                    let mut stored = tex.clone();
                    stored.id = id;
                    self.doc.textures.push(stored);
                }
                let mut mat_ids: Vec<String> = Vec::with_capacity(import.materials.len());
                for mat in &import.materials {
                    let mut n = self.doc.custom_materials.len() + mat_ids.len() + 1;
                    let mut id = format!("cm_{n}");
                    while self.doc.custom_materials.iter().any(|m| m.id == id)
                        || mat_ids.contains(&id)
                    {
                        n += 1;
                        id = format!("cm_{n}");
                    }
                    let mut def = mat.clone();
                    def.id = id.clone();
                    for slot in [
                        &mut def.textures.base_color,
                        &mut def.textures.metallic_roughness,
                        &mut def.textures.normal,
                        &mut def.textures.emissive,
                        &mut def.textures.occlusion,
                    ] {
                        if let Some(tref) = slot {
                            match tex_ids.get(&tref.texture) {
                                Some(new_id) => tref.texture = new_id.clone(),
                                None => *slot = None,
                            }
                        }
                    }
                    self.doc.custom_materials.push(def);
                    mat_ids.push(id);
                }
                let count = import.items.len();
                let mut ids: Vec<String> = Vec::with_capacity(count);
                for item in import.items {
                    let id = self.doc.add_solid(
                        item.geom,
                        Transform::default(),
                        &item.name,
                        Some(&item.color),
                    );
                    // 名稱保留 GLB 原名；與既有物件重名時加序號
                    let mut name = item.name.clone();
                    let mut suffix = 2;
                    while self
                        .doc
                        .nodes
                        .iter()
                        .any(|n| n.id() != id && n.name() == name)
                    {
                        name = format!("{} {suffix}", item.name);
                        suffix += 1;
                    }
                    if let Some(SceneNode::Solid(solid)) = self.doc.find_mut(&id) {
                        solid.name = name;
                        if let Some(mi) = item.material {
                            if let Some(cm_id) = mat_ids.get(mi) {
                                solid.mat = Some(MaterialSpec {
                                    preset: "default".into(),
                                    overlay: false,
                                    custom: Some(cm_id.clone()),
                                });
                            }
                        }
                    }
                    ids.push(id);
                }
                self.selection = ids;
                self.dirty = true;
                let warn = if import.warnings.is_empty() {
                    String::new()
                } else {
                    format!("；{}", import.warnings.join("；"))
                };
                Ok(format!(
                    "已匯入 GLB（{count} 個物件、{} 個材質）。這是網格不是實體：要布林運算或匯出 STEP，請按「修改」→「網格轉實體」{warn}",
                    mat_ids.len()
                ))
            }
            Command::ConvertMeshes { items } => {
                if items.is_empty() {
                    return Err("沒有可套用的轉換結果".into());
                }
                for (id, geom) in &items {
                    if !matches!(self.doc.find(id), Some(SceneNode::Solid(s)) if matches!(s.geom, Geom::Mesh { .. }))
                    {
                        return Err("只有網格物件可以轉成實體".into());
                    }
                    if !matches!(geom, Geom::Imported { .. }) {
                        return Err("轉換結果必須是實體".into());
                    }
                }
                self.history.push(&self.doc.to_data());
                let count = items.len();
                for (id, geom) in items {
                    self.doc.replace_geom(&id, geom);
                }
                self.dirty = true;
                Ok(format!("已將 {count} 個網格轉成實體"))
            }
            Command::ImportStepSingle {
                data,
                hash,
                name,
                color,
            } => {
                self.history.push(&self.doc.to_data());
                let id = self.add_step_solid(data, hash, &name, color.as_deref());
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已匯入 STEP「{name}」"))
            }
            Command::ImportStepAssembly {
                data,
                hash,
                name,
                asm,
            } => {
                self.history.push(&self.doc.to_data());
                let gid = self.add_step_assembly(&data, &hash, &name, None, &asm);
                if !gid.is_empty() {
                    self.selection = vec![gid];
                }
                self.dirty = true;
                Ok(format!(
                    "已匯入裝配體「{name}」（{} 個實例，共用 {} 個原型）",
                    asm.instances.len(),
                    asm.proto_count
                ))
            }
            Command::ImportAssembly {
                data,
                hash,
                name,
                path,
                asm,
            } => {
                Self::validate_assembly(&asm)?;
                let (protos, instances) = Self::assembly_parts(&asm);
                let count = instances.len();
                let proto_count = protos.len();
                let prev = self.doc.to_data();
                let id =
                    self.doc
                        .add_assembly(&name, name.clone(), hash, path, data, protos, instances);
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!(
                    "已匯入組裝「{name}」（{count} 個實例，共用 {proto_count} 個原型）"
                ))
            }
            Command::ReimportAssembly {
                id,
                data,
                hash,
                name,
                path,
                asm,
            } => {
                Self::validate_assembly(&asm)?;
                if self.doc.assembly(&id).is_none() {
                    return Err("找不到要重新匯入的組裝".into());
                }
                let (protos, instances) = Self::assembly_parts(&asm);
                let count = instances.len();
                let proto_count = protos.len();
                let prev = self.doc.to_data();
                if !self.doc.reimport_assembly(
                    &id,
                    name.clone(),
                    hash,
                    path,
                    data,
                    protos,
                    instances,
                ) {
                    return Err("找不到要重新匯入的組裝".into());
                }
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!(
                    "已重新匯入組裝「{name}」（{count} 個實例，共用 {proto_count} 個原型）"
                ))
            }
            Command::SetInstanceHidden {
                assembly_id,
                instance_id,
                hidden,
            } => {
                let exists = self
                    .doc
                    .assembly(&assembly_id)
                    .is_some_and(|a| a.instances.iter().any(|i| i.id == instance_id));
                if !exists {
                    return Err("找不到要隱藏或顯示的組裝實例".into());
                }
                let prev = self.doc.to_data();
                if !self
                    .doc
                    .set_instance_hidden(&assembly_id, &instance_id, hidden)
                {
                    return Err("找不到要隱藏或顯示的組裝實例".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(if hidden {
                    "已隱藏組裝實例"
                } else {
                    "已顯示組裝實例"
                }
                .into())
            }
            Command::SetExplode { percent } => {
                if !percent.is_finite() {
                    return Err("爆炸百分比必須為有限數值".into());
                }
                let percent = percent.clamp(0.0, doc::EXPLODE_PERCENT_MAX);
                if (percent - self.doc.explode_percent).abs() < 1e-9 {
                    // 沒改變就不記歷程（滑桿點一下又放回原值）
                    return Ok(explode_msg(percent));
                }
                let prev = self.doc.to_data();
                self.doc.set_explode_percent(percent);
                self.history.push(&prev);
                self.dirty = true;
                Ok(explode_msg(percent))
            }
            Command::SetExplodeObjects { ids, percent } => {
                if !percent.is_finite() {
                    return Err("爆炸百分比必須為有限數值".into());
                }
                let percent = percent.clamp(0.0, doc::EXPLODE_PERCENT_MAX);
                let prev = self.doc.to_data();
                let ids_changed = self.doc.set_explode_ids(&ids);
                let percent_changed = (percent - self.doc.explode_percent).abs() >= 1e-9;
                if !percent_changed && !ids_changed {
                    return Ok(explode_msg(percent));
                }
                self.doc.set_explode_percent(percent);
                self.history.push(&prev);
                self.dirty = true;
                Ok(explode_msg(percent))
            }
            Command::UpsertAnimClip { clip } => {
                geom::anim::validate::validate_clip(&clip)?;
                let prev = self.doc.to_data();
                if self.doc.anim_clip(&clip.id) == Some(&clip) {
                    return Ok(format!("動畫「{}」沒有變更", clip.name));
                }
                let name = clip.name.clone();
                let existed = self.doc.anim_clip(&clip.id).is_some();
                self.doc.upsert_anim_clip(clip);
                self.history.push(&prev);
                self.dirty = true;
                Ok(if existed {
                    format!("已更新動畫「{name}」")
                } else {
                    format!("已新增動畫「{name}」")
                })
            }
            Command::SetInstanceMatrix {
                assembly_id,
                instance_id,
                matrix,
            } => {
                if !matrix.iter().all(|v| v.is_finite())
                    || glam::DMat4::from_cols_array(&matrix).determinant().abs() < 1e-12
                {
                    return Err("零件擺放矩陣無效".into());
                }
                let exists = self
                    .doc
                    .assembly(&assembly_id)
                    .is_some_and(|a| a.instances.iter().any(|i| i.id == instance_id));
                if !exists {
                    return Err("找不到組裝實例".into());
                }
                let prev = self.doc.to_data();
                if let Some(SceneNode::Assembly(a)) = self.doc.find_mut(&assembly_id)
                    && let Some(i) = a.instances.iter_mut().find(|i| i.id == instance_id)
                {
                    i.matrix = matrix;
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已移動零件".into())
            }
            Command::DeleteAnimClip { id } => {
                let Some(name) = self.doc.anim_clip(&id).map(|c| c.name.clone()) else {
                    return Err(format!("找不到動畫段落 {id}"));
                };
                let prev = self.doc.to_data();
                self.doc.remove_anim_clip(&id);
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除動畫「{name}」"))
            }
            Command::MoveAnimClip { id, index } => {
                let Some(from) = self.doc.anim_clips.iter().position(|c| c.id == id) else {
                    return Err(format!("找不到動畫段落 {id}"));
                };
                let to = index.min(self.doc.anim_clips.len() - 1);
                if from == to {
                    return Ok("動畫順序沒有變更".into());
                }
                let prev = self.doc.to_data();
                let c = self.doc.anim_clips.remove(from);
                self.doc.anim_clips.insert(to, c);
                self.history.push(&prev);
                self.dirty = true;
                Ok("已調整動畫順序".into())
            }
            Command::ApplyAnimPose { clip_id, t } => {
                if !t.is_finite() {
                    return Err("時間必須為有限數值".into());
                }
                let Some((_, poses, _)) = self.doc.anim_pose(&clip_id, t) else {
                    return Err(format!("找不到動畫段落 {clip_id}"));
                };
                if poses.local.is_empty() {
                    return Ok("這段動畫沒有帶動任何物件".into());
                }
                let prev = self.doc.to_data();
                let approx = self.doc.apply_anim_pose(&poses);
                self.history.push(&prev);
                self.dirty = true;
                Ok(if approx.is_empty() {
                    format!(
                        "已把 {} 個物件設為動畫在 {t:.2} 秒的位置",
                        poses.local.len()
                    )
                } else {
                    format!(
                        "已把 {} 個物件設為動畫在 {t:.2} 秒的位置（{} 個含斜切，已近似）",
                        poses.local.len(),
                        approx.len()
                    )
                })
            }
            Command::SetPhysics { setup } => {
                setup.validate()?;
                if self.doc.physics == setup {
                    return Ok("物理設定沒有變更".into());
                }
                let prev = self.doc.to_data();
                self.doc.physics = setup;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已更新物理設定".into())
            }
            Command::SetExplodeOverride {
                assembly_id,
                instance_id,
                dir,
                dist,
            } => {
                if dir.is_some_and(|d| d.iter().any(|v| !v.is_finite()) || d == [0.0; 3])
                    || dist.is_some_and(|d| !d.is_finite() || d < 0.0)
                {
                    return Err("爆炸方向或距離不正確".into());
                }
                if self
                    .doc
                    .explode_effective(assembly_id.as_deref(), &instance_id)
                    .is_none()
                {
                    return Err("找不到要設定爆炸方向的實例".into());
                }
                let prev = self.doc.to_data();
                if !self
                    .doc
                    .set_explode_override(assembly_id.as_deref(), &instance_id, dir, dist)
                {
                    return Err("找不到要設定爆炸方向的實例".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(if dir.is_none() && dist.is_none() {
                    "已恢復預設爆炸方向與距離".into()
                } else {
                    "已更新爆炸方向與距離".into()
                })
            }
            Command::AddPartToLibrary {
                assembly_id,
                proto_id,
                name,
            } => {
                if name.trim().is_empty() {
                    return Err("零件名稱不可空白".into());
                }
                let (has_proto, already) = match self.doc.assembly(&assembly_id) {
                    Some(asm) => (
                        asm.protos.iter().any(|p| p.proto_id == proto_id),
                        self.doc
                            .part_for_proto(&asm.source_hash, proto_id)
                            .is_some(),
                    ),
                    None => return Err("找不到要納入零件庫的組裝".into()),
                };
                if !has_proto {
                    return Err("找不到要納入零件庫的零件原型".into());
                }
                if already {
                    return Err("這個零件已在零件庫中".into());
                }
                let prev = self.doc.to_data();
                let part_id = self
                    .doc
                    .add_part_from_assembly(&assembly_id, proto_id, &name)?;
                let count = self.doc.part_ref_count(&part_id);
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已將「{}」納入零件庫（連結 {count} 個零件）",
                    name.trim()
                ))
            }
            Command::AddSolidToLibrary {
                solid_id,
                name,
                data,
                hash,
                source_name,
                asm,
            } => {
                if name.trim().is_empty() {
                    return Err("零件名稱不可空白".into());
                }
                // 匯出的 STEP 必須恰好是一個實體：多個分離實體只取 proto 0
                // 會遺失其餘幾何，擋下且不留殘留
                if asm.proto_count != 1
                    || asm.instances.len() != 1
                    || asm.instances[0].proto_id != 0
                {
                    return Err(
                        "這個實體包含多個分離的實體，無法納入零件庫；請先分開成單一實體".into(),
                    );
                }
                // 幾何以實體局部座標匯出，解析回來的擺放必須是單位矩陣，
                // 否則 Instance 的擺放會和幾何位置對不起來
                let identity = [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ];
                if asm.instances[0]
                    .matrix
                    .iter()
                    .zip(identity)
                    .any(|(v, e)| !v.is_finite() || (v - e).abs() > 1e-9)
                {
                    return Err("實體幾何轉換失敗，無法納入零件庫".into());
                }
                match self.doc.find(&solid_id) {
                    Some(SceneNode::Solid(_)) => {}
                    Some(SceneNode::Group(_)) => {
                        return Err(
                            "只能把單一實體納入零件庫，群組請先解除群組或選取群組內的實體".into(),
                        );
                    }
                    Some(_) => return Err("只能把單一實體納入零件庫".into()),
                    None => return Err("找不到要納入零件庫的實體".into()),
                }
                let prev = self.doc.to_data();
                let (part_id, _created) =
                    self.doc
                        .add_part_from_solid(&solid_id, &name, data, hash, source_name)?;
                let part_name = self
                    .doc
                    .part(&part_id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| name.trim().to_owned());
                let count = self.doc.part_ref_count(&part_id);
                self.history.push(&prev);
                self.selection = vec![solid_id];
                self.dirty = true;
                Ok(format!(
                    "已將「{part_name}」納入零件庫（連結 {count} 個零件）"
                ))
            }
            Command::RenamePart { part_id, name } => {
                if self.doc.part(&part_id).is_none() {
                    return Err("找不到零件庫中的這個零件".into());
                }
                if name.trim().is_empty() {
                    return Err("零件名稱不可空白".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.rename_part(&part_id, &name) {
                    return Err("找不到零件庫中的這個零件".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已將零件改名為「{}」", name.trim()))
            }
            Command::SetPartColor { part_id, color } => {
                let norm = match color {
                    Some(c) => Some(
                        normalize_hex(&c)
                            .ok_or_else(|| "色碼格式不正確（例如 #3fa34d）".to_owned())?,
                    ),
                    None => None,
                };
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                let prev = self.doc.to_data();
                if !self.doc.set_part_color(&part_id, norm.clone()) {
                    return Err("找不到零件庫中的這個零件".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(match norm {
                    Some(c) => format!("已設定零件「{part_name}」的預設顏色為 {c}"),
                    None => format!("已清除零件「{part_name}」的預設顏色"),
                })
            }
            Command::DeletePart { part_id } => {
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                let count = self.doc.part_ref_count(&part_id);
                if count > 0 {
                    return Err(format!("仍有 {count} 個零件使用這個零件，無法刪除"));
                }
                let prev = self.doc.to_data();
                self.doc
                    .delete_part(&part_id)
                    .map_err(|n| format!("仍有 {n} 個零件使用這個零件，無法刪除"))?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除零件「{part_name}」"))
            }
            Command::AddInstance { part_id, t } => {
                // 鏡射產生的物體帶負縮放，只禁止 0（比照 SetTransform）
                if t.s.iter().any(|&v| !v.is_finite() || v.abs() <= 1e-9)
                    || t.p.iter().any(|&v| !v.is_finite())
                    || t.q.iter().any(|&v| !v.is_finite())
                {
                    return Err("變換參數不正確（縮放不可為 0）".into());
                }
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                let prev = self.doc.to_data();
                let Some(id) = self.doc.add_instance(&part_id, t) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已加入「{part_name}」零件"))
            }
            Command::ReimportPart {
                part_id,
                data,
                hash,
                name,
                path,
                proto_id,
                asm,
            } => {
                Self::validate_assembly(&asm)?;
                if proto_id >= asm.proto_count {
                    return Err("找不到要重新匯入的零件原型".into());
                }
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                // 原型顏色取該原型第一個有色實例（比照 assembly_parts）；拿不到給 None 保留舊預設色
                let color = asm
                    .instances
                    .iter()
                    .find(|i| i.proto_id == proto_id && i.color.is_some())
                    .and_then(|i| i.color.clone());
                let prev = self.doc.to_data();
                if !self
                    .doc
                    .reimport_part(&part_id, data, hash, name, path, proto_id, color)
                {
                    return Err("找不到零件庫中的這個零件".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已重新匯入零件「{part_name}」（全部連結的零件已更新）"
                ))
            }
            Command::BeginPartEdit { part_id } => {
                let Some(entry) = self.doc.part(&part_id).cloned() else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                // 編輯場景：零件幾何以一般實體打開（原點、單位擺放），
                // 之後智慧縮放／布林／特徵等工具都作用在這顆實體上；
                // 完成時把世界擺放烘進幾何存回，所以移動／縮放都算數。
                let mut edit_doc = Doc::default();
                // 共用孔／螺紋孔在編輯場景也要能用（0.23.1）：種入
                // 原文件的孔規格與共用孔定義（複本、同 id，連結不
                // 斷），零件模板孔放到編輯實體上（id 與模板相同，
                // 存回時以 id 差異判斷新增／刪除／改規格）。各零件
                // 自己的 instance-local 孔不種入——它們不屬於零件
                // 定義，存回時保留、只跟著幾何換座標。取消編輯時
                // 整個編輯場景丟掉，種入的複本不影響原文件。
                edit_doc.hole_specs = self.doc.hole_specs.clone();
                edit_doc.part_library.shared_holes = self.doc.part_library.shared_holes.clone();
                let geom = Geom::Imported {
                    format: "step".into(),
                    data: entry.data.clone(),
                    hash: entry.source_step_hash.clone(),
                    name: Some(entry.source_name.clone()),
                    part: Some(entry.proto_id),
                };
                let solid_id = edit_doc.add_solid(
                    geom,
                    Transform::default(),
                    &entry.name,
                    entry.color.as_deref(),
                );
                if let Some(SceneNode::Solid(sol)) = edit_doc.find_mut(&solid_id) {
                    sol.holes = entry.holes.clone();
                    sol.shared_holes = entry.shared_holes.clone();
                }
                let state = PartEditState {
                    part_id: entry.part_id.clone(),
                    part_name: entry.name.clone(),
                    saved_doc: std::mem::replace(&mut self.doc, edit_doc),
                    saved_history: std::mem::replace(&mut self.history, History::default()),
                    saved_selection: std::mem::replace(&mut self.selection, vec![solid_id]),
                    saved_dirty: std::mem::replace(&mut self.dirty, false),
                    saved_clipboard: std::mem::take(&mut self.clipboard),
                    saved_paste_count: std::mem::replace(&mut self.paste_count, 0),
                };
                let part_name = state.part_name.clone();
                self.part_edit = Some(state);
                Ok(format!(
                    "正在編輯零件「{part_name}」：改完按「完成編輯」存回零件庫，全部零件一起更新"
                ))
            }
            Command::SavePartEdit { data, hash, asm } => {
                let Some(state) = &self.part_edit else {
                    return Err("目前不在零件編輯中".into());
                };
                // 先驗證再還原原文件：失敗留在編輯場景，原文件與條目都不動
                if data.trim().is_empty() || hash.trim().is_empty() {
                    return Err("零件幾何轉換失敗，無法存回零件庫".into());
                }
                if asm.proto_count != 1
                    || asm.instances.len() != 1
                    || asm.instances[0].proto_id != 0
                {
                    return Err(
                        "編輯結果包含多個分離的實體，無法存回零件庫；請先合併成單一實體".into(),
                    );
                }
                let identity = [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ];
                if asm.instances[0]
                    .matrix
                    .iter()
                    .zip(identity)
                    .any(|(v, e)| !v.is_finite() || (v - e).abs() > 1e-9)
                {
                    return Err("零件幾何轉換失敗，無法存回零件庫".into());
                }
                if state.saved_doc.part(&state.part_id).is_none() {
                    return Err("找不到零件庫中的這個零件".into());
                }
                // 編輯場景的孔先收出來（0.23.1）：場景實體上的螺孔／
                // 共用孔已挖洞＋種入的規格／定義，完成存回時同步回
                // 零件定義與全部連結零件。多個實體時孔的宿主對不上
                // 存回的單一幾何，先擋下留在編輯場景（UI 本來就擋
                // 多實體完成，這裡是 session 層的保險）。
                fn collect_solids<'a>(nodes: &'a [SceneNode], out: &mut Vec<&'a doc::SolidNode>) {
                    for n in nodes {
                        match n {
                            SceneNode::Solid(sol) => out.push(sol),
                            SceneNode::Group(g) => collect_solids(&g.children, out),
                            _ => {}
                        }
                    }
                }
                let mut solids = Vec::new();
                collect_solids(&self.doc.nodes, &mut solids);
                if solids.len() > 1
                    && solids
                        .iter()
                        .any(|sol| !sol.holes.is_empty() || !sol.shared_holes.is_empty())
                {
                    return Err("編輯場景有多個實體，孔無法存回零件；請先合併成單一實體".into());
                }
                let (new_holes, new_shared, world) = match solids.as_slice() {
                    [sol] => (
                        sol.holes.clone(),
                        sol.shared_holes.clone(),
                        self.doc.world_of(&sol.id).unwrap_or(DMat4::IDENTITY),
                    ),
                    _ => (Vec::new(), Vec::new(), DMat4::IDENTITY),
                };
                // 孔引用的規格／定義必須在編輯場景的定義清單裡
                // （正常流程一定在；擋下是防呆，免得存回孤兒引用）
                if new_holes
                    .iter()
                    .any(|h| self.doc.hole_spec(&h.spec_id).is_none())
                {
                    return Err("找不到孔規格".into());
                }
                if new_shared
                    .iter()
                    .any(|h| self.doc.shared_hole(&h.shared_id).is_none())
                {
                    return Err("找不到共用孔".into());
                }
                let edit_specs = self.doc.hole_specs.clone();
                let edit_shared_defs = self.doc.part_library.shared_holes.clone();
                let (old_holes, old_shared) = state
                    .saved_doc
                    .part(&state.part_id)
                    .map(|e| (e.holes.clone(), e.shared_holes.clone()))
                    .unwrap_or_default();
                let state = self.end_part_edit().expect("part_edit 已確認存在");
                let prev = self.doc.to_data();
                let source_name = format!("{}.step", state.part_name);
                if !self
                    .doc
                    .reimport_part(&state.part_id, data, hash, source_name, None, 0, None)
                {
                    return Err("找不到零件庫中的這個零件".into());
                }
                // 規格／定義合併（新增補入、改過覆寫）＋孔同步回
                // 模板與全部連結零件，與幾何更新同一筆 Undo
                self.doc
                    .merge_part_edit_hole_defs(edit_specs, edit_shared_defs);
                self.doc.apply_part_edit_holes(
                    &state.part_id,
                    &old_holes,
                    &old_shared,
                    &new_holes,
                    &new_shared,
                    world,
                );
                let count = self.doc.part_ref_count(&state.part_id);
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新零件「{}」（{count} 個零件一起更新）",
                    state.part_name
                ))
            }
            Command::CancelPartEdit => {
                let Some(state) = self.end_part_edit() else {
                    return Err("目前不在零件編輯中".into());
                };
                Ok(format!("已取消編輯零件「{}」，保留原零件", state.part_name))
            }
            Command::AddHoleSpec {
                name,
                diameter,
                thread,
                pitch,
                depth,
                countersink,
                max_turns,
                profile,
                left_hand,
            } => {
                // 先用暫時規格驗證，失敗不壓歷程、不留殘留
                let probe = doc::HoleSpec {
                    id: String::new(),
                    name: name.clone(),
                    diameter,
                    thread: thread.clone(),
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                };
                probe.validate()?;
                let notice = thread_notice_suffix(&probe, depth);
                let prev = self.doc.to_data();
                self.doc.add_hole_spec_full(
                    name.clone(),
                    diameter,
                    thread,
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                )?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已新增孔規格「{}」{notice}", name.trim()))
            }
            Command::UpdateHoleSpec {
                spec_id,
                name,
                diameter,
                thread,
                pitch,
                depth,
                countersink,
                max_turns,
                profile,
                left_hand,
            } => {
                if self.doc.hole_spec(&spec_id).is_none() {
                    return Err("找不到孔規格".into());
                }
                let probe = doc::HoleSpec {
                    id: spec_id.clone(),
                    name: name.clone(),
                    diameter,
                    thread: thread.clone(),
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                };
                probe.validate()?;
                let notice = thread_notice_suffix(&probe, depth);
                let count = self.doc.hole_spec_ref_count(&spec_id);
                let prev = self.doc.to_data();
                self.doc.update_hole_spec_full(
                    &spec_id,
                    name.clone(),
                    diameter,
                    thread,
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                )?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新孔規格「{}」（{count} 顆孔一起更新）{notice}",
                    name.trim()
                ))
            }
            Command::DeleteHoleSpec { spec_id } => {
                let Some(spec_name) = self.doc.hole_spec(&spec_id).map(|s| s.name.clone()) else {
                    return Err("找不到孔規格".into());
                };
                let count = self.doc.hole_spec_ref_count(&spec_id);
                if count > 0 {
                    return Err(format!(
                        "仍有 {count} 顆孔使用這個規格，無法刪除；請先批次改指到其他規格"
                    ));
                }
                let prev = self.doc.to_data();
                self.doc.delete_hole_spec(&spec_id).map_err(|n| {
                    format!("仍有 {n} 顆孔使用這個規格，無法刪除；請先批次改指到其他規格")
                })?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除孔規格「{spec_name}」"))
            }
            Command::AddHole {
                target,
                position,
                direction,
                spec_id,
                depth_override,
            } => {
                let Some(spec) = self.doc.hole_spec(&spec_id).cloned() else {
                    return Err("找不到孔規格".into());
                };
                let spec_name = spec.name.clone();
                let effective_depth = match depth_override {
                    Some(d) => d.to_option(),
                    None => spec.depth,
                };
                let notice = thread_notice_suffix(&spec, effective_depth);
                if self.doc.holes_for_target(&target).is_none() {
                    return Err("找不到要打孔的實體或零件".into());
                }
                if position.iter().any(|v| !v.is_finite())
                    || direction.iter().any(|v| !v.is_finite())
                    || direction == [0.0; 3]
                    || depth_override.is_some_and(
                        |d| matches!(d, HoleDepth::Blind(v) if !v.is_finite() || v <= 0.0),
                    )
                {
                    return Err("孔的位置、方向或深度不正確".into());
                }
                let prev = self.doc.to_data();
                self.doc
                    .add_hole_target(&target, position, direction, &spec_id, depth_override)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已打孔（{spec_name}）{notice}"))
            }
            Command::DeleteHole { target, hole_id } => {
                let Some(holes) = self.doc.holes_for_target(&target) else {
                    return Err("找不到要打孔的實體或零件".into());
                };
                if !holes.iter().any(|h| h.id == hole_id) {
                    return Err("找不到這顆孔".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.delete_hole_target(&target, &hole_id) {
                    return Err("找不到這顆孔".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已刪除孔".into())
            }
            Command::SetHoleSpec {
                target,
                hole_id,
                spec_id,
            } => {
                let Some(spec_name) = self.doc.hole_spec(&spec_id).map(|s| s.name.clone()) else {
                    return Err("找不到孔規格".into());
                };
                let Some(holes) = self.doc.holes_for_target(&target) else {
                    return Err("找不到要打孔的實體或零件".into());
                };
                let Some(hole) = holes.iter().find(|h| h.id == hole_id) else {
                    return Err("找不到這顆孔".into());
                };
                if hole.spec_id == spec_id {
                    // 沒改變就不記歷程
                    return Ok(format!("這顆孔已是「{spec_name}」"));
                }
                let prev = self.doc.to_data();
                self.doc.set_hole_spec_target(&target, &hole_id, &spec_id)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已將這顆孔改為「{spec_name}」"))
            }
            Command::ReplaceHoleSpec {
                from_spec_id,
                to_spec_id,
                scope,
            } => {
                let Some(from_name) = self.doc.hole_spec(&from_spec_id).map(|s| s.name.clone())
                else {
                    return Err("找不到孔規格".into());
                };
                let Some(to_name) = self.doc.hole_spec(&to_spec_id).map(|s| s.name.clone()) else {
                    return Err("找不到孔規格".into());
                };
                if from_spec_id == to_spec_id {
                    return Err("批次更換前後規格相同".into());
                }
                let target = scope.target();
                if let Some(target) = &target
                    && self.doc.holes_for_target(target).is_none()
                {
                    return Err("找不到要打孔的實體或零件".into());
                }
                // 先算會改幾顆，0 顆時不壓歷程
                let count = match &target {
                    None => self.doc.hole_spec_ref_count(&from_spec_id),
                    Some(target) => self
                        .doc
                        .holes_for_target(target)
                        .map(|holes| holes.iter().filter(|h| h.spec_id == from_spec_id).count())
                        .unwrap_or(0),
                };
                if count == 0 {
                    return Err("沒有可批次更換的孔".into());
                }
                let prev = self.doc.to_data();
                let changed = self.doc.replace_hole_spec_target(
                    &from_spec_id,
                    &to_spec_id,
                    target.as_ref(),
                )?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已將 {changed} 顆孔由「{from_name}」改為「{to_name}」"
                ))
            }

            Command::CaptureSharedHole { node_id, name } => {
                if name.trim().is_empty() {
                    return Err("共用孔名稱不可空白".into());
                }
                // 先在副本上試擷取，失敗不壓歷程、不留殘留
                let mut next_doc = self.doc.clone();
                let is_sketch = matches!(next_doc.find(&node_id), Some(SceneNode::Sketch(_)));
                if is_sketch {
                    next_doc.add_shared_hole_from_sketch(&node_id, &name)?;
                } else {
                    next_doc.capture_shared_hole(&node_id, &name)?;
                }
                let prev = self.doc.to_data();
                self.doc = next_doc;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已將「{}」納入零件庫共用孔{}",
                    name.trim(),
                    if is_sketch {
                        ""
                    } else {
                        "（原孔已連結，改草圖一起重挖）"
                    }
                ))
            }
            Command::RenameSharedHole { shared_id, name } => {
                if self.doc.shared_hole(&shared_id).is_none() {
                    return Err("找不到共用孔".into());
                }
                if name.trim().is_empty() {
                    return Err("共用孔名稱不可空白".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.rename_shared_hole(&shared_id, &name) {
                    return Err("找不到共用孔".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已將共用孔改名為「{}」", name.trim()))
            }
            Command::DeleteSharedHole { shared_id } => {
                let Some(shared_name) = self.doc.shared_hole(&shared_id).map(|h| h.name.clone())
                else {
                    return Err("找不到共用孔".into());
                };
                let count = self.doc.shared_hole_ref_count(&shared_id);
                if count > 0 {
                    return Err(format!(
                        "仍有 {count} 個已挖洞使用這個共用孔，無法刪除；請先刪除那些洞"
                    ));
                }
                let prev = self.doc.to_data();
                self.doc.delete_shared_hole(&shared_id).map_err(|n| {
                    format!("仍有 {n} 個已挖洞使用這個共用孔，無法刪除；請先刪除那些洞")
                })?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除共用孔「{shared_name}」"))
            }
            Command::ApplySharedHole {
                target,
                shared_id,
                position,
                direction,
                x_dir,
                depth,
            } => {
                let Some(shared_name) = self.doc.shared_hole(&shared_id).map(|h| h.name.clone())
                else {
                    return Err("找不到共用孔".into());
                };
                if self.doc.shared_holes_for(&target).is_none() {
                    return Err("找不到要挖共用孔的實體或零件".into());
                }
                if position.iter().any(|v| !v.is_finite())
                    || direction.iter().any(|v| !v.is_finite())
                    || direction == [0.0; 3]
                    || x_dir.iter().any(|v| !v.is_finite())
                    || depth.is_some_and(|d| !d.is_finite() || d <= 0.0)
                {
                    return Err("共用孔的位置、方向或深度不正確".into());
                }
                let prev = self.doc.to_data();
                self.doc
                    .add_shared_hole_use(&target, &shared_id, position, direction, x_dir, depth)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已挖共用孔「{shared_name}」"))
            }
            Command::DeleteSharedHoleUse { target, hole_id } => {
                let Some(holes) = self.doc.shared_holes_for(&target) else {
                    return Err("找不到要挖共用孔的實體或零件".into());
                };
                if !holes.iter().any(|h| h.id == hole_id) {
                    return Err("找不到這個共用孔已挖洞".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.delete_shared_hole_use(&target, &hole_id) {
                    return Err("找不到這個共用孔已挖洞".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已刪除共用孔已挖洞".into())
            }
            Command::UpdateSharedHole {
                shared_id,
                entities,
                constraints,
            } => {
                let Some(old) = self.doc.shared_hole(&shared_id).cloned() else {
                    return Err("找不到共用孔".into());
                };
                let probe = doc::SharedHole {
                    entities: entities.clone(),
                    constraints: constraints.clone(),
                    ..old
                };
                probe.validate()?;
                let count = self.doc.shared_hole_ref_count(&shared_id);
                let prev = self.doc.to_data();
                self.doc
                    .update_shared_hole(&shared_id, entities, constraints)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新共用孔「{}」（{count} 個已挖洞一起重挖）",
                    probe.name
                ))
            }
            Command::BeginSharedHoleEdit { shared_id } => {
                let Some(def) = self.doc.shared_hole(&shared_id).cloned() else {
                    return Err("找不到共用孔".into());
                };
                // 編輯場景：一張草圖（原點、圖元＋約束複本），草圖編輯器照常可用
                let mut edit_doc = Doc::default();
                let sketch_id = edit_doc.add_sketch(
                    Transform::default(),
                    None,
                    Some(&def.name),
                    def.entities.clone(),
                );
                if let Some(SceneNode::Sketch(sk)) = edit_doc.find_mut(&sketch_id) {
                    sk.constraints = def.constraints.clone();
                }
                let state = SharedHoleEditState {
                    shared_id: def.id.clone(),
                    shared_name: def.name.clone(),
                    sketch_id: sketch_id.clone(),
                    saved_doc: std::mem::replace(&mut self.doc, edit_doc),
                    saved_history: std::mem::replace(&mut self.history, History::default()),
                    saved_selection: std::mem::replace(&mut self.selection, vec![sketch_id]),
                    saved_dirty: std::mem::replace(&mut self.dirty, false),
                    saved_clipboard: std::mem::take(&mut self.clipboard),
                    saved_paste_count: std::mem::replace(&mut self.paste_count, 0),
                };
                let shared_name = state.shared_name.clone();
                self.shared_hole_edit = Some(state);
                Ok(format!(
                    "正在編輯共用孔「{shared_name}」草圖：改完按「完成編輯」存回零件庫，全部已挖洞一起重挖"
                ))
            }
            Command::SaveSharedHoleEdit => {
                let Some(state) = &self.shared_hole_edit else {
                    return Err("目前不在共用孔草圖編輯中".into());
                };
                // 先讀編輯場景的草圖並驗證，失敗留在編輯場景、原文件不動
                let (entities, constraints) = match self.doc.find(&state.sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("編輯場景裡找不到共用孔草圖，無法存回；請取消編輯".into()),
                };
                let Some(old) = state.saved_doc.shared_hole(&state.shared_id).cloned() else {
                    return Err("找不到共用孔".into());
                };
                let probe = doc::SharedHole {
                    entities: entities.clone(),
                    constraints: constraints.clone(),
                    ..old
                };
                probe.validate()?;
                let count = state.saved_doc.shared_hole_ref_count(&state.shared_id);
                let state = self
                    .end_shared_hole_edit()
                    .expect("shared_hole_edit 已確認存在");
                let prev = self.doc.to_data();
                self.doc
                    .update_shared_hole(&state.shared_id, entities, constraints)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新共用孔「{}」（{count} 個已挖洞一起重挖）",
                    state.shared_name
                ))
            }
            Command::CancelSharedHoleEdit => {
                let Some(state) = self.end_shared_hole_edit() else {
                    return Err("目前不在共用孔草圖編輯中".into());
                };
                Ok(format!(
                    "已取消編輯共用孔「{}」草圖，保留原外型",
                    state.shared_name
                ))
            }
            Command::Import123dx { file, parts } => {
                if parts.is_empty() {
                    return Err("檔案中沒有可匯入的實體".into());
                }
                self.history.push(&self.doc.to_data());
                let count = parts.len();
                let colored = parts.iter().filter(|p| p.color.is_some()).count();
                let mut ids = Vec::with_capacity(count);
                for p in parts {
                    let id = if p.asm.instances.len() > 1 {
                        self.add_step_assembly(
                            &p.data,
                            &p.hash,
                            &p.name,
                            p.color.as_deref(),
                            &p.asm,
                        )
                    } else {
                        let color = p
                            .color
                            .or_else(|| p.asm.instances.first().and_then(|i| i.color.clone()));
                        self.add_step_solid(p.data, p.hash, &p.name, color.as_deref())
                    };
                    ids.push(id);
                }
                self.selection = ids;
                self.dirty = true;
                let colored = if colored > 0 {
                    format!("，已套用 {colored} 個零件的顏色")
                } else {
                    String::new()
                };
                Ok(format!(
                    "已匯入「{file}」（{count} 個零件{colored}；面層級的顏色與擺放資訊尚未解析）"
                ))
            }
            Command::Translate { ids, delta } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.translate(&ids, delta);
                self.dirty = true;
                Ok("已移動選取物體".into())
            }
            Command::Rotate {
                ids,
                axis,
                angle_deg,
                pivot,
            } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                if !angle_deg.is_finite() {
                    return Err("旋轉角度必須為有限數值".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.rotate(&ids, axis, angle_deg.to_radians(), pivot);
                self.dirty = true;
                Ok(format!("已旋轉 {angle_deg:.1}°"))
            }
            Command::Scale { ids, factor, pivot } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                if factor.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                    return Err("縮放倍率必須大於 0".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.scale(&ids, factor, pivot);
                self.dirty = true;
                Ok("已縮放選取物體".into())
            }
            Command::SmartScale { id, factor, offset } => {
                if factor.iter().any(|&v| !v.is_finite() || v <= 0.0)
                    || offset.iter().any(|v| !v.is_finite())
                {
                    return Err("尺寸必須大於 0".into());
                }
                if factor.iter().all(|f| (f - 1.0).abs() < 1e-9)
                    && offset.iter().all(|o| o.abs() < 1e-9)
                {
                    return Err("尺寸沒有改變".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.resize(&id, factor, offset) {
                    return Err("找不到要修改尺寸的物體".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已修改尺寸".into())
            }
            Command::SketchSmartScale { id, factor, offset } => {
                if factor.iter().any(|&v| !v.is_finite() || v <= 0.0)
                    || offset.iter().any(|v| !v.is_finite())
                {
                    return Err("尺寸必須大於 0".into());
                }
                if factor.iter().all(|f| (f - 1.0).abs() < 1e-9)
                    && offset.iter().all(|o| o.abs() < 1e-9)
                {
                    return Err("尺寸沒有改變".into());
                }
                let prev = self.doc.to_data();
                self.doc.scale_sketch(&id, factor, offset)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已修改草圖尺寸".into())
            }
            Command::SetTransform { id, t } => {
                // 鏡射產生的物體帶負縮放，只禁止 0
                if t.s.iter().any(|&v| !v.is_finite() || v.abs() <= 1e-9)
                    || t.p.iter().any(|&v| !v.is_finite())
                    || t.q.iter().any(|&v| !v.is_finite())
                {
                    return Err("變換參數不正確（縮放不可為 0）".into());
                }
                self.history.push(&self.doc.to_data());
                if !self.doc.set_transform(&id, t) {
                    return Err("找不到要更新變換的物體".into());
                }
                self.dirty = true;
                Ok("已更新變換屬性".into())
            }
            Command::Align { items, handle } => {
                // 爆炸只是顯示位移：爆炸狀態下不准對齊組裝／Instance，
                // 先歸位再擺放（規劃 5.4）。一般實體對齊不受影響。
                if self.doc.explode_percent > 0.0
                    && items
                        .iter()
                        .any(|(id, _)| node_has_explodable(&self.doc, id))
                {
                    return Err("爆炸狀態下不能對齊或面貼附，請先歸位（爆炸 0%）再擺放".into());
                }
                if items.len() < 2 {
                    return Err("對齊需要選取至少兩個實體或群組".into());
                }
                if handle.axis > 2 || items.iter().any(|(id, _)| self.doc.get(id).is_none()) {
                    return Err("找不到要對齊的物體".into());
                }
                let boxes: Vec<BBox> = items.iter().map(|(_, b)| *b).collect();
                if boxes
                    .iter()
                    .any(|b| b.min.iter().chain(&b.max).any(|v| !v.is_finite()))
                {
                    return Err("物體外框數值不正確".into());
                }
                let deltas = align_deltas(&boxes, handle);
                if deltas.iter().all(|d| *d == [0.0; 3]) {
                    return Err("在此方向已經對齊".into());
                }
                self.history.push(&self.doc.to_data());
                for ((id, _), d) in items.iter().zip(deltas) {
                    if d != [0.0; 3] {
                        self.doc.translate(std::slice::from_ref(id), d);
                    }
                }
                self.dirty = true;
                Ok(format!("已對齊：{}", handle.label()))
            }
            Command::SnapFace {
                id,
                from_point,
                from_normal,
                to_point,
                to_normal,
            } => {
                if self.doc.explode_percent > 0.0 && node_has_explodable(&self.doc, &id) {
                    return Err("爆炸狀態下不能對齊或面貼附，請先歸位（爆炸 0%）再擺放".into());
                }
                let all = [from_point, from_normal, to_point, to_normal];
                if all.iter().flatten().any(|v| !v.is_finite())
                    || from_normal == [0.0; 3]
                    || to_normal == [0.0; 3]
                {
                    return Err("貼齊的面資料不正確".into());
                }
                let Some(node) = self.doc.get(&id) else {
                    return Err("找不到要貼齊的物體".into());
                };
                let t = snap_face_to_face(
                    node.transform(),
                    from_point,
                    from_normal,
                    to_point,
                    to_normal,
                );
                self.history.push(&self.doc.to_data());
                self.doc.set_transform(&id, t);
                self.selection = vec![id];
                self.dirty = true;
                Ok("已貼齊".into())
            }
            Command::SetPrimParams { id, params } => {
                let prev = self.doc.to_data();
                self.doc.set_prim_params(&id, params)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已更新形體尺寸參數".into())
            }
            Command::SetColor { ids, color } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                let norm = normalize_hex(&color)
                    .ok_or_else(|| "色碼格式不正確（例如 #3fa34d）".to_owned())?;
                self.history.push(&self.doc.to_data());
                self.doc.set_color(&ids, &norm);
                self.dirty = true;
                Ok(format!("已變更顏色為 {norm}"))
            }
            Command::SetMaterial { ids, mat, color } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                let norm_color = match color {
                    Some(c) => Some(
                        normalize_hex(&c)
                            .ok_or_else(|| "色碼格式不正確（例如 #3fa34d）".to_owned())?,
                    ),
                    None => None,
                };
                self.history.push(&self.doc.to_data());
                self.doc.set_material(&ids, mat, norm_color.as_deref());
                self.dirty = true;
                Ok("已套用材質設定".into())
            }
            Command::DeleteCustomMaterial { id } => {
                let Some(name) = self.doc.custom_material(&id).map(|m| m.name.clone()) else {
                    return Err("找不到這個自訂材質".into());
                };
                let count = self.doc.custom_material_ref_count(&id);
                if count > 0 {
                    return Err(format!(
                        "仍有 {count} 個物體使用自訂材質「{name}」，無法刪除"
                    ));
                }
                let prev = self.doc.to_data();
                self.doc
                    .delete_custom_material(&id)
                    .map_err(|n| format!("仍有 {n} 個物體使用自訂材質「{name}」，無法刪除"))?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除自訂材質「{name}」"))
            }
            Command::UpsertCustomMaterial {
                material,
                textures,
                apply_ids,
            } => {
                if material.id.is_empty() || material.name.trim().is_empty() {
                    return Err("自訂材質名稱不可空白".into());
                }
                let mut material = material;
                material.metallic = material.metallic.clamp(0.0, 1.0);
                material.roughness = material.roughness.clamp(0.03, 1.0);
                material.clearcoat = material.clearcoat.clamp(0.0, 1.0);
                material.texture_scale_mm = material.texture_scale_mm.clamp(1.0, 100_000.0);
                for c in material.base_color.iter_mut() {
                    *c = c.clamp(0.0, 1.0);
                }
                self.history.push(&self.doc.to_data());
                for tex in textures {
                    if let Some(slot) = self.doc.textures.iter_mut().find(|t| t.id == tex.id) {
                        *slot = tex;
                    } else {
                        self.doc.textures.push(tex);
                    }
                }
                let name = material.name.clone();
                let color = material.display_hex();
                if let Some(slot) = self
                    .doc
                    .custom_materials
                    .iter_mut()
                    .find(|m| m.id == material.id)
                {
                    *slot = material.clone();
                } else {
                    self.doc.custom_materials.push(material.clone());
                }
                if !apply_ids.is_empty() {
                    let spec = MaterialSpec {
                        preset: "default".into(),
                        overlay: false,
                        custom: Some(material.id.clone()),
                    };
                    self.doc.set_material(&apply_ids, spec, Some(&color));
                }
                self.dirty = true;
                Ok(format!("已套用自訂材質「{name}」"))
            }
            Command::SetHidden { ids, hidden } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.set_hidden(&ids, hidden);
                if hidden {
                    self.selection.retain(|s| !ids.contains(s));
                }
                self.dirty = true;
                Ok(if hidden {
                    "已隱藏選取物體"
                } else {
                    "已顯示選取物體"
                }
                .into())
            }
            Command::ShowAll => {
                self.history.push(&self.doc.to_data());
                let shown = self.doc.show_all();
                self.dirty = true;
                Ok(format!("已顯示 {} 個隱藏物體", shown.len()))
            }
            Command::Rename { id, name } => {
                self.history.push(&self.doc.to_data());
                if !self.doc.rename(&id, &name) {
                    return Err("名稱不可空白或找不到該物體".into());
                }
                self.dirty = true;
                Ok("已重新命名".into())
            }
            Command::Delete { ids } => {
                if ids.is_empty() {
                    return Err("沒有選取可刪除的物體".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.remove(&ids);
                self.selection.retain(|s| !ids.contains(s));
                self.dirty = true;
                Ok("已刪除選取物體".into())
            }
            Command::Copy { ids } => {
                let n = self.copy_to_clipboard(&ids)?;
                Ok(format!("已複製 {n} 個物體"))
            }
            Command::Paste => self.paste_clipboard(),
            Command::Duplicate { ids } => {
                self.copy_to_clipboard(&ids)?;
                self.paste_clipboard()
            }
            Command::Pattern { ids, pattern } => {
                if ids.is_empty() || ids.iter().any(|id| self.doc.get(id).is_none()) {
                    return Err("請先選取要陣列的物體".into());
                }
                let matrices = pattern.matrices()?;
                if matrices.is_empty() {
                    return Err("數量至少要 2 才會產生複本".into());
                }
                self.history.push(&self.doc.to_data());
                let created = self.doc.add_copies(&ids, &matrices);
                let n = created.len();
                self.selection = ids.into_iter().chain(created).collect();
                self.dirty = true;
                Ok(if pattern.is_mirror() {
                    "已建立鏡射複本".into()
                } else {
                    format!("已建立 {n} 個複本")
                })
            }
            Command::Group { ids } => {
                if ids.len() < 2 {
                    return Err("請選取至少兩個物體再群組".into());
                }
                self.history.push(&self.doc.to_data());
                if let Some(gid) = self.doc.group(&ids, None) {
                    self.selection = vec![gid];
                    self.dirty = true;
                }
                Ok("已建立群組".into())
            }
            Command::Ungroup { id } => {
                // 先確認是群組才記歷程：失敗時不該多出一筆復原紀錄
                if !matches!(self.doc.get(&id), Some(SceneNode::Group(_))) {
                    return Err("所選物件不是群組".into());
                }
                self.history.push(&self.doc.to_data());
                // 空群組解除後沒有子物件，但群組本身已移除；這時仍算成功，不能回錯誤（否則歷程與畫面對不上）
                let kids = self.doc.ungroup(&id);
                self.selection = kids;
                self.dirty = true;
                Ok("已解除群組".into())
            }
            Command::CommitBooleanMesh {
                op,
                ids,
                t,
                geom,
                color,
            } => {
                self.history.push(&self.doc.to_data());
                let new_id = self.doc.commit_boolean(op, &ids, geom, t, color, None);
                self.selection = vec![new_id];
                self.dirty = true;
                Ok(format!("{}完成", op.display_name()))
            }
            Command::AddSketch {
                t,
                host_id,
                name,
                entities,
            } => {
                self.history.push(&self.doc.to_data());
                let id = self.doc.add_sketch(t, host_id, name.as_deref(), entities);
                self.selection = vec![id];
                self.dirty = true;
                Ok("已建立 2D 草圖".into())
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
            Command::ExtrudeSketch {
                sketch_id,
                point,
                dist,
                draft,
                mode,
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
                            sk.entities.clone(),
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
                let prev = self.doc.to_data();
                let mut next_doc = self.doc.clone();
                let (res_id, eff_op) = commit_sketch_feature_solid(
                    &mut next_doc,
                    geom,
                    world_t,
                    host_id.as_deref(),
                    mode,
                    dist,
                    "擠出",
                    "panel.node.extrude",
                )?;
                self.history.push(&prev);
                self.doc = next_doc;
                self.selection = vec![res_id];
                self.dirty = true;
                Ok(match eff_op {
                    Some(op) => format!("擠出完成（{}）", op.display_name()),
                    None => "擠出完成（新建實體）".into(),
                })
            }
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
                        (sk.entities.clone(), sk.host_id.clone(), mat_to_t(w))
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
                if self.doc.annotations.is_empty() {
                    return Err("目前沒有標註".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.annotations.clear();
                self.dirty = true;
                Ok("已清除全部標註".into())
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
            Command::Undo => {
                let prev = self
                    .history
                    .undo(&self.doc.to_data())
                    .ok_or("沒有可復原的操作")?;
                // 顯示單位不進 Undo：復原幾何時保留目前單位，不被快照改掉
                let unit = self.doc.display_unit;
                self.doc.load_data(prev);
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
                self.doc.load_data(next);
                self.doc.display_unit = unit;
                self.selection
                    .retain(|id| self.doc.get(id).is_some_and(|n| !n.hidden()));
                self.dirty = true;
                Ok("已重做".into())
            }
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
        let mut staging = Session {
            doc: self.doc.clone(),
            history: History::default(),
            selection: self.selection.clone(),
            dirty: self.dirty,
            clipboard: self.clipboard.clone(),
            paste_count: self.paste_count,
            part_edit: None,
            shared_hole_edit: None,
        };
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
            let _ = kernel.mesh(g)?;
        }
        self.execute(cmd)
    }

    /// 同步執行的布林輔助（供無頭測試／CLI 使用；桌面端 UI 也可交給 KernelWorker 非同步算完再呼叫 Commit）。
    pub fn boolean_sync(
        &mut self,
        kernel: &mut dyn GeometryKernel,
        op: BoolOp,
        ids: Vec<String>,
    ) -> Result<String, String> {
        let (geom, t, color, mat) = self.doc.make_boolean(op, &ids)?;
        if geom.has_mesh() {
            return Err("含網格物件請走 mesh_boolean 路徑".into());
        }
        // 嚴格布林（0.37.0）：結果超出運算元體積界限就回滾，文件不變。
        let operand_volumes: Vec<f64> = match &geom {
            Geom::Bool { groups, .. } => {
                let mut vols = Vec::with_capacity(groups.len());
                for g in groups {
                    let mut sum = 0.0;
                    for o in g {
                        let det = glam::DMat4::from_cols_array(&o.m).determinant().abs();
                        sum += kernel.mesh(&o.geom)?.mesh.volume.abs() * det;
                    }
                    vols.push(sum);
                }
                vols
            }
            _ => Vec::new(),
        };
        let out = kernel.mesh(&geom)?;
        geom::strict_boolean_check(
            op,
            &operand_volumes,
            out.mesh.volume.abs(),
            out.solids,
            out.bad_faces,
        )?;
        self.history.push(&self.doc.to_data());
        let nid = self.doc.commit_boolean(op, &ids, geom, t, color, mat);
        self.selection = vec![nid];
        self.dirty = true;
        Ok(format!("{}完成", op.display_name()))
    }
}

#[cfg(test)]
mod tests;
