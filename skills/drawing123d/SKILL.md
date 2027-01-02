---
name: drawing123d
description: Create and edit Drawing123D CAD models from the command line with drawing123d-cli. Use when asked to build, modify, measure, or export a 3D part as a .d123 project by writing a JSON ops list (primitives, booleans, sketches, extrude, shell, fillet, patterns, threaded holes, animation clips), verifying it with info/query/snapshot, or exporting STEP/STL/3MF/GLB/SVG/DXF and animated GLB or offline HTML players.
---

# Drawing123D CLI skill

Drive Drawing123D headlessly: write a JSON list of operations ("ops"),
run it against a `.d123` project file with `drawing123d-cli`, and verify
the result with `info` / `query` / `snapshot`. No GUI needed.

## The CLI

The tool is called `drawing123d-cli` (no version number in the name) and
ships next to the desktop app:

| Platform | Location |
|---|---|
| Windows | `drawing123d-cli.exe` in the same folder as `drawing123d-X.Y.Z.exe` after unzipping |
| Linux | `drawing123d-cli` in the same folder as `drawing123d-X.Y.Z` |
| macOS | Inside the app bundle: `Drawing123D-X.Y.Z.app/Contents/MacOS/drawing123d-cli` (use a terminal; Finder hides it) |

From a source checkout: `cargo build --release -p drawing123d-cli`
(binary at `target/release/drawing123d-cli`).

Subcommands (`drawing123d-cli --help` and `<subcommand> --help` for full
flags; add the global `--json` flag anywhere for machine-readable output):

| Command | Purpose |
|---|---|
| `new <file>` | Create an empty project (`--force` overwrites) |
| `run <file> --ops <ops.json\|->` | Apply a JSON ops array; exactly one of `--out <file>`, `--in-place` (keeps a `.bak`), or `--dry-run` (trial run, saves nothing) |
| `info <file>` | List objects (solids include `material`), counts, hole specs, thread presets, `custom_materials` (id, name, color, `used_by`) |
| `query <file>` | Measure solids: bbox size, volume, face/edge counts; `--id` (repeatable) filters, `--faces` / `--edges` list topology, `--limit` / `--offset` page, `--select <selector>` resolves a semantic selector without modifying; `--anim` lists animation clips, `--clip <id> --t <s>` returns animated poses |
| `lint <file>` | Geometry checks (report only, never blocks): thin walls, interference, small features, watertightness; threshold flags, `--strict`; non-zero exit on error-level issues |
| `collision <file> [--clip <id\|name>]` | Collision preview + interference check (report only): with `--clip`, first-contact time/angle per pair over the animation plus OCCT boolean interference recheck at `--t`; `--tolerance-mm`, `--volume-tolerance-mm3`, `--ignore idA:idB`, `--stop-at-contact`, `--shape-mode mesh|hull|convex`, `--strict`; contacts carry `initial_touch` (allowed mating, not a collision) vs `initial_overlap` with `depth_mm` |
| `physics <file>` | Rigid-body physics (Rapier, fixed timestep): setup from the document or `--setup <JSON\|@file>` (bodies fixed/kinematic/dynamic/wake_on_hit — wake_on_hit stays put until hit, then turns dynamic; hinge/slide joints with limits and motors; hinge units degrees, slide units mm; dynamic/wake_on_hit bodies need density or mass, or `--density` default). Ground plane on by default (setup `ground_enabled`/`ground_height` mm, default height 0 = base grid; `--no-ground` off, `--ground-height <mm>` override); a body's `bounce_dir` launches it at `bounce_speed` mm/s (default 600, 0 keeps impact speed) when woken or hitting the ground. `--handoff-clip <id-or-name>` starts at that clip's end pose and fixed bodies moving at its end keep pushing kinematically. Report only by default, including `suggested_joints` inferred from recorded rotate/move actions (candidates only — include one in the setup to confirm it, never auto-applied); `--duration` overrides. `--bake --out <file>` or `--bake --in-place` writes the setup plus a baked sampled-pose clip (`--clip-name`, default 物理模擬) that replays and exports without the engine |
| `section <file>` | Section query (0.37.0): axis plane cut (default z height, `--axis x\|y\|z --offset mm`), per-object closed loops, net area (holes subtracted), perimeter; mesh-based approximate; `--out section.svg|.dxf` also exports the 2D outline in mm including holes (0.38.2). `lint` report also includes `contacts` contact graph (INTERSECTING/CONTACT/NEAR_GAP/DISJOINT, `--near-gap`/`--contact-tol`). Boolean ops are strict: out-of-bounds approximate results roll back |
| `schedule <file>` | Quantity schedule: parametric walls/slabs/doors/windows/stairs/roofs plus parts and general objects grouped by name and dimensions (`--by-storey`, `--tag <id\|name\|"">` where empty means untagged, `--unit`, `--out schedule.csv` UTF-8 with BOM, `--force`) |
| `query <file> --id <solid> --deviation <mesh> [--tolerance mm]` | How far a rebuilt solid is from the original mesh: percent within tolerance, mean, max, and missing distance (mesh to solid). Rebuild sketches from a mesh with op `mesh_section` (`plane` or `normal`, `at`, `count`/`to`, `tolerance`, `spline`, `constrain`); add constraints to any sketch with op `auto_constrain` |
| `model <file> --id <id> --op decimate\|shell\|bevel\|subsurf` | Mesh modeling (0.38.0): QEM decimate (`--target-faces` or `--ratio`), shell (`--thickness`, `--open-top`), bevel (`--width`), Loop subsurf (`--levels` 1-3); writes back to the same object as a mesh; one of `--out`/`--in-place`/`--dry-run`. Same via ops `mesh_decimate`/`mesh_shell`/`mesh_bevel`/`mesh_subsurf`. Physics panel is gravity+bounce only (duration s, gravity % may exceed 100, restitution, ground toggle+height, optional bounce direction+speed) |
| `ops [name] [--detail]` | List all ops, or print one op's parameters and example |
| `export <file> --out <file>` | STEP/STL/3MF/GLB for solids, SVG/DXF projection (`--view`, `--unit`, `--id`, `--force`); 3MF is multi-object with names/colors in mm, GLB is meters Y-up with names and PBR materials (both reject non-mm `--unit`); `--clip <id\|name\|all>` (repeatable) adds animation clips to a GLB, and `.html` writes one offline player file (all clips unless `--clip` picks some; all scenes unless `--scenes current`; `--lang zh-TW\|en`); `.zip` writes a Bevy 0.20 (Rust) game project with all scenes (same `--scenes` rule), the model, clips, camera, draggable nodes, blocks, physics and the guide (`--model-only` writes just the replaceable `drawing123d` folder; `--include` picks the content) |
| `snapshot <file> --out <png>` | Render a PNG without a GPU (`--view` default `iso`, `--size 800x600`; `--render` for render-preview style; `--engine auto|gpu|cpu --spp N` for path-traced realistic single PNG; auto uses the GPU when available, else multithreaded CPU; noise is removed afterwards unless `--no-denoise`; result JSON `engine_used` says which ran) |
| `frames <file> --clip <id\|name> --out <dir>` | Render an animation clip as numbered PNG frames without a GPU (`--fps` default 30, also `29.97` or `30000/1001`; `--size` default 1280x720; `--view`, `--render`); writes `frame_0001.png`… and `frames.json`, keeps the camera fixed for the whole clip, resumes a matching earlier run and puts different settings in `<dir>-2`; `--force` redoes the folder; `--sequence` (with `--clip all`) merges all clips in list order into one sequential clip, skipping empty 0-second clips |
| `material <action>` | Personal material library, the same file the desktop app's “My Materials” uses (`--lib <file>` to use another): `list`; `check <files..>` (slot per image, suggested name, resolution advice, writes nothing to the library; `--preview p.png [--shape sphere|cube] [--force]` also renders the assembled material on a sphere or cube, like the desktop import preview); `import <files..>` (PNG/JPG, PBR zip, GLB; `--name`, `--size keep\|512\|1024\|2048` default = advice, `--scale <mm>`, `--slot file=slot`); `remove <id\|name>`; `export --out x.d123mat`; `merge <x.d123mat>`; `apply <file> --material <id\|name> --id <obj>...` with `--out` or `--in-place` (material is stored in the project); `add-from-file <file> --material <id\|name>` |

