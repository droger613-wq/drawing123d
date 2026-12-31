// 內建聲音的波形：和 crates/sound 的 Rust 測試讀同一份結果。
// 有意改動聲音時加 --write 重寫結果，再跑 Rust 測試。
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { build } from 'esbuild';

async function load(file) {
  const { outputFiles } = await build({
    entryPoints: [new URL(`../src/${file}`, import.meta.url).pathname], bundle: true, format: 'esm', write: false,
  });
  return import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].text).toString('base64')}`);
}
const { NAMES, render } = await load('synth.js');
const FILE = new URL('../../../crates/sound/tests/expected.json', import.meta.url);
if (process.argv.includes('--write')) {
  const out = {};
  for (const name of NAMES) {
    const wave = render(name);
    const at = Array.from({ length: 24 }, (_, i) => Math.floor(((i + 0.37) * wave.length) / 24));
    out[name] = { size: wave.length, points: at.map((i) => [i, Number(wave[i].toFixed(7))]) };
  }
  writeFileSync(FILE, `${JSON.stringify(out)}\n`);
}
const want = JSON.parse(readFileSync(FILE, 'utf8'));
assert.deepEqual(Object.keys(want), NAMES);
for (const name of NAMES) {
  const wave = render(name);
  assert.equal(wave.length, want[name].size, name);
  for (const [i, v] of want[name].points) assert.ok(Math.abs(wave[i] - v) < 1e-6, `${name} 第 ${i} 點`);
  const peak = wave.reduce((a, v) => Math.max(a, Math.abs(v)), 0);
  const jump = Math.abs(wave[0] - wave[wave.length - 1]);
  const clipped = wave.filter((v) => Math.abs(v) >= 1).length;
  console.log(name, `${(wave.length / 22050).toFixed(2)}s`, `peak ${peak.toFixed(2)}`, `頭尾差 ${jump.toFixed(3)}`, clipped ? `破音 ${clipped}` : '');
}
console.log('內建聲音：通過');

// 沒有解說的檔案不帶自己的聲音，仍要播得出內建的
globalThis.window = globalThis.document = { addEventListener() {} };
const { Speaker } = await load('sound.js');
for (const own of [undefined, null, () => null]) {
  const speaker = new Speaker(own);
  speaker.context = { createBuffer: (_, length) => ({ length, copyToChannel() {} }) };
  assert.equal(speaker.buffer('coin').length, render('coin').length);
}
console.log('播放內建聲音：通過');
