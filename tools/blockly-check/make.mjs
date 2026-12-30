// 用真 Blockly 產生 crates/logic-ast/tests/samples 的範例檔：node make.mjs
import { writeFileSync } from 'node:fs';
import { Blockly, SAMPLES, reload } from './lib.mjs';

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

const op = (type, id, fields, inputs, extraState) => v({ ...block(type, id, fields, inputs), ...(extraState && { extraState }) });
const listOf = (id, ...items) =>
  op('lists_create_with', id, null, Object.fromEntries(items.map((x, i) => [`ADD${i}`, x])), { itemCount: items.length });
const spaced = (id, parts) => {
  const all = parts.flatMap((p, i) => (i ? [text(' ', `${id}_${i}`), p] : [p]));
  return op('text_join', id, null, Object.fromEntries(all.map((g, i) => [`ADD${i}`, g])), { itemCount: all.length });
};
const at1 = (value) => `<mutation ${value}></mutation>`;
const L = (id) => get(id, 'var1');
const set = (id, name, VALUE) => block('variables_set', id, { VAR: { id: name } }, { VALUE });
const item = (id, MODE, WHERE, VALUE, AT) => ({
  ...block('lists_getIndex', id, { MODE, WHERE }, { VALUE, ...(AT && { AT }) }), ...(MODE === 'REMOVE' && { extraState: { isStatement: true } }),
});
const onList = (id, OP, LIST) => op('math_on_list', id, { OP }, { LIST }, at1(`op="${OP}"`));

const lists = workspace(at(0, chain(
  block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
  set('s1', 'var1', listOf('l1', text('A', 't1'), text('b', 't2'), n(9, 'n1'))),
  item('s2', 'REMOVE', 'FROM_START', L('g1'), n(1, 'n2')),
  block('lists_setIndex', 's3', { MODE: 'INSERT', WHERE: 'LAST' }, { LIST: L('g2'), TO: text('A', 't3') }),
  set('s4', 'num', op('lists_create_empty', 'l2')),
  block('controls_forEach', 's5', { VAR: { id: 'x' } }, {
    LIST: listOf('l3', n(3, 'n3'), n(12, 'n4'), n(9, 'n5')),
    DO: v(block('lists_setIndex', 's6', { MODE: 'SET', WHERE: 'FROM_START' }, {
      LIST: get('g3', 'num'),
      AT: op('math_arithmetic', 'm1', { OP: 'ADD' }, { A: op('lists_length', 'l4', null, { VALUE: get('g4', 'num') }), B: n(1, 'n6') }),
      TO: get('g5', 'x'),
    })),
  }),
  block('controls_repeat', 's7', { TIMES: 2 }, { DO: v(block('math_change', 's8', { VAR: { id: 'y' } }, { DELTA: n(1, 'n7') })) }),
  set('s9', 'z', op('text_prompt_ext', 'a1', { TYPE: 'NUMBER' }, { TEXT: text('幾號？', 't4') }, at1('type="NUMBER"'))),
  block('text_print', 's10', null, { TEXT: spaced('j1', [
    L('g6'),
    op('lists_length', 'l5', null, { VALUE: text('四個字喔', 't5') }),
    op('lists_indexOf', 'l6', { END: 'FIRST' }, { VALUE: L('g7'), FIND: text('b', 't6') }),
    get('g8', 'y'),
    op('lists_sort', 'l7', { TYPE: 'NUMERIC', DIRECTION: '-1' }, { LIST: get('g9', 'num') }),
    op('math_arithmetic', 'm2', { OP: 'MINUS' }, { A: onList('m3', 'AVERAGE', get('g10', 'num')), B: n(3, 'n8') }),
    onList('m4', 'SUM', op('lists_repeat', 'l8', null, { ITEM: n(0, 'n9'), NUM: n(5, 'n10') })),
    op('lists_split', 'l9', { MODE: 'JOIN' }, { INPUT: op('lists_reverse', 'l10', null, {
      LIST: op('lists_sort', 'l11', { TYPE: 'NUMERIC', DIRECTION: '1' }, { LIST: get('g11', 'num') }),
    }), DELIM: text('+', 't7') }, { mode: 'JOIN' }),
    op('lists_split', 'l12', { MODE: 'JOIN' }, {
      INPUT: op('lists_split', 'l13', { MODE: 'SPLIT' }, { INPUT: text('x-y', 't8'), DELIM: text('-', 't9') }, { mode: 'SPLIT' }), DELIM: text(' ', 't10'),
    }, { mode: 'JOIN' }),
    op('lists_getSublist', 'l14', { WHERE1: 'FROM_END', WHERE2: 'LAST' }, { LIST: get('g12', 'num'), AT1: n(1, 'n11') }),
    onList('m5', 'MODE', listOf('l15', n(9, 'n12'), n(1, 'n13'), n(9, 'n14'))),
    op('lists_isEmpty', 'l16', null, { VALUE: op('logic_null', 'l17') }),
    v(item('l18', 'GET', 'FIRST', listOf('l19', get('g13', 'z')))),
  ]) }),
)));
lists.variables.push(...['num', 'x', 'y', 'z'].map((id) => ({ name: id, id })));