## Always check the ops catalog first

Do not guess parameter names. Before writing ops:

```sh
drawing123d-cli ops --detail --json   # every op: params, defaults, enums, example, plus global rules
drawing123d-cli ops add_prim          # one op in full
```

`--detail` is the authoritative reference for this build: each op's
required/optional fields, defaults, allowed enum values, and a minimal
example. Unknown fields are rejected (`E_SCHEMA`), never ignored.

## Workflow: new → dry-run → run → verify

```sh
drawing123d-cli new part.d123
# write ops.json (a JSON array of op objects)
drawing123d-cli run part.d123 --ops ops.json --dry-run --json
drawing123d-cli run part.d123 --ops ops.json --out part-out.d123 --json
drawing123d-cli info part-out.d123 --json
drawing123d-cli query part-out.d123 --json
drawing123d-cli lint part-out.d123 --json
drawing123d-cli snapshot part-out.d123 --out part.png --view iso
```

- `run` executes 1–1000 ops in order and is atomic: all succeed and the
  file is written, or one fails and nothing changes. Fix the batch and
  re-run it safely.
- `--dry-run` runs the full batch in memory including geometry checks,
  saves nothing, and returns `saved: false`, per-op `results`, the
  `aliases` map, and an `info` summary of the would-be document. Use it
  on every new or edited ops list before the real run.
- Verify after the real run: `info` for object counts and ids, `query`
  for bbox size and volume against your hand calculation, `snapshot`
  for a visual check. Export only after these match.
- Run `lint` after every successful `run`: fix error-level issues, and
  report warning-level issues to the user instead of silently shipping
  them (next section).

## Conventions

- **Units and axes:** all op numbers are millimetres (mm) and degrees,
  regardless of the document's display unit. Z is up. Rotation pivots
  default to the world origin unless the op takes a `pivot`.
- **Primitive origins differ by shape** (see `ops add_prim`): `box` /
  `wedge` are XY-centred with the base at z=0 (`w`, `d`, `h`);
  `cylinder` / `cone` sit on z=0 (`r`, `h` / `r1`, `r2`, `h`);
  `sphere` / `hemisphere` centre at (0, 0, r); `torus` centre at (0, 0, r).
  `pos` then moves the primitive, `rot_deg` rotates about X, Y, Z.
- **Boolean:** `ids[0]` is the target, the rest are tools
  (`union` / `cut` / `common`). The result is a new object; inputs are
  consumed. For cut tools, overshoot the target (e.g. a hole cylinder
  starting below the plate and ending above it) for a clean cut.
- **Mouldings, railings, skirting:** `nurbs` with `kind:"sweep"` follows
  a path of several lines and arcs; straight corners are mitred, arcs must
  be tangent to their neighbours, and a closed path gives a closed ring.
  Draw the profile on a plane that crosses the path; it keeps its offset.
- **Lines to surfaces:** `extrude` on a sketch with no closed region pulls
  its lines into surfaces without thickness. With a closed region it makes
  a solid; pass `lines` (entity ids) to pull just those lines instead, and
  `connected:true` to include the lines joined to them.
- **One face, one material:** `paint_face` colours a single face (or
  gives it a preset or custom material, with texture `offset`,
  `angle_deg`, `scale`); `set_material` / `set_color` repaint the whole
  object and replace it. Kept in GLB, HTML and Bevy exports only.
