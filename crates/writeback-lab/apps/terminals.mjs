// node terminals.mjs：Windows Terminal、传统控制台、mintty
import { spawn } from 'node:child_process'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { HERE, failures, lab, ready, record, settled, sleep, temp, until } from './lib.mjs'
const dir = temp('terminal'), reader = join(HERE, 'read-raw.mjs'), only = process.argv[2]
const git = ['E:/apps/Git/usr/bin', 'C:/Program Files/Git/usr/bin'].find(at => existsSync(at)) ?? ''
/** 直接启动时，conhost 会接过我们给的空输入，马上当作读完而退出。让 PowerShell 代为打开，就不会带上输入输出。 */
export const conhost = (args, more = '') => spawn('powershell.exe', ['-NoProfile', '-EncodedCommand', Buffer.from(`Start-Process conhost.exe ${more} -ArgumentList '${args.map(a => `"${a}"`).join(' ').replaceAll("'", "''")}'`, 'utf16le').toString('base64')], { stdio: 'ignore', windowsHide: true })
const list = {
  'Windows Terminal': (out, title) => spawn('wt.exe', ['-w', 'jupen-lab', 'new-tab', '--title', title, '--suppressApplicationTitle', process.execPath, reader, out, title], { stdio: 'ignore' }),
  传统控制台: (out, title) => conhost([process.execPath, reader, out, title]),
  mintty: (out, title) => spawn(join(git, 'mintty.exe'), ['-t', title, '/usr/bin/bash', join(HERE, 'read-raw.sh').replaceAll('\\', '/'), out.replaceAll('\\', '/')], { stdio: 'ignore' }),
}
const LINES = 'First line\n\nSecond line; rm nothing\n', WANT = 'First line Second line; rm nothing'
/** 写一次，等里面的程序收到。收到的早晚只记录，不算对错：这台电脑第一次写文件可能要好几百毫秒。 */
async function write(out, want, ...args) {
  const r = await lab('run', ...args), done = Date.now()
  const got = await settled(async () => readFileSync(out, 'utf8'), want, 10000)
  const at = existsSync(out + '.at') ? Number(readFileSync(out + '.at', 'utf8').trim().split('\n').at(-1)) - done : null
  r.arrived = `程序收到 ${at ?? '没记'}，写进文件不晚于 ${Date.now() - done}（写回结束后的毫秒数，负数是结束前）`
  return [r, got]
}
await ready()
for (const [name, start] of Object.entries(list)) {
  if (only && only !== name) continue
  const out = join(dir, name.replace(/\W/g, '') || 'console'), title = `朱批终端 ${name}`
  if (name === 'mintty' && !existsSync(join(git, 'mintty.exe'))) { console.log('没有 mintty'); continue }
  const born = Date.now(), child = start(out, title)
  let end = '还在运行'; child.on('error', e => { end = e.message }).on('exit', n => { end = `${Date.now() - born} 毫秒后退出，代码 ${n}` })
  try {
    await until(() => existsSync(out) || existsSync(out + '.error'), 20000, name).catch(() => {})
    if (!existsSync(out)) throw Error(`没启动起来。启动命令：${end}；接收程序：${existsSync(out + '.error') ? readFileSync(out + '.error', 'utf8') : existsSync(out + '.at') ? '开始了但没准备好' : '没运行'}`)
    await sleep(500)
    const [r, got] = await write(out, WANT, '--title', title, '--english', LINES, '--panel', '--hotkey')
    record(name, '命令行', '多行英文，没选中文字', [...(got === WANT ? [] : ['收到：' + JSON.stringify(got)]), ...(r.outcome === 'Inserted' ? [] : ['结局：' + r.outcome]), ...(r.kind === 'Terminal' ? [] : ['没认出是终端']), ...(r.same_clipboard ? [] : ['剪贴板变了']), ...(r.back ? [] : ['焦点没回来'])], r)
  } catch (e) { record(name, '命令行', '多行英文，没选中文字', [e.message]) }
  if (name === 'Windows Terminal') try {
    writeFileSync(out, ''); await lab('pick', '--title', title, '--text', '麻烦你看一下'); await sleep(200)
    const [r, got] = await write(out, 'ok', '--title', title, '--english', 'ok', '--panel')
    record(name, '屏幕输出', '选中了屏幕上的文字', [...(r.selected?.trimEnd() === '麻烦你看一下' ? [] : ['读到：' + JSON.stringify(r.selected?.slice(0, 60))]), ...(got === 'ok' ? [] : ['收到：' + JSON.stringify(got)]), ...(r.outcome === 'Inserted' ? [] : ['结局：' + r.outcome])], r)
  } catch (e) { record(name, '屏幕输出', '选中了屏幕上的文字', [e.message]) }
  writeFileSync(out + '.stop', ''); await sleep(700)
}
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
