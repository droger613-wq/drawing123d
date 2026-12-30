use super::*;
use crate::App;
use geom::{PrimKind, Transform};
use session::Command;

pub(crate) fn recorded(app: &mut App) {
    app.exec(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    });
    let id = app.selection()[0].clone();
    app.anim_start_recording(false);
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [80.0, 0.0, 0.0],
    });
    app.exec(Command::Translate {
        ids: vec![id],
        delta: [0.0, 50.0, 0.0],
    });
    app.anim_stop_recording();
}

pub(crate) fn wait_export(app: &mut App) {
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !app.status().contains("已匯出") {
        assert!(!app.status_is_err(), "{}", app.status());
        assert!(
            std::time::Instant::now() < deadline,
            "等待匯出逾時：{}",
            app.status()
        );
        app.poll_worker(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[test]
fn 錄製後匯出_html_與動畫_glb_取消全部段落就是靜態() {
    let dir = std::env::temp_dir().join(format!("d123-anim-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::new();
    recorded(&mut app);

    app.open_anim_export(true, Some(dir.join("a.html")));
    let d = app.anim_output.anim_export_dialog.take().unwrap();
    assert_eq!(d.clips.len(), 1);
    assert!(d.clips[0].2, "預設勾選全部段落");
    app.run_anim_export(AnimExportDialog {
        lang: ViewerLang::En,
        ..d
    });
    wait_export(&mut app);
    let html = std::fs::read_to_string(dir.join("a.html")).unwrap();
    assert!(html.contains("<html lang=\"en\""), "播放器語言跟對話框選擇");
    assert!(html.contains("d123-glb"));
    // 預設一般模式（顯示模式非渲染預覽）→ style normal 寫進設定
    assert!(html.contains("\"style\":\"normal\""), "匯出樣式跟對話框選擇");

    app.clear_status();
    app.open_anim_export(false, Some(dir.join("a.glb")));
    let d = app.anim_output.anim_export_dialog.take().unwrap();
    app.run_anim_export(d);
    wait_export(&mut app);
    let glb = std::fs::read(dir.join("a.glb")).unwrap();
    assert!(String::from_utf8_lossy(&glb).contains("\"animations\""));

    app.clear_status();
    app.open_anim_export(false, Some(dir.join("s.glb")));
    let mut d = app.anim_output.anim_export_dialog.take().unwrap();
    d.clips.iter_mut().for_each(|c| c.2 = false);
    app.run_anim_export(d);
    wait_export(&mut app);
    let glb = std::fs::read(dir.join("s.glb")).unwrap();
    assert!(
        !String::from_utf8_lossy(&glb).contains("\"animations\""),
        "沒勾段落是靜態 GLB"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 互動節點可單獨匯出也可和動畫一起匯出() {
    let dir = std::env::temp_dir().join(format!("d123-interact-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::new();
    recorded(&mut app);
    let id = app.doc().nodes[0].id().to_owned();
    let mut node = geom::interact::InteractNode::new("n", geom::anim::AnimTarget::node(id));
    node.dofs = geom::interact::Preset::Hinge.dofs();
    app.exec(Command::UpsertInteractNode { node });
    app.exec(Command::AddPrim { kind: PrimKind::Sphere, params: Default::default(), t: Transform::default() });
    let mut export = |name: &str, focus: ExportFocus| {
        app.clear_status();
        app.open_anim_export_for(true, Some(dir.join(name)), focus);
        let d = app.anim_output.anim_export_dialog.take().unwrap();
        app.run_anim_export(d);
        wait_export(&mut app);
        let html = std::fs::read_to_string(dir.join(name)).unwrap();
        (html.contains("d123_loop_mode\":"), html.contains("\"interact\":{"))
    };
    assert_eq!(export("a.html", ExportFocus::Animation), (true, false));
    assert_eq!(export("i.html", ExportFocus::Interact), (false, true));
    assert_eq!(export("all.html", ExportFocus::All), (true, true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn live_physics_exports_alone_or_with_animation() {
    let dir = std::env::temp_dir().join(format!("d123-physics-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::new();
    recorded(&mut app);
    app.open_anim_export(true, None);
    assert_eq!(app.anim_output.anim_export_dialog.take().unwrap().physics, None, "沒有會動的物件就不列");
    let mut setup = app.doc().physics.clone();
    let target = geom::anim::AnimTarget::node(app.doc().nodes[0].id());
    setup.bodies.push(geom::physics::BodySetup::new(target, geom::physics::BodyKind::Dynamic));
    app.exec(Command::SetPhysics { setup });
    let mut export = |name: &str, focus: ExportFocus| {
        app.clear_status();
        app.open_anim_export_for(true, Some(dir.join(name)), focus);
        let d = app.anim_output.anim_export_dialog.take().unwrap();
        app.run_anim_export(d);
        wait_export(&mut app);
        let html = std::fs::read_to_string(dir.join(name)).unwrap();
        (html.contains("d123_loop_mode\":"), html.contains("id=\"d123-physics\""), html.contains("\"auto\":true"))
    };
    assert_eq!(export("p.html", ExportFocus::Physics), (false, true, true));
    assert_eq!(export("a.html", ExportFocus::Animation), (true, false, false));
    assert_eq!(export("all.html", ExportFocus::All), (true, true, true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_camera_exports_alone_or_with_animation() {
    let dir = std::env::temp_dir().join(format!("d123-camera-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::new();
    recorded(&mut app);
    app.open_anim_export(true, None);
    assert_eq!(app.anim_output.anim_export_dialog.take().unwrap().camera, None, "沒有設定就不列");
    let setup = geom::interact::CameraSetup { lock_turn: true, ..Default::default() };
    app.exec(Command::SetInteractCamera { setup });
    let mut export = |name: &str, focus: ExportFocus| {
        app.clear_status();
        app.open_anim_export_for(true, Some(dir.join(name)), focus);
        let d = app.anim_output.anim_export_dialog.take().unwrap();
        app.run_anim_export(d);
        wait_export(&mut app);
        let html = std::fs::read_to_string(dir.join(name)).unwrap();
        (html.contains("d123_loop_mode\":"), html.contains("\"lockTurn\":true"))
    };
    assert_eq!(export("c.html", ExportFocus::Camera), (false, true));
    assert_eq!(export("a.html", ExportFocus::Animation), (true, false));
    assert_eq!(export("all.html", ExportFocus::All), (true, true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bevy_project_carries_the_model_and_the_original_file() {
    let dir = std::env::temp_dir().join(format!("d123-bevy-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::new();
    recorded(&mut app);
    let id = app.doc().nodes[0].id().to_owned();
    app.open_anim_export_for(true, Some(dir.join("door.zip")), ExportFocus::Bevy);
    let d = app.anim_output.anim_export_dialog.take().unwrap();
    assert_eq!((d.bevy, d.sequence, d.clips.len()), (Some(BevyPart::Project), false, 1));
    app.run_anim_export(d);
    wait_export(&mut app);
    let zip = std::fs::read(dir.join("door.zip")).unwrap();
    let files = geom::dx123::read_zip(&zip).unwrap();
    let text = |name: &str| String::from_utf8_lossy(&files.iter().find(|f| f.name == name).unwrap().data).into_owned();
    assert!(text("src/main.rs").contains("door"));
    assert!(text("drawing123d/src/scene.glb").contains(&format!("\"d123\":{{\"id\":\"{id}\"")));
    assert_eq!(text("drawing123d/source.d123"), app.doc().to_project_json().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 對話框畫得出來() {
    let mut app = App::new();
    recorded(&mut app);
    app.open_anim_export(true, None);
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.anim_export_dialog_ui(ui.ctx())
    });
    out.textures_delta.clear();
    assert!(app.anim_output.anim_export_dialog.is_some());
}
