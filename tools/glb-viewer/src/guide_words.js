// 解說的中英文：兩種都有寫時，看的人可以切換；只寫一種就都用那一種。

/// `o` 是一步或一個選項。
export function say(o, lang) {
  const [first, other] = lang === 'en' ? [o.text_en, o.text] : [o.text, o.text_en];
  return first || other || '';
}

export function bilingual(steps) {
  const all = steps.flatMap((s) => [s, ...(s.choices ?? [])]);
  return all.some((o) => o.text) && all.some((o) => o.text_en);
}
