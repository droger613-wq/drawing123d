use super::*;
use crate::pathtrace::{build, render_pathtraced_threads};

const DOWN: P3 = [0.0, 0.0, -1.0];
const WHITE: [u8; 3] = [230, 230, 230];
const BLUE: [u8; 3] = [120, 170, 240];

fn glass(rough: f32) -> TriMat {
    TriMat { roughness: rough, opacity: 0.35, ..Default::default() }
}

/// 一個方塊，三角形繞向都朝外。
fn cube(t: &mut Scene, lo: P3, hi: P3, color: [u8; 3], mat: TriMat) {
    let p = |i: usize| -> P3 { std::array::from_fn(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] }) };
    for f in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
        t.triangles.push(([p(f[0]), p(f[1]), p(f[2])], color, mat));
        t.triangles.push(([p(f[0]), p(f[2]), p(f[3])], color, mat));
    }
}

/// 地板；上面 10 mm 處放一塊 4 mm 厚的板子。
fn pane(mat: Option<TriMat>) -> Scene {
    let mut s = Scene { triangles: vec![], lines: vec![], render: true };
    cube(&mut s, [-50.0, -50.0, -5.0], [50.0, 50.0, 0.0], WHITE, TriMat::default());
    if let Some(m) = mat {
        cube(&mut s, [-20.0, -20.0, 10.0], [20.0, 20.0, 14.0], BLUE, m);
    }
    s
}

fn seen(scene: &Scene, light: P3, from: P3, to: P3) -> Seen {
    let root = build(scene, (0..scene.triangles.len()).collect(), 0);
    Walker { scene, root: &root, sun: Sun::new(light, 3, 0, 16), rng: Rng::new(7) }.look(from, to)
}

#[test]
fn 折射進去再出來方向不變() {
    let d = norm([0.6, 0.0, -0.8]);
    let n = [0.0, 0.0, 1.0];
    let inside = refract(d, n, true).unwrap();
    assert!(inside[0] < d[0] && inside[0] > 0.0, "往法線偏");
    let out = refract(inside, n, false).unwrap();
    assert!((0..3).all(|k| (out[k] - d[k]).abs() < 1e-9), "{out:?}");
}

#[test]
fn 從玻璃裡面斜著出不去會全反射() {
    assert!(refract(norm([0.9, 0.0, -0.4]), [0.0, 0.0, 1.0], false).is_none());
}

#[test]
fn 越斜反光越強() {
    assert!((fresnel(1.0) - 0.04).abs() < 1e-9);
    assert!(fresnel(0.1) > 0.5 && fresnel(0.0) > 0.99);
}

#[test]
fn 透過玻璃看到後面的地板而且染了顏色() {
    let up = [0.0, 0.0, 1.0];
    let bare = seen(&pane(None), up, [1.0, 2.0, 40.0], DOWN);
    let through = seen(&pane(Some(glass(0.03))), up, [1.0, 2.0, 40.0], DOWN);
    assert!(through.hit && through.normal == up, "降噪認的是地板");
    assert!((through.depth - 40.0).abs() < 0.01, "{}", through.depth);
    assert!(through.albedo[0] < bare.albedo[0] * 0.8, "紅色被藍玻璃吃掉一些");
    assert!(through.albedo[2] > through.albedo[0]);
}

#[test]
fn 磨砂玻璃自己就是要降噪的表面() {
    let s = seen(&pane(Some(glass(0.65))), [0.0, 0.0, 1.0], [1.0, 2.0, 40.0], DOWN);
    assert_eq!(s.gloss, FROST);
    assert!((s.depth - 26.0).abs() < 1e-6, "{}", s.depth);
}

/// 玻璃的影子透光帶色，不透明的影子全黑。
#[test]
fn 玻璃的影子會透光() {
    // 斜著看板子底下的地板，光從正上方來
    let (from, to) = ([40.0, 0.0, 8.0], norm([-1.0, 0.0, -0.2]));
    let direct = |m| seen(&pane(m), [0.0, 0.0, 1.0], from, to).direct;
    let (open, glassy, solid) = (direct(None), direct(Some(glass(0.03))), direct(Some(TriMat::default())));
    assert!(open[2] > glassy[2] && glassy[2] > solid[2] * 1.5, "{open:?} {glassy:?} {solid:?}");
    assert!(glassy[2] > glassy[0] * 1.1, "影子帶藍色：{glassy:?}");
}

