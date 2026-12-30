// 解說播到哪一步、該不該換下一步；不碰畫面。對應桌面版 `interact/guide_watch.rs`。

/// 播第 `index` 步時模型要停在哪一段動畫：自己有就播；沒有就停在同一個場景前面幾步播完的樣子。
export function clipFor(steps, index) {
  const own = steps[index].clip;
  if (own != null) return { clip: own, play: true };
  for (let i = index - 1; i >= 0 && steps[i].scene === steps[index].scene; i--) {
    if (steps[i].clip != null) return { clip: steps[i].clip, play: false };
  }
  return { clip: null, play: false };
}

export class GuideRun {
  constructor(steps) {
    this.steps = steps;
    this.auto = false;
    this.start();
  }

  start() {
    this.at = 0;
    this.enter(0);
  }

  /// 開始這一步；`lead` 是鏡頭移過來要幾秒，移到了才計時。
  enter(lead) {
    this.lead = lead;
    this.secs = 0;
  }

  get step() {
    return this.steps[this.at];
  }

  get last() {
    return this.at === this.steps.length - 1;
  }

  /// 往前或往後一步；已經到底時回傳 false。
  move(by) {
    const to = this.at + by;
    if (to < 0 || to >= this.steps.length) return false;
    this.at = to;
    return true;
  }

  /// 走一段時間；自動播放而且這一步停夠了就回傳 true。
  tick(dt) {
    this.secs += dt;
    if (!this.auto || this.secs < this.lead + this.step.secs) return false;
    if (this.last) this.auto = false;
    return !this.last;
  }
}
