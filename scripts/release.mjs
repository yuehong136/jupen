// node scripts/release.mjs pack [--no-build]      编译这个系统的正式版，放进 dist/
// node scripts/release.mjs seal [--key 私钥文件] [--mac 证书文件]   dist/ 里的都齐了，写更新清单、校验和、许可证
//
// 打了 v 开头的标签后，.github/workflows/release.yml 在三个系统上各跑一次 pack，再在一处 seal。
// 分成两步，是为了编译时用不到私钥：几百个第三方包的编译脚本，都读得到环境变量。
//
// 给了公钥（JUPEN_UPDATE_KEY）编出来的朱批，会自己从 Releases 更新；seal 要用配对的私钥，从 --key 或者 JUPEN_SIGNING_KEY（PEM 原文）来。
// 都不给也能编，只是不检查更新。--mac 给 Mac 版签上固定的名字，更新后不用重新授权，见 sign.mjs。改了什么从 CHANGELOG.md 里这一版取：
// 中英文都放上发布页；更新提示跟着界面的语言，只用“- ”开头的条目。
import { createHash, createPrivateKey } from 'node:crypto'
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { REPOSITORY, ROOT, VERSION, build } from './build.mjs'
import { licenses } from './licenses.mjs'
import { bundle } from './mac.mjs'
import { publicHex, sealed, theKey } from './seal.mjs'
import { knownAs, signMac, theCertificate } from './sign.mjs'

const [task, ...args] = process.argv.slice(2), OUT = join(ROOT, 'dist')
/** 每个系统的叫什么，在清单里又叫什么。 */
const NAMES = {
  win32: ['Jupen-Setup.exe', 'windows-x86_64'],
  darwin: ['Jupen-macos-arm64.zip', 'macos-aarch64'],
  linux: ['jupen-linux-x86_64', 'linux-x86_64'],
}

function pack() {
  const [name] = NAMES[process.platform], out = join(OUT, name)
  const made = build({ feed: `${REPOSITORY}/releases/latest/download/latest.json`, key: process.env.JUPEN_UPDATE_KEY, skip: args.includes('--no-build') })
  mkdirSync(OUT, { recursive: true })
  rmSync(out, { force: true })
  if (process.platform === 'darwin') bundle(made, out)
  else copyFileSync(made.program, out)
  if (process.platform === 'linux') chmodSync(out, 0o755)
  writeFileSync(join(OUT, 'build.txt'), `${made.build}\n`)
  console.log(`${VERSION}（${made.build}）：dist/${name}，${process.env.JUPEN_UPDATE_KEY ? '会自动更新' : '没给公钥，不检查更新'}`)
}

function seal() {
  const at = args.indexOf('--key')
  const key = at >= 0 ? theKey(args[at + 1]) : process.env.JUPEN_SIGNING_KEY ? createPrivateKey(process.env.JUPEN_SIGNING_KEY) : null
  // 后面还要运行 cargo，它用不着。
  delete process.env.JUPEN_SIGNING_KEY
  const section = readFileSync(join(ROOT, 'CHANGELOG.md'), 'utf8').replaceAll('\r\n', '\n').split(/^## /m).find(text => text.startsWith(`${VERSION} `) || text.startsWith(`${VERSION}\n`))
  const [english, chinese] = (section ?? '').split(/^### 中文$/m).map(text => [...text.matchAll(/^- (.+)$/gm)].map(([, note]) => note))
  if (!english.length || !chinese?.length) throw new Error(`CHANGELOG.md 里 ${VERSION} 这一版要有英文，还要有“### 中文”，下面都写上改了什么`)
  const here = Object.values(NAMES).filter(([name]) => existsSync(join(OUT, name)))
  if (!here.length || (process.env.CI && here.length < 3)) throw new Error(`dist/ 里只有 ${here.map(([name]) => name).join('、') || '空的'}，没齐`)
  const [mac] = NAMES.darwin, own = args.indexOf('--mac')
  if (own >= 0) {
    const certificate = theCertificate(args[own + 1])
    signMac(join(OUT, mac), certificate)
    console.log(`Mac 版签好了：${knownAs(certificate)}`)
  }
  const files = here.map(([name]) => name)
  writeFileSync(join(OUT, 'licenses.txt'), licenses(ROOT).text)
  files.push('licenses.txt')
  if (key) {
    const known = process.env.JUPEN_UPDATE_KEY
    if (known && known !== publicHex(key)) throw new Error('私钥和编进程序里的公钥不是一对，装好的朱批会不认这次更新')
    const build = Number(readFileSync(join(OUT, 'build.txt'), 'utf8'))
    const list = Object.fromEntries(here.map(([file, platform]) => [platform, { file, path: join(OUT, file) }]))
    writeFileSync(join(OUT, 'latest.json'), sealed({ version: VERSION, build, notes: chinese, notes_en: english, date: new Date().toLocaleDateString('sv'), files: list }, key).text)
    files.push('latest.json')
  }
  const sums = files.map(file => `${createHash('sha256').update(readFileSync(join(OUT, file))).digest('hex')}  ${file}`).join('\n') + '\n'
  writeFileSync(join(OUT, 'SHA256SUMS'), sums)
  writeFileSync(join(OUT, 'notes.md'), section.split('\n').slice(1).join('\n').trim() + '\n')
  console.log(sums)
}

if (task === 'pack') pack()
else if (task === 'seal') seal()
else throw new Error('要写做什么：pack 或 seal')