#[test]
fn 亮光漆多一層倒影() {
    let coat = TriMat { clearcoat: 1.0, ..Default::default() };
    let to = norm([1.0, 0.0, -0.2]);
    let look = |m| seen(&pane(Some(m)), [0.0, 0.0, 1.0], [-30.0, 0.0, 22.0], to);
    let (plain, coated) = (look(TriMat::default()), look(coat));
    assert_eq!(plain.normal, coated.normal);
    assert!(coated.albedo[0] < plain.albedo[0], "漆面反射掉的光不會進到底色");
    assert!((0..3).any(|k| (coated.direct[k] - plain.direct[k]).abs() > 0.05), "看得到倒影");
}

/// 玻璃放在桌上：底面和桌面一樣高，看到的一定是桌面，不會鑽到桌子底下。
#[test]
fn 玻璃貼著桌面放也看得到桌面() {
    let mut s = pane(None);
    cube(&mut s, [-10.0, -10.0, 0.0], [10.0, 10.0, 30.0], BLUE, glass(0.03));
    let root = build(&s, (0..s.triangles.len()).collect(), 0);
    let light = [0.0, 0.0, 1.0];
    let mut eye = Walker { scene: &s, root: &root, sun: Sun::new(light, 3, 0, 16), rng: Rng::new(7) };
    let first = eye.look([0.3, 0.2, 60.0], DOWN);
    for i in 0..200 {
        let x = f64::from(i) * 0.09 - 9.0;
        let one = eye.look([x, x * 0.7 + 0.1, 60.0], DOWN);
        assert!((one.depth - 60.0).abs() < 0.01 && one.normal == light, "{x}: {}", one.depth);
        assert!((one.albedo[0] - first.albedo[0]).abs() < 1e-6, "每次都染一樣多次");
    }
}

#[test]
fn 一疊玻璃也走得完() {
    let mut s = pane(None);
    for i in 0..12 {
        let z = 5.0 + 3.0 * f64::from(i);
        cube(&mut s, [-20.0, -20.0, z], [20.0, 20.0, z + 1.0], BLUE, glass(0.03));
    }
    let img = render_pathtraced_threads(&s, [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 24, 24, None, 2, 2);
    assert_eq!(img.len(), 24 * 24 * 4);
}

/// 離地越高的東西，影子邊緣越寬；半影是亮暗之間的過渡。
#[test]
fn 影子離得越遠邊緣越柔和() {
    let soft = |gap: f64| {
        let mut s = Scene { triangles: vec![], lines: vec![], render: true };
        cube(&mut s, [-300.0, -300.0, -5.0], [300.0, 300.0, 0.0], WHITE, TriMat::default());
        cube(&mut s, [-100.0, -100.0, gap], [0.0, 100.0, gap + 5.0], WHITE, TriMat::default());
        let root = build(&s, (0..s.triangles.len()).collect(), 0);
        let mut eye = Walker {
            scene: &s,
            root: &root,
            sun: Sun::new([0.0, 0.0, 1.0], 3, 0, 1),
            rng: Rng::new(7),
        };
        // 從側面看板子下緣附近的地板，x 越過 0 就離開影子
        let level: Vec<f64> = (-40..40)
            .map(|x| {
                let to = norm([0.0, 1.0, -0.05]);
                eye.look([f64::from(x) * 0.5, -40.0, 2.0], to).direct[0]
            })
            .collect();
        let (dark, bright) = (level[0], level[79]);
        assert!(bright > dark * 2.0, "{dark} {bright}");
        let part = (bright - dark) * 0.1;
        level.iter().filter(|v| **v > dark + part && **v < bright - part).count()
    };
    let (near, far) = (soft(5.0), soft(200.0));
    assert!(near <= 2 && far >= 15, "靠近 {near} 格、離遠 {far} 格");
}

/// 亮點在反射正對太陽的地方，轉開就沒有；被擋住也沒有。
#[test]
fn 漆面上看得到太陽的亮點() {
    let coat = TriMat { clearcoat: 1.0, ..Default::default() };
    let up = [0.0, 0.0, 1.0];
    let mut floor = Scene { triangles: vec![], lines: vec![], render: true };
    cube(&mut floor, [-50.0, -50.0, -5.0], [50.0, 50.0, 0.0], [20, 20, 20], coat);
    let bright = |light| seen(&floor, norm(light), [0.3, 0.2, 40.0], DOWN).direct[0];
    let (straight, aside) = (bright(up), bright([1.0, 0.0, 1.0]));
    assert!(straight > 3.0 && aside < 1.0, "{straight} {aside}");
}
