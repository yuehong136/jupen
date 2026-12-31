// node updates.mjs --build，再 node updates.mjs 更新，node updates.mjs 搬家，node updates.mjs 改名（各一分钟左右，不能同时跑）
// “改名”要一个叫 Zhupi 时编的试验版：target/former/Zhupi-Setup-0.1.0-202601010900.exe，没有就跳过。
//
// 从安装到更新走一遍，用试验版：名字、设置、密钥、安装位置都和正式版分开，不碰正在用的那个。
// 会装上“Jupen 试验版”，弹出它的设置窗口，更新一次，再卸载干净。
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { closeSync, copyFileSync, existsSync, mkdirSync, openSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { publicHex, sealed, theKey } from '../../../scripts/seal.mjs'

const ROOT = resolve(import.meta.dirname, '../../..')
// 临时文件夹给的可能是 DUXIAO~1 这样的短名，换成真名才好比较。
const work = join(realpathSync.native(tmpdir()), `jupen-updates-${process.pid}`)
const part = process.argv[2]
mkdirSync(work, { recursive: true })
let home = join(process.env.LOCALAPPDATA, 'Programs', 'Jupen Trial')
let program = join(home, 'jupen.exe')
const link = join(process.env.APPDATA, 'Microsoft/Windows/Start Menu/Programs/Jupen 试验版.lnk')
const uninstallKey = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\app.jupen.trial'
let bad = 0
const say = (ok, what) => { if (!ok) bad++; console.log(`${ok ? '通过' : '失败'}  ${what}`) }
const until = async (seconds, test) => { for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(100)) if (await test()) return true; return false }
const which = path => existsSync(path) ? ['--version', '--build'].map(ask => spawnSync(path, [ask], { encoding: 'utf8' }).stdout?.trim()).join('-') : '没有'
const running = () => execFileSync('pwsh', ['-NoProfile', '-Command', `@(Get-Process jupen -ErrorAction Ignore | Where-Object Path -eq '${program}').Id -join ','; exit 0`], { encoding: 'utf8' }).trim()
const registered = () => (spawnSync('reg', ['query', uninstallKey, '/v', 'DisplayVersion'], { encoding: 'utf8' }).stdout.match(/REG_SZ\s+(\S+)/) ?? [])[1]
// 用户自己的 PATH，照注册表里的原样。装了多一段，卸了和原来一个字不差。
const userPath = () => (spawnSync('reg', ['query', 'HKCU\\Environment', '/v', 'Path']).stdout?.toString('latin1') ?? '').trim()
const pathBefore = userPath()
const onPath = folder => userPath().toLowerCase().includes(Buffer.from(folder, 'utf8').toString('latin1').toLowerCase())
// 程序的报错都记在一个文件里，没过时一起打印出来。
const log = join(work, 'jupen.log')
const start = (path, args = [], more = {}) => {
  const out = openSync(log, 'a')
  spawn(path, args, { stdio: ['ignore', out, out], env: { ...process.env, ...more } })
  closeSync(out)
}
const shown = () => JSON.parse(execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'window.ps1'), program, '-Shown'], { encoding: 'utf8' })).shown
const closeWindow = () => execFileSync('pwsh', ['-NoProfile', '-Command', `Get-Process jupen -ErrorAction Ignore | Where-Object Path -eq '${program}' | ForEach-Object { [void]$_.CloseMainWindow() }; exit 0`])
const stop = () => execFileSync('pwsh', ['-NoProfile', '-Command', `Get-Process jupen -ErrorAction Ignore | Where-Object Path -eq '${program}' | Stop-Process -Force; exit 0`])

