//! 用文件的物理設定建立邊跑邊算的物理。角色、重力、反彈、地面、關節與
//! [`simulate_doc`](super::simulate_doc) 同一份；不銜接段落，要移動的物件由呼叫端每幀帶著走。

use super::{PhysicsOptions, build_bodies, build_joints, flat_target, sim_settings};
use crate::{ApiError, Code};
use doc::Doc;
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::object_id;
use geom::physics::PhysicsSetup;
use kernel_api::GeometryKernel;
use play::physics_data::PhysicsData;
use serde_json::Value;

use sim::physics::{Live, PhysBody, PhysJoint};

/// 沒填密度的物件用這個，和動畫分頁的預設相同（kg/m³）。
const DEFAULT_DENSITY: f64 = 1000.0;

pub(super) struct LiveDoc {
    pub live: Live,
    /// 每個物理物件對應的文件物件，順序同 `live` 的編號。沒設定角色的是固定。
    pub targets: Vec<AnimTarget>,
}

/// 執行互動時要的物理，只放 `keep` 的物件。只讀文件；沒有任何物理設定也可以建立：全部固定，之後再改成會動。
/// `asked` 是 `Doc::logic_setup` 的 `physics`，沒有物理積木（null）時一打開就開始。
pub fn live_data<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    asked: &Value,
    keep: &dyn Fn(&AnimTarget) -> bool,
) -> Result<PhysicsData, ApiError> {
    let setup = kept_setup(doc, keep);
    let Parts { bodies, joints, targets } = parts(doc, kernel, &setup, keep)?;
    let list = |key: &str| serde_json::from_value::<Vec<String>>(asked[key].clone()).unwrap_or_default();
    let moves = may_move(doc, &doc.anim_scene(), &targets, &list("moves"));
    Ok(PhysicsData {
        bodies,
        targets,
        moves,
        joints,
        settings: sim_settings(&setup),
        auto: asked.is_null(),
        speeds: list("speeds"),
        touching: serde_json::from_value(asked["touching"].clone()).unwrap_or_default(),
    })
}

/// 只放 `keep` 的物件。
pub(super) fn live_doc_of<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    keep: &dyn Fn(&AnimTarget) -> bool,
) -> Result<LiveDoc, ApiError> {
    let setup = kept_setup(doc, keep);
    let Parts { bodies, joints, targets } = parts(doc, kernel, &setup, keep)?;
    let live = Live::new(bodies, &joints, &sim_settings(&setup)).map_err(usage)?;
    Ok(LiveDoc { live, targets })
}

fn usage(e: String) -> ApiError {
    ApiError::new(Code::Usage, e).with_field("setup")
}

/// 關節有一端沒放就不接。
fn kept_setup(doc: &Doc, keep: &dyn Fn(&AnimTarget) -> bool) -> PhysicsSetup {
    let mut setup = doc.physics.clone();
    setup.joints.retain(|j| keep(&j.a) && j.b.as_ref().is_none_or(keep));
    setup
}

/// 每個物件途中會不會動：有節點或動畫帶著走，或積木會讓它動（`moves`，見 `Doc::logic_setup`）。
pub(super) fn may_move(doc: &Doc, scene: &AnimScene, targets: &[AnimTarget], moves: &[String]) -> Vec<bool> {
    let nodes = doc.interact.nodes.iter().map(|n| n.target.clone());
    let clips = doc.anim_clips.iter().flat_map(|c| &c.actions).flat_map(|a| a.all_targets());
    let movers: Vec<AnimTarget> = nodes.chain(clips).collect();
    let moved = |t: &AnimTarget| movers.iter().any(|m| scene.is_ancestor_or_self(m, t));
    let asked = |t: &AnimTarget| moves.contains(&object_id(t)) || scene.ancestors(t).iter().any(|a| moves.contains(&object_id(a)));
    targets.iter().map(|t| moved(t) || asked(t)).collect()
}

struct Parts {
    bodies: Vec<PhysBody>,
    joints: Vec<PhysJoint>,
    targets: Vec<AnimTarget>,
}

fn parts<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    setup: &PhysicsSetup,
    keep: &dyn Fn(&AnimTarget) -> bool,
) -> Result<Parts, ApiError> {
    setup.validate().map_err(usage)?;
    let scene = doc.anim_scene();
    let mut flats = doc.flatten(false);
    flats.retain(|f| keep(&flat_target(&scene, f)));
    let opts = PhysicsOptions { density: Some(DEFAULT_DENSITY), ..Default::default() };
    let (metas, mut bodies, _) = build_bodies(kernel, &scene, &flats, setup, &opts)?;
    for b in &mut bodies {
        b.density.get_or_insert(DEFAULT_DENSITY);
    }
    let joints = build_joints(setup, &metas)?;
    Ok(Parts { bodies, joints, targets: metas.into_iter().map(|m| m.target).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Api, Paths};
    use geom::physics::{BodyKind, BodySetup};
    use geom::{Geom, PrimKind, Transform};
    use sim::physics::{PhysBodyKind, Touch};

    fn boxes() -> (Doc, [AnimTarget; 2]) {
        let mut doc = Doc::default();
        let mut add = |z: f64, wide: f64, name: &str| {
            let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
            let at = Transform { p: [0.0, 0.0, z], s: [wide, wide, 1.0], ..Default::default() };
            AnimTarget::node(&doc.add_solid(g, at, name, None))
        };
        let made = [add(0.0, 5.0, "台"), add(200.0, 1.0, "方塊")];
        (doc, made)
    }

    #[test]
    fn the_saved_roles_run_live() {
        let (mut doc, [table, ball]) = boxes();
        doc.physics.bodies.push(BodySetup::new(ball.clone(), BodyKind::Dynamic));
        let mut api = Api::new(Paths::unrestricted());
        let LiveDoc { mut live, targets } = live_doc_of(&doc, &mut api.kernel, &|_| true).unwrap();
        assert_eq!(targets, [table, ball]);
        let data = live_data(&doc, &mut api.kernel, &Value::Null, &|_| true).unwrap();
        assert_eq!((data.auto, data.moves, data.targets == targets), (true, vec![false, false], true));
        let hits: Vec<_> = (0..120).flat_map(|_| live.advance(1.0 / 60.0)).collect();
        assert_eq!(hits, [(0, Touch::Body(1))], "掉在固定的物件上");
        // 引擎落地時會橫移幾 mm，只確認還在台上
        let w = live.world(1);
        assert!(w[14] > live.world(0)[14] + 1.0 && w[14] < 199.0 && w[12].hypot(w[13]) < 10.0, "停在台上 {w:?}");
    }

    #[test]
    fn without_any_setup_everything_waits_to_be_told() {
        let (doc, _) = boxes();
        let mut api = Api::new(Paths::unrestricted());
        let mut live = live_doc_of(&doc, &mut api.kernel, &|_| true).unwrap().live;
        live.advance(0.1);
        assert_eq!((live.kind(1), live.world(1)[14]), (PhysBodyKind::Fixed, 200.0));
        live.set_kind(1, PhysBodyKind::Dynamic).unwrap();
        live.advance(0.1);
        assert!(live.world(1)[14] < 199.0);
        assert!(live_doc_of(&Doc::default(), &mut api.kernel, &|_| true).is_err());
    }
}
