"""做出檢查互動用的專案：門、抽屜與燈，各有節點或積木。用法：play.py <drawing123d-cli> <輸出.d123>"""
import itertools
import json
import subprocess
import sys

cli, out = sys.argv[1:]


def run(*args):
    done = subprocess.run([cli, "--json", *args], capture_output=True, text=True)
    if done.returncode:
        sys.exit(done.stderr or done.stdout)
    return json.loads(done.stdout)


def ops(name, items):
    with open(name, "w") as f:
        json.dump(items, f)
    run("run", out, "--ops", name, "--in-place")


def box(name, pos, size):
    return {"op": "add_prim", "kind": "box", "params": dict(zip("wdh", size)), "pos": pos, "as": name}


run("new", out, "--force")
ops("shapes.json", [
    box("door", [-150, 0, 0], [100, 10, 150]),
    box("drawer", [50, 0, 0], [100, 60, 60]),
    box("lamp", [50, 0, 120], [50, 50, 50]),
    {"op": "interact_node_set", "target": {"id": "$door"}, "pos": [-200, 0, 0], "dofs": {"rz": [0, 90]}},
    {"op": "interact_node_set", "target": {"id": "$drawer"}, "pos": [50, 0, 0], "dofs": {"tx": [0, 100]}},
    {"op": "interact_camera_set", "shots": [
        {"name": "A", "pos": [0, -900, 500], "target": [0, 0, 80], "fov": 40}], "start": "A"},
])
info = run("info", out)
nodes = {n["target"]["id"]: n["id"] for n in info["interact_nodes"]}
door, drawer = nodes
text = json.dumps(info)
lamp = next(i for i in (f"s_{n}" for n in range(1, 9)) if f'"{i}"' in text and i not in nodes)


ids = itertools.count()


def num(v):
    return {"block": {"type": "math_number", "fields": {"NUM": v}}}


def words(v):
    return {"block": {"type": "text", "fields": {"TEXT": v}}}


def stack(*blocks):
    first = None
    for kind, fields, inputs in reversed(blocks):
        block = {"type": kind, "id": f"b{next(ids)}", "fields": fields, "inputs": inputs}
        if first:
            block["next"] = {"block": first}
        first = block
    return first


def on_key(key):
    return ("d123_on_key", {"KEY": key, "AGAIN": "ignore"}, {})


def say(value):
    return ("d123_show_text", {}, {"TEXT": value})


ask = {"block": {"type": "text_prompt_ext", "fields": {"TYPE": "TEXT"}, "inputs": {"TEXT": words("名字？")}}}
ops("blocks.json", [{"op": "interact_logic_set", "workspace": {"blocks": {"blocks": [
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
]}}}])
issues = run("info", out)["interact_logic"]["issues"]
if issues:
    sys.exit(f"積木有問題：{issues}")
print(door, drawer, lamp)
