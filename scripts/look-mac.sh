#!/bin/sh
# 在一台真的 macOS 桌面上打开朱批，走一遍，每一步截一张图，放进 look/。给 .github/workflows/mac.yml 用，也可以在自己的 Mac 上跑。
# 会占用键盘约一分钟，打开“文本编辑”改一个临时文件。用演示译文，不联网。
set -u
out=look app=target/debug/jupen
mkdir -p "$out"
export RUNE_CREDENTIALS=memory
say() { echo "$*" | tee -a "$out/说了什么.txt"; }
shot() { sleep "$1"; screencapture -x "$out/$2.png" || say "截不了图：$2"; }
press() { within 20 osascript -e "tell application \"System Events\" to $1" || say "按不了键：$1"; }
# within <秒数> <命令…>：到时间还没完，就留一份它当时在做什么，再结束它。
within() {
  most=$1; shift
  "$@" & it=$!
  while kill -0 $it 2>/dev/null; do
    if [ "$most" = 0 ]; then
      sample $it 2 -file "$out/卡住-$it.txt" >/dev/null 2>&1
      kill -9 $it
      say "卡住了，见 卡住-$it.txt：$*"
      return 1
    fi
    most=$((most - 1)); sleep 1
  done
  wait $it
}
sw_vers | tee "$out/说了什么.txt"

for scene in main:first-stroke main:first-ready main:good main:bottom jupen:marks jupen:asked jupen:read-long; do
  for theme in light dark; do
    within 20 "$app" --window "${scene%:*}" --scene "${scene#*:}" --theme $theme --settle --snap "$out/画-${scene#*:}-$theme.png" --scale 2 || say "画不出：$scene $theme"
  done
done

# 第一次打开的样子。
"$app" >"$out/第一次.log" 2>&1 &
first=$!
shot 6 1-第一次打开
press 'key code 36'
shot 4 2-落了一笔
press 'key code 36'
shot 3 2-接上密钥
kill $first

# 接好以后的设置窗口。
"$app" --settings >"$out/设置.log" 2>&1 &
settings=$!
shot 5 2-设置
kill $settings

# 选中一句，⌥E，看朱批，Enter 写回去。
text=$(mktemp -d)/jupen.txt
printf '这个需求先别急着做，等我跟老板对一下再说' >"$text"
open -a TextEdit "$text"
"$app" --demo --tray >"$out/演示.log" 2>&1 &
demo=$!
sleep 5
open -a TextEdit "$text"
sleep 2
press 'keystroke "a" using command down'
sleep 1
press 'key code 14 using option down'
shot 1 3-初稿
shot 4 4-朱批
press 'key code 36'
shot 2 5-写回去以后
# 存盘再读文件：直接问“文本编辑”要另一项授权。
saved() { press 'keystroke "s" using command down'; sleep 2; say "$1，文本编辑里是：$(cat "$text")"; }
saved 写回以后
press 'keystroke "z" using command down'
sleep 1
saved 撤销以后
# 菜单栏图标点开的样子。
osascript -e 'tell application "System Events" to click menu bar item 1 of menu bar 2 of process "jupen"' >/dev/null 2>&1 &
shot 3 6-菜单栏
press 'key code 53'
kill $demo
