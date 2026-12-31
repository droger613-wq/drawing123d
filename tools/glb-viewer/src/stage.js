// 畫面上的一個場景：模型、播放、拖動、積木、物理與鏡頭。換場景時整個丟掉，再做一個新的。
import { Box3, PerspectiveCamera, Vector3 } from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { Acts, loosen, stiffen } from './acts.js';
import { arrive } from './arrive.js';
import { AskBox } from './ask.js';
import { CameraView, helpText } from './camera.js';
import { ClipBar } from './clip_bar.js';
import { DragMode } from './drag.js';
import { Keys } from './keys.js';
import { mainObject } from './main_object.js';
import { addNormalOverlay } from './overlay.js';
import { Buttons, Stick } from './pad.js';
import { LogicPlayer } from './play.js';

const $ = (id) => document.getElementById(id);

export class Stage {
  /// `cfg` 是這個場景的設定，`gltf` 是剛讀好、還沒人用過的模型。
  /// `makePhysics` 是準備好的物理引擎；沒有物理或做不起來時是 null。
  /// `arrival` 是從哪個入口進來、帶著哪些變數；直接打開時是 null。
  /// `index` 是第幾個場景；`quiet` 為真時只給人看（解說用），不能拖、不跑積木與物理。
  constructor({ cfg, gltf, labels, normal, canvas, host, scene, makePhysics, speaker, many, arrival, index, quiet, onGo, onRestart }) {
    this.labels = labels;
    this.host = host;
    this.scene = scene;
    this.root = gltf.scene;
    this.gltf = gltf;
    Object.assign(this, { index, quiet: !!quiet });
    /// 正在解說的那一步
    this.tour = null;
    /// 解說裡人物的演出
    this.acts = quiet && cfg.acts ? new Acts(gltf, cfg.acts) : null;
    (quiet ? loosen : stiffen)(gltf);
    this.onGo = onGo;
    this.onRestart = onRestart;
    this.end = new AbortController();
    const { signal } = this.end;
    this.setup = quiet ? null : (arrive(gltf, cfg.interact, arrival?.entry) ?? null);
    if (arrival && this.setup?.logic) this.setup = { ...this.setup, logic: { ...this.setup.logic, carried: arrival.vars } };
    this.camera = new PerspectiveCamera(40, 1, 0.001, 1000);
    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.enableDamping = true;
    // 解說的每一步自己帶鏡頭，不用開場鏡頭與操作限制
    const shots = quiet ? null : cfg.camera;
    this.view = new CameraView(shots, this.camera, this.controls);
    /// 拖動模式、執行積木、即時物理；檔案沒有時是 null
    this.drag = this.logic = this.physics = null;
    if (this.setup?.physics && makePhysics) this.physics = makePhysics(this.setup);
    scene.add(this.root);
    this.bar = new ClipBar({
      labels, gltf, metas: cfg.clips, signal,
      // 只有鏡頭、解說或看場景時，沒有動畫就不放播放列
      optional: many || !!cfg.camera,
      onPick: (i) => (i === null ? this.setDragging(true) : this.pick(i)),
    });
    this.keys = new Keys({ signal, logic: () => (this.logicOn ? this.logic : null), onSpace: () => quiet || $('d123-play').click() });
    this.bounds = this.bar.bounds();
    this.grid = normal ? addNormalOverlay(this.root, this.bounds) : null;
    if (this.grid) scene.add(this.grid);
    this.resize(host.clientWidth / Math.max(host.clientHeight, 1));
    this.listen(signal);
    this.syncCamera();
    this.fit();
    /// 開場鏡頭錄的時候為主的物件
    this.main = mainObject(gltf, shots?.start, this.view);
    this.view.open();
    this.bar.setPlaying(false);
    if (this.setup) this.addDragging(gltf, canvas, speaker);
    else this.bar.pick(this.bar.first);
  }

  listen(signal) {
    const fit = $('d123-fit');
    const home = $('d123-home');
    fit.addEventListener('click', () => this.view.open() || this.fit(), { signal });
    home.addEventListener('click', () => {
      this.restart();
      // 之後按空白鍵是給積木的，不是再按一次這個鈕
      home.blur();
    }, { signal });
    home.hidden = true;
    home.textContent = this.labels.home;
    $('d123-bar').dataset.drag = $('d123-help').dataset.drag = '';
  }

