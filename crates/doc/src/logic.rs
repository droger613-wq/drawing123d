//! 互動積木與文件的接合：寫入前檢查格式，列出積木可以用的物件、節點與段落。

use crate::Doc;
use geom::anim::AnimTarget;
use geom::interact::{InteractNode, Track};
use logic_ast::{LoadError, References, Workspace};

/// 自由度在積木裡的代碼，順序同 [`InteractNode::dofs`]。
pub const LOGIC_AXES: [&str; geom::interact::AXES] = ["tx", "ty", "tz", "rx", "ry", "rz"];

/// 物件在積木裡的寫法：組裝裡的零件是「組裝編號/零件編號」。
pub fn logic_object(target: &AnimTarget) -> String {
    match target {
        AnimTarget::Node { id } => id.clone(),
        AnimTarget::Instance { assembly_id, instance_id } => format!("{assembly_id}/{instance_id}"),
    }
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::interact::Preset;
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
}
