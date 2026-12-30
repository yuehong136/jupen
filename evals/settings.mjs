// 在设置里说一句，改得对不对、会不会多改。用法：node settings.mjs [tune|test，默认 test] [每句几遍，默认 3]
import { readFileSync } from 'node:fs'
import { at, each, obj, once, readJson } from './lib.mjs'

const part = process.argv[2] ?? 'test', times = Number(process.argv[3] ?? 3), how = readFileSync(at('../prompts/settings.md'), 'utf8').trim()
const { now, [part]: cases } = readJson(at('settings-cases.json')), text = { type: 'string' }
const items = ['language', 'audience', 'hotkey', 'model', 'startup', 'read_chat', 'learn_edits', 'as_you_type', 'term', 'forget_term', 'wish', 'drop_wish', 'forget_recent', 'open']
const shape = obj({ changes: { type: 'array', items: obj({ item: { type: 'string', enum: items }, value: text, more: text }) }, reply: text })
// 说法可以不一样的，只看给谁、有没有那个意思；别的要一模一样。
const same = (want, got) => {
  const [item, rest] = want.split(/=(.*)/s), [value, more = ''] = rest.split('/')
  if (got.item !== item) return false
  if (item === 'wish') return got.more === more && got.value.toLowerCase().includes(value)
  if (item === 'term') return got.value === value && got.more.toLowerCase() === more
  if (item === 'hotkey') return got.value.replaceAll('+', ' ').toLowerCase() === value.toLowerCase()
  return item === 'forget_recent' || got.value === value && (item !== 'as_you_type' || got.more === more)
}
const runs = cases.flatMap(c => Array.from({ length: times }, () => ({ ...c })))
await each(runs, 24, async c => {
  const r = await once('gpt-6.2-sol', 'low', how, `<now>\n${JSON.stringify(now)}\n</now>\n<said>\n${c.said}\n</said>`, shape)
  const got = r.value.changes
  c.missed = c.want.filter(w => !got.some(g => same(w, g)))
  c.extra = got.filter(g => !c.want.some(w => same(w, g)) && !c.may?.includes(g.item))
  Object.assign(c, { got, reply: r.value.reply, ms: r.ms, usd: r.usd })
})
const show = g => `${g.item}=${g.value}${g.more ? `/${g.more}` : ''}`
for (const c of runs) if (c.missed.length || c.extra.length) console.log(`${c.said}\n   漏：${c.missed.join('、') || '无'}  多：${c.extra.map(show).join('、') || '无'}`)
for (const c of runs.filter((c, i) => !c.want.length && i % times === 0)) console.log(`答：${c.said} → ${c.reply}`)
const asks = runs.filter(c => c.want.length), none = runs.filter(c => !c.want.length), ms = runs.map(c => c.ms).sort((a, b) => a - b)
console.log(`\n该改的改对了 ${asks.filter(c => !c.missed.length).length}/${asks.length}，多改了 ${asks.filter(c => c.extra.length).length}/${asks.length}\n不该改的改了 ${none.filter(c => c.extra.length).length}/${none.length}\n用时中位 ${ms[ms.length >> 1]} 毫秒，九成在 ${ms[Math.floor(ms.length * 0.9)]} 毫秒内\n花费约 ${runs.reduce((s, c) => s + c.usd, 0).toFixed(3)} 美元`)
