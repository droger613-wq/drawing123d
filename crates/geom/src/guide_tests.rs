use super::*;

fn step(id: &str) -> GuideStep {
    GuideStep { id: id.into(), scene: "main".into(), ..Default::default() }
}

#[test]
fn a_step_waits_for_whatever_takes_longest() {
    assert_eq!(auto_secs("", None, None), 2.5);
    // 22 個字：4 秒讀完，再留 1.5 秒
    let text = "掀開屋頂看格局：左邊是客廳，右邊是廚房和主臥。二樓";
    assert_eq!(text.chars().filter(|c| c.is_alphanumeric()).count(), 22);
    assert_eq!(auto_secs(text, None, None), 5.5);
    assert_eq!(auto_secs(text, Some(6.0), None), 7.0);
    assert_eq!(auto_secs(text, Some(1.0), Some(9.2)), 9.5);
    // 英文照單字算，不會照字母算成好幾倍
    assert_eq!(auto_secs("Lift the roof to see the plan of the house", None, None), 5.5);
}

#[test]
fn bad_steps_are_refused() {
    let guide = |list: Vec<GuideStep>| Guide { steps: list }.validate();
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
