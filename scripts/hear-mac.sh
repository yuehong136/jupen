#!/bin/sh
# 在一台真的 macOS 上，让 Mac 自己念一句中文，再用系统自带的听写去听，看听不听得对。
# 只给 .github/workflows/mac.yml 用：它会改系统的隐私授权，别在自己的 Mac 上跑。
# 用法：hear-mac.sh <jupen 程序> <放结果的文件夹>
set -u
[ -n "${CI:-}" ] || { echo '只在用完就扔的机器上跑'; exit 1; }
program=$1 out=$2 tmp=$(mktemp -d)
mkdir -p "$out"
# 要有写明用途的 Info.plist，系统才让问。
node --input-type=module -e "import { bundle } from './scripts/mac.mjs'; bundle({ program: '$program', build: '1' }, '$tmp/jupen.zip')" >/dev/null
ditto -x -k "$tmp/jupen.zip" "$tmp"
for db in "$HOME/Library/Application Support/com.apple.TCC/TCC.db" '/Library/Application Support/com.apple.TCC/TCC.db'; do
  sudo sqlite3 "$db" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier, flags) VALUES ('kTCCServiceSpeechRecognition', 'app.jupen', 0, 2, 3, 1, 'UNUSED', 0);" 2>&1
done
defaults write com.apple.assistant.support 'Dictation Enabled' -bool true
defaults write com.apple.HIToolbox AppleDictationAutoEnable -int 1
killall tccd assistantd 2>/dev/null

# 婷婷念得最像人。
voice=$(say -v '?' | grep zh_CN | { grep -m1 Tingting || say -v '?' | grep -m1 zh_CN; } | sed 's/  *zh_CN.*//')
echo "念的人：$voice" | tee "$out/听写.txt"
hear() {
  say -v "$voice" -o "$tmp/$1.wav" --data-format=LEI16@24000 "$2"
  : >"$tmp/said"
  # 直接运行的话，系统会去问终端要用途说明，要不到就把我们结束掉。
  open -n -W --stdout "$tmp/said" --stderr "$tmp/said" "$tmp/Jupen.app" --args --hear "$tmp/$1.wav" & it=$!
  for _ in $(seq 40); do kill -0 $it 2>/dev/null || break; sleep 1; done
  { echo "念的：$2"; cat "$tmp/said"; } | tee -a "$out/听写.txt"
  kill $it 2>/dev/null
}
hear 一句 '今天先不上线，等测完再说。'
hear 停顿 '这个需求我看了，[[slnc 2500]] 先别急着动手，[[slnc 2500]] 周三之前给你答复。'
hear 夹英文 '这个 PR 我晚点看，先帮我把 review 的意见改了。'
screencapture -x "$out/听写.png"
grep -q '听到：Ok("今天先不上线' "$out/听写.txt"
