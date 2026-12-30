//! 互動積木與文件的接合：寫入前檢查格式，列出積木可以用的物件、節點與段落。

use crate::Doc;
use crate::anim_export::Interactive;
use crate::places::zones_setup;
use geom::anim::timing::clip_duration;
use geom::anim::{AnimClip, AnimScene, AnimTarget, LoopMode};
use geom::interact::{CameraSetup, InteractNode, InteractSetup, Locals, Places, PlayData, Track, clip_pose};
use logic_ast::{Block, Category, FieldKind, LoadError, References, Shape, Workspace};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// 自由度在積木裡的代碼，順序同 [`InteractNode::dofs`]。
pub const LOGIC_AXES: [&str; geom::interact::AXES] = ["tx", "ty", "tz", "rx", "ry", "rz"];

/// 物件在積木裡的寫法：組裝裡的零件是「組裝編號/零件編號」。
pub fn logic_object(target: &AnimTarget) -> String {
    geom::interact::object_id(target)
}

/// 積木可以控制的方向。沿面移動的節點沒有好懂的數值，不能用；沿路徑的只有路徑長度。
pub fn logic_axes(node: &InteractNode) -> Vec<&'static str> {
    if node.track.as_ref().is_some_and(|t| t.path_length().is_none()) {
        return Vec::new();
    }
    LOGIC_AXES.iter().zip(&node.dofs).filter(|(_, d)| d.is_open()).map(|(a, _)| *a).collect()
}

impl Doc {
    /// 取代互動積木。格式不對時文件不變；回傳有沒有改變。
    pub fn set_interact_logic(&mut self, text: &str) -> Result<bool, String> {
        let next = if text.is_empty() {
            String::new()
        } else {
            let ws = Workspace::from_json(text).map_err(|e| match e {
                LoadError::TooDeep => "積木接得太長或包太多層",
                LoadError::Syntax(_) | LoadError::NotBlocks(_) => "積木資料的格式不正確",
            })?;
            if ws == Workspace::default() { String::new() } else { ws.to_json() }
        };
        let changed = next != self.interact.logic;
        self.interact.logic = next;
        Ok(changed)
    }

    /// 積木可以用的物件、節點與動畫段落，用來檢查積木。
    pub fn logic_references(&self) -> References {
        let nodes = &self.interact.nodes;
        let on_path = |n: &&InteractNode| n.track.as_ref().and_then(Track::path_length).is_some();
        References {
            objects: self.anim_scene_nodes().nodes.keys().map(logic_object).collect(),
            nodes: nodes
                .iter()
                .map(|n| (n.id.clone(), logic_axes(n).into_iter().map(str::to_owned).collect()))
                .collect(),
            paths: nodes.iter().filter(on_path).map(|n| n.id.clone()).collect(),
            clips: self.anim_clips.iter().map(|c| c.id.clone()).collect(),
            shots: self.interact.camera.shots.iter().map(|s| s.id.clone()).collect(),
            zones: self.interact.places.zones.iter().map(|z| z.id.clone()).collect(),
            entries: self.destinations().into_iter().map(|d| d.0).collect(),
        }
    }

    /// 有沒有會執行的積木（至少一個啟用中的事件）。
    pub fn has_logic(&self) -> bool {
        let ws = Workspace::from_json(&self.interact.logic).unwrap_or_default();
        ws.stacks.iter().filter_map(|s| s.first()).any(|b| b.shape() == Some(Shape::Event) && !b.disabled())
    }

    /// 執行積木要的資料：產生的程式、節點的範圍、動畫段落的長度。沒有積木時是 `None`。
    /// 試玩與匯出的 HTML 用同一份，格式見 `logic-run` 的 `runtime.js`。
    pub fn logic_setup(&self) -> Option<Value> {
        self.has_logic().then(|| self.play_setup())
    }

