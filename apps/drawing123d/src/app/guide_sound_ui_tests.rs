//! 旁白與配樂：放進步驟、什麼時候該聽到什麼。喇叭與麥克風不在測試範圍，沒有也要能過。

use super::*;
use geom::guide::GuideStep;
use geom::viewer_html::ViewerLang;

fn tone(secs: f64) -> Vec<f32> {
    (0..(secs * f64::from(voice::RATE)) as usize).map(|i| (i as f32 * 0.1).sin() * 0.5).collect()
}

/// 兩步，第一步中英文旁白都有，配樂用內建的。
fn app() -> App {
    let mut app = App::new();
    let scene = app.session.doc.scenes().active().to_owned();
    let step = |id: &str| GuideStep { id: id.into(), scene: scene.clone(), secs: Some(0.5), ..Default::default() };
    let music = Some(GuideMusic { sound: "calm".into(), volume: 40.0 });
    app.exec(Command::SetGuide { guide: Guide { steps: vec![step("a"), step("b")], music, ..Default::default() } });
    app.guide_toggle();
    for (lang, secs) in [(ViewerLang::ZhTw, 1.0), (ViewerLang::En, 2.0)] {
        app.guide_put_sound(SoundFor::Voice { step: "a".into(), lang }, "旁白.mp3".into(), &tone(secs));
    }
    assert!(!app.status_is_err(), "{}", app.status());
    app
}

#[test]
fn a_sound_belongs_to_its_step_and_language() {
    let mut app = app();
    let guide = &app.session.doc.guide;
    let secs = |lang| guide.steps[0].voice(lang).and_then(|id| guide.sound(id)).unwrap().secs;
    assert!((secs(ViewerLang::ZhTw) - 1.0).abs() < 0.01 && (secs(ViewerLang::En) - 2.0).abs() < 0.01);
    let undo = app.session.history.undo_len();
    app.guide_put_sound(SoundFor::Music, "曲子.mp3".into(), &tone(3.0));
    let music = app.session.doc.guide.music.clone().unwrap();
    assert_eq!((music.volume, app.session.doc.guide.sounds.len()), (40.0, 3), "音量沿用");
    assert_eq!(app.session.history.undo_len(), undo + 1);
    // 換掉旁白後，舊的聲音不留在檔案裡
    app.guide_put_sound(SoundFor::Voice { step: "a".into(), lang: ViewerLang::En }, String::new(), &tone(0.5));
    assert_eq!(app.session.doc.guide.sounds.len(), 3);
    app.guide_sound_file(SoundFor::Music, "壞掉.mp3".into(), vec![1, 2, 3]);
    assert!(app.status_is_err() && app.session.doc.guide.music == Some(music));
}

#[test]
fn watching_says_each_step_when_the_view_arrives() {
    let mut app = app();
    let ids = |app: &App| (app.session.doc.guide.steps[0].voice.clone().unwrap(), app.session.doc.guide.steps[0].voice_en.clone().unwrap());
    let (zh, en) = ids(&app);
    assert_eq!(app.guide_heard(), Heard::default());
    app.guide.lang = ViewerLang::ZhTw;
    app.watch_start();
    let said = |app: &App| app.guide_heard().voice.map(|(id, _)| id);
    assert_eq!((said(&app), app.guide_heard().music.as_deref()), (None, Some("calm")), "配樂先開始");
    let ctx = egui::Context::default();
    app.watch_tick(&ctx);
    assert_eq!(said(&app), Some(zh.clone()));
    let first = app.guide_heard();
    let watch = app.guide.watch.as_mut().unwrap();
    watch.lang = ViewerLang::En;
    assert_eq!((said(&app), app.guide_heard().volume), (Some(en), (1.0, 0.4)));
    let watch = app.guide.watch.as_mut().unwrap();
    (watch.lang, watch.muted) = (ViewerLang::ZhTw, true);
    assert_eq!((app.guide_heard().volume, app.guide_heard().voice), ((0.0, 0.0), first.voice.clone()), "靜音不重說");
    app.watch_start();
    app.watch_tick(&ctx);
    assert_eq!(said(&app), Some(zh));
    assert_ne!(app.guide_heard().voice, first.voice, "從頭看時再說一次");
    assert!(app.guide.watch.as_ref().unwrap().muted, "還是靜音");
    app.guide.watch = None;
    assert_eq!(app.guide_heard(), Heard::default());
}

#[test]
fn listening_ends_by_itself() {
    let mut app = app();
    let ctx = egui::Context::default();
    let id = app.session.doc.guide.steps[0].voice.clone().unwrap();
    app.guide_voice(&ctx, VoiceAct::Listen(id.clone()));
    assert_eq!(app.guide_heard().voice, Some((id, 0)));
    assert!((app.guide.sound.listening.as_ref().unwrap().until - 1.2).abs() < 0.01);
    app.guide.sound.listening.as_mut().unwrap().until = 0.0;
    app.guide_sound_tick(&ctx);
    assert!(app.guide.sound.listening.is_none());
    app.guide_voice(&ctx, VoiceAct::Listen("calm".into()));
    assert_eq!(app.guide_heard().volume, (1.0, 0.4), "照設定的音量試聽");
}
