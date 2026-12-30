// 產生測試用的人物 arm.glb，以及 three.js 算出的標準答案 arm.json。
// 先在 tools/glb-viewer 跑 npm ci，再 node make.mjs。
import { writeFileSync } from 'fs';
const R = new URL('../../../../../tools/glb-viewer/node_modules/three/', import.meta.url).href;
const T = await import(R + 'build/three.module.js');
const { GLTFLoader } = await import(R + 'examples/jsm/loaders/GLTFLoader.js');
const OUT = new URL('.', import.meta.url);
const chunks = []; let len = 0; const views = [], accessors = [];
function acc(arr, type, n) {
  const b = Buffer.from(arr.buffer, arr.byteOffset, arr.byteLength);
  while (len % 4) { chunks.push(Buffer.from([0])); len++; }
  views.push({ buffer: 0, byteOffset: len, byteLength: b.length }); chunks.push(b); len += b.length;
  const ct = { Float32Array: 5126, Uint8Array: 5121, Uint16Array: 5123 }[arr.constructor.name];
  const a = { bufferView: views.length - 1, componentType: ct, count: arr.length / n, type };
  if (type === 'VEC3') { a.min = [0, 1, 2].map(k => Math.min(...arr.filter((_, i) => i % 3 === k))); a.max = [0, 1, 2].map(k => Math.max(...arr.filter((_, i) => i % 3 === k))); }
  accessors.push(a); return accessors.length - 1;
}
// 方柱：公分，沿 Y 從 0 到 60，每 20 一圈
const pos = [], j = [], w = [], idx = [];
for (let r = 0; r < 4; r++) for (const [x, z] of [[-5, -4], [5, -4], [5, 4], [-5, 4]]) {
  pos.push(x, r * 20, z);
  const up = [0, .25, .75, 1][r]; j.push(0, 1, 0, 0); w.push(1 - up, up, 0, 0);
}
for (let r = 0; r < 3; r++) for (let k = 0; k < 4; k++) { const a = r * 4 + k, b = r * 4 + (k + 1) % 4; idx.push(a, a + 4, b, b, a + 4, b + 4); }
idx.push(0, 1, 2, 0, 2, 3, 12, 14, 13, 12, 15, 14);
const hat = [], h = 4;
const hi = [0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5];
for (const z of [-h, h]) for (const [x, y] of [[-h, 0], [h, 0], [h, 6], [-h, 6]]) hat.push(x, y, z);
const q = (x, y, z, a) => new T.Quaternion().setFromAxisAngle(new T.Vector3(x, y, z).normalize(), a).toArray();
// 綁定姿勢：骨頭筆直；靜止姿勢：前臂彎 40 度
const bind = [new T.Matrix4().makeTranslation(0, 0, 0), new T.Matrix4().makeTranslation(0, 30, 0)];
const nodes = [
  { name: '外層', rotation: q(1, 0, 0, -Math.PI / 2), scale: [.01, .01, .01], translation: [.5, 0, .2], children: [1, 4] },
  { name: '上臂', rotation: q(1, 0, 0, .3), children: [2] },
  { name: '前臂', translation: [0, 30, 0], rotation: q(0, 0, 1, .7), children: [3] },
  { name: '帽子', mesh: 1, translation: [0, 30, 0], rotation: q(0, 1, 0, .5) },
  { name: '手臂', mesh: 0, skin: 0, translation: [9, 9, 9] },
  { name: '地板', mesh: 1, translation: [2, 0, 0] },
];
const f = a => new Float32Array(a);
const anims = [];
function anim(name, tracks) {
  const samplers = [], channels = [];
  for (const [node, path, times, values, interpolation] of tracks) {
    samplers.push({ input: acc(f(times), 'SCALAR', 1), output: acc(f(values), path === 'rotation' ? 'VEC4' : 'VEC3', path === 'rotation' ? 4 : 3), interpolation });
    channels.push({ sampler: samplers.length - 1, target: { node, path } });
  }
  anims.push({ name, samplers, channels });
}
const meshes = [
  { name: '手臂', primitives: [{ attributes: { POSITION: acc(f(pos), 'VEC3', 3), JOINTS_0: acc(new Uint8Array(j), 'VEC4', 4), WEIGHTS_0: acc(f(w), 'VEC4', 4) }, indices: acc(new Uint16Array(idx), 'SCALAR', 1), material: 0 }] },
  { name: '帽子', primitives: [{ attributes: { POSITION: acc(f(hat), 'VEC3', 3) }, indices: acc(new Uint16Array(hi), 'SCALAR', 1), material: 1 }] },
];
const ibm = acc(f(bind.flatMap(m => m.clone().invert().toArray())), 'MAT4', 16);
anim('揮手', [
  [2, 'rotation', [0, .5, 1], [...q(0, 0, 1, .7), ...q(1, 2, 0, 1.2), ...q(0, 0, 1, .7)], 'LINEAR'],
  [1, 'scale', [0, 1], [1, 1, 1, 1, 1, 1], 'LINEAR'],
]);
anim('跳', [
  [1, 'translation', [0, .4, .8], [0, 0, 0, 0, 0, 12, 3, 0, 0], 'STEP'],
  [2, 'translation', [0, .5, 1.5], [0, 0, 0, 0, 30, 0, 0, 20, 0, 0, 0, 0, 4, 38, 0, 10, 0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0], 'CUBICSPLINE'],
  [2, 'scale', [0, 1.5], [1, 1, 1, 1, 1.5, 2], 'LINEAR'],
]);
while (len % 4) { chunks.push(Buffer.from([0])); len++; }
const bin = Buffer.concat(chunks);
const mat = (name, c) => ({ name, pbrMetallicRoughness: { baseColorFactor: [...c, 1], metallicFactor: 0, roughnessFactor: .8 } });
const json = { asset: { version: '2.0' }, scene: 0, scenes: [{ nodes: [0, 5] }], nodes, meshes, materials: [mat('藍', [.05, .2, .6]), mat('紅', [.6, .05, .05])], skins: [{ joints: [1, 2], inverseBindMatrices: ibm }], animations: anims, accessors, bufferViews: views, buffers: [{ byteLength: bin.length }] };
let js = Buffer.from(JSON.stringify(json)); js = Buffer.concat([js, Buffer.alloc((4 - js.length % 4) % 4, 32)]);
const u = n => { const b = Buffer.alloc(4); b.writeUInt32LE(n); return b; };
const glb = Buffer.concat([Buffer.from('glTF'), u(2), u(28 + js.length + bin.length), u(js.length), Buffer.from('JSON'), js, u(bin.length), Buffer.from('BIN\0'), bin]);
writeFileSync(new URL('arm.glb', OUT), glb);

