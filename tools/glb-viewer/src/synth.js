// 內建聲音的配方 → 波形。和 crates/sound/src/synth.rs 是同一個算法，要一起改。
import BOOK from '../../../crates/sound/assets/sounds.json';

export const RATE = 22050;
const ATTACK = 0.004;

export const NAMES = [...Object.keys(BOOK.effects), ...Object.keys(BOOK.music)];

/// 音效或音樂的波形，-1 到 1；沒有這個名稱是 null。
export function render(name) {
  if (Object.hasOwn(BOOK.effects, name)) {
    const notes = BOOK.effects[name];
    return mix(notes, Math.max(...notes.map((n) => n.at + n.secs)));
  }
  if (!Object.hasOwn(BOOK.music, name)) return null;
  const { beat, tracks } = BOOK.music[name];
  const notes = tracks.flatMap((t) => t.keys.flatMap((key, i) => {
    if (!key) return [];
    const pitch = 440 * 2 ** ((key - 69) / 12);
    return [{ wave: t.wave, at: i * beat, secs: t.hold * beat, from: pitch, to: pitch, gain: t.gain }];
  }));
  return mix(notes, Math.max(...tracks.map((t) => t.keys.length)) * beat);
}

/// 超出尾端的部分接回開頭，重複播放時才聽不出接縫。
function mix(notes, secs) {
  const out = new Float64Array(Math.max(Math.round(secs * RATE), 1));
  for (const n of notes) add(out, n);
  return Float32Array.from(out, (v) => Math.min(Math.max(v, -1), 1));
}

function add(out, n) {
  const [first, count] = [Math.round(n.at * RATE), Math.round(n.secs * RATE)];
  let phase = 0;
  let seed = 1;
  let held = 0;
  const WAVES = {
    sine: () => Math.sin(phase * 2 * Math.PI),
    square: () => (phase < 0.5 ? 1 : -1),
    triangle: () => 1 - 4 * Math.abs(phase - 0.5),
    noise: () => held,
  };
  const wave = WAVES[n.wave];
  for (let i = 0; i < count; i++) {
    const t = i / count;
    const loud = Math.min(i / (ATTACK * RATE), 1) * (1 - t) * Math.sqrt(1 - t);
    out[(first + i) % out.length] += wave() * loud * n.gain;
    phase += (n.from * (n.to / n.from) ** t) / RATE;
    if (phase >= 1) {
      phase -= Math.floor(phase);
      // 雜音：每一輪換一個隨機的高度，音高越低越悶
      seed ^= seed << 13;
      seed ^= seed >>> 17;
      seed ^= seed << 5;
      held = (seed >>> 0) / 2147483648 - 1;
    }
  }
}
