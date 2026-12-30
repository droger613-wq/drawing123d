// 旁白與配樂：解壓縮和 crates/voice 的 Rust 測試讀同一份結果；播放用假的播放器走一遍。
// 有意改動格式時加 --write 重寫結果，再跑 Rust 測試。
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { unpack } from '../src/adpcm.js';
import { GuideSound, audible, voiceOf, waves } from '../src/guide_sound.js';

const FILE = new URL('../../../crates/voice/tests/expected.json', import.meta.url);
if (process.argv.includes('--write')) {
  let seed = 7;
  const next = () => (seed = (seed * 48271) % 2147483647) & 255;
  const packed = Array.from({ length: 160 }, next);
  writeFileSync(FILE, `${JSON.stringify({ packed, wave: Array.from(unpack(packed), (v) => v * 32768) })}\n`);
}
const { packed, wave } = JSON.parse(readFileSync(FILE, 'utf8'));
assert.deepEqual(Array.from(unpack(packed), (v) => v * 32768), wave);

const steps = [{ voice: 0, voice_en: 1 }, { voice: 0 }, {}];
assert.deepEqual(steps.map((s) => [voiceOf(s, 'zh-TW'), voiceOf(s, 'en')]), [[0, 1], [0, 0], [null, null]]);
assert.ok(audible({ steps }) && audible({ steps: [], music: { sound: 'calm', volume: 1 } }) && !audible({ steps: [{}] }));
assert.equal(waves({ sounds: ['AAAA'] })(0).length, 6);
assert.equal(waves({})('calm'), null, '內建的音樂');

const log = [];
const speaker = { open: () => true, reset: () => log.push('reset'), volume: (k, v) => log.push([k, v]), start: (k, n) => log.push([k, 'start', n]), silence: (k) => log.push([k, 'stop']) };
const heard = () => log.splice(0);
const sound = new GuideSound(speaker, { music: { sound: 'calm', volume: 0.3 } });
sound.begin();
assert.deepEqual(heard(), ['reset', ['sound', 1], ['music', 0.3], ['music', 'start', 'calm']]);
sound.say(steps[0], 'zh-TW');
sound.say(steps[0], 'zh-TW');
assert.deepEqual(heard(), [['sound', 'start', 0]], '同一段不重說');
sound.say(steps[0], 'en');
assert.deepEqual(heard(), [['sound', 'stop'], ['sound', 'start', 1]]);
sound.hush();
sound.say(steps[2], 'en');
sound.mute(true);
assert.deepEqual(heard(), [['sound', 'stop'], ['sound', 0], ['music', 0]]);
sound.end();
assert.deepEqual(heard(), ['reset']);
console.log('旁白與配樂：通過');