- **Dividing a face:** `divide_face` cuts a flat face into pieces with
  polylines (world coordinates; both ends must reach the face's edges).
  It adds a sketch on that face and leaves the solid unchanged. Read each
  piece's `area` and `point` from `query`, then `extrude` one piece
  (`point`) or colour it with `fill_region`. Lines in any new sketch also
  cut each other where they cross.
- **Face/edge references** (`shell.faces`, `fillet`/`chamfer`/`edge_tweak`
  `.edges`, `face_extrude.face`) accept index lists, `"all"` (not for
  `face`), or **semantic selectors** (next section). Prefer selectors:
  indices change after feature ops, selectors re-resolve at execution
  time. If you do use indices, get them from `query <file> --faces` /
  `--edges` (match by normal/centre/length), never assume them.

## Semantic selectors

Wherever a face/edge reference is accepted, you can write a selector
instead of indices: a shorthand string (`"top_face"`) or a parameterised
object (`{"select":"faces_by_normal","normal":[0,0,1],"angle_deg":5}`).
Selectors resolve in **world coordinates** against the geometry as it is
when that op runs — including earlier ops in the same batch — so they
survive index churn. Singular selectors must match exactly one face/edge:
a tie is `E_AMBIGUOUS` with the candidates listed (never a silent pick);
a plural selector matching nothing is `E_NOT_FOUND`; unknown names or
parameters are `E_SCHEMA`. Verify a selector first with
`query <file> --select top_face --json` (or `--select '<json object>'`);
each solid returns `selection` with the resolved `indices` and face/edge
info, or `selection.error`. Selectors apply to plain solid nodes only
(assembly instances / part instances cannot take feature ops directly).

Faces: `top_face` / `bottom_face` (planar, normal ≈ ±Z, highest/lowest;
`angle_deg` default 5), `largest_face` / `smallest_face`,
`vertical_faces` / `horizontal_faces` (planar; `angle_deg` default 5),
`faces_by_normal` (`normal` required), `planar_faces` / `curved_faces`,
`face_near` (`point` required, `max_dist` optional; nearest centre).

Edges: `longest_edge` / `shortest_edge`, `vertical_edges` /
`horizontal_edges` (straight edges; `angle_deg` default 5),
`edges_by_dir` (`dir` required, either direction counts),
`closed_edges` / `open_edges` (closed curves like circles vs the rest),
`top_edges` / `bottom_edges` (midpoint height within `tol`, default
0.01 mm, of the extreme), `edge_near` (`point` required, `max_dist`
optional; nearest midpoint).

```json
[
  {"op": "add_prim", "kind": "box", "params": {"w": 80, "d": 50, "h": 30}, "as": "box"},
  {"op": "shell", "id": "$box", "faces": "top_face", "thickness": 2},
  {"op": "fillet", "id": "$box", "edges": "vertical_edges", "r": 2}
]
```

## Importing files

Op `import` (`{"op":"import","path":"house.skp","as":"house"}`) reads STL,
STEP, `.123dx`, SVG, DXF, GLB and SketchUp `.skp` (SketchUp 3–2026), with the
format taken from the extension. A `.skp` becomes one mesh object per visible
group / component placement, named as in SketchUp, with colors, textures and
UVs kept as custom materials; tags are kept (switched-off ones stay off), hidden
placements are skipped, faces keep their front side only, and lines / text / dimensions are not
imported. Above 2000 placements the model is merged into a few objects by
material; above 2 million expanded faces or 300 MB it is refused. `unit` is
only for STL. Imported meshes are not solids: run `convert_mesh` before
booleans or STEP export.

## Materials from the personal library

Typical flow: `material check <files..>` to confirm each image's slot
and the resolution advice (override with `--slot file=slot`; slot keys
are `base_color`, `normal`, `normal_dx`, `roughness`, `gloss`,
`metallic`, `occlusion`, `packed`, `emissive`, `height`, `ignore`), then
`material import`, `material list` for the id, and `material apply`
onto solid ids from `info`. Applied materials (and their textures) are
stored in the `.d123`, so the file opens with them anywhere; `info`
shows them under `custom_materials`. The library commands are CLI-only:
the MCP server's file sandbox cannot reach the user's settings folder.

## Lint: geometry checks

`drawing123d-cli lint <file> --json` checks the document and only
reports — it never blocks saving or exporting. The report's `data`
has `summary` (`errors`/`warnings`/`infos` counts), `issues` (each
with `rule`, `severity`, `object_id`, `object_name`, English
`message`/`hint`, and `measured` vs `threshold` when applicable),
`checked_objects`, `skipped` (checks that did not run, with reasons),
and the `options` used. Measurements are mesh-based approximations.
Exit code is non-zero when error-level issues exist; `--strict` also
fails on warnings (for CI / agent loops).

Rules — error: `empty_document`, `mesh_failed`. Warning:
`sketch_no_region`, `sketch_under_defined` (conflicting constraints),
`not_single_solid`, `bad_faces`, `not_watertight`, `tiny_volume`,
`flat_bbox`, `small_fillet`, `small_chamfer`, `thin_shell`,
`small_hole`, `thin_wall` (raycast-measured wall thickness),
`interference` (boolean intersection volume). Info:
`sketch_under_defined` (DOF left), `tiny_face`, `short_edge`,
`hidden_objects`, `duplicate_name`, `unnamed`, `no_material`,
`bbox_overlap` (bounding boxes overlap, interference unconfirmed).

Thresholds are mm, default to FDM-printing assumptions, and can be
overridden (0 disables a check): `--min-wall 1.2`, `--min-hole-d 1.0`,
`--min-fillet-r 0.2`, `--min-chamfer-d 0.2`, `--tiny-face-area 0.01`,
`--short-edge 0.05`. The interference boolean runs automatically
when there are at most 16 visible solids; `--interference` forces it,
`--no-interference` leaves only the bbox hint. Hidden solids are
excluded from interference pairs. Touching vs separated cannot be
distinguished by the boolean, so near-zero intersection volume is
not reported.

## MCP server

`drawing123d-cli mcp [--root DIR]` runs an MCP server over stdio with
13 tools mirroring the CLI subcommands: `new`, `info`, `run`, `query`,
`ops`, `export`, `snapshot`, `frames`, `lint`, `collision`, `physics`, `section`, `model`. Arguments match the CLI flags
(`run` takes the `ops` array directly, no file needed). All file paths
are confined to the root directory (default: the working directory the
server was started in); escaping it is an error. Tool failures return
`isError` with the same envelope in `structuredContent`
(`code`/`op_index`/`hint` for self-correction); `snapshot` returns the
PNG as image content. There is no cross-call state — every call reads
the file fresh.

Claude Code: `claude mcp add drawing123d -- /path/to/drawing123d-cli mcp --root .`

Claude Desktop / other clients (`mcpServers` JSON):

```json
{
  "mcpServers": {
    "drawing123d": {
      "command": "/path/to/drawing123d-cli",
      "args": ["mcp", "--root", "/path/to/project-folder"]
    }
  }
}
```

## Aliases: `as` and `$name`

Any op that creates something can bind a name with `"as": "plate"`.
Later ops reference it as `"$plate"` wherever an id is expected (`id`,
`sketch`, `host`, any `*_id` field, and inside `ids` / `*_ids` arrays).
`"$last"` means whatever the most recent creating op made. If an alias
holds several ids (e.g. pattern copies), using it inside an `ids` array
expands to all of them; using it in a single-id field is an
`E_AMBIGUOUS` error. `as` on an op that creates nothing (e.g. `shell`,
`fillet`, `translate`) is an error — those modify the object in place,
so keep referencing the original alias. `last` is a reserved name.

```json
[
  {"op": "add_prim", "kind": "box", "params": {"w": 60, "d": 40, "h": 6}, "as": "plate"},
  {"op": "add_prim", "kind": "cylinder", "params": {"r": 3, "h": 10}, "pos": [0, 0, -2], "as": "hole"},
  {"op": "boolean", "kind": "cut", "ids": ["$plate", "$hole"], "as": "part"}
]
```

## Scenes

One `.d123` file can hold several scenes (rooms, floors, tools). Each has its
own objects, annotations, animation, physics, interaction and cameras; the
parts library, hole specs and custom materials are shared.

- Every op, `info`'s `objects`, `export` and `snapshot` work on the current
  scene only, except `export --out a.html`: with several scenes it includes them
  all, opening on the start scene, with a scene menu (`--scenes current` for one
  scene; also the default with `--id` or `--clip`). The result lists `scenes`,
  `start` and `empty_scenes` (left out because they have no solids). `info` lists all of them under `scenes` (`id`, `name`,
  `objects` count, `active`, `start`).
- `scene_add` creates an empty scene and makes it current, so later ops in the
  same batch build in it; `copy_id` duplicates a scene instead (object ids stay
  the same). `scene_switch` changes the current scene.
- One model can appear in several scenes: `scene_place` (`ids`, `scene_id`)
  puts top-level objects of the current scene into another one (`"remove": true`
  takes them out again), and `scene_add` with `copy_id` and `"share": true`
  shares everything. Shape, name, color, material and holes then change in every
  scene; position, rotation, scale and visibility stay per scene. In `info`, a
  shared object has `scenes` (the names). `scene_unshare` (`ids`) makes the
  objects of the current scene independent.
- `scene_rename`, `scene_move` (`index` from 0), `scene_start` (opening scene)
  and `scene_delete` (at least one must remain) take `id`: a scene id, its
  name, or an alias.
- Connect scenes: `interact_places_set` replaces the current scene's `entries`
  (`name`, `at` = where the object's bottom centre lands, `turn`, `object`) and
  `zones` (`name`, `at` = bottom centre, `size` [w,d,h], `turn`), plus
  `own_vars` (variables reset to 0 on every visit; others carry over to the
  same-named variable). Then `interact_route_add` (`object`, `zone` or omit it
  for a click, `scene_id`, `entry`) writes the blocks that change scene. Set
  the entry in the destination scene and the zone in the departure scene.
  `info` lists `interact_places`, `routes` (every change-scene block and where
  it leads; `to: null` = no destination) and `scenes[].reachable`. Changing
  scene works when played in the desktop and web apps and in exported HTML that
  includes all scenes.
- `open_group` (`id`) lets the following operations in the same batch edit the objects
  inside a group directly and adds new objects to it; `close_group` (`all`) leaves it.
  Groups left open are closed when the batch ends.
- Building elements: `add_wall` (`points` + `closed`, or `sketch` to turn a sketch's lines
  into walls; `thickness`, `height`, `align`) joins corners by itself. `add_slab` does the
  same for a closed outline. `add_opening` (`wall`, `kind`: door / window, `segment`,
  `along`, `sill`, `width`, `height`) places a door or window and cuts the wall; moving,
  copying or deleting it updates the hole, and it follows when the wall moves. Change them
  with `edit_wall`, `edit_slab` and `edit_opening`. `info` shows `wall`, `slab` and
  `opening`; `wall.editable` is false once another tool has reshaped the wall. Lengths are
  in mm.
- `add_stairs` (`height`, `steps`, `going`, `shape`: straight / left / right / back_left /
  back_right, `rail`: none / left / right / both, `rail_height`: mm, default 900) starts at the
  middle of the first step and climbs toward +Y; `turn` rotates it. Any horizontal slab right
  above the stairs gets an automatic stairwell opening that updates or heals with the stairs.
  `add_roof` takes a `wall` (follows the wall on edits and matches non-rectangular closed walls),
  or `width` + `depth` + `pos`; `kind` is gable, hip or shed, with `angle`, `overhang` and
  `gable` (gable-end wall thickness, 0 = none). Change them with `edit_stairs` and `edit_roof`.
- `add_component` (`component`: built-in door/window/furniture id; `wall`/`segment`/`along`/
  `sill`/`flip`/`turn` for openings which auto-cut the wall, or `pos`/`turn`/`name` for furniture
  groups with bottom `z=0` facing `-Y`). Use `ops` with `name: "add_component"` to list all ids.
- `add_storey` (`name`, `height`, `below` for a basement, or `copy_of` to repeat a whole
  storey right above it) also makes that storey current, so new objects belong to it.
  Coordinates stay in world space: read each storey's floor `z` from `storeys` in `info`.
  `edit_storey` (`storey` by name or id, then `name`, `height`, `hidden` or `"delete": true`)
  moves everything above when the height changes, and full-height walls and stairs follow.
  `set_storey` switches the current storey, or moves `ids` to another one without moving them
  in space.
- Saved sections: `add_section` (`name` optional, auto-numbered; `axis`: `x`/`y`/`z`,
  default `z`; `offset` in mm along that axis) stores a section plane in the project, per
  scene; there can be many. `edit_section` (`section` by name, id or `$alias`, then `name`,
  `axis`, `offset` or `"delete": true`) changes or removes one. `info` lists them as
  `sections` (`id`, `name`, `axis`, `offset`).
- Sheets (drawing layout): `add_sheet` (`name` optional, auto-numbered; `paper`:
  `a4`/`a3`/`a2`/`a1`, default `a3`; `landscape` default `false` portrait; `scale`
  is the denominator, 50 means 1:50, default 50; `title`/`subtitle` for the title
  block, empty title uses the sheet name; `views`) stores a sheet in the project,
  per scene; `as` binds the sheet id. Each view is
  `{kind, storey, dir, section, pos, scale}`: `kind` is `plan` (optional `storey`
  by name, id or `$alias`, default the current storey; cut height is the storey
  floor + 1200 mm, section fill plus everything below projected down),
  `elevation` (`dir`: `front`/`back`/`left`/`right`, default `front`, orthographic
  with hidden lines), or `section` (requires `section`, a saved section by name, id
  or `$alias`; fill plus the part behind the section plane projected). `pos` is
  the view's lower-left corner in paper mm (origin at the paper's lower-left);
  when omitted, views take grid slots `[15 + (i % 2) * 190, 15 + (i / 2) * 130]`
  by index. A view's `scale` overrides the sheet scale. `edit_sheet` (`sheet` by
  name, id or `$alias`, then `name`, `paper`, `landscape`, `scale`, `title`,
  `subtitle` and/or `add_view` with one view object; `remove_view` with a view id
  from `info`, or `"delete": true`, each alone) changes a sheet. A saved section
  referenced by a sheet cannot be deleted. `export_sheet` (`sheet`, `format`
  `svg`/`dxf`/`pdf`, optional `path`, `force`) renders the sheet with frame and
  title block: SVG declares the paper size in mm; DXF is in mm with paper
  coordinates 1:1, layers matching the sheet layers and real DIMENSION
  entities; PDF is paper-size 1:1 with selectable/searchable Chinese text.
  With `path` it writes that file (extension must match `format`) and the
  message carries the path; `svg`/`dxf` without `path` return the text itself
  as the message, `pdf` requires `path`. `info` lists `sheets`
  (`id`, `name`, `paper`, `landscape`, `scale`, `title`, `subtitle`, `views` with
  `id`, `kind`, `pos`, `scale` and `storey_id`/`dir`/`section_id`, `dims` with
  `id`, `view_id`, `a`, `b`, `offset`).
