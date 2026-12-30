// Drawing123D 離線 HTML 檢視器（0.32.0，規劃 6.1）。
// 讀取同一份 HTML 內嵌的 GLB（base64）與設定，以 three.js 顯示並播放
// glTF animations。建置：tools/glb-viewer 下 `npm install && npm run build`，
// 輸出 crates/geom/assets/glb_viewer.js，由 geom::viewer_html 內嵌。
// 這一檔是共用的外殼：畫布、燈光與切換場景；每個場景的內容在 stage.js。
import {
  ACESFilmicToneMapping,
  Color,
  DirectionalLight,
  HemisphereLight,
  NoToneMapping,
  PMREMGenerator,
  SRGBColorSpace,
  Scene,
  WebGLRenderer,
} from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import { Curtain } from './curtain.js';
import { readBytes, readConfig, readGlb } from './embedded.js';
import { Guide } from './guide.js';
import { audible, waves } from './guide_sound.js';
import { LABELS } from './labels.js';
import { Speaker } from './sound.js';
import { Stage } from './stage.js';
import { findPlace } from './places.js';

const $ = (id) => document.getElementById(id);

/// 匯出樣式（0.33.5）：一般模式（無環境反射）或渲染樣式。
function makeWorld(normal) {
  const renderer = new WebGLRenderer({ antialias: true, preserveDrawingBuffer: true });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.outputColorSpace = SRGBColorSpace;
  renderer.toneMapping = normal ? NoToneMapping : ACESFilmicToneMapping;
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
  return { renderer, scene };
}

class Viewer {
  constructor() {
    const cfg = readConfig();
    this.lang = cfg.lang;
    this.labels = LABELS[cfg.lang] || LABELS.en;
    this.normal = cfg.style === 'normal';
    /// 只有一個場景的檔案，場景的設定就寫在最外層
    this.scenes = cfg.scenes ?? [cfg];
    this.first = cfg.start ?? 0;
    this.host = $('d123-view');
    Object.assign(this, makeWorld(this.normal));
    this.host.append(this.renderer.domElement);
    this.curtain = new Curtain(this.host);
    // 瀏覽器要使用者碰過畫面才出聲，所以每個場景共用同一個
    const heard = this.scenes.some((s) => s.interact?.logic?.sound) || (cfg.guide && audible(cfg.guide));
    this.speaker = heard ? new Speaker(cfg.guide && waves(cfg.guide)) : null;
    this.stage = null;
    this.index = -1;
    this.error = null;
    /// 換場景的途中，遊戲停住
    this.busy = false;
    /// 只有最後一次要求的場景會顯示
    this.turn = 0;
    this.guide = cfg.guide ? this.makeGuide(cfg.guide) : null;
    this.fillBar();
    window.addEventListener('resize', () => this.resize());
    // 播放列在手機上可能變成兩排，畫面讓出位置
    new ResizeObserver(() => this.resize()).observe($('d123-bar'));
    this.resize();
  }

  fillBar() {
    const L = this.labels;
    const text = { 'loop-label': L.loop, 'clip-label': L.clip, replay: L.replay, fit: L.fit, home: L.home, 'scene-label': L.scene };
    for (const [id, label] of Object.entries(text)) $(`d123-${id}`).textContent = label;
    if (this.scenes.length < 2) return;
    this.menu = $('d123-scene');
    this.menu.parentElement.hidden = false;
    $('d123-bar').dataset.many = '1';
    this.scenes.forEach((s, i) => this.menu.add(new Option(s.name || `#${i + 1}`, String(i))));
    this.menu.addEventListener('change', () => {
      this.go(Number(this.menu.value));
      // 之後的按鍵是給積木的
      this.menu.blur();
    });
  }

  /// 解說時換場景走同一條路，只是不跑積木；結束後照一般方式重新打開眼前的場景。
  makeGuide(guide) {
    const again = document.createElement('button');
    again.type = 'button';
    again.textContent = this.labels.guide;
    again.addEventListener('click', () => {
      again.blur();
      this.guide.open();
    });
    $('d123-bar').append(again);
    return new Guide({
      guide,
      lang: this.lang,
      speaker: this.speaker,
      host: this.host,
      go: (index) => this.go(index),
      stage: () => (this.busy || !this.stage?.quiet ? null : this.stage),
      leave: () => this.go(this.guide.run.step.scene),
    });
  }

  resize() {
    this.host.style.bottom = `${$('d123-bar').offsetHeight}px`;
    const w = this.host.clientWidth || window.innerWidth;
    const h = this.host.clientHeight || window.innerHeight;
    this.renderer.setSize(w, h, false);
    this.stage?.resize(w / Math.max(h, 1));
  }

