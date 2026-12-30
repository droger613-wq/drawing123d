//! 鏡頭積木：產生的程式和範例一致，選的鏡頭刪掉了要指出來。

use logic_ast::{Category, IssueKind, References, Workspace, catalog, check, generate};

fn sample() -> Workspace {
    Workspace::from_json(include_str!("samples/camera.json")).unwrap()
}

#[test]
fn camera_blocks_write_the_tested_program() {
    assert_eq!(generate(&sample()), include_str!("samples/camera.js"));
    assert_eq!(catalog().iter().filter(|d| d.category == Category::Camera).count(), 8);
}

#[test]
fn follow_stick_and_button_blocks_write_the_tested_program() {
    let ws = Workspace::from_json(include_str!("samples/follow.json")).unwrap();
    assert_eq!(generate(&ws), include_str!("samples/follow.js"));
    let mut refs = References { objects: ["s_ball".to_owned()].into(), ..References::default() };
    assert_eq!(check(&ws, &refs), []);
    refs.objects.clear();
    assert!(check(&ws, &refs).iter().all(|i| i.kind == IssueKind::Missing));
}

#[test]
fn the_first_person_block_writes_the_tested_program() {
    let ws = Workspace::from_json(include_str!("samples/first.json")).unwrap();
    assert_eq!(generate(&ws), include_str!("samples/first.js"));
}

#[test]
fn sound_blocks_write_the_tested_program() {
    let ws = Workspace::from_json(include_str!("samples/sound.json")).unwrap();
    assert_eq!(generate(&ws), include_str!("samples/sound.js"));
    assert_eq!(catalog().iter().filter(|d| d.category == Category::Sound).count(), 4);
}

#[test]
fn a_scene_block_needs_a_zone_and_an_entry_that_exist() {
    let ws = Workspace::from_json(include_str!("samples/scene.json")).unwrap();
    assert_eq!(generate(&ws), include_str!("samples/scene.js"));
    let mut refs = References { objects: ["s_me".to_owned()].into(), ..References::default() };
    refs.zones.insert("z_door".into());
    refs.entries.extend(["main".to_owned(), "scene_1".into(), "scene_1/en_south".into()]);
    assert_eq!(check(&ws, &refs), []);
    refs.zones.clear();
    refs.entries.remove("scene_1/en_south");
    let found: Vec<_> = check(&ws, &refs).into_iter().map(|i| (i.kind, i.part)).collect();
    let missing = |part: &str| (IssueKind::Missing, part.to_owned());
    assert_eq!(found, [missing("ZONE"), missing("ENTRY"), missing("ZONE")]);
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
    assert_eq!(found.len(), 2, "移到與播放都用到它");
    assert!(found.iter().all(|i| (i.kind, i.part.as_str()) == (IssueKind::Missing, "SHOT")));
}

#[test]
fn copying_and_deleting_accept_the_running_references() {
    let ws = Workspace::from_json(include_str!("samples/spawn.json")).unwrap();
    assert_eq!(generate(&ws), include_str!("samples/spawn.js"));
    let shoot = Workspace::from_json(include_str!("samples/shoot.json")).unwrap();
    assert_eq!(generate(&shoot), include_str!("samples/shoot.js"));
    let mut refs = References::default();
    refs.objects.extend(["s_ball".to_owned(), "s_wall".to_owned()]);
    assert_eq!(check(&ws, &refs), []);
}
