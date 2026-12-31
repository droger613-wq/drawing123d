"""做出檢查解說用的專案：人物開門、點門往下走、到二樓推桌子、選選項結束。用法：guide.py <drawing123d-cli> <輸出.d123>"""
import math
import pathlib
import wave

from make import blocks, box, camera, ops, out, run, say, solids, stack, words

ARM = pathlib.Path(__file__).resolve().parents[2] / "crates/geom/src/glb/testdata/arm.glb"


def tone(name, secs):
    with wave.open(name, "wb") as f:
        f.setnchannels(1)
        f.setsampwidth(2)
        f.setframerate(22050)
        samples = (int(8000 * math.sin(i / 10)) for i in range(int(secs * 22050)))
        f.writeframes(b"".join(s.to_bytes(2, "little", signed=True) for s in samples))
    return name


run("new", out, "--force")
ops("man.json", [
    box("body", [0, 0, 0], [200, 150, 1500]),
    box("head", [0, 0, 1500], [160, 160, 200]),
    box("hand", [-300, 0, 700], [80, 80, 80]),
])
body, head, hand = solids()
ops("build.json", [{"op": "figure_build", "ids": [body, head, hand], "name": "工人", "parts": {hand: "right_hand"}}])
before = set(solids())
ops("door.json", [
    box("door", [-200, -450, 900], [200, 40, 200]),
    camera([2500, -2500, 1600], [0, 0, 800]),
    {"op": "anim_clip_add", "name": "開門", "as": "clip"},
    {"op": "anim_action_add", "clip_id": "$clip", "name": "滑開", "targets": [{"id": "$door"}],
     "motion": {"type": "move", "delta": [0, 0, 100]}, "duration": 1},
])
door = next(i for i in solids() if i not in before)
# 有皮膚的人物：網格跟著骨頭彎
ops("arm.json", [{"op": "import", "path": str(ARM)}])
info = run("info", out)
clip = run("query", out, "--anim")["clips"][0]["id"]
man, arm = (f["id"] for f in info["figures"])
first = info["scenes"][0]["id"]
blocks("first.json", stack(("d123_on_start", {"AGAIN": "ignore"}, {}), say(words("一樓"))))

before = set(solids())
ops("upstairs.json", [{"op": "scene_add", "name": "二樓"}, box("table", [0, 0, 0], [80, 80, 40])])
table = next(i for i in solids() if i not in before)
push = {
    "about": {"object": table, "at": [0, 0, 20], "carry": True},
    "frames": [[0, 0, -900, 500, 0, 0, 20, 0], [1, 300, -900, 500, 300, 0, 20, 0]],
}
# 匯入的人物帶著 8 公尺大的地板，鏡頭要在裡面
steps = [
    {"scene": first, "text": "請看門", "text_en": "See the door", "secs": 1, "voice": tone("voice.wav", 0.5),
     "view": {"pos": [2500, -2500, 1600], "target": [0, 0, 800], "fov": 40}},
    {"scene": first, "text": "點一下門", "clip": clip, "mark": {"id": door}, "next": "mark",
     "view": {"pos": [-1800, -2800, 1600], "target": [0, 0, 800], "fov": 40},
     "acts": [{"figure": man, "reach": {"id": door}}, {"figure": arm, "motion": "mo_1"}]},
    {"scene": "二樓", "text": "推桌子", "view": {"pos": [0, -900, 500], "target": [0, 0, 20], "fov": 40, "path": push},
     "next": {"choice": [{"text": "再看一次", "to": 1}, {"text": "看完了"}]}},
]
ops("guide.json", [{"op": "scene_switch", "id": first},
                   {"op": "guide_set", "steps": steps, "music": {"sound": "calm", "volume": 50}}])
print(door, hand, table, arm)
