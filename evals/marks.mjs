// 标注打分：和样本里事先标好的歧义（ambiguity）对照，算标得准不准、漏没漏、没歧义的句子有没有乱标
// 用法：node marks.mjs --name m1 [--systems one-call,two-step] [--split dev] [--list]
import { existsSync, readFileSync } from 'node:fs'
import { ROOT, args, cleanMarks, readLines } from './lib.mjs'
import { join } from 'node:path'

const o = args({ name: 'm1', systems: '', split: '', list: false })
const dir = join(ROOT, 'results', o.name)
if (!existsSync(`${dir}/raw.jsonl`)) { console.error(`没有 results/${o.name}/raw.jsonl，先跑 run.mjs`); process.exit(1) }
const run = JSON.parse(readFileSync(`${dir}/run.json`, 'utf8'))
const cases = new Map(readLines(join(ROOT, run.file ?? 'cases.jsonl')).map(c => [c.id, c]))
const rows = readLines(`${dir}/raw.jsonl`)
const pct = (a, b) => b ? `${Math.round(a / b * 100)}%（${a}/${b}）` : '没有数据'
// 两段中文在原文里的位置有没有重叠
const touch = (zh, a, b) => { const i = zh.indexOf(a), j = zh.indexOf(b); return i >= 0 && j >= 0 && i < j + b.length && j < i + a.length }

const names = o.systems ? o.systems.split(',') : [...new Set(rows.map(r => r.system))].filter(n => rows.some(r => r.system === n && r.judgments))
for (const n of names) {
  const mine = [...new Map(rows.filter(r => r.system === n && !r.error && cases.get(r.id)?.ambiguity && (!o.split || cases.get(r.id).split === o.split)).map(r => [r.id, r])).values()]
  let marks = 0, hit = 0, gold = 0, found = 0, clean = 0, noisy = 0, dropped = 0
  const other = [], missed = []
  for (const r of mine) {
    const c = cases.get(r.id), { kept, removed } = cleanMarks(r, c)
    dropped += removed; marks += kept.length; gold += c.ambiguity.length
    if (!c.ambiguity.length) { clean++; if (kept.length) noisy++ }
    for (const j of kept) if (c.ambiguity.some(g => touch(c.zh, g.source, j.source))) hit++; else other.push([r.id, j])
    for (const g of c.ambiguity) if (kept.some(j => touch(c.zh, g.source, j.source))) found++; else missed.push([r.id, g])
  }
  console.log(`\n${run.systems[n]?.label ?? n}（${mine.length} 条）\n  标得准：${pct(hit, marks)}\n  没漏掉：${pct(found, gold)}\n  没歧义却标了的句子：${pct(noisy, clean)}\n  被程序过滤掉：${dropped} 处`)
  if (!o.list) continue
  for (const [id, j] of other) console.log(`  多标 ${id}「${j.source}」${j.chosen} → ${j.alternatives.map(a => `${a.meaning}（${a.replacement}）`).join('；')}`)
  for (const [id, g] of missed) console.log(`  漏标 ${id}「${g.source}」${g.readings.join(' / ')}`)
}
