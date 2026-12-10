//! 2D 視圖的相機方向：從目標指向相機的單位向量，加上畫面上方向。

pub const VIEW_NAMES: [&str; 7] = ["front", "back", "left", "right", "top", "bottom", "iso"];

const Z: [f64; 3] = [0.0, 0.0, 1.0];

/// 回傳 (從目標指向相機的方向, 畫面上方)；不認得的名稱回 None。
pub fn view(name: &str) -> Option<([f64; 3], [f64; 3])> {
    Some(match name {
        "front" => ([0.0, -1.0, 0.0], Z),
        "back" => ([0.0, 1.0, 0.0], Z),
        "left" => ([-1.0, 0.0, 0.0], Z),
        "right" => ([1.0, 0.0, 0.0], Z),
        "top" => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        "bottom" => ([0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
        "iso" => {
            let dir = normalize([170.0, -230.0, 170.0]);
            (dir, up_for(dir))
        }
        _ => return None,
    })
}

/// 與視線垂直的畫面上方向：視線 f = -dir，右方 r = f × Z，上方 u = r × f。
/// 這個算法對正軸視圖也成立，結果與上表相同。
fn up_for(dir: [f64; 3]) -> [f64; 3] {
    let f = [-dir[0], -dir[1], -dir[2]];
    let r = normalize(cross(f, Z));
    normalize(cross(r, f))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / len, v[1] / len, v[2] / len]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_上方向與視線垂直() {
        let (dir, up) = view("iso").unwrap();
        let dot: f64 = (0..3).map(|i| dir[i] * up[i]).sum();
        assert!(dot.abs() < 1e-9, "上方向應與視線垂直，內積 {dot}");
    }

    #[test]
    fn 不認得的視圖回傳_none() {
        assert!(view("oblique").is_none());
    }
}
