// Drawing123D 離線 HTML 檢視器（0.32.0，規劃 6.1）。
// 讀取同一份 HTML 內嵌的 GLB（base64）與設定，以 three.js 顯示並播放
// glTF animations。建置：tools/glb-viewer 下 `npm install && npm run build`，
// 輸出 crates/geom/assets/glb_viewer.js，由 geom::viewer_html 內嵌。
import {
  AnimationMixer,
  Box3,
  BufferAttribute,
  BufferGeometry,
  Color,
  DirectionalLight,
  HemisphereLight,
  LineBasicMaterial,
  LineSegments,
  LoopOnce,
  LoopRepeat,
  PMREMGenerator,
  PerspectiveCamera,
  Scene,
  Vector3,
  WebGLRenderer,
  ACESFilmicToneMapping,
  NoToneMapping,
  SRGBColorSpace,
} from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import { AskBox } from './ask.js';
import { CameraView, eyeOf, helpText } from './camera.js';
import { DragMode } from './drag.js';
import { Buttons, Stick } from './pad.js';
import { LogicPlayer } from './play.js';
import { Speaker } from './sound.js';

const LABELS = {
  'zh-TW': {
    play: '播放',
    pause: '暫停',
    replay: '重播',
    loop: '循環',
    clip: '段落',
    fit: '重設視角',
    none: '（沒有動畫）',
    error: '無法載入模型：',
    sep: '；',
    turn: '拖空白處轉視角',
    zoom: '兩指或滾輪縮放',
    space: '空白鍵播放或暫停',
    free: '自由拖動',
    physics: '即時物理',
    physicsHelp: '物件會掉落、碰撞',
    physicsError: '無法開始物理：',
    home: '回到原位',
    dragHelp: '拖動會亮起來的物件',
    logic: '互動',
    restart: '重新開始',
    answer: '確定',
    logicHelp: '點選或拖動會亮起來的物件',
    logicError: '執行積木時出錯：',
  },
  en: {
    play: 'Play',
    pause: 'Pause',
    replay: 'Replay',
    loop: 'Loop',
    clip: 'Clip',
    fit: 'Reset view',
    none: '(no animation)',
    error: 'Could not load the model: ',
    sep: '; ',
    turn: 'drag empty space to orbit',
    zoom: 'pinch or wheel to zoom',
    space: 'Space plays or pauses',
    free: 'Free dragging',
    physics: 'Live physics',
    physicsHelp: 'Objects fall and collide',
    physicsError: 'Could not start physics: ',
    home: 'Put back',
    dragHelp: 'Drag the objects that light up',
    logic: 'Interactive',
    restart: 'Restart',
    answer: 'OK',
    logicHelp: 'Click or drag the objects that light up',
    logicError: 'A block failed: ',
  },
};

function readConfig() {
  const el = document.getElementById('d123-config');
  try {
    return el ? JSON.parse(el.textContent) : {};
  } catch {
    return {};
  }
}

