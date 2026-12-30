use super::*;
use geom::figure::{Motion, Role};
use geom::{PrimKind, Transform};

fn cube(doc: &mut Doc, z: f64) -> String {
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    doc.add_solid(geom, Transform { p: [0.0, 0.0, z], ..Default::default() }, "塊", None)
}

fn plan(ids: &[String]) -> FigurePlan {
    let body = Body::guess([-500.0, -100.0, 0.0], [500.0, 100.0, 1000.0]);
    FigurePlan { ids: ids.to_vec(), name: "機器人".into(), body, centers: HashMap::new(), fixed: HashMap::new() }
}

fn bone(doc: &Doc, id: &str) -> Role {
    let Some(SceneNode::Solid(s)) = doc.find(id) else { panic!() };
    Role::ALL[usize::from(s.skin.as_ref().unwrap().bones[0].0)]
}

#[test]
fn objects_become_a_figure_and_can_be_adjusted() {
    let mut doc = Doc::default();
    let (head, body) = (cube(&mut doc, 900.0), cube(&mut doc, 700.0));
    let g = doc.build_figure(&plan(&[head.clone(), body.clone()])).unwrap();
    assert_eq!((doc.nodes.len(), doc.figures()[0].node.name.as_str()), (1, "機器人"));
    assert_eq!((bone(&doc, &head), bone(&doc, &body)), (Role::Head, Role::Chest));

    // 調整：換骨頭、換關節，動作和編號留著
    let mut rig = doc.figures()[0].rig.clone();
    rig.motions.push(Motion::new("mo_1".into(), "揮手".into(), 1.0, &[]));
    doc.set_rig(rig.clone()).unwrap();
    let mut next = plan(std::slice::from_ref(&g));
    next.body.move_point(Role::Head as usize, [0.0, 0.0, 800.0], true);
    next.fixed.insert(body.clone(), Role::Hips);
    assert_eq!(doc.build_figure(&next).unwrap(), g);
    assert_eq!(bone(&doc, &body), Role::Hips);
    let now = doc.figures()[0].rig;
    assert_eq!((&now.id, now.motions.len(), Body::of(now).unwrap()), (&rig.id, 1, next.body));
    assert_eq!(doc.rigs.len(), 1);
}

#[test]
fn adjusting_a_copy_leaves_the_other_alone() {
    let mut doc = Doc::default();
    let id = cube(&mut doc, 900.0);
    let g = doc.build_figure(&plan(&[id])).unwrap();
    let copies = doc.copy_nodes(std::slice::from_ref(&g));
    let twin = doc.nodes.len();
    doc.nodes.extend(copies);
    if let Some(SceneNode::Group(n)) = doc.nodes.get_mut(twin) {
        n.id = "g_twin".into();
    }
    let mut next = plan(&["g_twin".into()]);
    next.body.points[2][2] = 870.0;
    doc.build_figure(&next).unwrap();
    let figures = doc.figures();
    assert_ne!(figures[0].rig.id, figures[1].rig.id);
    assert_eq!(Body::of(figures[0].rig).unwrap(), plan(&[]).body);
}

#[test]
fn a_figure_inside_or_with_its_own_bones_is_refused_untouched() {
    let mut doc = Doc::default();
    let id = cube(&mut doc, 900.0);
    let g = doc.build_figure(&plan(&[id])).unwrap();
    let other = cube(&mut doc, 100.0);
    assert!(doc.build_figure(&plan(&[g.clone(), other])).is_err());
    assert!(doc.build_figure(&plan(&["沒有".into()])).is_err());
    assert_eq!(doc.nodes.len(), 2);
    let mut rig = doc.figures()[0].rig.clone();
    rig.bones.truncate(2);
    doc.set_rig(rig).unwrap();
    assert!(doc.build_figure(&plan(&[g])).is_err());
}
