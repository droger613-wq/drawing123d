//! 指令定義：Command 列舉與其參數型別（FeatureBoolMode、ShellDir、
//! HoleSpecScope）。只定義資料，不執行；執行在 exec/ 各領域檔。
use doc::annot::AnnotationKind;
use doc::{FaceLink, HoleCountersink, HoleDepth, HoleTarget, SharedHoleTarget};
use geom::align::AlignHandle;
use geom::build::{Build, Opening, WallSpec};
use geom::face_prim::FacePrimKind;
use geom::{Axis3D, BBox, BoolOp, CustomMaterial, EndPoint, Geom, MaterialSpec, PointRef, PrimKind, SketchConstraint, SketchEntity, StepAssembly, StepImport, StoredTexture, Transform, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use doc::pattern::Pattern;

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
    pub(crate) fn target(&self) -> Option<HoleTarget> {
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

/// 全部建模修改的指令列舉（公開 API）：新增 variant 時要同步
/// CLI／MCP／skill 的指令對照與 execute 分派，漏分派會 unreachable。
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
    /// 新增或修改物件的互動節點（同一個物件只有一個），單筆 Undo。
    UpsertInteractNode {
        node: geom::interact::InteractNode,
    },
    DeleteInteractNode {
        id: String,
    },
    /// 取代整份互動積木（Blockly 的 JSON 文字），單筆 Undo；空字串或沒有內容的積木清掉。
    SetInteractLogic {
        workspace: String,
    },
    /// 取代鏡頭設定：存下的視角、開場鏡頭與玩家的操作限制，單筆 Undo。
    SetInteractCamera {
        setup: geom::interact::CameraSetup,
    },
    /// 取代目前場景的入口與觸發區，單筆 Undo；`logic` 有值時連互動積木一起取代。
    SetInteractPlaces {
        places: geom::interact::Places,
        logic: Option<String>,
    },
    /// 換掉人物的骨架與動作，單筆 Undo。
    SetRig {
        rig: geom::figure::Rig,
    },
    /// 裝上人形骨架，或照新的關節位置重裝，單筆 Undo。
    BuildFigure {
        plan: Box<doc::FigurePlan>,
    },
    /// 取代整份解說步驟，單筆 Undo。
    SetGuide {
        guide: geom::guide::Guide,
    },
    /// 把拖好的姿態寫回模型位置，節點記住新的值，單筆 Undo。
    ApplyInteractPose {
        values: geom::interact::Values,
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
    /// 智慧縮放（轉過的自由曲面／網格）：沿世界軸、以物體原點為基準套用
    /// 倍率與位移，目前方向併進幾何。適用條件見 `Doc::scales_on_world_axes`。
    SmartScaleWorld {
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
    /// 新增標記；`ids` 有值時同時歸到這個標記。
    AddTag {
        name: String,
        ids: Vec<String>,
    },
    RenameTag {
        id: String,
        name: String,
    },
    DeleteTag {
        id: String,
    },
    /// 整類物件一起關掉或打開顯示。
    SetTagHidden {
        id: String,
        hidden: bool,
    },
    /// 物件歸到一個標記；`None` 是拿掉標記。
    AssignTag {
        ids: Vec<String>,
        tag: Option<String>,
    },
    SetLocked {
        ids: Vec<String>,
        locked: bool,
    },
    /// 樓層，見 exec/storeys.rs。
    Storey(crate::StoreyEdit),
    /// 存檔的剖面，見 exec/sections.rs。
    Section(crate::SectionEdit),
    /// 圖紙，見 exec/sheets.rs。
    Sheet(crate::SheetEdit),
    /// 換掉物件的全部自訂屬性。
    SetProps {
        id: String,
        props: Vec<doc::Prop>,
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
    /// 一次新增多張草圖（剖面重建、多剖面放樣），整批一筆 Undo；完成後依序選取。
    /// `constrain` 有給容差（mm）時順便加自動約束；加不上的草圖照原樣建立。
    AddSketches {
        sketches: Vec<(Transform, Vec<SketchEntity>)>,
        constrain: Option<f64>,
    },
    /// 替草圖加上圖形看得出來的約束，見 `geom::sketch_auto`。
    AutoConstrain {
        sketch_id: String,
        tolerance: f64,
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
    /// 畫的線把面分成幾塊：放進面的輪廓當邊界，草圖從此跟著那一面。
    DivideFace {
        id: String,
        /// 使用者畫的線。
        entities: Vec<SketchEntity>,
        outline: Vec<SketchEntity>,
        face: FaceLink,
    },
    /// 換掉一個實體全部的單面材質。
    SetFacePaints { id: String, paints: Vec<geom::FacePaint> },
    /// 替草圖裡 `points` 所在的各塊上色；`None` 回復預設。
    SetRegionFill {
        id: String,
        points: Vec<Vec2>,
        color: Option<String>,
    },
    /// 橡皮擦：一筆劃過的物體與草圖線一起刪掉，只記一個復原步驟。
    /// `sketch_entities` 是（草圖 id，圖元 id 清單）；線上的約束一併移除，擦到沒有線的草圖整張刪除。
    Erase {
        ids: Vec<String>,
        sketch_entities: Vec<(String, Vec<String>)>,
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
        /// 差集時一起切的其他實體，見 `Session::solids_cut_through`。
        through: Vec<String>,
    },
    /// 把草圖的線拉成沒有厚度的面。
    ExtrudeLines {
        sketch_id: String,
        /// 圖元 id；空的是全部。
        lines: Vec<String>,
        /// 連同和這些線首尾相接的線一起拉。
        connected: bool,
        dist: f64,
    },
    /// 草圖的線變成牆；`consume` 是做完把草圖刪掉。
    BuildWalls {
        sketch_id: String,
        /// 圖元 id；空的是全部。
        lines: Vec<String>,
        spec: WallSpec,
        consume: bool,
    },
    /// 草圖的封閉區域變成樓板，`points` 每一點指出一塊。
    BuildSlabs {
        sketch_id: String,
        points: Vec<Vec2>,
        t: f64,
        /// 畫的線是樓板頂面。
        top: bool,
        consume: bool,
    },
    AddBuild {
        build: Box<Build>,
        t: Transform,
    },
    SetBuild {
        id: String,
        build: Box<Build>,
    },
    AddOpening {
        wall: String,
        opening: Opening,
    },
    SetOpening {
        id: String,
        opening: Opening,
    },
    /// 放置內建元件庫的家具（單筆 Undo）。
    AddComponent {
        component: String,
        t: Transform,
        name: Option<String>,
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
    /// 清除尺寸與文字標註；輔助線留著。
    ClearAnnotations,
    /// 清除全部輔助線。
    ClearConstruct,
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
    /// 新增場景並切過去。`copy_of` 是要複製的場景 id，`None` 是空的場景；
    /// `name` 省略時自動編號。
    /// `share` 為真時，複製出來的物件和來源場景共用模型（改了一起變）。
    AddScene {
        name: Option<String>,
        copy_of: Option<String>,
        share: bool,
    },
    /// 把目前場景的物件也放進場景 `scene`（共用模型）；`on` 為假時從那個場景移出。
    SetInScene {
        ids: Vec<String>,
        scene: String,
        on: bool,
    },
    /// 目前場景的這些物件改成獨立，不再跟著其他場景變。
    UnshareModels {
        ids: Vec<String>,
    },
    /// 刪除場景（至少留一個）；刪的是目前場景時切到隔壁。
    DeleteScene {
        id: String,
    },
    RenameScene {
        id: String,
        name: String,
    },
    /// 移到清單的第 `to` 個位置（0 起算）。
    MoveScene {
        id: String,
        to: usize,
    },
    /// 設成開場場景。
    SetStartScene {
        id: String,
    },
    /// 切換正在編輯的場景。只是換地方看，不進復原紀錄。
    SwitchScene {
        id: String,
    },
    /// 打開群組，直接編輯裡面的物件；不進復原紀錄。
    OpenGroup {
        id: String,
    },
    /// 合起打開中的群組；`all` 時連外層一起合起。
    CloseGroup {
        all: bool,
    },
    Undo,
    Redo,
}
