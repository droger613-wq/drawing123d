// 用真 Blockly 產生 crates/logic-ast/tests/samples 的範例檔：node make.mjs
import { writeFileSync } from 'node:fs';
import { SAMPLES, reload } from './lib.mjs';

const n = (NUM, id) => ({ block: { type: 'math_number', id, fields: { NUM } } });
const text = (TEXT, id) => ({ block: { type: 'text', id, fields: { TEXT } } });
const block = (type, id, fields, inputs) => ({ type, id, ...(fields && { fields }), ...(inputs && { inputs }) });
const get = (id, name = 'var1') => ({ block: block('variables_get', id, { VAR: { id: name } }) });

/// 把一串積木用 next 接起來。
const chain = (...list) => list.reduceRight((next, b) => (next ? { ...b, next: { block: next } } : b), null);
const at = (y, b) => ({ x: 40, y, ...b });
const workspace = (...blocks) => ({
  blocks: { languageVersion: 0, blocks },
  variables: [{ name: '分數', id: 'var1' }],
});

const door = workspace(
  at(40, chain(
    block('d123_on_click', 'a1', { OBJ: 's_door', AGAIN: 'ignore' }),
    block('d123_node_to', 'a2', { NODE: 'm_1', AXIS: 'rz' }, { VALUE: n(90, 'n1'), SECS: n(1.5, 'n2') }),
    block('d123_wait', 'a3', null, { SECS: n(1, 'n3') }),
    block('controls_ifelse', 'a4', null, {
      IF0: { block: block('logic_compare', 'c1', { OP: 'GT' }, {
        A: { block: block('d123_node_value', 'v1', { NODE: 'm_1', AXIS: 'rz' }) },
        B: n(80, 'n4'),
      }) },
      DO0: { block: chain(
        block('d123_path_to', 'a5', { NODE: 'm_2' }, { PCT: n(100, 'n5'), SECS: n(2, 'n6') }),
        block('math_change', 'a6', { VAR: { id: 'var1' } }, { DELTA: n(1, 'n7') }),
      ) },
      ELSE: { block: block('d123_set_color', 'a7', { OBJ: 's_lamp', COLOR: '#808890' }) },
    }),
  )),
  at(500, chain(
    block('d123_on_limit', 'b1', { NODE: 'm_1', AXIS: 'rz', END: 'max', AGAIN: 'ignore' }),
    block('d123_set_color', 'b2', { OBJ: 's_lamp', COLOR: '#f5c518' }),
  )),
);

const all = workspace(
  at(0, chain(
    block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
    block('variables_set', 's1', { VAR: { id: 'var1' } }, { VALUE: { block: block('math_arithmetic', 'm1', { OP: 'MULTIPLY' }, {
      A: { block: block('math_arithmetic', 'm2', { OP: 'ADD' }, { A: n(1, 'n1'), B: n(-2, 'n2') }) },
      B: { block: block('math_arithmetic', 'm3', { OP: 'POWER' }, { A: get('g1'), B: n(2, 'n3') }) },
    }) } }),
    block('controls_repeat_ext', 's2', null, { TIMES: n(3, 'n4'), DO: { block: chain(
      block('math_change', 's3', { VAR: { id: 'var1' } }, { DELTA: n(1, 'n5') }),
    ) } }),
    block('controls_whileUntil', 's4', { MODE: 'UNTIL' }, {
      BOOL: { block: block('logic_operation', 'l1', { OP: 'OR' }, {
        A: { block: block('logic_compare', 'c1', { OP: 'GTE' }, { A: get('g2'), B: n(10, 'n6') }) },
        B: { block: block('logic_compare', 'c2', { OP: 'EQ' }, { A: get('g3'), B: n(5, 'n7') }) },
      }) },
      DO: { block: block('math_change', 's5', { VAR: { id: 'var1' } }, { DELTA: n(1, 'n8') }) },
    }),
    block('controls_whileUntil', 's6', { MODE: 'WHILE' }, {
      BOOL: { block: block('logic_compare', 'c3', { OP: 'LT' }, { A: get('g4'), B: n(12, 'n9') }) },
      DO: { block: block('math_change', 's7', { VAR: { id: 'var1' } }, { DELTA: n(1, 'n10') }) },
    }),
    block('d123_broadcast', 's8', { MSG: '開燈' }),
    block('d123_show_text', 's9', null, { TEXT: text('</script>"完成"\\', 't1') }),
  )),
  at(300, chain(
    block('d123_on_message', 'e2', { MSG: '開燈', AGAIN: 'restart' }),
    block('d123_set_color', 'p1', { OBJ: 's_lamp', COLOR: '#f5c518' }),
    block('d123_show', 'p2', { OBJ: 's_lamp', SHOW: 'on' }),
    block('d123_play_clip', 'p3', { CLIP: 'clip_1', WAIT: 'end' }),
    block('d123_stop_clip', 'p4'),
    { ...block('controls_if', 'p5', null, {
      IF0: { block: block('logic_compare', 'c4', { OP: 'NEQ' }, { A: get('g5'), B: n(0, 'n11') }) },
      DO0: { block: block('d123_set_drag', 'p6', { OBJ: 's_door', DRAG: 'off' }) },
      IF1: { block: block('logic_compare', 'c5', { OP: 'LTE' }, { A: get('g6'), B: n(0, 'n12') }) },
      DO1: { block: block('d123_go_home', 'p7') },
      ELSE: { block: block('d123_play_clip', 'p8', { CLIP: 'clip_1', WAIT: 'none' }) },
    }), extraState: { elseIfCount: 1, hasElse: true } },
  )),
  at(600, chain(block('d123_on_drag_start', 'e3', { OBJ: 's_door', AGAIN: 'ignore' }), block('d123_show', 'q1', { OBJ: 's_lamp', SHOW: 'off' }))),
  at(700, chain(block('d123_on_drag_end', 'e4', { OBJ: 's_door', AGAIN: 'ignore' }), block('d123_go_home', 'q2'))),
  at(800, chain(block('d123_on_key', 'e5', { KEY: 'Space', AGAIN: 'ignore' }), block('d123_go_home', 'q3'))),
  at(900, chain(block('d123_on_every', 'e6', { SECS: 0.5, AGAIN: 'ignore' }), block('d123_go_home', 'q4'))),
);

