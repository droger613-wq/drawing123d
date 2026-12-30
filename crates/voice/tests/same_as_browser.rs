//! 解壓縮和匯出的 HTML 一致；`tools/glb-viewer/test/voice.mjs` 讀同一份結果。

fn numbers(key: &str) -> Vec<f32> {
    let json = include_str!("expected.json");
    let from = json.find(key).unwrap() + key.len() + 3;
    let list = &json[from..from + json[from..].find(']').unwrap()];
    list.split(',').map(|v| v.parse().unwrap()).collect()
}

#[test]
fn unpacking_matches() {
    let packed: Vec<u8> = numbers("packed").iter().map(|v| *v as u8).collect();
    let wave: Vec<f32> = voice::unpack(&packed).iter().map(|v| v * 32768.0).collect();
    assert_eq!(wave, numbers("wave"));
}
