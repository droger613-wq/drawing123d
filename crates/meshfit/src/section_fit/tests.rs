//! 擬合測試。形狀與異常輸入取自 SurfaceCraft（版本 e8293d0）的 `chains/tests.rs`，
//! 拿掉自動約束的檢查，改用本專案的草圖圖元。

use super::*;
use crate::section_cut::section_cut;
use crate::testmesh::{add_noise, revolve};
use geom::sketch::{dist2, entity_ends, profile_chains};
use std::f64::consts::TAU;

type P2 = [f64; 2];

pub(super) enum Seg {
    Line(P2, P2),
    /// 圓心、半徑、起訖角（度）。
    Arc(P2, f64, f64, f64),
}

/// 沿形狀每隔約 `step` mm 取一點。
pub(super) fn sample(segs: &[Seg], step: f64) -> Vec<P2> {
    let mut out: Vec<P2> = Vec::new();
    for s in segs {
        let len = match s {
            Seg::Line(a, b) => dist2(*a, *b),
            Seg::Arc(_, r, a0, a1) => (a1 - a0).abs().to_radians() * r,
        };
        let n = (len / step).ceil().max(1.0) as usize;
        for k in 0..n {
            let f = k as f64 / n as f64;
            out.push(match s {
                Seg::Line(a, b) => [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f],
                Seg::Arc(c, r, a0, a1) => {
                    let a = (a0 + (a1 - a0) * f).to_radians();
                    [c[0] + r * a.cos(), c[1] + r * a.sin()]
                }
            });
        }
    }
    out
}

/// 旋轉 `deg` 度、平移 `t`，再加高斯雜訊。
pub(super) fn scan(pts: &[P2], deg: f64, t: P2, sigma: f64, seed: u64) -> Vec<P2> {
    let mut rng = fastrand::Rng::with_seed(seed);
    let mut gauss = || sigma * (-2.0 * rng.f64().max(1e-12).ln()).sqrt() * (TAU * rng.f64()).cos();
    let (s, c) = deg.to_radians().sin_cos();
    pts.iter().map(|p| [c * p[0] - s * p[1] + t[0] + gauss(), s * p[0] + c * p[1] + t[1] + gauss()]).collect()
}

pub(super) fn rounded_rect(w: f64, h: f64, r: f64) -> Vec<Seg> {
    vec![
        Seg::Line([r, 0.0], [w - r, 0.0]),
        Seg::Arc([w - r, r], r, -90.0, 0.0),
        Seg::Line([w, r], [w, h - r]),
        Seg::Arc([w - r, h - r], r, 0.0, 90.0),
        Seg::Line([w - r, h], [r, h]),
        Seg::Arc([r, h - r], r, 90.0, 180.0),
        Seg::Line([0.0, h - r], [0.0, r]),
        Seg::Arc([r, r], r, 180.0, 270.0),
    ]
}

/// 長孔：兩條直線、兩個半圓，半徑 5。
pub(super) fn slot() -> Vec<Seg> {
    vec![
        Seg::Line([-15.0, -5.0], [15.0, -5.0]),
        Seg::Arc([15.0, 0.0], 5.0, -90.0, 90.0),
        Seg::Line([15.0, 5.0], [-15.0, 5.0]),
        Seg::Arc([-15.0, 0.0], 5.0, 90.0, 270.0),
    ]
}

/// D 形：253.74° 的圓弧（半徑 10）與它的弦。
pub(super) fn d_shape() -> Vec<Seg> {
    let (a0, a1) = (143.13_f64, 143.13 + 253.74_f64);
    let at = |a: f64| [10.0 * a.to_radians().cos(), 10.0 * a.to_radians().sin()];
    vec![Seg::Arc([0.0, 0.0], 10.0, a0, a1), Seg::Line(at(a1), at(a0))]
}

/// （直線、圓弧、圓）的數量。
pub(super) fn counts(ents: &[SketchEntity]) -> (usize, usize, usize) {
    let n = |f: fn(&SketchEntity) -> bool| ents.iter().filter(|e| f(e)).count();
    (
        n(|e| matches!(e, SketchEntity::Line { .. })),
        n(|e| matches!(e, SketchEntity::Arc { .. })),
        n(|e| matches!(e, SketchEntity::Circle { .. })),
    )
}

