// 把译文打乱顺序、去掉方案名，生成盲评表 results/<名字>/盲评表.html 和 blind.json。
// 哪条译文来自哪个方案只写在 answer-key.json 里，评完之前不要打开它。
import { readFileSync, writeFileSync, existsSync } from 'node:fs'
import { randomBytes, randomInt } from 'node:crypto'
import { at, args, readJson, readLines } from './lib.mjs'

const o = args({ name: 'm0', systems: '', force: false })
const dir = at('results', o.name), run = readJson(`${dir}/run.json`)
if (existsSync(`${dir}/answer-key.json`) && !o.force) { console.error('盲评表已经生成过。重新生成会让已有评分作废，确定要重来就加 --force'); process.exit(1) }
const byId = new Map(readLines(at(run.file ?? 'cases.jsonl')).map(c => [c.id, c]))
const names = o.systems ? o.systems.split(',') : Object.keys(run.systems), got = new Map()
for (const r of readLines(`${dir}/raw.jsonl`)) if (run.stamps[`${r.id}|${r.system}`] === r.stamp) got.set(`${r.id}|${r.system}`, r)

const shuffle = a => { for (let i = a.length - 1; i > 0; i--) { const j = randomInt(i + 1); [a[i], a[j]] = [a[j], a[i]] } return a }
const norm = s => s.replace(/\s+/g, ' ').replace(/[’‘]/g, "'").replace(/[“”]/g, '"').trim()
const key = {}, missing = [], lanes = {}
for (const id of run.cases) {
  const rows = names.map(n => got.get(`${id}|${n}`))
  if (rows.some(r => !r)) { missing.push(id); continue }
  const groups = new Map()
  rows.forEach((r, i) => { const text = r.english || '（模型拒绝翻译，没有给出译文）', k = norm(text); if (!groups.has(k)) groups.set(k, { text, systems: [] }); groups.get(k).systems.push(names[i]) })
  const opts = shuffle([...groups.values()]), c = byId.get(id)
  key[id] = opts.map(g => g.systems)
  ;(lanes[c.scene] ??= []).push({ id, audience: c.audience, situation: c.situation, zh: c.zh, must_keep: c.must_keep, options: opts.map(g => g.text) })
}
// 四个场景轮流出现，只评前 40 条时各场景也是均衡的
const queue = Object.values(lanes).map(shuffle), items = []
while (queue.some(q => q.length)) for (const q of shuffle([...queue])) if (q.length) items.push(q.shift())

const sheet = randomBytes(6).toString('hex')
writeFileSync(`${dir}/answer-key.json`, JSON.stringify({ sheet, systems: Object.fromEntries(names.map(n => [n, run.systems[n]])), scenes: Object.fromEntries(items.map(i => [i.id, byId.get(i.id).scene])), key }, null, 1))
writeFileSync(`${dir}/blind.json`, JSON.stringify({ sheet, items }, null, 1))
const html = readFileSync(at('sheet.html'), 'utf8').replace('/*DATA*/null', () => JSON.stringify({ sheet, items }).replace(/</g, '\\u003c').replace(/\u2028/g, '\\u2028').replace(/\u2029/g, '\\u2029'))
writeFileSync(`${dir}/盲评表.html`, html)
console.log(`盲评表已生成：${items.length} 条${missing.length ? `；缺译文没有放进去的 ${missing.length} 条：${missing.join(' ')}` : ''}\n${dir}/盲评表.html`)
