// 以 three.js（檢視器同一套播放器）在 Node 裡取樣 GLB 動畫，和 Drawing123D
// CLI `query --clip --t` 的姿態比對（規劃 6.1 驗收）。不需瀏覽器。
// 用法：node test/check.mjs model.glb expect.json
// expect.json：[{clip, t, name, world: 16 個欄優先 mm Z-up}, …]，
// 另可有 {switch_from, switch_to, name, rest_world} 檢查換段還原。
import fs from 'fs';
import { AnimationMixer, Matrix4, PropertyBinding, Vector3 } from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';

const [glbPath, expectPath] = process.argv.slice(2);
const buf = fs.readFileSync(glbPath);
const ab = buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
const expects = JSON.parse(fs.readFileSync(expectPath, 'utf8'));

const gltf = await new Promise((res, rej) => new GLTFLoader().parse(ab, '', res, rej));
const root = gltf.scene;
const mixer = new AnimationMixer(root);
const rest = [];
root.traverse((o) => rest.push([o, o.position.clone(), o.quaternion.clone(), o.scale.clone()]));
const restore = () => rest.forEach(([o, p, q, s]) => { o.position.copy(p); o.quaternion.copy(q); o.scale.copy(s); });
const clip = (name) => gltf.animations.find((c) => c.name === name);

// 文件 mm Z-up 的點 → glTF 公尺 Y-up
const C = (p) => new Vector3(p[0] / 1000, p[2] / 1000, -p[1] / 1000);
const probes = [[0, 0, 0], [100, 0, 0], [0, 100, 0], [0, 0, 100], [250, -10, 400]];

function worldOf(name) {
  const o = root.getObjectByName(PropertyBinding.sanitizeNodeName(name));
  if (!o) throw new Error('找不到節點 ' + name);
  root.updateMatrixWorld(true);
  return o.matrixWorld;
}

function err(mw, docWorld) {
  const W = new Matrix4().fromArray(docWorld);
  let worst = 0;
  for (const p of probes) {
    const want = C(new Vector3(...p).applyMatrix4(W).toArray());
    const got = C(p).applyMatrix4(mw);
    worst = Math.max(worst, want.distanceTo(got) * 1000);
  }
  return worst; // mm
}

let fails = 0;
let worst = 0;
const rows = [];
for (const e of expects) {
  if (e.switch_from) {
    const a = mixer.clipAction(clip(e.switch_from));
    a.reset().play();
    a.time = clip(e.switch_from).duration;
    mixer.update(0);
    const moved = err(worldOf(e.name), e.rest_world);
    a.stop();
    restore();
    const b = mixer.clipAction(clip(e.switch_to));
    b.reset().play();
    b.time = 0;
    mixer.update(0);
    const back = err(worldOf(e.name), e.rest_world);
    b.stop();
    restore();
    const ok = moved > 1 && back < 1e-3;
    if (!ok) fails++;
    rows.push(`switch ${e.switch_from}→${e.switch_to} ${e.name}: 上一段終點偏離 ${moved.toFixed(1)} mm，換段後 ${back.toExponential(2)} mm ${ok ? 'OK' : 'FAIL'}`);
    continue;
  }
  const c = clip(e.clip);
  if (!c) throw new Error('找不到段落 ' + e.clip);
  const a = mixer.clipAction(c);
  a.reset().play();
  a.time = e.t;
  mixer.update(0);
  const d = err(worldOf(e.name), e.world);
  a.stop();
  restore();
  worst = Math.max(worst, d);
  const ok = d <= (e.tol ?? 0.1);
  if (!ok) fails++;
  rows.push(`${e.clip} t=${e.t.toFixed(3)} ${e.name}: 誤差 ${d.toFixed(4)} mm ${ok ? 'OK' : 'FAIL'}`);
}
for (const c of gltf.animations) rows.push(`段落 ${c.name}：長度 ${c.duration.toFixed(4)} s，軌道 ${c.tracks.length}`);
console.log(rows.join('\n'));
console.log(`最大誤差 ${worst.toFixed(4)} mm，失敗 ${fails}`);
process.exit(fails ? 1 : 0);
