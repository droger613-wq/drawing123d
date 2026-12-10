//! 把 PN 三角形的 Bézier 面片縫成 OCCT 實體（P5R-10）。

use cadrum::d123::Shape;
use meshfit::PnPatch;

/// 縫合公差＝模型外框對角線 × 這個值。
///
/// 實驗（`sew_tol_experiment`）中 1e-6、1e-4、1e-3 都成功且結果相同，因為相鄰 PN 面片的
/// 共用邊本來就在數值誤差內重合；取最小值，避免把很近但不該相連的邊併在一起。
pub(crate) const SEW_TOL_RATIO: f64 = 1e-6;

/// 把 `cadrum` 回傳的 `bezier:*` 代碼轉成使用者看得懂的訊息。
fn message(code: &str) -> String {
    let text = match code {
        "bezier:bad_input" => "平滑曲面的資料不正確",
        "bezier:sew" => "平滑曲面無法縫合成單一外殼",
        "bezier:open" => "平滑曲面縫合後仍有開口",
        "bezier:invalid" => "平滑曲面建出的實體不合法",
        other => return format!("建立平滑實體失敗：{other}"),
    };
    format!("建立平滑實體失敗：{text}")
}

fn flatten(patches: &[PnPatch]) -> Vec<f64> {
    patches.iter().flat_map(|p| p.poles.iter()).flat_map(|row| row.iter()).flat_map(|q| q.iter().copied()).collect()
}

