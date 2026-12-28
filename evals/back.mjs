// 回读：只看英文，用中文说出对方会读到什么。几个模型并排打印，人来看。用法：node back.mjs
import { readFileSync } from 'node:fs'
import { at, readJson, PRICE } from './lib.mjs'

const instructions = readFileSync(at('../prompts/back.md'), 'utf8').trim(), cases = readJson(at('back-cases.json'))
const systems = [['gpt-6-luna', 'none'], ['gpt-6-luna', 'low'], ['gpt-6.2-sol', 'low']]
async function ask(model, effort, english) {
  const t0 = performance.now()
  const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(45000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model, store: false, max_output_tokens: 4000, reasoning: { effort }, instructions, input: `<message>\n${english}\n</message>` }) })
  if (!res.ok) throw new Error(`${model} ${effort} HTTP ${res.status} ${(await res.text()).slice(0, 200)}`)
  const r = await res.json(), p = PRICE[model]
  return { text: r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('').trim(), ms: Math.round(performance.now() - t0), usd: (r.usage.input_tokens * p[0] + r.usage.output_tokens * p[2]) / 1e6 }
}
const rows = await Promise.all(systems.map(([m, e]) => Promise.all(cases.map(c => ask(m, e, c.english)))))
cases.forEach((c, i) => console.log(`\n${i + 1}. ${c.english}\n   想说：${c.meant}${c.off ? `｜写偏了：${c.off}` : ''}\n${systems.map(([m, e], k) => `   ${m} ${e}：${rows[k][i].text}`).join('\n')}`))
systems.forEach(([m, e], k) => { const ms = rows[k].map(r => r.ms).sort((a, b) => a - b); console.log(`${m} ${e}：中位 ${ms[8]} 毫秒，最慢 ${ms.at(-1)}，每次 ${(rows[k].reduce((a, r) => a + r.usd, 0) / 16).toFixed(5)} 美元`) })
