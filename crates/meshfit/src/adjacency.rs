//! 三角形的邊鄰接關係，分區時用來沿曲面往外長。

use std::collections::HashMap;

/// 每個三角形三條邊對面的鄰居三角形編號；沒有鄰居，或邊被超過兩個面共用（非流形）時為 -1。
/// 第 k 條邊是頂點 `k` 到 `(k+1)%3` 的邊。非流形邊不給鄰居，避免分區沿著它亂跳。
pub(crate) fn tri_neighbors(indices: &[u32]) -> Vec<[i32; 3]> {
    let mut out = vec![[-1i32; 3]; indices.len() / 3];
    let mut edges: HashMap<(u32, u32), Vec<(usize, usize)>> = HashMap::new();
    for (t, tri) in indices.chunks_exact(3).enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push((t, k));
        }
    }
    for uses in edges.values() {
        if let &[(t0, k0), (t1, k1)] = uses.as_slice() {
            out[t0][k0] = t1 as i32;
            out[t1][k1] = t0 as i32;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quad_has_one_shared_edge() {
        // 兩個三角形共用對角線 0–2
        let n = tri_neighbors(&[0, 1, 2, 0, 2, 3]);
        assert_eq!(n[0], [-1, -1, 1]);
        assert_eq!(n[1], [0, -1, -1]);
    }

    #[test]
    fn non_manifold_edge_has_no_neighbor() {
        // 三個三角形共用邊 0–1，這條邊不給鄰居
        let n = tri_neighbors(&[0, 1, 2, 0, 1, 3, 0, 1, 4]);
        assert!(n.iter().all(|t| t.iter().all(|&g| g == -1)), "{n:?}");
    }
}
