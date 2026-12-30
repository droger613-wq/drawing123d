// 解說播到哪一步、該不該換下一步；不碰畫面。對應桌面版 `interact/guide_watch.rs`。

/// 播第 `at` 步時模型要停在哪一段動畫：自己有就播；沒有就停在同一個場景前面幾步播完的樣子。
/// `trail` 是走過的步驟。
export function clipFor(steps, trail, at) {
  const own = steps[at].clip;
  if (own != null) return { clip: own, play: true };
  for (let i = trail.length - 1; i >= 0 && steps[trail[i]].scene === steps[at].scene; i--) {
    const { clip } = steps[trail[i]];
    if (clip != null) return { clip, play: false };
  }
  return { clip: null, play: false };
}

/// 每一步的 `leave` 是怎麼往下走，匯出時就算好：沒有＝按「下一步」、`auto`、`mark`、`choice` 或 `end`。
export class GuideRun {
  constructor(steps) {
    this.steps = steps;
    this.auto = false;
    this.start();
  }

  start() {
    this.at = 0;
    /// 走過的步驟，「上一步」照著退
    this.trail = [];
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
    return this.step.leave === 'end';
  }

  /// 停夠久了。
  get over() {
    return this.secs >= this.lead + this.step.secs;
  }

  /// 到第 `to` 步。
  jump(to) {
    this.trail.push(this.at);
    this.at = to;
  }

  /// 清單的下一步；要選或已經結束時回傳 false。
  forward() {
    if (this.last || this.step.leave === 'choice') return false;
    this.jump(this.at + 1);
    return true;
  }

  back() {
    if (!this.trail.length) return false;
    this.at = this.trail.pop();
    return true;
  }

  /// 走一段時間；這一步停夠了、該換下一步就回傳 true。有選項時等人選。
  tick(dt) {
    this.secs += dt;
    const { leave } = this.step;
    if (!(this.auto || leave === 'auto') || !this.over) return false;
    if (this.last) this.auto = false;
    return !this.last && leave !== 'choice';
  }
}
