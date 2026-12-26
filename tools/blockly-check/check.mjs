// 確認範例檔在真 Blockly 開啟再存回後內容不變，並實際執行 logic-ast 產生的 JavaScript。
// Rust 端用同一批檔案：crates/logic-ast/tests/samples。
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { createRuntime } from '../../crates/logic-run/assets/runtime.js';
import { BLOCKS, Blockly, SAMPLES, reload } from './lib.mjs';

const read = (name) => readFileSync(new URL(name, SAMPLES), 'utf8');

// 內建積木的欄位與輸入要和我們的定義一致
for (const b of BLOCKS.filter((b) => b.d123.builtin)) {
  const w = new Blockly.Workspace();
  const real = w.newBlock(b.type);
  const names = real.inputList.flatMap((i) => [...i.fieldRow.map((f) => f.name), i.name]).filter(Boolean);
  assert.deepEqual(b.args0.map((a) => a.name).filter((n) => !names.includes(n)), [], b.type);
  for (const a of b.args0) {
    const input = real.getInput(a.name);
    if (input) assert.deepEqual(input.connection.getCheck() ?? null, a.check ? [a.check] : null, `${b.type}.${a.name}`);
    const options = real.getField(a.name)?.getOptions?.().map((o) => o[1]);
    if (a.options) assert.deepEqual(options, a.options.map((o) => o[1]), `${b.type}.${a.name}`);
  }
  assert.equal(!!real.outputConnection, 'output' in b, b.type);
  assert.equal(!!real.previousConnection, 'previousStatement' in b, b.type);
  assert.equal(!!real.nextConnection, 'nextStatement' in b, b.type);
}

for (const name of readdirSync(SAMPLES).filter((f) => f.endsWith('.json') && f !== 'foreign.json')) {
  const doc = JSON.parse(read(name));
  assert.deepEqual(reload(doc), doc, name);
}
const foreign = JSON.parse(read('foreign.json'));
assert.throws(() => reload(foreign), '沒有佔位積木時 Blockly 會拒絕不認得的積木');

/// 產生的程式以 `yield*` 等它做完的呼叫。
const WAITS = new Set(['nodeTo', 'pathTo', 'playClip', 'goHome', 'wait']);

/// 記下每個呼叫；變數真的運算，才測得到迴圈與判斷。
function play(code, event, answers = {}) {
  const calls = [];
  const events = [];
  const vars = {};
  const api = {
    variables: (list) => Object.keys(list).forEach((k) => (vars[k] = 0)),
    on: (kind, options, body) => events.push([kind, options, body]),
  };
  new Function('d123', `"use strict";\n${code}`)(api);
  const run = new Proxy({
    step: () => {},
    *turn() {},
    *frame() {},
    getVar: (k) => vars[k],
    setVar: (k, v) => (vars[k] = v),
    addVar: (k, v) => (vars[k] += v),
  }, {
    get: (own, name) => own[name] ?? ((...args) => {
      calls.push([name, ...args]);
      return WAITS.has(name) ? [][Symbol.iterator]() : answers[name];
    }),
  });
  const [, options, body] = events.find(([kind]) => kind === event);
  for (const _ of body(run)) assert.fail('這些範例不用等下一幀');
  return { calls, vars, options, events: events.length };
}

const door = read('door.js');
const opened = play(door, 'click', { nodeValue: 90 });
assert.deepEqual(opened.options, { block: 'a1', again: 'ignore', object: 's_door' });
assert.deepEqual(opened.calls, [['nodeTo', 'm_1', 'rz', 90, 1.5], ['wait', 1], ['nodeValue', 'm_1', 'rz'], ['pathTo', 'm_2', 100, 2]]);
assert.equal(opened.vars.var1, 1);
const stuck = play(door, 'click', { nodeValue: 10 });
assert.deepEqual(stuck.calls.at(-1), ['setColor', 's_lamp', '#808890']);

const all = read('all.js');
assert.ok(!all.includes('</script'), '文字不能提早結束網頁的 script');
const started = play(all, 'start');
assert.equal(started.events, 6);
assert.equal(started.vars.var1, 12);
assert.deepEqual(started.calls, [['broadcast', '開燈'], ['showText', '</script>"完成"\\']]);
const told = play(all, 'message');
assert.deepEqual(told.options, { block: 'e2', again: 'restart', message: '開燈' });
assert.deepEqual(told.calls, [
  ['setColor', 's_lamp', '#f5c518'], ['show', 's_lamp', true], ['playClip', 'clip_1', true], ['stopClip'], ['goHome'],
]);
// 迴圈、取整數等由執行程式計算，直接用真的那一份
const counter = createRuntime({ code: read('more.js'), nodes: {}, clips: {} });
let shown = counter.step({ dt: 0, first: true });
for (let i = 0; i < 5; i++) shown = counter.step({ dt: 0.1 });
assert.deepEqual([shown.text, shown.active, shown.errors], ['總和 32', [], []]);
const sums = createRuntime({ code: read('math.js'), nodes: {}, clips: {} }).step({ dt: 0, first: true });
assert.deepEqual([sums.text, sums.errors], ['4 0.5 90 6.28 true false 8 6', []]);
// 「除得盡」多一格除數；檔案不一定帶著 Blockly 自己記的附加資料，也要讀得進去
for (const extraState of [undefined, '<mutation divisor_input="false"></mutation>', '<mutation divisor_input="true"></mutation>']) {
  const load = (PROPERTY, inputs) => reload({ blocks: { blocks: [{
    type: 'math_number_property', id: 'p', ...(extraState && { extraState }), fields: { PROPERTY }, inputs,
  }] } }).blocks.blocks[0];
  const DIVISOR = { block: { type: 'math_number', id: 'q', fields: { NUM: 3 } } };
  assert.deepEqual(load('DIVISIBLE_BY', { DIVISOR }).inputs, { DIVISOR }, extraState);
  assert.equal(load('EVEN').fields.PROPERTY, 'EVEN', extraState);
}
const calls = createRuntime({ code: read('functions.js'), nodes: {}, clips: {} }).step({ dt: 0, first: true });
assert.deepEqual([calls.text, calls.errors], ['27 7', []]);
const falling = read('physics.js');
assert.deepEqual(play(falling, 'start').calls, [
  ['setGravity', 50], ['setBody', 's_ball', true], ['physics', true], ['push', 's_ball', '-x', 300], ['setVelocity', 's_ball', 'z', 1000],
]);
const hit = play(falling, 'hit', { speed: 7 });
assert.deepEqual(hit.options, { block: 'e2', again: 'ignore', object: 's_ball', other: 's_wall' });
assert.deepEqual(hit.calls, [['speed', 's_ball', 'all'], ['showText', 7], ['putBack', 's_ball']]);
assert.deepEqual(play(falling, 'ground', { touching: true }).calls.at(-1), ['physics', false]);
console.log('積木對照：全部通過');