- `set_tag` (`ids`, `tag`: name or id, created if missing, omit to clear) sorts objects
  into tags; `edit_tag` (`tag`, then `name`, `hidden` or `"delete": true`) renames, hides
  the whole kind, or deletes the tag and keeps its objects. `set_locked` (`ids`, `locked`)
  protects objects: any op that would move, change or delete them fails. `info` lists
  `tags`, and `tag` / `locked` on objects.
- `set_props` fills in an object's custom properties, for example
  `{"op":"set_props","id":"$box","props":[{"name":"weight","value":12.5}]}`. It replaces
  the whole list (empty clears it); `info` lists them as `props`. Code in an exported
  Bevy project reads them from `Part`: `get("weight")` or `number("weight")`.
- A Bevy project also carries every character's motions (`--include figures` for only
  those); its code plays them with `Figures`: `play("Worker", "Walk")`, `once`, `stop`.
- `guide_set` replaces the guide: ordered `steps` that explain the model across
  scenes. Each step may have `scene` (id or name; default current), `view`
  (`pos`, `target`, `fov`, `flat`, `roll`, `path`) or `shot` (a saved camera of
  that scene), `clip`, `mark` (`{"id": …}`, the object to highlight), `text`
  (Chinese) and `text_en` (max 160 characters each; viewers can switch when both
  are used), `voice` and `voice_en` (narration: path of an MP3, M4A, WAV, OGG or
  FLAC file, max 120 seconds; omit to keep what the step with the same `id` has,
  `""` = none), `next` and `secs` (0.5-600; omit to work it out from the text,
  narration, clip and recorded move). `next` is how viewers move on: `"button"` (default),
  `"auto"`, `"mark"` (tap the highlighted part), `"end"`, or
  `{"choice": [{"text": …, "text_en": …, "to": …}]}` with up to 6 choices of 40
  characters; `to` is a step number from 1 or a step `id`, omitted = finish.
  `music` (`{"sound": …, "volume": 0-100}`, `sound` = `happy`, `calm`, `tense`,
  a sound file up to 300 seconds, or `""` for none) repeats through the whole
  guide; omit to keep it. Branches rejoin with a one-choice step or finish with `"end"`. Pass `id` to
  keep an existing step. `info` lists `guide` with `plays_secs` per step, `total_secs`, `music`,
  `sounds` (`id`, `name`, `secs`) and `missing` (`scene`,
  `clip`, `mark`, `acts`, `choice` that were deleted since). The desktop and web apps edit and
  play the steps. `export --out a.html` (or `.zip`) includes them and opens with the first
  one; `--include guide` exports only the steps with the scenes, clips and
  recorded moves they use, and `guide_steps` in the result is how many went in.
  The guide's MP4 video (captions, narration, music) is made in the app only:
  Guide → Export MP4….
  A Bevy project opens with the guide too; its code can use `Guide` to open or close it.
  `acts` lets characters of that scene demonstrate the step, one entry per
  character: `{"figure": id, "go": entry, "take": {"id": …}, "reach": {"id": …},
  "motion": …}`. They run in that order: walk to an entry of
  `interact_places_set`, pick up an object (it stays in the hand in later steps
  until `"put_back": true`), touch an object, play a motion. The step's `clip`
  waits for the hand of `reach` and the hand follows the object, so a door opens
  when it is touched. `grip` (`{"along": 0-1, "turn": [x,y,z]}`) adjusts how the
  tool is held, `"left": true` uses the left hand. Characters need arms:
  `figure_build`, or an imported skeleton with usual bone names. They act in the
  desktop and web apps, in the guide's MP4 and in exported HTML and
  Bevy projects that include the guide.

