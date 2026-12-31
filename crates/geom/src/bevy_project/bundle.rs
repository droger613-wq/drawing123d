//! 互動與解說要用的程式：桌面試玩用的同一份原始碼，附在匯出的專案裡。
//!
//! 只有解說時附 [`SHARED`] 那幾個，有節點或積木時全部附上。`geom` 只附計算姿態的部分，其餘的套件整個附上；
//! 新增檔案時要加到這裡，`tests.rs` 會和資料夾比對。

use super::{content_mark, in_lang};
use crate::viewer_html::ViewerLang;

/// 專案裡的一個套件。
pub(super) struct Bundled {
    pub(super) name: &'static str,
    pub(super) manifest: &'static str,
    /// （套件裡的位置, 內容）。
    pub(super) files: &'static [(&'static str, &'static str)],
}

macro_rules! asset {
    ($path:literal) => {
        include_str!(concat!("../../assets/bevy/", $path))
    };
}

/// 照原來的位置附上 `crates/<套件>` 的檔案。
macro_rules! files {
    ($krate:literal: $($path:literal)*) => {
        &[$(($path, include_str!(concat!("../../../", $krate, "/", $path)))),*]
    };
}

pub(super) const CRATES: [Bundled; 5] = [
    Bundled {
        name: "geom",
        manifest: asset!("crates/geom.toml"),
        files: files!("geom":
            "src/anim/bake.rs" "src/anim/clip.rs" "src/anim/edit.rs" "src/anim/eval.rs" "src/anim/frames.rs"
            "src/anim/math.rs" "src/anim/mod.rs" "src/anim/model.rs" "src/anim/path.rs" "src/anim/record.rs"
            "src/anim/scene.rs" "src/anim/sim_basis.rs" "src/anim/timing.rs" "src/anim/touch.rs"
            "src/anim/validate.rs"
            "src/interact/camera.rs" "src/interact/camera_path.rs" "src/interact/camera_rig.rs" "src/interact/drag.rs" "src/interact/export.rs" "src/interact/follow.rs"
            "src/interact/mod.rs" "src/interact/model.rs" "src/interact/places.rs" "src/interact/play_data.rs" "src/interact/pose.rs"
            "src/interact/surface.rs" "src/interact/track.rs" "src/interact/track_drag.rs"
            "src/interact/track_setup.rs"
            "src/b64.rs" "src/hash.rs" "src/prim.rs" "src/sketch/curve.rs" "src/sketch_entity.rs"
        ),
    },
    Bundled {
        name: "logic-run",
        manifest: asset!("crates/logic-run.toml"),
        files: files!("logic-run":
            "assets/runtime.js" "src/engine_boa.rs" "src/engine_web.rs" "src/lib.rs" "src/runner.rs"
        ),
    },
    Bundled {
        name: "play",
        manifest: asset!("crates/play.toml"),
        files: files!("play":
            "src/camera.rs" "src/copies.rs" "src/lib.rs" "src/names.rs" "src/physics.rs" "src/physics_data.rs"
            "src/player.rs" "src/spawn.rs" "src/zones.rs"
        ),
    },
    Bundled {
        name: "sim",
        manifest: asset!("crates/sim.toml"),
        files: files!("sim":
            "src/lib.rs" "src/physics.rs" "src/physics/contact.rs" "src/physics/live.rs" "src/physics/passing.rs"
            "src/physics/rolling.rs" "src/physics/solid.rs" "src/physics/viewer.rs" "src/physics/wheel.rs"
        ),
    },
    Bundled {
        name: "sound",
        manifest: asset!("crates/sound.toml"),
        files: files!("sound":
            "assets/sounds.json" "src/adpcm.rs" "src/lib.rs" "src/mixer.rs" "src/synth.rs"
        ),
    },
];

/// `geom` 只附一部分，另外寫一份開頭。
const GEOM_LIB: &str = asset!("crates/geom.rs");
/// 解說也要用的套件。
const SHARED: [&str; 2] = ["geom", "sound"];

fn wanted(play: bool) -> impl Iterator<Item = &'static Bundled> {
    CRATES.iter().filter(move |c| play || SHARED.contains(&c.name))
}

/// 主要的套件多了哪些相依；`sim` 由 `play` 用。
pub(super) fn deps(play: bool) -> String {
    let own = wanted(play).filter(|c| c.name != "sim");
    let list: String = own.map(|c| format!("drawing123d-{0} = {{ path = \"crates/{0}\" }}\n", c.name)).collect();
    list + asset!("crates/deps.toml")
}

/// 每個套件的（位置, 內容）；`play` 是有節點或積木。
pub(super) fn files(lang: ViewerLang, play: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for c in wanted(play) {
        let mut files: Vec<(&str, String)> =
            c.files.iter().map(|(at, text)| (*at, in_lang(without_tests(text), lang))).collect();
        if c.name == "geom" {
            files.push(("src/lib.rs", GEOM_LIB.to_owned()));
        }
        let mark = content_mark(files.iter().map(|(_, text)| text.as_bytes()));
        files.push(("Cargo.toml", in_lang(c.manifest, lang)));
        let named = |(at, text): (&str, String)| (format!("drawing123d/crates/{}/{at}", c.name), text.replace("{{content}}", &mark));
        out.extend(files.into_iter().map(named));
    }
    out
}

/// 拿掉檔案最後的測試；匯出的專案不跑。
fn without_tests(text: &str) -> &str {
    text.split_once("\n#[cfg(test)]\nmod tests {").map_or(text, |(code, _)| code)
}