    /// 同 [`Doc::logic_setup`]，沒有積木也照樣給：從別的場景走進來時，節點仍然可以拖。
    pub fn play_setup(&self) -> Value {
        let ws = Workspace::from_json(&self.interact.logic).unwrap_or_default();
        let nodes: Map<String, Value> = self.interact.nodes.iter().map(|n| (n.id.clone(), node_setup(n))).collect();
        let clips: Map<String, Value> = self.anim_clips.iter().map(|c| (c.id.clone(), clip_setup(c))).collect();
        let mut out = json!({ "code": logic_ast::generate(&ws), "nodes": nodes, "clips": clips });
        if let Some(physics) = physics_setup(&ws) {
            out["physics"] = physics;
        }
        // 只帶積木用到的鏡頭；沒勾「鏡頭」匯出時也移得過去
        let used = self.logic_uses(&FieldKind::Shot);
        let shots = used.iter().filter_map(|id| self.interact.camera.shot(id));
        let plays = |id: &str| ws.blocks().iter().any(|b| b.kind == "d123_camera_play" && !b.disabled() && b.text("SHOT") == id);
        let shots: Map<String, Value> = shots.map(|s| (s.id.clone(), s.viewer(plays(&s.id)))).collect();
        if !shots.is_empty() {
            out["shots"] = shots.into();
        }
        if ws.blocks().iter().any(|b| !b.disabled() && b.def().is_some_and(|d| d.category == Category::Sound)) {
            out["sound"] = true.into();
        }
        if let Some(pad) = pad_setup(&ws) {
            out["pad"] = pad;
        }
        if let Some(zones) = zones_setup(&ws, &self.interact.places) {
            out["zones"] = zones;
        }
        if !self.interact.places.own_vars.is_empty() {
            out["own"] = json!(self.interact.places.own_vars);
        }
        out
    }

    /// 有沒有會用到物理的積木。
    pub fn logic_uses_physics(&self) -> bool {
        self.has_logic() && Workspace::from_json(&self.interact.logic).is_ok_and(|ws| physics_setup(&ws).is_some())
    }

    /// 積木欄位裡選了的動畫段落與物件。
    pub(crate) fn logic_uses(&self, want: &FieldKind) -> Vec<String> {
        let ws = Workspace::from_json(&self.interact.logic).unwrap_or_default();
        let blocks = ws.blocks().into_iter().filter(|b| !b.disabled());
        let mut out: Vec<String> = Vec::new();
        for b in blocks {
            let fields = b.def().map(|d| d.fields.as_slice()).unwrap_or_default();
            for f in fields.iter().filter(|f| f.kind == *want) {
                let id = b.text(&f.name);
                if !out.iter().any(|x| x == id) {
                    out.push(id.to_owned());
                }
            }
        }
        out
    }

    /// 段落播到 `time` 時各物件的姿態；`released` 的節點已改由積木或手移動，不列入。
    pub fn logic_clip_pose(&self, scene: &AnimScene, id: &str, time: f64, released: &[String]) -> Locals {
        self.anim_clip(id).map_or_else(Locals::new, |clip| clip_pose(scene, &self.interact, clip, time, released))
    }

    /// 有「被點擊」事件的物件。
    pub fn logic_clickable(&self) -> Vec<String> {
        let ws = Workspace::from_json(&self.interact.logic).unwrap_or_default();
        let heads = ws.stacks.iter().filter_map(|s| s.first());
        heads.filter(|b| b.kind == "d123_on_click" && !b.disabled()).map(|b| b.text("OBJ").to_owned()).collect()
    }

