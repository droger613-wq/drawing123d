//! 暫時檔：比較現有 `fit_closed_loop` 與 SurfaceCraft 的擬合，結果印成表格。

use super::tests::{counts, d_shape, ids, radii, rounded_rect, sample, scan, slot};
use super::*;
use crate::section_cut::section_cut;
use geom::recognize::{fit_closed_loop, FittedLoop, ProfileSeg};
use geom::sketch::{arc_from_3, entity_distance};
use std::time::Instant;

fn old(chain: &SectionChain, scale: f64) -> Option<Vec<SketchEntity>> {
    if !chain.closed {
        return None;
    }
    let mut id = ids();
    Some(match fit_closed_loop(&chain.points, scale, false)? {
        FittedLoop::Circle { center, r, .. } => vec![SketchEntity::Circle { id: id(), c: center, r }],
        FittedLoop::Chain { segs, .. } => segs
            .iter()
            .filter_map(|s| match *s {
                ProfileSeg::Line { a, b } => Some(SketchEntity::Line { id: id(), a, b }),
                ProfileSeg::Arc { a, mid, b } => arc_from_3(a, b, mid, id()),
            })
            .collect(),
    })
}

fn extent(p: &[[f64; 2]]) -> f64 {
    let w = |k: usize| p.iter().map(|q| q[k]).fold(f64::MIN, f64::max) - p.iter().map(|q| q[k]).fold(f64::MAX, f64::min);
    w(0).hypot(w(1))
}

/// 四種做法：現有（容差隨尺寸）、現有（最大誤差＝容差）、現有（最大誤差＝3 倍容差）、SurfaceCraft。
fn run(chain: &SectionChain, tol: f64) -> [(Option<Vec<SketchEntity>>, u128); 4] {
    let timed = |f: &dyn Fn() -> Option<Vec<SketchEntity>>| {
        let t = Instant::now();
        let r = f();
        (r, t.elapsed().as_micros())
    };
    [
        timed(&|| old(chain, extent(&chain.points))),
        timed(&|| old(chain, tol / 0.0025)),
        timed(&|| old(chain, 3.0 * tol / 0.0025)),
        timed(&|| fit_section(chain, tol, &mut ids()).ok().map(|f| f.entities)),
    ]
}

fn cell(ents: &Option<Vec<SketchEntity>>, chain: &SectionChain, r: Option<f64>) -> String {
    let Some(e) = ents else { return "無結果".into() };
    let max = chain.points.iter().map(|p| e.iter().map(|x| entity_distance(x, *p)).fold(f64::MAX, f64::min)).fold(0.0, f64::max);
    let dr = r.map(|r| radii(e).iter().map(|x| (x - r).abs()).fold(0.0, f64::max));
    let (l, a, c) = counts(e);
    format!("{l}/{a}/{c} 偏{max:.3} 徑{}", dr.map_or("-".into(), |d| format!("{d:.3}")))
}

