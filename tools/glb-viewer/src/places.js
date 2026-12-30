// 積木裡的目的地 → 檔案裡的場景與入口。寫法同 doc::places::entry_key：`場景編號` 或 `場景編號/入口編號`。

/// 找不到時回 null；場景編號可能帶斜線，所以拿清單來比對，不拆字串。
export function findPlace(scenes, key) {
  for (const [index, { id, entries = [] }] of scenes.entries()) {
    if (key === id) return { index, entry: null };
    const entry = entries.find((e) => key === `${id}/${e.id}`);
    if (entry) return { index, entry };
  }
  return null;
}
