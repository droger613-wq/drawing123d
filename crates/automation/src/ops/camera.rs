//! 鏡頭的操作：整份取代存下的視角、開場鏡頭與玩家的操作限制。

use crate::{ApiError, Code};
use doc::Doc;
use geom::interact::{CameraSetup, CameraShot};
use serde::Deserialize;
use session::Command;

const DEFAULT_FOV: f64 = 35.0;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShotSpec {
    pub name: String,
    pub pos: [f64; 3],
    pub target: [f64; 3],
    /// 正中央正方形的視角（度）。
    pub fov: Option<f64>,
    /// 2D（正交投影，遠近一樣大）。
    #[serde(default)]
    pub flat: bool,
    /// 省略時沿用同名鏡頭的 id，沒有才新增。
    pub id: Option<String>,
}

pub fn camera_set(
    doc: &Doc,
    shots: &[ShotSpec],
    start: Option<&str>,
    lock_turn: bool,
    lock_zoom: bool,
) -> Result<Command, ApiError> {
    let old = &doc.interact.camera.shots;
    let shots: Vec<CameraShot> = shots
        .iter()
        .map(|s| CameraShot {
            id: s
                .id
                .clone()
                .or_else(|| old.iter().find(|o| o.name == s.name).map(|o| o.id.clone()))
                .unwrap_or_else(|| doc::new_id("cam")),
            name: s.name.clone(),
            pos: s.pos,
            target: s.target,
            fov: s.fov.unwrap_or(DEFAULT_FOV),
            flat: s.flat,
        })
        .collect();
    let start = match start {
        None => None,
        Some(key) => Some(
            shots
                .iter()
                .find(|s| s.id == key)
                .or_else(|| shots.iter().find(|s| s.name == key))
                .map(|s| s.id.clone())
                .ok_or_else(|| ApiError::new(Code::NotFound, "找不到開場鏡頭").with_field("start"))?,
        ),
    };
    Ok(Command::SetInteractCamera { setup: CameraSetup { shots, start, lock_turn, lock_zoom } })
}

#[cfg(test)]
mod tests {
    use crate::args::ExportArgs;
    use crate::info::info_json;
    use crate::{Api, Paths};
    use serde_json::json;

    #[test]
    fn 鏡頭可單獨匯出也可和其他內容一起匯出() {
        let dir = crate::test_dir("camera-html");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        api.create(&crate::args::NewArgs { file: "a.d123".into(), force: false }).unwrap();
        let mut run = |ops: serde_json::Value| {
            api.run(&crate::args::RunArgs {
                file: "a.d123".into(),
                ops: ops.as_array().unwrap().clone(),
                in_place: true,
                ..Default::default()
            })
        };
        let shot = json!({ "name": "門口", "pos": [0, -300, 80], "target": [0, 0, 20], "flat": true });
        run(json!([
            { "op": "add_prim", "kind": "box", "as": "b" },
            { "op": "interact_node_set", "target": { "id": "$b" }, "dofs": { "tx": "free" } },
            { "op": "interact_camera_set", "shots": [shot], "start": "門口", "lock_turn": true },
        ]))
        .unwrap();
        let wrong = json!([{ "op": "interact_camera_set", "shots": [shot], "start": "窗邊" }]);
        assert!(run(wrong).is_err());

        let mut export = |include: Option<&str>| {
            let args = ExportArgs {
                file: "a.d123".into(),
                out: "a.html".into(),
                include: include.map(str::to_owned),
                force: true,
                ..Default::default()
            };
            let v = api.export(&args).unwrap();
            let html = std::fs::read_to_string(dir.join("a.html")).unwrap();
            assert_eq!(html.contains("\"lockTurn\":true"), v["camera"] == json!(true));
            (v["camera"].clone(), v["interact_nodes"].clone())
        };
        assert_eq!(export(None), (json!(true), json!(1)));
        assert_eq!(export(Some("camera")), (json!(true), json!(0)));
        assert_eq!(export(Some("interact")), (json!(false), json!(1)));
        let saved = crate::project::load(&Paths::rooted(&dir).unwrap(), "a.d123").unwrap();
        let info = info_json(&saved.session.doc, "a.d123");
        assert_eq!(info["interact_camera"]["shots"][0]["fov"], json!(35.0));
        assert_eq!(info["interact_camera"]["shots"][0]["flat"], json!(true));
    }
}
