//! 鏡頭積木：產生的程式和範例一致，選的鏡頭刪掉了要指出來。

use logic_ast::{Category, IssueKind, References, Workspace, catalog, check, generate};

fn sample() -> Workspace {
    Workspace::from_json(include_str!("samples/camera.json")).unwrap()
}

#[test]
fn camera_blocks_write_the_tested_program() {
    assert_eq!(generate(&sample()), include_str!("samples/camera.js"));
    assert_eq!(catalog().iter().filter(|d| d.category == Category::Camera).count(), 4);
}

#[test]
fn a_deleted_view_is_reported() {
    let mut refs = References {
        objects: ["s_lamp".to_owned()].into(),
        shots: ["cam_door".to_owned()].into(),
        ..References::default()
    };
    assert_eq!(check(&sample(), &refs), []);
    refs.shots.clear();
    let found = check(&sample(), &refs);
    assert_eq!((found.len(), found[0].kind, found[0].part.as_str()), (1, IssueKind::Missing, "SHOT"));
}
