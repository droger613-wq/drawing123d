//! Bevy 專案匯出：一個 zip，裡面分兩部分。
//!
//! - `drawing123d/`：每次匯出整個換掉的套件（模型、設定與播放程式）。
//! - 其他：使用者自己的專案，只在第一次給，之後改模型不會動到。
//!
//! 檔案內容在 `assets/bevy`；版本跟著那裡的 `bevy` 走。

mod bundle;
mod english;
mod guide;
mod landing;

pub use landing::landing;

use crate::anim::frames::crc32;
use crate::glb::{GlbAnimation, GlbSceneNode};
use crate::interact::PlayData;
use crate::viewer_html::ViewerLang;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::Range;

/// 匯出哪些部分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BevyPart {
    /// 可以直接執行的整個專案。
    Project,
    /// 只有 `drawing123d/`，換進已經有的專案。
    Model,
}

/// 一個場景。
pub struct BevyScene<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// GLB 裡這個場景的動畫；照場景的順序接在一起。
    pub clips: &'a [GlbAnimation],
    /// `CameraSetup::viewer` 的結果。
    pub camera: Option<&'a Value>,
    /// 入口，見 [`landing`]。
    pub entries: Vec<Value>,
    /// 節點與積木；每個場景都沒有時不附執行互動的程式。
    pub play: Option<&'a PlayData>,
    /// 解說裡人物的演法，由 `Script::bake` 產生；動畫照場景的順序接在全部的 `clips` 後面。
    pub acts: Option<&'a Value>,
    /// 人物與動作，由 `Script::motions` 產生；動畫接在全部的 `acts` 後面。
    pub figures: Option<&'a Value>,
}

pub struct BevyInput<'a> {
    /// 每個場景各是 glTF 的一個 scene；節點帶有編號、同一個場景裡名稱不重複，見 [`named`]。
    pub glb: &'a [u8],
    pub title: &'a str,
    pub lang: ViewerLang,
    pub part: BevyPart,
    pub scenes: &'a [BevyScene<'a>],
    /// 從第幾個場景開始。
    pub start: usize,
    /// 解說步驟，由 `Doc::guide_viewer` 產生。
    pub guide: Option<&'a Value>,
    /// 原來的專案檔。
    pub source: &'a str,
}

macro_rules! asset {
    ($path:literal) => {
        include_str!(concat!("../assets/bevy/", $path))
    };
}

/// 每次都換掉的程式。
const PLUGIN: [(&str, &str); 7] = [
    ("drawing123d/src/lib.rs", asset!("plugin/lib.rs")),
    ("drawing123d/src/setup.rs", asset!("plugin/setup.rs")),
    ("drawing123d/src/parts.rs", asset!("plugin/parts.rs")),
    ("drawing123d/src/scenes.rs", asset!("plugin/scenes.rs")),
    ("drawing123d/src/clips.rs", asset!("plugin/clips.rs")),
    ("drawing123d/src/figures.rs", asset!("plugin/figures.rs")),
    ("drawing123d/src/camera.rs", asset!("plugin/camera.rs")),
];

/// 有互動或解說時才附的程式。
const SHARED: [(&str, &str); 3] = [
    ("drawing123d/src/space.rs", asset!("plugin/space.rs")),
    ("drawing123d/src/speaker.rs", asset!("plugin/speaker.rs")),
    ("drawing123d/src/text.rs", asset!("plugin/text.rs")),
];

/// 有解說時才附的程式。
const GUIDE: [(&str, &str); 9] = [
    ("drawing123d/src/guide.rs", asset!("plugin/guide.rs")),
    ("drawing123d/src/guide/acts.rs", asset!("plugin/guide/acts.rs")),
    ("drawing123d/src/guide/boxes.rs", asset!("plugin/guide/boxes.rs")),
    ("drawing123d/src/guide/mark.rs", asset!("plugin/guide/mark.rs")),
    ("drawing123d/src/guide/panel.rs", asset!("plugin/guide/panel.rs")),
    ("drawing123d/src/guide/run.rs", asset!("plugin/guide/run.rs")),
    ("drawing123d/src/guide/script.rs", asset!("plugin/guide/script.rs")),
    ("drawing123d/src/guide/shot.rs", asset!("plugin/guide/shot.rs")),
    ("drawing123d/src/guide/voice.rs", asset!("plugin/guide/voice.rs")),
];

