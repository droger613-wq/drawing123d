//! T1.0：主程式操作流程的回歸測試（F2）。
//!
//! 目的：T1.4 之後會大量改成多語系文字；這組測試在 zh-TW 預設下的斷言文字與現在相同，
//! 因此同時是「遷移沒有改壞功能、字串沒有掉」的守門員。
//! 限制：不經過 3D 視口（沒有 wgpu 回呼），點擊拾取、拖移、Gizmo 仍靠實機。

use super::*;
use drawing123d_engine::direct::OcctManifoldKernel;
use kernel_api::GeometryKernel;
use egui_kittest::{Harness, kittest::Queryable};
use geom::{PrimKind, Transform};

/// 在目前文件放一個預設方塊，回傳它的物件 id（放置後會自動選取）。
fn add_box(app: &mut App) -> String {
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    app.selection().first().cloned().expect("放置後應自動選取新物件")
}

fn object_count(app: &App) -> usize {
    app.doc().flatten(true).len()
}

/// 暫存資料夾：每個測試用自己的名稱，避免互相干擾；測試結束時刪除。
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("d123-flow-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建立暫存資料夾");
        Self(dir)
    }
    fn path(&self, file: &str) -> std::path::PathBuf {
        self.0.join(file)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ① 新文件：空、狀態列顯示就緒
#[test]
fn flow_01_new_document_is_empty_and_ready() {
    let app = App::new();
    assert_eq!(object_count(&app), 0);
    assert!(app.status().contains("就緒"), "狀態列應顯示「就緒」，實際為：{}", app.status());
    assert!(!app.status_is_err());
}

// ② 放方塊 → 復原 → 重做
#[test]
fn flow_02_add_undo_redo_box() {
    let mut app = App::new();
    add_box(&mut app);
    assert_eq!(object_count(&app), 1);
    app.exec(Command::Undo);
    assert_eq!(object_count(&app), 0);
    app.exec(Command::Redo);
    assert_eq!(object_count(&app), 1);
}

// ③ 存成 .d123 再讀回：物件數與內容相同
#[test]
fn flow_03_save_and_reopen_keeps_content() {
    let tmp = TempDir::new("save");
    let file = tmp.path("box.d123");

    let mut app = App::new();
    add_box(&mut app);
    // 先設定目前檔案，存檔才不會彈出系統對話框
    app.file.current_file = Some(file.clone());
    assert_eq!(app.save_d123(false), Ok(true));
    let saved_json = app.doc().to_project_json().expect("序列化");

    // 用與 open_d123 相同的路徑讀回到新的文件
    let text = std::fs::read_to_string(&file).expect("讀取存檔");
    let data = Doc::parse_project_json(&text).expect("解析存檔");
    let mut reopened = App::new();
    let fixed = reopened.load_doc_data(data);
    assert_eq!(fixed, 0, "一般存檔不應有需要修正的 id");
    assert_eq!(object_count(&reopened), 1);
    assert_eq!(reopened.doc().to_project_json().expect("序列化"), saved_json);
}

// ④ 刪除後復原：刪除後無選取，復原後物件回來
#[test]
fn flow_04_delete_then_undo_restores_object() {
    let mut app = App::new();
    let id = add_box(&mut app);
    app.exec(Command::Delete { ids: vec![id.clone()] });
    assert_eq!(object_count(&app), 0);
    assert!(app.selection().is_empty(), "刪除後不應保留已不存在的選取");
    app.exec(Command::Undo);
    assert_eq!(object_count(&app), 1);
}

// ⑤ 圓角：有效圓角改變體積；一次復原回到圓角前的體積
#[test]
fn flow_05_fillet_then_single_undo_restores_volume() {
    let mut kernel = OcctManifoldKernel::new();
    let mut app = App::new();
    let id = add_box(&mut app);

    let volume_of = |app: &App, kernel: &mut OcctManifoldKernel| {
        let flat = app.doc().flatten(false);
        let geom = &flat[0].geom;
        kernel.mesh(geom).expect("網格化").mesh.volume
    };

    let before = volume_of(&app, &mut kernel);
    app.exec_checked(&mut kernel, Command::Fillet { id: id.clone(), edges: vec![0, 1], r: 2.0 })
        .expect("圓角應成功");
    let after = volume_of(&app, &mut kernel);
    assert!(after < before - 1e-6, "圓角後體積應變小：before={before}, after={after}");

    app.exec_collect(Command::Undo).expect("復原圓角");
    let restored = volume_of(&app, &mut kernel);
    assert!((restored - before).abs() < 1e-6, "一次復原應回到圓角前：before={before}, restored={restored}");
}

// ⑥ 右側視角列與吸附欄位能畫出，並可用文字找到（以 egui_kittest 無頭繪製）
#[test]
fn flow_06_overlays_show_snap_fields_and_navbar() {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1000.0, 600.0))
        .with_theme(egui::Theme::Light)
        .allow_missing_glyphs()
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .build_ui_state(
            |ui, app: &mut App| {
                let stage = ui.max_rect();
                let ctx = ui.ctx().clone();
                app.overlays_ui(&ctx, stage);
            },
            App::new(),
        );
    harness.run();
    let _ = harness.get_by_label("格點吸附");
    let _ = harness.get_by_label("角度吸附");
}