## Characters

`import` of a GLB with a skeleton or animations makes one group that keeps its
bones and motions. `info` lists them under `figures` (current scene): `id` (the
group), `name`, `rig` (characters with the same `rig` share bones and motions),
`bones` (`name`, `parent` index) and `motions` (`id`, `name`, `secs`).
`figure_build` (`ids`, `name`, `joints`, `parts`) gives a group or a set of
top-level objects 15 human bones and makes them one character. The model should
stand upright and face -Y (its left hand is at +X). Joints are guessed from the
overall size; `joints` overrides them (`{"head":[0,0,1500]}`), so check the
proportions and pass real positions for big heads or unusual bodies. Meshes bend
at the joints; CAD solids follow the nearest bone as a whole, so model the body
in separate parts. `parts` (`{"s_3":"left_hand"}`) fixes an object to one bone;
use it for hats, glasses and tools. Run it again on the character to adjust;
`info` shows its current `joints`.
`figure_motion_add` (`id`, `preset` or `keys`, `name`) adds a motion to a
character made by `figure_build`: a preset (`stand`, `walk`, `run`, `wave`,
`nod`, `reach`, `pick_up`, `sit`), or your own poses as `keys`
(`[{"secs":0},{"secs":0.6,"turns":{"right_upper_arm":[0,160,0]}}]`). Angles are
degrees about X, Y, Z from standing at attention with the arms down: forward is
-X for arms and thighs, a knee bends with +X, an elbow with -X, and lifting
sideways is -Y on the left and +Y on the right. The body height follows so the
feet stay on the ground; set `still` when squatting or sitting.
`figure_motions_set` (`id`, `motions`: `[{"id": …, "name": …}]`) keeps only the
listed motions, in that order, and can rename them; dropping unused ones makes
the file smaller. Ungrouping a character lets go of its bones. Snapshots and
exports show the still pose; only the app's Characters panel plays motions.

## Interaction nodes

A node says how one object may move when someone drags it in the preview.
Setting a node never moves the model.

- `interact_node_set` adds or replaces the node of `target` (same target
  forms as animation actions). `pos` and `rot_deg` place it in world
  coordinates; `dofs` lists the open directions (`tx` `ty` `tz` `rx` `ry`
  `rz`) as `"free"`, `"fixed"` or `[min, max]` (mm / degrees, 0 is where
  the object is when the node is placed), along the node's own axes.
  Hinge: `{"rz": [0, 90]}`; slider: `{"tx": [0, 200]}`. `attach` makes the
  object follow another one.
- `interact_track_set` makes `target` move along something on
  `source_id` instead: a sketch line (`entity_id`, default the first; lines that touch end
  to end count as one path), an `edge` or a `face` index of a solid. The
  object keeps its distance and follows `source_id` when that moves. `follow:
  false` keeps its direction; `range: [min, max]` (mm from the path's
  start) limits lines and edges. A path has one value, `tx` = mm from the
  start; a cylinder face becomes an ordinary node with `tz` and `rz`.
- `interact_pose_apply` moves the object to `values` and writes that into
  the model; `interact_node_delete` removes a node. `info` lists them
  under `interact_nodes`.
