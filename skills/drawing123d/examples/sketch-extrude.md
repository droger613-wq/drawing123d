# sketch-extrude — L-profile sketch extruded to a solid

中文摘要：六條線段圍成的 L 形草圖，擠出 12 mm 成實體；草圖本身會保留。

A closed L-shaped profile drawn with six line entities in a sketch,
then extruded 12 mm into a solid. The sketch remains in the document
next to the new solid.

## Ops summary

1. `add_sketch` with six `line` entities forming a closed L profile
   (`as: profile`): outer extent x from -25 to 25, y from -15 to 15,
   with the top-right quadrant (x 5..25, y 5..15) missing.
2. `extrude` the sketch (`sketch: $profile`) by `dist: 12` along +Z,
   `mode: "new"` so it always creates a separate solid (`as: body`).

Sketch coordinates are 2D in the sketch plane; with no `rot_deg` the
plane is the world XY plane and extrusion goes up (+Z).

## Run it

```sh
drawing123d-cli new sketch-extrude.d123
drawing123d-cli run sketch-extrude.d123 --ops sketch-extrude.json --dry-run --json
drawing123d-cli run sketch-extrude.d123 --ops sketch-extrude.json --out sketch-extrude-out.d123
drawing123d-cli info sketch-extrude-out.d123
drawing123d-cli query sketch-extrude-out.d123
```

## Expected result (hand-calculated, approximate)

| Check | Expected |
|---|---|
| `info` counts | 1 solid, 1 sketch, 0 groups |
| `query` size (bbox, solid) | 50 × 30 × 12 mm, min (-25, -15, 0), max (25, 15, 12) |
| `query` volume (solid) | ≈ 15,600 mm³ |

Volume by hand: profile area = bottom strip 50·20 = 1,000 plus upper-left
block 30·10 = 300, total 1,300 mm²; extruded 12 mm gives 15,600 mm³.
