use super::*;

fn step(id: &str) -> GuideStep {
    GuideStep { id: id.into(), scene: "main".into(), ..Default::default() }
}

#[test]
fn a_step_waits_for_whatever_takes_longest() {
    assert_eq!(auto_secs(["", ""], None, None, None), 2.5);
    // 22 個字：4 秒讀完，再留 1.5 秒
    let text = "掀開屋頂看格局：左邊是客廳，右邊是廚房和主臥。二樓";
    assert_eq!(text.chars().filter(|c| c.is_alphanumeric()).count(), 22);
    assert_eq!(auto_secs([text, ""], None, None, None), 5.5);
    assert_eq!(auto_secs([text, ""], None, Some(6.0), None), 7.0);
    assert_eq!(auto_secs([text, ""], None, Some(1.0), Some(9.2)), 9.5);
    // 英文照單字算，不會照字母算成好幾倍
    assert_eq!(auto_secs(["", "Lift the roof to see the plan of the house"], None, None, None), 5.5);
}

#[test]
fn bad_steps_are_refused() {
    let guide = |list: Vec<GuideStep>| Guide { steps: list, ..Default::default() }.validate();
    assert!(guide(vec![step("a"), step("b")]).is_ok());
    assert!(guide(vec![step("a"), step("a")]).is_err());
    assert!(guide(vec![step("")]).is_err());
    assert!(guide(vec![GuideStep { secs: Some(0.0), ..step("a") }]).is_err());
    assert!(guide(vec![GuideStep { secs: Some(f64::NAN), ..step("a") }]).is_err());
    let view = CameraShot { id: String::new(), name: String::new(), pos: [0.0; 3], target: [0.0; 3], fov: 35.0, flat: false, roll: 0.0, path: None };
    assert!(guide(vec![GuideStep { view: Some(view.clone()), ..step("a") }]).is_err(), "看不出方向");
    let view = CameraShot { pos: [0.0, -9.0, 0.0], ..view };
    assert!(guide(vec![GuideStep { view: Some(view), ..step("a") }]).is_ok(), "步驟的鏡頭不用名稱");
}

fn choice(text: &str, to: Option<&str>) -> Choice {
    Choice { text: text.into(), text_en: String::new(), to: to.map(str::to_owned) }
}

#[test]
fn every_step_has_a_way_on() {
    let next = |id: &str, next: Next| GuideStep { next, ..step(id) };
    let ask = vec![choice("回去", Some("a")), choice("看完了", None), choice("刪掉的", Some("沒有")), choice(" ", None)];
    let steps = vec![
        step("a"),
        next("b", Next::Mark),
        next("c", Next::Auto),
        next("d", Next::Choice(ask.clone())),
        next("e", Next::Choice(vec![ask[2].clone()])),
        next("f", Next::End),
        next("g", Next::Auto),
    ];
    let guide = Guide { steps, ..Default::default() };
    assert!(guide.validate().is_ok());
    assert_eq!(guide.leave(0, false), Leave::Button);
    assert_eq!((guide.leave(1, true), guide.leave(1, false)), (Leave::Mark, Leave::Button), "點不到零件就給按鈕");
    assert_eq!(guide.leave(2, false), Leave::Auto);
    assert_eq!(guide.leave(3, false), Leave::Choices(vec![&ask[0], &ask[1]]));
    assert_eq!(guide.leave(4, false), Leave::Button, "選項都不能用");
    assert_eq!((guide.leave(5, false), guide.leave(6, false)), (Leave::End, Leave::End));
    let many = vec![choice("好", None); CHOICE_MAX + 1];
    assert!(Guide { steps: vec![next("a", Next::Choice(many))], ..Default::default() }.validate().is_err());
    let long = "字".repeat(LABEL_MAX + 1);
    assert!(Guide { steps: vec![next("a", Next::Choice(vec![choice(&long, None)]))], ..Default::default() }.validate().is_err());
}

#[test]
fn a_missing_language_falls_back_to_the_other() {
    let both = GuideStep { text: "屋頂".into(), text_en: "Roof".into(), ..step("a") };
    assert_eq!((both.say(ViewerLang::ZhTw), both.say(ViewerLang::En)), ("屋頂", "Roof"));
    let zh = GuideStep { text_en: String::new(), ..both.clone() };
    assert_eq!(zh.say(ViewerLang::En), "屋頂");
    assert!(!Guide { steps: vec![zh.clone()], ..Default::default() }.bilingual() && Guide { steps: vec![zh, both], ..Default::default() }.bilingual());
}

#[test]
fn a_plain_step_is_saved_as_before() {
    let plain = serde_json::to_value(step("a")).unwrap();
    assert!(plain.get("next").is_none() && plain.get("text_en").is_none());
    let saved = GuideStep { next: Next::Choice(vec![choice("好", Some("b"))]), ..step("a") };
    let json = serde_json::to_value(&saved).unwrap();
    assert_eq!(json["next"]["choice"][0]["to"], "b");
    assert_eq!(serde_json::from_value::<GuideStep>(json).unwrap(), saved);
    assert_eq!(serde_json::to_value(GuideStep { next: Next::Auto, ..step("a") }).unwrap()["next"], "auto");
}