const flow = (id, FLOW) => ({ block: block('controls_flow_statements', id, { FLOW }) });
const when = (id, IF0, DO0) => block('controls_if', id, null, { IF0: { block: IF0 }, DO0 });
const compare = (id, OP, A, B) => block('logic_compare', id, { OP }, { A, B });
const add = (id, DELTA) => block('math_change', id, { VAR: { id: 'var2' } }, { DELTA });

// 1、5 相加得 6（3 跳過，7 時跳出），再加到 9；9 ÷ 4 進位是 3，2.5 捨去是 2
const more = workspace(at(0, chain(
  block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
  block('controls_for', 's1', { VAR: { id: 'var1' } }, { FROM: n(1, 'n1'), TO: n(10, 'n2'), BY: n(2, 'n3'), DO: { block: chain(
    when('s2', compare('c1', 'EQ', { block: block('math_modulo', 'm1', null, { DIVIDEND: get('g1'), DIVISOR: n(3, 'n4') }) }, n(0, 'n5')), flow('f1', 'CONTINUE')),
    when('s3', compare('c2', 'GT', get('g2'), n(6, 'n6')), flow('f2', 'BREAK')),
    add('s4', get('g3')),
  ) } }),
  block('controls_whileUntil', 's5', { MODE: 'WHILE' }, {
    BOOL: { block: block('logic_boolean', 'b1', { BOOL: 'TRUE' }) },
    DO: { block: chain(
      add('s6', { block: block('math_random_int', 'm2', null, { FROM: n(1, 'n7'), TO: n(1, 'n8') }) }),
      when('s7', block('logic_negate', 'b2', null, { BOOL: { block: compare('c3', 'LT', get('g4', 'var2'), n(9, 'n9')) } }), flow('f3', 'BREAK')),
    ) },
  }),
  block('d123_show_text', 's8', null, { TEXT: { block: { ...block('text_join', 't1', null, {
    ADD0: text('總和 ', 't2'),
    ADD1: { block: block('math_round', 'm3', { OP: 'ROUNDUP' }, { NUM: { block: block('math_constrain', 'm4', null, {
      VALUE: { block: block('math_arithmetic', 'm5', { OP: 'DIVIDE' }, { A: get('g5', 'var2'), B: n(4, 'n10') }) },
      LOW: n(0, 'n11'), HIGH: n(100, 'n12'),
    }) } }) },
    ADD2: { block: block('math_round', 'm6', { OP: 'ROUNDDOWN' }, { NUM: n(2.5, 'n13') }) },
  }), extraState: { itemCount: 3 } } } }),
)));
more.variables.push({ name: '總和', id: 'var2' });

const physics = workspace(
  at(0, chain(
    block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
    block('d123_set_gravity', 'p1', null, { PCT: n(50, 'n1') }),
    block('d123_set_body', 'p2', { OBJ: 's_ball', BODY: 'move' }),
    block('d123_physics', 'p3', { RUN: 'start' }),
    block('d123_push', 'p4', { OBJ: 's_ball', DIR: '-x' }, { SPEED: n(300, 'n2') }),
    block('d123_set_velocity', 'p5', { OBJ: 's_ball', AXIS: 'z' }, { VALUE: n(1000, 'n3') }),
  )),
  at(300, chain(
    block('d123_on_hit', 'e2', { OBJ: 's_ball', OTHER: 's_wall', AGAIN: 'ignore' }),
    block('d123_show_text', 'p6', null, { TEXT: { block: block('d123_speed', 'v1', { OBJ: 's_ball', AXIS: 'all' }) } }),
    block('d123_put_back', 'p7', { OBJ: 's_ball' }),
  )),
  at(500, chain(
    block('d123_on_ground', 'e3', { OBJ: 's_ball', AGAIN: 'restart' }),
    block('controls_if', 'p8', null, {
      IF0: { block: block('logic_operation', 'l1', { OP: 'AND' }, {
        A: { block: block('d123_touching', 'v2', { OBJ: 's_ball', OTHER: 's_wall' }) },
        B: { block: block('d123_touching_ground', 'v3', { OBJ: 's_ball' }) },
      }) },
      DO0: { block: block('d123_physics', 'p9', { RUN: 'stop' }) },
    }),
  )),
);

