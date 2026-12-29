// 从 CHANGELOG.md 里取出一版改了什么。发布页要全文，更新提示只要“- ”开头的几条，中英文各一份。
import { readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

export function changes(version) {
  const all = readFileSync(join(resolve(import.meta.dirname, '..'), 'CHANGELOG.md'), 'utf8').replaceAll('\r\n', '\n')
  const section = all.split(/^## /m).find(text => text.startsWith(`${version} `) || text.startsWith(`${version}\n`)) ?? ''
  const [english, chinese] = section.split(/^### 中文$/m).map(text => [...text.matchAll(/^- (.+)$/gm)].map(([, note]) => note))
  if (!english.length || !chinese?.length) throw new Error(`CHANGELOG.md 里 ${version} 这一版要有英文，还要有“### 中文”，下面都写上改了什么`)
  return { notes: chinese, notes_en: english, text: section.split('\n').slice(1).join('\n').trim() + '\n' }
}
