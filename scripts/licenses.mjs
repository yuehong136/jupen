// 程序里用到的每个开源包，和它们的许可证全文。
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'

const NAMED = /^(third-party-licen[sc]es|licen[sc]e|copying|notice|unlicense|copyright)/i

export function licenses(root) {
  const systems = ['x86_64-pc-windows-msvc', 'aarch64-apple-darwin', 'x86_64-unknown-linux-gnu']
  const args = ['metadata', '--format-version', '1', '--offline', ...systems.flatMap(system => ['--filter-platform', system])]
  const meta = JSON.parse(execFileSync('cargo', args, { cwd: root, maxBuffer: 1 << 28 }))
  const nodes = new Map(meta.resolve.nodes.map(n => [n.id, n]))
  const packages = new Map(meta.packages.map(p => [p.id, p]))
  const seen = new Set()
  const visit = id => {
    if (seen.has(id)) return
    seen.add(id)
    // 只算编进程序里的，测试和编译时用的不算。
    for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some(k => k.kind === null)) visit(dep.pkg)
  }
  visit(meta.packages.find(p => p.name === 'jupen').id)
  const texts = new Map()
  const missing = []
  for (const id of seen) {
    const p = packages.get(id)
    if (!p.source) continue
    // Rune 的许可证放在仓库最上面，往上找几层。
    let folder = dirname(p.manifest_path)
    let found = []
    for (let up = 0; up < (p.source.startsWith('git') ? 4 : 1) && !found.length; up++, folder = dirname(folder))
      if (existsSync(folder)) found = readdirSync(folder, { withFileTypes: true }).filter(f => f.isFile() && NAMED.test(f.name)).map(f => join(folder, f.name))
    if (!found.length) missing.push(`${p.name} ${p.version}（${p.license ?? '没写'}，${p.repository ?? ''}）`)
    for (const file of found) {
      const text = readFileSync(file, 'utf8').replaceAll('\r\n', '\n').trim()
      const users = texts.get(text) ?? []
      users.push(`${p.name} ${p.version}（${p.license ?? '见下'}）`)
      texts.set(text, users)
    }
  }
  const line = '='.repeat(72)
  const each = [...texts].map(([text, users]) => `${line}\n${[...new Set(users)].sort().join('\n')}\n${line}\n\n${text}`)
  const rest = missing.length ? `${line}\n包里没有附许可证全文的，按它声明的许可使用：\n${missing.sort().join('\n')}` : ''
  return { count: seen.size, missing, text: [readFileSync(join(root, 'THIRD_PARTY_NOTICES.md'), 'utf8').trim(), ...each, rest].filter(Boolean).join('\n\n\n') + '\n' }
}