- `interact_logic_set` replaces all interaction blocks with a Blockly
  workspace (`workspace`: object, or JSON text for long scripts; `{}` clears).
  Block types are in `crates/logic-ast/assets/blocks.json`: e.g.
  `d123_on_click` (`OBJ`, `AGAIN`: `ignore`/`restart`) followed through `next`
  by `d123_node_to` (`NODE`, `AXIS`: `tx`..`rz`, inputs `VALUE`, `SECS`).
  `OBJ` is an object id (`assembly/instance` for parts of an assembly),
  `NODE` a node id. Blocks with problems are saved too: check
  `info` → `interact_logic.issues`. The desktop and web apps
  run them with "Try it", and `export --include logic` puts them in the HTML or
  the Bevy project (`.zip`).
  Standard Blockly blocks work as they are: `controls_*`, `logic_*`, `math_*`,
  `text_*`, `lists_*`, `variables_*`, `procedures_*` and `colour_*`.
  Events, each with `AGAIN: ignore|restart`: `d123_on_start`, `d123_on_click`,
  `d123_on_drag_start` and `d123_on_drag_end` (`OBJ`), `d123_on_limit` (`NODE`,
  `AXIS`, `END: max|min`, when a node reaches its limit), `d123_on_key` (`KEY`:
  `Space`, `Enter`, `ArrowUp`.., `A`-`Z`, `0`-`9`), `d123_on_every` (field `SECS`)
  and `d123_on_message` (`MSG`, sent by `d123_broadcast` with the same `MSG`).
  Actions: `d123_path_to` (`NODE` on a path, inputs `PCT` 0-100, `SECS`),
  `d123_play_clip` (`CLIP` id, `WAIT: end|none`), `d123_stop_clip`, `d123_show`
  (`OBJ`, `SHOW: on|off`), `d123_set_color` (`OBJ`, `COLOR` from its list; any
  color: `d123_paint`), `d123_set_drag` (`OBJ`, `DRAG: on|off`), `d123_show_text`
  (input `TEXT`), `d123_go_home` (everything back to the start) and `d123_wait`
  (input `SECS`).
  Values: `d123_node_value` (`NODE`, `AXIS`) and `d123_min_max` (inputs `A`,
  `B`, `OP: MAX|MIN`).
  Physics blocks: `d123_physics` (`RUN: start|stop`) comes first; then
  `d123_push` (`OBJ`, `DIR: z|-z|x|-x|y|-y`, input `SPEED` mm/s, added to the
  current speed), `d123_set_velocity` (`OBJ`, `AXIS: x|y|z`, input `VALUE` mm/s),
  `d123_set_gravity` (input `PCT`, 100 = Earth), `d123_set_body` (`OBJ`,
  `BODY: move|fixed`) and `d123_put_back` (`OBJ`). Events: `d123_on_hit` (`OBJ`,
  `OTHER`) and `d123_on_ground` (`OBJ`). Values: `d123_speed` (`OBJ`,
  `AXIS: all|x|y|z`), `d123_touching` (`OBJ`, `OTHER`) and
  `d123_touching_ground` (`OBJ`).
  Angles in `math_trig` and `math_atan2` are degrees.
  Functions are the standard `procedures_*` blocks: a call names its function
  in `extraState` (`{"name", "params": [names]}`, inputs `ARG0`..), and the
  definition lists `{"params": [{"name", "id"}]}`, where `id` is a variable
  in `variables`. Parameters only exist inside the function.
  `workspace` also takes Blockly XML as text; blocks without an event
  (`d123_on_start` …) above them never run.
  Text and list blocks (`text_*`, `lists_*`, `controls_forEach`,
  `math_on_list`) are the standard ones too; positions count from 1, and a
  search that finds nothing gives 0. Where Blockly stores `extraState`
  (e.g. `{"isStatement": true}` for `lists_getIndex` with `MODE: REMOVE`),
  include it, or Blockly itself cannot open the file.
  `d123_paint` (`OBJ`, input `COLOR`) takes the standard color blocks
  (`colour_picker` with `COLOUR: "#rrggbb"`, `colour_rgb`, `colour_blend`,
  `colour_random`) or a variable holding a color.
  Scene blocks: `d123_on_zone` (event, `OBJ`, `WAY: in|out`, `ZONE` = a zone id)
  and `d123_go_scene` (`ENTRY` = `sceneId` or `sceneId/entryId`, input `SECS`
  for the fade; it ends its stack).
  Camera blocks: `d123_camera_to` (`SHOT` = a camera view id, input `SECS`),
  `d123_camera_play` (`SHOT`; plays that view's recorded `path`; when it was recorded around an object, that object moves along),
  `d123_camera_look` (`OBJ`, `SECS`), `d123_camera_zoom` (inputs `SCALE`,
  where 2 is twice as big and 0.5 half, and `SECS`) and `d123_camera_player`
  (`ALLOW: on|off`, `WHAT: turn|zoom`). Moves wait until they finish.
  `d123_camera_follow` (`OBJ`, `SIDE: behind|side|top|keep`) keeps following
  until `d123_camera_stay` or another move.
  `d123_camera_first` (`OBJ`, input `SPEED` mm/s) is first person: it starts
  physics, walks the object with an on-screen joystick (or WASD) and puts the
  camera at its eye height; walls stop it. Use one upright solid as the player.
  `d123_spawn` (`OBJ` template, `AT` object, inputs `DX`/`DY`/`DZ` mm) copies an
  object while running, centred on `AT` plus the offset; `d123_delete` (`OBJ`)
  removes one. Target fields also accept `@new` (the copy just made), `@this`
  (the object that triggered the event) and `@other` (the other one in a hit).
  `d123_shoot` (`AT` shooter, `OBJ` template, input `FAST` mm/s) copies `OBJ` in
  front of `AT` and launches it where the camera looks, starting physics; with
  `AT` = the first-person object it leaves from the eye. Pair it with
  `d123_on_hit` + `d123_delete` for shooting games.
  Copies share the template's events and physics; at most 200 at once. Nothing
  is written to the model.
  Sound blocks: `d123_sound_play` (`SOUND: shoot|hit|explode|jump|coin|win|lose|
  click`) plays once, `d123_music_play` (`SOUND: happy|calm|tense`) repeats,
  `d123_sound_stop` (`WHAT: all|sound|music`) and `d123_sound_volume` (`WHAT`,
  input `VOLUME` 0-100). They never wait.
  On-screen controls: `d123_on_button` (event, `LABEL` = the button text),
  `d123_stick_drive` (`OBJ`, input `SPEED` mm/s; needs `d123_physics` started
  and the object moving) and `d123_stick` (`WAY: right|up|x|y`, a number from
  -1 to 1; `x`/`y` are world directions relative to the camera).
- `interact_camera_set` replaces the camera settings: `shots` (each `name`,
  `pos`, `target` in world mm, optional `fov` and `flat`: true for a
  2D view where distance does not change size, `roll` in degrees, and `path`
  with recorded `frames` `[secs, x,y,z, target x,y,z, roll]` from 0 s; omit
  `path` to keep the recording of a view whose `pos`/`target` are unchanged), `start` (name or id of the
  opening view; a recorded `path` plays when the game or file opens), `lock_turn`, `lock_zoom` (players cannot orbit / zoom and
  pan). `fov` covers the square in the middle of the screen, so it shows the
  same area on a phone held either way. `info` lists it under
  `interact_camera`; `export --include camera` exports only this.
- `export <file> --out a.html` includes the nodes: the viewer lets people
  drag the objects by mouse or touch, with the same limits and attachments.
  `--include interact` leaves the animation out, `--include animation`
  leaves the nodes out; the result's `interact_nodes` is how many went in
  (0 when none of the exported objects can move).

## Animation clips

A `.d123` can hold animation clips (door swings, drawers sliding out,
parts moving along a sequence). The desktop and web apps record them in
the Animation tab; the CLI writes the same data directly. Clips never
move the model: `query`, `export` and `snapshot` still see the model as
built, unless you run `apply_anim_pose`.

- `anim_clip_add` makes an empty clip (`name`, optional `loop_mode`
  `once` / `loop` / `ping_pong`); bind it with `as`.
- `anim_action_add` appends one action to a clip. `motion.type` is
  `move` (`delta`), `rotate` (`axis`, `angle_deg`, `pivot`; signed, may
  exceed 360°), `scale` (`factor`, optional `pivot`), `pose` (per-target
  `items`) or `dwell`. Targets are `{"id": …}` for any node (solid,
  sketch, group, library instance, whole assembly) or
  `{"assembly_id": …, "instance_id": …}` for one part inside an imported
  STEP assembly. Vectors and pivots are in `frame` (`parent` default,
  `local`, `world`). `start: after_previous` (default) waits for the
  previous group; `with_previous` runs in parallel. `duration` (s,
  default 1), `delay`, `easing` (`linear` / `ease_in_out`), `reversed`.
- `apply_anim_pose` writes the pose at time `t` back into the model.
- Timing: `with_previous` joins the previous action's group and starts at
  the group's start plus its own `delay`; `after_previous` starts when
  every action of the previous group has finished, plus `delay`. A
  `dwell` (no targets) holds the pose. The clip lasts until the latest
  end. Door 5 s, drawer `with_previous` 1 s → both start at 0; a next
  action `after_previous` starts at 5; give the drawer `delay: 1` and it
  runs 1–2 s. Speed is set per action (`duration`, `delay`, `easing`);
  there is no whole-clip speed factor.
- Editing (each op is one undo step; ids come from `query --anim` or `as`):
  `anim_action_edit` (any field of one action, including a child inside
  a group; `targets` re-points a broken target, `disabled` pauses it,
  `reversed` plays it backwards; changing a physics-baked sampled
  action's `duration` stretches its sampled keys, it does not
  re-simulate), `anim_action_delete`,
  `anim_action_move` (new `index` among its siblings),
  `anim_action_reverse` (one id flips `reversed`; several consecutive ids
  are reversed as a block), `anim_action_copy` (to another clip and/or
  other `targets`), `anim_group` / `anim_ungroup` (consecutive siblings
  become one action that moves as a block).
- Clips: `anim_clip_rename`, `anim_clip_copy`, `anim_clip_delete`,
  `anim_clip_reorder`, `anim_clip_play` (`loop_mode`, `export_repeats`),
  `anim_clip_reverse` (new clip that plays the original backwards, in
  mirrored time), `anim_clip_update_start` (re-reads the start pose from
  where the model is now).
- `anim_from_explode` turns the explode view into a clip: `percent`
  (default 100) and `duration`; with `clip_id` it appends to that clip,
  with `action_id` it regenerates that explode action after you changed
  the explode settings. It never changes the document's explode percent.
  Needs an assembly, library instances, or `set_explode_objects` first.
- `anim_path_add` moves targets along a path made of sketch entities,
  which may come from several sketches on different planes. `segments`
  lists `{"sketch_id", "entity_id"}` in travel order (add
  `"reversed": true` to run one backwards, or let `auto_orient`, on by
  default, pick each direction from the neighbouring ends);
  `{"kind": "bridge"}` inserts a straight line to the next segment.
  Segments must touch within `join_tol` (default 0.01 mm): a gap is an
  error naming the two segments and the distance, and nothing is filled
  in automatically. `auto_extend: true` follows touching entities after
  the last one, across sketches, until a branch, a gap or a loop.
  `base` (world point, default the targets' bounding-box centre) is the
  point that rides the path; `align_start: true` moves it onto the path
  start at t = 0, `false` keeps the current offset and moves along the
  same shape. `orient` is `{"mode": "fixed"}` (default) or
  `{"mode": "tangent", "forward": [..], "up": [..]}`, which turns the
  forward axis with the path and keeps up as close as it can; tangent
  turns are continuous across segment joins, and real corners (> 15°)
  turn instantly. `closed_start` (0–1) picks where a closed loop
  starts. Paths follow later sketch edits; a deleted sketch keeps the
  action and `query --anim` reports it. `query --anim` shows each path
  action's `path` (`length`, `start`, `end`, `closed`, `corners`, or
  `ok: false` with the error). A sketch that moves with a target cannot
  be its path.
- Verify with `query <file> --anim` (clips, each action's time span,
  diagnostics) and `query <file> --clip <id> --t <seconds>` (local and
  world `pos`, `rot_deg`, `scale` and matrix of every animated object).
- Export: `export <file> --out a.glb --clip <id|name|all>` writes a GLB
  with the node tree and one glTF animation per clip (local TRS tracks,
  meters Y-up, repeated parts share one mesh); without `--clip` a GLB stays
  static. `export <file> --out a.html` writes a single offline HTML file
  with the model, the clips and a three.js player (orbit, play, pause,
  replay, timeline drag, clip switch); it opens from disk with no
  internet. `--lang en` switches the player's labels. The JSON result
  lists each clip's `length`, `export_length` (twice as long for
  `ping_pong`), `keys` and `diagnostics`; a sheared pose glTF can't hold
  is reported as `shear_not_representable` with the target. `--id`
  limits the export to those objects, and clip targets outside it are
  listed in `skipped`. The desktop and web apps export the same files
  from Export… (HTML format) or the Animation tab.
