// node cursor.mjs <Cursor.exe> [截图存到哪]：独立数据目录，打开一个临时文件，靠自动保存核对结果。
// 正式版不开调试接口，所以和记事本一样真按键，只测全选。
import { execFile, spawn } from 'node:child_process'
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { ENGLISH, TEXT, failures, judge, lab, ready, record, settled, sleep, temp, until } from './lib.mjs'
const [exe, shot] = process.argv.slice(2), dir = temp('cursor'), name = `jupen-test-${Date.now()}.md`, file = join(dir, name)
mkdirSync(join(dir, 'User')); writeFileSync(file, TEXT)
writeFileSync(join(dir, 'User/settings.json'), JSON.stringify({ 'files.autoSave': 'afterDelay', 'files.autoSaveDelay': 100, 'workbench.startupEditor': 'none', 'security.workspace.trust.enabled': false, 'telemetry.telemetryLevel': 'off', 'update.mode': 'none' }))
await ready()
const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE
const child = spawn(exe, [`--user-data-dir=${dir}`, `--extensions-dir=${join(dir, 'ext')}`, '--skip-welcome', '--skip-release-notes', '--disable-workspace-trust', '--new-window', file], { stdio: 'ignore', env })
const saved = want => settled(async () => readFileSync(file, 'utf8'), want)
try {
  await until(() => lab('kind', '--title', name), 40000, 'Cursor 窗口'); await sleep(6000)
  if (shot) await lab('photo', '--title', name, '--shot', shot)
  for (const [what, more] of [['只用模拟复制取词', ['--reading', 'copy', '--panel']], ['Alt E，弹出面板再写回', ['--hotkey', '--panel']]]) {
    try { await lab('press', '--key', 'A', '--title', name); await sleep(200); const r = await lab('run', '--title', name, '--english', ENGLISH, ...more); record('Cursor', '编辑区', what, judge(r, await saved(ENGLISH), { selected: TEXT, text: ENGLISH, outcome: r.outcome === 'Pasted' ? 'Pasted' : 'Replaced' }), r) } catch (e) { record('Cursor', '编辑区', what, [e.message]) }
    try { await lab('press', '--key', 'Z', '--title', name); const t = await saved(TEXT); record('Cursor', '编辑区', '撤销一次', t === TEXT ? [] : ['文字：' + JSON.stringify(t)]) } catch (e) { record('Cursor', '编辑区', '撤销一次', [e.message]) }
  }
  if (shot) await lab('photo', '--title', name, '--shot', shot.replace('.bmp', '-after.bmp'))
} catch (e) { record('Cursor', '编辑区', '打开', [e.message]) } finally {
  await new Promise(r => execFile('taskkill', ['/PID', String(child.pid), '/T', '/F'], r)); await sleep(500)
  try { rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 }) } catch { console.log('临时数据没删掉：' + dir) }
}
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
