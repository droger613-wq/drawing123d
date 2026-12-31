"""做出檢查換場景用的專案：點方塊帶著分數去二樓，從入口出現。用法：scenes.py <drawing123d-cli> <輸出.d123>"""
from make import blocks, box, camera, num, ops, out, run, say, solids, stack


def slide(clip, target, delta):
    move = {"op": "anim_action_add", "clip_id": "$clip", "name": clip, "targets": [{"id": target}],
            "motion": {"type": "move", "delta": delta}, "duration": 1}
    return [{"op": "anim_clip_add", "name": clip, "as": "clip"}, move]


run("new", out, "--force")
ops("ground.json", [
    box("hero", [0, 0, 0], [100, 100, 100]),
    camera([0, -900, 500], [0, 0, 80]),
    *slide("一樓動畫", "$hero", [0, 0, 50]),
])
first = next(s["id"] for s in run("info", out)["scenes"])
hero, = solids()
ops("upstairs.json", [
    {"op": "scene_add", "name": "二樓"},
    box("visitor", [300, 0, 0], [60, 60, 60]),
    box("table", [-200, 0, 0], [80, 80, 40]),
    {"op": "interact_places_set", "entries": [{"name": "樓梯", "at": [0, 200, 30], "turn": 0, "object": {"id": "$visitor"}}]},
    *slide("二樓動畫", "$table", [0, 0, 70]),
])
scenes = run("info", out)["scenes"]
second = next(s["id"] for s in scenes if s["id"] != first)
entry = run("info", out)["interact_places"]["entries"][0]["id"]
visitor, table = solids()

SCORE = {"VAR": {"id": "v1"}}
names = [{"name": "分數", "id": "v1"}]
start = ("d123_on_start", {"AGAIN": "ignore"}, {})
# 變數用名稱對應，兩個場景都叫「分數」
blocks("second.json", stack(start, say({"block": {"type": "variables_get", "fields": SCORE}})), variables=names)
ops("back.json", [{"op": "scene_switch", "id": first}])
blocks(
    "first.json",
    stack(start, say({"block": {"type": "text", "fields": {"TEXT": "一樓"}}})),
    stack(("d123_on_click", {"OBJ": hero, "AGAIN": "ignore"}, {}),
          ("variables_set", SCORE, {"VALUE": num(42)}),
          ("d123_go_scene", {"ENTRY": f"{second}/{entry}"}, {"SECS": num(1)})),
    variables=names,
)
print(hero, visitor, table)
