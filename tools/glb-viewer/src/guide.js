// 解說的畫面：下方的說明與上一步、下一步，右上角的自動播放與結束。
import { GuideRun } from './guide_run.js';
import { GuideStep } from './guide_step.js';

/// 步驟再多就只寫數字，不畫點。
const DOTS = 12;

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
  constructor({ guide, labels, host, go, stage, leave }) {
    this.labels = labels;
    this.lead = guide.lead;
    this.run = new GuideRun(guide.steps);
    Object.assign(this, { go, stage, leave });
    /// 正在解說
    this.on = false;
    this.build(host);
    host.querySelector('canvas').addEventListener('pointerdown', () => this.on && this.stage()?.tour?.letGo());
    window.addEventListener('keydown', (e) => this.key(e));
  }

  build(host) {
    const L = this.labels;
    this.root = box(host, '');
    this.text = document.createElement('p');
    this.text.setAttribute('aria-live', 'polite');
    this.root.append(this.text);
    const row = box(this.root, '-row');
    this.count = box(row, '-count');
    this.back = button(row, 'back', () => this.move(-1));
    this.next = button(row, 'next', () => (this.run.last ? this.open() : this.move(1)));
    this.top = box(host, '-top');
    this.auto = button(this.top, 'auto', () => this.setAuto(!this.run.auto));
    this.close = button(this.top, 'close', () => this.end());
    this.back.textContent = L.back;
    this.auto.textContent = L.auto;
    this.close.textContent = L.endGuide;
    this.root.hidden = this.top.hidden = true;
  }

  /// 換上解說的畫面，停在第一步；場景由呼叫端換。
  begin() {
    this.on = true;
    document.body.dataset.guide = '1';
    this.root.hidden = this.top.hidden = false;
    this.run.start();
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
    delete document.body.dataset.guide;
    this.root.hidden = this.top.hidden = true;
    this.leave();
  }

  move(by) {
    if (this.run.move(by)) this.show();
  }

  setAuto(on) {
    // 看完了再按自動播放，就從頭開始
    const again = on && this.run.last && this.run.secs >= this.run.lead + this.run.step.secs;
    this.run.auto = on;
    if (again) this.open();
    else this.caption();
  }

  show() {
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
    stage.setTour(new GuideStep(stage, this.run.steps, this.run.at, lead));
  }

  caption() {
    const { run, labels: L } = this;
    const total = run.steps.length;
    this.text.textContent = run.step.text;
    this.text.hidden = run.step.text === '';
    this.count.replaceChildren();
    this.count.setAttribute('aria-label', `${run.at + 1} / ${total}`);
    if (total > DOTS) this.count.textContent = `${run.at + 1} / ${total}`;
    else for (let i = 0; i < total; i++) this.count.append(Object.assign(document.createElement('i'), { className: i === run.at ? 'on' : '' }));
    this.back.hidden = run.at === 0;
    this.next.textContent = run.last ? L.again : L.next;
    this.auto.setAttribute('aria-pressed', String(run.auto));
  }

  tick(dt) {
    if (!this.on) return;
    const was = this.run.auto;
    if (this.run.tick(dt)) this.move(1);
    else if (was !== this.run.auto) this.caption();
  }

  key(e) {
    if (!this.on || e.ctrlKey || e.metaKey || e.altKey || e.target !== document.body) return;
    const act = { ArrowRight: () => this.move(1), ArrowLeft: () => this.move(-1), Space: () => this.setAuto(!this.run.auto), Escape: () => this.end() }[e.code];
    if (!act) return;
    e.preventDefault();
    act();
  }
}
