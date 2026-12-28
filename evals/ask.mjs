// 反问：什么时候该问，问得对不对。用法：node ask.mjs [--more m3-test:marks-2]，--more 再用那一轮的译文量乱问的比例，并和那一轮的标注对照
import { readFileSync, writeFileSync } from 'node:fs'
import { args, at, cleanMarks, each, once, readJson, readLines } from './lib.mjs'

const o = args({ more: '', effort: 'low', quiet: false })
const prompt = n => readFileSync(at(`../prompts/${n}.md`), 'utf8').trim(), audiences = readJson(at('../prompts/audiences.json')).v2
const obj = properties => ({ type: 'object', additionalProperties: false, required: Object.keys(properties), properties }), text = { type: 'string' }
const schema = obj({ settled_by: text, question: text, current: text, others: { type: 'array', items: obj({ answer: text, english: text }) } })
const wrap = c => `<audience>${audiences[c.audience]}</audience>\n<source>\n${c.zh}\n</source>`
async function ask(c) {
  const english = c.english ?? (await once('gpt-6.2-sol', 'low', prompt('polish'), `${wrap(c)}\n<draft>\n${(await once('gpt-6.2-sol', 'low', prompt('write'), wrap(c))).text}\n</draft>`)).text
  const r = await once('gpt-6.2-sol', o.effort, prompt('ask'), `${wrap(c)}\n<english>\n${english}\n</english>`, schema), v = r.value
  const asked = !!v.question && !v.settled_by.trim() && v.others.some(x => x.english.trim() && x.english !== english)
  return { ...r, english, asked, v }
}
const brief = s => s.length > 160 ? `${s.slice(0, 160)}…` : s
const show = r => r.asked ? `问：${r.v.question}【${r.v.current}】${r.v.others.map(x => `｜${x.answer} → ${brief(x.english)}`).join('')}` : `不问${r.v.question ? `（本来想问“${r.v.question}”，${r.v.settled_by}）` : ''}`
const cases = readJson(at('ask-cases.json')), rows = await each(cases, 16, ask)
if (!o.quiet) cases.forEach((c, i) => console.log(`\n${rows[i].asked === c.ask ? '✓' : '✗'} ${i + 1}. ${c.zh}（${c.why}）\n   ${rows[i].english}\n   ${show(rows[i])}`))
const n = (want, got) => cases.filter((c, i) => c.ask === want && rows[i].asked === got).length
const ms = rows.map(r => r.ms).sort((a, b) => a - b)
console.log(`\n该问的问了 ${n(true, true)}/${n(true, true) + n(true, false)}，不该问的问了 ${n(false, true)}/${n(false, true) + n(false, false)}；中位 ${ms[ms.length >> 1]} 毫秒，最慢 ${ms.at(-1)}；每次 ${(rows.reduce((a, r) => a + r.usd, 0) / rows.length).toFixed(4)} 美元`)
if (o.more) {
  const [name, system] = o.more.split(':'), all = new Map(readLines(at('cases-3.jsonl')).map(c => [c.id, c]))
  const past = readLines(at(`results/${name}/raw.jsonl`)).filter(r => r.system === system && all.has(r.id)).map(r => ({ ...all.get(r.id), english: r.english, marked: cleanMarks(r, all.get(r.id)).kept.length }))
  const got = await each(past, 16, ask), clean = past.filter(c => !c.ambiguity.length).length
  past.forEach((c, i) => got[i].asked && console.log(`\n${c.ambiguity.length ? '有歧义' : '没歧义'} ${c.id}：${brief(c.zh)}\n   ${brief(c.english)}\n   ${show(got[i])}`))
  const both = past.filter(c => c.ambiguity.length), count = f => both.filter(c => f(c, got[past.indexOf(c)])).length
  console.log(`\n有歧义的 ${both.length} 条：只有朱批标了 ${count((c, g) => c.marked && !g.asked)}，只有反问问了 ${count((c, g) => !c.marked && g.asked)}，两样都有 ${count((c, g) => c.marked && g.asked)}，都没有 ${count((c, g) => !c.marked && !g.asked)}`)
  console.log(`${name}：没歧义的问了 ${past.filter((c, i) => got[i].asked && !c.ambiguity.length).length}/${clean}，有歧义的问了 ${past.filter((c, i) => got[i].asked && c.ambiguity.length).length}/${past.length - clean}`)
}
