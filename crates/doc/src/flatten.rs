//! 攤平與爆炸顯示計算：flatten/flatten_display、爆炸偏移與箭頭、
//! 草圖顯示位置。僅供顯示，不改文件本身。
use geom::{Geom, Vec3};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::{DEFAULT_COLOR, t_to_mat, SharedHole, HoleSpec, PartLibrary, SceneNode, FlatSolid, FlatSketch, Doc, apply_holes, apply_shared_holes};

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


impl Doc {
    // 攤平是唯讀投影：組裝實例現組幾何、孔即時挖好，給顯示與運算用；
    // 不回寫 Doc，所以爆炸/隱藏等顯示狀態不污染文件本身。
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
                    paints: &s.paints,
                    world: parent * t_to_mat(&s.t),
                    top_id,
                    instance_id: None,
                    hidden: n.hidden(),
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
                            paints: &[],
                            world: w * DMat4::from_cols_array(&inst.matrix),
                            top_id,
                            instance_id: Some(&inst.id),
                            hidden: n.hidden() || inst.hidden,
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
                            paints: &[],
                            world: parent * t_to_mat(&i.t),
                            top_id,
                            // 它本身就是頂層節點，3D 點選走一般節點選取
                            instance_id: None,
                            hidden: n.hidden(),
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
    pub(crate) fn explode_items(&self) -> Vec<ExplodeItem> {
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
    pub(crate) fn explode_offsets(&self, percent: f64) -> HashMap<String, DVec3> {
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
}

/// 一個可爆炸實例的計算輸入（`Doc::explode_items` 收集，僅供顯示計算）。
pub(crate) struct ExplodeItem {
    pub(crate) id: String,
    pub(crate) assembly_id: Option<String>,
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