  /// 物理做不起來時，其他內容照常。
  physics() {
    this.engine ??= window.d123Physics(readBytes('d123-physics'));
    return this.engine.catch((e) => {
      this.warn = this.labels.physicsError + ((e && e.message) || e);
      return null;
    });
  }

  async load(cfg) {
    const [gltf, makePhysics] = await Promise.all([
      new Promise((done, fail) => new GLTFLoader().parse(readGlb(cfg), '', done, fail)),
      cfg.interact?.physics && !this.guide?.on ? this.physics() : null,
    ]);
    return { gltf, makePhysics };
  }

  /// 換成第 `index` 個場景；`arrival` 是從哪個入口進來、帶著哪些變數。
  show(index, { gltf, makePhysics }, arrival = null) {
    this.stage?.dispose();
    $('d123-msg').textContent = '';
    this.index = index;
    if (this.menu) this.menu.value = String(index);
    const quiet = !!this.guide?.on;
    this.stage = new Stage({
      index, quiet,
      cfg: this.scenes[index], gltf, makePhysics, arrival,
      labels: this.labels, normal: this.normal, speaker: this.speaker,
      many: !!(this.menu || this.guide), canvas: this.renderer.domElement, host: this.host, scene: this.scene,
      onGo: (go) => this.travel(go),
      // 走過場景之後重新開始，是從開場場景重來
      onRestart: () => arrival && (this.go(this.first), true),
    });
    if (quiet) this.guide.arrive(this.stage);
    if (this.warn) $('d123-msg').textContent = this.warn;
  }

  /// 積木要換場景。
  travel({ entry, secs, vars }) {
    const to = findPlace(this.scenes, entry);
    if (to) this.go(to.index, { entry: to.entry, vars }, secs);
    else $('d123-msg').textContent = this.labels.noScene;
  }

  /// 淡出、換場景、淡入。
  async go(index, arrival = null, secs = 0.4) {
    const turn = ++this.turn;
    this.busy = true;
    try {
      const [next] = await Promise.all([this.load(this.scenes[index]), this.curtain.close(secs / 2)]);
      if (turn !== this.turn) return;
      this.show(index, next, arrival);
    } catch (e) {
      if (turn === this.turn) this.fail(e);
    }
    if (turn !== this.turn) return;
    this.busy = false;
    await this.curtain.open(secs / 2);
  }

  fail(e) {
    this.error = String((e && e.message) || e);
    $('d123-msg').textContent = this.labels.error + this.error;
  }

  async run() {
    try {
      // 有解說的檔案，打開就從解說開始
      this.guide?.begin();
      const first = this.guide?.run.step.scene ?? this.first;
      this.show(first, await this.load(this.scenes[first]));
    } catch (e) {
      this.fail(e);
      return;
    }
    this.last = performance.now();
    requestAnimationFrame((now) => this.tick(now));
  }

  tick(now) {
    const dt = Math.min(Math.max((now - this.last) / 1000, 0), 0.1);
    this.last = now;
    if (!this.busy) {
      this.stage.tick(dt, now);
      this.guide?.tick(dt);
    }
    this.renderer.render(this.scene, this.stage.camera);
    this.stage.drawn();
    requestAnimationFrame((next) => this.tick(next));
  }
}

/// 測試與自動化用的介面。
function automation(viewer) {
  const s = () => viewer.stage;
  return {
    get ready() {
      return !!s() && !viewer.busy;
    },
    get error() {
      return viewer.error;
    },
    scene: () => viewer.index,
    showScene: (i) => viewer.go(i),
    clips: () => s().bar.clips.map((c) => ({ name: c.name, duration: c.duration, extras: c.userData })),
    selectClip: (i) => s().pick(i),
    setTime: (t) => s().bar.setTime(t),
    play: () => s().bar.play(),
    pause: () => s().bar.pause(),
    camera: () => {
      const { camera, controls, view } = s();
      return { pos: camera.position.toArray(), target: controls.target.toArray(), fov: camera.fov, flat: view.flat, roll: view.roll, playing: !!view.playback };
    },
    time: () => s().bar.action?.time ?? 0,
    playing: () => !!(s().bar.action && !s().bar.action.paused),
    interact: {
      values: () => s().drag && s().drag.values,
      set: (node, values) => s().drag.setValues(node, values),
      home: () => s().drag.home(),
      dragging: () => !!s().drag?.active,
      logic: () => s().logicOn && s().logic.look,
      physics: () => !!s().physics,
    },
    node: (name) => s()?.node(name) ?? null,
    guide: viewer.guide,
  };
}

const viewer = new Viewer();
window.d123Viewer = automation(viewer);
viewer.run();
