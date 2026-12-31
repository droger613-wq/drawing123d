use super::*;
use crate::dx123::read_zip;
use crate::glb::{GlbChannel, GlbPath};

fn unpack(part: BevyPart, title: &str, lang: ViewerLang) -> Vec<(String, String)> {
    unpack_model(part, title, lang, b"glTF")
}

fn unpack_model(part: BevyPart, title: &str, lang: ViewerLang, glb: &[u8]) -> Vec<(String, String)> {
    unpack_play(part, title, lang, glb, None, None)
}

/// 第二個場景的解說與人物；`clip` 是檢視器的第幾段，包括沒有東西會動的。
fn guide() -> Value {
    let step = json!({ "scene": 1, "text": "開門", "secs": 3, "clip": 1, "mark": { "node": 0, "object": "s_1", "name": "門" } });
    json!({ "lead": 0.6, "steps": [{ "scene": 0, "text": "門", "secs": 2 }, step] })
}

fn unpack_play(
    part: BevyPart,
    title: &str,
    lang: ViewerLang,
    glb: &[u8],
    play: Option<&PlayData>,
    guide: Option<&Value>,
) -> Vec<(String, String)> {
    let moves = GlbChannel { node: 0, path: GlbPath::Scale, times: vec![0.0], values: vec![1.0; 3] };
    let clip = |id: &str, channels| {
        let extras = json!({ "d123_clip_id": id, "d123_loop_mode": "ping_pong" });
        GlbAnimation { name: "開門".into(), channels, extras, compact: false }
    };
    let clips = [clip("empty", vec![]), clip("c1", vec![moves])];
    let camera = json!({ "start": null, "lockTurn": true, "lockZoom": false });
    let reel = json!({ "anim": "#act0", "again": [1, 2] });
    let acts = json!([{ "step": 1, "from": [[null, false]], "cue": 0.5, "reels": [reel, reel] }]);
    let figures = json!([{ "id": "g_1", "name": "人", "motions": [{ "id": "mo_1", "name": "走" }, { "id": "mo_2", "name": "跳" }] }]);
    let scene = |id, clips, camera, play| BevyScene { id, name: "", clips, camera, entries: vec![json!({ "id": "e" })], play, acts: guide.map(|_| &acts), figures: Some(&figures) };
    let scenes = [scene("one", &clips, Some(&camera), play), scene("two", &clips, None, None)];
    let input = BevyInput { glb, title, lang, part, scenes: &scenes, start: 0, guide, source: "{}" };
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
    let [one, two] = [0, 1].map(|i| &scene["scenes"][i]);
    // 兩個場景的動畫在同一個模型檔裡
    assert_eq!(one["clips"], json!([{ "id": "c1", "name": "開門", "repeat": true, "file": 0 }]));
    assert_eq!((&two["clips"][0]["file"], &two["entries"][0]["id"]), (&json!(1), &json!("e")));
    assert_eq!((&one["camera"]["lockTurn"], &two["camera"]), (&json!(true), &json!({})));
    assert_eq!((&scene["animations"], &one["acts"]), (&json!(6), &json!({ "start": 2, "end": 2 })));
    // 人物的動作接在最後
    assert_eq!(two["figures"][0]["motions"][1], json!({ "id": "mo_2", "name": "跳", "file": 5 }));
    // lib.rs 用到的檔案都在
    let lib = text(&all, "drawing123d/src/lib.rs");
    let own: Vec<&str> = lib.lines().zip(lib.lines().skip(1)).filter(|(before, _)| !before.starts_with("#[")).map(|l| l.1).collect();
    for name in own.iter().filter_map(|l| l.strip_prefix("mod ")) {
        text(&all, &format!("drawing123d/src/{}.rs", name.trim_end_matches(';')));
    }
    let extra = ["play", "guide", "speaker", "/crates/"];
    assert!(all.iter().all(|f| !extra.iter().any(|name| f.0.contains(name))), "沒有互動和解說時不附");
    assert!(text(&all, "drawing123d/Cargo.toml").contains("default = []"));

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

#[test]
fn interactions_bring_the_code_that_runs_them() {
    let play = PlayData::default();
    let files = unpack_play(BevyPart::Model, "a", ViewerLang::En, b"glTF", Some(&play), Some(&guide()));
    let manifest = text(&files, "drawing123d/Cargo.toml");
    assert!(manifest.contains("default = [\"play\", \"guide\"]") && manifest.contains("path = \"crates/play\""));
    assert!(files.iter().all(|(_, t)| !t.contains("{{content}}") && !t.contains("mod tests {")));
    let back: Vec<Option<PlayData>> = serde_json::from_str(text(&files, "drawing123d/src/play.json")).unwrap();
    assert_eq!(back, [Some(play), None], "每個場景一份");
    modules_are_all_there(&files);
}

/// 每個模組的檔案都在。
fn modules_are_all_there(files: &[(String, String)]) {
    for (name, code) in files.iter().filter(|f| f.0.ends_with(".rs")) {
        let (folder, file) = name.rsplit_once('/').unwrap();
        let folder = match file {
            "lib.rs" | "mod.rs" => folder.to_owned(),
            _ => name.trim_end_matches(".rs").to_owned(),
        };
        let mut before = "";
        for line in code.lines() {
            let found = line.trim_start_matches("pub ").strip_prefix("mod ").and_then(|l| l.strip_suffix(';'));
            if let Some(m) = found.filter(|_| !before.starts_with("#[")) {
                let places = [format!("{folder}/{m}.rs"), format!("{folder}/{m}/mod.rs")];
                assert!(files.iter().any(|f| places.contains(&f.0)), "{name} 缺 {m}");
            }
            before = line;
        }
    }
}

#[test]
fn a_guide_comes_without_the_code_of_the_program() {
    let files = unpack_play(BevyPart::Model, "a", ViewerLang::ZhTw, b"glTF", None, Some(&guide()));
    let manifest = text(&files, "drawing123d/Cargo.toml");
    assert!(manifest.contains("default = [\"guide\"]") && manifest.contains("path = \"crates/sound\""));
    assert!(!manifest.contains("logic-run") && files.iter().all(|f| !f.0.contains("crates/play")));
    let guide: Value = serde_json::from_str(text(&files, "drawing123d/src/guide.json")).unwrap();
    // 動畫用 id；人物的演出接在兩個場景的動畫後面
    assert_eq!((&guide["steps"][1]["clip"], &guide["steps"][0]["clip"]), (&json!("c1"), &Value::Null));
    let act = |scene: usize, reel: usize| &guide["acts"][scene][0]["reels"][reel];
    assert_eq!((act(0, 1), act(1, 0)), (&json!({ "file": 3, "again": [1, 2] }), &json!({ "file": 4, "again": [1, 2] })));
    let scene: Value = serde_json::from_str(text(&files, "drawing123d/src/scene.json")).unwrap();
    assert_eq!((&scene["animations"], &scene["scenes"][1]["acts"]), (&json!(10), &json!({ "start": 4, "end": 6 })));
    assert_eq!(scene["scenes"][0]["figures"][0]["motions"][0]["file"], 6);
}

/// 去掉註解後還有沒有中文；`geom` 的訊息是編輯時用的，執行時不會出現。
fn chinese_words(name: &str, text: &str) -> Vec<String> {
    let mark = if name.ends_with(".toml") { "\0" } else { "//" };
    let words = text.lines().map(|l| l.split_once(mark).map_or(l, |(code, _)| code));
    words.filter(|l| l.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))).map(str::to_owned).collect()
}

