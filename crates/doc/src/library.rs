//! 零件庫型別與 Doc 的零件/Instance 方法（零件定義共用一份幾何，
//! Instance 以 id 引用）。
use geom::{Transform, Vec3};
use serde::{Deserialize, Serialize};
use crate::{new_id, AutoName, HoleFeature, SharedHole, SharedHoleFeature, SceneNode, Doc, is_false, clone_holes_fresh, clone_shared_holes_fresh};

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

// 零件庫是「定義」層：幾何只存一份，Instance 以 id 引用；
// 改定義＝所有引用一起變，這是零件庫與一般複製的根本差別。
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
    #[serde(default, skip_serializing_if = "crate::mark::Mark::is_empty")]
    pub mark: crate::mark::Mark,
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
    /// 自訂屬性（見 props.rs）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<crate::props::Prop>,
}


impl Doc {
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
        self.scene_nodes().map(|nodes| walk(nodes, part_id)).sum()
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
        let same = |n: &SceneNode| matches!(n, SceneNode::Assembly(a) if a.source_hash == source_hash);
        self.edit_parked_nodes(&same, |nodes| link(nodes, &source_hash, proto_id, &part_id));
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
        let (node_name, auto, t, color, hidden, holes, shared_holes, props, mark) = match self.find(solid_id) {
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
                s.props.clone(),
                s.mark.clone(),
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
                mark,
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
                props,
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
            self.scene_nodes().find_map(|nodes| find_shared(nodes, part_id)).unwrap_or_default()
        };
        let name = self.next_name(&base);
        let id = new_id("i");
        self.nodes.push(SceneNode::Instance(InstanceNode {
            mark: Default::default(),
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
            props: Vec::new(),
        }));
        Some(id)
    }
}
