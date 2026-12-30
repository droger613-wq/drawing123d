// 解說的畫面：下方的說明、選項與上一步、下一步，右上角的語言、聲音、自動播放與結束。
import { GuideRun } from './guide_run.js';
import { GuideSound, audible } from './guide_sound.js';
import { GuideStep } from './guide_step.js';
import { bilingual, say } from './guide_words.js';
import { LABELS } from './labels.js';

/// 步驟再多就只寫數字，不畫點。
const DOTS = 12;
/// 按下後移動超過這麼多像素是在轉畫面，不算點一下。
const CLICK_PX = 6;

function button(parent, id, onClick) {
  const b = document.createElement('button');
  b.type = 'button';
  b.id = `d123-guide-${id}`;
  b.addEventListener('click', () => {
    onClick();
    // 之後的方向鍵、空白鍵是換步驟，不是再按一次
    b.blur();
  });
  parent.append(b);
  return b;
}

function box(parent, id) {
  const el = document.createElement('div');
  el.id = `d123-guide${id}`;
  parent.append(el);
  return el;
}

export class Guide {
  /// `go(scene)` 換場景，換好了呼叫 [`Guide.arrive`]；`stage()` 是畫面上的場景，途中是 null。
  /// `leave()` 結束解說，回到一般的播放畫面。
  constructor({ guide, lang, speaker, host, go, stage, leave }) {
    this.lang = lang === 'zh-TW' ? lang : 'en';
    this.lead = guide.lead;
    this.run = new GuideRun(guide.steps);
    this.sound = audible(guide) ? new GuideSound(speaker, guide) : null;
    Object.assign(this, { go, stage, leave });
    /// 正在解說
    this.on = false;
    this.build(host);
    this.listen(host.querySelector('canvas'));
    window.addEventListener('keydown', (e) => this.key(e));
  }

  get labels() {
    return LABELS[this.lang];
  }

  /// 按住就把鏡頭交給看的人；只點一下而且點到標示的零件時換下一步。
  listen(canvas) {
    let down = null;
    canvas.addEventListener('pointerdown', (e) => {
      if (!this.on) return;
      // 兩指縮放不算點一下
      down = e.isPrimary ? e : null;
      this.stage()?.tour?.letGo();
    });
    canvas.addEventListener('pointerup', (e) => {
      const from = down;
      down = null;
      if (!from || from.pointerId !== e.pointerId || Math.hypot(e.clientX - from.clientX, e.clientY - from.clientY) > CLICK_PX) return;
      this.tap(e);
    });
  }

  tap(e) {
    if (this.on && this.run.step.leave === 'mark' && this.stage()?.tour?.hit(e)) this.forward();
  }

  build(host) {
    this.root = box(host, '');
    this.text = document.createElement('p');
    this.text.setAttribute('aria-live', 'polite');
    this.root.append(this.text);
    this.choices = box(this.root, '-choices');
    const row = box(this.root, '-row');
    this.count = box(row, '-count');
    this.back = button(row, 'back', () => this.backward());
    this.hint = box(row, '-hint');
    this.next = button(row, 'next', () => (this.run.last ? this.open() : this.forward()));
    this.top = box(host, '-top');
    this.swap = button(this.top, 'lang', () => this.setLang(this.lang === 'en' ? 'zh-TW' : 'en'));
    this.voice = button(this.top, 'sound', () => {
      this.sound.mute(!this.sound.muted);
      this.caption();
    });
    this.voice.hidden = !this.sound;
    this.auto = button(this.top, 'auto', () => this.setAuto(!this.run.auto));
    this.close = button(this.top, 'close', () => this.end());
    this.swap.hidden = !bilingual(this.run.steps);
    this.root.hidden = this.top.hidden = true;
  }

  /// 換上解說的畫面，停在第一步；場景由呼叫端換。
  begin() {
    this.on = true;
    document.body.dataset.guide = '1';
    this.root.hidden = this.top.hidden = false;
    this.run.start();
    this.sound?.begin();
    this.caption();
  }