const T = (id) => get(id, 'var1');
const texts = workspace(
  at(0, chain(
    block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
    block('variables_set_dynamic', 's1', { VAR: { id: 'var1' } }, { VALUE: text('hello', 't1') }),
    block('text_append', 's2', { VAR: { id: 'var1' } }, { TEXT: text(' world!', 't2') }),
    block('d123_show_text', 's3', null, { TEXT: spaced('j1', [
      op('text_changeCase', 'c1', { CASE: 'TITLECASE' }, { TEXT: T('g1') }),
      op('text_length', 'c2', null, { VALUE: v(block('variables_get_dynamic', 'g2', { VAR: { id: 'var1' } })) }),
      op('text_isEmpty', 'c3', null, { VALUE: T('g3') }),
      op('text_indexOf', 'c4', { END: 'FIRST' }, { VALUE: T('g4'), FIND: text('o', 't3') }),
      op('text_indexOf', 'c5', { END: 'LAST' }, { VALUE: T('g5'), FIND: text('o', 't4') }),
      op('text_changeCase', 'c6', { CASE: 'UPPERCASE' }, { TEXT: op('text_charAt', 'c7', { WHERE: 'FIRST' }, { VALUE: T('g6') }, at1('at="false"')) }),
      op('text_getSubstring', 'c8', { WHERE1: 'FROM_START', WHERE2: 'FROM_START' }, { STRING: T('g7'), AT1: n(4, 'n1'), AT2: n(5, 'n2') }, at1('at1="true" at2="true"')),
      op('text_changeCase', 'c9', { CASE: 'UPPERCASE' }, {
        TEXT: op('text_getSubstring', 'c10', { WHERE1: 'FIRST', WHERE2: 'FROM_END' }, { STRING: T('g8'), AT2: n(8, 'n3') }, at1('at1="false" at2="true"')),
      }),
      op('text_trim', 'c11', { MODE: 'BOTH' }, { TEXT: text('  hi ', 't5') }),
      op('text_count', 'c12', null, { SUB: text('l', 't6'), TEXT: T('g9') }),
      op('text_replace', 'c13', null, { FROM: text('l', 't7'), TO: text('x', 't8'), TEXT: text('Hello', 't9') }),
      op('text_reverse', 'c14', null, { TEXT: text('abc', 't10') }),
    ]) }),
  )),
  at(500, chain(
    block('d123_on_key', 'e2', { KEY: 'A', AGAIN: 'ignore' }),
    block('variables_set', 's4', { VAR: { id: 'var1' } }, { VALUE: op('text_prompt', 'a1', { TYPE: 'TEXT', TEXT: '你是誰？' }, null, at1('type="TEXT"')) }),
  )),
);

const picker = (id, COLOUR) => op('colour_picker', id, { COLOUR });
const paint = (id, COLOR) => block('d123_paint', id, { OBJ: 's_lamp' }, { COLOR });
const colors = workspace(at(0, chain(
  block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
  set('s1', 'var1', op('colour_rgb', 'r1', null, { RED: n(100, 'n1'), GREEN: n(50, 'n2'), BLUE: n(-5, 'n3') })),
  paint('s2', op('colour_blend', 'b1', null, { COLOUR1: get('g1'), COLOUR2: picker('p1', '#3333ff'), RATIO: n(0.25, 'n4') })),
  block('d123_show_text', 's3', null, { TEXT: get('g2') }),
  paint('s4', op('colour_random', 'r2')),
)));

const camera = workspace(at(0, chain(
  block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
  block('d123_camera_player', 's1', { ALLOW: 'off', WHAT: 'turn' }),
  block('d123_camera_to', 's2', { SHOT: 'cam_door' }, { SECS: n(2, 'n1') }),
  block('d123_camera_play', 's6', { SHOT: 'cam_door' }),
  block('d123_camera_look', 's3', { OBJ: 's_lamp' }, { SECS: n(1, 'n2') }),
  block('d123_camera_zoom', 's4', null, { SCALE: n(2, 'n3'), SECS: n(0.5, 'n4') }),
  block('d123_camera_player', 's5', { ALLOW: 'on', WHAT: 'turn' }),
)));

const follow = workspace(
  at(0, chain(
    block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
    block('d123_camera_follow', 'f1', { OBJ: 's_ball', SIDE: 'behind' }),
    block('d123_stick_drive', 'f2', { OBJ: 's_ball' }, { SPEED: n(300, 'n1') }),
    block('d123_show_text', 'f3', null, { TEXT: { block: block('d123_stick', 'v1', { WAY: 'x' }) } }),
  )),
  at(300, chain(
    block('d123_on_button', 'e2', { LABEL: '跳', AGAIN: 'ignore' }),
    block('d123_push', 'f4', { OBJ: 's_ball', DIR: 'z' }, { SPEED: n(500, 'n2') }),
  )),
  at(500, chain(
    block('d123_on_button', 'e3', { LABEL: '跳', AGAIN: 'ignore' }),
    block('d123_camera_stay', 'f5'),
  )),
);

