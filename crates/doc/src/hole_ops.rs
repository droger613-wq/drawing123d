//! Doc 的孔方法：孔規格庫、單顆孔與共用孔的增刪改查，
//! 以及編輯零件場景的孔存回。
use geom::{BoolOp, Geom, SketchEntity, Vec2, Vec3};
use crate::scenes::{has_hole, uses_part};
use geom::sketch_constraints::SketchConstraint;
use glam::{DMat4, DVec3};
use crate::{new_id, HoleDepth, HoleFeature, SharedHole, SharedHoleFeature, SharedHoleTarget, HoleTarget, HoleCountersink, ThreadProfile, HoleSpec, SceneNode, Doc, translate_entities, entities_bbox_center, transform_hole, transform_shared_hole};

// 孔分三層：HoleSpec 是共用規格定義、HoleFeature 是某實體上的一顆孔、
// SharedHole 是跨實體共用的打孔定義；改定義會連動所有引用處。
impl Doc {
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
        walk(&mut self.nodes, part_id, old_holes, old_shared, new_holes, new_shared, world);
        self.edit_parked_nodes(&|n| uses_part(n, part_id), |nodes| {
            walk(nodes, part_id, old_holes, old_shared, new_holes, new_shared, world);
        });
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
        self.scene_nodes().map(|nodes| walk(nodes, spec_id)).sum::<usize>() + template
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
        let used = |n: &SceneNode| has_hole(n, |h| h.spec_id == from_spec_id);
        self.edit_parked_nodes(&used, |nodes| count += walk(nodes, from_spec_id, to_spec_id));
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
        self.scene_nodes().map(|nodes| walk(nodes, shared_id)).sum::<usize>() + template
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
}