  /// 從第一步開始。
  open() {
    this.begin();
    this.show();
  }

  end() {
    if (!this.on) return;
    this.on = false;
    this.run.auto = false;
    this.sound?.end();
    delete document.body.dataset.guide;
    this.root.hidden = this.top.hidden = true;
    this.leave();
  }

  forward() {
    if (this.run.forward()) this.show();
  }

  backward() {
    if (this.run.back()) this.show();
  }

  /// 選了去第 `to` 步；`null` 是看完了。
  choose(to) {
    if (to === null) return this.end();
    this.run.jump(to);
    this.show();
  }

  setLang(lang) {
    this.lang = lang;
    this.caption();
    if (this.arrived) this.sound?.say(this.run.step, lang);
  }

  setAuto(on) {
    // 看完了再按自動播放，就從頭開始
    const again = on && this.run.last && this.run.over;
    this.run.auto = on;
    if (again) this.open();
    else this.caption();
  }

  /// 這一步的鏡頭已經到位。
  get arrived() {
    return !!this.stage() && this.run.secs >= this.run.lead;
  }

  show() {
    this.sound?.hush();
    this.caption();
    const { step } = this.run;
    const stage = this.stage();
    if (stage?.index === step.scene) this.play(stage, step.view ? this.lead : 0);
    else {
      this.run.enter(0);
      this.go(step.scene);
    }
  }

  /// 換到這一步的場景了。
  arrive(stage) {
    this.play(stage, 0);
  }

  play(stage, lead) {
    this.run.enter(lead);
    // 先收掉上一步標示的零件，材質才會是原來的
    stage.setTour(null);
    stage.setTour(new GuideStep(stage, this.run, lead, () => this.forward()));
  }

  caption() {
    const { run, labels: L } = this;
    const total = run.steps.length;
    const { leave } = run.step;
    this.text.textContent = say(run.step, this.lang);
    this.text.hidden = this.text.textContent === '';
    this.root.lang = this.lang;
    this.choices.replaceChildren();
    this.choices.hidden = leave !== 'choice';
    (run.step.choices ?? []).forEach((c, i) => {
      button(this.choices, `choice-${i}`, () => this.choose(c.to)).textContent = say(c, this.lang);
    });
    this.count.replaceChildren();
    this.count.setAttribute('aria-label', `${run.at + 1} / ${total}`);
    if (total > DOTS) this.count.textContent = `${run.at + 1} / ${total}`;
    else for (let i = 0; i < total; i++) this.count.append(Object.assign(document.createElement('i'), { className: i === run.at ? 'on' : '' }));
    this.back.hidden = run.trail.length === 0;
    this.back.textContent = L.back;
    this.next.hidden = leave === 'choice' || leave === 'mark';
    this.next.textContent = run.last ? L.again : L.next;
    this.hint.hidden = leave !== 'mark';
    this.hint.textContent = L.tapMark;
    this.swap.textContent = L.otherLang;
    this.voice.textContent = L.sound;
    this.voice.setAttribute('aria-pressed', String(!this.sound?.muted));
    this.auto.textContent = L.auto;
    this.close.textContent = L.endGuide;
    this.auto.setAttribute('aria-pressed', String(run.auto));
  }

  tick(dt) {
    if (!this.on) return;
    const was = this.run.auto;
    if (this.run.tick(dt)) return this.forward();
    if (this.arrived) this.sound?.say(this.run.step, this.lang);
    if (was !== this.run.auto) this.caption();
  }

  key(e) {
    if (!this.on || e.ctrlKey || e.metaKey || e.altKey || e.target !== document.body) return;
    const act = { ArrowRight: () => this.forward(), ArrowLeft: () => this.backward(), Space: () => this.setAuto(!this.run.auto), Escape: () => this.end() }[e.code];
    if (!act) return;
    e.preventDefault();
    act();
  }
}
