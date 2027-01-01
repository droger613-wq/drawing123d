use super::*;
use crate::build::{Opening, Wall, WallAlign};
use crate::material::material_preset;
use std::collections::HashSet;

fn part_aabb(part: &ComponentPart) -> ([f64; 3], [f64; 3]) {
    let p = part.t.p;
    let Geom::Prim { kind, params } = &part.geom else {
        panic!("內建家具應只用 PrimKind");
    };
    let (hx, hy, h) = match kind {
        PrimKind::Box => (params["w"] / 2.0, params["d"] / 2.0, params["h"]),
        PrimKind::Cylinder => (params["r"], params["r"], params["h"]),
        other => panic!("不預期的幾何種類：{other:?}"),
    };
    ([p[0] - hx, p[1] - hy, p[2]], [p[0] + hx, p[1] + hy, p[2] + h])
}

#[test]
fn component_ids_unique_and_lookup_roundtrips() {
    let mut seen = HashSet::new();
    for (i, c) in COMPONENTS.iter().enumerate() {
        assert!(!c.id.is_empty());
        assert!(seen.insert(c.id), "重複元件 id：{}", c.id);
        assert_eq!(component(c.id), Some(c));
        assert_eq!(component_index(c.id), Some(i));
    }
    assert_eq!(COMPONENTS.len(), 24);
    assert!(component("missing_item").is_none());
    assert!(component_index("missing_item").is_none());
}

#[test]
fn opening_components_pass_validation_and_fit_wall() {
    let wall = Wall {
        path: vec![[0.0, 0.0], [3000.0, 0.0]],
        closed: false,
        t: 150.0,
        h: 2800.0,
        align: WallAlign::Center,
        cuts: Vec::new(),
    };
    let mut count = 0;
    for def in COMPONENTS {
        let ComponentKind::Opening { kind, w, h, sill } = def.kind else { continue };
        count += 1;
        assert!(component_parts(def.id).is_empty(), "{} 門窗應走 Opening::parts()", def.id);
        let mut o = Opening::new(kind, wall.t);
        (o.w, o.h) = (w, h);
        o.spot = wall.drop_spot_sill(glam::DVec3::new(1500.0, 0.0, 0.0), sill, w, h).expect(def.id);
        assert!((o.spot.sill - sill).abs() < 1e-6, "{} sill", def.id);
        o.check().expect(def.id);
    }
    assert_eq!(count, 7);
}

#[test]
fn furniture_parts_are_valid_grounded_and_within_declared_size() {
    let eps = 1e-6;
    let mut count = 0;
    for def in COMPONENTS {
        let ComponentKind::Furniture { size: [w, d, h] } = def.kind else { continue };
        count += 1;
        let parts = component_parts(def.id);
        assert!(!parts.is_empty(), "{} 不可沒有零件", def.id);
        let mut min_z = f64::INFINITY;
        for part in &parts {
            let Geom::Prim { kind, params } = &part.geom else { panic!("{}", def.id) };
            kind.validate_params(params).unwrap_or_else(|e| panic!("{}：{e}", def.id));
            assert!(part.t.p.iter().all(|v| v.is_finite()), "{} 非有限座標", def.id);
            if let Some(preset) = part.mat {
                assert_eq!(material_preset(preset).id, preset, "{} 未知材質 {preset}", def.id);
            }
            let (lo, hi) = part_aabb(part);
            min_z = min_z.min(lo[2]);
            assert!(lo[0] >= -w / 2.0 - eps && hi[0] <= w / 2.0 + eps, "{} X 越界：{lo:?}..{hi:?} (w={w})", def.id);
            assert!(lo[1] >= -d / 2.0 - eps && hi[1] <= d / 2.0 + eps, "{} Y 越界：{lo:?}..{hi:?} (d={d})", def.id);
            assert!(lo[2] >= -eps && hi[2] <= h + eps, "{} Z 越界：{lo:?}..{hi:?} (h={h})", def.id);
        }
        assert!(min_z <= eps, "{} 沒有貼地（min_z={min_z}）", def.id);
    }
    assert_eq!(count, 17);
}
