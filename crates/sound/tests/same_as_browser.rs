//! 和 `tools/glb-viewer/test/sound.mjs` 讀同一份結果，確認匯出的 HTML 聽起來相同。

use serde_json::Value;

#[test]
fn every_sound_matches_the_browser() {
    let want: Value = serde_json::from_str(include_str!("expected.json")).unwrap();
    let want = want.as_object().unwrap();
    assert_eq!(want.len(), 11);
    for (name, w) in want {
        let got = sound::render(name).unwrap();
        assert_eq!(got.len() as u64, w["size"].as_u64().unwrap(), "{name}");
        for p in w["points"].as_array().unwrap() {
            let (i, v) = (p[0].as_u64().unwrap() as usize, p[1].as_f64().unwrap());
            assert!((f64::from(got[i]) - v).abs() < 1e-4, "{name} 第 {i} 點：{} 應為 {v}", got[i]);
        }
        assert!(got.iter().any(|v| v.abs() > 0.1), "{name} 聽得到");
    }
    assert!(sound::render("nothing").is_none());
}
