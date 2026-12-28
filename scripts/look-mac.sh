#!/bin/sh
# 在一台真的 macOS 桌面上打开朱批，走一遍，每一步截一张图，放进 look/。给 .github/workflows/mac.yml 用，也可以在自己的 Mac 上跑。
# 会占用键盘约一分钟，打开又关掉“文本编辑”。用演示译文，不联网。
set -u
out=look app=target/debug/jupen
mkdir -p "$out"
export RUNE_CREDENTIALS=memory
say() { echo "$*" | tee -a "$out/说了什么.txt"; }
shot() { sleep "$1"; screencapture -x "$out/$2.png" || say "截不了图：$2"; }
press() { osascript -e "tell application \"System Events\" to $1" || say "按不了键：$1"; }
sw_vers | tee "$out/说了什么.txt"

for scene in main:first-stroke main:first-ready main:good main:bottom jupen:marks jupen:asked jupen:read-long; do
  for theme in light dark; do
    "$app" --window "${scene%:*}" --scene "${scene#*:}" --theme $theme --settle --snap "$out/画-${scene#*:}-$theme.png" --scale 2 || say "画不出：$scene $theme"
  done
done

# 第一次打开的样子。
"$app" >"$out/第一次.log" 2>&1 &
first=$!
shot 6 1-第一次打开
press 'key code 36'
shot 4 2-落了一笔
kill $first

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
got=$(osascript -e 'tell application "TextEdit" to get text of front document')
say "写回以后，文本编辑里是：$got"
kill $demo
osascript -e 'tell application "TextEdit" to quit saving no'
case $got in *[a-z]*) say '写回去了' ;; *) say '没写回去' ;; esac
