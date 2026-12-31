// 播放積木要的聲音。瀏覽器要使用者先碰一下畫面才肯出聲，所以碰之前的音效不播，
// 音樂則等碰了之後從頭開始。
import { RATE, render } from './synth.js';

const FADE = 0.02;
const MAX_VOICES = 24;
/// 各瀏覽器認可的「碰了畫面」不同，都聽。
const TOUCHES = ['pointerdown', 'pointerup', 'touchend', 'click', 'keydown'];

export class Speaker {
  /// `own(name)` 是檔案自己帶的聲音，不是就回 null，改找內建的；檔案沒有帶聲音時不用給。
  constructor(own) {
    this.own = own ?? (() => null);
    this.buffers = new Map();
    this.touched = false;
    for (const type of TOUCHES) window.addEventListener(type, () => this.wake(), { capture: true, passive: true });
    // 切到別的分頁或鎖螢幕時安靜
    document.addEventListener('visibilitychange', () => (document.hidden ? this.context?.suspend() : this.wake(false)));
  }

  wake(touch = true) {
    this.touched ||= touch;
    if (this.touched && this.context && this.context.state !== 'running') this.context.resume().catch(() => {});
  }

  /// 不支援聲音的瀏覽器回 false，其他內容照常。
  open() {
    if (this.context) return true;
    if (!window.AudioContext) return false;
    this.context = new AudioContext();
    this.buses = { sound: this.bus(1), music: this.bus(1) };
    this.wake(false);
    return true;
  }

  bus(volume) {
    const gain = this.context.createGain();
    gain.gain.value = volume;
    gain.connect(this.context.destination);
    return { gain, volume, voices: [] };
  }

  run(orders) {
    if (!orders.length || !this.open()) return;
    for (const o of orders) {
      if (o.do === 'play') {
        if (this.touched || this.context.state === 'running') this.start('sound', o.sound);
      }
      else if (o.do === 'music') {
        this.silence('music');
        this.start('music', o.sound);
      } else {
        for (const kind of o.what === 'all' ? ['sound', 'music'] : [o.what]) {
          if (o.do === 'stop') this.silence(kind);
          else this.volume(kind, o.percent / 100);
        }
      }
    }
  }

  volume(kind, v) {
    this.buses[kind].gain.gain.value = this.buses[kind].volume = v;
  }

  start(kind, name) {
    const buffer = this.buffer(name);
    if (!buffer) return;
    const { gain, voices } = this.buses[kind];
    const node = this.context.createBufferSource();
    node.buffer = buffer;
    node.loop = kind === 'music';
    node.connect(gain);
    node.addEventListener('ended', () => {
      const i = voices.indexOf(node);
      if (i >= 0) voices.splice(i, 1);
    });
    voices.push(node);
    if (voices.length > MAX_VOICES) voices.shift().stop();
    node.start();
  }

  /// 漸弱後停止，才不會有爆音；之後的聲音走新的一條。
  silence(kind) {
    const { gain, volume, voices } = this.buses[kind];
    if (!voices.length) return;
    const now = this.context.currentTime;
    gain.gain.setTargetAtTime(0, now, FADE / 4);
    for (const node of voices.slice()) node.stop(now + FADE);
    setTimeout(() => gain.disconnect(), 1000);
    this.buses[kind] = this.bus(volume);
  }

  buffer(name) {
    if (!this.buffers.has(name)) {
      const wave = this.own(name) ?? render(name);
      const buffer = wave && this.context.createBuffer(1, wave.length, RATE);
      buffer?.copyToChannel(wave, 0);
      this.buffers.set(name, buffer);
    }
    return this.buffers.get(name);
  }

  /// 停止試玩或重新開始：全部安靜，音量回到原來。
  reset() {
    if (!this.context) return;
    for (const kind of ['sound', 'music']) {
      this.silence(kind);
      this.volume(kind, 1);
    }
  }
}
