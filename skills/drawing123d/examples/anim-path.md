# anim-path — two parts along a path across two sketches and planes

中文摘要：兩個相距 100 mm 的方塊沿「地面直線」接「垂直彎弧」移動，兩段在不同草圖、不同平面。對齊起點後第一格基準點（兩件共同包圍盒中心）就在路徑起點，沿切線轉向，終點兩件都轉成朝上（繞 Y −90°），全程間距保持 100 mm；`anim_clip_reverse` 產生沿原路退回的段落。桌面與網頁版在動畫分頁「沿路徑移動」點同樣兩條線會得到相同結果。

Two 20 mm boxes, 100 mm apart, follow a floor rail and then a bend that
rises in a vertical sketch. The two segments live in different sketches
on different planes; `anim_path_add` joins them end to end.

## Ops summary

1. Two `add_prim` boxes at [−50, 0, 0] and [−150, 0, 0]. Their shared
   bounding-box centre [−100, 0, 10] is the default base point.
2. Sketch "Floor rail" on the XY plane: a line from (0, 0) to (200, 0).
3. Sketch "Rising bend" turned 90° about X (the XZ plane): an arc centred
   at (200, 100), radius 100, from −90° to 0°. It starts where the rail
   ends and finishes at [300, 0, 100].
4. `anim_clip_add` "Feed".
5. `anim_path_add` with both boxes as targets, the two segments in order,
   `align_start: true`, `orient` tangent with forward +X and up +Z,
   3 s, `ease_in_out`.
6. `anim_clip_reverse` makes "Return", which goes back along the path.

## Run it

```sh
drawing123d-cli new path.d123
drawing123d-cli run path.d123 --ops anim-path.json --out path-out.d123
drawing123d-cli query path-out.d123 --anim
drawing123d-cli query path-out.d123 --clip <Feed clip id> --t 3
```

## Expected result

| Check | Expected |
|---|---|
| `info` counts | 2 solids, 2 sketches |
| `query --anim`, Feed | 3 s; `path.length` ≈ 357.07 mm, `start` [0, 0, 0], `end` [300, 0, 100], no corners, no diagnostics |
| Feed at t = 0 | base point already on the path start: boxes at x 50 and −50, z −10, no rotation |
| Feed at t = 1.5 | still on the rail, 100 mm apart, no rotation |
| Feed at t = 3 | both `rot_deg` y −90; boxes at [310, 0, 150] and [310, 0, 50] (still 100 mm apart, now stacked) |
| Return at t = 0 / 3 | same pose as Feed at 3 / 0 |

Change the bend afterwards (`set_sketch_entities` on "Rising bend" with
a radius 50 arc centred at (200, 50)) and the action follows it: the end
becomes [250, 0, 50]. Move the arc 0.5 mm away and `query --anim` reports
that segments 1 and 2 are 0.5 mm apart; nothing is filled in
automatically, so reverse a segment or insert `{"kind": "bridge"}`.
