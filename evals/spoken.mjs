// 说出来的话译得怎么样：同一句，加和不加 prompts/spoken.md 各译一遍，并排打印，人来看。
// 用法：node spoken.mjs
import { readFileSync } from 'node:fs'
import { at, readJson, PRICE } from './lib.mjs'

const read = f => readFileSync(at(`../prompts/${f}.md`), 'utf8').trim(), audiences = readJson(at('../prompts/audiences.json')).v2
const model = 'gpt-6.2-sol'
let usd = 0
async function ask(instructions, input) {
  const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(45000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model, store: false, max_output_tokens: 4000, reasoning: { effort: 'low' }, instructions, input }) })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const r = await res.json(), p = PRICE[model]
  usd += (r.usage.input_tokens * p[0] + r.usage.output_tokens * p[2]) / 1e6
  return r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('').trim()
}
async function write(c, extra) {
  const source = `<audience>${audiences[c.audience]}</audience>\n<source>\n${c.zh}\n</source>`, of = f => [read(f), extra].filter(Boolean).join('\n\n')
  const draft = await ask(of('write'), source)
  return ask(of('polish'), `${source}\n<draft>\n${draft}\n</draft>`)
}
const rows = await Promise.all(readJson(at('spoken-cases.json')).map(async c => ({ ...c, plain: await write(c), spoken: await write(c, read('spoken')) })))
for (const r of rows) console.log(`${r.id} ${r.zh}\n   应当：${r.want}\n   不加：${r.plain}\n   加了：${r.spoken}`)
console.log(`花费约 ${usd.toFixed(3)} 美元`)
