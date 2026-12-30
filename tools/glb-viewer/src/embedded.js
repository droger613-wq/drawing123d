// 讀 HTML 裡內嵌的設定與模型。

export function readConfig() {
  const el = document.getElementById('d123-config');
  try {
    return el ? JSON.parse(el.textContent) : {};
  } catch {
    return {};
  }
}

export function decode(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function readBytes(id) {
  const el = document.getElementById(id);
  return decode((el ? el.textContent : '').replace(/\s+/g, ''));
}

let lines = null;

/// 場景的 GLB。多個場景時切成一段一行，場景之間相同的模型只放一份；`parts` 是要接起來的行。
export function readGlb({ parts }) {
  if (!parts) return readBytes('d123-glb').buffer;
  lines ??= document.getElementById('d123-parts').textContent.split('\n');
  const list = parts.map((i) => decode(lines[i]));
  const out = new Uint8Array(list.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of list) {
    out.set(p, at);
    at += p.length;
  }
  return out.buffer;
}
