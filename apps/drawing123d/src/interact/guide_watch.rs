//! 觀看解說：播到哪一步、什麼時候開始播動畫、該不該換下一步，以及走過哪些步驟。畫面在 `guide_caption.rs`。
//!
//! 計時的規則和 `tools/glb-viewer/src/guide_run.js` 相同，匯出後看到的才會一樣。

use geom::guide::Leave;
use geom::interact::CameraMove;
use geom::viewer_html::ViewerLang;

/// 換場景時淡出、淡入各幾秒。
const FADE: f64 = 0.2;
/// 形狀太久還沒準備好就先開始。
const LOAD_MAX: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Phase {
    Show,
    /// 淡出中，全黑了才換場景。
    Out,
    /// 換好場景，等形狀算好。
    Load,
}

/// 這一幀該做什麼。
#[derive(Debug, PartialEq)]
pub(crate) enum Beat {
    Rest,
    /// 換到這一步的場景。
    Swap,
    /// 場景準備好了，開始這一步。
    Enter,
    /// 鏡頭到了，開始播動畫與錄好的移動。
    Begin,
    /// 停夠了，換下一步。
    Next,
}

/// 觀看中的狀態。
pub(crate) struct Watch {
    /// 要看的步驟 id；換場景的途中，畫面還停在上一步。
    pub(crate) at: String,
    /// 走過的步驟，「上一步」照著退。
    pub(crate) trail: Vec<String>,
    pub(crate) lang: ViewerLang,
    pub(crate) auto: bool,
    pub(crate) muted: bool,
    /// 開始過幾步；同一步再來一次時旁白重說。
    pub(crate) turn: u64,
    pub(crate) phase: Phase,
    /// 鏡頭移到這一步的起點。
    pub(crate) glide: Option<CameraMove>,
    /// 看的人自己轉了畫面，這一步的鏡頭不再自己動。
    pub(crate) free: bool,
    /// 黑幕多濃，0 到 1。
    pub(crate) dark: f64,
    lead: f64,
    secs: f64,
    begun: bool,
    /// 計時中，到時間會自己換。
    counting: bool,
}

impl Watch {
    pub(crate) fn new(at: String, lang: ViewerLang) -> Self {
        Self {
            at,
            trail: Vec::new(),
            lang,
            auto: false,
            muted: false,
            turn: 0,
            phase: Phase::Out,
            glide: None,
            free: false,
            dark: 0.0,
            lead: 0.0,
            secs: 0.0,
            begun: false,
            counting: false,
        }
    }

    /// 開始這一步；`lead` 是鏡頭移過來要幾秒，移到了才計時。
    pub(crate) fn enter(&mut self, lead: f64, glide: Option<CameraMove>) {
        (self.phase, self.lead, self.glide) = (Phase::Show, lead, glide);
        (self.secs, self.begun, self.free) = (0.0, false, false);
        self.turn += 1;
    }

    /// 走一段時間。`stay` 是這一步停幾秒、`leave` 是怎麼往下走，`ready` 是新場景的形狀算好了。
    pub(crate) fn tick(&mut self, dt: f64, stay: f64, leave: &Leave, ready: bool) -> Beat {
        match self.phase {
            Phase::Out => {
                self.dark = (self.dark + dt / FADE).min(1.0);
                if self.dark < 1.0 {
                    return Beat::Rest;
                }
                (self.phase, self.secs) = (Phase::Load, 0.0);
                Beat::Swap
            }
            Phase::Load => {
                self.secs += dt;
                if ready || self.secs > LOAD_MAX { Beat::Enter } else { Beat::Rest }
            }
            Phase::Show => {
                self.dark = (self.dark - dt / FADE).max(0.0);
                self.secs += dt;
                if !self.begun && self.secs >= self.lead {
                    self.begun = true;
                    return Beat::Begin;
                }
                let over = self.over(stay);
                self.counting = (self.auto || *leave == Leave::Auto) && !over;
                if !over || !(self.auto || *leave == Leave::Auto) {
                    return Beat::Rest;
                }
                match leave {
                    // 有選項時等人選
                    Leave::Choices(_) => Beat::Rest,
                    Leave::End => {
                        self.auto = false;
                        Beat::Rest
                    }
                    _ => Beat::Next,
                }
            }
        }
    }

