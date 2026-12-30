use super::*;

fn clip(id: &str, secs: f64) -> SoundClip {
    SoundClip::new(id.into(), "旁白.mp3".into(), secs, &[1, 2, 3, 250])
}

fn told(zh: Option<&str>, en: Option<&str>) -> GuideStep {
    let own = |id: Option<&str>| id.map(str::to_owned);
    GuideStep { id: "a".into(), voice: own(zh), voice_en: own(en), ..Default::default() }
}

#[test]
fn a_clip_is_saved_as_text_and_shared() {
    let one = clip("v", 3.0);
    let json = serde_json::to_value(&one).unwrap();
    assert_eq!(json["data"], "AQID+g==");
    let back: SoundClip = serde_json::from_value(json).unwrap();
    assert_eq!((back.packed().unwrap(), &back), (vec![1, 2, 3, 250], &one));
    assert!(Arc::ptr_eq(&one.clone().data, &one.data), "複製時不重複佔記憶體");
}

#[test]
fn a_missing_voice_falls_back_to_the_other() {
    let both = told(Some("zh"), Some("en"));
    assert_eq!((both.voice(ViewerLang::ZhTw), both.voice(ViewerLang::En)), (Some("zh"), Some("en")));
    let mut zh = told(Some("zh"), None);
    assert_eq!(zh.voice(ViewerLang::En), Some("zh"));
    zh.set_voice(ViewerLang::En, Some("en".into()));
    assert_eq!(zh, both);
    let guide = Guide { steps: vec![both], sounds: vec![clip("zh", 3.0), clip("en", 4.5)], ..Default::default() };
    assert_eq!(guide.voice_secs(&guide.steps[0]), Some(4.5));
    assert!(guide.audible() && guide.validate().is_ok());
}

#[test]
fn unused_sounds_go_away_and_missing_ones_are_refused() {
    let music = Some(GuideMusic { sound: "m".into(), volume: MUSIC_VOLUME });
    let sounds = vec![clip("zh", 1.0), clip("old", 1.0), clip("m", 9.0)];
    let mut guide = Guide { steps: vec![told(Some("zh"), None)], music, sounds };
    guide.drop_unused_sounds();
    assert_eq!(guide.sounds.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["zh", "m"]);
    assert!(guide.validate().is_ok());
    let lost = Guide { steps: vec![told(Some("沒有"), None)], ..guide.clone() };
    assert!(lost.validate().is_err());
    let loud = Guide { music: Some(GuideMusic { sound: "calm".into(), volume: 101.0 }), ..guide.clone() };
    assert!(loud.validate().is_err());
    guide.steps.clear();
    guide.drop_unused_sounds();
    assert_eq!(guide, Guide::default());
}
