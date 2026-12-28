// 口头修改的小检查：照用户说的改一句英文，看改得对不对、有没有动不该动的地方。结果打印出来，人来看。
// 用法：node revise.mjs [--model gpt-6.2-sol]
import { readFileSync } from 'node:fs'
import { at, args, readJson, PRICE } from './lib.mjs'

const o = args({ model: 'gpt-6.2-sol' })
const audiences = readJson(at('../prompts/audiences.json')).v2, instructions = readFileSync(at('../prompts/revise.md'), 'utf8').trim()
let usd = 0
const rows = await Promise.all(readJson(at('revise-cases.json')).map(async c => {
  const t0 = performance.now()
  const input = `<audience>${audiences[c.audience]}</audience>\n<source>\n${c.zh}\n</source>\n<notes>\n${c.note}\n</notes>\n<english>\n${c.english}\n</english>`
  const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(45000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model: o.model, store: false, max_output_tokens: 4000, reasoning: { effort: 'low' }, instructions, input }) })
  if (!res.ok) return { ...c, now: `HTTP ${res.status}`, ms: 0 }
  const r = await res.json(), p = PRICE[o.model]
  usd += (r.usage.input_tokens * p[0] + r.usage.output_tokens * p[2]) / 1e6
  return { ...c, now: r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('').trim(), ms: Math.round(performance.now() - t0) }
}))
for (const r of rows) console.log(`${r.id} 要求：${r.note}\n   原来：${r.english}\n   现在：${r.now}\n   应当：${r.want}`)
const ms = rows.map(r => r.ms).sort((a, b) => a - b)
console.log(`中位 ${ms[ms.length >> 1]} 毫秒，最慢 ${ms.at(-1)} 毫秒，花费约 ${usd.toFixed(3)} 美元`)