  restart() {
    // 從別的場景走進來的，由外面決定從哪裡重來
    if (this.onRestart?.()) return;
    if (this.logic) {
      this.logic.start();
      return;
    }
    this.physics?.reset();
    this.drag.home();
  }

  // ---------- 解說 ----------

  setTour(tour) {
    this.tour?.dispose();
    this.tour = tour;
  }

  /// 換成跟著另一個物件；原來藏起來的主角畫回來。
  follow(main) {
    this.main?.show(true);
    this.main = main;
  }

  /// 模型檔第 `node` 個節點。
  byGlb(node) {
    let found = null;
    this.root.traverse((o) => (found ??= this.gltf.parser.associations.get(o)?.nodes === node ? o : null));
    return found;
  }

  /// 不再使用：聲音、物理、畫面上的東西與監聽全部收掉。
  dispose() {
    this.setTour(null);
    this.logic?.stop();
    this.end.abort();
    this.physics?.live.free();
    this.controls.dispose();
    this.bar.mixer.stopAllAction();
    for (const o of [this.root, this.grid]) if (o) this.discard(o);
  }

  discard(root) {
    this.scene.remove(root);
    root.traverse((o) => {
      o.geometry?.dispose();
      o.skeleton?.dispose();
      if (!o.material) return;
      for (const v of Object.values(o.material)) if (v?.isTexture) v.dispose();
      o.material.dispose();
    });
  }

  resize(aspect) {
    this.view.resize(aspect);
    // 玩家自己調不回來，轉了螢幕方向要重新對準
    if (this.main && this.view.fixed && this.view.fov == null && !this.view.follow) this.fit();
  }

  pick(i) {
    this.setDragging(false);
    this.bar.pick(i);
  }

  get logicOn() {
    return !!(this.logic && this.drag.active);
  }

  /// 拖動與播放共用同一個模型，一次只有一種在動；拖到的位置會留著。
  setDragging(on) {
    if (!this.drag || this.drag.active === on) return;
    if (on) this.bar.pick(-1);
    this.drag.setActive(on);
    if (!on) this.bar.restoreRest();
    if (this.logic) on ? this.logic.start() : this.logic.stop();
    else if (this.physics && on) this.physics.reset();
    for (const el of this.bar.controls) el.disabled = on;
    $('d123-home').hidden = !on;
    $('d123-bar').dataset.drag = $('d123-help').dataset.drag = on ? '1' : '';
    this.syncHelp();
  }

  syncHelp() {
    const { labels: L, view } = this;
    const canDrag = this.setup?.nodes.length > 0;
    const action = this.logic ? L.logicHelp : canDrag ? L.dragHelp : L.physicsHelp;
    const playing = helpText(L, view, null, this.bar.clips.length > 0 && L.space);
    $('d123-help').textContent = this.drag?.active ? helpText(L, view, action) : playing;
  }

  /// 積木開關玩家的操作後，按鈕與說明跟著改。
  syncCamera() {
    $('d123-fit').hidden = this.view.fixed;
    this.syncHelp();
  }

  addDragging(gltf, canvas, speaker) {
    const L = this.labels;
    const home = $('d123-home');
    this.drag = new DragMode({
      setup: this.setup,
      gltf,
      aim: (at, raycaster) => this.view.aim(at, raycaster, this.reach()),
      canvas,
      controls: this.controls,
      signal: this.end.signal,
      onChange: (moved) => {
        home.disabled = !moved && !this.logic && !this.physics;
      },
    });
    if (this.physics) this.drag.overlay = () => this.physics.moved();
    if (this.setup.logic) this.addLogic(gltf, speaker);
    if (this.logic || this.physics) home.textContent = L.restart;
    this.bar.addFree(this.logic ? L.logic : this.physics ? L.physics : L.free);
    this.setDragging(true);
  }

