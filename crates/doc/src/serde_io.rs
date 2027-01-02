//! .d123 存讀檔：DocData/ProjectFile、版本遷移與 id 去重、
//! Undo/Redo 的 History。格式演進只動這裡。
use crate::annot::Annotation;
use crate::scenes::{SceneSet, check_interact};
use geom::figure::Rig;
use geom::{CustomMaterial, LengthUnit, StoredTexture};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use crate::{new_id, HoleFeature, SharedHoleFeature, HoleSpec, PartLibrary, SceneNode, ExplodeOverride, EXPLODE_PERCENT_MAX, Doc, is_zero, ID_SEQ, NODE_AUTO_KEYS};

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

/// 一個場景裡所有的 id。
fn reserve_content(
    nodes: &[SceneNode],
    annotations: &[Annotation],
    clips: &[geom::anim::AnimClip],
    interact: &geom::interact::InteractSetup,
) {
    fn reserve_actions(list: &[geom::anim::AnimAction]) {
        for a in list {
            reserve_id(&a.id);
            if let geom::anim::ActionKind::Group { children } = &a.kind {
                reserve_actions(children);
            }
        }
    }
    reserve_ids(nodes);
    for x in annotations {
        reserve_id(&x.id);
    }
    for n in &interact.nodes {
        reserve_id(&n.id);
    }
    for id in interact.places.entries.iter().map(|e| &e.id).chain(interact.places.zones.iter().map(|z| &z.id)) {
        reserve_id(id);
    }
    for c in clips {
        reserve_id(&c.id);
        reserve_actions(&c.actions);
    }
}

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
    /// 標記清單，跨場景。舊檔沒有此欄位時為空；空時不寫入。含此資料升版 21。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<crate::Tag>,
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
    /// 互動節點：物件能怎麼被拖動。舊檔沒有此欄位時為空；空時不寫入。含此資料升版 12。
    #[serde(default, skip_serializing_if = "geom::interact::InteractSetup::is_empty")]
    pub interact: geom::interact::InteractSetup,
    /// 正在編輯的場景裡，和其他場景共用模型的物件（物件 id → 共用編號）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub links: BTreeMap<String, String>,
    /// 正在編輯的場景的樓層。沒有時不寫入；含此資料升版 21。
    #[serde(default, skip_serializing_if = "crate::Storeys::is_empty")]
    pub storeys: crate::Storeys,
    /// 正在編輯的場景存檔的剖面。舊檔沒有此欄位時為空；沒有時不寫入；含此資料升版 21。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<crate::SectionView>,
    /// 正在編輯的場景的圖紙。舊檔沒有此欄位時為空；沒有時不寫入；含此資料升版 21。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<crate::Sheet>,
    /// 解說步驟，跨場景。舊檔沒有此欄位時為空；空時不寫入。含此資料升版 18。
    #[serde(default, skip_serializing_if = "geom::guide::Guide::is_empty")]
    pub guide: geom::guide::Guide,
    /// 場景清單與沒在編輯的場景。檔案裡放在 `ProjectFile::scenes`，復原紀錄另外共用一份。
    #[serde(skip)]
    pub scenes: SceneSet,
    /// 人物的骨架與動作，跨場景（見 figure.rs）。檔案裡放在 `ProjectFile::rigs`，復原紀錄另外共用一份。
    #[serde(skip)]
    pub rigs: Vec<Arc<Rig>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectFile {
    pub format: String,
    pub version: u32,
    pub units: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// 正在編輯的場景，加上整份檔案共用的零件庫、孔規格與材質。
    pub doc: DocData,
    /// 多個場景時的清單與其他場景（版本 17）；只有一個沒取名的場景時不寫入。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenes: Option<SceneSet>,
    /// 人物的骨架與動作（版本 19）；沒有人物時不寫入。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rigs: Vec<Arc<Rig>>,
}


impl Doc {
    pub fn to_data(&self) -> DocData {
        DocData {
            nodes: self.closed_nodes(),
            annotations: self.annotations.clone(),
            part_library: self.part_library.clone(),
            hole_specs: self.hole_specs.clone(),
            explode_percent: self.explode_percent,
            explode_ids: self.explode_ids.clone(),
            explode_overrides: self.explode_overrides.clone(),
            tags: self.tags.clone(),
            display_unit: self.display_unit,
            custom_materials: self.custom_materials.clone(),
            textures: self.textures.clone(),
            anim_clips: self.anim_clips.clone(),
            physics: self.physics.clone(),
            interact: self.interact.clone(),
            links: self.links.clone(),
            storeys: self.storeys.clone(),
            sections: self.sections.clone(),
            sheets: self.sheets.clone(),
            guide: self.guide.clone(),
            scenes: self.scenes.clone(),
            rigs: self.rigs.clone(),
        }
    }

