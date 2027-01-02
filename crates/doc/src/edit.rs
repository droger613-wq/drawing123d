//! Doc 的編輯方法：草圖實體、變換、顏色/材質、群組、複製貼上、
//! 布林建立與標註。
use crate::annot::{Annotation, AnnotationKind};
use geom::{BoolOp, CustomMaterial, Geom, MaterialSpec, Operand, SketchEntity, StoredTexture, Transform, Vec2, Vec3};
use geom::sketch_constraints::SketchConstraint;
use glam::{DMat4, DQuat, DVec3};
use std::collections::{BTreeMap, HashMap, HashSet};
use crate::{DEFAULT_COLOR, new_id, t_to_mat, mat_to_t, SolidNode, GroupNode, SceneNode, Doc, bool_name_key};

/// 整棵節點樹換新 id（節點、組裝實例與孔），`map` 記下舊 id → 新 id。
pub(crate) fn reid(n: &mut SceneNode, map: &mut HashMap<String, String>) {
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

impl Doc {
    pub fn set_sketch_entities(&mut self, id: &str, entities: Vec<SketchEntity>) -> bool {
        if let Some(SceneNode::Sketch(sk)) = self.find_mut(id) {
            sk.entities = entities;
            sk.face_contours = None;
            true
        } else {
            false
        }
    }

    /// 線條從此會在交點互相切開（新畫的草圖）。
    pub fn set_sketch_split(&mut self, id: &str) {
        if let Some(SceneNode::Sketch(sk)) = self.find_mut(id) {
            sk.split = true;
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
                    s.paints.clear();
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
                    s.paints.clear();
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
                        s.mats().any(|m| m.custom.as_deref() == Some(id)),
                    ),
                    SceneNode::Group(g) => walk(&g.children, id),
                    _ => 0,
                })
                .sum()
        }
        self.scene_nodes().map(|nodes| walk(nodes, id)).sum()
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
    pub(crate) fn nodes_need_custom_material_format(&self) -> bool {
        fn walk(nodes: &[SceneNode]) -> bool {
            nodes.iter().any(|n| match n {
                SceneNode::Solid(s) => {
                    s.mats().any(|m| m.custom.is_some()) || s.geom.has_uv()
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
        let tags_off = self.tags.iter().any(|t| t.hidden);
        for n in &mut self.nodes {
            if n.hidden() {
                n.set_hidden(false);
                shown.push(n.id().to_owned());
            }
        }
        if tags_off {
            self.tags.iter_mut().for_each(|t| t.hidden = false);
            self.refresh_tags();
        }
        if self.storeys.list.iter().any(|s| s.hidden) {
            let _ = self.show_storey(None);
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
            opening: None,
            mark: Default::default(),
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
            rig: None,
            props: Vec::new(),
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
            if let SceneNode::Solid(s) = &mut ch
                && g.rig.is_some()
            {
                s.skin = None;
            }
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
    // 複製一律換新 id（節點與孔都是）：id 是引用鍵，重用會讓
    // Instance/孔引用指到錯誤對象；名稱編號也跟著重新配。
    pub(crate) fn clone_fresh(&mut self, src: &[SceneNode]) -> Vec<SceneNode> {
        fn rehost(n: &mut SceneNode, map: &HashMap<String, String>) {
            match n {
                SceneNode::Sketch(k) => {
                    if let Some(new) = k.host_id.as_ref().and_then(|h| map.get(h)) {
                        k.host_id = Some(new.clone());
                    }
                }
                SceneNode::Group(g) => {
                    if let Some(o) = &mut g.opening {
                        o.host = o.host.take().map(|h| map.get(&h).cloned().unwrap_or(h));
                    }
                    g.children.iter_mut().for_each(|c| rehost(c, map));
                }
                SceneNode::Solid(s) => {
                    if let Some(geom::build::Build::Roof(r)) = &mut s.build {
                        r.host = r.host.take().and_then(|h| map.get(&h).cloned());
                    }
                }
                // 組裝的 parent 已在 reid 時 remap
                SceneNode::Assembly(_) | SceneNode::Instance(_) => {}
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
            // 複本要能馬上搬走
            n.mark_mut().locked = false;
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
}

impl Doc {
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
        let shared = self.absorb_models(ids);
        let props = ids.first().and_then(|id| self.get(id)).map(|n| n.props().to_vec()).unwrap_or_default();
        let sid = new_id("s");
        self.rehost_faces(ids, &sid, &t);
        let paints = self.paints_of(ids, &t);
        self.remove(ids);
        self.links.extend(shared.map(|key| (sid.clone(), key)));
        let (name, auto) = self.next_auto(bool_name_key(op), &format!("{}實體", op.display_name()));
        let pos = first_idx.min(self.nodes.len());
        self.nodes.insert(
            pos,
            SceneNode::Solid(SolidNode {
                build: None,
                mark: Default::default(),
                id: sid.clone(),
                name,
                auto: Some(auto),
                t,
                geom,
                color,
                mat,
                paints,
                hidden: false,
                holes: Vec::new(),
                shared_holes: Vec::new(),
                skin: None,
                props,
            }),
        );
        sid
    }

    /// 從最上層實體 `id` 減去 `tool`，保留它的 id、名稱、材質與仍連著規格的孔。
    pub fn cut_solid(&mut self, id: &str, tool: &Geom, t: &Transform) -> Result<(), String> {
        let mut staging = self.clone();
        let Some(SceneNode::Solid(s)) = staging.get_mut(id) else {
            return Err("找不到目標物體".into());
        };
        // 孔的位置在縮放前的座標；縮放過的實體改把孔併進形狀
        let keep_holes = s.t.s == [1.0; 3];
        if keep_holes {
            s.holes.clear();
            s.shared_holes.clear();
        }
        let tool = staging.add_solid(tool.clone(), t.clone(), "", None);
        let (geom, t, ..) = staging.make_boolean(BoolOp::Cut, &[id.to_owned(), tool])?;
        if let Some(SceneNode::Solid(s)) = self.get_mut(id) {
            (s.geom, s.t) = (geom, t);
            if !keep_holes {
                s.holes.clear();
                s.shared_holes.clear();
            }
        }
        Ok(())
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
}