    /// 在別的程式裡執行互動要的資料；沒有能動的節點、積木與物理時是 `None`。
    /// 物理的形狀要核心，由呼叫端補上（`automation::physics::viewer`）。
    pub fn play_data(&self, content: Interactive) -> Option<PlayData> {
        let logic = if content.logic { self.logic_setup() } else { None };
        let nodes = content.nodes && self.interact.nodes.iter().any(InteractNode::movable);
        let opening = content.camera && self.interact.camera.start_shot().is_some_and(|s| s.path.is_some());
        if logic.is_none() && !nodes && !content.physics && !opening {
            return None;
        }
        let mut setup = InteractSetup { logic: String::new(), places: Places::default(), ..self.interact.clone() };
        if logic.is_none() && !content.nodes {
            setup.nodes.clear();
        }
        if !content.camera {
            // 積木仍然移得過去，只是不從開場鏡頭開始、不限制玩家
            setup.camera = CameraSetup { shots: setup.camera.shots, ..CameraSetup::default() };
        }
        let used = if logic.is_some() { self.logic_uses(&FieldKind::Clip) } else { Vec::new() };
        let mut out = PlayData {
            setup,
            clips: used.iter().filter_map(|id| self.anim_clip(id)).cloned().collect(),
            clickable: if logic.is_some() { self.logic_clickable() } else { Vec::new() },
            logic,
            ..PlayData::default()
        };
        out.set_scene(self.anim_scene());
        Some(out)
    }
}

fn node_setup(n: &InteractNode) -> Value {
    let mut out = json!({ "value": n.value, "dofs": n.dofs });
    if let Some((length, _)) = n.track.as_ref().and_then(Track::path_length) {
        out["length"] = length.into();
    }
    out
}

/// 積木會向物理問的事與會動的物件；沒用到物理是 `None`。`touching` 第二項空白是地面。
fn physics_setup(ws: &Workspace) -> Option<Value> {
    // 第一人稱用物理走路
    let is_physics = |b: &&&Block| b.kind == "d123_camera_first" || b.def().is_some_and(|d| d.category == Category::Physics);
    let blocks = ws.blocks();
    let used: Vec<&Block> = blocks.iter().filter(|b| !b.disabled()).filter(is_physics).copied().collect();
    if used.is_empty() {
        return None;
    }
    let of = |kind: &str| used.iter().filter(move |b| b.kind == kind).collect::<Vec<_>>();
    let speeds: BTreeSet<&str> = of("d123_speed").iter().map(|b| b.text("OBJ")).collect();
    let mut touching: BTreeSet<(&str, &str)> = of("d123_touching").iter().map(|b| (b.text("OBJ"), b.text("OTHER"))).collect();
    touching.extend(of("d123_touching_ground").iter().map(|b| (b.text("OBJ"), "")));
    let moves = ["d123_set_body", "d123_camera_first", "d123_shoot"].iter().flat_map(|kind| of(kind));
    let moves: BTreeSet<&str> = moves.map(|b| b.text("OBJ")).collect();
    Some(json!({ "speeds": speeds, "touching": touching, "moves": moves }))
}

/// 畫面上要放的搖桿與按鈕；都沒用到是 `None`。
fn pad_setup(ws: &Workspace) -> Option<Value> {
    let blocks = ws.blocks();
    let used = || blocks.iter().filter(|b| !b.disabled());
    let stick = used().any(|b| matches!(b.kind.as_str(), "d123_stick" | "d123_stick_drive" | "d123_camera_first"));
    let mut buttons: Vec<&str> = Vec::new();
    for name in used().filter(|b| b.kind == "d123_on_button").map(|b| b.text("LABEL")) {
        if !name.is_empty() && !buttons.contains(&name) {
            buttons.push(name);
        }
    }
    let has = |kind: &str| used().any(|b| b.kind == kind);
    let mut out = json!({ "stick": stick, "buttons": buttons });
    // 第一人稱又會發射的，正中央要有準星
    if has("d123_shoot") && has("d123_camera_first") {
        out["aim"] = true.into();
    }
    (stick || !buttons.is_empty()).then_some(out)
}

