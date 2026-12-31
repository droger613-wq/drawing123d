//! `examples/` 的教材都打得開、匯出得了 HTML，積木也沒有問題。

use crate::args::ExportArgs;
use crate::info::info_json;
use crate::{Api, Paths, project, test_dir};
use serde_json::json;
use std::path::Path;

#[test]
fn every_example_opens_and_exports() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let out = test_dir("examples").join("out.html");
    let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().path()).collect();
    names.retain(|p| p.extension().is_some_and(|x| x == "d123"));
    assert!(names.len() >= 11, "{names:?}");
    let readme = std::fs::read_to_string(folder.join("README.md")).unwrap();
    for path in names {
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(readme.contains(&format!("({name})")), "README.md 沒有介紹 {name}");
        let file = path.to_str().unwrap();
        let doc = project::load(&Paths::unrestricted(), file).unwrap().session.doc;
        for scene in doc.scene_docs() {
            let info = info_json(&scene, name);
            let issues = &info["interact_logic"]["issues"];
            assert!(issues.is_null() || *issues == json!([]), "{name}：{issues}");
        }
        let args = ExportArgs { file: file.into(), out: out.to_str().unwrap().into(), force: true, ..Default::default() };
        Api::new(Paths::unrestricted()).export(&args).unwrap_or_else(|e| panic!("{name}：{}", e.message));
    }
}
