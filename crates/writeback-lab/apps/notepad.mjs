// node notepad.mjs：在记事本里打开一个临时文件，测完存盘并关掉这个标签页
import { spawn } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { ENGLISH, TEXT, failures, judge, lab, ready, record, settled, sleep, temp, until } from './lib.mjs'
const file = join(temp('notepad'), `jupen-test-${Date.now()}.txt`), title = basename(file); writeFileSync(file, TEXT)
await ready()
spawn('notepad.exe', [file], { stdio: 'ignore' })
await until(() => lab('kind', '--title', title), 20000, '记事本窗口'); await sleep(1200)
const saved = async want => { await lab('press', '--key', 'S', '--title', title); return settled(async () => readFileSync(file, 'utf8'), want) }
for (const [what, more] of [['Alt E，弹出面板再写回', ['--hotkey', '--panel']], ['只用模拟复制取词', ['--reading', 'copy', '--panel']]]) {
  try { await lab('press', '--key', 'A', '--title', title); const r = await lab('run', '--title', title, '--english', ENGLISH, ...more); record('记事本', '编辑区', what, judge(r, await saved(ENGLISH), { selected: TEXT, text: ENGLISH }), r) } catch (e) { record('记事本', '编辑区', what, [e.message]) }
  try { await lab('press', '--key', 'Z', '--title', title); await sleep(200); const t = await saved(TEXT); record('记事本', '编辑区', '撤销一次', t === TEXT ? [] : ['文字：' + JSON.stringify(t)]) } catch (e) { record('记事本', '编辑区', '撤销一次', [e.message]) }
}
await lab('press', '--key', 'W', '--title', title).catch(e => console.log(e.message))
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
