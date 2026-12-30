//! 從頭到尾做一部小影片：時間照格數走、跳過只有選項的步驟、換場景，做完還原。3D 畫面用假的影像代替。

use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use geom::PrimKind;
use geom::guide::{Choice, Guide, Next};
use geom::guide_sound::{GuideMusic, SoundClip};
use geom::interact::CameraShot;
use geom::viewer_html::ViewerLang;

type Bench = Harness<'static, App>;

const WANT: FilmWant = FilmWant { lang: ViewerLang::ZhTw, tall: true, short: 72 };

/// 方塊、只有選項、廚房的球；第一步有一秒的旁白。
fn guide(first: &str, kitchen: &str) -> Guide {
    let step = |id: &str, scene: &str, x: f64| GuideStep {
        id: id.into(),
        scene: scene.into(),
        text: "說明".into(),
        text_en: "Caption".into(),
        secs: Some(0.5),
        view: Some(CameraShot { id: id.into(), name: String::new(), pos: [x, -300.0, 80.0], target: [0.0; 3], fov: 40.0, flat: false, roll: 0.0, path: None }),
        ..Default::default()
    };
    let choice = Choice { text: "廚房".into(), text_en: "Kitchen".into(), to: Some("c".into()) };
    let tone: Vec<f32> = (0..voice::RATE).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
    Guide {
        steps: vec![
            GuideStep { voice: Some("v".into()), ..step("a", first, 50.0) },
            GuideStep { next: Next::Choice(vec![choice]), ..step("b", first, 100.0) },
            step("c", kitchen, 70.0),
        ],
        sounds: vec![SoundClip::new("v".into(), String::new(), 1.0, &voice::pack(&tone))],
        music: Some(GuideMusic { sound: "calm".into(), volume: 30.0 }),
    }
}

fn bench() -> Bench {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1362.0, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    h.step();
    let app = h.state_mut();
    let first = app.session.doc.scenes().active().to_owned();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
    app.exec(Command::AddScene { name: Some("廚房".into()), copy_of: None, share: false });
    app.exec(Command::AddPrim { kind: PrimKind::Sphere, params: Default::default(), t: Default::default() });
    let kitchen = app.session.doc.scenes().active().to_owned();
    app.exec(Command::SwitchScene { id: first.clone() });
    app.exec(Command::SetGuide { guide: guide(&first, &kitchen) });
    assert!(!app.status_is_err(), "{}", app.status());
    app.guide_toggle();
    h.step();
    h
}

/// 走一幀，3D 畫面照要求回傳影像。
fn frame(h: &mut Bench) {
    let mut raw = std::mem::take(h.input_mut());
    h.state_mut().film_clock(&mut raw);
    *h.input_mut() = raw;
    h.step();
    if let Some(film) = &h.state().guide.film {
        film.answer(90);
    }
}

#[test]
fn the_dialog_says_what_the_film_will_hold() {
    let mut h = bench();
    h.get_by_label("匯出 MP4…").click();
    // 新出現的視窗第一幀只量大小，要再幾幀才看得到
    (0..4).for_each(|_| h.step());
    let dialog = h.state().guide.film_dialog.as_ref().unwrap();
    assert!(dialog.bilingual && dialog.choices == 1);
    // 0.5＋0.5 秒，中間淡出 0.2 秒
    assert!((dialog.secs - 1.2).abs() < 1e-9, "{}", dialog.secs);
    assert!(h.query_by_label("1 個選項不會出現，照表格順序全部播一次。").is_some());
    h.key_press(egui::Key::Escape);
    h.step();
    assert!(h.state().guide.film_dialog.is_none() && h.state().guide.open);
}

#[test]
fn every_step_is_filmed_once_and_the_view_comes_back() {
    let mut h = bench();
    let path = std::env::temp_dir().join(format!("d123-film-{}.mp4", std::process::id()));
    let ctx = h.ctx.clone();
    let (scene, camera) = (h.state().session.doc.scenes().active().to_owned(), h.state().camera.clone());
    h.state_mut().film_start(&ctx, WANT, path.clone());
    assert!(h.state().film_size().is_some_and(|s| s.y > s.x), "照影片的形狀取景");
    let (mut scenes, mut frames, mut told) = (Vec::new(), 0, Vec::new());
    for _ in 0..3000 {
        frame(&mut h);
        let app = h.state();
        let Some(film) = &app.guide.film else { break };
        (frames, told) = (film.frames(), film.told());
        let at = app.guide.watch.as_ref().unwrap().at.clone();
        if scenes.last() != Some(&at) {
            scenes.push(at);
        }
        if film.settling() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    let app = h.state();
    assert!(app.guide.film.is_none() && !app.status_is_err(), "{}", app.status());
    assert_eq!(scenes, ["a", "c"], "只有選項的步驟不播");
    // 0.5 秒＋淡出＋0.5 秒，每段最多差一格
    assert!((34..=39).contains(&frames), "{frames}");
    assert!(told.len() == 1 && told[0].0 < 0.05 && (told[0].1 - 0.5).abs() < 0.05, "換步驟旁白就停：{told:?}");
    assert_eq!((app.session.doc.scenes().active(), app.camera.pos), (scene.as_str(), camera.pos));
    assert!(!app.watching() && app.guide.open);
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(&bytes[4..8] == b"ftyp" && voice::read(bytes, "mp4", 10.0).is_ok_and(|s| s.len() > 20_000));
    // 之後的時間接著走，不會倒退
    let last = ctx.input(|i| i.time);
    let mut raw = egui::RawInput { time: Some(0.0), ..Default::default() };
    h.state_mut().guide.clock_shift = last;
    h.state_mut().film_clock(&mut raw);
    assert_eq!(raw.time, Some(last));
}

#[test]
fn cancelling_leaves_no_file() {
    let mut h = bench();
    let path = std::env::temp_dir().join(format!("d123-film-cancel-{}.mp4", std::process::id()));
    let ctx = h.ctx.clone();
    h.state_mut().film_start(&ctx, WANT, path.clone());
    for _ in 0..5 {
        frame(&mut h);
    }
    h.key_press(egui::Key::Escape);
    frame(&mut h);
    let app = h.state();
    assert!(app.guide.film.is_none() && !app.watching() && !path.exists());
    assert_eq!(app.status(), "已取消匯出影片");
}
