// 鍵盤：傳給積木的按鍵，以及第一人稱用 WASD 走。

/// 鍵盤事件 → 積木裡的按鍵名稱；沒有這個鍵時是 undefined。
function keyName(code) {
  const [, letter] = /^(?:Key|Digit|Numpad)([A-Z0-9])$/.exec(code) || [];
  return letter || { NumpadEnter: 'Enter' }[code] || (/^(Space|Enter|Arrow\w+)$/.test(code) ? code : undefined);
}

export class Keys {
  /// `logic()` 是執行中的積木，沒有時是 null；`onSpace` 是這時按了空白鍵。
  constructor({ signal, logic, onSpace }) {
    /// 按著的鍵。
    this.held = new Set();
    const on = (type, f) => window.addEventListener(type, f, { signal });
    on('keyup', (e) => this.held.delete(e.code));
    on('blur', () => this.held.clear());
    on('keydown', (e) => {
      if (e.target !== document.body) return;
      const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
      if (plain) this.held.add(e.code);
      const player = logic();
      if (player) {
        const key = plain && !e.repeat && keyName(e.code);
        if (key) player.key(key);
        if (/^(Space|Arrow)/.test(e.code)) e.preventDefault();
      } else if (e.code === 'Space') {
        e.preventDefault();
        onSpace();
      }
    });
  }

  /// 搖桿的值加上 WASD，長度不超過 1。
  walk([right, up]) {
    const on = (code) => (this.held.has(code) ? 1 : 0);
    const v = [right + on('KeyD') - on('KeyA'), up + on('KeyW') - on('KeyS')];
    return v.map((x) => x / Math.max(Math.hypot(...v), 1));
  }
}
