// 解說的一步在場景裡的樣子：鏡頭移過去、播動畫、把零件標示出來。
import { Box3, MathUtils, Raycaster, Vector2, Vector3 } from 'three';
import { clipFor } from './guide_run.js';
import { mainObject } from './main_object.js';

const GLOW = 0xff7a1a;
/// 名稱標籤離畫面邊緣至少幾像素。
const EDGE = { x: 60, top: 40, bottom: 24 };

/// 亮起一個零件，並在上方寫名稱。
class Mark {
  /// `onTap` 有值時，點零件或它的名稱都算。
  constructor(root, { name }, host, onTap) {
    this.root = root;
    this.host = host;
    this.box = new Box3();
    this.at = new Vector3();
    this.lit = [];
    root.traverse((o) => {
      if (!o.isMesh || !o.material.emissive) return;
      // 材質可能與別的物件共用，換成自己的一份才不會一起亮
      this.lit.push([o, o.material]);
      o.material = o.material.clone();
      o.material.emissive.setHex(GLOW);
      o.material.emissiveMap = null;
    });
    this.label = document.createElement('div');
    this.label.id = 'd123-mark';
    this.label.textContent = name;
    if (onTap) {
      this.label.dataset.tap = '1';
      this.label.addEventListener('click', onTap);
    }
    host.append(this.label);
  }

  /// 畫面上這一點是不是零件；被別的東西擋住也算，小零件才點得到。
  hit(event, camera) {
    const r = event.target.getBoundingClientRect();
    const at = new Vector2(((event.clientX - r.left) / r.width) * 2 - 1, 1 - ((event.clientY - r.top) / r.height) * 2);
    const ray = new Raycaster();
    ray.setFromCamera(at, camera);
    return ray.intersectObject(this.root, true).some((h) => h.object.isMesh);
  }

  tick(now) {
    for (const [o] of this.lit) o.material.emissiveIntensity = 0.28 + 0.2 * Math.sin(now / 260);
  }

  /// 標籤跟著零件上緣；跑到鏡頭後面就不顯示。
  place(camera) {
    const { at, box, host, label } = this;
    box.setFromObject(this.root);
    box.getCenter(at).setY(box.max.y).project(camera);
    label.hidden = box.isEmpty() || !(Math.abs(at.z) <= 1);
    const [w, h] = [host.clientWidth, host.clientHeight];
    label.style.left = `${MathUtils.clamp(((at.x + 1) / 2) * w, EDGE.x, w - EDGE.x)}px`;
    label.style.top = `${MathUtils.clamp(((1 - at.y) / 2) * h, EDGE.top, h - EDGE.bottom)}px`;
  }

  dispose() {
    for (const [o, material] of this.lit) {
      o.material.dispose();
      o.material = material;
    }
    this.label.remove();
  }
}

export class GuideStep {
  /// `lead` 是鏡頭移過來要幾秒，移到了才播動畫；剛換場景時是 0，直接到位。
  constructor(stage, { steps, trail, at }, lead, onTap) {
    this.stage = stage;
    this.lead = lead;
    this.secs = 0;
    const step = steps[at];
    const { view, bar, gltf } = stage;
    const clip = clipFor(steps, trail, at);
    this.plays = clip.play;
    this.act = stage.acts?.start({ steps, trail, at }) ?? null;
    bar.cue(clip.clip, !clip.play);
    this.shot = step.view ?? null;
    if (this.shot) {
      stage.follow(mainObject(gltf, this.shot, view));
      view.glide(this.shot, lead);
    }
    const node = step.mark && stage.byGlb(step.mark.node);
    this.mark = node ? new Mark(node, step.mark, stage.host, step.leave === 'mark' && onTap) : null;
    this.begun = this.rolling = false;
    this.tick(0, 0);
  }

  tick(dt, now) {
    this.secs += dt;
    if (!this.begun && this.secs >= this.lead) {
      this.begun = true;
      if (this.shot?.frames) this.stage.view.play(this.shot);
    }
    // 動畫等人物的手碰到才開始
    if (!this.rolling && this.secs >= this.lead + (this.act?.cue ?? 0)) {
      this.rolling = true;
      if (this.plays) this.stage.bar.play();
    }
    this.mark?.tick(now);
  }

  /// 人物疊在這一格的動畫上。
  pose() {
    this.act?.pose(Math.max(this.secs - this.lead, 0));
  }

  hit(event) {
    return !!this.mark?.hit(event, this.stage.camera);
  }

  /// 看的人自己轉畫面：鏡頭不再自己動。
  letGo() {
    this.stage.view.halt();
    this.shot = null;
  }

  drawn() {
    this.mark?.place(this.stage.camera);
  }

  dispose() {
    this.mark?.dispose();
  }
}