/// 往返播放的一輪是去加回，和匯出的動畫相同。
fn clip_setup(c: &AnimClip) -> Value {
    let mode = c.play.loop_mode;
    let turns = if mode == LoopMode::PingPong { 2.0 } else { 1.0 };
    json!({ "length": clip_duration(c) * turns, "loop": mode != LoopMode::Once })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_export::Interactive;
    use geom::anim::bake::BakeOpts;
    use geom::interact::{CameraAbout, CameraPath, CameraShot, Preset};
    use geom::{Geom, PrimKind, Transform};

    #[test]
    fn blocks_are_saved_as_version_14_and_checked_first() {
        let mut doc = Doc::default();
        let text = r#"{"blocks":{"languageVersion":0,"blocks":[{"type":"d123_go_home","id":"a"}]}}"#;
        assert_eq!(doc.set_interact_logic(text), Ok(true));
        assert_eq!(doc.set_interact_logic(text), Ok(false));
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":14"), "{json}");
        assert_eq!(Doc::parse_project_json(&json).unwrap().interact, doc.interact);
        assert!(doc.set_interact_logic("{").is_err() && doc.set_interact_logic("[]").is_err());
        assert!(doc.interact.logic.contains("d123_go_home"), "壞資料不能蓋掉原來的");
        assert_eq!(doc.set_interact_logic("{}"), Ok(true));
        assert!(doc.to_project_json().unwrap().contains("\"version\":2"));
    }

    #[test]
    fn physics_blocks_say_what_they_ask_for() {
        let mut doc = Doc::default();
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/physics.json")).unwrap();
        let want = json!({ "speeds": ["s_ball"], "touching": [["s_ball", ""], ["s_ball", "s_wall"]], "moves": ["s_ball"] });
        assert!(doc.logic_uses_physics());
        assert_eq!(doc.logic_setup().unwrap()["physics"], want);
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/door.json")).unwrap();
        assert!(!doc.logic_uses_physics() && doc.logic_setup().unwrap().get("physics").is_none());
    }

    #[test]
    fn the_pad_lists_the_stick_and_each_button_once() {
        let mut doc = Doc::default();
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/follow.json")).unwrap();
        assert_eq!(doc.logic_setup().unwrap()["pad"], json!({ "stick": true, "buttons": ["跳"] }));
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/door.json")).unwrap();
        assert!(doc.logic_setup().unwrap().get("pad").is_none());
    }

    #[test]
    fn walking_brings_physics_and_the_stick() {
        let mut doc = Doc::default();
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/first.json")).unwrap();
        let setup = doc.logic_setup().unwrap();
        assert_eq!(setup["physics"], json!({ "speeds": [], "touching": [], "moves": ["s_me"] }));
        assert_eq!(setup["pad"], json!({ "stick": true, "buttons": [] }));
    }

    #[test]
    fn a_shot_object_can_move() {
        let mut doc = Doc::default();
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/shoot.json")).unwrap();
        assert_eq!(doc.logic_setup().unwrap()["physics"], json!({ "speeds": [], "touching": [], "moves": ["s_ball"] }));
    }

    #[test]
    fn only_programs_with_sound_open_the_speaker() {
        let mut doc = Doc::default();
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/sound.json")).unwrap();
        assert_eq!(doc.logic_setup().unwrap()["sound"], json!(true));
        doc.set_interact_logic(include_str!("../../logic-ast/tests/samples/door.json")).unwrap();
        assert!(doc.logic_setup().unwrap().get("sound").is_none());
    }

    #[test]
    fn shooting_in_first_person_shows_a_crosshair() {
        let block = |kind: &str| format!(r#"{{"type":"{kind}","id":"{kind}"}}"#);
        let aim = |kinds: &[&str]| {
            let mut doc = Doc::default();
            let blocks: Vec<String> = ["d123_on_start"].iter().chain(kinds).map(|k| block(k)).collect();
            doc.set_interact_logic(&format!(r#"{{"blocks":{{"blocks":[{}]}}}}"#, blocks.join(","))).unwrap();
            doc.logic_setup().unwrap()["pad"]["aim"] == json!(true)
        };
        assert!(aim(&["d123_camera_first", "d123_shoot"]));
        assert!(!aim(&["d123_camera_first"]) && !aim(&["d123_stick_drive", "d123_shoot"]));
    }

    #[test]
    fn blocks_survive_deleting_the_last_object() {
        let mut doc = Doc::default();
        let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        let id = doc.add_solid(g, Transform::default(), "門", None);
        let mut node = InteractNode::new("node_1", AnimTarget::node(&id));
        node.dofs = Preset::Hinge.dofs();
        doc.set_interact_node(node).unwrap();
        let text = format!(
            r#"{{"blocks":{{"blocks":[{{"type":"d123_on_click","id":"a","fields":{{"OBJ":"{id}","AGAIN":"ignore"}},
            "next":{{"block":{{"type":"d123_go_home","id":"b"}}}}}}]}}}}"#
        );
        doc.set_interact_logic(&text).unwrap();
        let ws = Workspace::from_json(&doc.interact.logic).unwrap();
        let refs = doc.logic_references();
        assert!(refs.nodes["node_1"].contains("rz") && refs.paths.is_empty());
        assert_eq!(logic_ast::check(&ws, &refs), []);
        doc.remove(&[id]);
        doc.prune_interact();
        assert_eq!(logic_ast::check(&ws, &doc.logic_references())[0].kind, logic_ast::IssueKind::Missing);
        assert!(!doc.interact.logic.is_empty());
    }

    #[test]
    fn exported_blocks_bring_the_nodes_and_clips_they_use() {
        let mut doc = Doc::default();
        let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        let id = doc.add_solid(g, Transform::default(), "門", None);
        let mut node = InteractNode::new("node_1", AnimTarget::node(&id));
        node.dofs = Preset::Hinge.dofs();
        doc.set_interact_node(node).unwrap();
        for (clip, name) in [("clip_1", "開門"), ("clip_2", "沒用到")] {
            doc.upsert_anim_clip(AnimClip {
                id: clip.into(),
                name: name.into(),
                actions: Vec::new(),
                start_poses: Vec::new(),
                play: Default::default(),
            });
        }
        let export = |doc: &Doc, clips: &[String], nodes, logic| {
            doc.scene_export_plan(clips, &|_, _| true, &BakeOpts::default(), Interactive { nodes, logic, ..Default::default() }).unwrap()
        };
        assert!(!doc.has_logic() && doc.logic_setup().is_none());
        assert!(export(&doc, &[], false, true).interact.is_none(), "沒有積木就沒有互動內容");
        doc.set_interact_logic(
            r#"{"blocks":{"blocks":[{"type":"d123_on_start","id":"a","fields":{"AGAIN":"ignore"},
            "next":{"block":{"type":"d123_play_clip","id":"b","fields":{"CLIP":"clip_1","WAIT":"end"}}}}]}}"#,
        )
        .unwrap();
        assert_eq!(doc.logic_uses(&FieldKind::Clip), ["clip_1"]);

        let plan = export(&doc, &[], false, true);
        let setup = plan.interact.unwrap();
        assert_eq!(setup["logic"]["clips"]["clip_1"]["index"], 0);
        assert_eq!(setup["logic"]["nodes"]["node_1"]["dofs"][5]["kind"], "free");
        assert!(setup["logic"]["code"].as_str().unwrap().contains("clip_1"));
        assert_eq!((&setup["nodes"][0]["id"], &setup["objects"][0]["id"]), (&json!("node_1"), &json!(id)));
        assert_eq!(plan.animations.len(), 1, "只帶用到的段落");
        assert_eq!(plan.animations[0].extras["d123_logic_only"], true);

        let both = export(&doc, &["clip_2".to_owned(), "clip_1".to_owned()], true, true);
        assert_eq!(both.interact.unwrap()["logic"]["clips"]["clip_1"]["index"], 1);
        assert!(both.animations.iter().all(|a| a.extras["d123_logic_only"] == false));
        assert!(export(&doc, &[], true, false).interact.unwrap().get("logic").is_none(), "可以只放節點");
    }

    #[test]
    fn play_data_holds_only_what_runs() {
        let mut doc = Doc::default();
        let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        let id = doc.add_solid(g, Transform::default(), "門", None);
        let all = Interactive { nodes: true, logic: true, camera: true, ..Default::default() };
        assert!(doc.play_data(all).is_none(), "沒有會動的東西");
        let mut node = InteractNode::new("node_1", AnimTarget::node(&id));
        node.dofs = Preset::Hinge.dofs();
        doc.set_interact_node(node).unwrap();
        let lock = CameraSetup { lock_turn: true, ..Default::default() };
        doc.set_interact_camera(lock).unwrap();
        let plain = doc.play_data(Interactive { nodes: true, ..Default::default() }).unwrap();
        assert!(plain.logic.is_none() && !plain.setup.camera.lock_turn);
        assert_eq!(plain.objects.len(), 1);
        let falling = doc.play_data(Interactive { physics: true, ..Default::default() }).unwrap();
        assert!(falling.setup.nodes.is_empty() && falling.objects.len() == 1, "只要物理時不帶節點");
        doc.set_interact_logic(&format!(
            r#"{{"blocks":{{"blocks":[{{"type":"d123_on_click","id":"a","fields":{{"OBJ":"{id}","AGAIN":"ignore"}}}}]}}}}"#
        ))
        .unwrap();
        let full = doc.play_data(all).unwrap();
        assert!(full.logic.is_some() && full.setup.logic.is_empty() && full.setup.camera.lock_turn);
        assert_eq!(full.clickable, [id]);
    }

    #[test]
    fn a_recorded_opening_plays_without_anything_else() {
        let mut doc = Doc::default();
        let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        let id = doc.add_solid(g, Transform::default(), "門", None);
        let shot = |id: &str, path| CameraShot {
            id: id.into(),
            name: id.into(),
            pos: [0.0, -500.0, 0.0],
            target: [0.0; 3],
            fov: 40.0,
            flat: false,
            roll: 0.0,
            path,
        };
        let path = CameraPath {
            about: Some(CameraAbout { object: id.clone(), first: false, at: [0.0; 3], carry: false }),
            frames: vec![[0.0, 0.0, -500.0, 0.0, 0.0, 0.0, 0.0, 0.0], [1.0, 9.0, -500.0, 0.0, 0.0, 0.0, 0.0, 0.0]],
        };
        let camera = CameraSetup { shots: vec![shot("a", None), shot("b", Some(path))], start: Some("a".into()), ..Default::default() };
        doc.set_interact_camera(camera.clone()).unwrap();
        let only = Interactive { camera: true, ..Default::default() };
        assert!(doc.play_data(only).is_none(), "開場不會動");
        doc.set_interact_camera(CameraSetup { start: Some("b".into()), ..camera }).unwrap();
        let data = doc.play_data(only).unwrap();
        assert!(data.logic.is_none() && data.objects.len() == 1);
        let plan = doc.scene_export_plan(&[], &|_, _| true, &BakeOpts::default(), only).unwrap();
        let start = &plan.camera.unwrap()["start"];
        assert_eq!(start["frames"].as_array().unwrap().len(), 2);
        assert!(plan.nodes[start["about"]["node"].as_u64().unwrap() as usize].name.contains("門"));

        // 只有要播的才帶上取樣
        let blocks = |kind: &str| {
            format!(r#"{{"blocks":{{"blocks":[{{"type":"d123_on_start","id":"e","fields":{{"AGAIN":"ignore"}},
            "next":{{"block":{{"type":"{kind}","id":"p","fields":{{"SHOT":"b"}}}}}}}}]}}}}"#)
        };
        doc.set_interact_logic(&blocks("d123_camera_play")).unwrap();
        assert!(doc.logic_setup().unwrap()["shots"]["b"]["frames"].is_array());
        doc.set_interact_logic(&blocks("d123_camera_to")).unwrap();
        assert_eq!(doc.logic_setup().unwrap()["shots"]["b"].get("frames"), None);
    }
}
