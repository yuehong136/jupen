// 在一台真的 macOS 上，从安装到自动更新走一遍：换了新版，授权还在不在，钥匙串会不会再问密码，新版起不来会不会换回来。
// 只给 .github/workflows/mac.yml 用：它会改系统的授权记录和钥匙串，别在自己的 Mac 上跑。用试验版，和正式版分开。
//
// node scripts/update-mac.mjs <放截图的文件夹>    要先装好 rcodesign
import { execFileSync, spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { homedir, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { bundle } from './mac.mjs'
import { publicHex, sealed, theKey } from './seal.mjs'
import { signMac, theCertificate, knownAs } from './sign.mjs'

if (!process.env.CI) throw new Error('只在用完就扔的机器上跑')
const ROOT = resolve(import.meta.dirname, '..'), ID = 'app.jupen.trial', out = resolve(process.argv[2])
const work = mkdtempSync(join(tmpdir(), 'jupen-update-')), at = name => join(work, name)
const home = join(homedir(), 'Applications', 'Jupen Trial.app'), program = join(home, 'Contents/MacOS/jupen')
const cache = join(homedir(), 'Library/Caches/Jupen Trial')
mkdirSync(out, { recursive: true })
let bad = 0
const said = []
const say = what => { console.log(what); said.push(what); writeFileSync(join(out, '更新.txt'), said.join('\n') + '\n') }
const check = (ok, what) => { if (!ok) bad++; say(`${ok ? '通过' : '失败'}  ${what}`) }
const ask = (command, args, more) => spawnSync(command, args, { encoding: 'utf8', timeout: 30_000, ...more })
const until = async (seconds, test) => { for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(300)) { const got = await test(); if (got) return got } return null }
// 问密码的框是系统的这个进程弹的。
const asking = () => ask('pgrep', ['-x', 'SecurityAgent']).status === 0
const shot = name => ask('screencapture', ['-x', join(out, `${name}.png`)])

const key = theKey(at('update.key')), certificate = theCertificate(at('mac.pem')), feed = {}
const server = createServer((request, response) => {
  const body = feed[decodeURI(request.url).slice(1)]
  response.writeHead(body ? 200 : 404, { 'content-length': body?.length ?? 0 })
  response.end(body)
})
await new Promise(done => server.listen(18765, '127.0.0.1', done))

// 用自己新建的钥匙串，知道密码，后面才锁得上又开得了。
const chain = join(homedir(), 'Library/Keychains/jupen-trial.keychain-db')
for (const words of [['create-keychain', '-p', 'trial', chain], ['set-keychain-settings', chain], ['list-keychains', '-d', 'user', '-s', chain], ['default-keychain', '-d', 'user', '-s', chain], ['unlock-keychain', '-p', 'trial', chain]]) execFileSync('security', words)

const zips = {}
for (const release of ['0.1.0-202601010900', '0.1.1-202601021800', '0.1.2-202601031200']) {
  const [version, build] = release.split('-')
  const env = { ...process.env, JUPEN_TRIAL: '1', JUPEN_VERSION: version, JUPEN_BUILD: build, JUPEN_UPDATE_URL: 'http://127.0.0.1:18765/latest.json', JUPEN_UPDATE_KEY: publicHex(key), CARGO_TARGET_DIR: join(ROOT, 'target', 'trial') }
  execFileSync('cargo', ['build', '--locked', '-q', '-p', 'jupen'], { cwd: ROOT, env, stdio: 'inherit' })
  const zip = at(`${release}.zip`)
  bundle({ program: join(ROOT, 'target/trial/debug/jupen'), build, version, id: ID, name: 'Jupen 试验版' }, zip)
  if (release === '0.1.0-202601010900') copyFileSync(zip, at('adhoc.zip'))
  signMac(zip, certificate)
  zips[version] = { version, build, zip }
}
say('三个版本都编好、签好了')

const offer = ({ version, build, zip }) => {
  const { text } = sealed({ version, build: Number(build), date: '2026-01-01', notes: ['试一下'], notes_en: ['A test'], files: { 'macos-aarch64': { file: `${version}/Jupen.zip`, path: zip } } }, key)
  feed[`${version}/Jupen.zip`] = readFileSync(zip)
  feed['latest.json'] = Buffer.from(text)
}
const install = zip => {
  rmSync(home, { recursive: true, force: true })
  execFileSync('ditto', ['-x', '-k', zip, at('unzipped')])
  mkdirSync(join(homedir(), 'Applications'), { recursive: true })
  execFileSync('mv', [at('unzipped/Jupen.app'), home])
}
const requirement = app => (ask('codesign', ['-d', '-r-', app]).stdout.match(/designated => (.*)/) ?? [])[1]
const open = () => execFileSync('open', [home])
const quit = async () => { ask('pkill', ['-f', 'Jupen Trial.app/Contents/MacOS/jupen']); await sleep(1500) }
const status = () => { try { return JSON.parse(ask(program, ['status', '--json']).stdout) } catch { return {} } }
let last = ''
const settled = async (seconds, test) => {
  const got = await until(seconds, () => { const now = status(); last = JSON.stringify(now); return test(now) && now })
  if (!got) say(`      等了 ${seconds} 秒，最后一次说的是 ${last}`)
  return got
}
const database = '/Library/Application Support/com.apple.TCC/TCC.db'
const sql = words => ask('sudo', ['sqlite3', database, words])
/** 和用户在系统设置里打开开关一样：记下的是“符合这句话的软件”。 */
const allow = app => {
  execFileSync('csreq', [`-r=${requirement(app)}`, '-b', at('csreq')])
  const { stderr } = sql(`INSERT OR REPLACE INTO access (service,client,client_type,auth_value,auth_reason,auth_version,csreq,flags) VALUES ('kTCCServiceAccessibility','${ID}',0,2,3,1,X'${readFileSync(at('csreq')).toString('hex')}',0)`)
  if (stderr) say(`授权没写进去：${stderr.trim()}`)
  ask('sudo', ['pkill', 'tccd'])
  // 真的去点开关时，系统会喊这一声，开着的软件才知道变了。直接改数据库没人喊，替它喊。
  ask('osascript', ['-l', 'JavaScript', '-e', "ObjC.import('Foundation'); $.NSDistributedNotificationCenter.defaultCenter.postNotificationNameObjectUserInfoDeliverImmediately('com.apple.accessibility.api', undefined, undefined, true)"])
}
const allowed = () => sql(`SELECT count(*) FROM access WHERE service='kTCCServiceAccessibility' AND client='${ID}' AND auth_value=2`).stdout.trim()
/** 以这一版的名义往钥匙串里存一把。 */
const keep = (which, secret) => ask(which, ['--take-over'], { input: JSON.stringify([[`${ID}.openai`, 'OpenAI', Buffer.from(secret).toString('hex')]]) }).status

// 一、签名：每一版在系统眼里是不是同一个软件。
install(zips['0.1.1'].zip)
check(ask('codesign', ['--verify', '--deep', '--strict', home]).status === 0, '签名完整')
const one = requirement(home)
check(one === knownAs(certificate, ID), `系统凭这句话认它：${one}`)

// 二、以前那种临时签名：授权过，换成固定签名以后，旧的授权先替用户清掉。没有密钥时先请人接密钥，不问授权，所以都先放一把。
const forget = () => ask('security', ['delete-generic-password', '-s', `${ID}.openai`])
install(at('adhoc.zip'))
keep(program, 'sk-trial-not-a-real-key')
allow(home)
open()
check((await settled(60, now => now.running && 'allowed' in now))?.allowed === true, '临时签名的那一版，允许过')
await quit()
install(zips['0.1.0'].zip)
forget()
check(keep(program, 'sk-trial-not-a-real-key') === 0, '存得进密钥')
open()
const stale = await settled(60, now => now.running && 'allowed' in now)
check(stale?.allowed === false, '签名变了，系统不再认')
check(await until(15, () => allowed() === '0'), '不管用的旧授权自己清掉了，不用用户先移除')
await sleep(3000)
shot('更新-重新请求授权')
// 指路的纸条：系统设置开着时，挨着它。
ask('open', ['x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility'])
await sleep(9000)
shot('更新-指路的纸条')
allow(home)
check(await settled(15, now => now.allowed), '允许以后马上能用')
await sleep(700)
shot('更新-允许了')
ask('pkill', ['-x', 'System Settings'])
await quit()

// 三、自动更新：授权和密钥都跟过去。
offer(zips['0.1.1'])
open()
const before = await settled(60, now => now.key && now.allowed)
check(before?.version === '0.1.0', '旧版开着，密钥和授权都有')
check(await until(60, () => existsSync(join(cache, 'update/ready.json'))), '新版在后台备好了')
check(status().version === '0.1.0', '没点之前不动手')
await quit()
const began = Date.now()
open()
const after = await settled(60, now => now.version === '0.1.1' && 'key' in now)
check(after, `下次启动自动换上（${Date.now() - began} 毫秒）`)
check(after?.allowed === true, '换了新版，授权还在')
check(after?.key === true, '换了新版，密钥读得到，系统没有问密码')
check(await until(20, () => !existsSync(join(homedir(), 'Applications/.jupen.replaced'))), '旧版清理了')
check(!existsSync(join(cache, 'update/landing')), '新版站稳了')
shot('更新-换好以后')
check(!asking(), '系统没有弹框问密码')
await quit()

// 四、新版一启动就崩：换回来，密钥也要回来。
ask('launchctl', ['setenv', 'JUPEN_CRASH', zips['0.1.2'].build])
offer(zips['0.1.2'])
open()
await settled(60, now => now.version === '0.1.1' && 'key' in now)
check(await until(60, () => existsSync(join(cache, 'update/ready.json'))), '会崩的那一版也备好了')
await quit()
open()
const back = await settled(60, now => now.version === '0.1.1' && 'key' in now && existsSync(join(cache, 'update/bad')))
check(back, '新版起不来，自己换回旧版')
check(back?.allowed === true && back?.key === true, '换回来以后，授权和密钥都在')
shot('更新-崩了换回来')
check(!asking(), '换回来也没有弹框问密码')
await quit()
ask('launchctl', ['unsetenv', 'JUPEN_CRASH'])

// 五、没人碰电脑时自己换上，不弹窗口；用户不喜欢，点一下换回上一版。
rmSync(join(cache, 'update/bad'), { force: true })
ask('launchctl', ['setenv', 'JUPEN_AWAY', '1'])
open()
const unseen = await settled(90, now => now.version === '0.1.2' && 'key' in now)
check(unseen, '没人的时候自己换上了')
check(unseen?.allowed === true && unseen?.key === true, '授权和密钥都跟着过来')
check(!asking(), '系统没有弹框问密码')
await sleep(1500)
shot('更新-没人时换上以后')
ask('launchctl', ['unsetenv', 'JUPEN_AWAY'])
open()
const windows = () => Number(ask('osascript', ['-e', `tell application "System Events" to count windows of (first process whose bundle identifier is "${ID}")`]).stdout)
check(await until(15, () => windows() > 0), '开着时再点图标，设置窗口出来了')
await sleep(1500)
shot('更新-改了什么')
// 第一次问时，窗口还没把里面有什么交代给系统，多问几次。
const press = () => ask('osascript', ['-e', `tell application "System Events" to tell (first process whose bundle identifier is "${ID}")
  set seen to ""
  repeat with one in (get entire contents of window 1)
    try
      set seen to seen & (role of one) & "|" & (name of one) & "|" & (description of one) & "; "
      if role of one is "AXButton" and (name of one is "Go back" or description of one is "Go back") then
        perform action "AXPress" of one
        return "pressed"
      end if
    end try
  end repeat
  return seen
end tell`])
let pressed
if (!await until(12, () => (pressed = press()).stdout.startsWith('pressed'))) {
  say(`      按名字没点到，改按位置点：${(pressed.stdout + pressed.stderr).trim().slice(0, 300)}`)
  ask('osascript', ['-l', 'JavaScript', '-e', `ObjC.import('CoreGraphics')
const [x, y] = Application('System Events').processes.whose({ bundleIdentifier: '${ID}' })[0].windows[0].position()
for (const kind of [$.kCGEventMouseMoved, $.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
  $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), kind, $.CGPointMake(x + 473, y + 87), 0))
  delay(0.2)
}`])
}
const returned = await settled(40, now => now.version === '0.1.1' && 'key' in now)
check(returned?.allowed === true && returned?.key === true, '点“换回上一版”，回到了上一版，授权和密钥都在')
await sleep(1500)
shot('更新-换回来了')
await sleep(6000)
check(status().version === '0.1.1' && !existsSync(join(cache, 'update/ready.json')), '换回来的那一版不再装')
await quit()

// 六、一锁屏就换，不用等人走开很久；可是钥匙串也锁着时先不换，免得换完又问密码。
const onLock = () => ask('ioreg', ['-n', 'Root', '-d1', '-a']).stdout.includes('CGSSessionScreenIsLocked')
rmSync(join(cache, 'update/bad'), { force: true })
ask('launchctl', ['setenv', 'JUPEN_AWAY', '3600'])
open()
const waiting = await until(60, () => existsSync(join(cache, 'update/ready.json')) && status().key === true)
await sleep(4000)
check(waiting && status().version === '0.1.1', '屏幕没锁，人也没走开很久，先不换')
ask('security', ['lock-keychain', chain])
ask('osascript', ['-e', 'tell application "System Events" to keystroke "q" using {control down, command down}'])
if (status().version === '0.1.1' && await until(10, onLock)) {
  await sleep(8000)
  check(requirement(home) && ask(program, ['--version']).stdout.includes('0.1.1'), '锁屏了，可钥匙串也锁着，先不换')
  ask('security', ['unlock-keychain', '-p', 'trial', chain])
  const locked = await settled(60, now => now.version === '0.1.2' && 'key' in now)
  check(locked?.allowed === true && locked?.key === true, '钥匙串开了，锁着屏就换上了，授权和密钥都在')
} else say('      没锁上屏，或者前面没换回去，锁屏就换这一项没测')
ask('launchctl', ['unsetenv', 'JUPEN_AWAY'])
await quit()

// 对照：不经过交接，直接换一版来读，系统会问密码。放在最后，这个框收掉了还会再弹。
const stranger = at('stranger')
execFileSync('ditto', ['-x', '-k', zips['0.1.0'].zip, stranger])
const direct = ask(join(stranger, 'Jupen.app/Contents/MacOS/jupen'), ['write', '--json', '你好'], { timeout: 8000 })
say(`对照：没有交接的那一版去读密钥，${direct.error ? '停在那里等用户输密码' : `退出码 ${direct.status}：${direct.stdout.slice(0, 160)}`}`)
shot('更新-对照')

if (bad) for (const log of ['jupen.log']) if (existsSync(join(cache, log))) copyFileSync(join(cache, log), join(out, `更新-${log}`))
forget()
rmSync(home, { recursive: true, force: true })
rmSync(work, { recursive: true, force: true })
server.close()
say(bad ? `${bad} 项没过` : '全过')
process.exit(bad ? 1 : 0)
