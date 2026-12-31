# Tutorial examples

[中文](README.md)

Each file shows one of the Interact features, from simple to advanced. They are small, so feel free to turn them into your own. Text inside the files is in Chinese; examples 10 and 11 also have English steps.

## How to use them

1. Click a file name, then the download icon at the top right (Download raw file).
2. Open it in the [web version](https://droger613-wq.github.io/drawing123d/) or the desktop app from the File menu.
3. For 01–08, open Interact → Program to see the blocks at the bottom, then press Try it. Press Esc to stop; the model goes back to where it was.
4. For 09–11, follow the notes below.

To play on a phone or share one, export it as HTML. You get a single file that opens in a browser.

> 09–11 need the web version or desktop 0.60.0 or later. Version 0.51.2 and earlier cannot open them.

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

## Credits

The blacksmith's body, skeleton and motions come from [KayKit: Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0) by Kay Lousberg (www.kaylousberg.com), released under CC0 1.0. The hair, scarf and colors were changed. Everything else was made in Drawing123D.
