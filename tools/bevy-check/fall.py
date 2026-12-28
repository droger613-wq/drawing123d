"""做出檢查物理用的專案：第一人稱走路、射擊、會掉的方塊。用法：fall.py <drawing123d-cli> <輸出.d123>"""
from make import blocks, box, camera, num, ops, out, run, say, solids, stack, words

run("new", out, "--force")
ops("shapes.json", [
    box("me", [0, -300, 0], [40, 40, 100]),
    box("target", [0, 300, 0], [120, 20, 160]),
    box("crate", [200, 0, 300], [40, 40, 40]),
    box("bullet", [-300, 0, 0], [10, 10, 10]),
    camera([0, -900, 500], [0, 0, 80]),
])
me, target, crate, bullet = solids()


def button(name):
    return ("d123_on_button", {"LABEL": name, "AGAIN": "ignore"}, {})


blocks(
    "blocks.json",
    stack(("d123_on_start", {"AGAIN": "ignore"}, {}),
          ("d123_set_body", {"OBJ": crate, "BODY": "move"}, {}),
          ("d123_physics", {"RUN": "start"}, {}),
          ("d123_camera_first", {"OBJ": me}, {"SPEED": num(100)})),
    # 太慢會在碰到靶子前先落地
    stack(button("射"), ("d123_shoot", {"AT": me, "OBJ": bullet}, {"FAST": num(10000)})),
    stack(("d123_on_hit", {"OBJ": bullet, "OTHER": target, "AGAIN": "ignore"}, {}),
          ("d123_delete", {"OBJ": "@other"}, {}),
          ("d123_delete", {"OBJ": "@this"}, {}),
          say(words("打中了"))),
    stack(button("再放一個"), ("d123_spawn", {"OBJ": crate, "AT": crate}, {"DX": num(0), "DY": num(0), "DZ": num(200)})),
)
print(me, target, crate)
