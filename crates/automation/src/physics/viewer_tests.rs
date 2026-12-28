use super::*;
use crate::{Api, Paths};
use doc::anim_export::Interactive;
use geom::physics::{BodyKind, BodySetup};
use geom::{Geom, PrimKind, Transform};

/// 地上一塊板、空中一顆會掉的方塊。
fn falling() -> (Doc, [String; 2]) {
    let mut doc = Doc::default();
    let mut add = |z: f64, name: &str| {
        let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        doc.add_solid(g, Transform { p: [0.0, 0.0, z], ..Default::default() }, name, None)
    };
    let ids = [add(0.0, "板"), add(200.0, "方塊")];
    doc.physics.bodies.push(BodySetup::new(AnimTarget::node(&ids[1]), BodyKind::Dynamic));
    (doc, ids)
}

fn export(doc: &Doc, picked: &dyn Fn(&str, &str) -> bool) -> Value {
    let content = Interactive { physics: true, ..Default::default() };
    let plan = doc.scene_export_plan(&[], picked, &Default::default(), content).unwrap();
    assert!(plan.physics);
    let mut out = plan.interact.unwrap();
    attach_physics(doc, &mut Api::new(Paths::unrestricted()).kernel, &mut out).unwrap();
    out
}

#[test]
fn every_exported_solid_joins_and_it_starts_by_itself() {
    let (doc, ids) = falling();
    assert!(doc.physics_moves());
    let out = export(&doc, &|_, _| true);
    let p = &out["physics"];
    assert_eq!((&p["auto"], &p["ground"], &p["dt"]), (&json!(true), &json!(0.0), &json!(doc.physics.dt)));
    let bodies = p["bodies"].as_array().unwrap();
    let seen: Vec<_> = bodies
        .iter()
        .map(|b| (out["objects"][b["object"].as_u64().unwrap() as usize]["id"].as_str().unwrap(), b["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(seen, [(ids[0].as_str(), "fixed"), (ids[1].as_str(), "dynamic")]);
    assert_eq!(p["shapes"].as_array().unwrap().len(), 2, "板用網格、方塊用凸形");
    assert_eq!(out["nodes"], json!([]), "只要物理時不帶節點");
}

#[test]
fn objects_left_out_of_the_file_do_not_collide() {
    let (doc, ids) = falling();
    let out = export(&doc, &|_, id| id == ids[1]);
    assert_eq!(out["physics"]["bodies"].as_array().unwrap().len(), 1);
}

#[test]
fn a_game_project_gets_the_same_physics() {
    use play::physics_data::PhysicsData;
    let (doc, ids) = falling();
    let content = Interactive { physics: true, ..Default::default() };
    let plan = doc.scene_export_plan(&[], &|_, id| id == ids[1], &Default::default(), content).unwrap();
    let mut play = doc.play_data(content).unwrap();
    attach_play(&doc, &mut Api::new(Paths::unrestricted()).kernel, &plan.interact.unwrap(), &mut play).unwrap();
    let data = PhysicsData::read(&play.physics.unwrap()).unwrap();
    assert!(data.auto && data.settings.ground_height_mm == Some(0.0));
    assert_eq!(data.targets, [AnimTarget::node(&ids[1])], "沒匯出的不碰撞");
    assert!(!data.bodies[0].shape.is_empty());
}
