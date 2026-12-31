// 下方的播放列：選段落、播放、時間軸。
import { AnimationMixer, Box3, LoopOnce, LoopRepeat } from 'three';
import { isAct } from './acts.js';

/// 段落選單裡「自由拖動」的值。
const FREE = 'free';
const $ = (id) => document.getElementById(id);
const fmt = (t) => (Math.round(t * 100) / 100).toFixed(2);

function loopDefault(clip) {
  const mode = clip.userData.d123_loop_mode;
  return mode === 'loop' || mode === 'ping_pong';
}

export class ClipBar {
  /// `metas` 依段落順序；GLTFLoader 不帶 animation.extras，所以另外給。
  /// `optional` 為真時，沒有段落就整列收起來。
  /// `onPick(i)` 是使用者選了段落，`i` 是 null 時選的是「自由拖動」。
  constructor({ labels, gltf, metas, optional, signal, onPick }) {
    this.labels = labels;
    this.root = gltf.scene;
    this.clips = (gltf.animations || []).filter((c) => !isAct(c));
    this.clips.forEach((c, i) => {
      c.userData = metas?.[i] || {};
    });
    this.mixer = new AnimationMixer(this.root);
    this.mixer.addEventListener('finished', () => {
      this.setPlaying(false);
      this.sync();
    });
    this.action = null;
    [this.select, this.playBtn, this.replayBtn] = [$('d123-clip'), $('d123-play'), $('d123-replay')];
    [this.loopBox, this.slider, this.time] = [$('d123-loop'), $('d123-time'), $('d123-time-label')];
    this.saveRest();
    this.fill(optional);
    this.listen(signal, onPick);
  }

  /// 停在上一段的播放列回到可以用的樣子，再列出段落。
  fill(optional) {
    const none = this.first < 0;
    this.hide(none && optional);
    for (const el of [this.select, ...this.controls]) el.disabled = none;
    this.select.innerHTML = '';
    if (none) this.option(this.labels.none);
    this.clips.forEach((c, i) => {
      if (!c.userData.d123_logic_only) this.option(c.name || `#${i + 1}`, String(i));
    });
  }

  /// 第一個列在選單的段落；沒有時是 -1。
  get first() {
    return this.clips.findIndex((c) => !c.userData.d123_logic_only);
  }

  option(text, value) {
    const opt = document.createElement('option');
    if (value !== undefined) opt.value = value;
    opt.textContent = text;
    this.select.append(opt);
    return opt;
  }

  get controls() {
    return [this.playBtn, this.replayBtn, this.loopBox, this.slider];
  }

  hide(on) {
    for (const el of document.querySelectorAll('#d123-bar .d123-anim')) el.hidden = on;
  }

  /// 選單最前面加上不播段落的那一項；沒有可選的段落時整列收起來。
  addFree(label) {
    if (this.first < 0) {
      this.hide(true);
      return;
    }
    this.select.prepend(this.option(label, FREE));
    this.select.value = FREE;
  }

  listen(signal, onPick) {
    const on = (el, type, f) => el.addEventListener(type, f, { signal });
    on(this.select, 'change', () => onPick(this.select.value === FREE ? null : Number(this.select.value)));
    on(this.playBtn, 'click', () => (this.playBtn.dataset.playing === '1' ? this.pause() : this.play()));
    on(this.replayBtn, 'click', () => {
      if (!this.action) return;
      this.action.reset();
      this.play();
    });
    on(this.loopBox, 'change', () => this.applyLoop());
    on(this.slider, 'input', () => {
      this.pause();
      this.setTime(Number(this.slider.value));
    });
  }

  saveRest() {
    this.rest = [];
    this.root.traverse((o) => {
      this.rest.push([o, o.position.clone(), o.quaternion.clone(), o.scale.clone()]);
    });
  }

  /// 換段前把上一段控制過的節點還原成靜止姿態。
  restoreRest() {
    for (const [o, p, q, s] of this.rest) {
      o.position.copy(p);
      o.quaternion.copy(q);
      o.scale.copy(s);
    }
  }

  /// 所有段落播放過程中的範圍。
  bounds() {
    const box = new Box3().setFromObject(this.root);
    for (const clip of this.clips) {
      const a = this.mixer.clipAction(clip);
      a.reset();
      a.play();
      a.paused = true;
      for (let k = 0; k <= 16; k++) {
        a.time = (clip.duration * k) / 16;
        this.mixer.update(0);
        this.root.updateMatrixWorld(true);
        box.union(new Box3().setFromObject(this.root));
      }
      a.stop();
      this.restoreRest();
    }
    return box;
  }

  duration() {
    return this.action ? this.action.getClip().duration : 0;
  }

  applyLoop() {
    const a = this.action;
    if (!a) return;
    const loop = this.loopBox.checked;
    a.setLoop(loop ? LoopRepeat : LoopOnce, loop ? Infinity : 1);
    a.clampWhenFinished = !loop;
  }

  setPlaying(on) {
    this.playBtn.textContent = on ? this.labels.pause : this.labels.play;
    this.playBtn.dataset.playing = on ? '1' : '0';
  }

  /// 換到第 `i` 段；沒有這一段時停在靜止姿態。
  pick(i) {
    if (this.action) {
      this.action.stop();
      this.mixer.uncacheAction(this.action.getClip());
    }
    this.restoreRest();
    this.action = null;
    const clip = this.clips[i];
    if (!clip) {
      this.slider.max = '0';
      this.setPlaying(false);
      this.sync();
      return;
    }
    const a = this.mixer.clipAction(clip);
    this.action = a;
    this.loopBox.checked = loopDefault(clip);
    this.applyLoop();
    a.reset();
    a.play();
    a.paused = true;
    this.mixer.update(0);
    this.slider.max = String(clip.duration);
    this.slider.step = String(Math.max(clip.duration / 1000, 0.001));
    this.setPlaying(false);
    this.sync();
  }

  /// 解說用：換到第 `i` 段，停在開頭或結尾，只播一次；`i` 是 null 時停在靜止姿態。
  cue(i, end) {
    this.pick(i);
    this.loopBox.checked = false;
    this.applyLoop();
    if (end) this.setTime(this.duration());
  }

  setTime(t) {
    const a = this.action;
    if (!a) return;
    if (!a.isRunning() && !a.paused) a.play();
    a.enabled = true;
    a.time = Math.min(Math.max(t, 0), this.duration());
    this.mixer.update(0);
    this.sync();
  }

  play() {
    const a = this.action;
    if (!a) return;
    // 單次播放停在終點時，再按播放就從頭開始
    if (!this.loopBox.checked && a.time >= this.duration() - 1e-6) a.reset();
    a.enabled = true;
    a.paused = false;
    if (!a.isRunning()) a.play();
    this.setPlaying(true);
  }

  pause() {
    if (this.action) this.action.paused = true;
    this.setPlaying(false);
  }

  sync() {
    const d = this.duration();
    const t = this.action ? Math.min(this.action.time, d) : 0;
    this.slider.value = String(t);
    this.time.textContent = `${fmt(t)} / ${fmt(d)} s`;
  }

  tick(dt) {
    if (!this.action || this.action.paused) return;
    this.mixer.update(dt);
    this.sync();
  }
}
