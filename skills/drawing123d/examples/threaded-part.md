# threaded-part — block with two M6 threaded holes

中文摘要：40×30×15 mm 方塊，兩顆 M6 盲螺孔深 12 mm，共用同一份命名孔規格。

A block with two blind M6 threaded holes that share one named hole
spec (`add_hole_spec` + `add_hole`), so editing the spec later updates
both holes at once.

## Ops summary

1. `add_prim` box 40×30×15 at the origin (`as: block`) — XY-centred,
   top face at z=15.
2. `add_hole_spec` with `preset: "M6"` and `depth: 12` (`as: m6_spec`) —
   the preset supplies the tap-drill diameter, pitch, and thread profile;
   depth 12 makes it a blind hole. The new spec id is bound to the alias.
3. Two `add_hole` ops on `solid_id: $block`, at x=±12 on the top face
   (`position` z=15, `direction` [0,0,1] = outward normal of the drilled
   face), both referencing `spec_id: $m6_spec`. Positions are in the host
   solid's local coordinates.

## Run it

```sh
drawing123d-cli new threaded-part.d123
drawing123d-cli run threaded-part.d123 --ops threaded-part.json --dry-run --json
drawing123d-cli run threaded-part.d123 --ops threaded-part.json --out threaded-part-out.d123
drawing123d-cli info threaded-part-out.d123
drawing123d-cli query threaded-part-out.d123
```

## Expected result (hand-calculated, approximate)

| Check | Expected |
|---|---|
| `info` counts | 1 solid, 0 sketches, 0 groups; 1 entry in `hole_specs` (ref_count 2), 2 entries in the solid's `holes` |
| `query` size (bbox) | 40 × 30 × 15 mm, min (-20, -15, 0), max (20, 15, 15) |
| `query` volume | ≈ 17,450 mm³ |

Volume by hand: block 40·30·15 = 18,000. Each M6 hole removes at least
the tap-drill cylinder (Ø5 × 12 deep ≈ 236 mm³) and at most the nominal
Ø6 cylinder (≈ 339 mm³); the real thread groove lies between, roughly
275 mm³ per hole. Total ≈ 18,000 − 2·275 ≈ 17,450 mm³ (approximate;
exact value depends on the modelled thread profile).