pub(super) fn radii(ents: &[SketchEntity]) -> Vec<f64> {
    ents.iter()
        .filter_map(|e| match e {
            SketchEntity::Arc { r, .. } | SketchEntity::Circle { r, .. } => Some(*r),
            _ => None,
        })
        .collect()
}

pub(super) fn ids() -> impl FnMut() -> String {
    let mut n = 0;
    move || {
        n += 1;
        format!("e{n}")
    }
}

fn fit(points: Vec<P2>, closed: bool) -> SectionFit {
    fit_section(&SectionChain { points, closed }, DEFAULT_SECTION_TOLERANCE, &mut ids()).unwrap()
}

/// 相鄰圖元的端點要接得上（遠小於 `profile_chains` 的 0.0001 mm）。
fn assert_joined(ents: &[SketchEntity]) {
    for w in ents.windows(2) {
        let (a, b) = (entity_ends(&w[0]), entity_ends(&w[1]));
        let gap = a.iter().flat_map(|p| b.iter().map(|q| dist2(*p, *q))).fold(f64::INFINITY, f64::min);
        assert!(gap < 1e-6, "接點差 {gap}：{w:?}");
    }
}

#[test]
fn shapes_are_recovered_for_every_seed() {
    for seed in 0..10u64 {
        for (deg, t) in [(0.7, [12.3, -4.5]), (-0.9, [0.0, 0.0]), (90.6, [-30.0, 8.0])] {
            for (shape, expected, r) in
                [(rounded_rect(40.0, 20.0, 5.0), (4, 4, 0), 5.0), (slot(), (2, 2, 0), 5.0), (d_shape(), (1, 1, 0), 10.0)]
            {
                let f = fit(scan(&sample(&shape, 0.25), deg, t, 0.02, seed), true);
                assert_eq!(counts(&f.entities), expected, "種子 {seed}、{deg}°：{:?}", f.entities);
                // 原版靠相切與等半徑約束把誤差壓在 0.05 內；這裡沒有約束，90° 小圓角的誤差較大
                assert!(radii(&f.entities).iter().all(|x| (x - r).abs() < 0.15), "{:?}", radii(&f.entities));
                assert!(f.rms <= 0.05 && f.max <= 0.15, "rms {}、max {}", f.rms, f.max);
                assert_joined(&f.entities);
                let loops = profile_chains(&f.entities);
                assert_eq!((loops.len(), loops[0].len()), (1, f.entities.len()));
            }
        }
    }
}

#[test]
fn clockwise_chain_gives_the_same_shape() {
    let mut pts = sample(&rounded_rect(40.0, 20.0, 5.0), 0.25);
    pts.reverse();
    let f = fit(pts, true);
    assert_eq!(counts(&f.entities), (4, 4, 0));
    assert_eq!(profile_chains(&f.entities).len(), 1);
    // 圓弧方向弄反會變成 270° 的外側弧，誤差看不出來，要直接看角度
    for e in &f.entities {
        if let SketchEntity::Arc { a0, a1, .. } = e {
            assert!((a1 - a0 - TAU / 4.0).abs() < 0.05, "{e:?}");
        }
    }
}

#[test]
fn open_chain_stays_open() {
    let l = [
        Seg::Line([0.0, 0.0], [20.0, 0.0]),
        Seg::Arc([20.0, 5.0], 5.0, -90.0, 0.0),
        Seg::Line([25.0, 5.0], [25.0, 25.0]),
    ];
    let f = fit(scan(&sample(&l, 0.25), 0.7, [0.0, 0.0], 0.02, 7), false);
    assert_eq!(counts(&f.entities), (2, 1, 0));
    assert_joined(&f.entities);
    assert!(profile_chains(&f.entities).is_empty());
}

#[test]
fn circle_and_long_wave() {
    let circle: Vec<P2> = (0..120).map(|k| (f64::from(k) / 120.0 * TAU).sin_cos()).map(|(s, c)| [20.0 + 4.0 * c, 10.0 + 4.0 * s]).collect();
    let f = fit(circle, true);
    assert_eq!(counts(&f.entities), (0, 0, 1));
    assert!((radii(&f.entities)[0] - 4.0).abs() < 1e-6);

    let wave: Vec<P2> = (0..3000).map(|k| f64::from(k) * 0.02).map(|x| [x, 5.0 * x.sin()]).collect();
    let f = fit(wave, false);
    assert!(f.entities.len() > 20);
    assert_joined(&f.entities);
}

