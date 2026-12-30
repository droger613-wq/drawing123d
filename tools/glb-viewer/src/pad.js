// 畫面上的虛擬搖桿（左下）與按鈕（右下）；手指與滑鼠都能用。
// 各自接手指，另一隻手同時可以轉視角或按別的。

const REACH = 42;

export class Stick {
  constructor(host, signal) {
    this.value = [0, 0];
    this.id = null;
    this.root = document.createElement('div');
    this.root.id = 'd123-stick';
    this.root.hidden = true;
    this.knob = document.createElement('div');
    this.root.append(this.knob);
    host.append(this.root);
    const on = (type, f) => this.root.addEventListener(type, f);
    on('pointerdown', (e) => {
      if (this.id !== null || e.button !== 0) return;
      e.preventDefault();
      this.id = e.pointerId;
      this.root.setPointerCapture(e.pointerId);
      this.move(e);
    });
    on('pointermove', (e) => e.pointerId === this.id && this.move(e));
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) on(type, (e) => e.pointerId === this.id && this.release());
    // 長按不要跳出選單
    on('contextmenu', (e) => e.preventDefault());
    window.addEventListener('blur', () => this.release(), { signal });
    signal.addEventListener('abort', () => this.root.remove());
  }

  show(on) {
    if (this.root.hidden === !on) return;
    this.root.hidden = !on;
    this.release();
  }

  /// [右, 上]，各 -1 到 1；斜推時長度不超過 1。
  move(e) {
    const box = this.root.getBoundingClientRect();
    const [x, y] = [e.clientX - box.left - box.width / 2, e.clientY - box.top - box.height / 2];
    const by = 1 / Math.max(Math.hypot(x, y), REACH);
    this.set([x * by, -y * by]);
  }

  release() {
    this.id = null;
    this.set([0, 0]);
  }

  set(value) {
    this.value = value;
    this.knob.style.transform = `translate(${value[0] * REACH}px, ${-value[1] * REACH}px)`;
  }
}

/// 按下就算，不等放開。
export class Buttons {
  constructor(host, names, onPress, signal) {
    this.root = document.createElement('div');
    this.root.id = 'd123-buttons';
    this.root.hidden = true;
    for (const name of names) {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = name;
      b.addEventListener('pointerdown', (e) => {
        if (e.button !== 0) return;
        // 不搶走焦點，鍵盤的空白鍵才不會又按一次
        e.preventDefault();
        onPress(name);
      });
      // 用鍵盤或輔助工具按的沒有 pointerdown
      b.addEventListener('click', (e) => e.detail === 0 && onPress(name));
      b.addEventListener('contextmenu', (e) => e.preventDefault());
      this.root.append(b);
    }
    host.append(this.root);
    signal.addEventListener('abort', () => this.root.remove());
  }

  show(on) {
    this.root.hidden = !on;
  }
}
