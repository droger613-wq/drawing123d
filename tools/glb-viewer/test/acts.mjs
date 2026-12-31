// 解說裡人物的演出：該演哪一種、演完重複哪一段，以及蓋過動畫的樣子。
import assert from 'node:assert/strict';
import { AnimationClip, Bone, BufferAttribute, BufferGeometry, Group, MeshBasicMaterial, QuaternionKeyframeTrack, Skeleton, SkinnedMesh, Vector3, VectorKeyframeTrack } from 'three';
import { Acts, actTime, isAct, stiffen, takeFor } from '../src/acts.js';
import { addNormalOverlay } from '../src/overlay.js';

const near = (a, b) => a.every((v, k) => Math.abs(v - b[k]) < 1e-6);

// 0 → 1 → 2（別的場景）→ 3；第 1 步可以回到 0
const steps = [{ scene: 0 }, { scene: 0 }, { scene: 1 }, { scene: 0 }];
const takes = [
  { step: 0, from: [[null, false]] },
  { step: 1, from: [[0, false], [3, false]] },
  { step: 3, from: [[1, true]] },
  { step: 0, from: [[1, false]] },
];
const at = (trail, step) => takes.indexOf(takeFor(takes, steps, trail, step));
assert.equal(at([], 0), 0);
assert.equal(at([0], 1), 1);
assert.equal(at([0, 1], 0), 3, '從別的步驟回來，人不在原來的地方');
assert.equal(at([0, 1, 0], 1), 1);
assert.equal(at([0, 1, 2], 3), 2, '去過別的場景');
assert.equal(at([0], 3), 2, '沒有放進檔案的走法用同一步的第一種');
assert.equal(takeFor([], steps, [], 0), null);
assert.equal(takeFor(takes.slice(2), steps, [0], 1), null, '這一步沒放進檔案');

assert.deepEqual([0, 3, 5, 6, 9.5].map((t) => actTime(t, [3, 5])), [0, 3, 5, 4, 3.5]);
assert.equal(actTime(9, [4, 4]), 4, '不重複的停在最後');

// 一個人：一根骨頭帶著一片三角形
function person() {
  const scene = new Group();
  const figure = new Group();
  figure.name = 'man';
  const bone = new Bone();
  bone.name = 'hip';
  const geo = new BufferGeometry();
  geo.setAttribute('position', new BufferAttribute(new Float32Array([1, 0, 0, 2, 0, 0, 1, 1, 0]), 3));
  geo.setAttribute('skinIndex', new BufferAttribute(new Uint16Array(12), 4));
  geo.setAttribute('skinWeight', new BufferAttribute(new Float32Array([1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]), 4));
  const mesh = new SkinnedMesh(geo, new MeshBasicMaterial());
  mesh.name = 'body';
  figure.add(bone, mesh);
  scene.add(figure);
  scene.updateMatrixWorld(true);
  mesh.bind(new Skeleton([bone]));
  const half = Math.SQRT1_2;
  const animations = [
    new AnimationClip('開門', 1, []),
    new AnimationClip('d123act:0', 2, [
      new VectorKeyframeTrack('man.position', [0, 2], [0, 0, 0, 4, 0, 0]),
      new QuaternionKeyframeTrack('hip.quaternion', [0, 2], [0, 0, 0, 1, 0, 0, half, half]),
    ]),
  ];
  const parser = { associations: new Map([[mesh, { nodes: 2 }]]) };
  return { gltf: { scene, animations, parser }, mesh, bone };
}

const { gltf, mesh, bone } = person();
assert.deepEqual(gltf.animations.map(isAct), [false, true]);
const acts = new Acts(gltf, [{ step: 0, from: [[null, false]], cue: 1.5, reels: [{ anim: 'd123act:0', again: [2, 2] }] }]);
const act = acts.start({ steps, trail: [], at: 0 });
assert.equal(act.cue, 1.5);
const line = (addNormalOverlay(gltf.scene, { isEmpty: () => true }), mesh.children[0]);
assert.ok(line.isLineSegments && line.isSkinnedMesh && !line.isMesh);
act.pose(1);
assert.ok(near(gltf.scene.children[0].position.toArray(), [2, 0, 0]));
act.pose(99);
gltf.scene.updateMatrixWorld(true);
const corner = (o, i) => o.localToWorld(o.getVertexPosition(i, new Vector3())).toArray();
assert.ok(near(corner(mesh, 0), [4, 1, 0]), '跟著人物走，也跟著骨頭轉');
assert.ok(near(corner(line, 0), [4, 1, 0]), '邊線一起動');
assert.equal(acts.start({ steps, trail: [], at: 1 }), null);

// 不在解說時是一般的物件
stiffen(gltf);
const plain = gltf.scene.getObjectByName('body');
assert.ok(plain.isMesh && !plain.isSkinnedMesh && plain.parent.children[1] === plain);
assert.equal(gltf.parser.associations.get(plain).nodes, 2);
assert.ok(bone.parent && plain.children[0].parent === plain);
console.log('人物演出：通過');