- Frames: `frames <file> --clip <id|name> --out <dir>` renders the clip
  as PNG frames for video. Frame `i` (from 0) is taken at `i / fps` over
  the half-open range [0, T), so a 5 s clip at 30 fps gives 150 frames and
  1.25 s gives 38 (real length 38/30 s); `ping_pong` and `export_repeats`
  use the exported length, with no extra end frame. Files are
  `frame_0001.png` upward, and `frames.json` records `fps` (numerator and
  denominator), `frame_count`, size, `job_id`, `status` and
  `completed_file_ranges`. Each frame is written to a temp file and renamed
  before it is recorded, so a stopped run resumes: matching settings check
  each finished frame's size and checksum and redo only missing or broken
  ones, while different settings go to `<dir>-2` and leave the old frames
  alone. Make a video with
  `ffmpeg -framerate 30 -i <dir>/frame_%04d.png -pix_fmt yuv420p out.mp4`.
  The desktop and web apps have Export frames… in the Animation tab: it
  renders from the real viewport with its materials and lighting at the
  chosen size, without selection boxes, handles or hints. Desktop writes
  to a clip-named folder and resumes the same way; the web app downloads
  a ZIP (split above about 200 MB) and can't resume after the tab closes.

```json
[
  {"op": "anim_clip_add", "name": "Open", "as": "open"},
  {"op": "anim_action_add", "clip_id": "$open", "targets": [{"id": "$door"}],
   "motion": {"type": "rotate", "axis": [0, 0, 1], "angle_deg": -90, "pivot": [-282, -200, 0]}, "duration": 1.5},
  {"op": "anim_action_add", "clip_id": "$open", "targets": [{"id": "$drawer"}],
   "motion": {"type": "move", "delta": [0, -300, 0]}}
]
```

## Fixing errors

With `--json`, failures come back as
`{"api": 1, "ok": false, "error": {...}}` and a non-zero exit code.
The error object carries:

- `code` — `E_SCHEMA` (bad/missing/unknown field), `E_NOT_FOUND`
  (unknown id, alias, or face/edge index), `E_AMBIGUOUS`, `E_OP` /
  `E_KERNEL` (geometry could not be built), `E_USAGE`, `E_EXISTS`, …
- `op_index` / `op_name` — which op in the batch failed (0-based index).
- `field` — the offending field name when it can be identified
  (e.g. a typo like `delat` instead of `delta`).
- `results` — results of the ops that completed before the failure.
- `message` and sometimes `hint` — human-readable explanation.

Fix loop: read `op_index`/`op_name`/`field`, look the op up with
`drawing123d-cli ops <op_name>`, correct that op, and re-run the whole
batch with `--dry-run`. Because `run` is atomic, the input file is
untouched, so re-running the full corrected batch is always safe.
Common causes: a parameter name from memory instead of the catalog, an
alias used before it is defined, `as` on a non-creating op, a stale
face/edge index after an earlier feature op, or a fillet/shell radius
too large for the wall thickness.

## Examples

Ready-to-run ops lists live in `examples/` next to this file, each with
a same-named `.md` giving the expected `info`/`query` result
(object counts, bbox, hand-calculated approximate volume). Start from
the closest one and adapt:

| Example | Shows | Expected result |
|---|---|---|
| `examples/bracket.json` | plate + wall union, two cut holes | 1 solid, 60×40×40 mm, ≈26,301 mm³ |
| `examples/enclosure.json` | `shell` with `top_face` selector open-top box + all-edge `fillet` | 1 solid, 80×50×30 mm, ≈22,000 mm³ |
| `examples/flange.json` | disc, centre bore, circular `pattern` bolt holes | 1 solid, 80×80×10 mm, ≈42,726 mm³ |
| `examples/sketch-extrude.json` | L-profile `add_sketch` + `extrude` | 1 solid + 1 sketch, 50×30×12 mm, ≈15,600 mm³ |
| `examples/threaded-part.json` | named M6 hole spec, two `add_hole` | 1 solid, 40×30×15 mm, ≈17,450 mm³ |
| `examples/cabinet-animation.json` | cabinet with a clip: left door swings 90°, then drawer 3 slides out | 7 solids, 1 clip of 2.5 s; at 2.5 s door `rot_deg` z −90, drawer 3 at y −310 |
| `examples/anim-timing.json` | parallel actions, `delay`, `dwell`, `anim_action_edit`, `anim_clip_reverse` | 3 solids, 2 clips of 6.5 s; Open: door 0–5, drawer 1–2, lamp 5–5.5; Close mirrors it |
| `examples/anim-path.json` | `anim_path_add` across two sketches on different planes, tangent orientation, `anim_clip_reverse` | 2 solids, 2 sketches; path ≈ 357.07 mm; at 3 s both parts `rot_deg` y −90 at [310, 0, 150] and [310, 0, 50] |

