"""用指令列版做檢查用的專案。參數是 <drawing123d-cli> <輸出.d123>。"""
import itertools
import json
import re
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


def camera(pos, target):
    shot = {"name": "A", "pos": pos, "target": target, "fov": 40}
    return {"op": "interact_camera_set", "shots": [shot], "start": "A"}


def blocks(name, *stacks):
    ops(name, [{"op": "interact_logic_set", "workspace": {"blocks": {"blocks": list(stacks)}}}])
    issues = run("info", out)["interact_logic"]["issues"]
    if issues:
        sys.exit(f"積木有問題：{issues}")


def solids():
    """照建立順序的物件編號。"""
    text = json.dumps(run("info", out))
    found = sorted({int(n) for n in re.findall(r'"s_(\d+)"', text)})
    return [f"s_{n}" for n in found]
