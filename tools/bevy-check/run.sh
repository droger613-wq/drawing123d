#!/usr/bin/env bash
# 匯出範例專案、編譯並執行，截圖放在 $2。
# 用法：run.sh <drawing123d-cli> <輸出資料夾>
set -euo pipefail
cli=$(realpath "$1"); mkdir -p "$2"; out=$(realpath "$2")
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d); cd "$work"

"$cli" new a.d123
"$cli" run a.d123 --ops "$here/../../skills/drawing123d/examples/cabinet-animation.json" --in-place
ids=$("$cli" --json info a.d123 | tee "$out/info.json" | python3 -c '
import json, re, sys
text = sys.stdin.read()
print(*sorted(set(re.findall(r"\"(s_\d+)\"", text)), key=lambda s: int(s[2:])))')
read -r -a id <<< "$ids"
echo "物件：${id[*]}"
echo "[{\"op\":\"set_props\",\"id\":\"${id[3]}\",\"props\":[{\"name\":\"重量\",\"value\":12.5},{\"name\":\"說明\",\"value\":\"木頭\"}]}]" > props.json
"$cli" run a.d123 --ops props.json --in-place

shot='{"name":"A","pos":[900,-1500,1100],"target":[0,0,400]'
echo "[{\"op\":\"interact_camera_set\",\"shots\":[$shot}],\"start\":\"A\",\"lock_turn\":true}]" > view.json
echo "[{\"op\":\"interact_camera_set\",\"shots\":[$shot,\"flat\":true}],\"start\":\"A\"}]" > flat.json
film='"roll":0,"path":{"frames":[[0,-900,-1500,1100,0,0,400,0],[1,900,-1500,1100,0,0,400,10]]}'
echo "[{\"op\":\"interact_camera_set\",\"shots\":[{\"name\":\"A\",\"pos\":[-900,-1500,1100],\"target\":[0,0,400],$film}],\"start\":\"A\"}]" > film.json
"$cli" run a.d123 --ops film.json --out film.d123
"$cli" run a.d123 --ops view.json --out view.d123
"$cli" run a.d123 --ops flat.json --out flat.d123

build() { cargo build --manifest-path game/Cargo.toml --config 'profile.dev.package."*".opt-level=0'; }
# 只換掉 drawing123d 資料夾，和使用者更新模型的步驟一樣
update() {
  "$cli" export "$1" --out update.zip --model-only --force
  rm -rf game/drawing123d; unzip -q update.zip -d game
}
# 一段不對還是把其他段跑完，一次看到所有問題
failed=
play() { run "$1" || { echo "::error::$1 沒通過"; failed=1; }; }
run() {
  build || return
  CAMERA="$1" SHOTS="$out/$1" timeout 240 xvfb-run -a -s '-screen 0 1280x720x24' "$CARGO_TARGET_DIR/debug/$name" 2>&1 | tee "$out/$1.log"
}

# 兩種語言附的範例都要編得過，也不能有警告
export RUSTFLAGS="-D warnings"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
for lang in en zh-TW; do
  rm -rf game; "$cli" export a.d123 --out "櫃子 1.zip" --lang "$lang" --force
  mkdir game; unzip -q "櫃子 1.zip" -d game
  build
done
name=$(sed -nE 's/^name = "(.*)"/\1/p' game/Cargo.toml)
grep -q "$(printf '%s' "${id[0]}")" game/drawing123d/source.d123

sed -e "s/(DOOR, DRAWER, FREE)/(\"${id[6]}\", \"${id[5]}\", \"${id[3]}\")/" "$here/game.rs" > game/src/game.rs
play auto
update view.d123; play view
update flat.d123; play flat
update film.d123; play film

# 節點與積木：假裝有人操作
parts=$(python3 "$here/play.py" "$cli" play.d123); read -r -a id <<< "$parts"
sed -e "s/DOOR/\"${id[0]}\"/; s/DRAWER/\"${id[1]}\"/; s/LAMP/\"${id[2]}\"/" "$here/play.rs" > game/src/game.rs
update play.d123; play play

# 物理：走路、射擊、複製
parts=$(python3 "$here/fall.py" "$cli" fall.d123); read -r -a id <<< "$parts"
sed -e "s/ME)/\"${id[0]}\")/; s/TARGET)/\"${id[1]}\")/; s/CRATE)/\"${id[2]}\")/" "$here/fall.rs" > game/src/game.rs
update fall.d123; play fall

# 場景：積木和遊戲都能換
parts=$(python3 "$here/scenes.py" "$cli" scenes.d123); read -r -a id <<< "$parts"
sed -e "s/HERO/\"${id[0]}\"/g; s/VISITOR/\"${id[1]}\"/g; s/TABLE/\"${id[2]}\"/g" "$here/scenes.rs" > game/src/game.rs
update scenes.d123; play scenes

# 解說：打開就開始，人物開門、點零件往下走，結束後進到遊戲，再讓人物做動作
parts=$(python3 "$here/guide.py" "$cli" guide.d123); read -r -a id <<< "$parts"
sed -e "s/DOOR/\"${id[0]}\"/g; s/HAND/\"${id[1]}\"/g; s/TABLE/\"${id[2]}\"/g; s/ARM/\"${id[3]}\"/g" "$here/guide.rs" > game/src/game.rs
update guide.d123; play guide
"$cli" export guide.d123 --include guide --out only.zip --model-only --force
rm -rf game/drawing123d; unzip -q only.zip -d game
build || { echo "::error::只有解說的專案編不過"; failed=1; }

[ -z "$failed" ]
