// 更新清单怎么写、怎么签。程序那头照着核对，见 crates/jupen/src/update.rs。
// node scripts/seal.mjs <私钥文件>   说出配对的公钥，编译时要用
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto'
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname } from 'node:path'

const SEAL = 'jupen update v1\n'

/** 私钥放在项目外面。没有就新做一把：丢了它，已经装出去的朱批就再也收不到更新。 */
export function theKey(path) {
  if (!existsSync(path)) {
    mkdirSync(dirname(path), { recursive: true })
    const { privateKey } = generateKeyPairSync('ed25519')
    writeFileSync(path, privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600, flag: 'wx' })
    chmodSync(path, 0o600)
    console.log(`新做了一把签名用的私钥：${path}。请备份，丢了就没法再推送更新。`)
  }
  return createPrivateKey(readFileSync(path))
}

/** 编进程序里的公钥，64 个十六进制字。 */
export const publicHex = key => createPublicKey(key).export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex')

/** `files`：平台 → { file: 相对清单的路径, path: 本机上的文件 } */
export function sealed({ version, build, notes, notes_en, files, date }, key, seal = SEAL) {
  const one = ({ file, path }) => {
    const body = readFileSync(path)
    return { file, size: body.length, sha256: createHash('sha256').update(body).digest('hex') }
  }
  const list = { version, build, date, notes, notes_en, files: Object.fromEntries(Object.entries(files).map(([platform, f]) => [platform, one(f)])) }
  const payload = JSON.stringify(list)
  const signature = sign(null, Buffer.from(seal + payload), key).toString('hex')
  return { list, text: JSON.stringify({ payload, signature }) + '\n' }
}

if (import.meta.main) console.log(publicHex(createPrivateKey(readFileSync(process.argv[2]))))