#[test]
fn hostile_chains_do_not_panic() {
    let mut rng = fastrand::Rng::with_seed(3);
    let noise: Vec<P2> = (0..3000).map(|_| [rng.f64() * 100.0, rng.f64() * 100.0]).collect();
    let weird: Vec<(Vec<P2>, bool)> = vec![
        (vec![], true),
        (vec![[0.0, 0.0]], false),
        (vec![[0.0, 0.0]; 50], true),
        (vec![[f64::NAN, 0.0], [1.0, 1.0], [2.0, 0.0]], false),
        (vec![[0.0, 0.0], [1e300, 1e300], [-1e300, 5.0], [3.0, 3.0], [4.0, 1e-300]], true),
        ((0..300).map(|k| [f64::from(k % 7), f64::from(k % 5)]).collect(), true),
        ((0..100).map(|k| [f64::from(k), 0.0]).collect(), true),
        (noise, true),
    ];
    for (points, closed) in weird {
        let chain = SectionChain { points, closed };
        for tol in [0.05, f64::NAN, -1.0, 0.0, f64::INFINITY, 1e300] {
            let _ = fit_section(&chain, tol, &mut ids());
        }
    }
}

/// 讀樣本網格，切出剖面並逐條擬合。
fn fit_sample(file: &str, plane: &[f64; 16], tol: f64) -> Vec<SectionFit> {
    let path = format!("{}/../../tests/fixtures/mesh-samples/{file}.stl", env!("CARGO_MANIFEST_DIR"));
    let mesh = geom::stl::weld_mesh(&geom::stl::parse_stl_any(&std::fs::read(path).unwrap()).unwrap(), 1e-6);
    section_cut(&mesh, plane, 0.0).iter().map(|c| fit_section(c, tol, &mut ids()).unwrap()).collect()
}

/// 水平切面 z = `h`。
fn at_height(h: f64) -> [f64; 16] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -h, 1.0]
}

/// y = 0 切面，局部座標是（x, z）。
const ALONG_AXIS: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0];

#[test]
fn sample_meshes_give_the_expected_entities() {
    for (file, plane, tol, mut want, r) in [
        ("box_hole_40x40x10_d10", at_height(5.0), 0.05, vec![(0, 0, 1), (4, 0, 0)], 5.0),
        ("fillet_box_40x30x20_r5", at_height(10.0), 0.05, vec![(4, 4, 0)], 5.0),
        ("cylinder_r20_h40", at_height(20.0), 0.05, vec![(0, 0, 1)], 20.0),
        ("torus_R30_r8", ALONG_AXIS, 0.05, vec![(0, 0, 1); 2], 8.0),
        ("sphere_on_cylinder_r20", ALONG_AXIS, 0.05, vec![(3, 1, 0)], 20.0),
        ("noisy_cylinder_r20_h40_s015", at_height(20.0), 0.3, vec![(0, 0, 1)], 20.0),
        ("noisy_box_40x30x20_s015", at_height(9.0), 0.3, vec![(4, 0, 0)], 0.0),
    ] {
        let fits = fit_sample(file, &plane, tol);
        let mut got: Vec<_> = fits.iter().map(|f| counts(&f.entities)).collect();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got, want, "{file}");
        for f in &fits {
            assert!(radii(&f.entities).iter().all(|x| (x - r).abs() < 0.05), "{file}：{:?}", radii(&f.entities));
        }
    }
}

/// 只有角點的長直線，角點剛好共圓時不能認成圓弧。
#[test]
fn concyclic_corners_are_not_an_arc() {
    let fits = fit_sample("stepped_shaft", &ALONG_AXIS, 0.05);
    assert_eq!(fits.iter().map(|f| counts(&f.entities)).collect::<Vec<_>>(), [(16, 0, 0)]);
}

/// 圓管加 0.03 mm 雜訊，容差取雜訊的 2 倍。
#[test]
fn noise_does_not_add_entities() {
    let mut m = revolve(&[(5.0, 0.0), (10.0, 0.0), (10.0, 4.0), (5.0, 4.0)], 96, true);
    add_noise(&mut m, 0.03, 7);
    let fits: Vec<_> = section_cut(&m, &at_height(1.5), 0.0).iter().map(|c| fit_section(c, 0.06, &mut ids()).unwrap()).collect();
    assert_eq!(fits.iter().map(|f| counts(&f.entities)).collect::<Vec<_>>(), [(0, 0, 1); 2]);
}
