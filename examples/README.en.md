# Tutorial examples

[中文](README.md)

Each file shows one feature: 01–11 are Interact, 12–18 are architecture, 19 is realistic rendering. They are small, so feel free to turn them into your own. Text inside the files is in Chinese; examples 10 and 11 also have English steps.

## How to use them

1. Click a file name, then the download icon at the top right (Download raw file).
2. Open it in the [web version](https://droger613-wq.github.io/drawing123d/) or the desktop app from the File menu.
3. For 01–08, open Interact → Program to see the blocks at the bottom, then press Try it. Press Esc to stop; the model goes back to where it was.
4. For 09–11, follow the notes below.

To play on a phone or share one, export it as HTML. You get a single file that opens in a browser.

> 09–11 need the web version or desktop 0.60.0 or later. Version 0.51.2 and earlier cannot open them.
> 12–18 use unreleased features: open them in the web version. Desktop 0.62.0 cannot open them.

## 1. Program and cameras

| File | What it teaches | Try this |
|---|---|---|
| [01](01-點擊拖動按鍵.d123) | Click, drag and key events; turning a node, colors, sounds, text | Click the panel on the left to open it; drag the box at the bottom right; press K to type a name, H to hide a box, Space to zoom in |
| [02](02-鏡頭視角切換.d123) | Saved cameras, moving between them, looking at an object, zooming, locking the view | Wait 3 seconds: the camera goes round the back, looks at the cylinder and zooms in |
| [03](03-鏡頭跟著物件與搖桿.d123) | Third-person follow, on-screen stick, your own buttons, jumping | Walk the cylinder with the stick; press 跳 (jump) and 看上面 (view from above) |
| [04](04-第一人稱走動.d123) | Seeing through an object's eyes | Walk with the stick or W, A, S, D; drag to look around; 離開 leaves first person |
| [05](05-第一人稱射擊打靶.d123) | Crosshair, shooting where the camera looks, deleting on contact, sound and music volume | Put the crosshair on the red target and press 射 (shoot) |
| [06](06-產生與刪除物件.d123) | Copying, pushing and deleting objects while playing | 丟 throws a box, clicking a box deletes it, 清 clears them all |
| [07](07-物理掉落.d123) | Falling, collisions, turning gravity off, putting an object back, reading speed | Watch the box, ball and ring fall; the pusher can be dragged |
| [08](08-文字輸入與清單.d123) | Asking questions, variables, lists, loops, trigonometry | Type a name and an angle; the box visits each angle in the list and the average is shown |

| 01 | 03 | 05 |
|---|---|---|
| ![After clicking the panel](images/01.jpg) | ![Third person with a stick](images/03.jpg) | ![First person with a crosshair](images/05.jpg) |

## 2. Scenes

[09](09-多場景與入口.d123): two floors in one file. Click the door to change floors and the score comes with you.

| Ground floor | Upstairs |
|---|---|
| ![Ground floor, score 20](images/09.jpg) | ![Upstairs with score 20](images/09b.jpg) |

- Press Try it on the ground floor, click the blue box twice, then the door. The red cylinder appears at the entry upstairs; its door takes you back.
- Interact → Scenes shows a tab for each scene, each with its own objects, camera and program.
- Interact → Entrances holds the entry upstairs and the object that appears there.
- The go-to-scene block picks that entry. Variables with the same name in both scenes carry over.

## 3. Guide

[10](10-解說步驟與選項.d123): introduces the parts step by step and lets the viewer choose what to see.

| Step 1: a marked part | Step 3: a choice |
|---|---|
| ![The cylinder glows with its name](images/10.jpg) | ![Two choices](images/10b.jpg) |

- Open Interact → Guide for the table of steps, then press Watch. In step 3 one choice goes to another scene and the other goes back to step 2.
- Each row is one step: scene, camera, animation, marked part, Chinese and English text, and how long it stays.
- The guide can also be exported as an MP4.

## 4. Characters

[11](11-人物解說.d123): a blacksmith walks to the anvil, picks up the hammer, strikes, then opens a drawer.

| Picking up the hammer | Opening the drawer |
|---|---|
| ![The blacksmith at the anvil](images/11.jpg) | ![The blacksmith at the cabinet](images/11b.jpg) |

- Watch it from Interact → Guide. Interact → Characters plays each of the 76 motions.
- The figure was imported from a GLB file together with its skeleton and motions.
- Two spots mark where to stand. Each step says where to walk, what to hold, which hand reaches for what, and which motion to play; walking and reaching are worked out for you.
- In step 3 the drawer waits until the hand touches it.

## 5. Architecture

For 12–18 and 20, switch the interface mode to **Architectural CAD** first. Files 14–18 and 20 build up the same 6 × 4 m house.

| File | What you learn |
|---|---|
| [12 Draw on a face, paint one face](12-面上畫線與單面上色.d123) | Split a face with lines, push/pull one part, paint a single face |
| [13 Tags, locking, groups](13-標記鎖定與群組.d123) | Sort objects, hide a whole tag, lock, edit inside a group |
| [14 Walls, slab, doors, windows](14-牆樓板與門窗.d123) | Walls join at corners; openings are cut automatically |
| [15 Stairs and roof](15-樓梯與屋頂.d123) | Roof from a wall, stairs, editing their settings |
| [16 Storeys](16-樓層.d123) | Draw storey by storey, copy a whole floor, show only one |
| [17 Components and schedule](17-元件庫與數量表.d123) | Drop in doors and furniture; counts and CSV export |
| [18 Saved sections](18-存檔剖面.d123) | Keep several sections and jump between them |
| [20 Sheet](20-圖紙.d123) | Plan, elevation and section on an A3 sheet, exported as SVG/DXF/PDF |

| 12 | 13 | 14 |
|---|---|---|
| ![Face split and pushed down](images/12.jpg) | ![Table and cabinet](images/13.jpg) | ![Room with openings](images/14.jpg) |

| 15 | 16 | 17 |
|---|---|---|
| ![Roof and stairs](images/15.jpg) | ![Two storeys](images/16.jpg) | ![Furniture seen from above](images/17.jpg) |

### 12 Draw on a face, paint one face

1. The file opens with one half of the platform already pushed down and the front face painted.
2. With **Polyline**, draw a line across the higher part, edge to edge. The face becomes two.
3. Use **Push/Pull** to drag one of them up or down.
4. Choose **Paint**, pick a colour, set **Paint** to **One face**, then click a face.

### 13 Tags, locking, groups

1. Open the **Object tree**. Under **Tags**, hide the furniture tag (家具): the table and cabinet disappear. Show it again.
2. The floor is locked, so it cannot be dragged. Click its lock in the tree to unlock it.
3. Double-click the table to **Edit Group**, drag a leg, then leave the group.
4. To add a tag, select objects, type a name under **Tags** and press **Add**.

### 14 Walls, slab, doors, windows

1. Choose **Wall** and click a few points. Corners join by themselves.
2. Choose **Door** or **Window** and click a wall. The opening is cut for you.
3. Select a window and change its width: the opening follows.
4. Move a wall that has openings: they move with it.

### 15 Stairs and roof

1. Click the roof and change its form (gable, hip, shed) and slope in the properties panel.
2. Delete it, choose **Roof** and click a wall to make a new one.
3. Click the stairs and change the shape and height. The step count follows.

### 16 Storeys

1. Open the **Object tree**. **Storeys** lists 1F and 2F.
2. Press **Only** on 1F to hide 2F, then **Show all**.
3. Change the **Height** of 2F and the walls follow.
4. Press **Copy up** on 2F to add another floor.

### 17 Components and schedule

1. Open **Components** and drag furniture into the room, or click an item and then the floor.
2. Drag a door or window onto a wall: it cuts the opening.
3. Open the **Schedule** tab next to the object tree. Click a row to select those objects.
4. Press **Export CSV** and open the file in a spreadsheet.

### 18 Saved sections

1. Open **Section view**. **Saved sections** lists three.
2. Press ▶ on each one. The horizontal one at 1200 shows the door and window openings.
3. Move the slider and press **Save current section** to keep one more.

### 20 Sheet

1. This file adds an A3 landscape sheet at 1:50 with a plan, a front elevation and a cross section. Sheets are stored in the project file; the editing screen comes later.
2. Export it with the CLI first: save `[{"op":"export_sheet","sheet":"圖紙 1","format":"svg","path":"sheet.svg"}]` as `ops.json` and run `drawing123d-cli run 20-圖紙.d123 --ops ops.json --dry-run`.
3. Open `sheet.svg` in a browser or vector editor and measure the plan wall: 6 m at 1:50 is 120 mm on paper. Change `format` to `dxf` (opens in CAD, mm units, paper size 1:1, separate layers) or `pdf` (paper size 1:1, selectable/searchable Chinese text), with the matching `path` extension.

## 6. Realistic rendering

[19 Glass and lacquer](19-玻璃與亮光漆.d123): three balls in clear glass, gloss lacquer and ordinary paint.

![Glass, lacquer and painted balls](images/19.jpg)

1. **View** → **Render Preview** shows the live look.
2. **Screenshot…**, then **Single-image realistic render (PNG)**, saves a path-traced picture.
3. Give a ball frosted glass or clearcoat and render again to compare.

## Credits

The blacksmith's body, skeleton and motions come from [KayKit: Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0) by Kay Lousberg (www.kaylousberg.com), released under CC0 1.0. The hair, scarf and colors were changed. Everything else was made in Drawing123D.
