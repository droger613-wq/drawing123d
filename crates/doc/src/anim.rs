//! 動畫段落與文件的接合（0.32.0）：從場景建立 [`AnimScene`]、以姿態覆寫
//! 顯示用的世界矩陣、段落的增刪改。姿態計算在 `geom::anim`，這裡不改模型。

use crate::{Doc, FlatSketch, FlatSolid, SceneNode, mat_to_t, t_to_mat};
use geom::anim::eval::{Evaluator, Poses, world_with};
use geom::anim::math::M4;
use geom::anim::path::sample_entity_adaptive;
use geom::anim::{AnimClip, AnimScene, AnimTarget, SceneNodeInfo, SketchSource, default_chord_tol};
use glam::{DMat4, DVec3};
use std::collections::HashMap;

/// 文件中可被動畫控制的物件：頂層或群組內的節點，以及組裝中的單一實例。
impl Doc {
    /// 由目前文件建立動畫用的場景資料（節點階層、靜止姿態、可當路徑的草圖圖元）。
    pub fn anim_scene(&self) -> AnimScene {
        self.anim_scene_with(true)
    }

    /// 只含節點階層與靜止姿態，不取樣草圖（錄製時每一步比對用，比較快）。
    pub fn anim_scene_nodes(&self) -> AnimScene {
        self.anim_scene_with(false)
    }

    fn anim_scene_with(&self, sketches: bool) -> AnimScene {
        fn walk(
            list: &[SceneNode],
            parent: Option<&AnimTarget>,
            parent_world: DMat4,
            sketches: bool,
            out: &mut AnimScene,
        ) {
            for n in list {
                let local = t_to_mat(n.transform());
                let world = parent_world * local;
                let me = AnimTarget::node(n.id());
                out.nodes.insert(
                    me.clone(),
                    SceneNodeInfo {
                        parent: parent.cloned(),
                        rest_local: local.to_cols_array(),
                        name: n.name().to_owned(),
                    },
                );
                match n {
                    SceneNode::Group(g) => walk(&g.children, Some(&me), world, sketches, out),
                    SceneNode::Assembly(a) => {
                        for inst in &a.instances {
                            out.nodes.insert(
                                AnimTarget::instance(&a.id, &inst.id),
                                SceneNodeInfo {
                                    parent: Some(me.clone()),
                                    rest_local: inst.matrix,
                                    name: inst.name.clone().unwrap_or_default(),
                                },
                            );
                        }
                    }
                    SceneNode::Sketch(sk) if sketches => {
                        let tol = default_chord_tol();
                        let entities = sk
                            .entities
                            .iter()
                            .map(|e| {
                                let pts = sample_entity_adaptive(e, tol)
                                    .into_iter()
                                    .map(|p| {
                                        world
                                            .transform_point3(DVec3::new(p[0], p[1], 0.0))
                                            .to_array()
                                    })
                                    .collect();
                                (
                                    entity_id(e).to_owned(),
                                    pts,
                                    geom::sketch::is_closed_entity(e),
                                )
                            })
                            .collect();
                        out.sketches.insert(
                            sk.id.clone(),
                            SketchSource {
                                owner: Some(me.clone()),
                                entities,
                            },
                        );
                    }
                    _ => {}
                }
            }
        }
        let mut out = AnimScene::default();
        walk(&self.nodes, None, DMat4::IDENTITY, sketches, &mut out);
        out
    }

    /// 爆炸圖在某百分比下各對象的世界位移，轉成動畫對象（爆炸轉動畫用）。
    /// 組裝實例對應實例對象，其他（零件庫 Instance、選取的頂層物件）對應節點。
    /// 依文件順序排列，零位移的也保留，交給呼叫端決定是否略過。
    pub fn explode_anim_offsets(&self, percent: f64) -> Vec<(AnimTarget, [f64; 3])> {
        let offsets = self.explode_offsets(percent);
        if offsets.is_empty() {
            return Vec::new();
        }
        self.explode_items()
            .into_iter()
            .filter_map(|it| {
                let off = offsets.get(&it.id)?;
                let target = match &it.assembly_id {
                    Some(a) => AnimTarget::instance(a, &it.id),
                    None => AnimTarget::node(&it.id),
                };
                Some((target, off.to_array()))
            })
            .collect()
    }

    pub fn anim_clip(&self, id: &str) -> Option<&AnimClip> {
        self.anim_clips.iter().find(|c| c.id == id)
    }

    pub fn anim_clip_mut(&mut self, id: &str) -> Option<&mut AnimClip> {
        self.anim_clips.iter_mut().find(|c| c.id == id)
    }

