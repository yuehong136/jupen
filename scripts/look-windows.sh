#!/bin/sh
# 在一台真的 Windows 桌面上走一遍：整套流程、各种意外情况，浏览器里的写回，或者安装、更新和终端。
# 只给 .github/workflows/windows.yml 用：它会占用键盘和剪贴板。自己电脑上单独跑某一项，看 crates/writeback-lab。
# 用法：look-windows.sh slip|browsers|install <放记录和截图的文件夹>
set -u
[ -n "${CI:-}" ] || { echo '只在用完就扔的机器上跑'; exit 1; }
out=$2 failed='' lab=target/debug/writeback-lab.exe apps=crates/writeback-lab/apps
mkdir -p "$out"
# 测试按中文界面核对。
export RUNE_CREDENTIALS=memory JUPEN_LANG=zh-Hans
# try <名字> <命令…>：没过就再来一次，两次都没过才算。记录都留着。
try() {
  name=$1; shift
  for time in 1 2; do
    began=$(date +%s)
    timeout 280 "$@" >"$out/$name-$time.txt" 2>&1; code=$?
    echo "$([ $code = 0 ] && echo 对 || echo 不对)：$name 第 $time 次，$(($(date +%s) - began)) 秒"
    [ $code = 0 ] && return
    tail -5 "$out/$name-$time.txt" | cut -c1-400
  done
  failed="$failed $name"
}
case $1 in
slip)
  # 这台机器没有微软拼音，要打拼音的 type 和 live 不在这里跑。
  for part in write refine read talk reader habit recall around edits speed; do
    try "$part" "$lab" prototype --app target/debug/jupen.exe --part $part --shots "$out"
  done
  for part in 1 2 3; do try "own-$part" "$lab" own --part $part/3; done ;;
browsers)
  for browser in 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe' 'C:\Program Files\Google\Chrome\Application\chrome.exe'; do
    is=$(basename "$(cygpath -u "$browser")" .exe)
    try "$is" node $apps/browser.mjs "$browser"
    try "$is-hints" node $apps/hints.mjs "$browser" 'target\debug\jupen.exe'
    try "$is-suggested" node $apps/suggested.mjs "$browser" 'target\debug\jupen.exe'
    try "$is-blank" node $apps/blank.mjs "$browser"
  done ;;
install)
  # 托盘和设置那一段（tray.ps1）在这种机器上走不完，还得在自己电脑上跑。
  try terminals node $apps/terminals.mjs
  # 要看密钥留没留、删没删，得用系统真的那份。试验版的名字和正式版不一样。
  unset RUNE_CREDENTIALS
  node $apps/updates.mjs --build || { echo '试验版没编成'; exit 1; }
  for part in 更新 搬家; do try "$part" node $apps/updates.mjs $part; done ;;
esac
[ -z "$failed" ] && echo 全过 || { echo "没过的：$failed"; exit 1; }
