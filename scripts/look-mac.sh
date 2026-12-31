#!/bin/sh
# 在一台真的 macOS 桌面上打开朱批，走一遍，每一步截一张图，放进 look/。用演示译文，不联网。
# 只给 .github/workflows/mac.yml 用：它会装上 Jupen.app、改真的设置、占用键盘，别在自己的 Mac 上跑。
set -u
[ -n "${CI:-}" ] || { echo '只在用完就扔的机器上跑'; exit 1; }
out=look app=target/debug/jupen
mkdir -p "$out"
export RUNE_CREDENTIALS=memory
say() { echo "$*" | tee -a "$out/说了什么.txt"; }
# must <该是什么样> <实际> <通配符>：不对就记下来，最后算没过。
bad=0
must() { case "$2" in $3) say "对：$1" ;; *) say "不对：$1。实际是：$2"; bad=1 ;; esac; }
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
# 慢的机器上，“文本编辑”第一次打开要好几分钟，先让它在后面开着。
text=$(mktemp -d)/jupen.txt
printf '这个需求先别急着做，等我跟老板对一下再说' >"$text"
open -g -a TextEdit "$text"

for scene in main:first-stroke main:first-ready main:good main:bottom main:say-offer main:memory jupen:marks jupen:asked jupen:read-long; do
  for theme in light dark; do
    within 20 "$app" --window "${scene%:*}" --scene "${scene#*:}" --theme $theme --settle --snap "$out/画-${scene#*:}-$theme.png" --scale 2 || say "画不出：$scene $theme"
  done
done

# 从 Jupen.app 打开，和用户双击一样：窗口要拿得到焦点，授权走到最后一步才问。
node --input-type=module -e "import { bundle } from './scripts/mac.mjs'; bundle({ program: '$app', build: '1' }, '$out/app.zip')" >/dev/null || say '打不成 Jupen.app'
mkdir -p "$HOME/Applications" && ditto -x -k "$out/app.zip" "$HOME/Applications" && rm "$out/app.zip"
start() { open --env RUNE_CREDENTIALS=memory "$HOME/Applications/Jupen.app"; }
stop() { pkill -f Applications/Jupen.app; sleep 1; }
start
shot 6 1-第一次打开
press 'key code 36'
shot 4 1-落了一笔
stop
start
sleep 5
# 跳过示范，就是设置窗口，系统这时来问授权。“跳过”在右下角。
osascript -l JavaScript >>"$out/跳过.log" 2>&1 <<'END'
ObjC.import('CoreGraphics')
const [it] = Application('System Events').processes.byName('jupen').windows()
const [[x, y], [w, h]] = [it.position(), it.size()]
for (const kind of [$.kCGEventMouseMoved, $.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
  $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), kind, $.CGPointMake(x + w - 203, y + h - 54), 0))
  delay(0.2)
}
END
shot 6 2-跳过以后
stop

# 在设置里说一句：先标红，按 Enter 才改。
"$app" --demo --settings >"$out/设置.log" 2>&1 &
settings=$!
sleep 6
osascript -e 'tell application "System Events" to set frontmost of process "jupen" to true' || say '设置窗口到不了最前面'
# 窗口上现在写着什么。
shown() { osascript -l JavaScript -e "Application('System Events').processes.byName('jupen').windows[0].entireContents().map(it => { try { return [it.name(), it.value(), it.description()].join(' ') } catch { return '' } }).join(' / ')" 2>&1; }
# 头一次问时，窗口上的字还没交给系统，只读得到几个按钮：等到出现为止，最多十秒。
sees() { for _ in 1 2 3 4 5 6 7 8 9 10; do now=$(shown); case "$now" in $1) break ;; esac; sleep 1; done; printf %s "$now"; }
printf '日语' | LC_CTYPE=UTF-8 pbcopy
press 'keystroke "v" using command down'
press 'key code 36'
shot 2 2-说一句标红
must '说一句，先问要不要改' "$(sees '*Change it*')" '*Change it*'
press 'key code 36'
shot 2 2-照改以后
must '按 Enter 才改成日语' "$(sees '*Japanese*')" '*Japanese*'
kill $settings

# 选中一句，⌥E，看朱批，Enter 写回去。
open -a TextEdit "$text"
# 机器忙的时候启动要好几秒，没准备好就按，快捷键没人接。
ready() { for _ in $(seq 60); do grep -aq '准备好了' "$1" && break; sleep 0.5; done; sleep 2; }
windows() { osascript -e 'tell application "System Events" to count windows of process "TextEdit"' 2>/dev/null; }
# 慢的机器上，软件开了，窗口要过十来分钟才出来。等不到就新建一个，把字贴进去。
began=$(date +%s)
while [ "$(windows)" != 1 ] && [ $(($(date +%s) - began)) -lt 900 ]; do sleep 2; done
if [ "$(windows)" != 1 ]; then
  open -a TextEdit
  press 'keystroke "n" using command down'
  sleep 3
  LC_CTYPE=UTF-8 pbcopy <"$text"
  press 'keystroke "v" using command down'
