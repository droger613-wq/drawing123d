use super::*;
use eframe::egui::{TouchDeviceId, pos2};
use serde_json::json;

const STICK: Pos2 = pos2(60.0, 300.0);
const JUMP: Pos2 = pos2(300.0, 300.0);
const SKY: Pos2 = pos2(200.0, 50.0);

fn hit(p: Pos2) -> Option<Zone> {
    let near = |q: Pos2| p.distance(q) < 40.0;
    if near(STICK) { Some(Zone::Stick) } else { near(JUMP).then_some(Zone::Button(0)) }
}

fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
    Event::Touch { device_id: TouchDeviceId(0), id: TouchId(id), phase, pos, force: None }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

/// 一批事件進去，回傳（留給 egui 的滑鼠事件, 搖桿與按鈕的事）。
fn run(f: &mut Fingers, mut events: Vec<Event>) -> (Vec<Event>, Vec<(Zone, Touched)>) {
    let out = f.filter(&mut events, hit);
    events.retain(is_pointer);
    (events, out)
}

use TouchPhase::{End, Move, Start};

#[test]
fn a_second_finger_still_turns_the_view_while_the_stick_is_held() {
    let mut f = Fingers::default();
    // 瀏覽器把第一根手指也當成滑鼠
    let (mouse, pad) = run(&mut f, vec![button(STICK, true), touch(1, Start, STICK)]);
    assert_eq!((mouse, pad), (vec![], vec![(Zone::Stick, Touched::Press(STICK))]));
    // 第二根放下時，瀏覽器會再報一次第一根按下
    let (mouse, pad) = run(&mut f, vec![button(STICK, true), touch(2, Start, SKY)]);
    assert_eq!((mouse, pad), (vec![Event::PointerMoved(SKY), button(SKY, true)], vec![]));
    let moved = SKY + Vec2::new(20.0, 0.0);
    let (mouse, _) = run(&mut f, vec![Event::PointerMoved(STICK), touch(2, Move, moved)]);
    assert_eq!(mouse, [Event::PointerMoved(moved)]);
    // 第二根放開，搖桿還推著
    let (mouse, pad) = run(&mut f, vec![button(STICK, false), Event::PointerGone, touch(2, End, moved)]);
    assert_eq!((mouse, pad), (vec![Event::PointerMoved(moved), button(moved, false), Event::PointerGone], vec![]));
    let (mouse, pad) = run(&mut f, vec![button(STICK, false), Event::PointerGone, touch(1, End, STICK)]);
    assert_eq!((mouse, pad), (vec![], vec![(Zone::Stick, Touched::Release)]));
    // 全部放開後恢復一般的滑鼠
    assert_eq!(run(&mut f, vec![button(SKY, true)]).0, [button(SKY, true)]);
}

#[test]
fn turning_first_then_pushing_keeps_turning() {
    let mut f = Fingers::default();
    assert_eq!(run(&mut f, vec![button(SKY, true), touch(1, Start, SKY)]).0, [button(SKY, true)]);
    let (mouse, pad) = run(&mut f, vec![button(SKY, true), touch(2, Start, JUMP)]);
    assert_eq!((mouse, pad), (vec![], vec![(Zone::Button(0), Touched::Press(JUMP))]), "已經按著，不能再按一次");
    assert_eq!(run(&mut f, vec![touch(1, Move, STICK)]), (vec![Event::PointerMoved(STICK)], vec![]), "滑過搖桿不算推");
    assert_eq!(run(&mut f, vec![touch(2, End, JUMP)]).1, [(Zone::Button(0), Touched::Release)]);
    let (mouse, _) = run(&mut f, vec![touch(1, End, SKY)]);
    assert_eq!(mouse, [Event::PointerMoved(SKY), button(SKY, false), Event::PointerGone]);
}

