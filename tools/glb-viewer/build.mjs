// 打包檢視器與物理兩份程式，並壓縮物理引擎；輸出到 crates/geom/assets。
import { build } from 'esbuild';
import { readFileSync, writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';

const OUT = new URL('../../crates/geom/assets/', import.meta.url).pathname;
const PACKAGE = new URL('node_modules/@dimforge/rapier3d-deterministic-compat/dist/', import.meta.url).pathname;

/// 套件把引擎以 base64 內嵌（4 MB）；換成執行時由外面給，才能壓縮存放。
const external = {
  name: 'external-engine',
  setup(b) {
    b.onLoad({ filter: /rapier3d-deterministic-compat.*rapier\.mjs$/ }, ({ path }) => {
      const text = readFileSync(path, 'utf8');
      const inline = /\w+\.toByteArray\("AGFzbQ[A-Za-z0-9+/=]*"\)\.buffer/g;
      if (text.match(inline)?.length !== 1) throw new Error('套件內嵌引擎的寫法變了，請更新 build.mjs');
      return { contents: text.replace(inline, 'globalThis.d123Engine()'), loader: 'js' };
    });
  },
};
const options = { bundle: true, minify: true, format: 'iife', target: 'es2020', legalComments: 'eof', logLevel: 'info' };
await build({ ...options, entryPoints: ['src/viewer.js'], outfile: `${OUT}glb_viewer.js` });
await build({ ...options, entryPoints: ['src/physics_bundle.js'], outfile: `${OUT}glb_physics.js`, plugins: [external] });
writeFileSync(`${OUT}glb_physics.wasm.gz`, gzipSync(readFileSync(`${PACKAGE}rapier_wasm3d_bg.wasm`), { level: 9 }));