/// 有節點或積木時才附的程式。
const PLAY: [(&str, &str); 5] = [
    ("drawing123d/src/play.rs", asset!("plugin/play.rs")),
    ("drawing123d/src/play/look.rs", asset!("plugin/play/look.rs")),
    ("drawing123d/src/play/pad.rs", asset!("plugin/play/pad.rs")),
    ("drawing123d/src/play/sounds.rs", asset!("plugin/play/sounds.rs")),
    ("drawing123d/src/play/words.rs", asset!("plugin/play/words.rs")),
];

pub fn bevy_project(input: &BevyInput) -> Result<Vec<u8>, String> {
    let (scenes, animations) = scenes(input.scenes);
    let scene = json!({
        "generator": concat!("Drawing123D ", env!("CARGO_PKG_VERSION")),
        "start": input.start,
        "scenes": scenes,
        "animations": animations,
    });
    let own_words = |text: &str| in_lang(text, input.lang);
    let code = |(name, text): &(&str, &str)| text_file(name, &own_words(text));
    let mut files: Vec<(String, Vec<u8>)> = PLUGIN.iter().map(code).collect();
    files.push(text_file("drawing123d/src/scene.json", &format!("{scene:#}\n")));
    files.push(("drawing123d/src/scene.glb".into(), input.glb.to_vec()));
    files.push(text_file("drawing123d/source.d123", input.source));
    let plays: Vec<Option<&PlayData>> = input.scenes.iter().map(|s| s.play).collect();
    let play = plays.iter().any(Option::is_some);
    let on = play || input.guide.is_some();
    if on {
        files.extend(SHARED.iter().map(code));
        files.extend(bundle::files(input.lang, play).iter().map(|(name, text)| text_file(name, text)));
    }
    if let Some(steps) = input.guide {
        files.extend(GUIDE.iter().map(code));
        files.push(text_file("drawing123d/src/guide.json", &guide::guide_json(steps, input.scenes, input.lang).to_string()));
    }
    if play {
        let data = serde_json::to_string(&plays).map_err(|e| e.to_string())?;
        files.push(text_file("drawing123d/src/play.json", &data));
        files.extend(PLAY.iter().map(code));
    }
    let features = [("\"play\"", play), ("\"guide\"", input.guide.is_some())];
    let features: Vec<&str> = features.iter().filter(|f| f.1).map(|f| f.0).collect();
    let manifest = own_words(asset!("plugin/plugin.toml"))
        .replace("{{features}}", &features.join(", "))
        .replace("{{bevy}}", if on { ", \"system_font_discovery\"" } else { "" })
        .replace("{{crates}}\n", &if on { own_words(&bundle::deps(play)) } else { String::new() })
        .replace("{{content}}", &content_mark(files.iter().map(|(_, data)| data.as_slice())));
    files.push(text_file("drawing123d/Cargo.toml", &manifest));
    if input.part == BevyPart::Project {
        files.extend(own_files(input).iter().map(|(name, text)| text_file(name, text)));
    }
    let files: Vec<(&str, &[u8])> = files.iter().map(|(name, data)| (name.as_str(), data.as_slice())).collect();
    crate::mesh3mf::zip_stored(&files)
}

/// 附上的程式換成匯出時選的語言。
fn in_lang(text: &str, lang: ViewerLang) -> String {
    match lang {
        ViewerLang::ZhTw => text.to_owned(),
        ViewerLang::En => english::translate(text),
    }
}

fn text_file(name: &str, text: &str) -> (String, Vec<u8>) {
    (name.to_owned(), text.as_bytes().to_vec())
}

/// 內容的檢查碼，寫進套件版本。zip 裡的檔案日期固定，Cargo 只看日期會以為
/// 換掉的資料夾沒改過，繼續用舊的模型；版本不同就一定重新編譯。
fn content_mark<'a>(files: impl Iterator<Item = &'a [u8]>) -> String {
    let all: Vec<u8> = files.flat_map(|data| crc32(data).to_le_bytes()).collect();
    format!("{:08x}", crc32(&all))
}

