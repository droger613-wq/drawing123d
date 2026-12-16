# anim-timing — parallel actions, delay, dwell and a reversed clip

中文摘要：門 5 秒、抽屜與門同時開始但延遲 1 秒（1–2 秒）、燈等前組完成後從第 5 秒開始 0.5 秒，最後停留 1 秒；再用 `anim_clip_reverse` 產生收回段落「Close」，每筆動作的時間區間是原段落的鏡像。對應規劃 5.2 的例子，桌面與網頁版動畫分頁的時間軸顯示同樣的區間。

Three boxes (a door, a drawer, a lamp) and one clip that shows how the
timing rules combine, then a second clip made by reversing it.

## Ops summary

1. Three `add_prim` boxes: door at [0, −191, 300], drawer at [0, −10, 200],
   lamp at [800, 0, 0].
2. `anim_clip_add` "Open".
3. Door rotates −90° about Z through [−282, −200, 0] for 5 s (`as: door_act`).
4. Drawer moves [0, −300, 0] for 1 s with `start: with_previous`, so it
   joins the door's group and starts at 0 s (`as: drawer_act`).
5. Lamp moves up 200 mm for 0.5 s with the default `after_previous`, so it
   waits for the whole group and starts at 5 s.
6. `anim_action_edit` gives the drawer `delay: 1`: it now runs 1–2 s, still
   in the door's group.
7. A 1 s `dwell` at the end holds the final pose.
8. `anim_clip_reverse` makes "Close": the same actions in mirrored order
   and mirrored time, each one played backwards.

## Run it

```sh
drawing123d-cli new timing.d123
drawing123d-cli run timing.d123 --ops anim-timing.json --out timing-out.d123
drawing123d-cli query timing-out.d123 --anim
drawing123d-cli query timing-out.d123 --clip <Open clip id> --t 2
drawing123d-cli query timing-out.d123 --clip <Close clip id> --t 6.5
```

## Expected result

| Check | Expected |
|---|---|
| `info` counts | 3 solids |
| `query --anim`, Open | 6.5 s; door 0–5 s, drawer 1–2 s, lamp 5–5.5 s, dwell 5.5–6.5 s |
| `query --anim`, Close | 6.5 s; dwell 0–1 s, lamp 1–1.5 s, drawer 4.5–5.5 s, door 1.5–6.5 s |
| Open at `--t 2` | door `rot_deg` z = −36 (linear, 2 of 5 s); drawer at y −310; lamp still at z 0 |
| Close at `--t 0.5` | everything at Open's end pose: door z −90 at [−273, −482, 300], lamp at z 200 |
| Close at `--t 6.5` | everything back where the model is: door [0, −191, 300], drawer [0, −10, 200], lamp [800, 0, 0] |
