//! 試玩時畫面上的搖桿與按鈕。
//!
//! egui 只把一根手指當滑鼠，所以搖桿與按鈕自己收手指：按著搖桿時，
//! 另一根手指仍然能轉視角或按別的，兩根以外的手指照常縮放。

use eframe::egui::{Event, PointerButton, Pos2, TouchId, TouchPhase, Vec2};
use serde_json::Value;
use std::collections::BTreeMap;

/// 搖桿中心能離多遠。
pub(crate) const REACH: f32 = 34.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Zone {
    Stick,
    /// 第幾個按鈕。
    Button(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Touched {
    Press(Pos2),
    Move(Pos2),
    Release,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// 在搖桿或按鈕上；同一個上面的第二根手指沒有作用。
    Pad(Option<Zone>),
    Other,
}

/// 哪根手指在做什麼。停止試玩時手指可能還按著，所以跟著面板留著。
#[derive(Default)]
pub(crate) struct Fingers {
    roles: BTreeMap<TouchId, (Role, Pos2)>,
    /// 有手指按過搖桿或按鈕；全部放開前，系統模擬的滑鼠都不能用。
    taken: bool,
    /// 代替滑鼠的那根手指。
    lead: Option<TouchId>,
    /// 滑鼠按著的。
    mouse: Option<Zone>,
}

impl Fingers {
    /// 收走搖桿與按鈕的手指，其他的照原樣或改成滑鼠留給 egui。
    pub(crate) fn filter(&mut self, events: &mut Vec<Event>, hit: impl Fn(Pos2) -> Option<Zone>) -> Vec<(Zone, Touched)> {
        let mut out = Vec::new();
        if events.iter().any(|e| matches!(e, Event::WindowFocused(false))) {
            out.extend(self.held().into_iter().map(|z| (z, Touched::Release)));
            *self = Self::default();
            return out;
        }
        let lands = |e: &Event| matches!(e, Event::Touch { phase: TouchPhase::Start, pos, .. } if hit(*pos).is_some());
        if !self.taken && events.iter().any(lands) {
            self.taken = true;
            // 原來就按著的那根，egui 已經知道它按下了
            self.lead = self.roles.keys().next().copied();
        }
        for e in std::mem::take(events) {
            match e {
                Event::Touch { id, phase, pos, .. } => self.touch(e, (id, phase, pos), &hit, events, &mut out),
                _ if self.taken && is_pointer(&e) => {}
                _ if self.mouse(&e, &hit, &mut out) => {}
                _ => events.push(e),
            }
        }
        if self.roles.is_empty() {
            (self.taken, self.lead) = (false, None);
        }
        out
    }

    fn held(&self) -> Vec<Zone> {
        let touched = self.roles.values().filter_map(|(role, _)| match role {
            Role::Pad(zone) => *zone,
            Role::Other => None,
        });
        touched.chain(self.mouse).collect()
    }

    fn touch(
        &mut self,
        e: Event,
        (id, phase, pos): (TouchId, TouchPhase, Pos2),
        hit: &impl Fn(Pos2) -> Option<Zone>,
        events: &mut Vec<Event>,
        out: &mut Vec<(Zone, Touched)>,
    ) {
        if phase == TouchPhase::Start {
            // 網頁版先送滑鼠按下才送手指：同一次按，改由這根手指接手
            let same = hit(pos).filter(|z| self.mouse == Some(*z));
            if let Some(zone) = same {
                self.mouse = None;
                self.roles.insert(id, (Role::Pad(same), pos));
                out.push((zone, Touched::Move(pos)));
                return;
            }
            let role = match hit(pos) {
                Some(zone) => Role::Pad((!self.held().contains(&zone)).then_some(zone)),
                None => Role::Other,
            };
            self.roles.insert(id, (role, pos));
        }
        let ended = matches!(phase, TouchPhase::End | TouchPhase::Cancel);
        let known = if ended { self.roles.remove(&id) } else { self.roles.get(&id).copied() };
        match known {
            Some((Role::Pad(zone), _)) => out.extend(zone.map(|z| {
                let what = match phase {
                    TouchPhase::Start => Touched::Press(pos),
                    TouchPhase::Move => Touched::Move(pos),
                    TouchPhase::End | TouchPhase::Cancel => Touched::Release,
                };
                (z, what)
            })),
            _ => {
                events.push(e);
                if self.taken && known.is_some() {
                    self.lead_as_mouse(id, phase, pos, events);
                }
            }
        }
    }

    fn lead_as_mouse(&mut self, id: TouchId, phase: TouchPhase, pos: Pos2, events: &mut Vec<Event>) {
        if phase == TouchPhase::Start && self.lead.is_none() {
            self.lead = Some(id);
        }
        if self.lead != Some(id) {
            return;
        }
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        events.push(Event::PointerMoved(pos));
        match phase {
            TouchPhase::Start => events.push(button(true)),
            TouchPhase::Move => {}
            TouchPhase::End | TouchPhase::Cancel => {
                events.extend([button(false), Event::PointerGone]);
                self.lead = None;
            }
        }
    }

    /// 用滑鼠按；處理掉了就回 `true`。
    fn mouse(&mut self, e: &Event, hit: &impl Fn(Pos2) -> Option<Zone>, out: &mut Vec<(Zone, Touched)>) -> bool {
        let Event::PointerButton { pos, button: PointerButton::Primary, pressed, .. } = e else {
            let (Some(zone), Event::PointerMoved(pos)) = (self.mouse, e) else { return false };
            out.push((zone, Touched::Move(*pos)));
            return true;
        };
        if *pressed {
            let zone = hit(*pos);
            // 已經有手指時，這是系統替另一根手指模擬的，等它自己的事件
            self.mouse = zone.filter(|_| self.roles.is_empty());
            out.extend(self.mouse.map(|z| (z, Touched::Press(*pos))));
            return zone.is_some();
        }
        let zone = self.mouse.take();
        out.extend(zone.map(|z| (z, Touched::Release)));
        zone.is_some()
    }
}

fn is_pointer(e: &Event) -> bool {
    matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone)
}

/// 這次試玩要放的搖桿與按鈕，以及現在的狀態。
#[derive(Default)]
pub(crate) struct Pad {
    pub(crate) stick: bool,
    pub(crate) buttons: Vec<String>,
    /// 第一人稱時正中央要不要準星。
    pub(crate) aim: bool,
    /// 搖桿的中心；畫出來之後才知道。
    pub(crate) center: Pos2,
    /// 推了多少：往右、往下（畫面座標），長度不超過 1。
    pub(crate) pushed: Vec2,
    /// 按著的按鈕。
    pub(crate) down: Vec<usize>,
}

impl Pad {
    /// `setup` 是 `Doc::logic_setup` 的結果。
    pub(crate) fn new(setup: &Value) -> Self {
        let pad = &setup["pad"];
        let names = pad["buttons"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let on = |key: &str| pad[key] == Value::Bool(true);
        Self { stick: on("stick"), aim: on("aim"), buttons: names.map(str::to_owned).collect(), ..Self::default() }
    }

    /// 剛按下按鈕時回傳它的字。
    pub(crate) fn touched(&mut self, zone: Zone, what: Touched) -> Option<String> {
        match (zone, what) {
            (Zone::Stick, Touched::Press(p) | Touched::Move(p)) => {
                let v = p - self.center;
                self.pushed = v / v.length().max(REACH);
            }
            (Zone::Stick, Touched::Release) => self.pushed = Vec2::ZERO,
            (Zone::Button(i), Touched::Press(_)) => {
                self.down.push(i);
                return self.buttons.get(i).cloned();
            }
            (Zone::Button(_), Touched::Move(_)) => {}
            (Zone::Button(i), Touched::Release) => self.down.retain(|d| *d != i),
        }
        None
    }

    /// 往右、往上，各 -1 到 1。
    pub(crate) fn value(&self) -> [f64; 2] {
        [f64::from(self.pushed.x), -f64::from(self.pushed.y)]
    }
}

#[cfg(test)]
#[path = "pad_tests.rs"]
mod tests;
