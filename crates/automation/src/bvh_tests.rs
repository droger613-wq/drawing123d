use super::*;
use crate::pathtrace::{Rng, norm};
use crate::raster::TriMat;

/// 大小差很多、有疊在一起也有剛好重合的三角形。
fn mess(n: usize) -> Scene {
    let mut rng = Rng::new(99);
    let mut triangles = Vec::new();
    for i in 0..n {
        let size = if i % 40 == 0 { 60.0 } else { 3.0 };
        let mid: P3 = std::array::from_fn(|_| rng.next() * 100.0);
        let v = std::array::from_fn(|_| std::array::from_fn(|k| mid[k] + (rng.next() - 0.5) * size));
        let mat = TriMat { opacity: if i % 7 == 0 { 0.3 } else { 1.0 }, ..Default::default() };
        triangles.push((v, [200; 3], mat));
        if i % 50 == 0 {
            triangles.push((v, [90; 3], mat));
        }
    }
    // 貼齊座標軸的地板：盒子沒有厚度
    let floor = |a: P3, b: P3, c: P3| ([a, b, c], [120; 3], TriMat::default());
    triangles.push(floor([0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 100.0, 0.0]));
    triangles.push(floor([0.0, 0.0, 0.0], [100.0, 100.0, 0.0], [0.0, 100.0, 0.0]));
    Scene { triangles, lines: vec![], render: true }
}

fn rays(n: usize) -> Vec<(P3, P3)> {
    let mut rng = Rng::new(5);
    (0..n)
        .map(|i| {
            let o = std::array::from_fn(|_| rng.next() * 140.0 - 20.0);
            let d = std::array::from_fn(|_| rng.next() - 0.5);
            // 有些射線剛好和座標軸平行
            (o, if i % 9 == 0 { [0.0, 0.0, -1.0] } else { norm(d) })
        })
        .collect()
}

/// 不用樹，每個三角形都檢查。
fn slow(scene: &Scene, o: P3, d: P3, skip: Option<usize>) -> Option<(f64, usize)> {
    let ray = Ray::new(o, d);
    let mut best = (f64::INFINITY, 0.0, usize::MAX);
    for (i, (v, _, mat)) in scene.triangles.iter().enumerate().filter(|(i, _)| skip != Some(*i)) {
        let t = Tri { corner: v[0], e1: sub(v[1], v[0]), e2: sub(v[2], v[0]), glass: mat.is_glass(), id: 0 };
        if let Some(far) = ray.hit(&t) {
            let order = if t.glass { far } else { far + GLASS_FIRST };
            if order < best.0 {
                best = (order, far, i);
            }
        }
    }
    (best.2 != usize::MAX).then_some((best.1, best.2))
}

#[test]
fn 和一個一個檢查找到的完全一樣() {
    let scene = mess(1500);
    let tree = Bvh::new(&scene);
    let mut found = 0;
    for (o, d) in rays(1500) {
        let want = slow(&scene, o, d, None);
        assert_eq!(tree.nearest(o, d, None), want, "{o:?} {d:?}");
        if let Some((_, i)) = want {
            found += 1;
            assert_eq!(tree.nearest(o, d, Some(i)), slow(&scene, o, d, Some(i)));
        }
    }
    assert!(found > 500, "{found}");
}

#[test]
fn 沿路每一面剛好走過一次而且可以中途停() {
    let scene = mess(600);
    let tree = Bvh::new(&scene);
    for (o, d) in rays(300) {
        let ray = Ray::new(o, d);
        let want: Vec<usize> = (0..scene.triangles.len())
            .filter(|i| {
                let v = &scene.triangles[*i].0;
                let t = Tri { corner: v[0], e1: sub(v[1], v[0]), e2: sub(v[2], v[0]), glass: false, id: 0 };
                ray.hit(&t).is_some()
            })
            .collect();
        let mut got = Vec::new();
        tree.through(o, d, |i| {
            got.push(i);
            true
        });
        got.sort_unstable();
        assert_eq!(got, want);
        let mut count = 0;
        tree.through(o, d, |_| {
            count += 1;
            false
        });
        assert_eq!(count, want.len().min(1));
    }
}

/// 每個三角形只在一個葉節點，樹不會太深；全部疊在同一點也一樣。
#[test]
fn 樹不會太深也不會漏掉三角形() {
    let same = |n: usize| Scene {
        triangles: vec![([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], [1; 3], TriMat::default()); n],
        lines: vec![],
        render: true,
    };
    // 一個比一個大一倍：每次只切得掉一小塊，最容易長得很深
    let mut spread = same(0);
    for i in 0..900 {
        let x = 1.02_f64.powi(i);
        spread.triangles.push(([[x, 0.0, 0.0], [x, 1.0, 0.0], [x * 1.01, 0.0, 1.0]], [1; 3], TriMat::default()));
    }
    for scene in [mess(3000), same(1000), same(1), spread] {
        let tree = Bvh::new(&scene);
        let mut ids: Vec<usize> = tree.order().collect();
        ids.sort_unstable();
        assert!(ids.into_iter().eq(0..scene.triangles.len()));
        let mut todo = vec![(0u32, 1usize)];
        while let Some((at, depth)) = todo.pop() {
            let n = tree.nodes[at as usize];
            assert!(depth < STACK, "{depth}");
            if n.count == 0 {
                todo.extend([(at + 1, depth + 1), (n.a, depth + 1)]);
            } else {
                assert!(n.count as usize <= LEAF);
            }
        }
    }
    assert!(Bvh::new(&same(0)).nearest([0.0; 3], [0.0, 0.0, 1.0], None).is_none());
}

/// 比對半切少檢查很多：大小混雜的場景裡，一條射線平均碰到的三角形。
#[test]
fn 平均每條射線檢查的三角形很少() {
    let scene = mess(4000);
    let tree = Bvh::new(&scene);
    let (mut tests, rays) = (0, rays(1000));
    for (o, d) in &rays {
        let mut far = f64::INFINITY;
        let ray = Ray::new(*o, *d);
        tree.walk(&ray, |tris| {
            tests += tris.len();
            tris.iter().filter_map(|t| ray.hit(t)).for_each(|t| far = far.min(t));
            far
        });
    }
    let each = tests as f64 / rays.len() as f64;
    println!("[bvh] {} 個三角形，每條射線平均檢查 {each:.1} 個", scene.triangles.len());
    assert!(each < 60.0, "{each}");
}
