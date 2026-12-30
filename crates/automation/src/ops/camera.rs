//! 鏡頭的操作：整份取代存下的視角、開場鏡頭與玩家的操作限制。

use crate::{ApiError, Code};
use doc::Doc;
use geom::interact::{CameraPath, CameraSetup, CameraShot};
use serde::Deserialize;
use serde_json::{Value, json};
use session::Command;

pub(super) const DEFAULT_FOV: f64 = 35.0;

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
    /// 左右傾斜（度），正的往右歪。
    #[serde(default)]
    pub roll: f64,
    /// 錄下的移動；省略時，位置沒改的鏡頭沿用原來錄的。
    pub path: Option<CameraPath>,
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
        .map(|s| {
            let was = old.iter().find(|o| s.id.as_ref().map_or(o.name == s.name, |id| o.id == *id));
            let kept = was.filter(|o| (o.pos, o.target) == (s.pos, s.target)).and_then(|o| o.path.clone());
            CameraShot {
                id: s.id.clone().or_else(|| was.map(|o| o.id.clone())).unwrap_or_else(|| doc::new_id("cam")),
                name: s.name.clone(),
                pos: s.pos,
                target: s.target,
                fov: s.fov.unwrap_or(DEFAULT_FOV),
                flat: s.flat,
                roll: s.roll,
                path: s.path.clone().or(kept),
            }
        })
        .collect();
    let start = match start {
        None => None,
        Some(key) => Some(
            find_shot(&shots, key)
                .map(|s| s.id.clone())
                .ok_or_else(|| ApiError::new(Code::NotFound, "找不到開場鏡頭").with_field("start"))?,
        ),
    };
    Ok(Command::SetInteractCamera { setup: CameraSetup { shots, start, lock_turn, lock_zoom } })
}

/// 用 id 或名稱找鏡頭。
pub(super) fn find_shot<'a>(shots: &'a [CameraShot], key: &str) -> Option<&'a CameraShot> {
    shots.iter().find(|s| s.id == key).or_else(|| shots.iter().find(|s| s.name == key))
}

/// 錄下的移動太長，只列長度與以誰為主。
pub(super) fn condense(path: &CameraPath) -> Value {
    json!({ "secs": path.secs(), "samples": path.frames.len(), "about": path.about })
}

/// `info` 的鏡頭設定；錄下的移動只列長度與以誰為主，取樣太多不列。
pub fn camera_json(doc: &Doc) -> Value {
    let setup = &doc.interact.camera;
    let mut out = serde_json::to_value(setup).unwrap_or(Value::Null);
    for (i, path) in setup.shots.iter().enumerate().filter_map(|(i, s)| Some((i, s.path.as_ref()?))) {
        out["shots"][i]["path"] = condense(path);
    }
    out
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

    #[test]
    fn 重設鏡頭時錄下的移動還在() {
        let dir = crate::test_dir("camera-path");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        api.create(&crate::args::NewArgs { file: "a.d123".into(), force: false }).unwrap();
        let mut set = |shot: serde_json::Value| {
            api.run(&crate::args::RunArgs {
                file: "a.d123".into(),
                ops: vec![json!({ "op": "interact_camera_set", "shots": [shot] })],
                in_place: true,
                ..Default::default()
            })
        };
        let info = || {
            let saved = crate::project::load(&Paths::rooted(&dir).unwrap(), "a.d123").unwrap();
            info_json(&saved.session.doc, "a.d123")["interact_camera"]["shots"][0].clone()
        };
        let frames = json!([[0, 0, -300, 80, 0, 0, 20, 0], [2.5, 50, -300, 80, 0, 0, 20, 10]]);
        let shot = |more: serde_json::Value| {
            let mut s = json!({ "name": "門口", "pos": [0, -300, 80], "target": [0, 0, 20] });
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            s
        };
        set(shot(json!({ "path": { "frames": frames } }))).unwrap();
        assert_eq!(info()["path"], json!({ "secs": 2.5, "samples": 2, "about": null }));
        set(shot(json!({ "fov": 50, "roll": 5 }))).unwrap();
        assert_eq!((info()["path"]["secs"].clone(), info()["roll"].clone()), (json!(2.5), json!(5.0)));
        set(shot(json!({ "pos": [0, -200, 80] }))).unwrap();
        assert!(info().get("path").is_none(), "換了起點就不沿用");
        assert!(set(shot(json!({ "path": { "frames": [] } }))).is_err());
    }
}
