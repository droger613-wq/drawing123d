//! 擬合測試。形狀與異常輸入取自 SurfaceCraft（版本 e8293d0）的 `chains/tests.rs`，
//! 拿掉自動約束的檢查，改用本專案的草圖圖元。

use super::*;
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
                assert!(radii(&f.entities).iter().all(|x| (x - r).abs() < 0.05), "{:?}", radii(&f.entities));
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
