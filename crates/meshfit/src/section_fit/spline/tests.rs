use super::*;
use geom::sketch::{profile_chains, sample_entity};
use std::f64::consts::{PI, TAU};

const TOL: f64 = 0.05;

fn fit(points: Vec<P2>, closed: bool) -> SectionFit {
    let mut n = 0;
    fit_section_spline(&SectionChain { points, closed }, TOL, &mut || {
        n += 1;
        format!("e{n}")
    })
    .expect("應能擬合")
}

/// 每個座標加上標準差 `sigma` 的雜訊。
fn noisy(mut p: Vec<P2>, sigma: f64, seed: u64) -> Vec<P2> {
    let mut rng = fastrand::Rng::with_seed(seed);
    for v in p.iter_mut().flatten() {
        let g = (-2.0 * rng.f64().max(1e-12).ln()).sqrt() * (TAU * rng.f64()).cos();
        *v += sigma * g;
    }
    p
}

fn peanut(n: usize) -> Vec<P2> {
    (0..n)
        .map(|i| {
            let t = TAU * i as f64 / n as f64;
            let r = 20.0 + 4.0 * (2.0 * t).cos();
            [r * t.cos(), r * t.sin()]
        })
        .collect()
}

/// 底與兩側是直線，頂端是半個正弦波。
fn dome(n: usize) -> Vec<P2> {
    let f = |k: usize| k as f64 / n as f64;
    let mut p: Vec<P2> = (0..n).map(|k| [40.0 * f(k), 0.0]).collect();
    p.extend((0..n).map(|k| [40.0, 20.0 * f(k)]));
    p.extend((0..2 * n).map(|k| [40.0 - 20.0 * f(k), 20.0 + 8.0 * (PI * f(k) / 2.0).sin()]));
    p.extend((0..n).map(|k| [0.0, 20.0 - 20.0 * f(k)]));
    p
}

fn line_and_spline_count(fit: &SectionFit) -> (usize, usize) {
    let count = |f: fn(&SketchEntity) -> bool| fit.entities.iter().filter(|e| f(e)).count();
    (
        count(|e| matches!(e, SketchEntity::Line { .. })),
        count(|e| matches!(e, SketchEntity::Spline { .. })),
    )
}

/// 圖元上的點離 `truth`（封閉折線）最遠多少。
fn farthest(fit: &SectionFit, truth: &[P2]) -> f64 {
    let gap = |q: P2| {
        (0..truth.len())
            .map(|i| dist2(q, closest_point_on_seg(q, truth[i], truth[(i + 1) % truth.len()])))
            .fold(f64::INFINITY, f64::min)
    };
    fit.entities.iter().flat_map(|e| sample_entity(e, 64)).map(gap).fold(0.0, f64::max)
}

fn assert_one_loop(fit: &SectionFit) {
    assert_eq!(profile_chains(&fit.entities).len(), 1, "{:?}", fit.entities);
    assert!(geom::nurbs::NurbsCurveData::from_profile_entities(&fit.entities).is_ok());
}

#[test]
fn a_smooth_loop_becomes_one_closed_spline_with_few_points() {
    let out = fit(peanut(200), true);
    let [SketchEntity::Spline { pts, closed: true, .. }] = out.entities.as_slice() else {
        panic!("{:?}", out.entities)
    };
    assert!(pts.len() <= 20, "{}", pts.len());
    assert!(out.rms <= TOL && out.max <= 3.0 * TOL, "{out:?}");
    assert!(farthest(&out, &peanut(4000)) < 0.12);
}

#[test]
fn noise_is_averaged_out_instead_of_followed() {
    for seed in 0..5 {
        let out = fit(noisy(peanut(600), 0.02, seed), true);
        let [SketchEntity::Spline { pts, closed: true, .. }] = out.entities.as_slice() else {
            panic!("{:?}", out.entities)
        };
        assert!(pts.len() <= 24, "雜訊不該增加控制點：{}", pts.len());
        let gap = farthest(&out, &peanut(4000));
        assert!(gap < 0.12, "種子 {seed} 離真實形狀 {gap}");
    }
}

#[test]
fn straight_runs_stay_lines_and_corners_are_kept() {
    for (points, seed) in [(dome(20), None), (dome(100), Some(1)), (dome(100), Some(2))] {
        let points = seed.map_or(points.clone(), |s| noisy(points, 0.02, s));
        let out = fit(points, true);
        assert_eq!(line_and_spline_count(&out), (3, 1), "{:?}", out.entities);
        assert_one_loop(&out);
        for corner in [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]] {
            let near = out
                .entities
                .iter()
                .flat_map(geom::sketch::entity_ends)
                .map(|e| dist2(e, corner))
                .fold(f64::INFINITY, f64::min);
            assert!(near < 0.1, "尖角 {corner:?} 差 {near}");
        }
    }
}

#[test]
fn a_shape_with_one_corner_still_closes() {
    let drop = (0..200)
        .map(|i| {
            let t = TAU * f64::from(i) / 200.0;
            [10.0 * t.cos(), 10.0 * t.sin() * (t / 2.0).sin()]
        })
        .collect();
    let out = fit(drop, true);
    assert_eq!(line_and_spline_count(&out), (0, 2), "{:?}", out.entities);
    assert_one_loop(&out);
}

#[test]
fn an_open_chain_keeps_its_ends() {
    let points: Vec<P2> = (0..80)
        .map(|i| {
            let t = f64::from(i) / 79.0;
            [60.0 * t, 6.0 * (TAU * t).sin()]
        })
        .collect();
    let (first, last) = (points[0], points[79]);
    let out = fit(points, false);
    let [SketchEntity::Spline { pts, closed: false, .. }] = out.entities.as_slice() else {
        panic!("{:?}", out.entities)
    };
    assert!(dist2(pts[0], first) < 1e-9 && dist2(pts[pts.len() - 1], last) < 1e-9);
}

#[test]
fn a_circle_stays_a_circle_and_a_triangle_stays_lines() {
    let circle = (0..90).map(|i| TAU * f64::from(i) / 90.0).map(|t| [10.0 * t.cos(), 10.0 * t.sin()]).collect();
    assert!(matches!(fit(circle, true).entities.as_slice(), [SketchEntity::Circle { .. }]));
    let out = fit(vec![[0.0, 0.0], [20.0, 0.0], [5.0, 15.0]], true);
    assert_eq!(line_and_spline_count(&out), (3, 0), "{:?}", out.entities);
    assert_one_loop(&out);
}

#[test]
fn bad_input_is_reported() {
    let mut id = String::new;
    let mut run = |points: Vec<P2>| fit_section_spline(&SectionChain { points, closed: false }, TOL, &mut id);
    assert_eq!(run(vec![[0.0, 0.0], [f64::NAN, 1.0]]), Err(SectionFitError::NotFinite));
    assert_eq!(run(vec![[0.0, 0.0], [0.01, 0.0]]), Err(SectionFitError::TooShort));
    assert_eq!(run(Vec::new()), Err(SectionFitError::TooShort));
}
