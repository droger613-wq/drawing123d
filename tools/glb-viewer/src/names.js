// 物件在積木裡的寫法。對應 apps/drawing123d/src/blocks/copies.rs 的 `called`。

/// `ids` 的物件是不是積木說的 `name`；結尾有 `!` 時只指原物件，不含複製品。
export function called(ids, name) {
  if (!name.endsWith('!')) return ids.includes(name);
  return ids.includes(name.slice(0, -1)) && !ids[0].startsWith('@');
}
