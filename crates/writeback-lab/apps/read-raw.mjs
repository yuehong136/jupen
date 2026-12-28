// 在终端里原样记下收到的每个字节，另外在 <输出>.at 里记下收到的时刻。收到文件 <输出>.stop 就退出。
import { existsSync, openSync, writeFileSync, writeSync } from 'node:fs'
const [out, title] = process.argv.slice(2)
process.on('uncaughtException', e => { writeFileSync(out + '.error', e.stack); process.exit(1) })
const times = openSync(out + '.at', 'a')
process.stdout.write(`\x1b]0;${title}\x07`)
console.log('朱批写回测试：终端。下面这行可以选中：\n麻烦你看一下\n')
process.stdin.setRawMode(true)
// 先开好文件：第一次打开会被安全软件拖慢，别等收到文字才开。
const bytes = openSync(out, 'a')
process.stdin.on('data', d => { const at = Date.now(); writeSync(bytes, d); writeSync(times, at + '\n') })
setInterval(() => existsSync(out + '.stop') && process.exit(), 200)