#[test]
fn an_english_project_speaks_english() {
    let play = PlayData::default();
    let shown = |name: &str| {
        [".rs", ".js", ".toml"].iter().any(|end| name.ends_with(end)) && !name.starts_with("drawing123d/crates/geom/src/")
    };
    let mut left: Vec<String> = Vec::new();
    for (name, text) in unpack_play(BevyPart::Project, "door", ViewerLang::En, b"glTF", Some(&play), Some(&guide())) {
        if shown(&name) {
            left.extend(chinese_words(&name, &text).iter().map(|l| format!("{name}: {l}")));
        }
    }
    assert!(left.is_empty(), "english.rs 少了這些：{left:#?}");
    // 對照表的每一句都還用得到
    let zh = unpack_play(BevyPart::Project, "door", ViewerLang::ZhTw, b"glTF", Some(&play), Some(&guide()));
    for (text, _) in english::ENGLISH {
        assert!(zh.iter().any(|f| f.1.contains(text)), "已經沒有這句：{text}");
    }
}

/// 新增檔案時要記得一起附上。
#[test]
fn the_bundle_lists_every_file() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for c in &bundle::CRATES {
        let folders: &[&str] = if c.name == "geom" { &["src/anim", "src/interact"] } else { &["src", "assets"] };
        let mut folders: Vec<String> = folders.iter().map(|f| (*f).to_owned()).collect();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(crates.join(c.name).join(&folder)).into_iter().flatten() {
                let entry = entry.unwrap();
                let file = format!("{folder}/{}", entry.file_name().to_str().unwrap());
                if entry.path().is_dir() {
                    folders.push(file);
                    continue;
                }
                let listed = c.files.iter().any(|f| f.0 == file);
                assert!(listed || file.ends_with("tests.rs"), "{} 的 {file} 沒有附上", c.name);
            }
        }
        // 版本要和這裡用的一樣
        let own = std::fs::read_to_string(crates.join(c.name).join("Cargo.toml")).unwrap();
        for line in own.lines().filter(|l| ["boa_engine", "parry3d", "rapier3d"].iter().any(|n| l.starts_with(n))) {
            assert!(c.manifest.contains(line), "{line}");
        }
    }
}