#[test]
fn compare_on_sample_meshes() {
    let z = |h: f64| [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., -h, 1.];
    // y = 0 平面：局部 x＝x、y＝z、z＝−y
    let y0 = [1., 0., 0., 0., 0., 0., -1., 0., 0., 1., 0., 0., 0., 0., 0., 1.];
    println!("CMP|樣本|點數|預期|現有(尺寸)|現有(1倍)|現有(3倍)|SurfaceCraft|時間us");
    for (file, plane, tol, want, r) in [
        ("box_hole_40x40x10_d10", z(5.0), 0.05, "4/0/0,0/0/1", Some(5.0)),
        ("fillet_box_40x30x20_r5", z(10.0), 0.05, "4/4/0", Some(5.0)),
        ("box_filleted", z(5.0), 0.05, "?", None),
        ("hex_prism_r20_h10", z(5.0), 0.05, "6/0/0", None),
        ("stepped_shaft", y0, 0.05, "16/0/0", None),
        ("cylinder_r20_h40", z(20.0), 0.05, "0/0/1", Some(20.0)),
        ("large_cylinder_r200_h800", z(300.0), 0.05, "0/0/1", Some(200.0)),
        ("large_cylinder_r200_h800", z(300.0), 0.2, "0/0/1", Some(200.0)),
        ("small_sphere_r1", z(0.01), 0.05, "0/0/1", Some(1.0)),
        ("small_sphere_r1", z(0.01), 0.01, "0/0/1", Some(1.0)),
        ("torus_R30_r8", y0, 0.05, "0/0/1 x2", Some(8.0)),
        ("sphere_on_cylinder_r20", y0, 0.05, "3/1/0", Some(20.0)),
        ("noisy_cylinder", z(10.0), 0.05, "0/0/1", Some(10.0)),
        ("noisy_box", z(5.0), 0.05, "4/0/0", None),
        ("noisy_cylinder_r20_h40_s015", z(20.0), 0.3, "0/0/1", Some(20.0)),
        ("noisy_cylinder_r20_h40_s015", z(20.0), 0.05, "0/0/1", Some(20.0)),
        ("noisy_box_40x30x20_s015", z(9.0), 0.3, "4/0/0", None),
        ("plate_countersink_big", z(4.0), 0.05, "?", None),
        ("multi_level", y0, 0.05, "?", None),
        ("boss_fillet", y0, 0.05, "?", None),
        ("organic_blob", z(1.0), 0.05, "-", None),
        ("organic_blob", z(1.0), 0.5, "-", None),
        ("open_box", z(5.0), 0.05, "開口", None),
    ] {
        let path = format!("{}/../../tests/fixtures/mesh-samples/{file}.stl", env!("CARGO_MANIFEST_DIR"));
        let mesh = geom::stl::weld_mesh(&geom::stl::parse_stl_any(&std::fs::read(path).unwrap()).unwrap(), 1e-6);
        for chain in section_cut(&mesh, &plane, 0.0) {
            let res = run(&chain, tol);
            let r = if chain.points.len() > 4 { r } else { None };
            let cells: Vec<String> = res.iter().map(|x| cell(&x.0, &chain, r)).collect();
            let us: Vec<String> = res.iter().map(|x| x.1.to_string()).collect();
            let kind = if chain.closed { "" } else { "開" };
            println!("CMP|{file} t{tol}|{}{kind}|{want}|{}|{}", chain.points.len(), cells.join("|"), us.join(","));
        }
    }
}

#[test]
fn compare_on_noisy_shapes() {
    println!("CMP2|形狀|雜訊|容差|間距|正確次數(共 40)：現有(尺寸)、(1倍)、(3倍)、SurfaceCraft|正確時最大半徑誤差");
    for (name, shape, want, r) in
        [("圓角矩形", rounded_rect(40.0, 20.0, 5.0), (4, 4, 0), 5.0), ("長孔", slot(), (2, 2, 0), 5.0), ("D形", d_shape(), (1, 1, 0), 10.0)]
    {
        for step in [0.25, 1.0] {
            for sigma in [0.0_f64, 0.005, 0.02, 0.05, 0.1] {
                let tol = (2.0 * sigma).max(0.05);
                let (mut ok, mut dr) = ([0; 4], [0.0_f64; 4]);
                for seed in 0..40 {
                    let points = scan(&sample(&shape, step), 0.7, [3.0, 2.0], sigma, seed);
                    let chain = SectionChain { points, closed: true };
                    if let Ok(f) = fit_section(&chain, tol, &mut ids())
                        && counts(&f.entities) != want
                        && sigma < 0.06
                    {
                        println!("CMP3|{name}|σ{sigma}|間距{step}|種子{seed}|rms{:.3} max{:.3}|{:?}", f.rms, f.max, f.entities);
                    }
                    for (k, (e, _)) in run(&chain, tol).iter().enumerate() {
                        if let Some(e) = e
                            && counts(e) == want
                        {
                            ok[k] += 1;
                            dr[k] = radii(e).iter().map(|x| (x - r).abs()).fold(dr[k], f64::max);
                        }
                    }
                }
                println!("CMP2|{name}|{sigma}|{tol}|{step}|{ok:?}|{dr:.3?}");
            }
        }
    }
}