#[test]
fn a_mouse_works_and_losing_focus_lets_go() {
    let mut f = Fingers::default();
    assert_eq!(run(&mut f, vec![button(STICK, true)]), (vec![], vec![(Zone::Stick, Touched::Press(STICK))]));
    let away = pos2(500.0, 10.0);
    assert_eq!(run(&mut f, vec![Event::PointerMoved(away)]), (vec![], vec![(Zone::Stick, Touched::Move(away))]));
    assert_eq!(run(&mut f, vec![button(away, false)]), (vec![], vec![(Zone::Stick, Touched::Release)]));
    run(&mut f, vec![touch(1, Start, STICK)]);
    assert_eq!(run(&mut f, vec![Event::WindowFocused(false)]).1, [(Zone::Stick, Touched::Release)]);
    assert_eq!(run(&mut f, vec![button(SKY, true)]).0, [button(SKY, true)]);
}

#[test]
fn the_stick_stops_at_its_edge_and_a_button_fires_once() {
    let mut pad = Pad::new(&json!({ "pad": { "stick": true, "buttons": ["跳"] } }));
    pad.center = STICK;
    pad.touched(Zone::Stick, Touched::Press(STICK - Vec2::new(0.0, REACH / 2.0)));
    assert_eq!(pad.value(), [0.0, 0.5]);
    pad.touched(Zone::Stick, Touched::Move(STICK + Vec2::new(900.0, 0.0)));
    assert_eq!(pad.value()[0], 1.0);
    pad.touched(Zone::Stick, Touched::Release);
    assert_eq!(pad.pushed, Vec2::ZERO);
    assert_eq!(pad.touched(Zone::Button(0), Touched::Press(JUMP)), Some("跳".into()));
    assert_eq!((pad.touched(Zone::Button(0), Touched::Move(SKY)), pad.down.len()), (None, 1));
    pad.touched(Zone::Button(0), Touched::Release);
    assert!(pad.down.is_empty() && !Pad::new(&json!({})).stick);
}

/// 網頁版在手指事件之前，會先單獨送一批滑鼠按下。
#[test]
fn a_press_reported_before_the_finger_is_the_same_press() {
    let mut f = Fingers::default();
    assert_eq!(run(&mut f, vec![button(STICK, true)]), (vec![], vec![(Zone::Stick, Touched::Press(STICK))]));
    let (mouse, pad) = run(&mut f, vec![button(STICK, true), touch(1, Start, STICK)]);
    assert_eq!((mouse, pad), (vec![], vec![(Zone::Stick, Touched::Move(STICK))]), "不會按兩次");
    let up = STICK - Vec2::new(0.0, 20.0);
    let (_, pad) = run(&mut f, vec![Event::PointerMoved(up), touch(1, Move, up)]);
    assert_eq!(pad, [(Zone::Stick, Touched::Move(up))]);
    // 按著搖桿時按按鈕
    assert_eq!(run(&mut f, vec![button(JUMP, true)]), (vec![], vec![]));
    assert_eq!(run(&mut f, vec![button(STICK, true), touch(2, Start, JUMP)]).1, [(Zone::Button(0), Touched::Press(JUMP))]);
    assert_eq!(run(&mut f, vec![button(JUMP, false), touch(2, End, JUMP)]).1, [(Zone::Button(0), Touched::Release)]);
    assert_eq!(run(&mut f, vec![button(up, false)]), (vec![], vec![]));
    let (mouse, pad) = run(&mut f, vec![button(up, false), Event::PointerGone, touch(1, End, up)]);
    assert_eq!((mouse, pad), (vec![], vec![(Zone::Stick, Touched::Release)]));

    // 先轉視角再按按鈕：另一根手指的滑鼠按下不能傳給 3D 畫面
    run(&mut f, vec![button(SKY, true), touch(3, Start, SKY)]);
    assert_eq!(run(&mut f, vec![button(JUMP, true)]), (vec![], vec![]));
    assert_eq!(run(&mut f, vec![touch(4, Start, JUMP)]).1, [(Zone::Button(0), Touched::Press(JUMP))]);
}
