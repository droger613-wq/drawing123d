//! 互動節點與文件的接合：增刪改、清掉失效的節點、把姿態寫回模型。
//! 姿態計算在 `geom::interact`。

use crate::Doc;
use geom::anim::eval::Poses;
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{CameraSetup, InteractNode, InteractSetup, TrackShape, Values, chain_through, evaluate};

impl Doc {
    /// 各節點在 `values` 下的姿態；沒列出的節點維持模型目前的位置。
    pub fn interact_pose(&self, values: &Values) -> (AnimScene, Poses) {
        let scene = self.anim_scene_nodes();
        let poses = evaluate(&scene, &self.interact, values);
        (scene, poses)
    }

    /// 新增或取代節點；同一個物件只留一個。驗證失敗時文件不變。
    pub fn set_interact_node(&mut self, node: InteractNode) -> Result<bool, String> {
        let scene = self.anim_scene_nodes();
        if !scene.nodes.contains_key(&node.target) {
            return Err("找不到要加節點的物件".into());
        }
        let mut next = self.interact.clone();
        match next.nodes.iter().position(|n| n.id == node.id || n.target == node.target) {
            Some(i) => next.nodes[i] = node,
            None => next.nodes.push(node),
        }
        next.validate()?;
        next.check_attach(&scene)?;
        let changed = next != self.interact;
        self.interact = next;
        Ok(changed)
    }

    pub fn remove_interact_node(&mut self, id: &str) -> bool {
        let before = self.interact.nodes.len();
        self.interact.nodes.retain(|n| n.id != id);
        before != self.interact.nodes.len()
    }

    /// 取代鏡頭設定。不正確時文件不變；回傳有沒有改變。
    pub fn set_interact_camera(&mut self, setup: CameraSetup) -> Result<bool, String> {
        setup.validate()?;
        let changed = setup != self.interact.camera;
        self.interact.camera = setup;
        Ok(changed)
    }

    /// 物件被刪除後清掉它的節點；接在它身上的改成不接任何物件。
    pub fn prune_interact(&mut self) {
        if self.interact.is_empty() {
            return;
        }
        if self.group_open() {
            // 打開中的群組還在，只是拆開了
            let mut closed = self.closed().into_owned();
            closed.prune_interact();
            self.interact = closed.interact;
            return;
        }
        let scene = self.anim_scene_nodes();
        let alive = |t: &AnimTarget| scene.nodes.contains_key(t);
        // 路徑所在的物件刪掉後，路徑也就不在了
        let on_path = |n: &InteractNode| n.track.is_none() || n.attach.as_ref().is_none_or(&alive);
        self.interact.nodes.retain(|n| alive(&n.target) && on_path(n));
        for n in &mut self.interact.nodes {
            n.attach = n.attach.take().filter(alive);
        }
        for e in &mut self.interact.places.entries {
            e.object = e.object.take().filter(alive);
        }
    }

    /// 草圖裡的一條線，加上端點相連的其他線；`entity` 省略時取第一條。
    pub fn sketch_track(&self, sketch: &str, entity: Option<&str>) -> Result<TrackShape, String> {
        let scene = self.anim_scene();
        let source = scene.sketches.get(sketch).ok_or("找不到草圖裡的線")?;
        let picked = match entity {
            Some(id) => source.entities.iter().position(|e| e.0 == id),
            None => (!source.entities.is_empty()).then_some(0),
        };
        let lines: Vec<_> = source.entities.iter().map(|e| e.1.clone()).collect();
        Ok(TrackShape::Path(chain_through(&lines, picked.ok_or("找不到草圖裡的線")?)))
    }

    /// 把 `values` 的姿態寫回模型，節點記住新的值。固定的自由度不變、超出範圍的收回範圍內。
    /// 回傳（有沒有改變, 含斜切而近似的物件數）。
    pub fn apply_interact_pose(&mut self, values: &Values) -> Result<(bool, usize), String> {
        if values.values().flatten().any(|v| !v.is_finite()) {
            return Err("自由度的值必須是有限數值".into());
        }
        let next = clamped(&self.interact, values);
        let used: Values = next.nodes.iter().map(|n| (n.id.clone(), n.value)).collect();
        let (_, poses) = self.interact_pose(&used);
        if next == self.interact && poses.local.is_empty() {
            return Ok((false, 0));
        }
        let approx = self.apply_anim_pose(&poses).len();
        self.interact = next;
        Ok((true, approx))
    }
}