function readBytes(id) {
  const el = document.getElementById(id);
  const b64 = (el ? el.textContent : '').replace(/\s+/g, '');
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

// 段落選單裡「自由拖動」的值
const FREE = 'free';

/// 鍵盤事件 → 積木裡的按鍵名稱；沒有這個鍵時是 undefined。
function keyName(code) {
  const [, letter] = /^(?:Key|Digit|Numpad)([A-Z0-9])$/.exec(code) || [];
  return letter || { NumpadEnter: 'Enter' }[code] || (/^(Space|Enter|Arrow\w+)$/.test(code) ? code : undefined);
}

function fmt(t) {
  return (Math.round(t * 100) / 100).toFixed(2);
}

function main() {
  const cfg = readConfig();
  const L = LABELS[cfg.lang] || LABELS.en;
  const $ = (id) => document.getElementById(id);
  const canvasHost = $('d123-view');
  const clipSel = $('d123-clip');
  const playBtn = $('d123-play');
  const replayBtn = $('d123-replay');
  const loopBox = $('d123-loop');
  const slider = $('d123-time');
  const timeLabel = $('d123-time-label');
  const fitBtn = $('d123-fit');
  const homeBtn = $('d123-home');
  $('d123-loop-label').textContent = L.loop;
  $('d123-clip-label').textContent = L.clip;
  replayBtn.textContent = L.replay;
  fitBtn.textContent = L.fit;
  homeBtn.textContent = L.home;

  const renderer = new WebGLRenderer({ antialias: true, preserveDrawingBuffer: true });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.outputColorSpace = SRGBColorSpace;
  // 匯出樣式（0.33.5）：normal 一般模式（格線＋邊線、無環境反射），
  // render 渲染樣式（原本固定樣式，預設）。
  const normal = cfg.style === 'normal';
  renderer.toneMapping = normal ? NoToneMapping : ACESFilmicToneMapping;
  canvasHost.appendChild(renderer.domElement);

  const scene = new Scene();
  scene.background = new Color(normal ? 0xf4f7fa : 0xeef1f5);
  if (!normal) {
    const pmrem = new PMREMGenerator(renderer);
    scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
  }
  scene.add(new HemisphereLight(0xffffff, 0x8899aa, normal ? 1.1 : 0.6));
  const sun = new DirectionalLight(0xffffff, normal ? 1.6 : 1.2);
  sun.position.set(3, 6, 4);
  scene.add(sun);

  const camera = new PerspectiveCamera(40, 1, 0.001, 1000);
  const controls = new OrbitControls(camera, renderer.domElement);
  controls.enableDamping = true;
  const view = new CameraView(cfg.camera, camera, controls);

  const state = {
    root: null,
    clips: [],
    mixer: null,
    action: null,
    index: -1,
    rest: [],
    bounds: null,
    ready: false,
    error: null,
    /// 互動節點的拖動模式；檔案沒有節點時為 null
    drag: null,
    /// 開場鏡頭錄的時候為主的物件
    main: null,
    /// 執行積木；檔案沒有積木時為 null
    logic: null,
    /// 即時物理；檔案沒有物理時為 null
    physics: null,
  };

  function resize() {
    const w = canvasHost.clientWidth || window.innerWidth;
    const h = canvasHost.clientHeight || window.innerHeight;
    renderer.setSize(w, h, false);
    view.resize(w / Math.max(h, 1));
    // 玩家自己調不回來，轉了螢幕方向要重新對準
    if (state.root && view.fixed && view.fov == null && !view.follow) fit();
  }
  window.addEventListener('resize', resize);

  function saveRest() {
    state.rest = [];
    state.root.traverse((o) => {
      state.rest.push([o, o.position.clone(), o.quaternion.clone(), o.scale.clone()]);
    });
  }

  // 換段前把上一段控制過的節點還原成靜止姿態。
  function restoreRest() {
    for (const [o, p, q, s] of state.rest) {
      o.position.copy(p);
      o.quaternion.copy(q);
      o.scale.copy(s);
    }
  }

  function loopDefault(clip) {
    const mode = clip && clip.userData && clip.userData.d123_loop_mode;
    return mode === 'loop' || mode === 'ping_pong';
  }

  function applyLoop() {
    const a = state.action;
    if (!a) return;
    if (loopBox.checked) {
      a.setLoop(LoopRepeat, Infinity);
      a.clampWhenFinished = false;
    } else {
      a.setLoop(LoopOnce, 1);
      a.clampWhenFinished = true;
    }
  }

  function duration() {
    return state.action ? state.action.getClip().duration : 0;
  }

  function setPlaying(on) {
    playBtn.textContent = on ? L.pause : L.play;
    playBtn.dataset.playing = on ? '1' : '0';
  }

  function selectClip(i, autoplay) {
    if (!state.mixer) return;
    setDragging(false);
    if (state.action) {
      state.action.stop();
      state.mixer.uncacheAction(state.action.getClip());
    }
    restoreRest();
    state.index = i;
    state.action = null;
    const clip = state.clips[i];
    if (!clip) {
      slider.max = '0';
      slider.value = '0';
      timeLabel.textContent = '0.00 / 0.00 s';
      setPlaying(false);
      return;
    }
    const a = state.mixer.clipAction(clip);
    state.action = a;
    loopBox.checked = loopDefault(clip);
    applyLoop();
    a.reset();
    a.play();
    a.paused = !autoplay;
    state.mixer.update(0);
    slider.max = String(clip.duration);
    slider.step = String(Math.max(clip.duration / 1000, 0.001));
    setPlaying(!!autoplay);
    syncUi();
  }

  function setTime(t) {
    const a = state.action;
    if (!a) return;
    const d = duration();
    t = Math.min(Math.max(t, 0), d);
    if (!a.isRunning() && !a.paused) a.play();
    a.enabled = true;
    a.time = t;
    state.mixer.update(0);
    syncUi();
  }

  function play() {
    const a = state.action;
    if (!a) return;
    // 單次播放停在終點時，再按播放就從頭開始
    if (!loopBox.checked && a.time >= duration() - 1e-6) {
      a.reset();
    }
    a.enabled = true;
    a.paused = false;
    if (!a.isRunning()) a.play();
    setPlaying(true);
  }

  function pause() {
    if (state.action) state.action.paused = true;
    setPlaying(false);
  }

  function syncUi() {
    const d = duration();
    const t = state.action ? Math.min(state.action.time, d) : 0;
    slider.value = String(t);
    timeLabel.textContent = `${fmt(t)} / ${fmt(d)} s`;
  }

  // 拖動與播放共用同一個模型，一次只有一種在動；拖到的位置會留著。
  function setDragging(on) {
    if (!state.drag || state.drag.active === on) return;
    if (on) selectClip(-1, false);
    state.drag.setActive(on);
    if (!on) restoreRest();
    if (state.logic) on ? state.logic.start() : state.logic.stop();
    else if (state.physics && on) state.physics.reset();
    for (const el of [playBtn, replayBtn, loopBox, slider]) el.disabled = on;
    homeBtn.hidden = !on;
    $('d123-bar').dataset.drag = on ? '1' : '';
    const help = $('d123-help');
    const canDrag = cfg.interact.nodes.length > 0;
    const action = state.logic ? L.logicHelp : canDrag ? L.dragHelp : L.physicsHelp;
    help.textContent = on ? helpText(L, view, action) : playHelp();
    help.dataset.drag = on ? '1' : '';
  }

  const playHelp = () => helpText(L, view, null, state.clips.length > 0 && L.space);

  function addDragging(gltf) {
    state.drag = new DragMode({
      setup: cfg.interact,
      gltf,
      aim: (at, raycaster) => view.aim(at, raycaster, reach()),
      canvas: renderer.domElement,
      controls,
      onChange: (moved) => {
        homeBtn.disabled = !moved && !state.logic && !state.physics;
      },
    });
    if (state.physics) {
      state.drag.overlay = () => state.physics.moved();
      homeBtn.textContent = L.restart;
    }
    if (cfg.interact.logic) addLogic(gltf);
    if (state.clips.every((c) => c.userData.d123_logic_only)) {
      for (const el of document.querySelectorAll('#d123-bar .d123-anim')) el.hidden = true;
    } else {
      const opt = document.createElement('option');
      opt.value = FREE;
      opt.textContent = state.logic ? L.logic : state.physics ? L.physics : L.free;
      clipSel.prepend(opt);
      clipSel.value = FREE;
    }
    homeBtn.addEventListener('click', () => {
      if (state.logic) state.logic.start();
      else {
        state.physics?.reset();
        state.drag.home();
      }
      // 之後按空白鍵是給積木的，不是再按一次這個鈕
      homeBtn.blur();
    });
    setDragging(true);
  }

  function addLogic(gltf) {
    const box = new AskBox(L.answer, (id, value) => state.logic.answer(id, value));
    state.logic = new LogicPlayer({
      setup: cfg.interact,
      gltf,
      drag: state.drag,
      physics: state.physics,
      camera: {
        run: (orders, dt, scene) => view.run(orders, dt, scene) && syncCamera(),
        reset: (replay) => view.restart(fit, replay) && syncCamera(),
        me: () => view.me,
        walking: () => !!view.eyes,
        aim: (at) => view.sight(at),
        carry: (dt) => view.carry(dt),
      },
      pad: makePad(cfg.interact.logic.pad),
      speaker: cfg.interact.logic.sound ? new Speaker() : null,
      onText: (text) => {
        $('d123-text').textContent = text;
        $('d123-text').hidden = text === '';
      },
      onAsk: (ask) => box.show(ask),
      onError: (message) => {
        $('d123-msg').textContent = message === null ? '' : L.logicError + message;
      },
    });
    state.drag.logic = state.logic;
    homeBtn.textContent = L.restart;
  }

  /// 按著的鍵。
  const walking = new Set();

  /// 積木用到的搖桿與按鈕。
  function makePad(want) {
    const stick = want?.stick ? new Stick(canvasHost) : null;
    const buttons = new Buttons(canvasHost, want?.buttons ?? [], (name) => state.logic.press(name));
    const cross = want?.aim ? document.createElement('div') : null;
    if (cross) {
      cross.id = 'd123-aim';
      cross.hidden = true;
      canvasHost.append(cross);
    }
    return {
      /// 第一人稱時正中央的準星
      aim: (on) => {
        if (cross) cross.hidden = !on;
      },
      show: (on) => {
        stick?.show(on);
        buttons.show(on);
      },
      stick: () => {
        if (!stick) return undefined;
        const [right, up] = view.eyes ? walkKeys(stick.value) : stick.value;
        const [x, y] = view.ground([right, up]);
        return { right, up, x, y };
      },
    };
  }

  /// 第一人稱在電腦上也可以用 WASD 走。
  function walkKeys([right, up]) {
    const on = (code) => (walking.has(code) ? 1 : 0);
    const v = [right + on('KeyD') - on('KeyA'), up + on('KeyW') - on('KeyS')];
    return v.map((x) => x / Math.max(Math.hypot(...v), 1));
  }

  /// 物理做不起來時，其他內容照常。
  async function startPhysics() {
    try {
      const make = await window.d123Physics(readBytes('d123-physics'));
      state.physics = make(cfg.interact);
    } catch (e) {
      $('d123-msg').textContent = L.physicsError + ((e && e.message) || e);
    }
  }

  /// 積木開關玩家的操作後，按鈕與說明跟著改。
  function syncCamera() {
    fitBtn.hidden = view.fixed;
    const help = $('d123-help');
    help.textContent = help.dataset.drag ? helpText(L, view, L.logicHelp) : playHelp();
  }

  /// 開場鏡頭錄的時候為主的物件；沒有程式在跑時，播放要知道它在哪裡。
  function mainObject(gltf) {
    const node = cfg.camera?.start?.about?.node;
    let main = null;
    if (node != null) gltf.scene.traverse((o) => (main ??= gltf.parser.associations.get(o)?.nodes === node ? o : null));
    let hidden = false;
    let pushed = null;
    const box = () => main && new Box3().setFromObject(main);
    return {
      /// 錄製推著走的那一段（公尺）；畫完就退回，動畫段落才能照常設定它的位置。
      push: () => {
        const by = main && view.shifts.get(cfg.camera.start.about.object);
        if (!by) return;
        pushed = main.position.clone();
        const to = main.parent.localToWorld(main.position.clone()).add(new Vector3(...by));
        main.position.copy(main.parent.worldToLocal(to));
      },
      release: () => {
        if (pushed) main.position.copy(pushed);
        pushed = null;
      },
      center: () => box()?.getCenter(new Vector3()).toArray(),
      box: () => (main ? eyeOf(box()) : null),
      show: (on) => {
        // 沒變就不動，物件要不要畫還有程式在管
        if (main && hidden === on) main.visible = on;
        hidden = !on;
      },
    };
  }

  const logicOn = () => !!(state.logic && state.drag.active);

  // 相機框住所有段落播放過程中的範圍。
  function computeBounds() {
    const box = new Box3().setFromObject(state.root);
    for (let i = 0; i < state.clips.length; i++) {
      const a = state.mixer.clipAction(state.clips[i]);
      a.reset();
      a.play();
      a.paused = true;
      for (let k = 0; k <= 16; k++) {
        a.time = (state.clips[i].duration * k) / 16;
        state.mixer.update(0);
        state.root.updateMatrixWorld(true);
        box.union(new Box3().setFromObject(state.root));
      }
      a.stop();
      restoreRest();
    }
    state.bounds = box;
  }

  /// 模型對角線（公尺）。
  const reach = () => (state.bounds && !state.bounds.isEmpty() ? state.bounds.min.distanceTo(state.bounds.max) : 1);

  function fit() {
    const box = state.bounds || new Box3().setFromObject(state.root);
    if (box.isEmpty()) return;
    const c = box.getCenter(new Vector3());
    const r = Math.max(box.getSize(new Vector3()).length() * 0.5, 1e-4);
    // 直式畫面以較窄的水平視角為準，兩側才不會被切掉
    const half = (camera.fov * Math.PI) / 360;
    const dist = r / Math.sin(Math.min(half, Math.atan(Math.tan(half) * camera.aspect)));
    const dir = new Vector3(1, 0.8, 1.3).normalize();
    camera.position.copy(c).addScaledVector(dir, dist * 1.05);
    camera.near = Math.max(dist / 1000, 1e-5);
    camera.far = dist * 100;
    camera.updateProjectionMatrix();
    controls.target.copy(c);
    controls.update();
  }


  // 一般模式 overlay：地面格線＋物件邊線（面夾角 > 30° 的邊）。
  function addNormalOverlay(root, box) {
    const lineMat = new LineBasicMaterial({ color: 0x44586e });
    root.traverse((o) => {
      if (!o.isMesh || !o.geometry || !o.geometry.attributes.position) return;
      const pos = o.geometry.attributes.position;
      const idx = o.geometry.index;
      const triCount = idx ? idx.count / 3 : pos.count / 3;
      if (triCount > 200000) return;
      const edges = new Map();
      const pt = (i) => [pos.getX(i), pos.getY(i), pos.getZ(i)];
      const key = (a) => a.map((v) => Math.round(v * 1e5)).join(',');
      for (let f = 0; f < triCount; f++) {
        const ids = [0, 1, 2].map((k) => (idx ? idx.getX(f * 3 + k) : f * 3 + k));
        const [a, b, c] = ids.map(pt);
        const u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        const v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        const len = Math.hypot(n[0], n[1], n[2]) || 1;
        n = n.map((x) => x / len);
        const pts = [a, b, c];
        for (let e = 0; e < 3; e++) {
          const p1 = pts[e];
          const p2 = pts[(e + 1) % 3];
          const k1 = key(p1);
          const k2 = key(p2);
          const ek = k1 < k2 ? `${k1}|${k2}` : `${k2}|${k1}`;
          const rec = edges.get(ek);
          if (rec) rec.normals.push(n);
          else edges.set(ek, { p1, p2, normals: [n] });
        }
      }
      const out = [];
      for (const { p1, p2, normals } of edges.values()) {
        const sharp =
          normals.length === 1 ||
          normals.some(
            (n) =>
              n[0] * normals[0][0] + n[1] * normals[0][1] + n[2] * normals[0][2] < 0.866,
          );
        if (sharp) out.push(...p1, ...p2);
      }
      if (out.length === 0) return;
      const geo = new BufferGeometry();
      geo.setAttribute('position', new BufferAttribute(new Float32Array(out), 3));
      o.add(new LineSegments(geo, lineMat));
    });
    if (box && !box.isEmpty()) {
      const size = box.getSize(new Vector3());
      const center = box.getCenter(new Vector3());
      const span = Math.max(size.x, size.z, 0.01) * 1.6;
      const step = span / 20;
      const y = box.min.y;
      const grid = [];
      for (let i = 0; i <= 20; i++) {
        const t = -span / 2 + i * step;
        grid.push(center.x + t, y, center.z - span / 2, center.x + t, y, center.z + span / 2);
        grid.push(center.x - span / 2, y, center.z + t, center.x + span / 2, y, center.z + t);
      }
      const geo = new BufferGeometry();
      geo.setAttribute('position', new BufferAttribute(new Float32Array(grid), 3));
      scene.add(new LineSegments(geo, new LineBasicMaterial({ color: 0xb9c6d4 })));
    }
  }

  clipSel.addEventListener('change', () => {
    if (clipSel.value === FREE) setDragging(true);
    else selectClip(Number(clipSel.value), false);
  });
  playBtn.addEventListener('click', () => (playBtn.dataset.playing === '1' ? pause() : play()));
  replayBtn.addEventListener('click', () => {
    if (!state.action) return;
    state.action.reset();
    play();
  });
  loopBox.addEventListener('change', applyLoop);
  slider.addEventListener('input', () => {
    pause();
    setTime(Number(slider.value));
  });
  fitBtn.addEventListener('click', () => view.open() || fit());
  fitBtn.hidden = view.fixed;
  window.addEventListener('keyup', (e) => walking.delete(e.code));
  window.addEventListener('blur', () => walking.clear());
  window.addEventListener('keydown', (e) => {
    if (e.target === document.body && !e.ctrlKey && !e.metaKey && !e.altKey) walking.add(e.code);
    if (logicOn() && e.target === document.body) {
      const key = !e.repeat && !e.ctrlKey && !e.metaKey && !e.altKey && keyName(e.code);
      if (key) state.logic.key(key);
      if (/^(Space|Arrow)/.test(e.code)) e.preventDefault();
      return;
    }
    if (e.code === 'Space' && e.target === document.body) {
      e.preventDefault();
      playBtn.click();
    }
  });

  resize();
  let last = performance.now();
  function tick(now) {
    const dt = Math.min((now - last) / 1000, 0.1);
    last = now;
    if (state.mixer && state.action && !state.action.paused) {
      state.mixer.update(dt);
      syncUi();
    }
    if (logicOn()) state.logic.tick(dt);
    else if (state.ready) {
      const shifts = view.carry(dt);
      if (state.drag?.active) {
        const moved = state.drag.shift(shifts);
        if (state.physics) state.physics.step([], { dt, hidden: () => false, ...state.drag.driving() });
        if (moved || state.physics) state.drag.apply();
      } else state.main.push();
      view.run([], dt, state.main);
    }
    if (state.main) state.main.show(logicOn() || !view.me);
    if (state.drag) state.drag.tick(now);
    controls.update();
    view.project(reach());
    renderer.render(scene, camera);
    state.main?.release();
    requestAnimationFrame(tick);
  }

  // 測試與自動化用的介面
  window.d123Viewer = {
    get ready() {
      return state.ready;
    },
    get error() {
      return state.error;
    },
    clips: () => state.clips.map((c) => ({ name: c.name, duration: c.duration, extras: c.userData })),
    selectClip: (i) => selectClip(i, false),
    setTime,
    play,
    pause,
    camera: () => ({ pos: camera.position.toArray(), target: controls.target.toArray(), fov: camera.fov, flat: view.flat, roll: view.roll, playing: !!view.playback }),
    time: () => (state.action ? state.action.time : 0),
    playing: () => !!(state.action && !state.action.paused),
    interact: {
      values: () => state.drag && state.drag.values,
      set: (node, values) => state.drag.setValues(node, values),
      home: () => state.drag.home(),
      dragging: () => !!(state.drag && state.drag.active),
      logic: () => logicOn() && state.logic.look,
      physics: () => !!state.physics,
    },
    node: (name) => {
      const o = state.root && state.root.getObjectByName(name);
      if (!o) return null;
      o.updateWorldMatrix(true, false);
      const p = new Vector3().setFromMatrixPosition(o.matrixWorld);
      return { position: p.toArray(), quaternion: o.quaternion.toArray(), scale: o.scale.toArray(), world: o.matrixWorld.toArray() };
    },
  };

  const loader = new GLTFLoader();
  let buffer;
  try {
    buffer = readBytes('d123-glb').buffer;
  } catch (e) {
    state.error = String(e);
    $('d123-msg').textContent = L.error + e;
    return;
  }
  loader.parse(
    buffer,
    '',
    async (gltf) => {
      if (cfg.interact?.physics) await startPhysics();
      state.root = gltf.scene;
      scene.add(gltf.scene);
      state.clips = gltf.animations || [];
      // GLTFLoader 不帶 animation.extras，改由設定裡依段落順序提供
      const metas = cfg.clips || [];
      state.clips.forEach((c, i) => {
        c.userData = metas[i] || {};
      });
      saveRest();
      state.mixer = new AnimationMixer(gltf.scene);
      state.mixer.addEventListener('finished', () => {
        setPlaying(false);
        syncUi();
      });
      clipSel.innerHTML = '';
      if (state.clips.length === 0) {
        const opt = document.createElement('option');
        opt.textContent = L.none;
        clipSel.appendChild(opt);
        for (const el of [clipSel, playBtn, replayBtn, loopBox, slider]) el.disabled = true;
        // 只有鏡頭時沒有東西可播放
        if (cfg.camera) for (const el of document.querySelectorAll('#d123-bar .d123-anim')) el.hidden = true;
      } else {
        state.clips.forEach((c, i) => {
          if (c.userData.d123_logic_only) return;
          const opt = document.createElement('option');
          opt.value = String(i);
          opt.textContent = c.name || `#${i + 1}`;
          clipSel.appendChild(opt);
        });
      }
      computeBounds();
      if (normal) addNormalOverlay(gltf.scene, state.bounds);
      $('d123-help').textContent = playHelp();
      fit();
      state.main = mainObject(gltf);
      view.open();
      if (cfg.interact) addDragging(gltf);
      else if (state.clips.length > 0) selectClip(0, false);
      setPlaying(false);
      syncUi();
      state.ready = true;
      requestAnimationFrame(tick);
    },
    (err) => {
      state.error = String(err && err.message ? err.message : err);
      $('d123-msg').textContent = L.error + state.error;
    },
  );
}

main();
