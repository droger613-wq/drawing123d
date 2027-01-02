# Drawing123D

[繁體中文](README.md) | [English](README.en.md)

Drawing123D is a desktop 3D CAD application written in Rust: UI built with egui/eframe, 3D rendering with wgpu, solid geometry powered by Open CASCADE Technology (OCCT 8.0.1), and mesh boolean operations via manifold-rust.

**Status**: In development (version 0.63.0). Checks for a new version at startup and asks before auto-updating (desktop downloads, replaces and restarts; web prompts to reload; toolbar “Check for updates” checks manually, CLI `update --check` only reports). Prebuilt binaries are available for Windows, macOS (Apple Silicon / Intel), and Linux (x86_64) in [Releases](https://github.com/droger613-wq/drawing123d/releases), alongside a zero-install WebAssembly version in the browser.

## Try Online (WebAssembly)

Run directly in your browser (uses WebGPU by default, with automatic fallback to WebGL2 on older devices; supports multi-touch pinch-zoom and pan on phones and tablets):

👉 **https://droger613-wq.github.io/drawing123d/**

![Drawing123D WebAssembly Showcase](assets/wasm-preview.png)

Tutorial examples: [`examples/`](examples/README.en.md) has 11 files you can open right away, covering programs, cameras, physics, scenes, guides and characters.

## Features

- Primitives: box, cylinder, sphere, cone, torus, etc.
- Sketching and extrude, revolve, shell, fillet, chamfer, push/pull faces
- 2D sketch constraints: coincident, horizontal/vertical, parallel/perpendicular, tangent, equal, point-on-entity, dimensions (distance/angle/radius), individually disableable
- STEP assembly import and part library: instance reuse, exploded view; solids can be made into library parts ("Make Part") with geometry editing (shared/thread holes can also be drilled in the editing scene and sync to every part on save)
- Holes: shared holes (capture an existing hole's sketch profile, click a face to cut, editing the sketch updates every hole); named threaded holes (built-in presets share the solid-thread table: M3–M20 coarse, Tr trapezoidal, UNC/UNF, plus custom specs; profile and hand match solid threads; real helical thread cut from the tap-drill minor diameter out to the nominal diameter, turn cap automatic from thread length, falling back to the tap drill when parameters do not fit or cutting fails)
- 3D text: place at any point on a face, desktop builds scan the full system font folders (Windows Fonts + user fonts, macOS/Linux system and user fonts); custom font files can also be loaded (TTF/OTF/TTC, including on the web)
- Boolean operations, rectangular/circular/path patterns, mirror, align
- STL mesh import and mesh-to-solid conversion
- File menu “Import…” / “Export…”: pick the format in the file dialog dropdown, detected by extension (import STL / STEP as solids or assembly / .123dx / SVG / DXF / GLB / SketchUp SKP; export STL / STEP / 3MF / GLB / offline animation HTML / current view as 2D SVG or DXF)
- Screenshot resolution: choose width and height first (current display size by default, with common presets); the 3D view is re-rendered at that resolution to PNG, sharp even above the display size
- GLB (glTF 2.0) export and import: meters, Y up, separate named objects with PBR materials (color / metalness / roughness / opacity / clearcoat), ready for three.js; imported PBR materials, textures, and UVs are kept as custom materials (apply them to other objects from the material window) and round-trip losslessly on export
- SketchUp `.skp` import: reads files saved by SketchUp 3 to 2026 (desktop, web, the CLI `import` op and MCP), turning each group / component placement into its own mesh object named as in SketchUp, with colors, textures and UVs kept as custom materials; tags come along and stay switched off if they were; hidden groups / components are skipped, faces keep their front side only, and lines, text, dimensions and section planes are not imported; above 2000 groups / components the model is merged into a few objects by material, and models above 2 million expanded faces or files above 300 MB are refused. Files are read with [OpenSKP](https://github.com/iamahsanmehmood/openskp) (MIT), which was built by reverse engineering the file format and is not affiliated with Trimble or SketchUp, so a few files may not read completely
- Export 3MF: the context-bar "Export 3MF" button writes the selected objects as a multi-object 3MF with names and colors (declared in mm) for your slicer (replaces the old 3D-print entry)
- The context bar shrinks and wraps on narrow screens, so every tool stays visible and tappable in phone portrait
- Materials and rendering (0.3.0): one-tap General / Render preview / Wireframe switching in the status bar; render preview has PBR materials (metalness / roughness / clearcoat), procedural environment lighting (Studio / Outdoor / Indoor), shadows with ground contact shadow, ambient occlusion (SSAO, toggleable), and exposure control; textured materials now render for real — built-in wood / brushed metal / leather / stone, custom texture upload (PNG / JPEG), GLB-imported textures and UVs shown directly, and triplanar projection for CAD faces without UVs; custom material metalness / roughness / clearcoat / texture scale are editable in the material window and update every applied object
- Personal material library and material import (0.31): “Material Library…” in the material window manages My Materials, shared by every file (on this computer in the desktop app, in the browser on the web); “Import Material…” takes JPG / PNG, PBR texture sets (several images or a zip), and GLB, assigns base color / normal / roughness / metalness and other uses from file names, and shows resolution advice before importing (downscale suggested above 1024, warnings for low-resolution or non-square images), with a sphere or cube preview beside it that updates as soon as you change an image’s use or set it to unused, and selected objects update live too (0.31.2); click a tile under My Materials to apply it, used materials are saved in the `.d123` file and load automatically elsewhere; export the whole library as `.d123mat` to merge on another computer; the CLI `drawing123d-cli material` does the same
- Motion recording (0.32): the Animation button opens the Animation tab; press “Record” and move, rotate, scale, align, snap faces or type values in the properties panel as usual, and each step becomes an action (rotations keep their direction and angles beyond 360°); stopping puts the model back where it was and the whole clip is one undo step, while undo / redo during recording only affect the steps just recorded; continue recording later, preview playback (once / loop / ping-pong, scrub, return to start, without moving the model), and “Set as current position” writes the pose at any second back into the model; a single part inside a STEP assembly can move on its own; the Animation tab has a clip list (rename, duplicate, delete, reorder, make a reversed clip; edit the seconds next to any clip (including physics-baked clips) to speed the whole clip up or down proportionally; “Play next clip” is on by default, so when a clip ends the next clip in list order plays automatically, skipping empty 0-second clips; HTML/GLB/MP4/frame export has an “Export all clips in sequence” checkbox (default follows Play next clip) that merges all clips in list order into one sequential export, skipping empty 0-second clips (CLI `export --sequence`, `frames --clip all --sequence`; MCP mirrors it)) and a timeline (click in the right panel to jump to a second; a collapsible wide timeline also appears at the bottom of the window, with lanes per target object — drag a segment's right edge to change its duration, drag its body to change its delay, drag the playhead to scrub, snapping to 0.1 s, one drag is one undo step, and stretching a physics-baked segment stretches its sampled data and is labelled as such); an action whose target was deleted is marked broken and can be re-pointed; “Exploded view to animation” sits at the bottom of the Animation tab; “Add to clip” appends the explode to the current clip (e.g. hit first, then explode; the explode percent stays as it is); click an explode direction arrow and red X / green Y / blue Z rings appear at its root — drag a ring to change direction; “Update start pose” takes the model’s current position as the starting point; “Move along path”: press “Pick moving object”, then “Pick movement path” and click sketch lines, arcs or curves in the view to build a path across several sketches and planes; the path only needs to be near the objects, not touching them, gaps between segments are joined with a straight line automatically; set duration and speed and press “Add to clip” (a clip is created automatically if none exists); the path follows later sketch edits; the CLI ops `anim_clip_add` / `anim_action_add` / `anim_path_add` create the same clips, and `anim_action_edit`, `anim_group`, `anim_clip_reverse`, `anim_from_explode` and others do the same edits, and `query --anim` / `query --clip <id> --t <s>` report timing and poses
- Animation output (0.32): pick HTML in Export…, or press “Export HTML…” in the Animation tab, tick the clips to include (one or several), the player language and the export style (Normal with grid + edges, or Render style; defaults to the current display mode), and save one HTML file that holds the model, the animation and a three.js player; it opens offline in a browser with orbit, play, pause, replay, a timeline slider and a clip switch; exporting GLB lets you tick clips for a GLB with glTF animations (parent/child tree kept, repeated parts share one mesh, meters Y-up), and unticking all keeps the static GLB; the CLI writes the same files with `export --out a.html` and `export --out a.glb --clip all`
- Bevy project export: pick Bevy in Export… to save a zip; unzip it and run `cargo run` (needs Rust 1.97.1 or later) to see the model in the [Bevy](https://bevy.org) 0.20 game engine, then write your game in Rust. It holds the model, materials, animations, the opening camera and its locks, draggable nodes, physics, blocks (with sounds, text, copied objects, camera moves and the on-screen stick) and the guide (with its characters, narration and music), and objects can be found by id or name. Every scene of the file is included by default, with shared models stored once; blocks can still change scenes, and your own code does it with `go("Second floor")` on `Scenes`. A project with a guide opens with it and continues into the game when it is closed; your code opens and closes it with `Guide`. To change the model, go back to Drawing123D (the project keeps a copy of the original in `drawing123d/source.d123`), export again with “Update the model only” and replace the `drawing123d` folder; your own code stays as it is. CLI/MCP: `export --out game.zip`, `--model-only`
- Tags and locking: “Tags” at the top of the object tree sorts objects into kinds (such as walls, furniture or pipes) that can be hidden or shown together; pick the tag of the selected objects in the Properties panel, or tick “Locked” so they cannot be moved, changed or deleted
- Editing inside a group: double-click a group (or select it and press “Edit Group”) to change the objects inside without ungrouping. New objects join the group; everything outside is faded and cannot be selected. Press “Done” or Esc, or click empty space, to leave; nested groups open one level at a time
- Walls, slabs, doors and windows: draw with the Wall and Slab tools as in a sketch; when you finish, the lines become walls and closed outlines become slabs, or select an existing sketch to convert it. Wall corners join automatically. Click a wall with Door or Window to place one and cut the hole. Moving, copying, deleting or resizing it updates the hole, and it follows when the wall moves or changes thickness, height or length. Sizes are in the Properties panel
- Stairs and roofs: click where the stairs start; they can run straight, turn left or right, or switch back at a landing, and the steps are recalculated when the storey height changes. Click a wall with Roof to cover it with a gable, hip or shed roof; set the pitch, overhang and gable thickness in the Properties panel. Cut the slab opening above the stairs yourself
- Storeys: add floors one at a time (basements too) in “Storeys” at the top of the object tree. Sketches, walls, stairs and basic shapes start on the floor of the storey you pick, and the grid moves up with it. Hide a storey, show just one, or copy a whole storey up; changing a height moves everything above, and full-height walls and stairs follow.
- Custom properties: select an object (or a group or assembly) and fill in names and values under Custom properties in the Properties panel, such as weight, score or whether it can be picked up. After a Bevy export, game code reads them from `Part` with `get("name")` for text and `number("name")` for numbers. CLI/MCP: `set_props`, listed under `props` in `info`. Files with custom properties cannot be opened by 0.51.2 or earlier
- PNG frames (0.32): press “Export frames…” in the Animation tab, pick a clip, a frame rate (30, 29.97 or 30000/1001) and a size, and the current 3D view (same camera, materials and lighting, without selection boxes, handles or hints) is rendered frame by frame to PNG files from `frame_0001.png` plus `frames.json`, ready for a video editor or ffmpeg; frame i is at i/fps seconds, end excluded (5 s at 30 fps is 150 frames); desktop saves into a folder named after the clip, and exporting again with the same settings checks the finished frames and fills in missing ones, while different settings get a new folder and leave the old files alone; the web app downloads a ZIP (split when large) and can't resume after the tab closes; the CLI `frames` command writes the same file names and record without a GPU
- Collision check (0.33): “Collision check” in the Animation tab finds when parts touch during the clip (first-contact time and angle; the panel keeps only “Stop at contact” and “Start collision check” (tolerance/shape/ignored pairs use defaults, still settable via CLI), checking “Stop at contact” runs the check immediately and freezes that fragment at first contact during playback/export while later fragments keep playing (the clip is not truncated), with an on-screen marker; timeline fragments can be deleted or reordered, and progress with cancel while running; initial touch (allowed mating) is reported separately from initial overlap), and rechecks interference (overlap volume, boolean-confirmed; undetermined pairs are reported explicitly, never as clear); CLI `collision --clip <clip>` runs the same check, `--shape-mode mesh|hull|convex` picks the collision shape, `--strict` exits non-zero on contact/interference/undetermined
- Physics simulation (0.35): “Physics simulation” in the Animation tab does gravity drop and contact bounce only — set objects to fixed, dynamic, or wake on hit (stays put until hit, then turns dynamic) and adjust duration, gravity, restitution, the ground (on by default, height 0 = base grid, so objects do not fall below it) and bounce direction/speed (on wake or ground hit the object launches along the direction at the bounce speed, default 600 mm/s). “Add to clip” starts the simulation at the current clip's end pose and fixed objects moving at its end keep pushing, so a hit in the previous clip flows into the physics reaction; “Simulate preview” plays in memory without saving; “Bake to animation” stores a sampled-pose clip that replays and exports to HTML/PNG/GLB without the physics engine. Hinge/slide-style motion is done with move/rotate recording, so the panel no longer offers joints or kinematic bodies (the engine and CLI `physics` keep them for old files)
- Scenes: Interact → Scenes opens tabs under the toolbar that keep several scenes in one `.d123` file (a living room, a kitchen, a second floor). Add, duplicate, rename, reorder or delete them and pick the opening one. Each scene has its own objects, annotations, animation, physics, interaction and cameras; the parts library, hole specs and custom materials are shared by the whole file. One model can appear in several scenes (Properties → Appears in scenes, or Duplicate (shared models)): shape, name, color, material and holes change everywhere at once, while position, rotation, scale and visibility belong to each scene. Undo returns to the scene where the step was made. HTML export can put every scene in one file (the default): it starts at the opening scene, viewers switch from a menu, and shared models are stored once. A Bevy project can hold every scene too. Other formats include only the scene being edited. In the CLI this is `export --scenes all|current`. Files with several scenes cannot be opened by version 0.51.2 or earlier. CLI / MCP: `scene_add`, `scene_place`, `scene_unshare`, `scene_switch`, `scene_rename`, `scene_move`, `scene_start`, `scene_delete`; `info` lists them under `scenes`
- Entrances: Interact → Entrances connects scenes. In the scene you leave from, add a trigger area (blue box) and pick who walks in and where they go; in the scene you go to, add an entrance (green arrow) where the object appears. A door or button can also change scenes when clicked. Drag them in the 3D view or type exact numbers. This writes the “walks into” and “change scene” blocks for you, and you can arrange your own, for example to let players through only once they have the key. Play in the block editor really walks into the next scene, and variables with the same name, such as a score, carry over unless you turn that off; stopping returns to the original scene and leaves the file unchanged. Scene map shows where each scene leads and marks the ones that cannot be reached. Exported HTML files and Bevy projects that include all scenes work the same way, score included. Files with entrances or trigger areas cannot be opened by version 0.51.2 or earlier. CLI / MCP: `interact_places_set`, `interact_route_add`; `info` lists `interact_places` and `routes`
- Guide: Interact → Guide explains a model in a table with one step per row (cards on a phone). Each step has a scene, a view, an animation, a part to highlight and a caption of up to 160 characters. The view can be the current one or a recorded move of up to 30 seconds. How long a step stays is worked out from the caption, animation and camera move, or you can type it. "+ Character" has a character in the scene show the step: walk to a spot, pick up a tool (it stays in the hand in later steps until it is put back), reach for a part or play a motion. The step's animation waits until the hand touches the part, and the hand follows it. Characters bend or crouch for low things, and you are told when something is too far. You can adjust where the tool is held and how it is turned. Press a number to go to that step: the scene, view, animation and highlight all follow, and animations played by earlier steps in the same scene stay at their end. Steps belong to the whole file and can cross scenes; if a scene, animation or part they use is deleted, the step and its caption stay and are flagged. Each step sets how viewers move on: press Next, change automatically, tap the highlighted part, pick from choices that lead to different steps, or end there. Captions and choices can be written in Chinese and English, and viewers can switch when both are there. Each step can have narration (one each for Chinese and English, up to 120 seconds): record it, or choose an MP3, M4A, WAV, OGG or FLAC file. The whole guide can have one repeating music track (three built in, or your own file up to 300 seconds). Narration starts once the view has arrived, and viewers can turn the sound off. Watch leaves only the 3D view and plays from the first step: go back or forward (arrow keys work too), let it play by itself (Space), and press Esc to finish. Export HTML… saves an offline file that opens with the guide and plays the characters, recorded camera moves, narration and music; it can also go with animations, draggable nodes, the program and physics, each chosen separately. Export MP4… saves a video (H.264 and AAC, so phones and chat apps can play it) that plays every step once in table order, with captions in the language you pick, highlighted parts, narration and music. Choose wide or tall, 720p or 1080p; choices are left out. This needs the app window and is not in the CLI or MCP. Files with guide steps cannot be opened by version 0.51.2 or earlier. CLI / MCP: `guide_set`; `info` lists `guide`; `export --include guide`
- Characters: Interact → Characters → Import Character… (or the regular Import…) reads a GLB with its bones and motions; the whole character is one group, and parts fixed to a bone, such as a hat or a tool, remember which bone they follow. The panel lists the characters of the current scene and their motions, which you can rename or delete. Importing the same file again, or placing it in more scenes, shares one set of bones and motions, so the file does not grow. Play repeats any motion in the view, imported ones included; pause it or drag its time, and several characters can play at once. Show bones draws the bones. Closing the panel goes back to the still pose, and so do exported files, except that HTML files and Bevy projects with a guide show the characters acting out its steps. Your own models can get bones too: select a group or every object of the body, click Add Bones to Selection, and 15 bones are placed from the overall size; then drag the dots onto the joints (left and right can move together). Meshes work out which bones each vertex follows, CAD solids follow one bone as a whole, you can also pick the bone yourself, and it can all be adjusted later. Add Motion then offers stand, walk, run, wave, nod, reach, pick up and sit down, or pose by hand: pick a time, click a bone and turn the three rings while the body bends in the view, and the poses in between are filled in. Files with characters cannot be opened by 0.51.2 or earlier. CLI/MCP: `figures` in `info`, `figure_build`, `figure_motion_add`, `figure_motions_set`. Bevy projects carry every character's motions (`--include figures` in the CLI for only those), and game code plays them with `Figures`, as in `play("Worker", "Walk")`
- Interaction nodes: Interact → Nodes puts a movable, rotatable dot on a solid, mesh, 2D face, group or assembly part (clicking a hole, cylinder or flat face aligns it); X / Y / Z movement and rotation can each be fixed, limited to a range or free, with one-click hinge, slider and planar presets; an object can attach to another and follow it (a forearm on an upper arm); “Preview dragging” lets you drag objects in the view, stopping at the limits, without changing the model; “Reset” puts them back and “Set as current position” writes the pose into the model as one undo step; “Export HTML…” saves one file where the objects can be dragged by mouse or touch in a computer or phone browser, offline, with nodes and animation exported separately or together; nodes are saved in the .d123, and the CLI and MCP use `interact_node_set`, `interact_node_delete` and `interact_pose_apply`; files saved by this version use a newer format, which older versions report as too new
- Move along path / face: Interact → Along path / face, then click a sketch line, an edge or a face and the object moves along it, turning with it or keeping its direction; lines and edges can be limited to a part, cylinders limit sliding and turning separately. Works in preview dragging and in exported HTML, together with ordinary nodes; other parts are not avoided yet. Files that use this cannot be opened in 0.41.0 or earlier. CLI/MCP: `interact_track_set`.
- Interactive program: Interact → Program opens an editor at the bottom where you arrange what happens on a click, a drag, reaching a limit, a key press or a timer. Drag blocks in from the left or tap them, pick objects right in the 3D view, and blocks with problems are marked. They are stored in the `.d123` file in a Blockly-compatible format. Files with blocks cannot be opened in 0.42.0 or earlier. Value blocks cover arithmetic, trigonometry (in degrees), square roots, logarithms, rounding, minimum and maximum, random numbers and checks such as prime. Text blocks take parts out, replace and search, and can ask the user for text or a number; list blocks keep many values, go through them one by one, sort them and work out sums or averages. “Blockly file” imports JSON or older XML files saved by other Blockly apps, and exports blocks for another project or another Blockly. Color blocks pick, mix, blend or randomize colors to paint objects with. Functions give a set of blocks a name for reuse, with parameters and return values; renaming one updates every block that runs it. Press Try it to run them in the view (click, drag, press keys; Esc stops and the model never changes), or Export HTML… to save one file that runs in a browser on a computer or phone. Blocks cannot show objects that are hidden in the model itself. CLI/MCP: `interact_logic_set`, `export --include logic`. Shoot where the camera looks fires a copy from the player or a cannon. Copy object and Delete object add or remove things while running (bullets, coins, enemies); copies share the original’s events and physics, and stopping or restarting restores everything. Sound blocks play built-in effects and repeating music with separate volumes; browsers only allow sound in an exported HTML after you touch the page once.
- Camera: Interact → Camera saves the current view, picks the opening one, and sets whether players can orbit or zoom. While the panel is open, dragging with one finger or the left mouse button orbits; the area inside the frame is visible on phones held either way. Tick 2D for a view without perspective, for side-scrolling or top-down games; each view keeps its own setting. Record from here saves every camera move as a clip you can play or record again. The control at the bottom right steers the camera: hold one of the six arrows to keep moving left, right, up, down, forward or back, and drag the cube in the middle to turn or click a face to look from there; Turn at the lower left lets you type exact angles for around, up and lean; on a phone two fingers can press at once, and on a computer W A S D and Q E work too. Centered on picks a free camera, or an object in first person (looking out from it) or third person (following behind it). With an object picked, the arrows push it along the ground in the direction the camera looks, and up or down; drag the cube to look around, and in third person zoom with the wheel or two fingers. The recording includes the object’s own moves, so it moves when the recording plays. Its place in the model never changes: Put object back, Free camera or closing the panel returns it. Preview and trying out blocks both start from the opening view, and Export HTML… works alone or together with nodes, blocks, animation and physics. Camera blocks move to a saved view in a set time, look at an object, zoom, turn the player’s orbit and zoom on or off, and follow an object from behind, the side or above. Joystick and on-screen button blocks put controls on the screen for fingers and mouse: push the joystick to move a physics object while another finger orbits. The first-person block puts the camera at an object’s eye height: walk with the joystick and swipe to look around (WASD and mouse on a computer), and walls stop you. If the opening view has a recorded move, it plays at the start of previews, block tryouts, exported HTML files and Bevy projects; the Play camera move block plays one mid-game and waits until it ends. A move recorded around an object also follows that object if something else has moved it; after a program plays one, the object stays where it ended, and playing it again starts over. Files with a camera cannot be opened in 0.45.0 or earlier, and files with a recorded move cannot be opened in 0.50.2 or earlier. CLI/MCP: `interact_camera_set`, `export --include camera`.
- Live physics export: set objects to fall or to move when hit, then use Export HTML… under Physics in the Animation tab to save a file where they fall and collide right in the browser. It can be combined with nodes, animation and blocks, and physics blocks run in it too. Files with physics are about 1.8 MB larger. CLI/MCP: `export --include physics`.
- Architectural CAD mode (0.40): switch between Industrial CAD mode and Architectural CAD mode below the language menu, remembered across restarts; Architectural CAD mode has a top menu bar, left toolbar, right tray, Eraser and Paint Bucket, with metres as the default unit
- Legacy `.123dx` file import
- Measurement and dimensioning
- Unit switching: status-bar button for mm/cm/m/km/in/ft/mi (internal geometry always mm, per-document unit memory, input suffixes like `2in`); STL assumed/export units, SVG/DXF export follows the display unit, STEP stays declared in mm
- Traditional Chinese and English UI
- Command-line tool `drawing123d-cli`

## Platforms

| Platform | Status |
|---|---|
| WebAssembly (Browser) | Live ([Open Online](https://droger613-wq.github.io/drawing123d/), WebGPU with automatic WebGL2 fallback) |
| Windows 10 / 11 (x86_64) | Buildable and runnable (requires `vc_redist.x64.exe`) |
| macOS (Apple Silicon) | `.dmg` available (Release; must be allowed manually on first launch) |
| macOS (Intel x86_64) | `.app.zip` available (Release; must be allowed manually on first launch) |
| Linux (x86_64) | Built and tested, `.tar.gz` available (Release) |

> **System requirements (Windows)**: install the Microsoft Visual C++ Redistributable ([vc_redist.x64.exe, official Microsoft download](https://aka.ms/vs/17/release/vc_redist.x64.exe)) before running, otherwise you may get a "VCRUNTIME140_1.dll was not found" error.

> **First launch (macOS 14 or later)**: the Mac builds are not notarized by Apple, so macOS blocks the first launch. Double-click the app once and dismiss the warning, then go to System Settings → Privacy & Security, scroll down to Security, click "Open Anyway" (available for about an hour after the attempt) and enter your login password. After that it opens normally. Apple's instructions: https://support.apple.com/guide/mac-help/mh40616/mac

**Download**: [https://github.com/droger613-wq/drawing123d/releases](https://github.com/droger613-wq/drawing123d/releases) (installers for each platform)

## Build from Source

Requires stable Rust and a C++ compiler (Visual Studio 2022 C++ tools on Windows, Xcode Command Line Tools on macOS).

Prebuilt OCCT binaries are downloaded automatically on the first build. If you already have an OCCT 8.0.1 directory, set the `OCCT_ROOT` environment variable to point to it.

```sh
cargo build --release -p drawing123d
```

Run tests:

```sh
cargo test --workspace
```

## CLI

```sh
drawing123d-cli new sample.d123
drawing123d-cli run sample.d123 --ops ops.json --out result.d123
drawing123d-cli info result.d123
drawing123d-cli export result.d123 --out result.stl
drawing123d-cli export result.d123 --out result.stl --unit m   # STL/SVG/DXF export unit (ops values are always mm)
drawing123d-cli snapshot result.d123 --out result.png --render  # render-preview style snapshot (PBR + environment background, no edges)
drawing123d-cli material check Brick_*.jpg                         # texture uses and resolution advice before import (writes nothing)
drawing123d-cli material check Brick.zip --preview p.png --shape cube  # also save a preview of the material on a cube (or sphere)
drawing123d-cli material import Brick.zip --name Brick               # import into the personal library (shared with the desktop app); --size keep|512|1024|2048
drawing123d-cli material list                                       # list the personal library
drawing123d-cli material apply result.d123 --material Brick --id s_2 --in-place  # apply to objects; the material is saved in the project
drawing123d-cli material export --out mine.d123mat                  # export the whole library; on another computer: material merge mine.d123mat
drawing123d-cli query result.d123 --anim                             # list animation clips and each action's time span
drawing123d-cli query result.d123 --clip clip_15 --t 2.5             # position and angle of each animated object at 2.5 s
drawing123d-cli export result.d123 --out result.html                 # offline animation player (all clips; --lang en for English labels, --include interact for draggable nodes only, --include logic for interaction blocks only, --include physics for live physics only, --include camera for the camera only)
drawing123d-cli export result.d123 --out result.glb --clip all       # animated GLB (--clip repeats, id or name)
drawing123d-cli frames result.d123 --clip clip_15 --out frames      # PNG frames (default 30 fps, 1280x720; ffmpeg -framerate 30 -i frames/frame_%04d.png out.mp4)
```

Run `drawing123d-cli ops` to list all operations, or `drawing123d-cli --help` for full usage.

### AI drawing

Drawing123D offers three ways to draw with AI: a built-in AI panel in the desktop app, an MCP server, and driving it with an AI agent (such as Muse or Codex) through the command-line tool. Point the AI at the [`skills/drawing123d/`](skills/drawing123d/) folder in this repository: it contains `SKILL.md`, instructions written for the AI (main text in English with a Chinese summary), and example ops JSON files under `examples/` (bracket, enclosure, flange, sketch extrude, and more). The workflow is:

1. Run `drawing123d-cli ops --detail` first to read every operation's parameters, defaults, enums, examples, and the general rules in one go (add `--json` for machine-readable output).
2. Write an ops JSON file for the requested part (values are always in mm, angles in degrees, Z up).
3. Validate without saving: `drawing123d-cli run sample.d123 --ops ops.json --dry-run`. The result includes a summary of the resulting objects (info); on failure it names the operation and field that went wrong, so the AI can fix the ops and retry until the dry run passes.
4. Run for real to save a `.d123` file, then verify with `info` / `query` measurements and a `snapshot` image, and `export` to STEP / STL if needed.

The resulting `.d123` is a regular project file (part library, shared holes, and constraints preserved) that you can open in the desktop or web app and keep editing by hand.

New in 0.28.0:

- **Built-in AI panel (desktop)**: the "AI Draw" toolbar button opens a panel on the right. It supports the OpenAI-compatible protocol (custom base URL — OpenAI, Gemini's compatible endpoint, DeepSeek, Groq, OpenRouter, a local Ollama / LM Studio, and so on) and the Anthropic native protocol, with no default provider: you fill in the base URL and model. The API key is stored in the OS keychain (Windows Credential Manager / macOS Keychain / Linux Secret Service), never in the project file, and can be left empty for local services. Describe a model and the AI's ops are trial-run first and shown as a preview (summary, geometry check, preview image, token usage); nothing is written until you press Apply, and the whole batch undoes in one step. Errors are fed back to the AI to fix and retry. The web version does not support the panel in this phase (the entry shows why).
- **MCP server**: `drawing123d-cli mcp [--root DIR]` serves MCP tools over stdio (new / info / run / query / ops / export / snapshot / frames / lint) so MCP clients such as Claude Code or Claude Desktop can draw directly; `--root` is a file sandbox (current directory by default) and path escapes are rejected. See the MCP section of `skills/drawing123d/SKILL.md` for client setup examples.
- **Semantic selectors and geometry check (lint)**: fillet / chamfer / shell / face extrude / edge tweak can select faces and edges by meaning (`top_face`, `vertical_edges`, `face_near`, …; verify first with `query --select`). `drawing123d-cli lint <file>` (or the panel's check button) reports thin walls (raycast-measured), interference (confirmed by boolean intersection), small fillets/holes, non-watertight meshes, duplicate names, and more — report only, never blocking, with overridable thresholds and `--strict` to fail on warnings too.

### Where is the CLI

The command-line tool ships with the desktop app. Its name is always `drawing123d-cli` (no version number):

| Platform | Location |
|---|---|
| Windows | `drawing123d-cli.exe`, in the same folder as `drawing123d-X.Y.Z.exe` after unzipping |
| Linux | `drawing123d-cli`, in the same folder as `drawing123d-X.Y.Z` after extracting |
| macOS | Inside the app bundle: `Drawing123D-X.Y.Z.app/Contents/MacOS/drawing123d-cli` (not visible in Finder; use Terminal) |

On macOS, to run it as plain `drawing123d-cli`, create a shortcut (after moving the app to Applications; the `*` matches the version):

```sh
sudo mkdir -p /usr/local/bin
sudo ln -sf /Applications/Drawing123D-*.app/Contents/MacOS/drawing123d-cli /usr/local/bin/drawing123d-cli
```

The version in the path changes when you upgrade, so recreate the shortcut then. If macOS refuses to run it because it was downloaded, clear the flag with `xattr -dr com.apple.quarantine /Applications/Drawing123D-*.app`.

## License

- This project: [Apache License 2.0](LICENSE)
- Open CASCADE Technology: LGPL 2.1 with OCCT exception
- cadrum (Rust bindings for OCCT, with local modifications): MIT
- OpenSKP (SketchUp .skp reader): MIT
- Source Han Sans TC subset: SIL Open Font License 1.1
- All third-party notices: [packaging/THIRD_PARTY_NOTICES.md](packaging/THIRD_PARTY_NOTICES.md)

## Acknowledgements

[Open CASCADE Technology](https://dev.opencascade.org/), [cadrum](https://github.com/lzpel/cadrum), [manifold-rust](https://github.com/larsbrubaker/manifold-rust), [egui](https://github.com/emilk/egui), [wgpu](https://github.com/gfx-rs/wgpu), [curvo](https://github.com/mattatz/curvo), [artcraft](https://github.com/storytold).

## Contributors

Drawing123D is led by Droger, with implementation assistance from Claude, Gemini, and Muse.

## 0.36.0 CPU realistic rendering and MP4 export

Animation clips can be rendered frame by frame with CPU path tracing (BVH, shadows, reflection bounces, ACES) and exported as MP4 video: the "Export MP4 (CPU realistic)" button in the animation panel (clip, frame rate, size, samples; background rendering with cancel on desktop), or via CLI `drawing123d-cli frames <file> --clip <clip> --out <folder> --format mp4 --engine cpu --spp 16`. `--format png --engine cpu` writes path-traced PNG frames. A single image can also be CPU-rendered: in the screenshot dialog choose "Single-image CPU realistic render (PNG)" and set size/samples (background on desktop), or CLI `drawing123d-cli snapshot <file> --out <png> --engine cpu --spp 16` (MCP `snapshot` mirrors `engine`/`spp`). Realistic rendering picks its engine automatically: desktop and CLI use the GPU (wgpu compute shader) when one is available and fall back to multithreaded CPU otherwise; `--engine auto|gpu|cpu` chooses explicitly (`gpu` fails instead of falling back; the result JSON's `engine_used` says which ran). The web version uses the CPU. Noise is removed after rendering while edges, shadows and reflections stay sharp, so fewer samples are enough; turn it off with "Remove noise" in the dialogs, `--no-denoise` in the CLI, or `denoise: false` in MCP. Glass materials refract, reflect and tint light and cast see-through shadows, frosted glass blurs what is behind it, and materials with clearcoat (such as lacquer) show reflections that grow stronger at grazing angles. Shadow edges soften with distance, shiny surfaces show highlights, and curved surfaces reflect smoothly. GPU render preview remains the interactive path. MP4 uses Motion JPEG packaging (all keyframes), playable in VLC/ffmpeg, larger than H.264.

## 0.37.0 Analysis trio

- **Section query**: cut with an axis plane (default z = height); per object, closed loops, net area (holes subtracted) and perimeter (mesh-based, approximate). "Modify" toolbar "Section view" (X/Y/Z axis + slider cuts objects live with a filled cross-section, works in the web version, 0.38.1), "Export SVG" / "Export DXF" in the section panel exports the 2D outline at the current axis/position (mm, holes included, 0.38.2), or CLI `drawing123d-cli section <file> --axis z --offset <mm> --out section.svg` (.dxf likewise; MCP `section` tool in sync).
- **Strict boolean rollback**: boolean results must stay within operand volume bounds, be a solid, and have no bad faces; out-of-bounds (likely tool-shifted approximate) results fail and roll back, leaving the document unchanged.
- **Contact-graph lint**: the `lint` report gains `contacts`, classifying visible solid pairs as INTERSECTING / CONTACT (distance <= contact_tol, default 0.01mm) / NEAR_GAP (<= near_gap, default 1.0mm) / DISJOINT, with min distance and overlap volume; CLI `--near-gap` / `--contact-tol` tune it; "Measure/Annotate" menu "Contact check" shows the same classification (works in the web version).


## 0.38.0 Mesh modeling + simplified physics

- **Mesh modeling** (Modify toolbar “Mesh modeling”): QEM decimation (keep-ratio), mesh shell (thickness, optional open top), mesh bevel (width), Loop subdivision (1–3 levels). Applies to the selected solid and writes back to the same object (one Undo); parametric solids become mesh objects. CLI `drawing123d-cli model <file> --id <id> --op decimate|shell|bevel|subsurf` (see `--help`; one of `--out`/`--in-place`/`--dry-run`), ops `mesh_decimate`/`mesh_shell`/`mesh_bevel`/`mesh_subsurf` (MCP `run` included).
- **Simplified physics**: the panel only does gravity drop + collision bounce. Parameters are just duration (s), gravity % (100% = Earth, may exceed 100), and restitution; bounce direction is selectable (explode-style arrow + three-axis rings, clear to bounce along the contact normal). Joints/kinematic/density/friction fields are removed (defaults hidden; engine and old files remain compatible); use recorded move/rotate for hinges and slides.


## 0.39.0 Bottom timeline + wake on hit

- **Wide bottom timeline**: selecting an animation clip shows a collapsible timeline at the bottom of the window, with lanes per target object; drag the right edge to change duration, drag the body to change delay (within its group), drag the playhead to scrub, zoom and pan, snapping to 0.1 s and neighbouring segment edges, one drag is one undo step. The right-panel timeline and exact-seconds fields remain; dragging across groups is not supported in this version and bounces back with an explanation. Stretching a physics-baked segment stretches its sampled data (hatched and labelled) instead of re-simulating.
- **Wake on hit**: physics bodies gain a third state, “Wake on hit” — the object stays put until something hits it, then turns dynamic under gravity. “Add to clip” starts the simulation at the current clip's end pose, and fixed objects moving at its end keep pushing, so a hit in the previous clip flows into the physics reaction. A body that is never woken produces a warning. CLI `physics --handoff-clip` and MCP `handoff_clip` mirror this.
- **Fixes**: the web version defaults to WebGL2 (`?webgpu=1` opts back into WebGPU), avoiding Chromium page reloads while orbiting; selecting “Dynamic” in the physics panel no longer jumps back to “Fixed”, and the bounce-direction toggle works again.

## 0.39.1 Physics ground + bounce speed

- **Ground setting**: physics simulation gains a ground toggle and height field (on by default, height 0 = base grid), so objects rest on the ground instead of falling below it; wake-on-hit objects resting on the ground do not wake by themselves. Old files without ground fields also get the ground, so simulation results change (objects no longer fall out of view); it can be turned off in the panel. CLI `physics --no-ground`/`--ground-height` and MCP `no_ground`/`ground_height` mirror this.
- **Bounce direction applies on wake/ground hit**: previously the bounce direction only redirected velocity after a true velocity reversal, so being pushed awake or hitting the ground with restitution 0 never triggered it and objects just fell straight down. Now the step that wakes the object or hits the ground launches it along the bounce direction at the new “bounce speed” (panel field, default 600 mm/s; 0 keeps the impact speed and only changes direction). The bounce-direction arrow is now orange-yellow, distinct from the red X ring.

## 0.39.5 Animation workflow + section rebuild

- **Animation toolbar**: moved directly above the timeline; modeling buttons are greyed out in animation mode, and Move no longer collapses the right panel.
- **Stop at contact is per action**: click a fragment on the timeline and tick it; only that action stops at the contact pose. “Run collision check” only lists results. Clip-wide stops in old files play as before.
- **Physics takeover**: when the last group of actions touches a part, the simulation starts at that instant and the struck part leaves with the impact speed.
- **Physics workflow**: roles are now “Falls / Moves when hit / Fixed”; use “Trial run”, then “Add to animation”. A physics fragment is marked outdated when earlier actions change, and “Simulate again” replaces it in place.
- **Mesh to solid “Section rebuild”**: cut a mesh once and turn the section into sketch lines, arcs and circles.
- **Fixes**: Play after a physics preview playing the wrong clip, toasts covering the recording Stop/Cancel buttons, result checks before booleans and features, endless retries after a mesh failure, the UI staying busy after a geometry thread panic, and Windows auto-update (non-ASCII paths, SHA256 verification, main executable detection).

## 0.39.6 Section rebuild improvements + CLI

- **Spline fitting**: section rebuild has a spline option that smooths noise first and then fits by least squares, so the curve does not have to pass through every point; corners are kept.
- **Any-angle planes**: besides the three axes, click a face on the mesh to use it as the section plane, or set the tilt directly.
- **Multi-section loft**: cut several section sketches at once and loft them into a solid.
- **Deviation heat map**: select a mesh and a solid, then open it from the Measure/Annotate toolbar. The solid is colored in four bands by its distance to the original mesh (tolerance is editable, 0.1 mm by default), with the in-tolerance area share and distance figures. Magnitude only, no inside/outside.
- **Rebuild from section (CLI)**: op `mesh_section` cuts a mesh into sketches (axis or any-angle planes, splines, several sections); `drawing123d-cli query <file> --id <solid> --deviation <mesh> [--tolerance 0.1]` reports how far the solid is from the original mesh.

## 0.39.65 Automatic sketch constraints

- **Auto constrain**: detects coincident, horizontal/vertical, tangent, concentric, parallel/perpendicular, equal-radius and collinear relations and adds them in one step, so the shape holds when you change a dimension. Use “Auto constrain” in the sketch toolbar on any sketch, imported or drawn; unlock unwanted ones in the inferred relations list. Splines and ellipses are not supported, and sketches with more than 150 entities are skipped.
- **Section rebuild**: new “Add constraints automatically” option (on by default), undone together with the new sketch.
- **CLI**: op `auto_constrain`; `mesh_section` accepts `constrain`.
- **Fixes**: lines and arcs that are both joined and tangent are less likely to fail to solve when a dimension changes.

## 0.40.0 Architectural CAD mode (first release)

- **Interface mode**: switch between Industrial CAD mode (default) and Architectural CAD mode below the language menu; the choice is remembered across restarts, and a one-time hint appears on first launch. Industrial CAD mode keeps its layout and shortcuts.
- **Separate units**: Industrial CAD keeps the existing setting (default mm); Architectural CAD defaults to m. Documents that already have content keep their unit when you switch; only new and empty documents take the mode's unit.
- **Architectural CAD layout**: top menu bar, a two-column left toolbar (with an "All tools" panel) and a right tray with seven sections (Properties, Materials, Object tree, Part library, Shared holes, Threaded holes, Animation) that can be expanded together or collapsed.
- **Eraser (E)**: click to delete a sketch line or object; drag across to delete several at once, deleted on release, Esc cancels, one undo restores them all.
- **Paint Bucket (B)**: pick a material or colour in the Materials section, then click objects to apply it.
- **Push/Pull (P)**: pull a closed sketch region directly, without leaving the sketch after drawing a rectangle.
- **Shortcuts**: Space select, L line, R rectangle, C circle, A arc, F offset, P push/pull, E eraser, M move, Q rotate, S scale, T measure, B paint bucket, O orbit, H pan, Z zoom, Shift+Z zoom to fit.
- **Not done yet**: stage three of Architectural CAD mode has not started.

## 0.63.0 Architecture: walls, storeys, schedule, components, sections and sheets

- **Architecture tools**: walls, slabs, doors and windows, stairs (with automatic slab openings and rails), roofs (following walls and non-rectangular outlines) and storeys.
- **Quantity schedule**: an object-tree tab counting parts and architecture elements, exportable as CSV.
- **Ready-made components**: 24 procedurally generated doors, windows and furniture pieces, placed straight into the scene.
- **Saved sections**: multiple section views stored in the project file — save, apply, rename, update, delete; older files still open.
- **Sheets**: sheet data (paper, scale, title block, plan/elevation/section views) stored in the project file; CLI/MCP can build sheets and export SVG. The sheet editor and DXF/PDF output come in later versions.
- **Examples**: 12–20 (architecture, realistic rendering, sheets).

## 0.62.0 Realistic rendering: soft shadows, natural reflections, faster

- **Soft shadows**: shadows blur with distance, like real sunlight. Metal and lacquer show a sun highlight that grows softer with roughness.
- **Smoother curves**: reflections on cylinders, spheres and other curved surfaces are no longer faceted.
- **Faster**: sampling takes about a third of the time (measured on a 4-core cloud machine: 11.4 s down to 3.8 s for a scene with 300 parts), on both GPU and CPU. The time to turn the model into a mesh beforehand is unchanged.
- **GPU failures**: if the GPU stops partway, the image is rendered again on the CPU instead of being saved as all black.
- **Older files**: the file format is unchanged, but realistic images will look different from before.

## 0.61.0 Realistic rendering: noise reduction, glass and lacquer

- **Noise reduction**: realistic images and videos are cleaned up automatically while edges, shadows and reflections stay sharp, so fewer samples are needed. It can be turned off in the export window.
- **Glass**: refracts, reflects and tints light, and casts see-through shadows; frosted glass blurs what is behind it.
- **Lacquer**: materials with clearcoat show reflections that grow stronger at grazing angles.
- **Fix**: objects with a preset material now use the material's own color in realistic images, matching the editor.
- **Older files**: no need to set materials again and the file format is unchanged, but realistic images will look different from before.

## 0.60.0 Scenes, guides and characters

- **Scenes**: one file can hold several scenes (living room, kitchen, second floor) that share the same models, so a change shows up everywhere. Connect them with entrances and trigger areas; an object that walks in moves to the next scene.
- **Guides**: explain a model with one table row per step: a view, a caption, an animation and a part to highlight, plus choices, narration and music. Watch it in the app, export it as HTML, or record it as an MP4 video.
- **Characters**: import a GLB with bones, or add bones to a character you built, then make motions such as walking or waving. In a guide, characters can walk somewhere, reach out and pick up tools.
- **Everything in one export**: HTML files and Bevy projects can include every scene, the guide and the characters.
- **Bevy projects**: game code can change scenes, open the guide, play character motions and read custom properties.
- **Custom properties**: fill in names and values for an object in the Properties panel, such as weight or score.
- **Examples**: `examples/` has a sample file and instructions for each feature.
- **Fix**: exported HTML was blank when a file had sound blocks but no guide.
- **Compatibility**: files that use scenes, guides, characters or custom properties cannot be opened by 0.51.2 or earlier; older files open as before.

## 0.51.2 New camera control

- **Clearer arrows**: up, down, left and right lie flat around the cube in the middle; FWD points into the screen and BACK points at you.
- **Type an angle**: press Turn at the lower left, type an angle for around, up or lean and press Enter, and the camera turns there. The fields also show the current angles, and stay hidden until you need them.
- **Turn freely**: drag the cube in the middle; the curved arrows from 0.51.1 are gone.

## 0.51.1 Recorded camera moves play in your game

- **3D arrows on the camera control**: six straight arrows move left, right, up, down, forward and back; six curved arrows turn (blue goes around, red goes over or under, green leans the picture). The view cube in the middle works as before.
- **Third person pushes the object**: the object itself moves and the camera follows behind; zoom with the wheel or two fingers. The recording includes the object’s moves. Third-person clips recorded in 0.51.0 need to be recorded again to get this.
- **Put object back**: returns an object you pushed away; Free camera or closing the panel does too. Its place in the model never changes.
- **The opening view plays its recording**: at the start of previews, program tryouts, exported HTML files and Bevy projects.
- **Play camera move block**: plays a recorded clip mid-game and waits until it ends.

## 0.51.0 Camera recording and node snapping

- **Camera recording**: choose Interact → Camera and press Record from here; every camera move is saved as a clip you can play or record again.
- **Camera control**: hold one of six 3D buttons to keep moving up, down, left, right, forward or back, and drag the view cube in the middle to turn; tilt buttons are there when you need them. Two fingers work on a phone, and W A S D and Q E on a computer.
- **Centered on**: move the camera freely, or pick an object and steer in first person (looking out from it) or third person (always facing it).
- **Nodes snap to contact faces**: a node snaps to the center, corners and edges of the area where two objects touch.
- **Hold Shift**: moving stays on a straight line and rotating goes 90° at a time.
- **Type a section position**: enter a number for the section plane and the cut view follows.
- **Blocks are now called Program**: only the name in the Interact menu changed; old files work as before.
- **Current limits**: recorded moves and tilt play in the editor only; previews and exported files do not include them yet. Projects with a recorded move cannot be opened in 0.50.2 or earlier.

## 0.50.2 Section and overlap display fixes

- **Section on a face**: when the section plane sits exactly on a face, such as where two boxes meet, the fan of false broken lines is gone and the area and perimeter are right.
- **Overlapping faces**: the selected or hovered object now stays on top instead of flickering in triangle patterns.
- **Geometry is unchanged**: both were display and measurement problems; your models were never broken and need no rework.

## 0.50.1 Sketch cuts go through neighbouring solids, English catch-up

- **Cut several solids at once**: when a sketch extrude cut goes past its own solid, the solids it passes through are cut too. The preview shows all of them and one undo restores everything.
- **Nothing cut by accident**: solids that only touch, sit beside the cut or are hidden stay whole. Ungroup objects first to cut them together; mesh objects and assemblies are not cut.
- **Union and intersection are unchanged**: they still only affect the solid the sketch is on.
- **English**: messages for importing, mesh modelling, physics, animation checks and sketch constraints are now in English, and so are the run messages of Bevy projects exported in English.
- **Command line**: `extrude` cuts also go through the other solids in their range, so existing scripts that cut deeper than their solid give a different result.

## 0.50.0 Export a Bevy game project, sounds for blocks

- **Export a Bevy project**: choose "Bevy project" when exporting to get a zip; install Rust, unzip and run `cargo run` to play it. The model, materials, animations, camera, draggable nodes, physics and blocks all come along.
- **Go back and change the model**: the Drawing123D project stays the original. After editing it, choose "Update the model only" and replace the `drawing123d` folder in your game; the code you wrote in `src/` is left alone. A copy of the original is included.
- **Control objects from your game code**: find them by id or name, then move or recolour them yourself; objects you move still collide with others.
- **Sounds in blocks**: built-in effects and background music, heard while playing, in exported HTML and in Bevy projects.
- **Current limits**: changes made in the Bevy project cannot be imported back; the first build takes several minutes; only the built-in sounds are available, not your own files.
- **File compatibility**: 0.47.0 opens files that use the sound blocks, but shows those blocks as unknown.

## 0.47.0 Create, delete and shoot objects while running

- **Copy and delete**: blocks can make another copy of an object or remove one while running; stopping or restarting restores everything, and nothing is written to the file.
- **Shoot where the camera looks**: fire an object from yourself or a turret. In first person it goes where you look, with a crosshair in the centre of the view.
- **Hit and vanish**: on a touch event, delete "the other one" to remove only the object that was hit; other copies stay.
- **Fixes**: fixed objects that were switched to moving no longer pass through walls at high speed, and a fast hit that bounces off now counts as a touch.
- **Current limits**: shots fall under gravity, so faster ones fly straighter; copies cannot be dragged with nodes.
- **File compatibility**: 0.46.0 opens files that use the new blocks, but shows those blocks as unknown.

## 0.46.0 Cameras for game-like views

- **Camera**: Interact → Camera saves views, picks the opening one and sets whether players can orbit or zoom; tick 2D for a view without perspective.
- **Camera blocks**: move to a saved view, look at an object, zoom, and follow an object from behind, the side or above.
- **On-screen joystick and buttons**: blocks put them on the screen for fingers and mouse; you can orbit while pushing the joystick.
- **First person**: one block lets you walk as an object and swipe to look around; walls stop you.
- **Current limits**: first person does not climb stairs or step over thresholds; use a single upright object as the player.
- **File compatibility**: 0.45.0 and earlier cannot open files with a camera; files that only use the new blocks open, but those blocks show as unknown.

## 0.45.0 Color blocks, and wheels that roll

- **Color blocks**: pick a color, mix one from red, green and blue, blend two or take a random one, then apply it to an object with the paint block. They run in Try it and in exported HTML. This completes Blockly's built-in standard blocks.
- **Cylinders and wheels roll**: slowly rolling cylinders no longer get stuck, and balls and cylinders stop by themselves on flat ground. Wheels with chamfers, rounded edges or an axle hole behave the same way.
- **Simulating again gives different results**: projects with cylinders or wheels will differ from before; saved animations do not change. Export HTML again to get the change.
- **Current limits**: an axle hole is kept only if something is in it when the simulation starts, so things added later cannot go in; wheels chamfered on one side only and rings with large holes are unchanged; some imported STL washers are thrown off a peg.
- **File compatibility**: 0.44.1 opens files with color blocks, but shows them as unknown blocks, keeps them as they are and cannot run them.

## 0.44.1 Physics no longer triggers early or pushes objects that miss

- **Triggers only on real contact**: objects that turn dynamic when hit, and bounce directions, used to trigger up to about 20 mm early. The block for hitting the ground in exported HTML is fixed too.
- **Flying past no longer pushes**: objects that do not touch leave each other alone, and fast collisions sink in less.
- **Simulating again gives different results**: projects with physics will differ slightly from before; saved animations do not change. Export HTML again to get the fix.
- **Current limit**: objects passing within 5 mm at about 3000 mm/s or more can still be pushed aside.

## 0.44.0 The full set of blocks, physics, and Blockly import and export

- **Physics blocks**: react when an object hits another object or the ground, push it, set its speed or gravity, and make it fixed or movable. Try it drops and collides objects live without changing the model.
- **Live physics in exported HTML**: it runs in browsers on computers and phones, and can share one file with nodes, animations and blocks. Files with physics are about 1.8 MB larger.
- **More blocks**: math, logic, text, lists, asking the user a question, and your own functions with parameters and return values.
- **Import and export Blockly files**: Blockly file in the block editor reads JSON or older XML files from other Blockly apps, and exports blocks for another project or another Blockly app. Custom blocks from other apps are kept but cannot run.
- **Faster, more accurate physics simulation**: boxes and balls no longer need a long preparation, and balls roll properly. Simulating again gives slightly different results than before; saved animations do not change.
- **Current limits**: slowly rolling cylinders can get stuck; balls do not stop by themselves on flat ground; physics in the browser differs slightly from the desktop app.
- **File compatibility**: 0.43.0 opens files with the new blocks, but shows them as unknown blocks, keeps them as they are and cannot run them.

## 0.43.0 Interaction blocks, and a fix for upside-down objects in interactive HTML

- **Interaction blocks**: Interact → Blocks lets you arrange what happens on a click, a drag, reaching a limit, a key press or a timer, such as clicking a door to open it while a lamp changes color.
- **Try it**: click, drag or press keys right in the view. Running blocks light up, Esc stops, and the model never changes.
- **Runs in exported HTML**: blocks have their own export, which includes the nodes and animations they use. They can also share one file, and it works in browsers on computers and phones.
- **Current limits**: blocks cannot show objects that are hidden in the model itself; dragging an object while an animation controls it makes it jump back to its node position.
- **File compatibility**: files with blocks cannot be opened in 0.42.0 or earlier, which report that the file was made by a newer version.
- **Objects in interactive HTML are no longer upside down**: in HTML exported by 0.41.0 to 0.42.0, objects you can drag were flipped; symmetric objects look the same either way. Model files are not affected. Export again with this version to get a correct file.
- **Skewed objects**: skewed objects in animated GLB and HTML exports had the same problem, which is fixed too.

## 0.42.0 Move objects along a path or face

- **Along path / face**: choose Interact → Along path / face, then click a sketch line, an edge or a face, and the selected object moves along it. Lines and edges can be limited to a part, flat and curved faces stop at their border, and cylinders limit sliding and turning separately.
- **Turn with the path or keep direction**: choose whether the object turns as it moves. When the object that holds the path moves, whatever follows the path moves with it.
- **Works in exported HTML**: export it, nodes and animation separately or in the same file.
- **Current limits**: other parts are not avoided; the object keeps its current distance from the path instead of snapping onto it; edges are picked one at a time.
- **File compatibility**: files that use this cannot be opened in 0.41.0 or earlier, which report that the file was made by a newer version.

## 0.41.0 Interaction nodes and draggable HTML

- **Interaction nodes**: choose Interact → Nodes, put a dot on an object and set which directions it can move or turn in, and how far, then drag doors and drawers in the app. A node can be attached to another object and follows it. Preview dragging leaves the model unchanged; Set as current position writes it in and can be undone.
- **Draggable HTML export**: Export HTML… in the interaction nodes panel saves one file whose objects can be dragged in a computer or phone browser, offline. Nodes and animation can be exported separately or in the same file.
- **HTML export without animation clips**: this used to fail with the default settings.
- **File compatibility**: files with interaction nodes cannot be opened in 0.40.8 or earlier, which report that the file was made by a newer version.

## 0.40.8 Push/Pull works on revolved end faces

- **End faces can be pushed and pulled again**: on a revolved solid, pulling an end face outward lengthens it and pushing inward shortens it. Previously one of the two ends did not change at all.
- **Existing files keep their shape**: Push/Pull steps saved earlier that had no effect still have none when reopened; only new ones use the corrected direction.

## 0.40.7 Startup crash fix

- **The app opens again**: 0.40.6 crashed at startup on every platform; this version fixes it and includes everything else from 0.40.6. Computers with 0.40.6 installed cannot auto-update, so please download this version manually.

## 0.40.6 Large SketchUp model display and Revolve fixes

- **Building-scale models display correctly**: importing a SketchUp file the size of a whole building no longer hides the faces and leaves only lines, and zooming works. Imported meshes no longer draw every triangle edge as an outline.
- **New files start with a normal view**: after viewing a large model, a new file shows the ground grid and lets you create solids and zoom without restarting the app.
- **Revolve around a profile edge**: picking a sketch line or a straight solid edge as the axis no longer fails with “BRep_API: command not done”. If the axis really crosses the profile, the message says so.

## 0.40.5 SketchUp import + faster realistic rendering

- **SketchUp `.skp` import**: “Import…” opens files saved by SketchUp 3 to 2026. Each group / component placement becomes its own mesh object named as in SketchUp, with colors, textures and UVs kept as custom materials; tags come along and stay switched off if they were; hidden groups / components are skipped, faces keep their front side only, and lines, text, dimensions and section planes are not imported. Above 2000 groups / components the model is merged into a few objects by material; models above 2 million expanded faces or files above 300 MB are refused. The CLI `import` op and MCP do the same. Files are read with OpenSKP (MIT, reverse engineered, not affiliated with Trimble or SketchUp).
- **Multithreaded CPU realistic rendering**: single realistic images, MP4 and frames use every CPU core, with results bit-identical to the single-threaded renderer.
- **GPU realistic rendering (prototype)**: uses the GPU (wgpu compute shader) automatically when one is available and falls back to multithreaded CPU otherwise; the CLI and MCP take `--engine auto|gpu|cpu`, and the result JSON's `engine_used` says which ran. The web version keeps using the CPU.
- **Still to test on real hardware**: real SketchUp files, and GPU rendering on a Windows PC with a dedicated graphics card.

## 0.39.72 Movable Mesh to Solid panel

- **Move the panel out of the way**: when the Mesh to Solid panel covers the model, drag its title bar to move it; it always stays on screen. Double-click the title bar to put it back. The position is kept when you switch methods or reopen the panel, and resets to the bottom center when the app restarts.

## 0.39.71 Smart Scale axes and rotation snap fixes

- **Smart Scale measures along XYZ**: rotated freeform surfaces (including auto-lofted solids) and scan meshes are now measured and scaled along the world XYZ axes instead of their own tilted axes. On confirm the orientation is folded into the shape and its rotation resets to zero; it looks the same, and one undo restores it. Primitives, imported STEP, groups and animated objects are measured as before.
- **1° rotation steps**: rotation snap now defaults to 1° instead of 15°; the angle field at the bottom right still lets you change it.

## 0.39.70 Animation controls and section loft fixes

- **Icon toolbar**: the toolbar at the bottom of animation mode now uses icon buttons. Move and Rotate are separate, and so are Collisions and Stop at contact, which applies to the fragment selected on the timeline.
- **Pick a role, then click parts**: for physics animation, choose a role first (such as fixed or falling), then click parts in the view. Parts are recolored and labeled; press Done or Esc to leave. The list on the right still works.
- **Clip controls**: stop on contact, simulate again, move earlier/later and delete are now next to the bottom timeline, so there is no need to scroll the right panel.
- **Reset after a trial run**: a trial run that has not been added to the animation can now be reset, and a banner above the stage shows that you are viewing a trial.
- **Multi-section loft**: the section limit is raised from 20 to 100, also for `count` in the CLI op `mesh_section`.
- **Crash log**: the desktop app writes startup, graphics card and crash information to `crash_log.txt` in the settings folder (`%LOCALAPPDATA%\Drawing123D\` on Windows). It stays on your computer and is never uploaded.
- **Large scans**: selecting, moving or rotating a mesh with over a million faces no longer closes the app. If a mesh exceeds the graphics card's single-buffer limit, the app keeps running but that model is not displayed.
- **Fixes**: lofting many sections no longer fails with “Knots to insert are not all within the domain of the curve”. Polyline sections with too many control points are resampled to 400 evenly spaced points, which rounds sharp corners very slightly.
