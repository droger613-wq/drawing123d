# bracket — L-bracket (plate + wall + holes)

中文摘要：60×40×6 mm 底板與 60×6×34 mm 立牆聯集，底板鑽兩個 Ø6 貫穿孔。

An L-bracket built from two boxes joined with a boolean union, then two
Ø6 mm through-holes cut into the base plate with cylinder tools.

## Ops summary

1. `add_prim` box 60×40×6 at the origin (`as: plate`) — XY-centred, base at z=0.
2. `add_prim` box 60×6×34 at `[0,-17,6]` (`as: wall`) — sits on the plate's
   back edge (y from -20 to -14, z from 6 to 40).
3. `boolean` union of plate and wall (`as: body`).
4. Two `add_prim` cylinders r=3, h=10 at x=±20, y=8, z=-2 (tools overshoot
   the 6 mm plate on both sides so the cut is clean).
5. `boolean` cut: body minus both cylinders (`as: bracket`).

## Run it

```sh
drawing123d-cli new bracket.d123
drawing123d-cli run bracket.d123 --ops bracket.json --dry-run --json
drawing123d-cli run bracket.d123 --ops bracket.json --out bracket-out.d123
drawing123d-cli info bracket-out.d123
drawing123d-cli query bracket-out.d123
```

## Expected result (hand-calculated, approximate)

| Check | Expected |
|---|---|
| `info` counts | 1 solid, 0 sketches, 0 groups |
| `query` size (bbox) | 60 × 40 × 40 mm, min (-30, -20, 0), max (30, 20, 40) |
| `query` volume | ≈ 26,301 mm³ |

Volume by hand: plate 60·40·6 = 14,400; wall 60·6·34 = 12,240;
two holes 2·π·3²·6 ≈ 339. Total ≈ 14,400 + 12,240 − 339 ≈ 26,301 mm³.
