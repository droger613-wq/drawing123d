# cabinet-animation — door swing and drawer slide

中文摘要：櫃體兩側板、背板、三層抽屜與左門；動畫段落「Open door and drawer 3」先把左門繞左前緣轉 90°（1.5 秒、緩入緩出），接著把第三層抽屜拉出 300 mm（1 秒）。段落不改模型位置，用 `query --anim` 看排程、`query --clip <id> --t <秒>` 看某一秒的姿態；開進桌面或網頁版，動畫分頁可直接播放同一段；`export --out cabinet.html` 輸出斷網也能播的單檔 HTML，`export --out cabinet.glb --clip all` 輸出含動畫的 GLB，`frames --clip "Open door and drawer 3" --out frames` 輸出 30 fps 的 PNG 連續圖（75 格），可再用 ffmpeg 合成影片；`collide --clip "Open door and drawer 3"` 檢查整段播放不會撞到，只列出門關著時和兩側板的起始貼合。

A simple cabinet (two side panels, a back, three drawers and a left door)
with one animation clip. The clip only stores motion: the model itself
stays closed, so `query`, `export` and `snapshot` still see the closed
cabinet. Open the result in the desktop or web app and play the clip in
the Animation tab.

## Ops summary

1. Seven `add_prim` boxes: sides at x=±291, back at y=191, drawers at
   z=10 / 105 / 200, door covering z 300–900 at the front (y −200 to −182).
2. `anim_clip_add` creates an empty clip (`as: open`); its id is in `created`.
3. `anim_action_add` rotate: the door turns −90° about the Z axis through
   its front-left edge (pivot `[-282, -200, 0]`), 1.5 s, `ease_in_out`.
4. `anim_action_add` move: drawer 3 slides `[0, -300, 0]` for 1 s, starting
   after the door (default `start: after_previous`).

## Run it

```sh
drawing123d-cli new cabinet.d123
drawing123d-cli run cabinet.d123 --ops cabinet-animation.json --out cabinet-out.d123
drawing123d-cli query cabinet-out.d123 --anim
drawing123d-cli query cabinet-out.d123 --clip <clip id from --anim> --t 2.5
drawing123d-cli --json export cabinet-out.d123 --out cabinet.html
drawing123d-cli --json export cabinet-out.d123 --out cabinet.glb --clip all
drawing123d-cli frames cabinet-out.d123 --clip "Open door and drawer 3" --out frames --render
drawing123d-cli collide cabinet-out.d123 --clip "Open door and drawer 3"
ffmpeg -framerate 30 -i frames/frame_%04d.png -pix_fmt yuv420p cabinet.mp4
```

Open `cabinet.html` straight from disk in a browser: it plays offline,
with orbit, play / pause, replay, a timeline slider and a clip list.

## Expected result

| Check | Expected |
|---|---|
| `info` counts | 7 solids |
| `query --anim` | 1 clip, duration 2.5 s; door span 0–1.5 s, drawer span 1.5–2.5 s, no diagnostics |
| pose at `--t 0.75` | door `rot_deg` z = −45 (half-way, ease-in-out is symmetric) |
| pose at `--t 2.5` | door `world.pos` = [−273, −482, 300], `rot_deg` z = −90; drawer 3 `world.pos` = [0, −310, 200] |
| model after `run` | unchanged: door at [0, −191, 300], drawer 3 at [0, −10, 200] |
| `export … cabinet.html` | `format` html, 7 nodes, 4 meshes (the three drawers share one), 1 clip with `length` and `export_length` 2.5, no diagnostics |
| `export … cabinet.glb --clip all` | same nodes and clip; the GLB holds one glTF animation named after the clip |
| `frames … --out frames` | 75 frames (2.5 s × 30 fps), `frame_0001.png`–`frame_0075.png` at 1280×720 plus `frames.json` with `status` done and `completed_file_ranges` [[1, 75]]; the camera stays fixed while the door and drawer move. Running it again reuses all 75 |
| `collide … --clip "Open door and drawer 3"` | verdict `no_contact` (nothing hits while playing); two `initial_touch` events at t = 0 where the closed door sits flush against the side panels (hinge edge at x = −282 and the free edge at x = +282). Touching at the start is allowed mating, not a collision |

Door origin by hand: the box origin (0, −191) sits 282 mm right of and
9 mm behind the hinge (−282, −200). Turning −90° maps the offset
(282, 9) to (9, −282), so the origin ends at (−273, −482, 300).
