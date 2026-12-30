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
  /// 同時最多幾個複製品；再多就拿掉最舊的。
  const MAX_COPIES = 200;
  /// 清單最多幾項、文字最多幾個字，一直加長的程式才不會把記憶體用完。
  const MAX_ITEMS = 100000;
  const MAX_TEXT = 1000000;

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
  /// 等使用者回答的問題，一次問一個。
  let questions = [];
  let asked = 0;
  /// 這一幀要物理做的事；沒用到物理積木時一直是空的。
  let commands = [];
  /// 這一幀要畫面移動鏡頭的事。
  let views = [];
  /// 這一幀要畫面複製或刪除的物件。
  let spawns = [];
  /// 這一幀要播或停的聲音。
  let sounds = [];
  /// 這一幀要換到哪個場景；第一個說的算。
  let leaving = null;
  /// 上一個場景帶來的變數（名稱 → 值），以及不帶進也不帶走的變數編號。
  const carried = setup.carried ?? {};
  const own = setup.own ?? [];
  let names = {};
  /// 還在的複製品，舊的在前。
  const copies = [];
  let made = 0;
  /// 外面量到的速度（物件 → [x, y, z]）與碰在一起的一對；第二項空白是地面。
  /// 畫面搖桿：往右、往上，與照鏡頭換成的 X、Y，都是 -1 到 1。
  let stick = { right: 0, up: 0, x: 0, y: 0 };
  /// 用搖桿推的物件 → 最快的速度，以及上一幀有沒有在推。
  const drives = new Map();
  let sensed = { speeds: {}, touching: [] };
  let clip = null;
  let held = null;
  let now = 0;
  let turns = 0;

  const number = (v, other) => (Number.isFinite(Number(v)) ? Number(v) : other);

  /// 沒有設定過的是 0；空值是使用者放的，照用。
  const orZero = (v) => (v === undefined ? 0 : v);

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
  const shown = (v) => flat(v, (x) => (typeof x === 'number' ? String(Math.round(x * 100) / 100) : String(x)));
  /// 拿來運算的文字，數字不四捨五入。
  const plain = (v) => flat(v, String);

  /// 清單寫成 `1,2,3`，空值是空白。清單可能裝著自己，所以限制層數與項數。
  function flat(v, one, deep = 0, left = { n: 10000 }) {
    if (v === null || v === undefined) return '';
    if (!Array.isArray(v)) return one(v);
    if (deep > 8) return '…';
    const out = [];
    for (const x of v) {
      if (--left.n < 0) {
        out.push('…');
        break;
      }
      out.push(flat(x, one, deep + 1, left));
    }
    return out.join(',');
  }

  /// 接起來之前先算長度。
  function glue(parts, by = '') {
    const size = parts.reduce((n, p) => n + p.length + by.length, 0);
    if (size > MAX_TEXT) throw new Error('文字太長 (text is too long)');
    return parts.join(by);
  }

  function list(v) {
    if (!Array.isArray(v)) throw new Error('這不是清單，先用「建立清單」設定變數 (not a list)');
    return v;
  }

  /// 顏色寫成 `#rrggbb`，和 Blockly 相同。
  function hex(v) {
    if (typeof v !== 'string' || !/^#[0-9a-f]{6}$/i.test(v)) throw new Error('這不是顏色，要接顏色積木 (not a color)');
    return v.toLowerCase();
  }

  const hexOf = (parts) => `#${parts.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;

  function room(count) {
    if (count > MAX_ITEMS) throw new Error('清單太長 (list is too long)');
  }

  /// 第幾個換成從 0 開始的位置；可能超出範圍，由呼叫端處理。
  function place(size, where, at) {
    const n = Math.trunc(number(at, 0));
    if (where === 'FROM_START') return n - 1;
    if (where === 'FROM_END') return size - n;
    if (where === 'RANDOM') return Math.floor(Math.random() * size);
    return where === 'LAST' ? size - 1 : 0;
  }

  /// 頭尾兩個都包含。
  const part = (v, where1, at1, where2, at2) =>
    v.slice(Math.max(place(v.length, where1, at1), 0), Math.max(place(v.length, where2, at2) + 1, 0));

  const CASE = {
    UPPERCASE: (t) => t.toUpperCase(),
    LOWERCASE: (t) => t.toLowerCase(),
    TITLECASE: (t) => t.replace(/\S+/g, (w) => w[0].toUpperCase() + w.slice(1).toLowerCase()),
  };

  const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  const SORT = {
    NUMERIC: (a, b) => compare(real(a), real(b)),
    TEXT: (a, b) => compare(plain(a), plain(b)),
    IGNORE_CASE: (a, b) => compare(plain(a).toLowerCase(), plain(b).toLowerCase()),
  };

  const total = (v) => v.reduce((sum, x) => sum + real(x), 0);
  /// 空的清單：總和是 0，其他沒有答案，是空值。
  const ON_LIST = {
    SUM: total,
    MIN: (v) => v.reduce((a, x) => Math.min(a, real(x)), Infinity),
    MAX: (v) => v.reduce((a, x) => Math.max(a, real(x)), -Infinity),
    AVERAGE: (v) => total(v) / v.length,
    MEDIAN(v) {
      const s = v.map(real).sort(compare);
      const half = s.length >> 1;
      return s.length % 2 ? s[half] : (s[half - 1] + s[half]) / 2;
    },
    /// 出現最多次的，可能不只一個。
    MODE(v) {
      const count = new Map();
      for (const x of v) count.set(x, (count.get(x) ?? 0) + 1);
      const most = [...count.values()].reduce((a, n) => Math.max(a, n), 0);
      return [...count].filter(([, n]) => n === most).map(([x]) => x);
    },
    STD_DEV(v) {
      const mean = total(v) / v.length;
      return tidy(Math.sqrt(v.reduce((sum, x) => sum + (real(x) - mean) ** 2, 0) / v.length));
    },
    RANDOM: (v) => v[Math.floor(Math.random() * v.length)],
  };

  /// 輸入法打的全形數字也看得懂。
  const typedNumber = (v) => number(v.replace(/[０-９．－＋]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0xfee0)), 0);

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

  /// 鏡頭由畫面移動，這裡只交代要做什麼，並等同樣的時間。`late` 是指令已經晚了多久。
  function* camera(run, order, secs) {
    const s = Math.max(number(secs, 0), 0);
    views.push({ ...order, secs: s, late: Math.max(now - run.clock, 0) });
    yield* until(run, run.clock + s);
  }

  /// 拿掉一個複製品，或這個物件和它全部的複製品。
  function remove(name) {
    // 複製品裡的某一塊代表整個複製品
    const what = name.startsWith('@') ? name.split('/')[0] : name;
    const mine = (id) => id === what || id.startsWith(`${what}/`);
    for (let i = copies.length - 1; i >= 0; i--) {
      const { id, object } = copies[i];
      if (id !== what && object !== what) continue;
      copies.splice(i, 1);
      for (const map of [look.show, look.color, look.drag, drives]) {
        for (const key of [...map.keys()]) if (key === id || key.startsWith(`${id}/`)) map.delete(key);
      }
    }
    for (const key of [...drives.keys()]) if (mine(key)) drives.delete(key);
    spawns.push({ do: 'delete', object: what });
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
    /// 「剛產生的／觸發的／另一個」換成真正的編號；這一串裡沒有的是 null，指令略過。
    const target = (name) => (name === '@new' ? run.newest : name === '@this' ? run.me : name === '@other' ? run.other : name);
    const at = (name, act) => {
      const id = target(name);
      if (id) act(id);
    };
    const run = {
      clock,
      newest: null,
      me: null,
      other: null,
      spawn: (object, where, x, y, z) => run.copy(object, where, { offset: [number(x, 0), number(y, 0), number(z, 0)] }),
      /// 從 `where` 朝鏡頭方向射出一個複製品，每秒 `speed` mm。
      shoot(object, where, speed) {
        order({ do: 'run', on: true });
        run.copy(object, where, { offset: [0, 0, 0], shoot: Math.max(number(speed, 0), 0) });
      },
      copy(object, where, how) {
        const near = target(where);
        if (!near) return;
        const id = `@${++made}`;
        spawns.push({ do: 'spawn', id, object, at: near, ...how });
        copies.push({ id, object });
        // 原本的物件藏著也看得到；之後再藏它，複製品一起藏
        put(look.show, id, true);
        run.newest = id;
        if (copies.length > MAX_COPIES) remove(copies[0].id);
      },
      remove: (name) => at(name, remove),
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
      show: (name, on) => at(name, (id) => put(look.show, id, on)),
      setColor: (name, color) => at(name, (id) => put(look.color, id, color)),
      paint: (name, v) => at(name, (id) => put(look.color, id, hex(v))),
      setDrag: (id, on) => put(look.drag, id, on),
      showText(v) {
        text = shown(v);
      },
      broadcast: (message) => {
        messages.push(message);
      },
      getVar: (id) => orZero(read(id)),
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
        calls.push(new Map(f.params.map((id, i) => [id, orZero(args[i])])));
        const out = yield* f.body(run);
        calls.pop();
        run.block = back;
        return orZero(out);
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
      join: (...parts) => glue(parts.map(shown)),
      /// 裡面的積木可能改清單，每次都重看長度。
      *each(id, v) {
        list(v);
        for (let i = 0; i < v.length; i++) {
          write(id, v[i]);
          yield;
        }
      },
      /// 顯示問題並等回答；取消或這一串重新開始時不留下問題。
      *ask(message, wantsNumber) {
        const q = { id: ++asked, text: shown(message), number: wantsNumber };
        questions.push(q);
        try {
          while (q.answer === undefined) yield;
        } finally {
          questions = questions.filter((x) => x !== q);
        }
        run.clock = now;
        return wantsNumber ? typedNumber(q.answer) : q.answer;
      },
      size: (v) => (Array.isArray(v) ? v : plain(v)).length,
      appendText: (id, v) => write(id, glue([read(id) === 0 ? '' : plain(read(id)), shown(v)])),
      /// 第幾個字；找不到是 0。
      textFind: (v, what, end) => (end === 'LAST' ? plain(v).lastIndexOf(plain(what)) : plain(v).indexOf(plain(what))) + 1,
      textAt: (v, where, at) => plain(v)[place(plain(v).length, where, at)] ?? '',
      textPart: (v, ...range) => part(plain(v), ...range),
      textCase: (v, how) => (CASE[how] ? CASE[how](plain(v)) : plain(v)),
      textTrim: (v, side) => (side === 'LEFT' ? plain(v).trimStart() : side === 'RIGHT' ? plain(v).trimEnd() : plain(v).trim()),
      textCount: (v, what) => (plain(what) === '' ? 0 : plain(v).split(plain(what)).length - 1),
      textReplace: (v, from, to) => (plain(from) === '' ? plain(v) : glue(plain(v).split(plain(from)), plain(to))),
      textReverse: (v) => [...plain(v)].reverse().join(''),
      colorRandom: () => hexOf([0, 0, 0].map(() => Math.floor(Math.random() * 256))),
      /// 紅綠藍各 0 到 100。
      colorRgb: (...parts) => hexOf(parts.map((v) => Math.min(Math.max(real(v), 0), 100) * 2.55)),
      /// 比例 0 是第一個顏色，1 是第二個。
      colorBlend(a, b, ratio) {
        const t = Math.min(Math.max(real(ratio), 0), 1);
        const [from, to] = [hex(a), hex(b)].map((c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16)));
        return hexOf(from.map((v, i) => v * (1 - t) + to[i] * t));
      },
      textSplit(v, by) {
        const out = plain(v).split(plain(by));
        room(out.length);
        return out;
      },
      listJoin: (v, by) => glue(list(v).map(plain), plain(by)),
      listRepeat(item, times) {
        const n = Math.max(Math.trunc(number(times, 0)), 0);
        room(n);
        return new Array(n).fill(item);
      },
      listAt(v, mode, where, at) {
        const i = place(list(v).length, where, at);
        if (i < 0 || i >= v.length) return null;
        return mode === 'GET' ? v[i] : v.splice(i, 1)[0];
      },
      /// 設定超過尾端的位置時，中間補空值；插入超過時接在最後。
      listSet(v, mode, where, at, item) {
        const i = place(list(v).length, where, at);
        if (mode === 'INSERT') {
          room(v.length + 1);
          v.splice(where === 'LAST' ? v.length : Math.min(Math.max(i, 0), v.length), 0, item);
        } else if (i >= 0) {
          room(i + 1);
          while (v.length < i) v.push(null);
          v[i] = item;
        }
      },
      listFind: (v, what, end) => (end === 'LAST' ? list(v).lastIndexOf(what) : list(v).indexOf(what)) + 1,
      listPart: (v, ...range) => part(list(v), ...range),
      listReverse: (v) => list(v).slice().reverse(),
      listSort: (v, how, way) => list(v).slice().sort((a, b) => (SORT[how] ? SORT[how](a, b) : 0) * number(way, 1)),
      listMath(op, v) {
        if (!list(v).length && op !== 'SUM' && op !== 'MODE') return null;
        return ON_LIST[op] ? ON_LIST[op](v) : 0;
      },
      cameraTo: (shot, secs) => camera(run, { do: 'shot', shot }, secs),
      /// 等整段播完；沒有錄移動的鏡頭是 0 秒，直接換過去
      cameraPlay: (shot) => camera(run, { do: 'play', shot }, setup.shots?.[shot]?.secs ?? 0),
      cameraLook: (object, secs) => camera(run, { do: 'look', object }, secs),
      cameraZoom: (times, secs) => camera(run, { do: 'zoom', times: number(times, 1) }, secs),
      cameraPlayer: (what, on) => views.push({ do: 'player', what, on }),
      cameraFollow: (object, side) => views.push({ do: 'follow', object, side }),
      cameraStay: () => views.push({ do: 'stay' }),
      /// 同一幀裡同樣的音效只播一次，才不會疊成很大聲。
      playSound(sound) {
        if (!sounds.some((s) => s.do === 'play' && s.sound === sound)) sounds.push({ do: 'play', sound });
      },
      goScene(entry, secs) {
        if (!entry || leaving) return;
        const kept = Object.keys(names).filter((id) => !own.includes(id)).map((id) => [names[id], vars[id]]);
        leaving = { entry, secs: Math.max(number(secs, 0), 0), vars: Object.fromEntries(kept) };
      },
      playMusic: (sound) => sounds.push({ do: 'music', sound }),
      stopSound: (what) => sounds.push({ do: 'stop', what }),
      soundVolume: (what, percent) => sounds.push({ do: 'volume', what, percent: Math.min(Math.max(number(percent, 100), 0), 100) }),
      stick: (way) => stick[way] ?? 0,
      stickDrive: (object, speed) => drives.set(object, { ...drives.get(object), speed: number(speed, 0) }),
      /// 一塊就能走：會動、站直、開始物理、搖桿推動，鏡頭放在它的眼睛。
      firstPerson(object, speed) {
        order({ do: 'body', object, moves: true });
        order({ do: 'walk', object });
        order({ do: 'run', on: true });
        drives.set(object, { ...drives.get(object), speed: number(speed, 0), walk: true });
        views.push({ do: 'follow', object, side: 'first' });
      },
      physics: (on) => order({ do: 'run', on }),
      /// 加上一個速度（mm/s），和物件多重無關。
      push(name, direction, speed) {
        const [axis, sign] = DIRECTIONS[direction];
        const by = [0, 0, 0];
        by[axis] = sign * number(speed, 0);
        at(name, (object) => order({ do: 'push', object, by }));
      },
      setVelocity: (name, axis, v) => at(name, (object) => order({ do: 'velocity', object, axis: DIRECTIONS[axis][0], value: number(v, 0) })),
      /// 100 是地球的重力，往下。
      setGravity: (percent) => order({ do: 'gravity', percent: number(percent, 100) }),
      setBody: (name, moves) => at(name, (object) => order({ do: 'body', object, moves })),
      putBack: (name) => at(name, (object) => order({ do: 'back', object })),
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

  /// `who` 是觸發的物件與碰到的另一個。
  function trigger(h, clock, who) {
    if (h.task && !h.task.done) {
      if (h.options.again !== 'restart') return;
      h.task.done = true;
      h.task.body.return();
    }
    steps.add(h.options.block);
    const run = newRun(clock);
    run.me = who?.me ?? null;
    run.other = who?.other ?? null;
    h.task = { run, body: h.body(run), done: false };
    tasks.push(h.task);
    resume(h.task);
  }

  /// 觸發的是哪一個：複製品是它自己的編號；原物件加 `!`，指令才不會連複製品一起做。
  const which = (list, id) => (list[0]?.startsWith('@') ? list[0] : `${id}!`);

  function emit(kind, match) {
    for (const h of handlers) {
      const who = h.kind === kind && match(h.options);
      if (who) trigger(h, now, who);
    }
  }

  function hostEvent(e) {
    const has = (list, id) => (list || []).includes(id);
    if (e.type === 'answer') {
      const q = questions.find((q) => q.id === e.id);
      if (q) q.answer = e.value;
    } else if (e.type === 'button') emit('button', (o) => o.name === e.name);
    else if (e.type === 'key') emit('key', (o) => o.key === e.key);
    else if (e.type === 'zone') {
      emit('zone', (o) => o.zone === e.zone && o.inside === e.inside && has(e.objects, o.object) && { me: which(e.objects, o.object) });
    } else if (e.type === 'hit') {
      const { objects: a, others: b } = e;
      emit('hit', (o) => {
        if (has(a, o.object) && has(b, o.other)) return { me: which(a, o.object), other: which(b, o.other) };
        return has(b, o.object) && has(a, o.other) && { me: which(b, o.object), other: which(a, o.other) };
      });
    }
    else emit(e.type, (o) => has(e.objects, o.object) && { me: which(e.objects, o.object) });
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

  /// 放開搖桿時停一次，之後就不管它，才不會擋住滾動或別的推力；走路的沒有摩擦力，要一直站住。
  function drive() {
    for (const [object, d] of drives) {
      const on = d.speed !== 0 && (stick.x !== 0 || stick.y !== 0);
      if (on || d.on || d.walk) [stick.x, stick.y].forEach((v, axis) => order({ do: 'velocity', object, axis, value: on ? v * d.speed : 0 }));
      d.on = on;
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
    views = [];
    spawns = [];
    sounds = [];
    leaving = null;
    sensed = input.physics ?? sensed;
    stick = input.stick ?? stick;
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
    drive();
    for (let i = tasks.length - 1; i >= 0; i--) if (tasks[i].done) tasks.splice(i, 1);
    return {
      values,
      clip: clipState(),
      show: [...look.show],
      color: [...look.color],
      drag: [...look.drag],
      text,
      ask: questions[0] ? { id: questions[0].id, text: questions[0].text, number: questions[0].number } : null,
      physics: commands,
      camera: views,
      objects: spawns,
      sounds,
      scene: leaving,
      steps: [...steps],
      active: tasks.map((t) => t.run.block),
      errors,
    };
  }

  const api = {
    variables(list) {
      names = list;
      for (const id of Object.keys(names)) vars[id] = own.includes(id) ? 0 : (carried[names[id]] ?? 0);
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
