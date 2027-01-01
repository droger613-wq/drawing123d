use super::*;
use crate::glb::{GlbItem, write_glb};
use crate::viewer_html::{ViewerLang, ViewerStyle, viewer_html_scenes};

/// 一片很多三角形的板子，`lift` 是高度。
fn plate(lift: f32) -> Vec<f32> {
    (0..200).flat_map(|i| [i as f32, 0.0, lift, i as f32 + 1.0, 0.0, lift, i as f32, 9.0, lift]).collect()
}

fn glb(list: &[&[f32]]) -> Vec<u8> {
    let items: Vec<GlbItem<'_>> = list
        .iter()
        .map(|tris| GlbItem { parts: Vec::new(), tris, name: "p", color: "#808080", mat: None, custom: None, double_sided: false, uv: None, textures: &[] })
        .collect();
    write_glb(&items).unwrap()
}

#[test]
fn scenes_share_the_same_model_once_and_join_back() {
    let (a, b) = (plate(1.0), plate(2.0));
    let glbs = [glb(&[&a, &b]), glb(&[&a]), glb(&[&a, &b])];
    let (pieces, lists) = share(glbs.iter().map(Vec::as_slice));
    for (glb, list) in glbs.iter().zip(&lists) {
        let joined: Vec<u8> = list.iter().flat_map(|i| pieces[*i]).copied().collect();
        assert_eq!(&joined, glb);
    }
    assert_eq!(lists[0], lists[2]);
    let total: usize = pieces.iter().map(|p| p.len()).sum();
    assert!(total < glbs[0].len() + 2048, "{total} / {}", glbs[0].len());
    // 看不懂的內容照樣整份帶著
    assert_eq!(share([&b"glTF"[..]].into_iter()).1, [[0]]);
}

#[test]
fn a_page_with_several_scenes_starts_at_the_opening_one() {
    let model = glb(&[&plate(1.0)]);
    let physics = json!({ "version": 1, "physics": {} });
    let entry = [json!({ "id": "en", "at": [1.0, 2.0, 3.0], "turn": 90.0, "node": 0 })];
    let scene = |id, name, interact, entries| ViewerScene { id, name, glb: &model, clips: &[], interact, camera: None, entries, acts: None };
    let scenes = [scene("main", "村莊", None, &[][..]), scene("s2", "</script>", Some(&physics), &entry[..])];
    let html = viewer_html_scenes("遊戲", ViewerLang::ZhTw, ViewerStyle::Render, &scenes, 1, Some(&json!({ "steps": [{ "text": "</script>" }] })));
    assert!(html.contains("\"guide\":{\"steps\""));
    assert!(html.contains("\"start\":1") && html.contains("\"name\":\"村莊\""));
    assert!(html.contains("id=\"d123-parts\"") && !html.contains("id=\"d123-glb\""));
    // 有一個場景用到物理就放引擎
    assert!(html.contains("id=\"d123-physics\""));
    assert_eq!(html.matches("</script>").count(), 5);
}
