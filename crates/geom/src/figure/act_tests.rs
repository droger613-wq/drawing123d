use super::*;

fn act() -> FigureAct {
    FigureAct { figure: "g".into(), ..Default::default() }
}

#[test]
fn things_happen_one_after_another() {
    let all = FigureAct {
        go: Some("e".into()),
        hold: Hold::Take(Grip::new(AnimTarget::node("hammer"))),
        reach: Some(AnimTarget::node("nail")),
        motion: Some("mo_1".into()),
        ..act()
    };
    let b = Beats::new(&all, 2.0, Some(1.5));
    assert_eq!(b.walk, (TURN, TURN + 2.0));
    let arrived = TURN * 2.0 + 2.0;
    assert_eq!(b.grab, Some(arrived + TURN + OUT));
    assert_eq!(b.reach, Some(b.motion));
    assert!((b.motion - (arrived + TURN * 2.0 + OUT * 2.0 + BACK)).abs() < 1e-9);
    assert_eq!(b.end, b.motion + 1.5);
    assert_eq!(Beats::cue(&[b, Beats::default()]), b.motion, "動畫等手碰到才開始");
    assert_eq!(Beats::new(&act(), 0.0, None), Beats::default());
    assert_eq!(Beats::cue(&[Beats::new(&FigureAct { go: Some("e".into()), ..act() }, 2.0, None)]), 0.0, "只有走路時動畫不用等");
}

#[test]
fn taller_people_walk_faster_and_standing_still_takes_no_time() {
    assert!(walk_secs([0.0; 3], [3000.0, 0.0, 0.0], 1700.0) < walk_secs([0.0; 3], [3000.0, 0.0, 0.0], 1200.0));
    assert_eq!(walk_secs([0.0; 3], [0.5, 0.0, 0.0], 1700.0), 0.0);
}

#[test]
fn bad_plans_are_refused() {
    assert!(check_acts(&[act(), FigureAct { figure: "h".into(), ..act() }]).is_ok());
    assert!(check_acts(&[act(), act()]).is_err(), "同一個人物兩次");
    let hold = |along, x| FigureAct { hold: Hold::Take(Grip { along, turn: [x, 0.0, 0.0], ..Grip::new(AnimTarget::node("t")) }), ..act() };
    assert!(check_acts(&[hold(0.5, 90.0)]).is_ok());
    assert!(check_acts(&[hold(1.5, 0.0)]).is_err() && check_acts(&[hold(0.5, f64::NAN)]).is_err());
    let many: Vec<_> = (0..=ACT_MAX).map(|i| FigureAct { figure: i.to_string(), ..act() }).collect();
    assert!(check_acts(&many).is_err());
}

#[test]
fn an_act_is_short_in_the_file() {
    let json = serde_json::to_string(&act()).unwrap();
    assert_eq!(json, r#"{"figure":"g"}"#);
    let take = FigureAct { hold: Hold::Take(Grip::new(AnimTarget::node("t"))), left: true, ..act() };
    let json = serde_json::to_string(&take).unwrap();
    assert_eq!(serde_json::from_str::<FigureAct>(&json).unwrap(), take);
}

#[test]
fn flipping_twice_is_back_to_the_start() {
    let mut g = Grip::new(AnimTarget::node("t"));
    let was = g.clone();
    g.flip();
    assert_eq!((g.along, g.turn), (0.85, [0.0, 0.0, 180.0]));
    g.flip();
    assert!((g.along - was.along).abs() < 1e-9 && g.turn == was.turn);
}