globalThis.self = globalThis;
const gltf = await new Promise((ok, no) => new GLTFLoader().parse(glb.buffer.slice(glb.byteOffset, glb.byteOffset + glb.length), '', ok, no));
const mixer = new T.AnimationMixer(gltf.scene), out = [];
for (const [n, at] of [[0, 0], [0, .25], [0, .8], [1, .39], [1, .7], [1, 1.2]]) {
  mixer.stopAllAction();
  const act = mixer.clipAction(gltf.animations[n]); act.reset().play(); mixer.setTime(at);
  gltf.scene.updateMatrixWorld(true);
  const parts = {};
  gltf.scene.traverse(o => {
    if (!o.isMesh || o.name === '地板') return;
    if (o.isSkinnedMesh) o.skeleton.update();
    const v = new T.Vector3(), list = [];
    for (let i = 0; i < o.geometry.attributes.position.count; i++) {
      v.fromBufferAttribute(o.geometry.attributes.position, i);
      if (o.isSkinnedMesh) o.applyBoneTransform(i, v);
      v.applyMatrix4(o.matrixWorld);
      list.push([v.x * 1000, -v.z * 1000, v.y * 1000].map(x => +x.toFixed(3)));
    }
    parts[o.name] = list;
  });
  out.push({ motion: gltf.animations[n].name, at, parts });
}
writeFileSync(new URL('arm.json', OUT), '[\n' + out.map(o => JSON.stringify(o)).join(',\n') + '\n]\n');
console.log(glb.length, Object.keys(out[0].parts), out[0].parts['手臂'][15], out[1].parts['帽子'][0]);
