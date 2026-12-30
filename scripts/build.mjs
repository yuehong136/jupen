// 编译正式版。release.mjs 用它；自己发版的人也可以直接调用。
import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { homedir, userInfo } from 'node:os'
import { join, resolve } from 'node:path'

export const ROOT = resolve(import.meta.dirname, '..')
const manifest = readFileSync(join(ROOT, 'Cargo.toml'), 'utf8')
export const VERSION = manifest.match(/^version = "(\d+\.\d+\.\d+)"$/m)[1]
export const REPOSITORY = manifest.match(/^repository = "(https:\/\/github\.com\/[\w.-]+\/[\w.-]+)"$/m)[1]
const PROGRAM = join(ROOT, 'target', 'publish', 'next', process.platform === 'win32' ? 'jupen.exe' : 'jupen')

export const run = (command, args, options) => {
  const { status, error } = spawnSync(command, args, { stdio: 'inherit', ...options })
  if (error || status) throw new Error(`${command} 没成：${error ?? `退出码 ${status}`}`)
}

/** feed：更新清单的网址；key：核对清单用的公钥，64 个十六进制字。两样都有，编出来的程序才会检查更新。 */
export function build({ feed, key, skip = false }) {
  if (!skip) {
    // 程序里会留下源码的路径，把本机的用户名换掉。
    const flags = [[ROOT, 'jupen'], [join(homedir(), '.cargo'), 'cargo'], [homedir(), 'home']].map(([from, to]) => `--remap-path-prefix=${from}=${to}`)
    // 在这里给了，`.cargo/config.toml` 里的就不算数了，要再说一遍。
    if (process.platform === 'win32') flags.push('-Ctarget-feature=+crt-static')
    // 几个系统分开编，编译的时刻要一样，由外面给。
    const at = process.env.JUPEN_BUILD || new Date().toLocaleString('sv')
    const env = { ...process.env, JUPEN_BUILD: at.replace(/\D/g, '').slice(0, 12), CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f') }
    for (const name of ['JUPEN_TRIAL', 'JUPEN_VERSION', 'JUPEN_UPDATE_URL', 'JUPEN_UPDATE_KEY']) delete env[name]
    if (feed && key) Object.assign(env, { JUPEN_UPDATE_URL: feed, JUPEN_UPDATE_KEY: key })
    // C 写的加密库用的是微软的编译器，要另外说一声。
    if (process.platform === 'darwin') env.MACOSX_DEPLOYMENT_TARGET = '15.0'
    if (process.platform === 'win32') env.CL = `${process.env.CL ?? ''} /utf-8 /d1trimfile:${join(homedir(), '.cargo')}\\`.trim()
    const jobs = process.env.JOBS ? ['-j', process.env.JOBS] : []
    // 另用一个文件夹和名字：正在运行的 target/release 换不掉。
    run('cargo', ['build', '--locked', ...jobs, '-p', 'jupen', '--config', 'profile.next.inherits="release"', '--profile', 'next', '--target-dir', join(ROOT, 'target', 'publish')], { cwd: ROOT, env })
  }
  // 刚编好的程序第一次打开，要等安全软件查完，电脑忙的时候会很慢。
  const ask = word => spawnSync(PROGRAM, [word], { encoding: 'utf8', timeout: 60_000 }).stdout?.trim()
  const reported = ask('--version'), at = ask('--build')
  if (reported !== VERSION) throw new Error(`编出来的程序说自己是 ${reported}，不是 ${VERSION}`)
  if (!/^20\d{10}$/.test(at)) throw new Error(`编出来的程序没带编译的时刻：${at}`)
  // CI 上的用户名是公开的，自己电脑上的不能带出去。
  if (!process.env.CI && readFileSync(PROGRAM).includes(userInfo().username)) throw new Error('程序里还有这台电脑的用户名')
  return { program: PROGRAM, build: Number(at) }
}
