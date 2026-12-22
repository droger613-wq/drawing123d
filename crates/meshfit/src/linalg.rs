//! 線性代數：nalgebra 只在這個檔案使用，對外只露出陣列。
//! 之後若改成手寫解法，呼叫端不用改。

use nalgebra::{DMatrix, Matrix3, Matrix4, Matrix6, SymmetricEigen, Vector3, Vector4};

/// 對稱 3×3 矩陣的特徵值（由小到大）與對應特徵向量（`vectors[i]` 是第 i 個特徵值的向量）。
pub(crate) fn sym_eigen3(m: [[f64; 3]; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    let mat = Matrix3::new(m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2]);
    let eig = SymmetricEigen::new(mat);
    // nalgebra 不保證特徵值順序，這裡自己排
    let mut order = [0usize, 1, 2];
    order.sort_by(|&i, &j| eig.eigenvalues[i].total_cmp(&eig.eigenvalues[j]));
    let values = order.map(|i| eig.eigenvalues[i]);
    let vectors = order.map(|i| [eig.eigenvectors[(0, i)], eig.eigenvectors[(1, i)], eig.eigenvectors[(2, i)]]);
    (values, vectors)
}

/// 對稱 6×6 矩陣：回傳最小與第二小特徵值，及最小特徵值的特徵向量。
/// 第二小特徵值用來判斷圓環／圓錐假設是否退化（P5R-03）。
pub(crate) fn sym_eigen6_min(m: [[f64; 6]; 6]) -> (f64, f64, [f64; 6]) {
    let mat = Matrix6::from_fn(|i, j| m[i][j]);
    let eig = SymmetricEigen::new(mat);
    let mut order = [0usize, 1, 2, 3, 4, 5];
    order.sort_by(|&i, &j| eig.eigenvalues[i].total_cmp(&eig.eigenvalues[j]));
    let (i0, i1) = (order[0], order[1]);
    let v = std::array::from_fn(|r| eig.eigenvectors[(r, i0)]);
    (eig.eigenvalues[i0], eig.eigenvalues[i1], v)
}

/// 解 3×3 線性方程組。接近奇異（|det| < 1e-12 × 尺度³）回傳 `None`。
pub(crate) fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let m = Matrix3::new(a[0][0], a[0][1], a[0][2], a[1][0], a[1][1], a[1][2], a[2][0], a[2][1], a[2][2]);
    // 尺度取係數的最大絕對值，讓判斷不受單位影響
    let scale = a.iter().flatten().fold(0.0_f64, |s, v| s.max(v.abs()));
    if scale == 0.0 || !scale.is_finite() {
        return None;
    }
    if m.determinant().abs() < 1e-12 * scale.powi(3) {
        return None;
    }
    let x = m.try_inverse()? * Vector3::new(b[0], b[1], b[2]);
    Some([x[0], x[1], x[2]])
}

/// 解 4×4 線性方程組（球的 Kåsa 擬合用）。接近奇異（|det| < 1e-12 × 尺度⁴）回傳 `None`。
pub(crate) fn solve4(a: [[f64; 4]; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let m = Matrix4::from_fn(|i, j| a[i][j]);
    let scale = a.iter().flatten().fold(0.0_f64, |s, v| s.max(v.abs()));
    if scale == 0.0 || !scale.is_finite() {
        return None;
    }
    if m.determinant().abs() < 1e-12 * scale.powi(4) {
        return None;
    }
    let x = m.try_inverse()? * Vector4::new(b[0], b[1], b[2], b[3]);
    Some([x[0], x[1], x[2], x[3]])
}

/// 解 n×n 對稱正定方程組（右邊兩欄，x 與 y 一起解）。`a` 逐列排列；不是正定回傳 `None`。
pub(crate) fn solve_spd(n: usize, a: &[f64], b: &[[f64; 2]]) -> Option<Vec<[f64; 2]>> {
    let rhs = DMatrix::from_fn(n, 2, |i, j| b[i][j]);
    let x = DMatrix::from_row_slice(n, n, a).cholesky()?.solve(&rhs);
    x.iter().all(|v| v.is_finite()).then(|| (0..n).map(|i| [x[(i, 0)], x[(i, 1)]]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solve4_diagonal() {
        let a = [[2.0, 0.0, 0.0, 0.0], [0.0, 3.0, 0.0, 0.0], [0.0, 0.0, 4.0, 0.0], [0.0, 0.0, 0.0, 5.0]];
        let x = solve4(a, [2.0, 6.0, 12.0, 25.0]).expect("非奇異");
        for (got, want) in x.iter().zip([1.0, 2.0, 3.0, 5.0]) {
            assert!((got - want).abs() < 1e-12, "{x:?}");
        }
    }

    #[test]
    fn sym_eigen3_sorts_diagonal() {
        let (values, vectors) = sym_eigen3([[3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 2.0]]);
        for (got, want) in values.iter().zip([1.0, 2.0, 3.0]) {
            assert!((got - want).abs() < 1e-12, "{values:?}");
        }
        // 最小特徵值 1 對應 y 軸
        assert!(vectors[0][1].abs() > 1.0 - 1e-12);
    }

    #[test]
    fn sym_eigen6_min_returns_two_smallest() {
        let mut m = [[0.0; 6]; 6];
        for (i, v) in [5.0, 1.0, 4.0, 2.0, 3.0, 6.0].iter().enumerate() {
            m[i][i] = *v;
        }
        let (min, second, vec) = sym_eigen6_min(m);
        assert!((min - 1.0).abs() < 1e-12 && (second - 2.0).abs() < 1e-12);
        assert!(vec[1].abs() > 1.0 - 1e-12);
    }

    #[test]
    fn solve3_known_solution() {
        let a = [[2.0, 1.0, 0.0], [0.0, 3.0, 1.0], [1.0, 0.0, 4.0]];
        let x = solve3(a, [4.0, 9.0, 13.0]).expect("非奇異");
        for (got, want) in x.iter().zip([1.0, 2.0, 3.0]) {
            assert!((got - want).abs() < 1e-12, "{x:?}");
        }
    }

    #[test]
    fn solve3_rejects_singular() {
        let a = [[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 1.0]];
        assert!(solve3(a, [1.0, 1.0, 1.0]).is_none());
        assert!(solve3([[0.0; 3]; 3], [1.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn solve_spd_known_solution_and_rejects_indefinite() {
        let x = solve_spd(2, &[4.0, 1.0, 1.0, 3.0], &[[6.0, 1.0], [7.0, 3.0]]).expect("正定");
        for (got, want) in x.iter().flatten().zip([1.0, 0.0, 2.0, 1.0]) {
            assert!((got - want).abs() < 1e-12, "{x:?}");
        }
        assert!(solve_spd(2, &[1.0, 2.0, 2.0, 1.0], &[[1.0, 0.0], [0.0, 1.0]]).is_none());
    }
}
