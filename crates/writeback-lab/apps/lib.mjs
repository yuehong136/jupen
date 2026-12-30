import { execFile, spawn } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

export const HERE = import.meta.dirname
export const LAB = resolve(HERE, '../../../target/debug/writeback-lab.exe')
export const EDITORS = resolve(HERE, '../../../target/editors.json')
export const TEXT = '你好，这个需求下周上线，麻烦你看一下。谢谢！'
export const FROM = 3, TO = 18
export const CHOSEN = TEXT.slice(FROM, TO)
export const ENGLISH = 'This ships next week. Could you take a look?'
export const EXPECTED = TEXT.slice(0, FROM) + ENGLISH + TEXT.slice(TO)
export const sleep = ms => new Promise(r => setTimeout(r, ms))
export const temp = name => mkdtempSync(join(tmpdir(), `jupen-${name}-`))

export async function until(check, ms, what) {
  const end = Date.now() + ms
  for (;;) { const got = await Promise.resolve().then(check).catch(() => null); if (got) return got; if (Date.now() > end) throw Error('等不到：' + what); await sleep(100) }
}

/** 等读到的文字变成 want，最多等 ms；等到了再多看一会儿，免得漏掉贴了两遍的情况。返回最后读到的。 */
export async function settled(read, want, ms = 5000) {
  let got; const end = Date.now() + ms
  do { got = await read(); if (got.trim() === want.trim()) { await sleep(300); return read() } await sleep(50) } while (Date.now() < end)
  return got
}

/** 调用测试程序；失败时抛出它说的原因。 */
export async function lab(...args) {
  // 有人动过键盘鼠标，后面的就都不测了，马上让开。别的程序模拟的也算：用户可能正在远程控制这台电脑。
  if (someone) throw Error('有人在用电脑，没有测')
  const got = await call(...args); if (got?.touched?.some(Boolean)) someone = true
  return got
}
let someone = false
const call = (...args) => new Promise((ok, no) => execFile(LAB, args.map(String), { encoding: 'utf8', timeout: args[0] === 'ready' ? 40000 : 20000 }, (e, out, err) => {
  if (e) return no(Error(err.trim() || e.message))
  try { ok(args[0] === 'run' ? JSON.parse(out) : out.trim()) } catch { no(Error(out)) } }))

/** 开窗口之前先编译到最新，再查能不能测；不能就说明原因并退出，一个窗口也不弹。 */
const fresh = () => new Promise((ok, no) => execFile('cargo', ['build', '--offline', '-q', '-p', 'writeback-lab'], { cwd: resolve(HERE, '../../..'), encoding: 'utf8' }, (e, out, err) => e ? no(Error('编译没过，不拿旧程序测。' + err.trim())) : ok()))
export const ready = () => fresh().then(() => lab('ready')).catch(e => { console.log('没有开始：' + e.message); process.exit(2) })

/** 把测试页和它要用的编辑器拼成一个文件，放进 dir，返回网址。没下载过编辑器就先下载，上网走环境变量里的代理。
 *  分成一百多个文件时，安全软件逐个检查，要等半分钟以上。 */
export async function page(dir, name = 'page.html') {
  if (!existsSync(EDITORS)) await new Promise((ok, no) => execFile(process.execPath, ['--use-env-proxy', join(HERE, 'fetch-editors.mjs')], { encoding: 'utf8' }, (e, out, err) => e ? no(Error('编辑器下载失败。' + err.trim())) : ok()))
  const site = 'https://esm.sh', imports = {}
  for (const [path, code] of Object.entries(JSON.parse(readFileSync(EDITORS, 'utf8'))))
    imports[site + path] = 'data:text/javascript;base64,' + Buffer.from(code.replace(/((?:from|import)\s*\(?\s*")([./][^"\s]+)"/g, (_, head, to) => head + new URL(to, site + path).href + '"')).toString('base64')
  const file = join(dir, 'page.html')
  writeFileSync(file, readFileSync(join(HERE, name), 'utf8').replace(/<script/, () => `<script type="importmap">${JSON.stringify({ imports })}</script>\n<script`))
  return pathToFileURL(file).href
}

/** 开一个带调试接口的软件，用独立的数据目录。 */
export async function open(exe, dir, args, pick, env = {}) {
  const child = spawn(exe, args, { stdio: 'ignore', env: { ...process.env, ...env } })
  const port = await until(() => existsSync(join(dir, 'DevToolsActivePort')) && readFileSync(join(dir, 'DevToolsActivePort'), 'utf8').split('\n')[0], 40000, '调试接口')
  const page = await until(async () => (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(pick), 40000, '页面')
  const socket = new WebSocket(page.webSocketDebuggerUrl); await new Promise((ok, no) => { socket.onopen = ok; socket.onerror = no })
  let id = 0; const waiting = new Map()
  socket.onmessage = m => { const d = JSON.parse(m.data); if (d.id) { waiting.get(d.id)?.(d); waiting.delete(d.id) } }
  const call = (method, params = {}) => new Promise((ok, no) => { const n = ++id; waiting.set(n, d => d.error ? no(Error(d.error.message)) : ok(d.result)); socket.send(JSON.stringify({ id: n, method, params })) })
  const run = async expression => { const r = await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text); return r.result.value }
  const key = async (key, code, vk, modifiers = 0, commands) => { for (const type of ['rawKeyDown', 'keyUp']) await call('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, modifiers, ...(type === 'rawKeyDown' && commands ? { commands } : {}) }) }
  return { child, pid: child.pid, call, run, key, close: async () => { await Promise.race([call('Browser.close').catch(() => {}), sleep(1500)]); socket.close(); await sleep(300); if (child.exitCode === null) await new Promise(r => execFile('taskkill', ['/PID', String(child.pid), '/T', '/F'], r)); /* 临时数据一份一百多兆，用完就删 */ try { rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 }) } catch (e) { console.log('临时数据没删掉：' + dir) } } }
}

const rows = []
export function record(app, where, what, bad, r) {
  rows.push({ 软件: app, 位置: where, 场景: what, 结果: bad.length ? (r?.touched?.some(Boolean) ? `✗（期间真人按键或点击 ${r.touched[0]} 次，别的程序 ${r.touched[1]} 次）` : '✗ ') + bad.join('；') : '✓', 取词: r?.how ?? '', ...(r?.arrived ? { 收到: r.arrived } : {}), 取词毫秒: r?.capture_ms ?? '', 读走毫秒: r?.read_ms ?? '', 等安静毫秒: r?.calm_ms ?? '', 共毫秒: r?.took_ms ?? '', 结局: r?.outcome ?? '', 谁读的: r?.served?.join() ?? '', 剪贴板: r?.clipboard ?? '', 拒绝: r?.refused?.join() ?? '' })
  console.log(JSON.stringify(rows.at(-1)))
}
export const failures = () => rows.filter(r => r.结果 !== '✓').length

/** 一次写回应该满足的条件。 */
export function judge(r, text, want = {}) {
  const bad = [], expect = (what, got, need) => got === need || bad.push(`${what}：${JSON.stringify(got)}`)
  expect('选中', r.selected?.trim() ?? null, 'selected' in want ? want.selected : CHOSEN)
  expect('结局', r.outcome, want.outcome ?? 'Replaced')
  expect('文字', text?.trim(), (want.text ?? EXPECTED).trim())
  if (want.outcome?.startsWith('Copied')) expect('英文留在剪贴板上', r.clipboard, 'HoldsText')
  else expect('剪贴板复原', r.same_clipboard, true)
  expect('焦点回到原处', r.back, true)
  return bad
}
