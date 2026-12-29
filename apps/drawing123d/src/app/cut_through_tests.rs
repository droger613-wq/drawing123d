use super::*;
use crate::feature_ctrl::FeatureSession;
use eframe::egui;
use geom::{PrimKind, SketchEntity, Transform};
use session::Command;
use std::time::{Duration, Instant};

fn wait(app: &mut App, ready: impl Fn(&App) -> bool) {
    let ctx = egui::Context::default();
    let end = Instant::now() + Duration::from_secs(30);
    while !ready(app) {
        assert!(Instant::now() < end, "等待核心逾時");
        app.ensure_meshes();
        app.ensure_sketch_regions();
        app.poll_worker(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_cut_previews_and_applies_to_the_solids_behind() {
    let mut app = App::new();
    let at = |z: f64| Transform { p: [0.0, 0.0, z], ..Transform::default() };
    let size = || ["w", "d", "h"].iter().map(|k| ((*k).to_owned(), 20.0)).collect();
    let mut ids = Vec::new();
    for z in [0.0, -20.0, -40.0] {
        app.exec(Command::AddPrim { kind: PrimKind::Box, params: size(), t: at(z) });
        ids.push(app.selection()[0].clone());
    }
    wait(&mut app, |a| a.meshes.len() >= 1);
    let top = app.meshes[&geom_key(&app.doc().flatten(false)[0].geom)].bbox.max[2];
    app.exec(Command::AddSketch {
        t: at(top),
        host_id: Some(ids[0].clone()),
        name: None,
        entities: vec![SketchEntity::Circle { id: "e_1".into(), c: [0.0, 0.0], r: 5.0 }],
    });
    let sketch_id = app.selection()[0].clone();
    wait(&mut app, |a| !a.sketch_regions.is_empty());

    let mut fs = FeatureSession::new(FeatureKind::ExtrudeSketch {
        sketch_id,
        point: [0.0, 0.0],
        anchor_world: glam::Vec3::ZERO,
        normal_world: glam::Vec3::Z,
    });
    fs.dist = -83.0;
    app.feature_session = Some(fs);
    app.sync_feature_preview();
    wait(&mut app, |a| a.feature_preview.is_some());
    let shown = app.cut_through_preview().expect("要有預覽");
    assert_eq!(shown.solids.len(), 2);
    assert!(shown.solids.iter().all(|(key, _)| app.meshes.contains_key(key)), "和主要預覽一起出現");
    assert!(!shown.hides(&ids[0]) && shown.hides(&ids[1]) && shown.hides(&ids[2]));

    app.commit_feature_session();
    wait(&mut app, |a| a.pending_verify.is_none());
    assert!(!app.status_is_err());
    assert!(app.cut_through_preview().is_none());
    let volumes: Vec<f64> = app.doc().flatten(false).iter().map(|f| app.meshes[&geom_key(&f.geom)].volume).collect();
    assert_eq!(volumes.len(), 3);
    assert!(volumes.iter().all(|v| *v < 6500.0), "三個都有孔：{volumes:?}");
}