// P4-08：兩張草圖放樣成自由曲面。走完整流程：選取 → 開工具（即時預覽）→ 建立（背景驗證）→ 加入物件 → 一次復原。
#[test]
fn flow_nurbs_loft_two_circles() {
    use crate::arrange_ctrl::Arrange;
    use crate::nurbs_ctrl::NurbsKind;

    let mut app = App::new();
    let circle = |id: &str, r: f64| geom::SketchEntity::Circle { id: id.into(), c: [0.0, 0.0], r };
    app.exec(Command::AddSketch { t: Transform::default(), host_id: None, name: None, entities: vec![circle("c1", 10.0)] });
    let bottom = app.selection().first().cloned().expect("新草圖應自動選取");
    let mut top_t = Transform::default();
    top_t.p = [0.0, 0.0, 20.0];
    app.exec(Command::AddSketch { t: top_t, host_id: None, name: None, entities: vec![circle("c2", 5.0)] });
    let top = app.selection().first().cloned().expect("新草圖應自動選取");

    *app.selection_mut() = vec![bottom, top];
    app.toggle_nurbs(NurbsKind::Loft);
    assert!(matches!(app.arrange, Some(Arrange::Nurbs(_))), "選兩張草圖後應開啟放樣工具");
    assert!(app.meshes.keys().any(|k| k.starts_with("__nurbs_")), "開啟時應有藍色預覽網格");

    app.nurbs_commit();
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.pending_verify.is_some() {
        assert!(std::time::Instant::now() < deadline, "等待背景驗證逾時");
        app.poll_worker(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(object_count(&app), 1, "驗證通過後應新增一個自由曲面");
    let solid = app.doc().flatten(true);
    assert!(matches!(&*solid[0].geom, geom::Geom::Nurbs { capped: true, .. }), "兩個圓是封閉的，應封口成實體");

    app.exec(Command::Undo);
    assert_eq!(object_count(&app), 0, "一次復原應移除自由曲面");
}

// 沒有封閉的線也能往上拉成面；改距離後預覽跟著變。
#[test]
fn flow_open_lines_are_pulled_into_a_surface() {
    use crate::nurbs_ctrl::NurbsKind;
    let mut app = App::new();
    let line = |id: &str, a, b| geom::SketchEntity::Line { id: id.into(), a, b };
    let entities = vec![line("a", [0.0, 0.0], [50.0, 0.0]), line("b", [50.0, 0.0], [50.0, 30.0])];
    app.exec(Command::AddSketch { t: Transform::default(), host_id: None, name: None, entities });
    app.toggle_nurbs(NurbsKind::Pull);
    let preview = app.meshes.iter().find(|(k, _)| k.starts_with("__nurbs_")).map(|(_, m)| m.faces.len());
    assert_eq!(preview, Some(2), "轉角分成兩個面");
    app.nurbs_commit();
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.pending_verify.is_some() {
        assert!(std::time::Instant::now() < deadline, "等待背景驗證逾時");
        app.poll_worker(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let solids = app.doc().flatten(true);
    assert!(matches!(&*solids[0].geom, geom::Geom::Nurbs { capped: false, .. }), "沒有厚度，不是實體");
}

// P4-08：沒有選取時開啟放樣工具應該失敗，只顯示錯誤、不進入工具。
#[test]
fn flow_nurbs_requires_sketches() {
    let mut app = App::new();
    app.toggle_nurbs(crate::nurbs_ctrl::NurbsKind::Loft);
    assert!(app.status_is_err(), "沒選草圖時應顯示錯誤");
    assert!(app.arrange.is_none(), "錯誤時不應進入工具");
}

// P4-09：編輯控制點。移動一個控制點、送出 SetNurbs、背景驗證後幾何改變（工具仍開著），一次復原回到原值。
#[test]
fn flow_nurbs_edit_point() {
    use crate::arrange_ctrl::Arrange;
    use crate::nurbs_ctrl::NurbsKind;

    // 兩圈、不封口的圓柱（與 P4-07 的測試同樣的形狀）
    let ring = |z: f64| {
        let c = geom::nurbs::NurbsCurveData::from_entity(&geom::SketchEntity::Circle { id: "c".into(), c: [0.0, 0.0], r: 10.0 }).expect("圓應可轉成曲線");
        let mut m = [0.0; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[14] = z;
        c.transformed(&m)
    };
    let surface = nurbs::loft(&[ring(0.0), ring(20.0)]).expect("放樣應成功");

    let mut app = App::new();
    app.exec(Command::AddNurbs { surface, capped: false });
    let key_of = |app: &App| geom::geom_key(&app.doc().flatten(true)[0].geom);
    let before = key_of(&app);

    app.toggle_nurbs(NurbsKind::Edit);
    assert!(matches!(app.arrange, Some(Arrange::Nurbs(_))), "選一個自由曲面後應開啟編輯工具");

    app.nurbs_move_point(2, 1, [0.0, 0.0, 5.0]);
    app.nurbs_edit_commit();
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.pending_verify.is_some() {
        assert!(std::time::Instant::now() < deadline, "等待背景驗證逾時");
        app.poll_worker(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(matches!(app.arrange, Some(Arrange::Nurbs(_))), "驗證後編輯工具應仍開啟");
    assert_ne!(key_of(&app), before, "控制點移動後幾何應改變");

    app.exec(Command::Undo);
    assert_eq!(key_of(&app), before, "一次復原應回到原值");
}

// T1.10：新增語言的流程。外部資料夾（正式版為執行檔旁的 `locales/`，這裡用暫存資料夾代替）放一個只有
// 3 行的 `xx.toml`，程式不重新編譯就能切換到該語言，畫面上的文字跟著變；沒翻的 key 退回英文。
// 語系代碼 xx 是虛構的，只用來驗證機制；專案範圍只有 zh-TW 與 en，不會加入實際的其他語系。
// 選的是吸附欄位（`ui.label` 可被無障礙查詢）；工具列按鈕文字是直接畫在 painter 上，查不到。
#[test]
fn external_three_line_file_adds_language_without_rebuild() {
    let dir = TempDir::new("xx-three-lines");
    std::fs::write(
        dir.path("xx.toml"),
        "panel.snap.grid = \"[xx] Grid snap\"\npanel.snap.angle = \"[xx] Angle snap\"\nmenu.file.new = \"[xx] New document\"\n",
    )
    .expect("寫入 xx.toml");
    let mut app = App::new();
    app.replace_i18n_for_tests(i18n::I18n::with_external_dir("zh-TW", Some(dir.0.clone())));
    assert!(app.available_langs().iter().any(|l| l == "xx"), "外部檔應新增 xx 語系");

    let mut harness = Harness::builder()
        .with_size(egui::vec2(1000.0, 600.0))
        .with_theme(egui::Theme::Light)
        .allow_missing_glyphs()
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .build_ui_state(
            |ui, app: &mut App| {
                let stage = ui.max_rect();
                let ctx = ui.ctx().clone();
                app.overlays_ui(&ctx, stage);
            },
            app,
        );
    harness.run();
    assert!(harness.query_by_label("格點吸附").is_some(), "預設語系應顯示中文");
    assert!(harness.query_by_label("[xx] Grid snap").is_none(), "未切換前不應出現 xx 文字");

    // 同一個執行程序內切換，不重新啟動、不重新編譯
    harness.state_mut().set_lang_for_tests("xx");
    harness.run();
    assert!(harness.query_by_label("[xx] Grid snap").is_some(), "切到 xx 後應顯示外部檔第 1 行");
    assert!(harness.query_by_label("[xx] Angle snap").is_some(), "切到 xx 後應顯示外部檔第 2 行");
    assert!(harness.query_by_label("格點吸附").is_none(), "切到 xx 後不應再殘留中文");
    assert_eq!(harness.state().tr("menu.file.new"), "[xx] New document", "外部檔第 3 行");
    assert_eq!(harness.state().tr("menu.edit.undo"), "Undo", "外部檔沒有的 key 應退回英文");
}
