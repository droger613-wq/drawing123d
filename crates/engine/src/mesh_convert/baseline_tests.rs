//! P5R-00 PCL 版基準表：在 PCL 還在時記下 30 個樣本、模式 1～3 的轉換結果，
//! 供 P5R-05 換成純 Rust 後逐列比對有沒有退化。
//!
//! 基準檔由 `sample_table`（ignore）產生：`docs/p5r-baseline.tsv`。

use super::*;
use geom::stl::{parse_stl_any, weld_mesh};
use geom::{encode_mesh_b64, Geom};
use std::path::PathBuf;
use std::time::Instant;

const HEADER: &str = "name\tmode\ttris\tfaces\tsolids\tplanes\tcylinders\tcurved\trecognized\tvolerr\tms";

/// 基準表的一列。失敗的列 `err` 為真，其餘欄位都是 `None`（對應檔案裡的 `-`）。
#[allow(dead_code)] // P5R-05 比對時才會讀取全部欄位
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub name: String,
    pub mode: u32,
    pub err: bool,
    pub tris: Option<usize>,
    pub faces: Option<u32>,
    pub solids: Option<u32>,
    pub planes: Option<u32>,
    pub cylinders: Option<u32>,
    pub curved: Option<u32>,
    pub recognized: Option<String>,
    pub volerr: Option<f64>,
    pub ms: Option<f64>,
}

/// 解析 `sample_table` 輸出的文字：略過表頭與不是 11 欄的行。
pub(super) fn read_table(text: &str) -> Vec<Row> {
    fn opt<T: std::str::FromStr>(s: &str) -> Option<T> {
        if s == "-" {
            None
        } else {
            s.parse().ok()
        }
    }
    text.lines()
        .filter(|line| !line.starts_with("name\t"))
        .filter_map(|line| {
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() != 11 {
                return None;
            }
            Some(Row {
                name: c[0].to_owned(),
                mode: c[1].parse().ok()?,
                err: c[3] == "ERR",
                tris: opt(c[2]),
                faces: opt(c[3]),
                solids: opt(c[4]),
                planes: opt(c[5]),
                cylinders: opt(c[6]),
                curved: opt(c[7]),
                recognized: if c[8] == "-" { None } else { Some(c[8].to_owned()) },
                volerr: opt(c[9]),
                ms: opt(c[10]),
            })
        })
        .collect()
}

fn format_row(name: &str, mode: u32, tris: usize, res: Result<Converted, String>, ms: f64) -> String {
    match res {
        Ok(c) => {
            let recognized = c.recognized.map_or_else(|| "-".to_owned(), |r| format!("{:?}", r.kind));
            format!(
                "{name}\t{mode}\t{tris}\t{}\t{}\t{}\t{}\t{}\t{recognized}\t{:.4}\t{ms:.1}",
                c.faces,
                c.solids,
                c.planes,
                c.cylinders,
                c.curved,
                c.volume_error(),
            )
        }
        Err(_) => format!("{name}\t{mode}\t-\tERR\t-\t-\t-\t-\t-\t-\t-"),
    }
}

fn sample_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mesh-samples"))
}

fn stl_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(sample_dir())
        .expect("找不到 tests/fixtures/mesh-samples")
        .map(|e| e.expect("讀取目錄項目失敗").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("stl")))
        .collect();
    files.sort();
    files
}

#[test]
#[ignore]
fn sample_table() {
    println!("{HEADER}");
    let mut k = OcctManifoldKernel::new();
    for path in stl_files() {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let tris = parse_stl_any(&bytes).unwrap_or_else(|e| panic!("{file}：{e}"));
        let welded = weld_mesh(&tris, 1e-4);
        let data = encode_mesh_b64(&welded);
        let source = Geom::Mesh { hash: hash_text(&data), data, name: Some(file), uv: None };
        let tri_count = welded.indices.len() / 3;
        for mode in 1..=3 {
            let t0 = Instant::now();
            let res = convert_mesh(&mut k, &source, mode);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!("{}", format_row(&stem, mode, tri_count, res, ms));
        }
    }
}

/// 逐列判定（`docs/p5r-plan.md` §5.5）：`Ok(true)` 變好、`Ok(false)` 相同、`Err` 退化（附原因）。
/// 基準是失敗的列：新結果成功就是變好，失敗算相同。
fn verdict(old: &Row, new: &Result<Converted, String>, ms: f64) -> Result<bool, String> {
    if old.err {
        return Ok(new.is_ok());
    }
    let c = match new {
        Ok(c) => c,
        Err(e) => return Err(format!("新轉換失敗：{e}")),
    };
    let (old_faces, old_solids) = (old.faces.unwrap_or(0), old.solids.unwrap_or(0));
    let old_surfaces = old.cylinders.unwrap_or(0) + old.curved.unwrap_or(0);
    let new_surfaces = c.cylinders + c.curved;
    let old_volerr = old.volerr.unwrap_or(0.0);
    let old_ms = old.ms.unwrap_or(0.0);
    if c.solids != old_solids {
        return Err(format!("實體數 {old_solids}→{}", c.solids));
    }
    if c.faces > old_faces {
        return Err(format!("面數增加 {old_faces}→{}", c.faces));
    }
    if new_surfaces < old_surfaces {
        return Err(format!("圓柱加曲面減少 {old_surfaces}→{new_surfaces}"));
    }
    if c.volume_error() > old_volerr + 0.001 {
        return Err(format!("體積誤差 {old_volerr:.4}→{:.4}", c.volume_error()));
    }
    if ms > old_ms * 2.0 + 200.0 {
        return Err(format!("耗時 {old_ms:.1}→{ms:.1} ms"));
    }
    Ok(c.faces < old_faces || new_surfaces > old_surfaces || c.volume_error() < old_volerr)
}