## 中文摘要

`drawing123d-cli` 是 Drawing123D 的指令列工具（Windows／Linux 與桌面程式
同資料夾，macOS 在 app 套件的 `Contents/MacOS/` 內；原始碼用
`cargo build --release -p drawing123d-cli` 建置）。子命令：`new` 建專案、
`run` 執行 JSON ops 陣列（`--out`／`--in-place`／`--dry-run` 三選一）、
`info` 列物件、`query` 量尺寸體積與面邊、`lint` 幾何檢查（薄壁／干涉／小特徵／水密，只報告不阻擋，error 級結束碼非 0、`--strict` 時 warning 也非 0，門檻可覆寫、0 停用）、`ops` 查操作目錄、
`export` 輸出 STEP／STL／3MF（多物件＋名稱＋顏色，mm）／GLB（公尺 Y 朝上，名稱＋PBR 材質；`--clip` 加動畫段落）／離線 HTML 動畫播放檔（`--lang zh-TW|en`、`--style normal|render` 一般模式格線＋邊線／渲染樣式，預設 render）／SVG／DXF、`snapshot` 產 PNG（`--render` 為渲染預覽風格：PBR 材質＋環境背景、無邊線）、`mcp [--root DIR]` 是 MCP server（stdio，9 個 tool 鏡射子命令，路徑限制在 root 內，snapshot 回 PNG 圖）、`material` 管理個人材質庫（與桌面版「我的材質」同一個檔案：list／check 匯入前檢查貼圖用途與解析度建議（--preview 另存球或方塊的預覽圖）／import 匯入 JPG、PNG、PBR zip、GLB／remove／export 成 .d123mat／merge／apply 套用到專案物件並隨專案存檔／add-from-file 把專案材質加回材質庫；MCP 不提供，因為沙箱碰不到設定資料夾）。寫 ops 前先
`ops --detail` 查參數、預設值與範例，不要憑記憶猜欄位。`import` 操作也收 SketchUp `.skp`（SketchUp 3–2026）：每個群組／元件擺放一個網格物件，名稱、顏色、貼圖、標記保留，隱藏的不匯入，只取正面，超過 2000 個擺放改依材質合併；要布林或匯出 STEP 先 `convert_mesh`。流程固定為
`new` → 寫 ops → `run --dry-run` 試跑 → `run --out` 正式執行 →
`info`／`query`／`snapshot` 驗證，並跑 `lint`：error 級必須修、warning 級須向使用者報告。數值永遠是 mm、角度是度、Z 朝上；
基本實體原點依形狀不同（box XY 置中底面 z=0 等）。新建物件用
`"as": "名稱"` 綁別名，之後以 `$名稱`（或 `$last`）引用；`shell`／
`fillet` 等不新建物件的操作不能加 `as`。`run` 整批原子執行，失敗不寫檔；
錯誤 JSON 帶 `code`、`op_index`、`op_name`、`field`、`results`，
依此修正該操作後整批重跑即可。面／邊欄位（`shell.faces`、
`fillet`／`chamfer`／`edge_tweak` 的 `edges`、`face_extrude.face`）
除了編號與 `"all"`，也可用語意選擇器（`"top_face"`、
`"vertical_edges"`、`{"select":"faces_by_normal","normal":[0,0,1]}`
等面 10 種、邊 10 種），以世界座標在執行當下解析，不受編號變動
影響；單數選擇器平局回 `E_AMBIGUOUS`、複數選到 0 筆回
`E_NOT_FOUND`。先用 `query --select top_face` 驗證選到哪些編號。動畫段落（0.32.0）：
`anim_clip_add` 建段落、`anim_action_add` 加動作（move、rotate、scale、pose、dwell；沿路徑見下；
目標寫 `{"id":…}` 或組裝零件 `{"assembly_id":…,"instance_id":…}`），與桌面、網頁版
動畫分頁錄製的資料相同；段落不改模型位置，`apply_anim_pose` 才把某一秒的姿態寫回模型。
用 `query --anim` 看段落與每筆動作的時間區間，`query --clip <id> --t <秒>` 看各物件姿態。
時間規則：`with_previous` 與上一組同時開始再加自己的 `delay`，`after_previous` 等上一組
全部完成再加 `delay`，`dwell` 停留；速度只在每筆動作各自調（時長、延遲、速度曲線），
沒有整段倍率。編輯指令每筆一步復原：`anim_action_edit`／`delete`／`move`／`reverse`／
`copy`、`anim_group`／`anim_ungroup`、段落的 `anim_clip_rename`／`copy`／`delete`／
`reorder`／`play`／`reverse`（產生倒著播的新段落）／`update_start`，
以及 `anim_from_explode` 把爆炸圖轉成動畫（不改文件的爆炸百分比）。
`frames <檔> --clip <段落> --out <資料夾>` 把段落輸出成 PNG 連續圖（預設 30 fps、1280x720，
可用 29.97 或 30000/1001；第 i 格在 i/fps 秒，範圍不含結尾，5 秒 30 fps 是 150 格），
另寫 `frames.json`；鏡頭整段固定，中斷後同設定再跑會檢查已完成的圖並補做缺的，
設定不同另開 `<資料夾>-2`，`--force` 重做。桌面、網頁版動畫分頁的「輸出連續圖…」用實際
3D 畫面的材質與光線輸出，不含選取框與控制把手；網頁版打包成 ZIP 下載，關掉分頁後不能接續。
沿路徑移動用 `anim_path_add`：`segments` 依行進順序列出草圖圖元，可跨多張草圖、不同平面，
斷開的地方回錯誤並說明第幾段、相距多少，不會自動補線，要接直線寫 `{"kind":"bridge"}`；
`auto_extend` 自動往後串接相接的圖元，`auto_orient` 自動判斷每段走向；基準點預設是目標的
包圍盒中心，`align_start` 決定第一格就對齊路徑起點或保留目前偏移；`orient` 可維持原方向或
沿切線轉向（接點平順時連續轉，尖角才瞬間轉）。改草圖後路徑跟著變，刪掉草圖時動作保留並標示失效。
`examples/` 內有八個可直接執行的範例
（支架、盒體、法蘭、草圖擠出、螺紋孔、櫃子開門與抽屜動畫、動畫時間規則與反向、跨草圖沿路徑移動），同名 `.md` 有預期物件數、
外框尺寸、手算約略體積或預期姿態。

`drawing123d-cli update --check` reports the current and latest released versions (`update_available`, `release_url`) without downloading anything.

- frames: `--format mp4` exports MP4 video (engine defaults to `auto`: GPU path tracing when available, else CPU); `--engine auto|gpu|cpu --spp N` picks path-traced realistic rendering, `gpu` fails instead of falling back.
