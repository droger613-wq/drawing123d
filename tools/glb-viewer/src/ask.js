// 積木問使用者的框：一個問題、一個欄位與「確定」。不用 window.prompt，它會停住整個畫面，內嵌的網頁也常被擋。

export class AskBox {
  constructor(label, onAnswer, signal) {
    this.onAnswer = onAnswer;
    this.id = null;
    this.root = document.createElement('div');
    this.root.id = 'd123-ask';
    this.root.hidden = true;
    this.text = document.createElement('label');
    this.text.htmlFor = 'd123-answer';
    this.field = document.createElement('input');
    this.field.id = 'd123-answer';
    this.field.autocomplete = 'off';
    const ok = document.createElement('button');
    ok.type = 'button';
    ok.textContent = label;
    ok.addEventListener('click', () => this.send());
    this.field.addEventListener('keydown', (e) => {
      // 輸入法選字時的 Enter 不是送出
      if (e.key === 'Enter' && !e.isComposing) this.send();
    });
    const row = document.createElement('div');
    row.append(this.field, ok);
    this.root.append(this.text, row);
    document.body.append(this.root);
    signal.addEventListener('abort', () => this.root.remove());
  }

  /// 每一幀都會呼叫，換了問題才更新。
  show(ask) {
    const id = ask ? ask.id : null;
    if (id === this.id) return;
    this.id = id;
    this.root.hidden = !ask;
    if (!ask) {
      this.field.blur();
      return;
    }
    this.text.textContent = ask.text;
    this.field.value = '';
    this.field.focus();
  }

  send() {
    if (this.id !== null) this.onAnswer(this.id, this.field.value);
  }
}
