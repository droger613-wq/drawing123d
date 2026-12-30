// 解說的旁白與配樂。走 `sound.js` 的同一個播放器：旁白用音效那一條，配樂用音樂那一條。
//
// 瀏覽器要使用者碰過畫面才出聲；在那之前開始的聲音會停在開頭，碰了才從頭播。
import { unpack } from './adpcm.js';
import { decode } from './embedded.js';

/// 只解開用到的；`null` 是交給內建的聲音。
export const waves = ({ sounds = [] }) => (name) => (typeof name === 'number' ? unpack(decode(sounds[name])) : null);

export const audible = ({ steps, music }) => !!music || steps.some((s) => voiceOf(s, 'en') !== null);

/// 照語言挑旁白；那一種沒有就用另一種。
export function voiceOf(step, lang) {
  const [own, other] = lang === 'en' ? [step.voice_en, step.voice] : [step.voice, step.voice_en];
  return own ?? other ?? null;
}

export class GuideSound {
  constructor(speaker, { music }) {
    this.speaker = speaker;
    this.music = music;
    this.muted = false;
    /// 正在說的旁白
    this.said = null;
  }

  begin() {
    if (!this.speaker.open()) return;
    this.speaker.reset();
    this.said = null;
    this.level();
    if (this.music) this.speaker.start('music', this.music.sound);
  }

  level() {
    this.speaker.volume('sound', this.muted ? 0 : 1);
    this.speaker.volume('music', this.muted ? 0 : (this.music?.volume ?? 1));
  }

  mute(on) {
    this.muted = on;
    if (this.speaker.open()) this.level();
  }

  /// 說這一步的旁白；換語言時同一段不重說。
  say(step, lang) {
    const voice = voiceOf(step, lang);
    if (voice === this.said || !this.speaker.open()) return;
    this.hush();
    this.said = voice;
    if (voice !== null) this.speaker.start('sound', voice);
  }

  hush() {
    if (this.said !== null) this.speaker.silence('sound');
    this.said = null;
  }

  end() {
    this.said = null;
    this.speaker.reset();
  }
}
