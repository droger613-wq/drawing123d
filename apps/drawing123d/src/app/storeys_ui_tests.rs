use super::*;
use crate::app::build_ui::DrawKind;
use crate::input::SketchPlaneChoice;
use eframe::egui;
use geom::{PrimKind, Transform};

fn two_floors() -> App {
    let mut app = App::new();
    for _ in 0..2 {
        app.exec(Command::Storey(Edit::Add { name: None, h: 2800.0, below: false }));
    }
    app
}

#[test]
fn everything_is_drawn_on_the_current_floor() {
    let mut app = two_floors();
    assert_eq!(app.work_z(), 2800.0);
    for plane in [SketchPlaneChoice::Ground, SketchPlaneChoice::Front, SketchPlaneChoice::Side] {
        assert_eq!(app.sketch_plane_on_floor(plane).p[2], 2800.0);
    }
    app.start_new_sketch(0.0);
    let id = app.sketch_session.as_ref().unwrap().sketch_id.clone();
    assert_eq!(app.doc().world_of(&id).unwrap().w_axis.z, 2800.0);
    app.sketch_session = None;

    // 從正上方往下看，點到的是這一層的地面
    app.start_place(crate::panels::PlaceKind::Prim(PrimKind::Box));
    app.place_hover(glam::Vec3::new(50.0, 50.0, 6000.0), glam::Vec3::NEG_Z, true);
    assert_eq!(app.panels.place.as_ref().unwrap().pose.as_ref().unwrap().p[2], 2800.0);
    app.cancel_place();

    app.start_build(DrawKind::Wall);
    assert_eq!(app.build.spec.h, 2800.0, "牆先做成和樓高一樣高");
    app.exec(Command::Storey(Edit::Activate { id: None }));
    assert_eq!(app.work_z(), 0.0);
}

#[test]
fn the_list_follows_the_document_and_draws() {
    let mut app = two_floors();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        app.storeys_ui(ui);
        assert!(app.storey_of_ui(ui).is_none());
    });
    out.textures_delta.clear();
    assert_eq!(app.storeys_edit.names, ["1F", "2F"]);
    app.exec(Command::Undo);
    app.exec(Command::Undo);
    let mut edit = std::mem::take(&mut app.storeys_edit);
    edit.sync(app.doc().storeys().list());
    assert_eq!(edit.names, ["1F"]);
}
