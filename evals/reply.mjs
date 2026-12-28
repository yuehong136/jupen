// 回复：带上对方的话，看代词、称呼和术语对不对。带和不带并排打印，人来看。用法：node reply.mjs
import { readFileSync } from 'node:fs'
import { at, readJson, PRICE } from './lib.mjs'

const read = f => readFileSync(at(`../prompts/${f}`), 'utf8').trim(), model = 'gpt-6.2-sol'
const audience = 'A coworker, in a work chat or email.'
const write = read('write.md'), polish = read('polish.md'), reply = read('reply.md')
let usd = 0
async function ask(instructions, input) {
  const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(45000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model, store: false, max_output_tokens: 4000, reasoning: { effort: 'low' }, instructions, input }) })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const r = await res.json(), p = PRICE[model]
  usd += (r.usage.input_tokens * p[0] + r.usage.output_tokens * p[2]) / 1e6
  return r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('').trim()
}
const tell = (base, theirs) => theirs ? `${base}\n\n${reply}` : base
async function once(c, theirs) {
  const asked = `<audience>${audience}</audience>\n<source>\n${c.source}\n</source>` + (theirs ? `\n<replying_to>\n${theirs}\n</replying_to>` : '')
  const draft = await ask(tell(write, theirs), asked)
  return ask(tell(polish, theirs), `${asked}\n<draft>\n${draft}\n</draft>`)
}
const rows = await Promise.all(readJson(at('reply-cases.json')).map(async c => ({ ...c, bare: await once(c), with: await once(c, c.theirs) })))
for (const r of rows) console.log(`${r.id} 对方：${r.theirs}\n   我：${r.source}\n   不带：${r.bare}\n   带上：${r.with}`)
console.log(`花费约 ${usd.toFixed(3)} 美元`)
