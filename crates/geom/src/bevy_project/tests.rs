use super::*;
use crate::dx123::read_zip;
use crate::glb::{GlbChannel, GlbPath};

fn unpack(part: BevyPart, title: &str, lang: ViewerLang) -> Vec<(String, String)> {
    unpack_model(part, title, lang, b"glTF")
}

fn unpack_model(part: BevyPart, title: &str, lang: ViewerLang, glb: &[u8]) -> Vec<(String, String)> {
    let moves = GlbChannel { node: 0, path: GlbPath::Scale, times: vec![0.0], values: vec![1.0; 3] };
    let clip = |id: &str, channels| {
        let extras = json!({ "d123_clip_id": id, "d123_loop_mode": "ping_pong" });
        GlbAnimation { name: "開門".into(), channels, extras }
    };
    let clips = [clip("empty", vec![]), clip("c1", vec![moves])];
    let camera = json!({ "start": null, "lockTurn": true, "lockZoom": false });
    let input = BevyInput { glb, title, lang, part, clips: &clips, camera: Some(&camera), source: "{}" };
    let zip = bevy_project(&input).unwrap();
    read_zip(&zip).unwrap().into_iter().map(|e| (e.name, String::from_utf8(e.data).unwrap())).collect()
}

fn text<'a>(files: &'a [(String, String)], name: &str) -> &'a str {
    &files.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("缺 {name}")).1
}

#[test]
fn a_project_runs_and_an_update_leaves_own_code_alone() {
    let all = unpack(BevyPart::Project, "會動的\"門\" 2", ViewerLang::ZhTw);
    assert!(text(&all, "Cargo.toml").contains("name = \"game-2-game\""));
    assert!(text(&all, "src/main.rs").contains(r#"title: "會動的\"門\" 2".into()"#));
    assert!(text(&all, "README.md").starts_with("# 會動的\"門\" 2\n"));
    assert!(text(&all, "src/game.rs").contains("自己的遊戲程式"));
    assert!(all.iter().all(|(name, t)| !t.contains("{{") || name.ends_with(".glb")), "樣板都填好了");
    let scene: Value = serde_json::from_str(text(&all, "drawing123d/src/scene.json")).unwrap();
    assert_eq!(scene["clips"], json!([{ "id": "c1", "name": "開門", "repeat": true }]));
    assert_eq!(scene["camera"]["lockTurn"], true);
    // lib.rs 用到的檔案都在
    for name in text(&all, "drawing123d/src/lib.rs").lines().filter_map(|l| l.strip_prefix("mod ")) {
        text(&all, &format!("drawing123d/src/{}.rs", name.trim_end_matches(';')));
    }

    let update = unpack(BevyPart::Model, "door", ViewerLang::En);
    assert!(update.iter().all(|f| f.0.starts_with("drawing123d/")));
    assert_eq!(update.len(), all.iter().filter(|f| f.0.starts_with("drawing123d/")).count());
}

#[test]
fn package_names_are_ones_cargo_accepts() {
    assert_eq!(package_name("門"), "my-game");
    assert_eq!(package_name("my-game"), "my-game");
    assert_eq!(package_name("3D  Door!"), "game-3d-door-game");
    // 不能和模型的套件同名
    assert_eq!(package_name("Drawing123D"), "drawing123d-game");
}

#[test]
fn repeated_names_become_distinct() {
    let node = |name: &str| GlbSceneNode { name: name.into(), extras: None, parent: None, local: [0.0; 16], mesh: None };
    let out = named(&["門", "門", "門 (2)", "門"].map(node));
    let names: HashSet<_> = out.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names.len(), 4);
    assert_eq!(out[0].name, "門");
}

/// 日期固定，靠版本讓 Cargo 知道模型換過了。
#[test]
fn a_changed_model_changes_the_package_version() {
    let version = |glb: &[u8]| {
        let files = unpack_model(BevyPart::Model, "a", ViewerLang::En, glb);
        text(&files, "drawing123d/Cargo.toml").lines().find(|l| l.starts_with("version")).unwrap().to_owned()
    };
    assert_eq!(version(b"one"), version(b"one"));
    assert_ne!(version(b"one"), version(b"two"));
}
