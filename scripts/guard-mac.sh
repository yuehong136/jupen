#!/bin/sh
# agent 要往外发字时，右下角弹出来的那张纸：不抢键盘，点得动，三种选择各回各的话。用演示的话，不联网。
# 只给 .github/workflows/mac.yml 用：它会占用键盘和鼠标，别在自己的 Mac 上跑。
# 用法：guard-mac.sh <jupen 程序> <放截图的文件夹>
set -u
[ -n "${CI:-}" ] || { echo '只在用完就扔的机器上跑'; exit 1; }
app=$1 out=$2 bad=0
mkdir -p "$out"
export RUNE_CREDENTIALS=memory
say() { echo "$*" | tee -a "$out/说了什么.txt"; }
must() { case "$2" in $3) say "对：$1" ;; *) say "不对：$1。实际是：$2"; bad=1 ;; esac; }
press() { osascript -e "tell application \"System Events\" to $1" || say "按不了键：$1"; }
# “文本编辑”会自己把句首改成大写，比的时候都按小写。
typed() { osascript -e 'tell application "System Events" to value of text area 1 of scroll area 1 of window 1 of process "TextEdit"' 2>&1 | tr A-Z a-z; }

# 用户正在别处打字。慢的机器上，“文本编辑”第一次打开要好几分钟。
text=$(mktemp -d)/typing.txt
printf 'typing' >"$text"
open -a TextEdit "$text"
for _ in $(seq 60); do case "$(typed)" in typing*) break ;; esac; sleep 5; done
must '“文本编辑”开着' "$(typed)" 'typing*'
press 'key code 125 using command down'

# click <离窗口右边多远> <离底边多远>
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
asks() {
  printf '%s' '{"tool_name":"Bash","tool_use_id":"'"$1"'","cwd":"/","tool_input":{"command":"gh pr create --title \"Speed up the first draft\" --body \"I will finish Linux by Friday, promise.\""}}' >"$out/ask.json"
  "$app" guard --demo <"$out/ask.json" >"$out/答.json" 2>"$out/$1.log" &
  guard=$!
  sleep 8
  screencapture -x "$out/$1.png"
}
answered() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do kill -0 $guard 2>/dev/null || break; sleep 1; done
  kill $guard 2>/dev/null && { say "不对：$1，可是选完没有收起"; bad=1; }
  must "$1" "答：$(cat "$out/答.json")" "$2"
}

asks 发
# 没点过它，打的字和回车都还是原来那个软件的。
press 'keystroke " on"'
press 'key code 36'
press 'keystroke "still here"'
sleep 1
must '没点它，字和回车都落在原来的软件里' "$(typed | tr '\n' '/')" 'typing on/still here*'
kill -0 $guard 2>/dev/null && say '对：没点它，按回车不算“发”' || { say '不对：没点它，按回车就发了'; bad=1; }
click 76 54
answered '点“发”就放行，什么也不说' '答：'

asks 不发
click 114 54
answered '点“不发”就拦下' '*deny*does not want it posted*'

asks 要改
click 400 54
press 'keystroke "drop Friday"'
sleep 1
screencapture -x "$out/打了一句.png"
press 'key code 36'
answered '打一句就让它改，原话带到' '*deny*drop Friday*'
must '说要改什么时，字没漏进原来的软件' "$(typed | tr '\n' '/')" 'typing on/still here*'
case "$(typed)" in *friday*) say '不对：漏进去了'; bad=1 ;; esac
exit $bad
