#!/bin/sh
# 在一台真的 macOS 上，用系统自带的拼音往纸条里打“你好”，看打不打得进去、候选窗有没有被纸条盖住。
# 第三方的输入法装上以后要重新登录才选得了，这里登不出去，测不到。
# 只给 .github/workflows/mac.yml 用：它会换输入法、占用键盘，别在自己的 Mac 上跑。
# 用法：type-mac.sh <jupen 程序> <放截图的文件夹>
set -u
[ -n "${CI:-}" ] || { echo '只在用完就扔的机器上跑'; exit 1; }
app=$1 out=$2 tools=$(mktemp -d) failed=0
mkdir -p "$out"
export RUNE_CREDENTIALS=memory
say() { echo "$*" | tee -a "$out/打字.txt"; }

# 切输入法、列出屏幕上的窗口（从前到后）。系统没有现成的命令。
cat >"$tools/ime.swift" <<'END'
import AppKit
import Carbon
let args = CommandLine.arguments
func text(_ source: TISInputSource, _ key: CFString) -> String {
    guard let value = TISGetInputSourceProperty(source, key) else { return "" }
    return Unmanaged<CFString>.fromOpaque(value).takeUnretainedValue() as String
}
let sources = TISCreateInputSourceList(nil, true).takeRetainedValue() as! [TISInputSource]
func found(_ id: String) -> [TISInputSource] { sources.filter { text($0, kTISPropertyInputSourceID) == id } }
switch args[1] {
case "list":
    for source in sources {
        let on = { (key: CFString) in TISGetInputSourceProperty(source, key).map { CFBooleanGetValue(Unmanaged<CFBoolean>.fromOpaque($0).takeUnretainedValue()) } ?? false }
        print(text(source, kTISPropertyInputSourceID), on(kTISPropertyInputSourceIsEnabled), on(kTISPropertyInputSourceIsSelectCapable), on(kTISPropertyInputSourceIsSelected))
    }
case "enable": for source in found(args[2]) { print("enable", args[2], TISEnableInputSource(source)) }
case "select": for source in found(args[2]) { print("select", args[2], TISSelectInputSource(source)) }
case "now": print(text(TISCopyCurrentKeyboardInputSource().takeRetainedValue(), kTISPropertyInputSourceID))
default:
    for window in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]] {
        let bounds = window["kCGWindowBounds"] as! [String: Any]
        print(window["kCGWindowLayer"]!, window["kCGWindowOwnerName"] ?? "", bounds["X"]!, bounds["Y"]!, bounds["Width"]!, bounds["Height"]!)
    }
}
END
# 对照：苹果自己的输入框。它也打不进去的话，是这台机器的事，和朱批无关。
cat >"$tools/plain.swift" <<'END'
import AppKit
// 加 floating 就和纸条一样：浮在别的软件上面，拿键盘，但不把自己切到最前面。
let floating = CommandLine.arguments.contains("floating")
class Plain: NSObject, NSApplicationDelegate, NSTextViewDelegate {
    let window: NSWindow = floating
        ? NSPanel(contentRect: NSRect(x: 300, y: 100, width: 400, height: 150), styleMask: [.titled, .nonactivatingPanel], backing: .buffered, defer: false)
        : NSWindow(contentRect: NSRect(x: 200, y: 400, width: 500, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
    func applicationDidFinishLaunching(_: Notification) {
        if floating { window.level = NSWindow.Level(rawValue: 19) }
        let view = NSTextView(frame: window.contentView!.bounds)
        view.delegate = self
        window.contentView!.addSubview(view)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(view)
        if !floating { NSApp.activate(ignoringOtherApps: true) }
    }
    func textDidChange(_ note: Notification) {
        print("原文：" + (note.object as! NSTextView).string)
        fflush(stdout)
    }
}
let plain = Plain()
NSApplication.shared.setActivationPolicy(floating ? .accessory : .regular)
NSApp.delegate = plain
NSApp.run()
END
for tool in ime plain; do swiftc -O -suppress-warnings -o "$tools/$tool" "$tools/$tool.swift" || { say "编不了 $tool"; exit 1; }; done
ime="$tools/ime"

# 按键码打 nihao，一个一个来，像人打字。
nihao() { osascript -e 'tell application "System Events"' -e 'repeat with k in {45, 34, 4, 0, 31}' -e 'key code k' -e 'delay 0.15' -e 'end repeat' -e 'end tell' || say '按不了键'; }
key() { osascript -e "tell application \"System Events\" to key code $1 ${2:-}" || say "按不了键：$1"; }
last() { grep -a '^原文：' "$1" | tail -1; }
use() { "$ime" select "$1" >>"$out/输入法.log" 2>&1; sleep 1; [ "$("$ime" now)" = "$1" ]; }

# show <名字>：记下正在打时屏幕上有哪些窗口，从前到后，不算菜单栏和桌面。
show() {
  screencapture -x "$out/$1.png"
  "$ime" windows | awk '$1 > 0 && $1 < 24' >"$out/$1.txt"
}

# plain [floating]：对照。
plain() {
  : >"$out/plain.log"
  "$tools/plain" "$@" >>"$out/plain.log" 2>&1 & plain=$!
  sleep 3; nihao; sleep 1; show "对照$*"; key 49; sleep 1
  say "苹果的输入框 $* $(last "$out/plain.log")"
}

# slip <名字>：开一个朱批，弹两次纸条，各打一遍。第二次是重新露面的。
slip() {
  name=$1 log="$out/$1.log"
  : >"$log"
  "$app" --demo --tray >>"$log" 2>&1 & it=$!
  # 机器忙的时候启动要好几秒，没准备好就按，字会打进后面那个窗口。
  for _ in $(seq 60); do grep -aq '准备好了' "$log" && break; sleep 0.5; done
  say "$name $(grep -ao '启动用了.*' "$log" | head -1)"
  sleep 2
  for time in 1 2; do
    before=$(wc -l <"$log")
    osascript -e 'tell application "System Events" to set frontmost of process "plain" to true'; sleep 1
    key 14 'using option down'; sleep 2
    nihao; sleep 1; show "$name-$time"; key 49; sleep 1; key 36; sleep 3
    wrote=$(tail -n "+$((before + 1))" "$log" | grep -a '^原文：' | tail -1)
    # 候选窗要在，而且排在纸条前面。
    above=$(awk '/jupen/ { print $1 }' "$out/$name-$time.txt" | head -1)
    say "$name 第 $time 次 ${wrote:-什么也没打出来} 最前面的在第 ${above:-？} 层"
    [ "$wrote" = 原文：你好 ] && [ "${above:-0}" -ge 20 ] || failed=1
    key 53; sleep 1
    say "收起后键盘是 $("$ime" now)"
  done
  kill $it; sleep 1
}

sw_vers | tee -a "$out/打字.txt"
"$ime" enable com.apple.inputmethod.SCIM >>"$out/输入法.log" 2>&1
"$ime" enable com.apple.inputmethod.SCIM.ITABC >>"$out/输入法.log" 2>&1
use com.apple.inputmethod.SCIM.ITABC || { say "换不到拼音，现在是 $("$ime" now)"; exit 1; }
plain floating; kill $plain; sleep 1
plain
# 清空，免得纸条把它当成选中的字。
osascript -e 'tell application "System Events"' -e 'keystroke "a" using command down' -e 'key code 51' -e 'end tell'; sleep 1
slip 纸条

# 停在英文键盘时，纸条里也该直接打得出中文；收起以后，键盘还是英文。
abc=com.apple.keylayout.ABC
"$ime" enable $abc >>"$out/输入法.log" 2>&1
use $abc || { say "换不到英文键盘，现在是 $("$ime" now)"; failed=1; }
slip 英文键盘
now=$("$ime" now)
osascript -e 'tell application "System Events" to set frontmost of process "plain" to true'; sleep 1
nihao; sleep 1
say "收起以后键盘是 ${now}，苹果的输入框 $(last "$out/plain.log")"
[ "$now" = $abc ] && last "$out/plain.log" | grep -q nihao || failed=1
kill $plain
exit $failed