  addLogic(gltf, speaker) {
    const { setup, view, labels: L } = this;
    const box = new AskBox(L.answer, (id, value) => this.logic.answer(id, value), this.end.signal);
    this.logic = new LogicPlayer({
      setup,
      gltf,
      drag: this.drag,
      physics: this.physics,
      camera: {
        run: (orders, dt, scene) => view.run(orders, dt, scene) && this.syncCamera(),
        reset: (replay) => view.restart(() => this.fit(), replay) && this.syncCamera(),
        me: () => view.me,
        walking: () => !!view.eyes,
        aim: (at) => view.sight(at),
        carry: (dt) => view.carry(dt),
      },
      pad: this.makePad(setup.logic.pad),
      speaker: setup.logic.sound ? speaker : null,
      onText: (text) => {
        $('d123-text').textContent = text;
        $('d123-text').hidden = text === '';
      },
      onAsk: (ask) => box.show(ask),
      onGo: (go) => this.onGo(go),
      onError: (message) => {
        $('d123-msg').textContent = message === null ? '' : L.logicError + message;
      },
    });
    this.drag.logic = this.logic;
  }

  /// 積木用到的搖桿與按鈕。
  makePad(want) {
    const { host, view } = this;
    const { signal } = this.end;
    const stick = want?.stick ? new Stick(host, signal) : null;
    const buttons = new Buttons(host, want?.buttons ?? [], (name) => this.logic.press(name), signal);
    const cross = want?.aim ? document.createElement('div') : null;
    if (cross) {
      cross.id = 'd123-aim';
      cross.hidden = true;
      host.append(cross);
      signal.addEventListener('abort', () => cross.remove());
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
        const [right, up] = view.eyes ? this.keys.walk(stick.value) : stick.value;
        const [x, y] = view.ground([right, up]);
        return { right, up, x, y };
      },
    };
  }

  /// 模型對角線（公尺）。
  reach() {
    return this.bounds.isEmpty() ? 1 : this.bounds.min.distanceTo(this.bounds.max);
  }

  fit() {
    const { camera, controls, bounds: box } = this;
    if (box.isEmpty()) return;
    const c = box.getCenter(new Vector3());
    const r = Math.max(box.getSize(new Vector3()).length() * 0.5, 1e-4);
    // 直式畫面以較窄的水平視角為準，兩側才不會被切掉
    const half = (camera.fov * Math.PI) / 360;
    const dist = r / Math.sin(Math.min(half, Math.atan(Math.tan(half) * camera.aspect)));
    camera.position.copy(c).addScaledVector(new Vector3(1, 0.8, 1.3).normalize(), dist * 1.05);
    camera.near = Math.max(dist / 1000, 1e-5);
    camera.far = dist * 100;
    camera.updateProjectionMatrix();
    controls.target.copy(c);
    controls.update();
  }

  tick(dt, now) {
    this.tour?.tick(dt, now);
    this.bar.tick(dt);
    this.tour?.pose();
    if (this.logicOn) this.logic.tick(dt);
    else this.tickPlain(dt);
    this.main.show(this.logicOn || !this.view.me);
    this.drag?.tick(now);
    this.controls.update();
    this.view.project(this.reach());
  }

  /// 沒有積木在跑時。
  tickPlain(dt) {
    const shifts = this.view.carry(dt);
    if (this.drag?.active) {
      const moved = this.drag.shift(shifts);
      if (this.physics) this.physics.step([], { dt, hidden: () => false, ...this.drag.driving() });
      if (moved || this.physics) this.drag.apply();
    } else this.main.push();
    this.view.run([], dt, this.main);
  }

  /// 這一幀畫完之後。
  drawn() {
    this.tour?.drawn();
    this.main.release();
  }

  /// 物件現在的外框中心在模型裡的哪裡，給自動化測試看。
  node(name) {
    const o = this.root.getObjectByName(name);
    if (!o) return null;
    o.updateWorldMatrix(true, false);
    const p = new Vector3().setFromMatrixPosition(o.matrixWorld);
    const box = new Box3().setFromObject(o);
    return {
      position: p.toArray(), quaternion: o.quaternion.toArray(), scale: o.scale.toArray(), world: o.matrixWorld.toArray(),
      box: [box.min.toArray(), box.max.toArray()],
    };
  }
}
