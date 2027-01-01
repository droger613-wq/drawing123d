//! 含動畫的 GLB／HTML 匯出規劃（規劃 6.1）：把文件攤成 glTF 節點階層、
//! 共用網格與各段動畫的關鍵影格。網格的三角化需要核心，由呼叫端
//! （engine 背景工作、automation）依 [`AnimExportPlan::meshes`] 完成後交給
//! `geom::glb::write_glb_scene`。

use crate::Doc;
use geom::anim::bake::{BakeOpts, BakedClip, bake_clip};
use geom::anim::math::{self, M4};
use geom::anim::{AnimDiag, AnimScene, AnimTarget, LoopMode};
use geom::figure::Script;
use geom::interact::draggable_node;
use geom::physics::BodyKind;
use geom::glb::{GlbAnimation, GlbChannel, GlbPath, GlbSceneNode};
use geom::{ExportFace, ExportItem};
use logic_ast::FieldKind;
use serde_json::{Value, json};
use std::collections::HashMap;

/// HTML 另外放進哪些互動內容。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interactive {
    /// 可拖動的節點。
    pub nodes: bool,
    /// 互動積木；積木要移動節點，所以會一起帶上節點與用到的動畫段落。
    pub logic: bool,
    /// 即時物理；放了用到物理的積木時一定會有。
    pub physics: bool,
    /// 開場鏡頭與轉動、縮放的限制。
    pub camera: bool,
    /// 解說步驟，會一起帶上它播放的動畫。
    pub guide: bool,
    /// 每個人物的骨架與全部動作，給遊戲專案播放。
    pub motions: bool,
}

/// 匯出規劃。
#[derive(Clone, Debug)]
pub struct AnimExportPlan {
    /// 不重複的網格（各零件自己的座標系，`world` 為單位矩陣）。
    pub meshes: Vec<ExportItem>,
    /// 2D 面；網格編號接在 `meshes` 後面。
    pub faces: Vec<ExportFace>,
    pub nodes: Vec<GlbSceneNode>,
    pub animations: Vec<GlbAnimation>,
    /// 各段取樣摘要（段落 id、名稱、長度、關鍵影格數）。
    pub clips: Vec<ClipSummary>,
    /// 互動節點的資料；沒要求或輸出的物件都不能拖時為 `None`。
    pub interact: Option<Value>,
    /// `interact` 還要補上物理的資料；形狀要核心，由呼叫端做（`automation::physics::viewer`）。
    pub physics: bool,
    /// 鏡頭的資料；沒要求或沒有設定時為 `None`。
    pub camera: Option<Value>,
    /// 人物的骨架與演出，步驟由 [`Doc::guide_viewer`] 補上；沒要求或沒有人物時為 `None`。
    pub acts: Option<Script>,
    /// 全部段落的診斷（含無法以 TRS 表示的目標）。
    pub diags: Vec<AnimDiag>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipSummary {
    pub id: String,
    pub name: String,
    pub source_length: f64,
    pub length: f64,
    pub loop_mode: LoopMode,
    pub keys: usize,
    /// 受控但沒有輸出的目標（隱藏、不在選取範圍或只有草圖）。
    pub skipped: Vec<AnimTarget>,
}

fn loop_name(m: LoopMode) -> &'static str {
    match m {
        LoopMode::Once => "once",
        LoopMode::Loop => "loop",
        LoopMode::PingPong => "ping_pong",
    }
}

impl Doc {
    /// 建立匯出規劃。`picked(top_id, id)` 決定哪些實體輸出（空選取時全部）；
    /// `clip_ids` 為空時只輸出靜態階層。找不到段落回錯誤。
    pub fn anim_export_plan(
        &self,
        clip_ids: &[String],
        picked: &dyn Fn(&str, &str) -> bool,
        opts: &BakeOpts,
    ) -> Result<AnimExportPlan, String> {
        self.scene_export_plan(clip_ids, picked, opts, Interactive::default())
    }