const v = (b) => ({ block: b });
const single = (id, OP, NUM) => v(block('math_single', id, { OP }, { NUM }));
const is = (id, PROPERTY, a, DIVISOR) => v(block('math_number_property', id, { PROPERTY }, { NUMBER_TO_CHECK: a, ...(DIVISOR && { DIVISOR }) }));
const parts = [
  single('a1', 'ROOT', n(16, 'n1')),
  v(block('math_trig', 'a2', { OP: 'SIN' }, { NUM: n(30, 'n2') })),
  v(block('math_atan2', 'a3', null, { X: n(0, 'n3'), Y: n(2, 'n4') })),
  v(block('math_arithmetic', 'a4', { OP: 'MULTIPLY' }, { A: v(block('math_constant', 'a5', { CONSTANT: 'PI' })), B: n(2, 'n5') })),
  is('a6', 'PRIME', n(7, 'n6')),
  is('a7', 'DIVISIBLE_BY', n(10, 'n7'), n(4, 'n8')),
  v(block('d123_min_max', 'a8', { OP: 'MAX' }, { A: n(3, 'n9'), B: single('a9', 'NEG', n(-8, 'n10')) })),
  v(block('math_arithmetic', 'b1', { OP: 'ADD' }, {
    A: v(block('logic_ternary', 'b2', null, {
      IF: v(compare('b3', 'LT', v(block('math_random_float', 'b4')), n(2, 'n11'))), THEN: n(5, 'n12'), ELSE: n(6, 'n13'),
    })),
    B: n(1, 'n14'),
  })),
];
const glue = parts.flatMap((p, i) => (i ? [text(' ', `t${i}`), p] : [p]));
const math = workspace(at(0, chain(
  block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
  block('d123_show_text', 's1', null, { TEXT: v({
    ...block('text_join', 'j1', null, Object.fromEntries(glue.map((g, i) => [`ADD${i}`, g]))), extraState: { itemCount: glue.length },
  }) }),
)));

// 階乘用遞迴；參數 n 和外面的變數 n 同名，互不影響
const N = { name: 'n', id: 'p1' };
const call = (kind, id, name, arg) => ({
  ...block(`procedures_call${kind}`, id, null, { ARG0: arg }), extraState: { name, params: ['n'] },
});
const leave = (id, IF, VALUE) => ({
  ...block('procedures_ifreturn', id, null, { CONDITION: v(IF), ...(VALUE && { VALUE }) }),
  extraState: `<mutation value="${VALUE ? 1 : 0}"></mutation>`,
});
const functions = workspace(
  at(0, { ...block('procedures_defreturn', 'f1', { NAME: 'Factorial' }, {
    STACK: v(leave('r1', compare('c1', 'LTE', get('g1', 'p1'), n(1, 'n1')), n(1, 'n2'))),
    RETURN: v(block('math_arithmetic', 'm1', { OP: 'MULTIPLY' }, {
      A: get('g2', 'p1'),
      B: v(call('return', 'k1', 'Factorial', v(block('math_arithmetic', 'm2', { OP: 'MINUS' }, { A: get('g3', 'p1'), B: n(1, 'n3') })))),
    })),
  }), extraState: { params: [N] } }),
  at(200, { ...block('procedures_defnoreturn', 'f2', { NAME: '加分' }, { STACK: v(chain(
    block('math_change', 's1', { VAR: { id: 'var1' } }, { DELTA: get('g4', 'p1') }),
    block('variables_set', 's2', { VAR: { id: 'p1' } }, { VALUE: n(0, 'n4') }),
    leave('r2', compare('c2', 'EQ', get('g5', 'p1'), n(0, 'n5'))),
    block('math_change', 's3', { VAR: { id: 'var1' } }, { DELTA: n(100, 'n6') }),
  )) }), extraState: { params: [N] } }),
  at(500, chain(
    block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
    block('variables_set', 's4', { VAR: { id: 'p1' } }, { VALUE: n(7, 'n7') }),
    call('noreturn', 'k2', '加分', n(3, 'n8')),
    call('noreturn', 'k3', '加分', v(call('return', 'k4', 'Factorial', n(4, 'n9')))),
    block('d123_show_text', 's5', null, { TEXT: v({
      ...block('text_join', 't1', null, { ADD0: get('g6'), ADD1: text(' ', 't2'), ADD2: get('g7', 'p1') }), extraState: { itemCount: 3 },
    }) }),
  )),
);
functions.variables.push(N);

for (const [name, doc] of Object.entries({ door, all, more, physics, math, functions })) {
  writeFileSync(new URL(`${name}.json`, SAMPLES), `${JSON.stringify(reload(doc), null, 1)}\n`);
}
