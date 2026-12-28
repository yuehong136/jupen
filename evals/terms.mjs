// 固定译法：该记的记、不该记的不记；记住的真的用上。用法：node terms.mjs
import { readFileSync } from 'node:fs'
import { at, LEARN, readJson, PRICE, toLearn } from './lib.mjs'

const read = f => readFileSync(at(`../prompts/${f}.md`), 'utf8').trim(), model = 'gpt-6.2-sol'
let usd = 0
async function ask(instructions, input, format) {
  const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(45000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model, store: false, max_output_tokens: 4000, reasoning: { effort: 'low' }, instructions, input, ...(format && { text: { format: { type: 'json_schema', name: 'terms', strict: true, schema: format } } }) }) })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const r = await res.json(), p = PRICE[model]
  usd += (r.usage.input_tokens * p[0] + r.usage.output_tokens * p[2]) / 1e6
  return r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('').trim()
}
const { learn, use } = readJson(at('terms-cases.json'))
const learned = await Promise.all(learn.map(async c => {
  const got = Object.fromEntries(JSON.parse(await ask(read('learn'), toLearn(c), LEARN)).terms.map(t => [t.chinese, t.english]))
  const flat = o => JSON.stringify(Object.entries(o).map(([a, b]) => [a, b.toLowerCase()]).sort())
  return { ...c, got, ok: flat(got) === flat(c.want) }
}))
for (const c of learned) console.log(`${c.ok ? '对' : '错'} ${c.note} → ${JSON.stringify(c.got)}${c.ok ? '' : `，应为 ${JSON.stringify(c.want)}`}`)
const used = await Promise.all(use.map(async c => {
  const asked = `<audience>A coworker, in a work chat or email.</audience>\n<source>\n${c.source}\n</source>` + (c.terms.length ? `\n<terms>\n${c.terms.join('\n')}\n</terms>` : ''), tell = f => c.terms.length ? `${read(f)}\n\n${read('terms')}` : read(f)
  return { ...c, english: await ask(tell('polish'), `${asked}\n<draft>\n${await ask(tell('write'), asked)}\n</draft>`) }
}))
for (const c of used) console.log(`${c.source}（${c.terms.join('；') || '没有固定译法'}）\n   ${c.english}`)
console.log(`记得对 ${learned.filter(c => c.ok).length}/${learned.length}，花费约 ${usd.toFixed(3)} 美元`)
