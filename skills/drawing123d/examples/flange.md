# flange — disc with centre bore and bolt-hole pattern

中文摘要：Ø80×10 mm 圓盤，中央 Ø24 貫穿孔，6 顆 Ø8 螺栓孔以圓形陣列分佈在 Ø60 節圓上。

A flange disc with a centre bore and six bolt holes placed with a
circular `pattern`, all cut in one boolean.

## Ops summary

1. `add_prim` cylinder r=40, h=10 (`as: disc`) — base at z=0.
2. `add_prim` cylinder r=12, h=14 at z=-2 (`as: bore`) — centre-bore tool.
3. `add_prim` cylinder r=4, h=14 at `[30,0,-2]` (`as: bolt_hole`) — first
   bolt-hole tool, on a Ø60 bolt circle.
4. `pattern` circular, axis +Z through the origin, count 6 over 360°
   (`as: bolt_copies`) — creates the other five copies; the original tool
   stays. In the next step `$bolt_copies` inside `ids` expands to all
   five copy ids.
5. `boolean` cut: disc minus bore, original bolt hole, and all copies
   (`as: flange`).

## Run it

```sh
drawing123d-cli new flange.d123
drawing123d-cli run flange.d123 --ops flange.json --dry-run --json
drawing123d-cli run flange.d123 --ops flange.json --out flange-out.d123
drawing123d-cli info flange-out.d123
drawing123d-cli query flange-out.d123
```

## Expected result (hand-calculated, approximate)

| Check | Expected |
|---|---|
| `info` counts | 1 solid, 0 sketches, 0 groups |
| `query` size (bbox) | 80 × 80 × 10 mm, min (-40, -40, 0), max (40, 40, 10) |
| `query` volume | ≈ 42,726 mm³ |

Volume by hand: disc π·40²·10 ≈ 50,265; bore π·12²·10 ≈ 4,524;
six bolt holes 6·π·4²·10 ≈ 3,016. Total ≈ 50,265 − 4,524 − 3,016
≈ 42,726 mm³.