const first = workspace(at(0, chain(
  block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
  block('d123_camera_first', 'f1', { OBJ: 's_me' }, { SPEED: n(1500, 'n1') }),
)));

const spawn = workspace(at(0, chain(
  block('d123_on_hit', 'e1', { OBJ: 's_ball', OTHER: 's_wall', AGAIN: 'ignore' }),
  block('d123_spawn', 'c1', { OBJ: 's_ball', AT: '@this' }, { DX: n(0, 'n1'), DY: n(0, 'n2'), DZ: n(50, 'n3') }),
  block('d123_push', 'p1', { OBJ: '@new', DIR: 'z' }, { SPEED: n(500, 'n4') }),
  block('d123_delete', 'd1', { OBJ: '@this' }),
)));

const shoot = workspace(at(0, chain(
  block('d123_on_button', 'e1', { LABEL: '射', AGAIN: 'ignore' }),
  block('d123_shoot', 's1', { AT: 's_me', OBJ: 's_ball' }, { FAST: n(9000, 'n1') }),
)));

const sound = workspace(at(0, chain(
  block('d123_on_start', 'e1', { AGAIN: 'ignore' }),
  block('d123_music_play', 's1', { SOUND: 'happy' }),
  block('d123_sound_volume', 's2', { WHAT: 'music' }, { VOLUME: n(40, 'n1') }),
  block('d123_sound_play', 's3', { SOUND: 'coin' }),
  block('d123_sound_stop', 's4', { WHAT: 'all' }),
)));

const scene = workspace(at(0, chain(
  block('d123_on_zone', 'e1', { OBJ: 's_me', WAY: 'in', ZONE: 'z_door', AGAIN: 'ignore' }),
  block('d123_go_scene', 'g1', { ENTRY: 'scene_1/en_south' }, { SECS: n(0.5, 'n1') }),
)), at(120, chain(
  block('d123_on_zone', 'e2', { OBJ: 's_me', WAY: 'out', ZONE: 'z_door', AGAIN: 'restart' }),
  block('d123_go_scene', 'g2', { ENTRY: 'main' }, { SECS: n(0, 'n2') }),
)));

for (const [name, doc] of Object.entries({ door, all, more, physics, math, functions, lists, texts, colors, camera, follow, first, spawn, shoot, sound, scene })) {
  writeFileSync(new URL(`${name}.json`, SAMPLES), `${JSON.stringify(reload(doc), null, 1)}\n`);
}

// 舊的 XML 格式：同一份內容，加上早期寫法的例子
const dom = (text) => Blockly.utils.xml.textToDom(text);
for (const [name, doc] of Object.entries({ door, all, more, physics, math, functions, lists, texts, colors, camera, follow, first })) {
  const w = new Blockly.Workspace();
  Blockly.serialization.workspaces.load(doc, w);
  writeFileSync(new URL(`${name}.xml`, SAMPLES), `${Blockly.Xml.domToText(Blockly.Xml.workspaceToDom(w))}\n`);
}
const LEGACY = `<?xml version="1.0"?>
<xml xmlns="http://www.w3.org/1999/xhtml">
  <variables><variable type="" id="v1">n</variable></variables>
  <comment id="wc" x="5" y="6" w="100" h="50">整張的說明</comment>
  <block type="variables_set" id="s1" x="38" y="60" inline="false">
    <field name="VAR" id="v1" variabletype="">n</field>
    <value name="VALUE"><shadow type="math_number" id="z1"><field name="NUM">0</field></shadow><block type="math_number" id="n1"><field name="NUM">1.50</field></block></value>
    <next><block type="controls_if" id="i1" collapsed="true" disabled="true" deletable="false">
      <mutation elseif="1" else="1"></mutation>
      <comment pinned="true" h="80" w="160">先看大小</comment>
      <data>a &lt; b</data>
      <value name="IF0"><block type="logic_boolean" id="b1"><field name="BOOL">TRUE</field></block></value>
      <statement name="ELSE"><block type="text_print" id="p1"><value name="TEXT"><block type="text" id="t1"><field name="TEXT"> 1 &amp; 2 </field></block></value></block></statement>
    </block></next>
  </block>
  <block type="text_print" id="p2" x="30" y="10" disabled-reasons="A%2CB,C"></block>
</xml>
`;
const old = new Blockly.Workspace();
Blockly.Xml.domToWorkspace(dom(LEGACY), old);
writeFileSync(new URL('legacy.xml', SAMPLES), LEGACY);
writeFileSync(new URL('legacy.json', SAMPLES), `${JSON.stringify(Blockly.serialization.workspaces.save(old), null, 1)}\n`);
