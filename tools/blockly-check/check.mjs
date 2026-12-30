// 確認範例檔在真 Blockly 開啟再存回後內容不變，並實際執行 logic-ast 產生的 JavaScript。
// Rust 端用同一批檔案：crates/logic-ast/tests/samples。
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { createRuntime } from '../../crates/logic-run/assets/runtime.js';
import { BLOCKS, Blockly, SAMPLES, javascriptGenerator, reload } from './lib.mjs';

const read = (name) => readFileSync(new URL(name, SAMPLES), 'utf8');

// 內建積木的欄位與輸入要和我們的定義一致
for (const b of BLOCKS.filter((b) => b.d123.builtin)) {
  const w = new Blockly.Workspace();
  const real = w.newBlock(b.type);
  // 換了選項就換形狀的積木，定義裡分成兩種
  if (b.d123.when) real.setFieldValue(b.d123.when[1], b.d123.when[0]);
  const names = real.inputList.flatMap((i) => [...i.fieldRow.map((f) => f.name), i.name]).filter(Boolean);
  assert.deepEqual(b.args0.map((a) => a.name).filter((n) => !names.includes(n)), [], b.type);
  for (const a of b.args0) {
    const input = real.getInput(a.name);
    if (input) assert.deepEqual(input.connection.getCheck() ?? null, a.check ? [a.check].flat() : null, `${b.type}.${a.name}`);
    const options = real.getField(a.name)?.getOptions?.().map((o) => o[1]);
    if (a.options) {
      const same = BLOCKS.filter((x) => x.type === b.type).map((x) => x.args0.find((y) => y.name === a.name).options.map((o) => o[1]));
      assert.deepEqual([...options].sort(), [...new Set(same.flat())].sort(), `${b.type}.${a.name}`);
    }
  }
  assert.equal(!!real.outputConnection, 'output' in b, b.type);
  if (real.outputConnection) assert.deepEqual(real.outputConnection.getCheck() ?? null, b.output ? [b.output] : null, b.type);
  assert.equal(!!real.previousConnection, 'previousStatement' in b, b.type);
  assert.equal(!!real.nextConnection, 'nextStatement' in b, b.type);
}

for (const name of readdirSync(SAMPLES).filter((f) => f.endsWith('.json') && f !== 'foreign.json')) {
  const doc = JSON.parse(read(name));
  assert.deepEqual(reload(doc), doc, name);
}
// 匯出檔多記了物件名稱；沒有我們的定義時打不開，載入匯出的定義後就可以
const named = { ...JSON.parse(read('door.json')), d123: { objects: { s_door: '門' } } };
assert.deepEqual(reload(named), JSON.parse(read('door.json')));
const own = BLOCKS.filter((b) => !b.d123.builtin);
own.forEach((b) => delete Blockly.Blocks[b.type]);
assert.throws(() => reload(named));
new Function('Blockly', read('definitions.js'))(Blockly);
assert.ok(own.every((b) => Blockly.Blocks[b.type]));
assert.deepEqual(reload(named), JSON.parse(read('door.json')));
// 顏色的算法和套件產生的 JavaScript 相同
const NUM = (NUM) => ({ block: { type: 'math_number', fields: { NUM } } });
const HEX = (COLOUR) => ({ block: { type: 'colour_picker', fields: { COLOUR } } });
const theirs = (type, inputs) => {
  const w = new Blockly.Workspace();
  Blockly.serialization.workspaces.load({ blocks: { blocks: [{ type: 'text_print', inputs: { TEXT: { block: { type, inputs } } } }] } }, w);
  let out;
  new Function('window', javascriptGenerator.workspaceToCode(w))({ alert: (v) => (out = v) });
  return out;
};
const ours = (code) => createRuntime({
  code: `d123.on("start", { block: "e", again: "ignore" }, function* (run) { run.showText(${code}); });`, nodes: {}, clips: {},
}).step({ dt: 0, first: true }).text;
for (const [r, g, b] of [[0, 1, 2], [33, 50, 66.6], [-5, 100, 120], [99.9, 12.5, 80]]) {
  assert.equal(ours(`run.colorRgb(${r}, ${g}, ${b})`), theirs('colour_rgb', { RED: NUM(r), GREEN: NUM(g), BLUE: NUM(b) }));
}
for (const t of [0, 0.25, 0.5, 0.77, 1, 3, -1]) {
  assert.equal(ours(`run.colorBlend("#ff8001", "#3333ff", ${t})`), theirs('colour_blend', { COLOUR1: HEX('#ff8001'), COLOUR2: HEX('#3333ff'), RATIO: NUM(t) }));
}
// 沒裝顏色套件的 Blockly，載入匯出的定義後也打得開
const plugin = BLOCKS.filter((b) => b.d123.plugin);
assert.equal(typeof Blockly.Blocks.colour_picker.init, 'function');
plugin.forEach((b) => delete Blockly.Blocks[b.type]);
Blockly.fieldRegistry.unregister('field_colour');
assert.throws(() => reload(JSON.parse(read('colors.json'))));
own.forEach((b) => delete Blockly.Blocks[b.type]);
new Function('Blockly', read('definitions.js'))(Blockly);
assert.deepEqual(reload(JSON.parse(read('colors.json'))), JSON.parse(read('colors.json')));
const foreign = JSON.parse(read('foreign.json'));
assert.throws(() => reload(foreign), '沒有佔位積木時 Blockly 會拒絕不認得的積木');