    /// 同 [`Self::anim_export_plan`]，另外帶上互動節點、積木，
    /// 以及會動、被別的物件接上或積木用到的 2D 面。
    pub fn scene_export_plan(
        &self,
        clip_ids: &[String],
        picked: &dyn Fn(&str, &str) -> bool,
        opts: &BakeOpts,
        content: Interactive,
    ) -> Result<AnimExportPlan, String> {
        let mut clips = Vec::with_capacity(clip_ids.len());
        for id in clip_ids {
            let clip = self
                .anim_clip(id)
                .or_else(|| self.anim_clips.iter().find(|c| &c.name == id))
                .ok_or_else(|| format!("找不到動畫段落：{id}"))?;
            if !clips
                .iter()
                .any(|c: &&geom::anim::AnimClip| c.id == clip.id)
            {
                clips.push(clip);
            }
        }
        let asked = clips.len();
        let logic = if content.logic { self.logic_setup() } else { None };
        let used = if logic.is_some() { self.logic_uses(&FieldKind::Clip) } else { Vec::new() };
        let told = self.guide_clips().filter(|_| content.guide);
        for clip in used.iter().filter_map(|id| self.anim_clip(id)).chain(told) {
            if !clips.iter().any(|c| c.id == clip.id) {
                clips.push(clip);
            }
        }
        let nodes_too = content.nodes || logic.is_some();
        let physics = content.physics || (logic.is_some() && self.logic_uses_physics());
        let interact = nodes_too || physics;
        let scene = self.anim_scene();
        let owners = self.instance_owner();
        let mut nodes: Vec<GlbSceneNode> = Vec::new();
        let mut index: HashMap<AnimTarget, usize> = HashMap::new();
        let mut meshes: Vec<ExportItem> = Vec::new();
        let mut mesh_keys: HashMap<String, usize> = HashMap::new();

        // 跟著骨頭動的網格各有自己的比重，不和別的物件共用
        let worn = self.worn_solids(content);

        let mut ensure = |t: &AnimTarget, nodes: &mut Vec<GlbSceneNode>| -> Option<usize> {
            let mut chain = scene.ancestors(t);
            chain.push(t.clone());
            let mut parent: Option<usize> = None;
            for a in chain {
                let info = scene.nodes.get(&a)?;
                let i = match index.get(&a) {
                    Some(&i) => i,
                    None => {
                        nodes.push(GlbSceneNode {
                            name: if info.name.is_empty() {
                                a.leaf_id().to_owned()
                            } else {
                                info.name.clone()
                            },
                            extras: Some(json!({ "d123": self.object_extras(&a, &info.name) })),
                            parent,
                            local: info.rest_local,
                            mesh: None,
                        });
                        index.insert(a.clone(), nodes.len() - 1);
                        nodes.len() - 1
                    }
                };
                parent = Some(i);
            }
            parent
        };

        for f in self.flatten(false) {
            if !picked(f.top_id, f.id) {
                continue;
            }
            let leaf = match f.instance_id.and_then(|i| owners.get(i).map(|a| (a, i))) {
                Some((a, i)) => AnimTarget::instance(a, i),
                None => AnimTarget::node(f.id),
            };
            let Some(node) = ensure(&leaf, &mut nodes) else {
                continue;
            };
            let custom = self.resolve_custom(f.mat).cloned();
            let textures = geom::referenced_textures(&self.textures, custom.as_ref());
            let paints = self.export_paints(f.paints);
            let key = format!(
                "{}|{}|{}|{:?}|{:?}|{:?}",
                worn.get(f.id).copied().unwrap_or_default(),
                geom::geom_key(&f.geom),
                f.color,
                f.mat,
                custom,
                paints.iter().map(|p| (&p.look, &p.custom)).collect::<Vec<_>>()
            );
            let mesh = *mesh_keys.entry(key).or_insert_with(|| {
                meshes.push(ExportItem {
                    name: f.name.clone().into_owned(),
                    world: math::IDENTITY,
                    geom: f.geom.clone().into_owned(),
                    color: f.color.clone().into_owned(),
                    mat: f.mat.cloned(),
                    custom,
                    textures,
                    paints,
                });
                meshes.len() - 1
            });
            // 實體相對目標節點的偏移（一般為單位矩陣）
            let world = f.world.to_cols_array();
            let offset: M4 = scene
                .rest_world(&leaf)
                .and_then(|w| math::inverse(&w))
                .map(|inv| math::mul(&inv, &world))
                .unwrap_or(math::IDENTITY);
            if nodes[node].mesh.is_none() && math::max_abs_diff(&offset, &math::IDENTITY) < 1e-9 {
                nodes[node].mesh = Some(mesh);
            } else {
                nodes.push(GlbSceneNode {
                    name: f.name.clone().into_owned(),
                    extras: None,
                    parent: Some(node),
                    local: offset,
                    mesh: Some(mesh),
                });
            }
        }
        let mut faces: Vec<ExportFace> = Vec::new();
        if interact {
            for (target, face) in self.interact_faces(&scene, picked, logic.is_some()) {
                let Some(node) = ensure(&target, &mut nodes) else {
                    continue;
                };
                nodes[node].mesh = Some(meshes.len() + faces.len());
                faces.push(face);
            }
        }
        if meshes.is_empty() && faces.is_empty() {
            return Err("沒有可以輸出的實體".into());
        }

        // 骨頭接在全部物件後面
        let acts = self.figure_script(content, &scene, &mut nodes, &index);

        let mut animations = Vec::new();
        let mut summaries = Vec::new();
        let mut diags = Vec::new();
        for (n, clip) in clips.into_iter().enumerate() {
            let baked: BakedClip = bake_clip(&scene, clip, opts);
            let mut channels = Vec::new();
            let mut skipped = Vec::new();
            for tr in &baked.tracks {
                let Some(&node) = index.get(&tr.target) else {
                    skipped.push(tr.target.clone());
                    continue;
                };
                channels.push(GlbChannel {
                    node,
                    path: GlbPath::Translation,
                    times: tr.translation.times.clone(),
                    values: tr.translation.values.iter().flatten().copied().collect(),
                });
                channels.push(GlbChannel {
                    node,
                    path: GlbPath::Rotation,
                    times: tr.rotation.times.clone(),
                    values: tr.rotation.values.iter().flatten().copied().collect(),
                });
                channels.push(GlbChannel {
                    node,
                    path: GlbPath::Scale,
                    times: tr.scale.times.clone(),
                    values: tr.scale.values.iter().flatten().copied().collect(),
                });
            }
            summaries.push(ClipSummary {
                id: baked.id.clone(),
                name: baked.name.clone(),
                source_length: baked.source_length,
                length: baked.length,
                loop_mode: baked.loop_mode,
                keys: baked.key_count(),
                skipped,
            });
            diags.extend(baked.diags.iter().cloned());
            animations.push(GlbAnimation {
                name: if baked.name.is_empty() {
                    baked.id.clone()
                } else {
                    baked.name.clone()
                },
                channels,
                extras: json!({
                    "d123_clip_id": baked.id,
                    "d123_loop_mode": loop_name(baked.loop_mode),
                    "d123_source_length": baked.source_length,
                    "d123_length": baked.length,
                    "d123_export_repeats": baked.export_repeats,
                    // 只給積木或解說播放，不列在段落選單
                    "d123_logic_only": n >= asked,
                }),
                compact: false,
            });
        }
        let mut setup = interact
            .then(|| geom::interact::viewer_setup(&scene, &self.interact, &index, logic.is_some() || physics))
            .flatten();
        if let Some(out) = setup.as_mut().filter(|_| !nodes_too) {
            out["nodes"] = json!([]);
        }
        if let (Some(out), Some(mut logic)) = (&mut setup, logic) {
            for (i, c) in summaries.iter().enumerate() {
                if let Some(clip) = logic["clips"].get_mut(&c.id) {
                    clip["index"] = i.into();
                }
            }
            out["logic"] = logic;
        }
        Ok(AnimExportPlan {
            meshes,
            faces,
            nodes,
            animations,
            clips: summaries,
            physics: physics && setup.is_some(),
            interact: setup,
            camera: if content.camera { self.camera_viewer(&index) } else { None },
            acts,
            diags,
        })
    }

