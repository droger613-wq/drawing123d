//! 播到哪一步、該不該換下一步；不碰畫面。匯出的 HTML 是 `guide_run.js`，兩邊相同。

use super::script::{Leave, Step};

#[derive(Default)]
pub(super) struct Run {
    pub(super) at: usize,
    /// 走過的步驟，「上一步」照著退。
    pub(super) trail: Vec<usize>,
    pub(super) auto: bool,
    /// 鏡頭移過來要幾秒，移到了才計時。
    pub(super) lead: f32,
    pub(super) secs: f32,
}

impl Run {
    pub(super) fn enter(&mut self, lead: f32) {
        (self.lead, self.secs) = (lead, 0.0);
    }

    /// 停夠久了。
    pub(super) fn over(&self, step: &Step) -> bool {
        self.secs >= self.lead + step.secs
    }

    pub(super) fn jump(&mut self, to: usize) {
        self.trail.push(self.at);
        self.at = to;
    }

    pub(super) fn forward(&mut self, steps: &[Step]) -> bool {
        if matches!(steps[self.at].leave, Leave::End | Leave::Choice) {
            return false;
        }
        self.jump(self.at + 1);
        true
    }

    pub(super) fn back(&mut self) -> bool {
        let Some(at) = self.trail.pop() else { return false };
        self.at = at;
        true
    }

    /// 走一段時間；該換下一步時回傳 `true`。有選項時等人選。
    pub(super) fn tick(&mut self, dt: f32, steps: &[Step]) -> bool {
        self.secs += dt;
        let step = &steps[self.at];
        if !(self.auto || step.leave == Leave::Auto) || !self.over(step) {
            return false;
        }
        if step.leave == Leave::End {
            self.auto = false;
        }
        !matches!(step.leave, Leave::End | Leave::Choice)
    }

    /// 這一步的動畫與要不要播；沒有就停在同一個場景前面幾步播完的樣子。
    pub(super) fn clip<'a>(&self, steps: &'a [Step]) -> (Option<&'a str>, bool) {
        let now = &steps[self.at];
        if let Some(clip) = &now.clip {
            return (Some(clip), true);
        }
        let here = self.trail.iter().rev().map(|i| &steps[*i]).take_while(|s| s.scene == now.scene);
        (here.filter_map(|s| s.clip.as_deref()).next(), false)
    }
}
