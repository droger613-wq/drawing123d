// 由 V16 的 `src/ui/icons.ts` 產生 V17 工具列圖示圖集（以無頭 Edge 繪製 SVG，外觀與 V16 相同）。
// 用法：node tools/gen-icons.mjs [V16 的 icons.ts 路徑]
// 無頭瀏覽器：預設依系統找 Edge／Chrome；要指定時設環境變數 ICON_BROWSER（完整路徑）。
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const source = process.argv[2] ?? '../Drawing123D-V16/src/ui/icons.ts';
// 找無頭瀏覽器：環境變數優先，其次依系統嘗試常見位置（Windows 的 Edge 路徑保留為第一個候選）
function findBrowser() {
  if (process.env.ICON_BROWSER) return process.env.ICON_BROWSER;
  const candidates = [
    'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
    'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
    'C:/Program Files/Google/Chrome/Application/chrome.exe',
    '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
    '/usr/bin/microsoft-edge',
  ];
  return candidates.find((p) => existsSync(p));
}
const edge = findBrowser();
if (!edge) {
  console.error('找不到無頭瀏覽器（Edge 或 Chrome）。請設定環境變數 ICON_BROWSER 指向可執行檔，例如 ICON_BROWSER="/usr/bin/chromium"。');
  process.exit(1);
}
const CELL = 64;
const COLS = 10;

const js = readFileSync(source, 'utf8')
  .replace('(body: string)', '(body)')
  .replace(/export const ICONS: Record<string, string> =/, 'const ICONS =');
const icons = new Function(`${js}\nreturn ICONS;`)();
// 左上角的 logo 用程式圖示（V16 方塊前加 D），重新產生圖集時才不會被舊的 SVG 蓋回去
icons.logo = `<img src="${pathToFileURL(join(root, 'apps/drawing123d/assets/design123.png')).href}" width="30" height="30">`;
const names = Object.keys(icons);
const rows = Math.ceil(names.length / COLS);

const cells = names.map((n, i) => {
  const svg = icons[n].replace(/width="\d+" height="\d+"/, `width="${CELL}" height="${CELL}"`);
  return `<div style="position:absolute;left:${(i % COLS) * CELL}px;top:${Math.floor(i / COLS) * CELL}px;width:${CELL}px;height:${CELL}px">${svg}</div>`;
});
const work = mkdtempSync(join(tmpdir(), 'd123-icons-'));
const page = join(work, 'icons.html');
writeFileSync(page, `<!doctype html><meta charset="utf-8"><body style="margin:0;background:transparent">${cells.join('')}</body>`);
const png = join(root, 'crates/ui-kit/assets/icons.png');
mkdirSync(dirname(png), { recursive: true });
execFileSync(edge, [
  '--headless=new', '--disable-gpu', `--user-data-dir=${join(work, 'profile')}`,
  '--force-device-scale-factor=1', '--default-background-color=00000000', '--hide-scrollbars',
  `--window-size=${COLS * CELL},${rows * CELL}`, `--screenshot=${png}`, pathToFileURL(page).href,
], { stdio: 'ignore', timeout: 60000 });

writeFileSync(join(root, 'crates/ui-kit/src/icon_names.rs'),
  `// 由 tools/gen-icons.mjs 產生，請勿手動修改。\npub const CELL: u32 = ${CELL};\npub const COLS: u32 = ${COLS};\npub const NAMES: [&str; ${names.length}] = [\n${names.map((n) => `    "${n}",\n`).join('')}];\n`);
try { rmSync(work, { recursive: true, force: true }); } catch { /* Edge 可能仍占用暫存檔 */ }
console.log(`${names.length} icons -> ${png}`);