fi
say "等文本编辑的窗口：$(($(date +%s) - began)) 秒，现在有 $(windows) 个"
"$app" --demo --tray >"$out/演示.log" 2>&1 &
demo=$!
ready "$out/演示.log"
open -a TextEdit
sleep 2
written() {
  now=$(osascript -e 'tell application "System Events" to value of text area 1 of scroll area 1 of window 1 of process "TextEdit"' 2>&1)
  say "$1，文本编辑里是：$now"
}
written 写回之前
was=$now
press 'keystroke "a" using command down'
sleep 1
press 'key code 14 using option down'
shot 1 3-初稿
shot 4 4-朱批
press 'key code 36'
shot 2 5-写回去以后
written 写回以后
must '写回去的是英文' "$now" "Let's hold off on this request*"
press 'keystroke "z" using command down'
sleep 1
written 撤销以后
must '撤销就回来' "$now" "$was"
# 菜单栏图标点开的样子。
for bar in 1 2; do osascript -e "tell application \"System Events\" to click menu bar item 1 of menu bar $bar of process \"jupen\"" >>"$out/菜单栏.log" 2>&1 & done
shot 3 6-菜单栏
press 'key code 53'
kill $demo

# 打开“看周围的对话”和“学你的改法”，再走一遍：读到了什么，看出改了什么，下次问不问。
"$app" --demo --tray --looks --learns >"$out/看和学.log" 2>&1 &
demo=$!
ready "$out/看和学.log"
heard() { must "$1" "$(grep "^$2" "$out/看和学.log" | tail -1)" "$3"; }
open -a Safari crates/writeback-lab/apps/chat.html
sleep 15
press 'key code 14 using option down'
shot 5 7-网页里看过对话
heard '读到了 Tom 问的合同' 看到： '*Tom*contracts*'
case "$(grep '^看到：' "$out/看和学.log" | tail -1)" in *hunter2* | *张总* | *token* | *'第 0 句'*) say '不对：读了密码、别的窗口或滚走的字'; bad=1 ;; esac
press 'key code 53'
osascript -e 'quit app "Safari"' >/dev/null 2>&1
open -a TextEdit
sleep 2
press 'keystroke "a" using command down'
press 'key code 14 using option down'
sleep 5
press 'key code 36'
sleep 2
written 开着两项写回
# 光标在句号后面：退到 first 前面，选中 manager，换成 boss。
press 'key code 123 using option down'
press 'key code 123 using {option down, shift down}'
press 'keystroke "boss "'
sleep 2
written 改过一个词
# 像发出去那样清空。
press 'keystroke "a" using command down'
press 'key code 51'
sleep 2
heard '看出改了一个词' 改成了： '*my boss first.'
LC_CTYPE=UTF-8 pbcopy <"$text"
press 'keystroke "v" using command down'
press 'keystroke "a" using command down'
press 'key code 14 using option down'
shot 5 8-下次用到就问
press 'key code 29'
sleep 1
heard '按 0 才记住' 记住： '*老板 → boss'
press 'key code 53'
kill $demo

# agent 要发字：弹出来不抢键盘，点得动，三种选择各回各的话。
cat >"$out/click.js" <<'END'
ObjC.import('CoreGraphics')
function run([right, up]) {
  const all = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0)))
  const it = all.filter(w => /jupen/i.test(w.kCGWindowOwnerName) && w.kCGWindowBounds.Width > 400)[0]
  if (!it) return '没有窗口：' + all.map(w => w.kCGWindowOwnerName).join(' ')
  const { X, Y, Width, Height } = it.kCGWindowBounds, at = $.CGPointMake(X + Width - right, Y + Height - up)
  for (const kind of [$.kCGEventMouseMoved, $.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
    $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), kind, at, 0))
    delay(0.2)
  }
  return [X, Y, Width, Height].join(' ')
}
END
click() { say "点在 $(osascript -l JavaScript "$out/click.js" "$@" 2>&1)"; }
front() { osascript -e 'tell application "System Events" to name of first process whose frontmost is true' 2>&1; }
asks() {
  press 'key code 56'
  was=$(front)
  printf '%s' '{"tool_name":"Bash","tool_use_id":"'"$1"'","cwd":"/","tool_input":{"command":"gh pr create --title \"Speed up the first draft\" --body \"I will finish Linux by Friday, promise.\""}}' >"$out/ask.json"
  "$app" guard --demo <"$out/ask.json" >"$out/答.json" 2>"$out/过目-$1.log" &
  guard=$!
  shot 8 "9-过目-$1"
  must "过目-$1：弹出来没抢到最前面" "$(front)" "$was"
}
answered() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do kill -0 $guard 2>/dev/null || break; sleep 1; done
  kill $guard 2>/dev/null && { say '不对：选完没有收起'; bad=1; }
  must "$1" "答：$(cat "$out/答.json")" "$2"
}
asks 发
click 76 54
answered '点“发”就放行，什么也不说' '答：'
asks 不发
click 114 54
answered '点“不发”就拦下' '*deny*does not want it posted*'
asks 要改
click 400 54
press 'keystroke "drop Friday"'
shot 1 9-过目-打了一句
press 'key code 36'
answered '打一句就让它改，原话带到' '*deny*drop Friday*'
exit $bad