/// 已接受的退化列（格式與 `regressions` 相同的前綴）。
/// `sphere_on_cylinder_r20` 模式 2：P5R-05 時體積誤差 0.0000→0.0010，超過基準＋0.001，使用者接受。
const ACCEPTED_REGRESSIONS: &[&str] = &["sphere_on_cylinder_r20 模式2："];

/// 用 P5R-00 的基準表重跑 30 個樣本 × 模式 1～3，逐列比對，印出 Markdown 表。
#[test]
#[ignore]
fn compare_with_baseline() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/p5r-baseline.tsv"))
        .expect("讀不到 docs/p5r-baseline.tsv");
    let base = read_table(&text);
    let mut k = OcctManifoldKernel::new();
    println!("| 樣本 | 模式 | 面數 舊→新 | 圓柱+曲面 舊→新 | 體積誤差 舊→新 | 毫秒 舊→新 | 判定 |");
    println!("|---|---|---|---|---|---|---|");
    let (mut same, mut better, mut regressions) = (0, 0, Vec::new());
    let mut no_baseline = 0;
    for path in stl_files() {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let tris = parse_stl_any(&bytes).unwrap_or_else(|e| panic!("{file}：{e}"));
        let welded = weld_mesh(&tris, 1e-4);
        let data = encode_mesh_b64(&welded);
        let source = Geom::Mesh { hash: hash_text(&data), data, name: Some(file), uv: None };
        for mode in 1..=3 {
            // P5R-07 之後的新樣本沒有 PCL 時代的基準列：不判定，但要列出來，免得被漏掉
            let Some(old) = base.iter().find(|r| r.name == stem && r.mode == mode) else {
                println!("| {stem} | {mode} | - | - | - | - | 無基準列（不判定） |");
                no_baseline += 1;
                continue;
            };
            let t0 = Instant::now();
            let res = convert_mesh(&mut k, &source, mode);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let opt = |v: Option<u32>| v.map_or("-".to_owned(), |x| x.to_string());
            let old_volerr = old.volerr.map_or("-".to_owned(), |v| format!("{v:.4}"));
            let old_ms = old.ms.map_or("-".to_owned(), |v| format!("{v:.1}"));
            let old_surfaces = old.cylinders.zip(old.curved).map(|(a, b)| (a + b).to_string()).unwrap_or("-".into());
            let (faces_s, surf_s, vol_s, ms_s) = match &res {
                Ok(c) => (
                    format!("{}→{}", opt(old.faces), c.faces),
                    format!("{old_surfaces}→{}", c.cylinders + c.curved),
                    format!("{old_volerr}→{:.4}", c.volume_error()),
                    format!("{old_ms}→{ms:.1}"),
                ),
                Err(_) => (format!("{}→ERR", opt(old.faces)), format!("{old_surfaces}→ERR"), format!("{old_volerr}→ERR"), format!("{old_ms}→ERR")),
            };
            let label = match verdict(old, &res, ms) {
                Ok(true) => {
                    better += 1;
                    "變好".to_owned()
                }
                Ok(false) => {
                    same += 1;
                    "相同".to_owned()
                }
                Err(why) => {
                    regressions.push(format!("{stem} 模式{mode}：{why}"));
                    format!("退化：{why}")
                }
            };
            println!("| {stem} | {mode} | {faces_s} | {surf_s} | {vol_s} | {ms_s} | {label} |");
        }
    }
    println!("\n合計 {} 列：相同 {same}、變好 {better}、退化 {}、無基準不判定 {no_baseline}", same + better + regressions.len(), regressions.len());
    // 已由使用者接受的退化（P5R-05 起）；其他退化仍然讓測試失敗
    let unexpected: Vec<&String> = regressions.iter().filter(|r| !ACCEPTED_REGRESSIONS.iter().any(|a| r.starts_with(a))).collect();
    let accepted = regressions.len() - unexpected.len();
    println!("已接受的退化 {accepted} 列，未預期的退化 {} 列", unexpected.len());
    assert!(unexpected.is_empty(), "未預期的退化樣本：\n{}", unexpected.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
}

#[test]
fn read_table_parses_rows_and_errors() {
    let text = "name\tmode\ttris\tfaces\tsolids\tplanes\tcylinders\tcurved\trecognized\tvolerr\tms\n\
cylinder_r20_h40\t2\t1200\t3\t1\t1\t1\t0\tCylinder\t0.0012\t35.5\n\
open_box\t3\t-\tERR\t-\t-\t-\t-\t-\t-\t-";
    let rows = read_table(text);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "cylinder_r20_h40");
    assert_eq!((rows[0].mode, rows[0].faces, rows[0].cylinders), (2, Some(3), Some(1)));
    assert_eq!(rows[0].recognized.as_deref(), Some("Cylinder"));
    assert_eq!(rows[0].volerr, Some(0.0012));
    assert!(!rows[0].err);
    assert!(rows[1].err);
    assert_eq!((rows[1].mode, rows[1].faces, rows[1].tris), (3, None, None));
    assert_eq!(rows[1].recognized, None);
}
