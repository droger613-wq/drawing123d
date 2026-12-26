// 執行互動積木產生的程式。桌面（Boa）、網頁版與匯出的 HTML 都用這一份，結果才會相同。
//
// 不碰畫面也不看時鐘：每一幀由外面呼叫 step，傳進經過的時間與發生的事，
// 傳回各節點的值與物件的樣子。輸入輸出都是一般資料，桌面以 JSON 往返。
//
// Rust 會去掉行首的 `export ` 後當一般程式碼執行，所以這裡不能 import，也只能有一個 export。

export function createRuntime(setup) {
  const AXIS = { tx: 0, ty: 1, tz: 2, rx: 3, ry: 4, rz: 5 };
  const HOME_SECS = 0.5;
  /// 一幀裡最多轉幾圈，超過就先讓出畫面。
  const MAX_TURNS = 2000;
  const EPS = 1e-6;
  /// 函式裡再執行函式的層數上限。
  const MAX_CALLS = 100;

  const nodes = setup.nodes;
  const clips = setup.clips;
  const values = {};
  for (const id of Object.keys(nodes)) values[id] = nodes[id].value.slice();
  const handlers = [];
  const tasks = [];
  const vars = {};
  const functions = new Map();
  /// 物件編號 → 設定值；後來設定的排在後面。
  const look = { show: new Map(), color: new Map(), drag: new Map() };
  /// 節點方向 → 正在移動它的那一次；後來的指令接手，先前的不再改它。
  const owners = new Map();
  let messages = [];
  let errors = [];
  const steps = new Set();
  let text = '';
  /// 這一幀要物理做的事；沒用到物理積木時一直是空的。
  let commands = [];
  /// 外面量到的速度（物件 → [x, y, z]）與碰在一起的一對；第二項空白是地面。
  let sensed = { speeds: {}, touching: [] };
  let clip = null;
  let held = null;
  let now = 0;
  let turns = 0;

  const number = (v, other) => (Number.isFinite(Number(v)) ? Number(v) : other);

  /// 看不懂的當 0，無限大照用。
  const real = (v) => (Number.isNaN(Number(v)) ? 0 : Number(v));

  // 各種 JavaScript 引擎算出來的最後幾位不一定相同，去掉後結果才一致，sin 180° 也才會剛好是 0
  const tidy = (v) => (Number.isFinite(v) ? Number(v.toPrecision(14)) : v);
  const even = (v) => (Number.isFinite(v) ? Math.round(v * 1e12) / 1e12 : v);
  const TURN = Math.PI / 180;
  /// 角度都用度。
  const MATH = {
    ROOT: Math.sqrt,
    ABS: Math.abs,
    NEG: (v) => -v,
    LN: (v) => tidy(Math.log(v)),
    LOG10: (v) => tidy(Math.log10(v)),
    EXP: (v) => tidy(Math.exp(v)),
    POW10: (v) => tidy(Math.pow(10, v)),
    SIN: (v) => even(Math.sin(v * TURN)),
    COS: (v) => even(Math.cos(v * TURN)),
    TAN: (v) => (Math.abs(v % 180) === 90 ? Infinity : even(Math.tan(v * TURN))),
    ASIN: (v) => even(Math.asin(v) / TURN),
    ACOS: (v) => even(Math.acos(v) / TURN),
    ATAN: (v) => even(Math.atan(v) / TURN),
  };

  function isPrime(v) {
    if (v === 2 || v === 3) return true;
    if (!Number.isInteger(v) || v < 2 || v % 2 === 0 || v % 3 === 0) return false;
    for (let i = 5; i * i <= v; i += 6) if (v % i === 0 || v % (i + 2) === 0) return false;
    return true;
  }

  const IS = {
    EVEN: (v) => v % 2 === 0,
    ODD: (v) => Math.abs(v % 2) === 1,
    PRIME: isPrime,
    WHOLE: Number.isInteger,
    POSITIVE: (v) => v > 0,
    NEGATIVE: (v) => v < 0,
    DIVISIBLE_BY: (v, by) => v % by === 0,
  };

  /// 顯示用的文字；小數最多兩位。
  const shown = (v) => (typeof v === 'number' ? String(Math.round(v * 100) / 100) : String(v));

  const DIRECTIONS = { x: [0, 1], '-x': [0, -1], y: [1, 1], '-y': [1, -1], z: [2, 1], '-z': [2, -1] };
  const order = (command) => {
    if (setup.physics) commands.push(command);
  };

  function clamp(id, axis, v) {
    const dof = nodes[id].dofs[axis];
    if (dof.kind === 'fixed') return nodes[id].value[axis];
    return dof.kind === 'range' ? Math.min(Math.max(v, dof.min), dof.max) : v;
  }

  /// 節點改由積木或手移動，不再跟著動畫段落。
  function release(id) {
    if (clip && !clip.released.includes(id)) clip.released.push(id);
  }

  function put(map, id, value) {
    map.delete(id);
    map.set(id, value);
  }

  function* until(run, end) {
    while (now < end - EPS) yield;
    run.clock = Math.max(run.clock, end);
  }

  /// `goals` 是 [節點, 方向, 目標]；同時移動並一起到達。
  function* move(run, goals, secs) {
    const start = run.clock;
    const token = {};
    const list = goals.filter(([id]) => id !== held).map(([id, axis, to]) => {
      owners.set(`${id} ${axis}`, token);
      release(id);
      return [id, axis, values[id][axis], clamp(id, axis, to)];
    });
    const at = (k) => {
      for (const [id, axis, from, to] of list) {
        if (owners.get(`${id} ${axis}`) === token) values[id][axis] = k >= 1 ? to : from + (to - from) * k;
      }
    };
    while (now < start + secs - EPS) {
      at((now - start) / secs);
      yield;
    }
    at(1);
    run.clock = start + secs;
  }

  function newRun(clock) {
    /// 執行中的函式各自的參數，最裡面的在最後。
    const calls = [];
    /// 參數只在自己的函式裡有效，其他的是大家共用的變數。
    const read = (id) => (calls.at(-1)?.has(id) ? calls.at(-1).get(id) : vars[id]);
    const write = (id, v) => {
      if (calls.at(-1)?.has(id)) calls.at(-1).set(id, v);
      else vars[id] = v;
    };
    const run = {
      clock,
      block: '',
      step(id) {
        run.block = id;
        steps.add(id);
      },
      unsupported: () => 0,
      *turn() {
        if (++turns > MAX_TURNS) yield* run.frame();
      },
      *frame() {
        yield;
        run.clock = now;
      },
      /// 計數迴圈：變數從 `from` 到 `to`（含），方向自動判斷。間隔 0 會停不下來，當作 1。
      *count(id, from, to, by) {
        const [first, last] = [number(from, 0), number(to, 0)];
        const gap = Math.abs(number(by, 1)) || 1;
        const sign = first <= last ? 1 : -1;
        for (write(id, first); (number(read(id), NaN) - last) * sign <= EPS; write(id, Number(read(id)) + gap * sign)) yield;
      },
      *wait(secs) {
        yield* until(run, run.clock + Math.max(number(secs, 0), 0));
      },
      *nodeTo(id, axis, value, secs) {
        if (!nodes[id]) return;
        const i = AXIS[axis];
        yield* move(run, [[id, i, number(value, values[id][i])]], Math.max(number(secs, 0), 0));
      },
      *pathTo(id, percent, secs) {
        if (!nodes[id] || !nodes[id].length) return;
        const at = Math.min(Math.max(number(percent, 0), 0), 100) / 100;
        yield* move(run, [[id, 0, at * nodes[id].length]], Math.max(number(secs, 0), 0));
      },
      *goHome() {
        clip = null;
        owners.clear();
        order({ do: 'home' });
        const goals = [];
        for (const id of Object.keys(nodes)) {
          nodes[id].value.forEach((home, axis) => {
            if (home !== values[id][axis]) goals.push([id, axis, home]);
          });
        }
        if (goals.length) yield* move(run, goals, HOME_SECS);
      },
      *playClip(id, wait) {
        const c = clips[id];
        if (!c) return;
        clip = { id, start: run.clock, time: 0, playing: true, released: [] };
        if (wait) yield* until(run, run.clock + c.length);
      },
      /// 停在目前的樣子；「回到原位」才放開。
      stopClip() {
        if (!clip) return;
        playTo(run.clock);
        clip.playing = false;
      },
      show: (id, on) => put(look.show, id, on),
      setColor: (id, color) => put(look.color, id, color),
      setDrag: (id, on) => put(look.drag, id, on),
      showText(v) {
        text = shown(v);
      },
      broadcast: (message) => {
        messages.push(message);
      },
      getVar: (id) => read(id) ?? 0,
      setVar: write,
      addVar(id, v) {
        write(id, number(read(id), 0) + number(v, 0));
      },
      /// 執行函式並等它做完；沒有傳回值的是 0。
      *call(name, args) {
        const f = functions.get(name);
        if (!f) return 0;
        if (calls.length >= MAX_CALLS) throw new Error('函式一直執行自己，停不下來 (too many nested calls)');
        const back = run.block;
        yield* run.turn();
        calls.push(new Map(f.params.map((id, i) => [id, args[i] ?? 0])));
        const out = yield* f.body(run);
        calls.pop();
        run.block = back;
        return out ?? 0;
      },
      /// 整數，兩端都會出現。
      randomInt(a, b) {
        const [low, high] = [number(a, 0), number(b, 0)].sort((x, y) => x - y);
        return Math.floor(Math.random() * (high - low + 1) + low);
      },
      constrain: (v, low, high) => Math.min(Math.max(real(v), real(low)), real(high)),
      math: (op, v) => (MATH[op] ? MATH[op](real(v)) : 0),
      /// 從 X 軸轉到 (x, y) 的角度，-180 到 180。
      angle: (x, y) => even(Math.atan2(real(y), real(x)) / TURN),
      is: (what, v, by) => (IS[what] ? IS[what](real(v), real(by)) : false),
      max: (a, b) => Math.max(real(a), real(b)),
      min: (a, b) => Math.min(real(a), real(b)),
      join: (...parts) => parts.map(shown).join(''),
      physics: (on) => order({ do: 'run', on }),
      /// 加上一個速度（mm/s），和物件多重無關。
      push(object, direction, speed) {
        const [axis, sign] = DIRECTIONS[direction];
        const by = [0, 0, 0];
        by[axis] = sign * number(speed, 0);
        order({ do: 'push', object, by });
      },
      setVelocity: (object, axis, v) => order({ do: 'velocity', object, axis: DIRECTIONS[axis][0], value: number(v, 0) }),
      /// 100 是地球的重力，往下。
      setGravity: (percent) => order({ do: 'gravity', percent: number(percent, 100) }),
      setBody: (object, moves) => order({ do: 'body', object, moves }),
      putBack: (object) => order({ do: 'back', object }),
      speed(object, axis) {
        const v = sensed.speeds[object] ?? [0, 0, 0];
        return axis === 'all' ? Math.hypot(...v) : v[DIRECTIONS[axis][0]];
      },
      touching: (a, b) => sensed.touching.some(([x, y]) => x === a && y === b),
      nodeValue: (id, axis) => (values[id] ? values[id][AXIS[axis]] : 0),
    };
    return run;
  }

  // ---------- 事件與執行 ----------

  function resume(task) {
    try {
      if (task.body.next().done) task.done = true;
    } catch (e) {
      task.done = true;
      errors.push({ block: task.run.block, message: String((e && e.message) || e) });
    }
  }

  function trigger(h, clock) {
    if (h.task && !h.task.done) {
      if (h.options.again !== 'restart') return;
      h.task.done = true;
      h.task.body.return();
    }
    steps.add(h.options.block);
    const run = newRun(clock);
    h.task = { run, body: h.body(run), done: false };
    tasks.push(h.task);
    resume(h.task);
  }

  function emit(kind, match) {
    for (const h of handlers) if (h.kind === kind && match(h.options)) trigger(h, now);
  }

  function hostEvent(e) {
    const has = (list, id) => (list || []).includes(id);
    if (e.type === 'key') emit('key', (o) => o.key === e.key);
    else if (e.type === 'hit') {
      const { objects: a, others: b } = e;
      emit('hit', (o) => (has(a, o.object) && has(b, o.other)) || (has(b, o.object) && has(a, o.other)));
    }
    else emit(e.type, (o) => has(e.objects, o.object));
  }

  function timers() {
    for (const h of handlers.filter((h) => h.kind === 'every')) {
      if (now < h.next - EPS) continue;
      trigger(h, h.next);
      // 畫面停頓過久時不補做漏掉的次數
      h.next = Math.max(h.next + h.options.seconds, now - h.options.seconds);
    }
  }

  /// 剛到達範圍的一端才算；停在那裡不重複觸發。
  function limits(first) {
    for (const h of handlers.filter((h) => h.kind === 'limit' && nodes[h.options.node])) {
      const axis = AXIS[h.options.axis];
      const dof = nodes[h.options.node].dofs[axis];
      const at = dof.kind === 'range' && Math.abs(values[h.options.node][axis] - dof[h.options.end]) < EPS;
      const reached = at && !h.at;
      h.at = at;
      if (reached && !first) trigger(h, now);
    }
  }

  function playTo(at) {
    if (!clip.playing) return;
    const { length, loop } = clips[clip.id];
    const t = Math.max(at - clip.start, 0);
    clip.time = loop && length > 0 ? t % length : Math.min(t, length);
    if (!loop && t >= length) clip.playing = false;
  }

  function clipState() {
    if (!clip) return null;
    playTo(now);
    return { id: clip.id, time: clip.time, released: clip.released.slice() };
  }

  function step(input) {
    now += input.dt;
    turns = 0;
    errors = [];
    commands = [];
    sensed = input.physics ?? sensed;
    steps.clear();
    const going = tasks.slice();
    held = input.held ?? null;
    for (const id of Object.keys(input.values || {})) if (values[id]) values[id] = input.values[id].slice();
    if (held && nodes[held]) {
      release(held);
      for (let axis = 0; axis < 6; axis++) owners.delete(`${held} ${axis}`);
    }
    const first = input.first === true;
    if (first) {
      limits(true);
      emit('start', () => true);
    }
    const said = messages;
    messages = [];
    for (const m of said) emit('message', (o) => o.message === m);
    for (const e of input.events || []) hostEvent(e);
    timers();
    for (const task of going) if (!task.done) resume(task);
    limits(false);
    for (let i = tasks.length - 1; i >= 0; i--) if (tasks[i].done) tasks.splice(i, 1);
    return {
      values,
      clip: clipState(),
      show: [...look.show],
      color: [...look.color],
      drag: [...look.drag],
      text,
      physics: commands,
      steps: [...steps],
      active: tasks.map((t) => t.run.block),
      errors,
    };
  }

  const api = {
    variables(names) {
      for (const id of Object.keys(names)) vars[id] = 0;
    },
    /// 同名的只認第一個。
    define(name, params, body) {
      if (!functions.has(name)) functions.set(name, { params, body });
    },
    on(kind, options, body) {
      handlers.push({ kind, options, body, task: null, at: false, next: options.seconds });
    },
  };
  const events = (kind) => handlers.filter((h) => h.kind === kind).map((h) => h.options.object);
  new Function('d123', `"use strict";\n${setup.code}`)(api);
  /// `clickable` 是點了會有反應的物件，畫面用來提示。
  return { step, clickable: events('click') };
}