if (existsSync(home)) throw new Error(`${home} 已经在了，先看看是谁的`)
const key = theKey(join(ROOT, 'target', 'trial', 'test.key'))
let feed = {}
const asked = []
// 要等什么发生以后，才把新版给出去。
let gate = null
const server = createServer(async (request, response) => {
  const path = decodeURI(request.url).replace(/^\/(jupen|zhupi)\//, '')
  asked.push(path)
  if (path.endsWith('.exe')) await gate
  const body = feed[path]
  response.writeHead(body ? 200 : 404, { 'content-length': body?.length ?? 0 })
  response.end(body)
})
await new Promise(done => server.listen(18765, '127.0.0.1', done))
const url = `http://127.0.0.1:${server.address().port}/jupen/latest.json`

// 编译慢，和走查分开：先 --build 编好三个版本，走查时直接用。源码改过就要重编。
const setup = release => join(ROOT, 'target', 'trial', `Jupen-Setup-${release}.exe`)
const make = release => {
  const [number, build] = release.split('-')
  const env = { ...process.env, JUPEN_TRIAL: '1', JUPEN_VERSION: number, JUPEN_BUILD: build, JUPEN_UPDATE_URL: url, JUPEN_UPDATE_KEY: publicHex(key), CARGO_TARGET_DIR: join(ROOT, 'target', 'trial') }
  execFileSync('cargo', ['build', '--offline', '-q', '-p', 'jupen'], { cwd: ROOT, env, stdio: ['ignore', 'inherit', 'inherit'] })
  copyFileSync(join(ROOT, 'target', 'trial', 'debug', 'jupen.exe'), setup(release))
}
const newest = folder => Math.max(...readdirSync(folder, { recursive: true, withFileTypes: true }).filter(f => f.isFile()).map(f => statSync(join(f.parentPath, f.name)).mtimeMs))
// 前两个版本号一样，只是重发了一次：这种也要能自动换上。
const releases = ['0.1.0-202601010900', '0.1.0-202601021800', '0.1.1-202601031200'], [old1, reissued, next] = releases
if (process.argv.includes('--build')) {
  releases.forEach(make)
  console.log('三个版本都编好了')
  process.exit()
}
// 排着队等电脑空下来的，编好以后源码又改了也照跑：--as-built。
if (releases.some(release => !existsSync(setup(release)) || !process.argv.includes('--as-built') && statSync(setup(release)).mtimeMs < newest(join(ROOT, 'crates', 'jupen', 'src')))) throw new Error('源码改过，先跑 node updates.mjs --build')
const offer = (release, path, signer = key) => {
  const [version, build] = release.split('-')
  const { text } = sealed({ version, build: Number(build), date: '2026-01-01', notes: ['试一下更新'], files: { 'windows-x86_64': { file: `${release}/jupen.exe`, path } } }, signer)
  feed = { 'latest.json': Buffer.from(text), [`${release}/jupen.exe`]: readFileSync(path) }
}

// 旧版自动更新，换上来的是改了名的新版：要自己搬到新的位置，设置和密钥都带过来，旧的一点不剩。
async function renamed(fresh) {
  const former = join(ROOT, 'target', 'former', 'Zhupi-Setup-0.1.0-202601010900.exe')
  if (!existsSync(former)) return console.log('没有叫 Zhupi 时的试验版，跳过')
  const was = { home: join(process.env.LOCALAPPDATA, 'Programs', 'Zhupi Trial'), settings: join(process.env.APPDATA, 'Zhupi Trial'), data: join(process.env.LOCALAPPDATA, 'Zhupi Trial'), link: join(process.env.APPDATA, 'Microsoft/Windows/Start Menu/Programs/朱批试验版.lnk') }
  const old = join(was.home, 'zhupi.exe'), settings = join(process.env.APPDATA, 'Jupen Trial'), RUN = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run'
  const query = (key, ...more) => spawnSync('reg', ['query', key, ...more]).stdout.toString('latin1').toLowerCase()
  const holds = name => spawnSync('cmdkey', ['/list']).stdout.toString('latin1').split(/\r?\n/).some(line => line.trimEnd().endsWith(`target=${name}`))
  const alive = path => execFileSync('pwsh', ['-NoProfile', '-Command', `@(Get-Process zhupi, jupen -ErrorAction Ignore | Where-Object Path -eq '${path}').Id -join ','; exit 0`], { encoding: 'utf8' }).trim()
  const halt = path => execFileSync('pwsh', ['-NoProfile', '-Command', `Get-Process zhupi, jupen -ErrorAction Ignore | Where-Object Path -eq '${path}' | Stop-Process -Force; exit 0`])
  if ([was.home, was.settings, settings].some(existsSync)) throw new Error('旧的试验版已经在了，先看看是谁的')
  try {
    start(former, ['--quiet'])
    say(await until(20, () => existsSync(old) && existsSync(was.link)), '旧版装好了')
    mkdirSync(was.settings, { recursive: true })
    writeFileSync(join(was.settings, 'terms.txt'), '灰度 = staged rollout\n')
    spawnSync('cmdkey', ['/generic:app.zhupi.trial.openai', '/user:test', '/pass:test'])
    spawnSync('reg', ['add', RUN, '/v', 'app.zhupi.trial', '/d', `"${old}"`, '/f'])
    // 旧版只认它自己的签名开头和网址。
    const { text } = sealed({ version: '0.1.0', build: 202601021800, date: '2026-01-01', notes: ['改名了'], files: { 'windows-x86_64': { file: `${reissued}/jupen.exe`, path: fresh } } }, key, 'zhupi update v1\n')
    feed = { 'latest.json': Buffer.from(text), [`${reissued}/jupen.exe`]: readFileSync(fresh) }
    start(old)
    say(await until(40, () => existsSync(join(was.data, 'update', 'ready.json'))), '旧版在后台备好了改名后的新版')
    halt(old)
    await sleep(500)
    const began = Date.now()
    start(old)
    say(await until(40, () => existsSync(program) && registered() && running()), `换上以后自己搬到了新的位置，从那里打开（${Date.now() - began} 毫秒）`)
    say(await until(20, () => !existsSync(was.home) && !alive(old)), '旧的程序删干净了')
    say(!existsSync(was.link) && !query('HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall').includes('app.zhupi.trial') && existsSync(link), '开始菜单和“已安装的应用”里只剩新的')
    say(await until(10, () => !existsSync(was.settings) && existsSync(join(settings, 'terms.txt'))), '记住的说法带过来了')
    say(holds('app.jupen.trial.openai') && !holds('app.zhupi.trial.openai'), '密钥带过来了，旧的那份删了')
    const starts = await until(10, () => { const all = query(RUN); return all.includes('jupen trial') && !all.includes('zhupi trial') })
    say(starts, '开机启动换成了新的')
    if (existsSync(was.data)) say(false, `旧的下载还在：${readdirSync(was.data, { recursive: true }).join('、')}`)
  } finally {
    halt(old)
    await sleep(500)
    for (const folder of [was.home, was.settings, was.data]) if (existsSync(folder)) rmSync(folder, { recursive: true, force: true })
    if (existsSync(was.link)) rmSync(was.link)
    for (const id of ['app.zhupi.trial', 'app.jupen.trial']) spawnSync('reg', ['delete', RUN, '/v', id, '/f'])
    spawnSync('reg', ['delete', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\app.zhupi.trial', '/f'])
    spawnSync('cmdkey', ['/delete:app.zhupi.trial.openai'])
  }
}

try {
  const [first, second, third] = releases.map(setup)

  let began = Date.now()
  if (part === '改名') await renamed(second)
  else if (part !== '搬家') {
  start(first)
  say(await until(20, () => existsSync(program) && existsSync(link) && registered()), `双击就装好（${Date.now() - began} 毫秒），开始菜单和“已安装的应用”里都有`)
  say(await until(15, running), '装完自己打开')
  say(onPath(home), '在新开的终端里敲 jupen 就找得到')
  // 没存过设置就是第一次打开，先请人落一笔。
  const pressed = JSON.parse(execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'window.ps1'), program, '-Press', '跳过'], { encoding: 'utf8' })).pressed
  say(pressed && await until(5, () => existsSync(join(process.env.APPDATA, 'Jupen Trial', 'settings.json'))), '第一次打开先请人落一笔，跳过以后就不再问')
  const seen = JSON.parse(execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'window.ps1'), program, join(tmpdir(), 'jupen-icon.png')], { encoding: 'utf8' }))
  say(seen.window && seen.icon, '窗口有自己的图标，不是 Windows 默认的')
  say(seen.button && seen.dialog, `点“装在 C 盘”弹出选文件夹的窗口（${seen.title}）`)

  // 别人签的，不能换上。
  offer(reissued, second, theKey(join(work, 'stranger.key')))
  const look = async () => { const n = asked.length; return until(25, () => asked.length > n) }
  say(await look(), '启动后自己去看有没有新版')
  await sleep(1500)
  say(which(program) === old1 && !asked.includes(`${reissued}/jupen.exe`), '别人签的清单不认，也不下载')

  // 真的新版：再开一次程序，它会备好；下次启动自动换上。
  offer(reissued, second)
  stop()
  await sleep(500)
  start(program)
  const update = join(process.env.LOCALAPPDATA, 'Jupen Trial', 'update')
  say(await until(40, () => existsSync(join(update, 'ready.json'))), '新版在后台备好了')
  say(which(program) === old1, '没点之前不动手')
  stop()
  await sleep(500)
  began = Date.now()
  start(program)
  // 只看清单还在不在：它是新版自己启动以后删的，查起来也快，量得准。
  const switched = () => until(20, () => !existsSync(join(update, 'ready.json')))
  say(await switched() && which(program) === reissued, `版本号没变、只是重发，下次启动也自动换上（${Date.now() - began} 毫秒），新版接着运行`)
  say(running(), '换完还开着')
  say(await until(15, () => !existsSync(join(home, 'jupen.replaced.exe')) && !existsSync(join(update, 'ready.json'))), '旧程序和下载的都清理了')

  // 打不开的新版：签名是对的，但程序是坏的。
  const broken = join(work, 'broken.exe')
  writeFileSync(broken, Buffer.concat([readFileSync(third).subarray(0, 4096), Buffer.alloc(4096)]))
  offer(next, broken)
  stop()
  await sleep(500)
  start(program)
  await until(40, () => asked.includes(`${next}/jupen.exe`))
  await sleep(6000)
  say(!existsSync(join(update, 'ready.json')), '打不开的新版不拿出来给人换')
  stop()
  await sleep(500)
  start(program)
  await sleep(4000)
  say(which(program) === reissued && running(), '新版打不开就不换，旧的照常用')

  // 打得开、但一启动就崩的新版：换上以后自己换回来，也不再下它。
  const bad = join(update, 'bad')
  offer(next, third)
  stop()
  await sleep(500)
  start(program)
  await until(40, () => existsSync(join(update, 'ready.json')))
  stop()
  await sleep(500)
  began = Date.now()
  start(program, [], { JUPEN_CRASH: next.split('-')[1] })
  say(await until(30, () => existsSync(bad) && which(program) === reissued && running()), `新版一启动就崩，自己换回旧版接着用（${Date.now() - began} 毫秒）`)
  await sleep(8000)
  say(!existsSync(join(update, 'ready.json')), '崩过的那一版不再下')
  if (existsSync(bad)) rmSync(bad)

  // 没人碰电脑时自己换上。没有密钥，一启动就开着设置窗口：开着不换，关掉了才换，换完也不弹出来。
  offer(next, third)
  stop()
  await sleep(500)
  // 窗口开得慢的机器上，新版别抢在窗口前面备好。
  gate = until(30, shown)
  start(program, [], { JUPEN_AWAY: '1' })
  const ready = await until(40, () => existsSync(join(update, 'ready.json')))
  await sleep(6000)
  say(ready && which(program) === reissued && shown(), '设置窗口开着，不趁人不在换')
  closeWindow()
  began = Date.now()
  say(await switched() && which(program) === next && await until(10, () => registered() === '0.1.1'), `关掉以后自己换上了（${Date.now() - began} 毫秒，要先等电脑两秒没人动），登记的版本号跟着变`)
  await sleep(3000)
  say(running() && !shown(), '换完还开着，没有弹出窗口')
  const state = JSON.parse(execFileSync(program, ['status', '--json'], { encoding: 'utf8' }))
  await sleep(1000)
  say(state.running && state.version === '0.1.1' && state.missing.includes('key') && !shown(), `jupen status 说得出还差什么（${state.missing}），也不弹窗口`)

  // 再打开设置，点开“改了什么”，里面能换回上一版；换回去以后，那一版不再装。
  start(program)
  const press = name => JSON.parse(execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'window.ps1'), program, '-Press', name], { encoding: 'utf8' })).pressed
  const returned = press('改了什么') && press('换回上一版')
  say(returned && await until(20, () => which(program) === reissued && running()), '设置里说了改了什么，点一下换回了上一版')
  await sleep(6000)
  say(which(program) === reissued && !existsSync(join(update, 'ready.json')) && existsSync(bad), '换回来的那一版不再装')
  if (existsSync(bad)) rmSync(bad)

  }

  if (part !== '更新' && part !== '改名') {
  if (!existsSync(program)) { start(first, ['--quiet']); await until(20, () => existsSync(program) && registered()) }
  // 搬到别的文件夹，再搬回来。里面有别人的东西，就自己另建一个文件夹。
  const again = () => spawnSync(second, ['--quiet'], { stdio: 'ignore' }).status === 0
  const moved = join(work, '别的盘', 'Jupen Trial'), old = home
  // 路径里有中文，英文系统的 reg 印不出来。
  const place = () => execFileSync('pwsh', ['-NoProfile', '-Command', `[Console]::OutputEncoding = [Text.Encoding]::UTF8; (Get-ItemProperty '${uninstallKey.replace('HKCU', 'HKCU:')}' -ErrorAction Ignore).InstallLocation; exit 0`], { encoding: 'utf8' }).trim()
  const move = async (to, dest) => {
    stop()
    await sleep(500)
    start(program, ['--move-to', to])
    const from = home
    home = dest
    program = join(home, 'jupen.exe')
    return await until(20, () => existsSync(program) && running() && !existsSync(from)) && place()?.toLowerCase() === home.toLowerCase()
  }
  mkdirSync(join(work, '别的盘'))
  writeFileSync(join(work, '别的盘', '别人的.txt'), '')
  began = Date.now()
  say(await move(join(work, '别的盘'), moved), `搬到别的文件夹（${Date.now() - began} 毫秒），从那里重新打开，旧的删干净了`)
  say(await until(5, () => !onPath(old)) && userPath() !== pathBefore, 'PATH 也跟着换了地方')
  say(again() && !running() && !existsSync(old) && which(program) === reissued, '搬过以后装同一个版本号的新一版，换上了，还在搬去的地方')
  mkdirSync(old)
  say(await move(old, old) && existsSync(join(work, '别的盘', '别人的.txt')), '还能搬回来，别人的文件没动')

  // 用着的时候重新装一次。
  say(again() && !running() && which(program) === reissued, '开着的时候也能重装')

  // 卸载，东西留着；装回来，再全都删掉。放一把假密钥，看它删没删；正式版的那把只看还在不在。
  const settings = join(process.env.APPDATA, 'Jupen Trial')
  // 按名字查时，找不到也会回显名字。所以全列出来再找，只看名字。
  const holds = name => spawnSync('cmdkey', ['/list']).stdout.toString('latin1').split(/\r?\n/).some(line => line.trimEnd().endsWith(`target=${name}`))
  const starts = () => spawnSync('reg', ['query', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run'], { encoding: 'utf8' }).stdout.toLowerCase().includes('jupen trial')
  const theirs = holds('app.jupen.openai')
  const gone = () => !existsSync(home) && !existsSync(link) && !registered()
  const choose = async which => {
    start(program, ['--uninstall'])
    const { pressed } = JSON.parse(execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'window.ps1'), program, '-Press', which], { encoding: 'utf8' }))
    if (!pressed) console.log(`没找到“${which}”这个按钮`)
    return pressed && await until(20, gone)
  }
  spawnSync('cmdkey', ['/generic:app.jupen.trial.openai', '/user:test', '/pass:test'])
  mkdirSync(settings, { recursive: true })
  writeFileSync(join(settings, 'terms.txt'), '灰度 = staged rollout\n')
  start(program)
  await until(15, running)
  spawnSync('reg', ['add', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', '/v', 'app.jupen.trial', '/d', `"${program}"`, '/f'])
  began = Date.now()
  say(await choose('卸载，东西留着') && !starts(), `开着的时候卸载，问过才删（${Date.now() - began} 毫秒），开机启动也撤了`)
  say(userPath() === pathBefore, 'PATH 和装之前一个字不差')
  say(existsSync(join(settings, 'terms.txt')) && holds('app.jupen.trial.openai'), '密钥和记住的说法还在')
  again()
  const wiped = await choose('全都删掉')
  const left = Object.entries({ 程序: !wiped, 设置: existsSync(settings), 密钥: holds('app.jupen.trial.openai'), 下载的新版: existsSync(join(process.env.LOCALAPPDATA, 'Jupen Trial')) }).filter(([, still]) => still).map(([what]) => what)
  say(!left.length, `选“全都删掉”，密钥、设置和记住的说法都没了${left.length ? '。还留着：' + left.join('、') : ''}`)
  say(holds('app.jupen.openai') === theirs, '正式版的密钥没动')
  }
} finally {
  if (existsSync(program)) {
    stop()
    await sleep(500)
    spawnSync(program, ['--uninstall', '--quiet'], { stdio: 'ignore' })
    say(await until(20, () => !existsSync(home) && !existsSync(link) && !registered()), '中途停下，也收拾干净了')
  }
  spawnSync('cmdkey', ['/delete:app.jupen.trial.openai'])
  server.close()
  const said = readFileSync(log, 'utf8')
  console.log(`文件被占着、等了 ${said.split('文件正被占着').length - 1} 次`)
  if (bad) console.log(said)
  for (const folder of [join(process.env.LOCALAPPDATA, 'Jupen Trial'), join(process.env.APPDATA, 'Jupen Trial')]) {
    // 只删试验版自己的文件夹。
    if (existsSync(folder)) { console.log(`清理 ${folder}：${readdirSync(folder).join('、')}`); rmSync(folder, { recursive: true, force: true }) }
  }
  rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 })
}
console.log(bad ? `${bad} 项没过` : '全过')
process.exitCode = bad ? 1 : 0
