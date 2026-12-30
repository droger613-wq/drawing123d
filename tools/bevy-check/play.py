"""做出檢查互動用的專案：門、抽屜與燈，各有節點或積木。用法：play.py <drawing123d-cli> <輸出.d123>"""
from make import blocks, box, camera, num, on_key, ops, out, run, say, solids, stack, words

run("new", out, "--force")
ops("shapes.json", [
    box("door", [-150, 0, 0], [100, 10, 150]),
    box("drawer", [50, 0, 0], [100, 60, 60]),
    box("lamp", [50, 0, 120], [50, 50, 50]),
    {"op": "interact_node_set", "target": {"id": "$door"}, "pos": [-200, 0, 0], "dofs": {"rz": [0, 90]}},
    {"op": "interact_node_set", "target": {"id": "$drawer"}, "pos": [50, 0, 0], "dofs": {"tx": [0, 100]}},
    # B 錄了半秒的移動，最後往右歪 30 度
    camera([0, -900, 500], [0, 0, 80], {
        "name": "B", "pos": [-300, -900, 500], "target": [0, 0, 80], "fov": 40,
        "path": {"frames": [[0, -300, -900, 500, 0, 0, 80, 0], [0.5, 300, -900, 400, 0, 0, 80, 30]]},
    }),
])
nodes = {n["target"]["id"]: n["id"] for n in run("info", out)["interact_nodes"]}
door, drawer, lamp = solids()
film = next(s["id"] for s in run("info", out)["interact_camera"]["shots"] if s["name"] == "B")

ask = {"block": {"type": "text_prompt_ext", "fields": {"TYPE": "TEXT"}, "inputs": {"TEXT": words("名字？")}}}
blocks(
    "blocks.json",
    stack(("d123_on_start", {"AGAIN": "ignore"}, {}), ("d123_music_play", {"SOUND": "happy"}, {}), say(words("準備好了"))),
    stack(("d123_on_click", {"OBJ": door, "AGAIN": "ignore"}, {}),
          ("d123_set_color", {"OBJ": lamp, "COLOR": "#d93025"}, {}),
          ("d123_sound_play", {"SOUND": "coin"}, {}),
          ("d123_node_to", {"NODE": nodes[door], "AXIS": "rz"}, {"VALUE": num(90), "SECS": num(0.5)}),
          say(words("開了"))),
    stack(("d123_on_drag_end", {"OBJ": drawer, "AGAIN": "ignore"}, {}), say(words("拉好了"))),
    stack(on_key("K"), say(ask)),
    stack(on_key("H"), ("d123_show", {"OBJ": lamp, "SHOW": "off"}, {})),
    stack(on_key("Space"), ("d123_camera_zoom", {}, {"SCALE": num(2), "SECS": num(0.5)})),
    stack(on_key("P"), ("d123_camera_play", {"SHOT": film}, {}), say(words("播完"))),
)
print(door, drawer, lamp)
