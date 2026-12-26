/*! Rapier 0.21.0 (@dimforge/rapier3d-deterministic-compat), Copyright Dimforge EURL, SPDX-License-Identifier: Apache-2.0 */
// 只在匯出檔用到物理時才放進 HTML 的一包；引擎本體另外以 gzip 壓縮，由 HTML 帶進來。
import RAPIER, { init } from '@dimforge/rapier3d-deterministic-compat';
import { gunzipSync } from 'three/examples/jsm/libs/fflate.module.js';
import { PhysicsPlayer } from './physics.js';

/// `packed` 是壓縮過的引擎；回傳 `setup => PhysicsPlayer`。
globalThis.d123Physics = async (packed) => {
  // build.mjs 把套件裡內嵌的引擎換成從這裡拿
  globalThis.d123Engine = () => gunzipSync(packed);
  await init();
  delete globalThis.d123Engine;
  return (setup) => new PhysicsPlayer(RAPIER, setup);
};