/// 使用者自己的部分。
fn own_files(input: &BevyInput) -> Vec<(&'static str, String)> {
    let (game, readme) = match input.lang {
        ViewerLang::ZhTw => (asset!("project/game.zh.rs"), asset!("project/readme.zh.md")),
        ViewerLang::En => (asset!("project/game.en.rs"), asset!("project/readme.en.md")),
    };
    // JSON 的字串寫法 Rust 也讀得懂；換行之類的控制字元不留
    let title: String = input.title.chars().filter(|c| !c.is_control()).collect();
    let quoted = Value::from(title.as_str()).to_string();
    vec![
        ("Cargo.toml", in_lang(asset!("project/project.toml"), input.lang).replace("{{package}}", &package_name(&title))),
        ("README.md", readme.replace("{{title}}", &title)),
        (".gitignore", asset!("project/gitignore.txt").to_owned()),
        ("src/main.rs", asset!("project/main.rs").replace("{{title}}", &quoted)),
        ("src/game.rs", game.to_owned()),
    ]
}

/// Cargo 只收英文、數字與 `-`、`_`，不能以數字開頭，也不能和模型的套件同名。
fn package_name(title: &str) -> String {
    let mut name: String = title
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name = name.trim_matches('-');
    if name.is_empty() {
        return "my-game".into();
    }
    let before = if name.starts_with(|c: char| c.is_ascii_digit()) { "game-" } else { "" };
    let after = if name.ends_with("game") { "" } else { "-game" };
    format!("{before}{name}{after}")
}

/// 沒有東西會動的段落不在 GLB 裡，所以也不列；`file` 是在 GLB 裡的第幾段。後一個值是一共幾段。
fn scenes(list: &[BevyScene]) -> (Vec<Value>, usize) {
    let mut file = 0..;
    let shows = guide::act_files(list);
    let mut motion = shows.last().map_or(0, |files| files.end);
    let one = |(s, acts): (&BevyScene, Range<usize>)| {
        let clips = s.clips.iter().filter(|a| !a.channels.is_empty()).zip(&mut file);
        json!({
            "id": s.id,
            "name": s.name,
            "clips": clips.map(|(a, file)| clip(a, file)).collect::<Vec<_>>(),
            "camera": s.camera.cloned().unwrap_or(json!({})),
            "entries": s.entries,
            "acts": acts,
            "figures": figures(s, &mut motion),
            "logic": s.play.is_some_and(|p| p.logic.is_some()),
        })
    };
    let out = list.iter().zip(shows).map(one).collect();
    (out, motion)
}

/// 每一段動作補上在 GLB 裡的第幾段，從 `next` 開始。
fn figures(scene: &BevyScene, next: &mut usize) -> Value {
    let mut out = scene.figures.cloned().unwrap_or_else(|| json!([]));
    let list = out.as_array_mut().into_iter().flatten();
    for motion in list.filter_map(|f| f["motions"].as_array_mut()).flatten() {
        motion["file"] = json!(*next);
        *next += 1;
    }
    out
}

fn clip(a: &GlbAnimation, file: usize) -> Value {
    let repeat = matches!(a.extras["d123_loop_mode"].as_str(), Some("loop" | "ping_pong"));
    json!({ "id": a.extras["d123_clip_id"], "name": a.name, "repeat": repeat, "file": file })
}

/// Bevy 用一路的名稱認動畫要動哪個物件，同名的會一起動；重複的加上編號。
/// 原來的名稱另外放在 `extras`。
pub fn named(nodes: &[GlbSceneNode]) -> Vec<GlbSceneNode> {
    let mut used: HashSet<String> = HashSet::new();
    let mut out = nodes.to_vec();
    for node in &mut out {
        let first = node.name.clone();
        let mut n = 2;
        while !used.insert(node.name.clone()) {
            node.name = format!("{first} ({n})");
            n += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests;
