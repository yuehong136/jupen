// node scripts/sign.mjs <Jupen-macos-arm64.zip> <证书.pem>   给 Mac 版签上我们自己的名字，原地换掉这个压缩包
//
// macOS 的授权认签名。GitHub 上编出来的只有临时签名，每一版都不一样，换一次新版，用户就得重新允许一次。
// 用同一张自己做的证书签，每一版在系统眼里就是同一个软件，允许过一次就一直管用。
// 它和苹果发的开发者证书是两回事：第一次打开时，系统照样会提醒用户不认识开发者。
//
// 谁拿到这张证书，谁做的程序就能顶着朱批的授权运行。所以它和更新用的私钥一样，只放在自己的电脑上，不进仓库，也不给 GitHub。
// 要先装好 rcodesign（cargo install apple-codesign --locked），它在哪个系统上都能签。
import { spawnSync } from 'node:child_process'
import { X509Certificate, createHash } from 'node:crypto'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { crc32, deflateRawSync } from 'node:zlib'

const windows = process.platform === 'win32'

function run(command, args, what) {
  const { status, error, stderr } = spawnSync(command, args, { encoding: 'utf8' })
  if (error || status) throw new Error(`${what}没成：${error ?? stderr.trim().split('\n').slice(-3).join('\n')}`)
}

/** 证书和私钥放在同一个文件里。没有就新做一张，三十年有效：换了证书，所有用户都要重新允许一次。 */
export function theCertificate(path) {
  if (!existsSync(path)) {
    mkdirSync(dirname(path), { recursive: true })
    const tmp = mkdtempSync(join(tmpdir(), 'jupen-cert-')), at = name => join(tmp, name)
    try {
      const uses = ['basicConstraints=critical,CA:false', 'keyUsage=critical,digitalSignature', 'extendedKeyUsage=critical,codeSigning']
      writeFileSync(at('conf'), '[req]\ndistinguished_name=name\nprompt=no\n[name]\nCN=Jupen\n')
      run('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-sha256', '-days', '10950', '-config', at('conf'), ...uses.flatMap(use => ['-addext', use]), '-keyout', at('key'), '-out', at('cert')], '做证书')
      writeFileSync(path, readFileSync(at('key'), 'utf8') + readFileSync(at('cert'), 'utf8'), { mode: 0o600, flag: 'wx' })
      chmodSync(path, 0o600)
    } finally {
      rmSync(tmp, { recursive: true, force: true })
    }
    console.log(`新做了一张签名用的证书：${path}。请备份，丢了的话，所有 Mac 用户更新后都要重新允许一次。`)
  }
  return path
}

/** 系统凭这句话认出每一版朱批。自己做的证书没有上一级，所以它就是 root。 */
export function knownAs(certificate, id = 'app.jupen') {
  const root = createHash('sha1').update(new X509Certificate(readFileSync(certificate)).raw).digest('hex')
  return `identifier "${id}" and certificate root = H"${root}"`
}

export function signMac(zip, certificate) {
  const tmp = mkdtempSync(join(tmpdir(), 'jupen-sign-'))
  try {
    // Git 自带的 tar 不认 zip，Windows 和 macOS 系统里的认。
    run(windows ? join(process.env.SystemRoot, 'System32', 'tar.exe') : 'tar', ['-xf', zip, '-C', tmp], '解压')
    const app = join(tmp, 'Jupen.app')
    run(process.env.RCODESIGN || 'rcodesign', ['sign', '--pem-file', certificate, '--timestamp-url', 'none', app], '签名')
    writeFileSync(zip, packed(tmp, 'Jupen.app'))
  } finally {
    rmSync(tmp, { recursive: true, force: true })
  }
}

/** 自己写 zip：Windows 上现成的工具都记不住“这个文件能运行”。 */
function packed(root, top) {
  const names = [`${top}/`, ...readdirSync(join(root, top), { recursive: true, withFileTypes: true }).map(one => join(one.parentPath, one.name).slice(root.length + 1).replaceAll('\\', '/') + (one.isDirectory() ? '/' : ''))].sort()
  const locals = [], central = []
  let at = 0
  for (const name of names) {
    const folder = name.endsWith('/'), body = folder ? Buffer.alloc(0) : readFileSync(join(root, name)), small = folder ? body : deflateRawSync(body, { level: 9 })
    const mode = folder ? 0o40755 : name.includes('/Contents/MacOS/') ? 0o100755 : 0o100644
    // 名字是 UTF-8；时间一律写成 1980 年 1 月 1 日，同样的内容压出来一字不差。
    const shared = Buffer.alloc(26)
    ;[20, 0x800, folder ? 0 : 8, 0, 0x21].forEach((value, index) => shared.writeUInt16LE(value, index * 2))
    shared.writeUInt32LE(crc32(body), 10)
    shared.writeUInt32LE(small.length, 14)
    shared.writeUInt32LE(body.length, 18)
    shared.writeUInt16LE(Buffer.byteLength(name), 22)
    const head = Buffer.concat([Buffer.from('PK\x03\x04', 'latin1'), shared, Buffer.from(name)]), rest = Buffer.alloc(14)
    rest.writeUInt32LE((mode << 16) >>> 0, 6)
    rest.writeUInt32LE(at, 10)
    // “用什么做的”写 Unix，解压时才会照着恢复权限。
    central.push(Buffer.from('PK\x01\x02\x14\x03', 'latin1'), shared, rest, Buffer.from(name))
    locals.push(head, small)
    at += head.length + small.length
  }
  const list = Buffer.concat(central), end = Buffer.alloc(18)
  end.writeUInt16LE(names.length, 4)
  end.writeUInt16LE(names.length, 6)
  end.writeUInt32LE(list.length, 8)
  end.writeUInt32LE(at, 12)
  return Buffer.concat([...locals, list, Buffer.from('PK\x05\x06', 'latin1'), end])
}

if (import.meta.main) {
  const [zip, certificate] = process.argv.slice(2)
  signMac(zip, theCertificate(certificate))
  console.log(`签好了：${knownAs(certificate)}`)
}