    /// 新增或取代段落（同 id 取代，保留位置）。
    pub fn upsert_anim_clip(&mut self, clip: AnimClip) {
        match self.anim_clips.iter_mut().find(|c| c.id == clip.id) {
            Some(c) => *c = clip,
            None => self.anim_clips.push(clip),
        }
    }

    pub fn remove_anim_clip(&mut self, id: &str) -> bool {
        let before = self.anim_clips.len();
        self.anim_clips.retain(|c| c.id != id);
        before != self.anim_clips.len()
    }

    /// 段落在時間 `t` 的姿態（含診斷）。找不到段落回 `None`。
    pub fn anim_pose(
        &self,
        clip_id: &str,
        t: f64,
    ) -> Option<(AnimScene, Poses, Vec<geom::anim::AnimDiag>)> {
        let clip = self.anim_clip(clip_id)?;
        let scene = self.anim_scene();
        let (poses, diags) = {
            let ev = Evaluator::new(&scene, clip);
            (ev.eval(t), ev.diags)
        };
        Some((scene, poses, diags))
    }

    /// 動畫目標底下的實體（含隱藏），位置是目前模型（不套動畫與爆炸）。
    /// 沿路徑移動用來算基準點（包圍盒中心）。
    pub fn anim_target_flats(&self, targets: &[AnimTarget]) -> Vec<FlatSolid<'_>> {
        let scene = self.anim_scene_nodes();
        let owners = self.instance_owner();
        self.flatten(true)
            .into_iter()
            .filter(|f| {
                let leaf = match f.instance_id.and_then(|i| owners.get(i).map(|a| (a, i))) {
                    Some((a, i)) => AnimTarget::instance(a, i),
                    None => AnimTarget::node(f.id),
                };
                targets.iter().any(|t| scene.is_ancestor_or_self(t, &leaf))
            })
            .collect()
    }

    /// 組裝實例 id → 組裝節點 id（FlatSolid 只帶實例 id）。
    pub(crate) fn instance_owner(&self) -> HashMap<String, String> {
        fn walk(list: &[SceneNode], out: &mut HashMap<String, String>) {
            for n in list {
                match n {
                    SceneNode::Group(g) => walk(&g.children, out),
                    SceneNode::Assembly(a) => {
                        for i in &a.instances {
                            out.insert(i.id.clone(), a.id.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut out = HashMap::new();
        walk(&self.nodes, &mut out);
        out
    }

    /// 顯示用攤平，套上動畫姿態（不套爆炸）。沒被動畫帶動的物件維持原位。
    pub fn flatten_posed(
        &self,
        include_hidden: bool,
        scene: &AnimScene,
        poses: &Poses,
    ) -> Vec<FlatSolid<'_>> {
        let mut out = self.flatten(include_hidden);
        if poses.local.is_empty() {
            return out;
        }
        let owners = self.instance_owner();
        let mut cache: HashMap<AnimTarget, Option<M4>> = HashMap::new();
        for flat in &mut out {
            let target = match flat.instance_id.and_then(|i| owners.get(i).map(|a| (a, i))) {
                Some((a, i)) => AnimTarget::instance(a, i),
                None => AnimTarget::node(flat.id),
            };
            if !affected(scene, poses, &target) {
                continue;
            }
            let w = *cache
                .entry(target.clone())
                .or_insert_with(|| world_with(scene, &poses.local, &target));
            if let Some(w) = w {
                flat.world = DMat4::from_cols_array(&w);
            }
        }
        out
    }

    /// 草圖的顯示用攤平，套上動畫姿態。
    pub fn sketches_posed(
        &self,
        include_hidden: bool,
        scene: &AnimScene,
        poses: &Poses,
    ) -> Vec<FlatSketch<'_>> {
        let mut out = self.sketches(include_hidden);
        if poses.local.is_empty() {
            return out;
        }
        for sk in &mut out {
            let target = AnimTarget::node(&sk.node.id);
            if affected(scene, poses, &target)
                && let Some(w) = world_with(scene, &poses.local, &target)
            {
                sk.world = DMat4::from_cols_array(&w);
            }
        }
        out
    }

    /// 把姿態寫回模型（「設為目前位置」）。回傳無法以位置／旋轉／縮放
    /// 表達（含斜切）而被近似的目標。
    pub fn apply_anim_pose(&mut self, poses: &Poses) -> Vec<AnimTarget> {
        let mut approx = Vec::new();
        for (target, m) in &poses.local {
            let m4 = DMat4::from_cols_array(m);
            match target {
                AnimTarget::Node { id } => {
                    let t = mat_to_t(m4);
                    if (t_to_mat(&t).to_cols_array().iter())
                        .zip(m.iter())
                        .any(|(a, b)| (a - b).abs() > 1e-6 * (1.0 + b.abs()))
                    {
                        approx.push(target.clone());
                    }
                    if let Some(n) = self.find_mut(id) {
                        *n.transform_mut() = t;
                    }
                }
                AnimTarget::Instance {
                    assembly_id,
                    instance_id,
                } => {
                    if let Some(SceneNode::Assembly(a)) = self.find_mut(assembly_id)
                        && let Some(i) = a.instances.iter_mut().find(|i| &i.id == instance_id)
                    {
                        i.matrix = *m;
                    }
                }
            }
        }
        approx
    }
}

/// 目標或其祖先是否受動畫控制。
fn affected(scene: &AnimScene, poses: &Poses, target: &AnimTarget) -> bool {
    poses.local.contains_key(target)
        || scene
            .ancestors(target)
            .iter()
            .any(|a| poses.local.contains_key(a))
}

fn entity_id(e: &geom::SketchEntity) -> &str {
    use geom::SketchEntity::*;
    match e {
        Line { id, .. }
        | Circle { id, .. }
        | Arc { id, .. }
        | Ellipse { id, .. }
        | Spline { id, .. } => id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::anim::{ActionKind, AnimAction, RefFrame, StartRule};
    use geom::{Geom, Transform};

    fn boxed(doc: &mut Doc, x: f64) -> String {
        let b = Geom::Prim {
            kind: geom::PrimKind::Box,
            params: geom::PrimKind::Box.default_params(),
        };
        let t = Transform {
            p: [x, 0.0, 0.0],
            ..Default::default()
        };
        doc.add_solid(b, t, "方塊", None)
    }

    fn clip(target: &str) -> AnimClip {
        AnimClip {
            id: crate::new_id("clip"),
            name: "拉出".into(),
            actions: vec![AnimAction {
                id: crate::new_id("act"),
                name: String::new(),
                targets: vec![AnimTarget::node(target)],
                frame: RefFrame::Parent,
                kind: ActionKind::Move {
                    delta: [0.0, 100.0, 0.0],
                },
                duration: 1.0,
                start: StartRule::AfterPrevious,
                delay: 0.0,
                easing: Default::default(),
                disabled: false,
                reversed: false,
                stop: None,
            }],
            start_poses: vec![],
            play: Default::default(),
        }
    }

    #[test]
    fn clips_roundtrip_and_bump_version() {
        let mut doc = Doc::default();
        let a = boxed(&mut doc, 0.0);
        let json0 = doc.to_project_json().unwrap();
        assert!(!json0.contains("anim_clips"));
        doc.upsert_anim_clip(clip(&a));
        let json = doc.to_project_json().unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["version"], 10);
        let data = Doc::parse_project_json(&json).unwrap();
        assert_eq!(data.anim_clips, doc.anim_clips);
        let newer = json.replacen("\"version\":10", "\"version\":14", 1);
        assert!(Doc::parse_project_json(&newer).is_err());
    }

    #[test]
    fn posed_flatten_moves_only_animated_parts_and_keeps_model() {
        let mut doc = Doc::default();
        let a = boxed(&mut doc, 0.0);
        let b = boxed(&mut doc, 50.0);
        let c2 = boxed(&mut doc, -80.0);
        let g = doc.group(&[a.clone(), c2], None).unwrap();
        let c = clip(&g);
        let cid = c.id.clone();
        doc.upsert_anim_clip(c);
        let (scene, poses, diags) = doc.anim_pose(&cid, 0.5).unwrap();
        assert!(diags.is_empty());
        let flat = doc.flatten_posed(true, &scene, &poses);
        let fa = flat.iter().find(|f| f.id == a).unwrap();
        let fb = flat.iter().find(|f| f.id == b).unwrap();
        let rest = doc.flatten(true);
        let ra = rest.iter().find(|f| f.id == a).unwrap();
        let moved = fa.world.transform_point3(DVec3::ZERO) - ra.world.transform_point3(DVec3::ZERO);
        assert!((moved - DVec3::new(0.0, 50.0, 0.0)).length() < 1e-9);
        assert_eq!(fb.world, rest.iter().find(|f| f.id == b).unwrap().world);
        // 文件本身沒動
        assert_eq!(doc.world_of(&a).unwrap(), ra.world);
        let posed_a = fa.world.transform_point3(DVec3::ZERO);
        drop(flat);
        drop(rest);
        // 設為目前位置後寫回模型
        let approx = doc.apply_anim_pose(&poses);
        assert!(approx.is_empty());
        let w = doc.world_of(&a).unwrap().transform_point3(DVec3::ZERO);
        assert!((w - posed_a).length() < 1e-9);
    }
}