fn clamped(setup: &InteractSetup, values: &Values) -> InteractSetup {
    let mut out = setup.clone();
    for n in &mut out.nodes {
        let Some(v) = values.get(&n.id) else { continue };
        for (i, dof) in n.dofs.iter().enumerate().filter(|(_, d)| d.is_open()) {
            n.value[i] = dof.clamp(v[i]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::interact::{CameraShot, Dof, Preset};
    use geom::{Geom, PrimKind, Transform};
    use glam::DVec3;

    fn boxed(doc: &mut Doc, x: f64) -> String {
        let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        doc.add_solid(g, Transform { p: [x, 0.0, 0.0], ..Default::default() }, "方塊", None)
    }

    fn hinge(id: &str, target: &str) -> InteractNode {
        let mut n = InteractNode::new(id, AnimTarget::node(target));
        n.dofs = Preset::Hinge.dofs();
        n
    }

    fn at(doc: &Doc, id: &str) -> DVec3 {
        doc.world_of(id).unwrap().transform_point3(DVec3::ZERO)
    }

    #[test]
    fn file_roundtrip_uses_version_12_only_when_needed() {
        let mut doc = Doc::default();
        let a = boxed(&mut doc, 0.0);
        assert!(!doc.to_project_json().unwrap().contains("interact"));
        doc.set_interact_node(hinge("node_1", &a)).unwrap();
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":12"), "{json}");
        let data = Doc::parse_project_json(&json).unwrap();
        assert_eq!(data.interact, doc.interact);
        let mut back = Doc::default();
        back.load_data(data);
        assert_eq!(back.interact, doc.interact);
        let newer = json.replacen("\"version\":12", "\"version\":22", 1);
        assert!(Doc::parse_project_json(&newer).is_err());
        doc.remove_interact_node("node_1");
        assert!(doc.to_project_json().unwrap().contains("\"version\":2"));
    }

    #[test]
    fn applying_a_pose_moves_the_model_once() {
        let mut doc = Doc::default();
        let a = boxed(&mut doc, 10.0);
        let mut n = hinge("node_1", &a);
        n.p = [-10.0, 0.0, 0.0];
        n.dofs[5] = Dof::Range { min: 0.0, max: 90.0 };
        doc.set_interact_node(n).unwrap();
        let v = Values::from([("node_1".to_owned(), [5.0, 0.0, 0.0, 0.0, 0.0, 120.0])]);
        assert_eq!(doc.apply_interact_pose(&v).unwrap(), (true, 0));
        // 超出範圍停在 90 度；固定的 X 平移不變
        assert!((at(&doc, &a) - DVec3::new(0.0, 10.0, 0.0)).length() < 1e-9);
        assert_eq!(doc.interact.nodes[0].value, [0.0, 0.0, 0.0, 0.0, 0.0, 90.0]);
        assert_eq!(doc.apply_interact_pose(&v).unwrap(), (false, 0));
        let back = Values::from([("node_1".to_owned(), [0.0; 6])]);
        doc.apply_interact_pose(&back).unwrap();
        assert!((at(&doc, &a) - DVec3::new(10.0, 0.0, 0.0)).length() < 1e-9);
    }

    #[test]
    fn deleting_objects_drops_their_nodes_and_links() {
        let mut doc = Doc::default();
        let (a, b) = (boxed(&mut doc, 0.0), boxed(&mut doc, 50.0));
        doc.set_interact_node(hinge("node_1", &a)).unwrap();
        let mut n = hinge("node_2", &b);
        n.attach = Some(AnimTarget::node(&a));
        doc.set_interact_node(n).unwrap();
        doc.remove(&[a]);
        doc.prune_interact();
        assert_eq!(doc.interact.nodes.len(), 1);
        assert!(doc.interact.nodes[0].attach.is_none());
    }

    #[test]
    fn bad_nodes_leave_the_document_alone() {
        let mut doc = Doc::default();
        let (a, b) = (boxed(&mut doc, 0.0), boxed(&mut doc, 50.0));
        assert!(doc.set_interact_node(hinge("node_1", "gone")).is_err());
        let mut first = hinge("node_1", &a);
        first.attach = Some(AnimTarget::node(&b));
        doc.set_interact_node(first).unwrap();
        let mut second = hinge("node_2", &b);
        second.attach = Some(AnimTarget::node(&a));
        assert!(doc.set_interact_node(second).is_err());
        assert_eq!(doc.interact.nodes.len(), 1);
    }

    #[test]
    fn cameras_are_saved_as_version_15_and_bad_ones_are_refused() {
        let mut doc = Doc::default();
        let shot = |fov| CameraShot { id: "cam_1".into(), name: "開場".into(), pos: [0.0, -300.0, 80.0], target: [0.0; 3], fov, flat: fov == 36.0, roll: 0.0, path: None };
        let setup = |fov| CameraSetup { shots: vec![shot(fov)], start: Some("cam_1".into()), ..Default::default() };
        assert!(doc.set_interact_camera(setup(35.0)).unwrap());
        assert!(!doc.set_interact_camera(setup(35.0)).unwrap(), "沒有改變");
        assert!(!doc.to_project_json().unwrap().contains("flat"), "立體的檔案內容照舊");
        doc.set_interact_camera(setup(36.0)).unwrap();
        let flat = doc.to_project_json().unwrap();
        assert!(flat.contains("\"flat\":true"));
        assert_eq!(Doc::parse_project_json(&flat).unwrap().interact, doc.interact);
        doc.set_interact_camera(setup(35.0)).unwrap();
        assert!(doc.set_interact_camera(setup(0.0)).is_err());
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":15"), "{json}");
        assert_eq!(Doc::parse_project_json(&json).unwrap().interact, doc.interact);
        assert!(Doc::parse_project_json(&json.replace("\"start\":\"cam_1\"", "\"start\":\"x\"")).is_err());
        // 錄下的移動：版本 16，舊版不會打開後存掉
        let mut moving = setup(35.0);
        let path = r#"{"about":{"object":"s_1","at":[1.0,2.0,3.0]},"frames":[[0.0,0.0,-300.0,80.0,0.0,0.0,0.0,0.0],[1.5,10.0,-300.0,80.0,0.0,0.0,0.0,12.0]]}"#;
        moving.shots[0].path = Some(serde_json::from_str(path).unwrap());
        doc.set_interact_camera(moving).unwrap();
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":16"), "{json}");
        assert_eq!(Doc::parse_project_json(&json).unwrap().interact, doc.interact);
        doc.set_interact_camera(CameraSetup::default()).unwrap();
        assert!(!doc.to_project_json().unwrap().contains("camera"));
    }

    #[test]
    fn a_path_is_saved_as_version_13_and_goes_away_with_its_object() {
        use geom::interact::{TrackShape, set_track};
        let mut doc = Doc::default();
        let (a, b) = (boxed(&mut doc, 0.0), boxed(&mut doc, 50.0));
        let mut n = InteractNode::new("node_1", AnimTarget::node(&a));
        let line = TrackShape::Path(vec![[0.0, 0.0, 0.0], [100.0, 0.0, 0.0]]);
        let scene = doc.anim_scene_nodes();
        set_track(&scene, &mut n, Some(AnimTarget::node(&b)), &line, [0.0; 3], true).unwrap();
        doc.set_interact_node(n).unwrap();
        let v = Values::from([("node_1".to_owned(), [30.0, 0.0, 0.0, 0.0, 0.0, 0.0])]);
        assert_eq!(doc.apply_interact_pose(&v).unwrap(), (true, 0));
        assert!((at(&doc, &a) - DVec3::new(30.0, 0.0, 0.0)).length() < 1e-9);
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":13"));
        assert_eq!(Doc::parse_project_json(&json).unwrap().interact, doc.interact);
        doc.remove(&[b]);
        doc.prune_interact();
        assert!(doc.interact.is_empty());
    }
}