pub(crate) fn bezier_solid(patches: &[PnPatch], sew_tol: f64) -> Result<Shape, String> {
    Shape::bezier_solid(&flatten(patches), sew_tol).map(|(s, _)| s).map_err(|e| message(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::OcctManifoldKernel;
    use geom::stl::{mesh_volume, parse_stl_any, weld_mesh};
    use geom::Geom;
    use kernel_api::GeometryKernel;
    use std::time::Instant;

    /// 一組實驗輸入：面片、參考體積、外框對角線。
    struct Case {
        name: &'static str,
        patches: Vec<PnPatch>,
        volume: f64,
        diagonal: f64,
    }

    fn unit(a: [f64; 3]) -> [f64; 3] {
        let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    }

    /// 20 面體細分一次（80 面）投影到球面，法線取徑向。
    fn icosphere_80() -> Case {
        let r = 10.0;
        let g = (1.0 + 5f64.sqrt()) / 2.0;
        let mut v: Vec<[f64; 3]> = [
            [-1.0, g, 0.0], [1.0, g, 0.0], [-1.0, -g, 0.0], [1.0, -g, 0.0],
            [0.0, -1.0, g], [0.0, 1.0, g], [0.0, -1.0, -g], [0.0, 1.0, -g],
            [g, 0.0, -1.0], [g, 0.0, 1.0], [-g, 0.0, -1.0], [-g, 0.0, 1.0],
        ]
        .into_iter()
        .map(unit)
        .collect();
        let faces: [[u32; 3]; 20] = [
            [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
            [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
            [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
            [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
        ];
        let mut mid = std::collections::HashMap::new();
        let mut indices = Vec::new();
        for [a, b, c] in faces {
            let mut half = |i: u32, j: u32| {
                *mid.entry((i.min(j), i.max(j))).or_insert_with(|| {
                    let (p, q) = (v[i as usize], v[j as usize]);
                    v.push(unit([p[0] + q[0], p[1] + q[1], p[2] + q[2]]));
                    v.len() as u32 - 1
                })
            };
            let (ab, bc, ca) = (half(a, b), half(b, c), half(c, a));
            indices.extend_from_slice(&[a, ab, ca, b, bc, ab, c, ca, bc, ab, bc, ca]);
        }
        let normals: Vec<f64> = v.iter().flatten().copied().collect();
        let positions: Vec<f64> = normals.iter().map(|x| x * r).collect();
        Case {
            name: "icosphere_80",
            patches: meshfit::pn_patches(&positions, &normals, &indices),
            volume: 4.0 / 3.0 * std::f64::consts::PI * r * r * r,
            diagonal: 2.0 * r * 3f64.sqrt(),
        }
    }

    /// 有機樣本減到 2000 面再做 PN。
    fn blob_2000() -> Case {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mesh-samples/organic_blob.stl");
        let bytes = std::fs::read(path).expect("讀不到 organic_blob.stl");
        let mesh = weld_mesh(&parse_stl_any(&bytes).expect("STL 解析失敗"), 1e-4);
        let d = meshfit::decimate(&mesh.positions, &mesh.indices, 2000);
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in d.positions.chunks_exact(3) {
            for c in 0..3 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
        Case {
            name: "blob_2000",
            patches: meshfit::pn_patches(&d.positions, &d.normals, &d.indices),
            volume: mesh_volume(&mesh.positions, &mesh.indices),
            diagonal: (0..3).map(|c| (hi[c] - lo[c]).powi(2)).sum::<f64>().sqrt(),
        }
    }

    /// 建實體、寫 STEP、讀回網格，印出一列結果。回傳是否全部合格與總秒數。
    fn run_case(case: &Case, ratio: f64) -> (bool, f64) {
        let t0 = Instant::now();
        let built = Shape::bezier_solid(&flatten(&case.patches), case.diagonal * ratio);
        let build_sec = t0.elapsed().as_secs_f64();
        let (shape, faces) = match built {
            Ok(ok) => ok,
            Err(e) => {
                println!("{} ratio={ratio:e}：建立失敗 {e}（{build_sec:.2} s）", case.name);
                return (false, build_sec);
            }
        };
        let volume = shape.volume().expect("算體積失敗");
        let error = (volume - case.volume).abs() / case.volume * 100.0;
        let t1 = Instant::now();
        let step = String::from_utf8(shape.write_step().expect("寫 STEP 失敗")).expect("STEP 不是文字");
        let write_sec = t1.elapsed().as_secs_f64();
        let size = step.len();
        let geom = Geom::Imported {
            format: "step".into(),
            data: step,
            hash: format!("{}-{ratio:e}", case.name),
            name: None,
            part: None,
        };
        let t2 = Instant::now();
        let out = match OcctManifoldKernel::new().mesh(&geom) {
            Ok(out) => out,
            Err(e) => {
                println!("{} ratio={ratio:e}：讀回失敗 {e}", case.name);
                return (false, t0.elapsed().as_secs_f64());
            }
        };
        let read_sec = t2.elapsed().as_secs_f64();
        let total = t0.elapsed().as_secs_f64();
        println!(
            "{} ratio={ratio:e}：面 {faces}、體積 {volume:.2}（參考 {:.2}，差 {error:.3}%）、建立 {build_sec:.2} s、寫 STEP {write_sec:.2} s（{} KB）、讀回 {read_sec:.2} s、總 {total:.2} s、solids {}、bad_faces {}",
            case.name,
            case.volume,
            size / 1024,
            out.solids,
            out.bad_faces
        );
        (out.solids == 1 && out.bad_faces == 0, total)
    }

    #[test]
    fn bad_input_is_rejected() {
        let e = bezier_solid(&[], 1e-6).err().expect("空輸入應該失敗");
        assert_eq!(e, "建立平滑實體失敗：平滑曲面的資料不正確");
    }

    #[test]
    fn icosphere_80_is_solid() {
        let case = icosphere_80();
        assert_eq!(case.patches.len(), 80);
        let (ok, _) = run_case(&case, SEW_TOL_RATIO);
        assert!(ok, "icosphere_80 沒有成為合格實體");
    }

    #[test]
    #[ignore = "P5R-10 實驗，耗時"]
    fn sew_tol_experiment() {
        let cases = [icosphere_80(), blob_2000()];
        for ratio in [1e-6, 1e-4, 1e-3] {
            for case in &cases {
                let (ok, total) = run_case(case, ratio);
                println!("  → {} ratio={ratio:e} 合格={ok} 總秒數={total:.2}", case.name);
            }
        }
    }
}