    /// 鏡頭到位了，可以說旁白。
    pub(crate) fn speaking(&self) -> bool {
        self.phase == Phase::Show && self.begun
    }

    /// 這一步停夠久了。
    pub(crate) fn over(&self, stay: f64) -> bool {
        self.phase == Phase::Show && self.secs >= self.lead + stay
    }

    /// 不用一直重畫了。
    pub(crate) fn still(&self) -> bool {
        self.phase == Phase::Show && self.begun && !self.counting && self.dark == 0.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WatchExit {
    Back,
    Next,
    /// 選了去哪一步；`None` 是看完了。
    Choose(Option<String>),
    /// 換另一種語言。
    Swap,
    /// 聲音開或關。
    Mute(bool),
    /// 從第一步開始。
    Again,
    Auto(bool),
    End,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_arrives_before_the_step_is_timed() {
        let mut w = Watch::new("a".into(), ViewerLang::ZhTw);
        w.enter(1.0, None);
        assert_eq!(w.tick(0.5, 3.0, &Leave::Button, false), Beat::Rest);
        assert_eq!(w.tick(0.5, 3.0, &Leave::Button, false), Beat::Begin);
        assert_eq!(w.tick(99.0, 3.0, &Leave::Button, false), Beat::Rest, "沒有自動播放就等人按");
        assert!(w.still());
        w.auto = true;
        w.enter(1.0, None);
        assert_eq!(w.tick(1.0, 3.0, &Leave::Button, false), Beat::Begin);
        assert_eq!(w.tick(2.9, 3.0, &Leave::Button, false), Beat::Rest);
        assert_eq!(w.tick(0.2, 3.0, &Leave::Button, false), Beat::Next);
        w.enter(0.0, None);
        assert_eq!(w.tick(0.1, 2.0, &Leave::End, false), Beat::Begin);
        assert_eq!(w.tick(2.0, 2.0, &Leave::End, false), Beat::Rest);
        assert!(!w.auto && w.over(2.0), "最後一步停下來");
    }

    #[test]
    fn a_new_scene_waits_in_the_dark_for_its_shapes() {
        let mut w = Watch::new("a".into(), ViewerLang::ZhTw);
        assert_eq!(w.tick(0.1, 3.0, &Leave::Button, false), Beat::Rest);
        assert_eq!(w.tick(0.15, 3.0, &Leave::Button, false), Beat::Swap);
        assert_eq!(w.tick(0.1, 3.0, &Leave::Button, false), Beat::Rest);
        assert_eq!((w.tick(0.1, 3.0, &Leave::Button, true), w.dark), (Beat::Enter, 1.0));
        w.enter(0.0, None);
        assert_eq!(w.tick(0.1, 3.0, &Leave::Button, false), Beat::Begin);
        assert!((w.dark - 0.5).abs() < 1e-9 && !w.still());
        w.phase = Phase::Load;
        assert_eq!(w.tick(LOAD_MAX + 1.0, 3.0, &Leave::Button, false), Beat::Enter, "算太久就不等了");
    }

    #[test]
    fn a_question_waits_and_a_timed_step_does_not() {
        let mut w = Watch::new("a".into(), ViewerLang::ZhTw);
        w.enter(0.0, None);
        assert_eq!(w.tick(0.1, 1.0, &Leave::Auto, false), Beat::Begin);
        assert_eq!(w.tick(0.1, 1.0, &Leave::Auto, false), Beat::Rest);
        assert!(!w.still(), "還在計時");
        assert_eq!(w.tick(1.0, 1.0, &Leave::Auto, false), Beat::Next, "沒按自動播放也會換");
        w.auto = true;
        w.enter(0.0, None);
        let ask = Leave::Choices(Vec::new());
        assert_eq!(w.tick(0.1, 1.0, &ask, false), Beat::Begin);
        assert_eq!(w.tick(9.0, 1.0, &ask, false), Beat::Rest);
        assert!(w.auto && w.still(), "選了之後繼續自動播放");
    }
}