    /// 載入文件內容；回傳因 id 重複而換號的物體與標註數（舊版存出的檔可能有重複）。
    // 讀檔的相容層：舊版欄位遷移、id 去重與流水號推進都在這裡收尾，
    // 讓後續編輯面對的永遠是現行格式；新格式演進也只動這一帶。
    pub fn load_data(&mut self, data: DocData) -> usize {
        self.nodes = data.nodes;
        self.open.clear();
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
        self.interact = data.interact;
        self.guide = data.guide;
        self.rigs = data.rigs;
        self.rigs.iter().for_each(|r| reserve_id(&r.id));
        self.scenes = data.scenes.repaired();
        self.tags = data.tags;
        self.tags.iter().for_each(|t| reserve_id(&t.id));
        self.storeys = data.storeys;
        self.sections = data.sections;
        self.sheets = data.sheets;
        self.refresh_tags();
        self.links = data.links;
        self.reserve_scene_ids();
        self.guide.steps.iter().for_each(|s| reserve_id(&s.id));
        reserve_content(&self.nodes, &self.annotations, &self.anim_clips, &self.interact);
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
        for m in &self.custom_materials {
            reserve_id(&m.id);
        }
        for t in &self.textures {
            reserve_id(&t.id);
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

    /// 場景、共用編號與收起來的場景用過的 id，之後不再發出。
    fn reserve_scene_ids(&self) {
        for key in self.scenes.parked().flat_map(|c| c.links.values()).chain(self.links.values()) {
            reserve_id(key);
        }
        for slot in self.scenes.list() {
            reserve_id(&slot.id);
        }
        for c in self.scenes.parked() {
            reserve_content(&c.nodes, &c.annotations, &c.anim_clips, &c.interact);
        }
        let floors = self.scenes.parked().map(|c| &c.storeys).chain([&self.storeys]);
        floors.flat_map(|s| s.list()).for_each(|s| reserve_id(&s.id));
        let views = self.scenes.parked().map(|c| &c.sections).chain([&self.sections]);
        views.flat_map(|v| v.iter()).for_each(|v| reserve_id(&v.id));
        let sheets = self.scenes.parked().map(|c| &c.sheets).chain([&self.sheets]);
        for sheet in sheets.flat_map(|s| s.iter()) {
            reserve_id(&sheet.id);
            sheet.views.iter().for_each(|v| reserve_id(&v.id));
        }
    }

    pub fn to_project_json(&self) -> Result<String, String> {
        if self.group_open() {
            return self.closed().to_project_json();
        }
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
        // 版本 22 才認得圖紙尺寸：0.63.0 讀到會忽略 dims、存回就遺失。
        // 版本 21 才認得標記、鎖定、樓層、存檔的剖面與圖紙、貼在面上的草圖、區塊顏色、單面材質與分面的曲面：舊版讀到會忽略、存回就遺失。
        // 版本 20 才認得自訂屬性：舊版讀到會忽略、存回就遺失。
        // 版本 19 才認得人物的骨架與動作：舊版讀到會忽略、存回就遺失。
        // 版本 18 才認得解說步驟：舊版讀到會忽略、存回就遺失。
        // 版本 17 才認得多個場景與入口、觸發區：0.51.2 讀到只剩正在編輯的場景、存回就遺失其他的。
        // 版本 16 才認得錄下的鏡頭移動與傾斜：0.50.2 讀到會忽略、存回就遺失。
        // 版本 15 才認得鏡頭：0.45.0 讀到會忽略、存回就遺失。
        // 版本 14 才認得互動積木：0.42.0 讀到會忽略、存回就遺失。
        // 版本 13 才認得沿路徑或面移動：0.41.0 讀到會忽略，物件變成不能動。
        // 版本 12 才認得互動節點：舊版讀到會忽略、存回就遺失。
        // 版本 11 才認得物理設定與取樣烘焙動作（0.35.0）：舊版讀到
        // physics 會忽略、Sampled 動作無法解析，所以含任一升 11。
        // 版本 10 才認得動畫段落（0.32.0）：舊版讀到會忽略 anim_clips、
        // 存回遺失錄下的動作，所以含段落升 10 讓舊版明確拒絕。
        let has_sampled = self.anim_clips.iter().any(|c| {
            c.actions
                .iter()
                .any(|a| matches!(a.kind, geom::anim::ActionKind::Sampled { .. }))
        });
        let scenes = (!self.scenes.is_plain()).then(|| self.scenes.clone());
        let rigs = self.used_rigs();
        let split = solids.iter().any(|f| f.geom.has_split_nurbs());
        let version = if self.has_sheet_dims() {
            22
        } else if self.has_face_sketches() || self.has_face_paints() || self.has_marks() || self.has_storeys() || self.has_sections() || self.has_sheets() || self.has_builds() || split {
            21
        } else if self.has_props() {
            20
        } else if !rigs.is_empty() {
            19
        } else if !self.guide.is_empty() {
            18
        } else if scenes.is_some() || !self.interact.places.is_empty() {
            17
        } else if self.interact.camera.has_motion() {
            16
        } else if !self.interact.camera.is_empty() {
            15
        } else if !self.interact.logic.is_empty() {
            14
        } else if self.interact.nodes.iter().any(|n| n.track.is_some()) {
            13
        } else if !self.interact.is_empty() {
            12
        } else if !self.physics.is_empty() || has_sampled {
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
                // 只剩一個場景就沒有可共用的對象
                links: if self.scenes.list().len() > 1 { self.links.clone() } else { Default::default() },
                ..self.to_data()
            },
            scenes,
            rigs,
        };
        serde_json::to_string(&proj).map_err(|e| format!("專案檔序列化失敗：{e}"))
    }

    pub fn parse_project_json(text: &str) -> Result<DocData, String> {
        let fixed = fix_roof_kind(text);
        let mut p: ProjectFile = serde_json::from_str(fixed.as_deref().unwrap_or(text))
            .map_err(|_| "檔案格式不正確（不是 Drawing123D 專案檔）".to_owned())?;
        if p.format != "Drawing123D" && p.format != "Design123" {
            return Err("檔案格式不正確（不是 Drawing123D 專案檔）".into());
        }
        if p.version > 22 {
            return Err("這個專案檔是較新版本建立的，無法開啟".into());
        }
        // 檔案內座標永遠是 mm（顯示單位存在 doc.display_unit）；
        // units 不是 mm 的檔案無法正確解讀，明確拒絕而不是默默縮放錯。
        if p.units != "mm" {
            return Err(format!("這個專案檔的單位是 {}，不是 mm，無法開啟", p.units));
        }
        check_interact(&p.doc.interact)?;
        p.doc.storeys.check()?;
        crate::section_view::check_sections(&p.doc.sections)?;
        crate::sheet::check_sheets(&p.doc.sheets, &p.doc.sections, &p.doc.storeys)?;
        p.doc.guide.validate()?;
        crate::figure::check_rigs(&p.rigs)?;
        p.doc.rigs = p.rigs;
        if let Some(scenes) = p.scenes {
            scenes.check()?;
            p.doc.scenes = scenes;
        }
        Ok(p.doc)
    }
}

/// 0.62.0 之後的開發版把屋頂形式也存成 `kind`，和類別撞名而讀不回來；改名後照常讀。
/// 字串內容裡的引號會跳脫，這段不會改到名稱或文字。
fn fix_roof_kind(text: &str) -> Option<String> {
    const BAD: &str = r#""kind":"roof","kind":"#;
    text.contains(BAD).then(|| text.replace(BAD, r#""kind":"roof","form":"#))
}

// Undo/Redo 用整份 Doc 快照而非操作反演：文件不大、正確性優先；
// Command 執行前 push 一份，復原就是換回快照。
// 沒在編輯的場景與人物的骨架以 `Arc` 共用，不轉成文字，步數多也不會隨場景數變大。
#[derive(Clone)]
struct Step {
    doc: String,
    scenes: SceneSet,
    rigs: Vec<Arc<Rig>>,
}

impl Step {
    fn of(data: &DocData) -> Option<Self> {
        Some(Self { doc: serde_json::to_string(data).ok()?, scenes: data.scenes.clone(), rigs: data.rigs.clone() })
    }

    fn data(self) -> Option<DocData> {
        let data: DocData = serde_json::from_str(&self.doc).ok()?;
        Some(DocData { scenes: self.scenes, rigs: self.rigs, ..data })
    }
}

#[derive(Clone)]
pub struct History {
    undo_stack: Vec<Step>,
    redo_stack: Vec<Step>,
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
        if let Some(s) = Step::of(doc) {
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
        if let Some(cur) = Step::of(current) {
            self.redo_stack.push(cur);
        }
        prev.data()
    }

    pub fn redo(&mut self, current: &DocData) -> Option<DocData> {
        let next = self.redo_stack.pop()?;
        if let Some(cur) = Step::of(current) {
            self.undo_stack.push(cur);
        }
        next.data()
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