    /// 鏡頭的資料；錄的時候為主的物件另外記它在模型檔的編號，沒有互動內容也找得到它。
    fn camera_viewer(&self, index: &HashMap<AnimTarget, usize>) -> Option<Value> {
        let mut out = self.interact.camera.viewer()?;
        let path = self.interact.camera.start_shot().and_then(|s| s.path.as_ref());
        if let Some(about) = path.and_then(|p| p.about.as_ref()) {
            let node = index.iter().find(|(t, _)| geom::interact::object_id(t) == about.object).map(|(_, n)| *n);
            out["start"]["about"]["node"] = json!(node);
        }
        Some(out)
    }

    /// 有沒有會掉落或等著被碰的物件，不用積木也能跑物理。
    pub fn physics_moves(&self) -> bool {
        let scene = self.anim_scene();
        let moves = |k: BodyKind| matches!(k, BodyKind::Dynamic | BodyKind::WakeOnHit);
        self.physics.bodies.iter().any(|b| moves(b.kind) && scene.nodes.contains_key(&b.target))
    }

    /// 可見的 2D 面，加上會跟著節點動、被接上或積木用到的草圖；其他草圖只是作圖線，不輸出。
    fn interact_faces(
        &self,
        scene: &AnimScene,
        picked: &dyn Fn(&str, &str) -> bool,
        logic: bool,
    ) -> Vec<(AnimTarget, ExportFace)> {
        let named = if logic { [self.logic_uses(&FieldKind::Object), self.logic_uses(&FieldKind::Target)].concat() } else { Vec::new() };
        self.sketches(false)
            .into_iter()
            .filter(|s| picked(s.top_id, &s.node.id))
            .filter_map(|s| {
                let target = AnimTarget::node(&s.node.id);
                let used = s.node.face_contours.is_some()
                    || named.contains(&s.node.id)
                    || draggable_node(scene, &self.interact, &target).is_some()
                    || self.interact.nodes.iter().any(|n| n.attach.as_ref() == Some(&target));
                used.then(|| {
                    let face = ExportFace {
                        name: s.node.name.clone(),
                        entities: s.node.region_entities().into_owned(),
                        contours: s.node.face_contours.clone(),
                    };
                    (target, face)
                })
            })
            .collect()
    }
}
