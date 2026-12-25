// 互動積木的執行：和 crates/logic-run 的 Rust 測試讀同一份案例，確認瀏覽器與桌面結果相同。
// 有意改動行為時加 --write 重寫結果，看過差異再跑 Rust 測試。
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { createRuntime } from '../../../crates/logic-run/assets/runtime.js';

const FILE = new URL('../../../crates/logic-run/tests/cases.json', import.meta.url);
const cases = JSON.parse(readFileSync(FILE, 'utf8'));
const write = process.argv.includes('--write');
const round = (v) => JSON.parse(JSON.stringify(v, (_, x) => (typeof x === 'number' ? Math.round(x * 1e6) / 1e6 : x)));

for (const c of cases) {
  const runtime = createRuntime({ ...c.setup, code: c.setup.code.join('\n') });
  for (const [i, s] of c.steps.entries()) {
    let out;
    for (let n = 0; n < (s.repeat ?? 1); n++) out = round(runtime.step({ dt: 0, ...s.input, first: i === 0 && n === 0 }));
    if (write) s.want = Object.fromEntries(Object.keys(s.want).map((k) => [k, out[k]]));
    for (const [k, want] of Object.entries(s.want)) assert.deepEqual(out[k], want, `${c.name} 第 ${i} 步 ${k}`);
  }
}
if (write) writeFileSync(FILE, `${JSON.stringify(cases, null, 1)}\n`);
console.log(`積木執行：${cases.length} 個案例通過`);
