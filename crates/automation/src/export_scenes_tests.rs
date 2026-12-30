use super::*;
use crate::{BatchOptions, Paths, test_dir};
use session::Session;

/// 「場景 1」有方塊和去「森林」的路；「空的」沒有實體；「森林」有同一個方塊與入口。
fn saved(dir: &Path) {
    let mut api = Api::new(Paths::rooted(dir).unwrap());
    let mut s = Session::default();
    let mut run = |s: &mut Session, ops: &[Value]| api.run_batch(s, ops, &BatchOptions::default()).unwrap();
    let first = s.doc.scenes().active().to_owned();
    run(&mut s, &[
        json!({ "op": "add_prim", "kind": "sphere", "as": "人" }),
        json!({ "op": "interact_places_set", "zones": [{ "name": "門", "at": [100, 0, 0], "size": [40, 40, 80] }] }),
        json!({ "op": "scene_add", "copy_id": first, "name": "森林" }),
    ]);
    let hero = json!({ "id": s.doc.nodes[0].id() });
    run(&mut s, &[
        json!({ "op": "interact_places_set", "entries": [{ "name": "南邊", "at": [5, 6, 7], "turn": 90, "object": hero }] }),
        json!({ "op": "scene_add", "name": "空的" }),
        json!({ "op": "scene_switch", "id": first }),
    ]);
    let hero = json!({ "id": s.doc.nodes[0].id() });
    run(&mut s, &[json!({ "op": "interact_route_add", "object": hero, "zone": "門", "scene_id": "森林", "entry": "南邊" })]);
    project::save(&s, &dir.join("p.d123")).unwrap();
}

fn export(dir: &Path, out: &str, a: ExportArgs) -> ApiResult {
    Api::new(Paths::rooted(dir).unwrap()).export(&ExportArgs { file: "p.d123".into(), out: out.into(), ..a })
}

/// HTML 裡的設定。
fn config(dir: &Path, name: &str) -> Value {
    let html = std::fs::read_to_string(dir.join(name)).unwrap();
    let from = html.split("id=\"d123-config\" type=\"application/json\">").nth(1).unwrap();
    serde_json::from_str(&from.split("</script>").next().unwrap().replace("<\\/", "</")).unwrap()
}

#[test]
fn a_file_with_several_scenes_exports_them_all_to_html() {
    let dir = test_dir("export-scenes");
    saved(&dir);
    let out = export(&dir, "all.html", ExportArgs::default()).unwrap();
    assert_eq!(out["empty_scenes"], json!(["空的"]));
    assert_eq!((&out["scenes"][0]["logic"], &out["scenes"][1]["entries"]), (&json!(true), &json!(1)));
    let cfg = config(&dir, "all.html");
    let scenes = cfg["scenes"].as_array().unwrap();
    assert_eq!((scenes.len(), &cfg["start"]), (2, &json!(0)));
    // 積木寫的目的地，在檔案裡找得到
    let key = format!("{}/{}", scenes[1]["id"].as_str().unwrap(), scenes[1]["entries"][0]["id"].as_str().unwrap());
    assert!(scenes[0]["interact"]["logic"]["code"].as_str().unwrap().contains(&key), "{key}");
    assert_eq!((&scenes[1]["entries"][0]["node"], &scenes[1]["entries"][0]["turn"]), (&json!(0), &json!(90.0)));
    // 兩個場景的球一樣，頂點只放一份
    let parts = |i: usize| -> Vec<u64> { scenes[i]["parts"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect() };
    assert!(parts(0).iter().filter(|p| parts(1).contains(p)).count() >= 3, "{:?} {:?}", parts(0), parts(1));
}

#[test]
fn one_scene_can_still_be_exported_alone() {
    let dir = test_dir("export-scenes-current");
    saved(&dir);
    let only = |scenes: Option<&str>, clips: &[&str]| ExportArgs {
        scenes: scenes.map(str::to_owned),
        clips: clips.iter().map(|c| c.to_string()).collect(),
        force: true,
        ..Default::default()
    };
    export(&dir, "one.html", only(Some("current"), &[])).unwrap();
    assert!(config(&dir, "one.html").get("scenes").is_none());
    assert_eq!(export(&dir, "one.html", only(Some("all"), &["開門"])).unwrap_err().code, Code::Usage);
    assert_eq!(export(&dir, "one.glb", only(Some("all"), &[])).unwrap_err().code, Code::Usage);
    // 沒有場景有鏡頭設定
    let camera = ExportArgs { include: Some("camera".into()), ..only(None, &[]) };
    assert_eq!(export(&dir, "one.html", camera).unwrap_err().code, Code::Usage);
    let en = ExportArgs { lang: Some("en".into()), include: Some("logic".into()), ..only(None, &[]) };
    export(&dir, "en.html", en).unwrap();
    assert_eq!(config(&dir, "en.html")["scenes"][0]["name"], "Scene 1");
}

#[test]
fn the_guide_goes_along_or_alone() {
    let dir = test_dir("export-scenes-guide");
    saved(&dir);
    let include = |what: &str, scenes: Option<&str>| ExportArgs {
        include: Some(what.into()),
        scenes: scenes.map(str::to_owned),
        force: true,
        ..Default::default()
    };
    let refused = |out: &str, a: ExportArgs| export(&dir, out, a).unwrap_err().code;
    assert_eq!(refused("g.html", include("guide", None)), Code::Usage, "還沒有步驟");
    assert_eq!(export(&dir, "all.html", ExportArgs { force: true, ..Default::default() }).unwrap()["guide_steps"], json!(0));

    let paths = Paths::rooted(&dir).unwrap();
    let mut s = project::load(&paths, "p.d123").unwrap().session;
    let mut api = Api::new(paths);
    let hero = json!({ "id": s.doc.nodes[0].id() });
    let steps = json!([{ "scene": "森林", "text": "森林" }, { "text": "回家", "mark": hero, "secs": 4 }]);
    api.run_batch(&mut s, &[json!({ "op": "guide_set", "steps": steps })], &BatchOptions::default()).unwrap();
    project::save(&s, &dir.join("p.d123")).unwrap();

    // 不寫就一起放；只放解說時不帶積木
    assert_eq!(export(&dir, "all.html", ExportArgs { force: true, ..Default::default() }).unwrap()["guide_steps"], json!(2));
    let out = export(&dir, "g.html", include("guide", None)).unwrap();
    assert_eq!((&out["guide_steps"], &out["scenes"][0]["logic"]), (&json!(2), &json!(false)));
    let guide = &config(&dir, "g.html")["guide"];
    assert_eq!((&guide["steps"][0]["scene"], &guide["steps"][1]["secs"]), (&json!(1), &json!(4.0)));
    assert!(guide["steps"][1]["mark"]["node"].is_u64(), "{guide}");
    // 只匯出目前的場景：只有這個場景的步驟
    let out = export(&dir, "one.html", include("guide", Some("current"))).unwrap();
    assert_eq!((&out["guide_steps"], &config(&dir, "one.html")["guide"]["steps"][0]["text"]), (&json!(1), &json!("回家")));
    assert_eq!(refused("g.zip", include("guide", None)), Code::Usage, "Bevy 專案還不能放");
    export(&dir, "all.zip", include("all", None)).unwrap();
}
