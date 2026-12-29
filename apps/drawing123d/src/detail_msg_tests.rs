use super::*;
use crate::core_msg::localize_all;
use i18n::I18n;

/// 中文原文的出處；底層改了字，要跟著改這裡的表。
const SOURCES: &[&str] = &[
    include_str!("../../../crates/automation/src/batch.rs"),
    include_str!("../../../crates/automation/src/collision/stops.rs"),
    include_str!("../../../crates/automation/src/export.rs"),
    include_str!("../../../crates/automation/src/frames.rs"),
    include_str!("../../../crates/automation/src/physics.rs"),
    include_str!("../../../crates/automation/src/physics/handoff.rs"),
    include_str!("../../../crates/automation/src/render_engine.rs"),
    include_str!("../../../crates/automation/src/run.rs"),
    include_str!("../../../crates/doc/src/interact.rs"),
    include_str!("../../../crates/doc/src/serde_io.rs"),
    include_str!("../../../crates/doc/src/world_axes.rs"),
    include_str!("../../../crates/engine/src/direct/build.rs"),
    include_str!("../../../crates/engine/src/direct/export_tasks.rs"),
    include_str!("../../../crates/engine/src/mesh_convert.rs"),
    include_str!("../../../crates/geom/src/anim/validate.rs"),
    include_str!("../../../crates/geom/src/b64.rs"),
    include_str!("../../../crates/geom/src/dx123/asm.rs"),
    include_str!("../../../crates/geom/src/dx123/bspline.rs"),
    include_str!("../../../crates/geom/src/dx123/step.rs"),
    include_str!("../../../crates/geom/src/glb.rs"),
    include_str!("../../../crates/geom/src/glb/import.rs"),
    include_str!("../../../crates/geom/src/material_lib.rs"),
    include_str!("../../../crates/geom/src/mesh3mf.rs"),
    include_str!("../../../crates/geom/src/mesh_ops.rs"),
    include_str!("../../../crates/geom/src/mesh_ops/bevel.rs"),
    include_str!("../../../crates/geom/src/mesh_ops/decimate.rs"),
    include_str!("../../../crates/geom/src/mesh_ops/shell.rs"),
    include_str!("../../../crates/geom/src/mesh_ops/subsurf.rs"),
    include_str!("../../../crates/geom/src/mp4.rs"),
    include_str!("../../../crates/geom/src/nurbs.rs"),
    include_str!("../../../crates/geom/src/physics.rs"),
    include_str!("../../../crates/geom/src/prim.rs"),
    include_str!("../../../crates/geom/src/skp/codec.rs"),
    include_str!("../../../crates/geom/src/skp/convert.rs"),
    include_str!("../../../crates/geom/src/skp/count.rs"),
    include_str!("../../../crates/logic-run/src/engine_boa.rs"),
    include_str!("../../../crates/play/src/physics_data.rs"),
    include_str!("../../../crates/session/src/exec/assembly.rs"),
    include_str!("../../../crates/session/src/exec/io.rs"),
    include_str!("../../../crates/session/src/exec/modeling.rs"),
    include_str!("../../../crates/session/src/exec/sketch.rs"),
    include_str!("../../../crates/sim/src/physics.rs"),
];

fn join(parts: &[&str], values: [&str; 4]) -> String {
    let mut out = parts[0].to_owned();
    for (part, value) in parts[1..].iter().zip(values) {
        out += value;
        out += part;
    }
    out
}

fn all(values: [&str; 4]) -> Vec<(String, &'static str)> {
    let exact = EXACT.iter().map(|(zh, key)| ((*zh).to_owned(), *key));
    exact.chain(PATTERNS.iter().map(|(parts, key)| (join(parts, values), *key))).collect()
}

#[test]
fn chinese_matches_the_messages_below() {
    let zh = I18n::new("zh-TW");
    for (text, key) in all(["{a}", "{b}", "{c}", "{d}"]) {
        assert_eq!(zh.t(key), text, "{key}");
    }
    // 接成一行的長字串
    let sources: Vec<String> = SOURCES.iter().map(|s| s.split("\\\n").map(str::trim_start).collect()).collect();
    let parts = PATTERNS.iter().flat_map(|(p, _)| p.iter().copied()).filter(|p| !p.is_ascii());
    for text in EXACT.iter().map(|(zh, _)| *zh).chain(parts) {
        assert!(sources.iter().any(|s| s.contains(text)), "底層找不到這段文字：{text}");
    }
}

#[test]
fn english_has_no_chinese_left() {
    let en = I18n::new("en");
    for (text, key) in all(["1", "2", "3", "4"]) {
        let out = localize_all(&en, &text);
        assert!(!out.chars().any(|c| ('\u{3000}'..='\u{9fff}').contains(&c)), "{key}：{text} -> {out}");
        let wrapped = localize_all(&en, &format!("Import failed: {text}；{text}"));
        assert!(!wrapped.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "{key}：{wrapped}");
    }
}
