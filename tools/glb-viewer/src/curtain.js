// 換場景時蓋在 3D 畫面上的黑幕。

export class Curtain {
  constructor(host) {
    this.root = document.createElement('div');
    this.root.id = 'd123-curtain';
    this.root.hidden = true;
    host.append(this.root);
  }

  async close(secs) {
    this.root.hidden = false;
    await this.fade(1, secs);
  }

  async open(secs) {
    await this.fade(0, secs);
    this.root.hidden = true;
  }

  fade(to, secs) {
    this.root.style.transition = `opacity ${secs}s linear`;
    // 先讓瀏覽器排版一次，剛顯示出來的才會有漸變
    void this.root.offsetWidth;
    this.root.style.opacity = String(to);
    return new Promise((done) => setTimeout(done, secs * 1000));
  }
}
