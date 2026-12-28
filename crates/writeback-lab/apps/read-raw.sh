# 在 mintty 里原样记下收到的每个字节。收到文件 <输出>.stop 就退出。
PATH=/usr/bin
out=$1
stty raw -echo
# 脚本里放到后台的命令，标准输入会被换成空的，要先另存一份再接回去。
exec 3<&0
: > "$out"
cat <&3 >> "$out" &
reader=$!
while [ ! -e "$out.stop" ]; do sleep 0.2; done
kill $reader
