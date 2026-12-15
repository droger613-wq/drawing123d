# enclosure — shelled box with filleted edges

中文摘要：80×50×30 mm 盒體，頂面開口抽殼壁厚 2 mm，全部邊 r0.5 圓角。

An open-top enclosure: a solid box hollowed out with `shell`
(2 mm walls), then every edge filleted with a small radius.

## Ops summary

1. `add_prim` box 80×50×30 at the origin (`as: box`) — XY-centred, base at z=0.
2. `shell` with `faces: "top_face"` (semantic selector, resolved in world
   coordinates when the op runs), thickness 2, direction `in` — removes
   the top and hollows the box to a 76×46×28 cavity.
3. `fillet` with `edges: "all"`, r=0.5. The radius is deliberately smaller
   than half the 2 mm wall so the inner and outer rim fillets do not meet.

> Face and edge indices change after feature operations, which is why
> this example uses the `top_face` selector instead of an index. To check
> what a selector resolves to on your solid, run
> `query <file> --select top_face --json`.

## Run it

```sh
drawing123d-cli new enclosure.d123
drawing123d-cli run enclosure.d123 --ops enclosure.json --dry-run --json
drawing123d-cli run enclosure.d123 --ops enclosure.json --out enclosure-out.d123
drawing123d-cli info enclosure-out.d123
drawing123d-cli query enclosure-out.d123
```

## Expected result (hand-calculated, approximate)

| Check | Expected |
|---|---|
| `info` counts | 1 solid, 0 sketches, 0 groups |
| `query` size (bbox) | 80 × 50 × 30 mm, min (-40, -25, 0), max (40, 25, 30) |
| `query` volume | ≈ 22,000 mm³ |

Volume by hand: outer box 80·50·30 = 120,000; cavity 76·46·28 = 97,888;
shell ≈ 22,112 mm³ before fillets. The r0.5 all-edge fillet removes a
little material on convex edges and adds a little on concave ones, so
expect roughly 22,000 mm³ (approximate).
