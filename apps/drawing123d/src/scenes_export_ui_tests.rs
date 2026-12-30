use super::*;
use crate::App;
use crate::anim_export_ui::tests::{recorded, wait_export};
use geom::{PrimKind, Transform};
use session::Command;

/// 第一個場景有動畫，「二樓」有一顆球，最後一個是空的；停在「二樓」。
fn house() -> App {
    let mut app = App::new();
    recorded(&mut app);
    let scene = |name: &str| Command::AddScene { name: Some(name.into()), copy_of: None, share: false };
    app.exec(scene("空的"));
    app.exec(scene("二樓"));
    app.exec(Command::AddPrim { kind: PrimKind::Sphere, params: Default::default(), t: Transform::default() });
    app
}

fn dialog(app: &mut App, html: bool, focus: ExportFocus) -> AnimExportDialog {
    app.open_anim_export_for(html, None, focus);
    app.anim_output.anim_export_dialog.take().unwrap()
}

#[test]
fn every_scene_goes_into_one_html() {
    let dir = std::env::temp_dir().join(format!("d123-scenes-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = house();
    let d = dialog(&mut app, true, ExportFocus::All);
    // 目前的場景沒有動畫，但別的場景有
    assert_eq!((d.scenes, d.clips.len(), d.only_selected), (Some(true), 1, None));
    let path = Some(dir.join("house.html"));
    app.run_anim_export(AnimExportDialog { path, ..d });
    assert!(app.status().contains("空的"), "{}", app.status());
    wait_export(&mut app);
    let html = std::fs::read_to_string(dir.join("house.html")).unwrap();
    assert!(html.contains("\"scenes\":[") && html.contains("\"name\":\"二樓\"") && html.contains("d123_loop_mode\":"));
    assert!(!html.contains("\"name\":\"空的\""));
    assert_eq!(app.doc().scenes().list().len(), 3, "匯出不改文件");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_choice_of_scenes_decides_what_is_offered() {
    let mut app = house();
    assert_eq!(dialog(&mut app, true, ExportFocus::Animation).scenes, Some(false), "面板匯出的是眼前的場景");
    assert_eq!(dialog(&mut app, true, ExportFocus::Bevy).scenes, None);
    let mut d = dialog(&mut app, true, ExportFocus::All);
    d.scenes = Some(false);
    app.with_anim_ctrl_ctx(|ctx| ctx.fill_export_contents(&mut d));
    assert_eq!((d.clips.len(), d.only_selected), (0, Some(true)));
    assert_eq!(dialog(&mut App::new(), true, ExportFocus::All).scenes, None, "只有一個場景就不問");
}
