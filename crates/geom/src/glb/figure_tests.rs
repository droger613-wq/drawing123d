use super::super::parse_glb;
use super::*;
use crate::figure::carried;
use crate::{Geom, decode_mesh_b64};

fn arm() -> super::super::GlbImport {
    parse_glb(include_bytes!("testdata/arm.glb"), "手").unwrap()
}

/// 播到這個時間時，這個實體每個頂點的位置。
fn points(import: &super::super::GlbImport, name: &str, motion: &str, at: f64) -> Vec<[f64; 3]> {
    let rig = import.rig.as_ref().unwrap();
    let item = import.items.iter().find(|i| i.name == name).unwrap();
    let Geom::Mesh { data, hash, .. } = &item.geom else { panic!("網格") };
    let skin = item.skin.as_ref().unwrap();
    let motion = rig.motions.iter().find(|m| m.name == motion).unwrap();
    let carry = skin.carry(&rig.placed(&rig.pose(&motion.tracks().unwrap(), at)));
    let whole: VertexBones = [(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
    let vertices = skin.weights.as_ref().map(|w| {
        assert_eq!(&w.mesh, hash);
        w.vertices().unwrap()
    });
    let mesh = decode_mesh_b64(data).unwrap();
    let point = |(i, p): (usize, &[f32])| {
        let to = vertices.as_ref().map_or(&whole, |v| &v[i]);
        carried(&carry, to, [p[0].into(), p[1].into(), p[2].into()])
    };
    mesh.positions.chunks_exact(3).enumerate().map(point).collect()
}

/// 標準答案由 three.js 算出，見 testdata/make.mjs。
#[test]
fn every_vertex_moves_like_in_three_js() {
    let import = arm();
    assert!(import.warnings.is_empty(), "{:?}", import.warnings);
    let cases: Value = serde_json::from_str(include_str!("testdata/arm.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let (motion, at) = (case["motion"].as_str().unwrap(), case["at"].as_f64().unwrap());
        for (name, want) in case["parts"].as_object().unwrap() {
            let got = points(&import, name, motion, at);
            let want: Vec<[f64; 3]> = serde_json::from_value(want.clone()).unwrap();
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(&want) {
                // 曲線改成每秒 30 點的直線，容許一點誤差
                assert!((0..3).all(|k| (g[k] - w[k]).abs() < 1.0), "{name} {motion} {at}：{g:?} {w:?}");
            }
        }
    }
}

#[test]
fn bones_and_motions_are_kept_without_the_still_parts() {
    let import = arm();
    let rig = import.rig.unwrap();
    let names: Vec<_> = rig.bones.iter().map(|b| (b.name.as_str(), b.parent)).collect();
    assert_eq!(names, [("外層", None), ("上臂", Some(0)), ("前臂", Some(1))]);
    let motions: Vec<_> = rig.motions.iter().map(|m| (m.id.as_str(), m.name.as_str(), m.secs)).collect();
    assert_eq!(motions, [("mo_1", "揮手", 1.0), ("mo_2", "跳", 1.5)]);
    assert_eq!(rig.motions[0].tracks().unwrap().len(), 1, "一直沒變的大小不用留");
    // 地板不在骨頭下面，不跟著動
    let still: Vec<_> = import.items.iter().filter(|i| i.skin.is_none()).map(|i| i.name.as_str()).collect();
    assert_eq!(still, ["地板"]);
}

#[test]
fn a_curve_goes_through_its_keys() {
    // 兩點之間進出都是 0：中間剛好一半
    let (times, values) = straighten(&[0.0, 1.0], &[0.0, 0.0, 0.0, 0.0, 10.0, 0.0], 1);
    assert_eq!((times[0], times.last(), values[0], values.last()), (0.0, Some(&1.0), 0.0, Some(&10.0)));
    let half = times.iter().position(|t| (t - 0.5).abs() < 1e-5).unwrap();
    assert!((values[half] - 5.0).abs() < 1e-4);
    assert!(values[3] < 1.0, "慢慢開始");
}

#[test]
fn a_file_without_bones_or_motions_is_not_a_figure() {
    let root = serde_json::json!({ "nodes": [{ "name": "箱子" }] });
    assert!(Figure::read(&root, &[], &[0], "箱子").unwrap().is_none());
}