/// 產生的程式以 `yield*` 等它做完的呼叫。
const WAITS = new Set(['nodeTo', 'pathTo', 'playClip', 'goHome', 'wait', 'cameraTo', 'cameraPlay', 'cameraLook', 'cameraZoom']);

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
const list = createRuntime({ code: read('lists.js'), nodes: {}, clips: {} });
let said = list.step({ dt: 0, first: true });
assert.deepEqual([said.ask, said.errors], [{ id: 1, text: '幾號？', number: true }, []]);
said = list.step({ dt: 0.1, events: [{ type: 'answer', id: 1, value: '３' }] });
assert.deepEqual([said.text, said.errors], ['b,9,A 4 1 2 12,9,3 5 0 12+9+3 x y 9 9 true 3', []]);
const words = createRuntime({ code: read('texts.js'), nodes: {}, clips: {} }).step({ dt: 0, first: true });
assert.deepEqual([words.text, words.errors], ['Hello World! 12 false 5 8 H lo HELLO hi 3 Hexxo cba', []]);
const calls = createRuntime({ code: read('functions.js'), nodes: {}, clips: {} }).step({ dt: 0, first: true });
assert.deepEqual([calls.text, calls.errors], ['27 7', []]);
const painted = createRuntime({ code: read('colors.js'), nodes: {}, clips: {} }).step({ dt: 0, first: true });
assert.deepEqual([painted.text, painted.color.length, painted.errors], ['#ff7f00', 1, []]);
assert.match(painted.color[0][1], /^#[0-9a-f]{6}$/);
const falling = read('physics.js');
assert.deepEqual(play(falling, 'start').calls, [
  ['setGravity', 50], ['setBody', 's_ball', true], ['physics', true], ['push', 's_ball', '-x', 300], ['setVelocity', 's_ball', 'z', 1000],
]);
const hit = play(falling, 'hit', { speed: 7 });
assert.deepEqual(hit.options, { block: 'e2', again: 'ignore', object: 's_ball', other: 's_wall' });
assert.deepEqual(hit.calls, [['speed', 's_ball', 'all'], ['showText', 7], ['putBack', 's_ball']]);
assert.deepEqual(play(falling, 'ground', { touching: true }).calls.at(-1), ['physics', false]);
assert.deepEqual(play(read('camera.js'), 'start').calls, [
  ['cameraPlayer', 'turn', false], ['cameraTo', 'cam_door', 2], ['cameraPlay', 'cam_door'], ['cameraLook', 's_lamp', 1], ['cameraZoom', 2, 0.5], ['cameraPlayer', 'turn', true],
]);
const driven = play(read('follow.js'), 'start', { stick: 0.5 });
assert.deepEqual(driven.calls, [['cameraFollow', 's_ball', 'behind'], ['stickDrive', 's_ball', 300], ['stick', 'x'], ['showText', 0.5]]);
assert.deepEqual(play(read('first.js'), 'start').calls, [['firstPerson', 's_me', 1500]]);
assert.ok(read('shoot.js').includes('run.shoot("s_ball", "s_me", 9000)'));
assert.ok(read('spawn.js').includes('run.spawn("s_ball", "@this", 0, 0, 50)'));
const left = play(read('scene.js'), 'zone');
assert.deepEqual([left.options.zone, left.options.inside, left.calls], ['z_door', true, [['goScene', 'scene_1/en_south', 0.5]]]);
const pressed = play(read('follow.js'), 'button');
assert.deepEqual([pressed.options, pressed.calls], [{ block: 'e2', again: 'ignore', name: '跳' }, [['push', 's_ball', 'z', 500]]]);
console.log('積木對照：全部通過');
