//! 場景清單的操作。場景可以寫 id 或名稱。

use super::Op;
use crate::{ApiError, Code};
use doc::Doc;
use serde_json::{Value, json};
use session::Command;

fn find(doc: &Doc, key: &str, field: &str) -> Result<String, ApiError> {
    let list = doc.scenes().list();
    let slot = list.iter().find(|s| s.id == key).or_else(|| list.iter().find(|s| s.label() == key));
    slot.map(|s| s.id.clone()).ok_or_else(|| {
        ApiError::new(Code::NotFound, "找不到這個場景")
            .with_field(field)
            .with_hint("用 info 的 scenes 查場景的 id 與名稱")
    })
}

/// 場景操作轉成指令；不是場景操作時是 `None`。
pub fn command(doc: &Doc, op: &Op) -> Option<Result<Command, ApiError>> {
    let scene = |key: &str| find(doc, key, "id");
    Some(match op {
        Op::SceneAdd { name, copy_id } => copy_id
            .as_deref()
            .map(|key| find(doc, key, "copy_id"))
            .transpose()
            .map(|copy_of| Command::AddScene { name: name.clone(), copy_of }),
        Op::SceneDelete { id } => scene(id).map(|id| Command::DeleteScene { id }),
        Op::SceneRename { id, name } => scene(id).map(|id| Command::RenameScene { id, name: name.clone() }),
        Op::SceneMove { id, index } => scene(id).map(|id| Command::MoveScene { id, to: *index }),
        Op::SceneStart { id } => scene(id).map(|id| Command::SetStartScene { id }),
        Op::SceneSwitch { id } => scene(id).map(|id| Command::SwitchScene { id }),
        _ => return None,
    })
}

/// `info` 的 `scenes`。`objects` 只列目前場景的物件，這裡列出每個場景有幾個。
pub fn scenes_json(doc: &Doc) -> Value {
    let set = doc.scenes();
    let list = set.list().iter().zip(doc.scene_views());
    let list: Vec<Value> = list
        .map(|(s, view)| {
            json!({
                "id": s.id,
                "name": s.label(),
                "objects": view.nodes.len(),
                "active": s.id == set.active(),
                "start": s.id == set.start(),
            })
        })
        .collect();
    json!(list)
}

#[cfg(test)]
mod tests {
    use crate::args::RunArgs;
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths, project, test_dir};
    use serde_json::{Value, json};
    use session::{Command, Session};

    fn cube(alias: &str) -> Value {
        json!({ "op": "add_prim", "kind": "box", "params": { "w": 10, "d": 10, "h": 10 }, "as": alias })
    }

    #[test]
    fn 一批操作可以做好幾個場景並一次復原() {
        let mut api = Api::new(Paths::unrestricted());
        let mut session = Session::default();
        let ops = [
            cube("牆"),
            json!({ "op": "scene_add", "name": "廚房", "as": "廚房" }),
            cube("桌"),
            cube("椅"),
            json!({ "op": "scene_add", "copy_id": "廚房", "name": "夜晚" }),
            json!({ "op": "scene_start", "id": "$廚房" }),
            json!({ "op": "scene_move", "id": "夜晚", "index": 0 }),
            json!({ "op": "scene_switch", "id": "場景 1" }),
        ];
        let out = api.run_batch(&mut session, &ops, &BatchOptions::default()).unwrap();
        // 複製的場景只回報場景本身，切換不算新增或刪除物件
        assert_eq!(out["results"][4]["created"].as_array().unwrap().len(), 1);
        assert_eq!(out["results"][7]["created"], json!([]));
        assert_eq!(out["results"][7]["removed"], json!([]));
        assert_eq!(out["removed"], json!([]));
        let scenes = info_json(&session.doc, "in-memory")["scenes"].clone();
        let row = |i: usize| (scenes[i]["name"].clone(), scenes[i]["objects"].clone(), scenes[i]["start"].clone());
        assert_eq!(row(0), (json!("夜晚"), json!(2), json!(false)));
        assert_eq!(row(1), (json!("場景 1"), json!(1), json!(false)));
        assert_eq!(row(2), (json!("廚房"), json!(2), json!(true)));
        assert_eq!(scenes[1]["active"], json!(true));
        session.execute(Command::Undo).unwrap();
        assert_eq!(session.doc.scenes().list().len(), 1);
        assert!(session.doc.nodes.is_empty());
    }

    #[test]
    fn 只改場景清單也算有變更() {
        let mut api = Api::new(Paths::unrestricted());
        let mut session = Session::default();
        let ops = [json!({ "op": "scene_rename", "id": "main", "name": "客廳" })];
        let out = api.run_batch(&mut session, &ops, &BatchOptions::default()).unwrap();
        assert_eq!(out["changed"], json!(true));
        assert_eq!(session.doc.scenes().list()[0].label(), "客廳");
    }

    #[test]
    fn 多個場景存檔後都在() {
        let dir = test_dir("scenes-file");
        project::save(&Session::default(), &dir.join("a.d123")).unwrap();
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let ops = vec![cube("a"), json!({ "op": "scene_add", "name": "二樓" }), cube("b"), cube("c")];
        let args = RunArgs { file: "a.d123".into(), ops, in_place: true, ..Default::default() };
        api.run(&args).unwrap();
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "a.d123").unwrap();
        let info = info_json(&loaded.session.doc, "a.d123");
        assert_eq!((&info["scenes"][0]["objects"], &info["scenes"][1]["objects"]), (&json!(1), &json!(2)));
        assert_eq!(info["objects"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn 找不到的場景會說明怎麼查() {
        let mut api = Api::new(Paths::unrestricted());
        let ops = [json!({ "op": "scene_switch", "id": "閣樓" })];
        let err = api.run_batch(&mut Session::default(), &ops, &BatchOptions::default()).unwrap_err();
        assert_eq!(err.field.as_deref(), Some("id"));
    }
}
