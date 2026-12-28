// 读懂对方：译成中文，再标出话里有话的地方。并排打印，人来看。用法：node read.mjs
import { readFileSync } from 'node:fs'
import { at, readJson, PRICE } from './lib.mjs'

const read = f => readFileSync(at(`../prompts/${f}.md`), 'utf8').trim(), model = 'gpt-6.2-sol'
const s = { type: 'string' }, obj = p => ({ type: 'object', additionalProperties: false, required: Object.keys(p), properties: p })
const schema = obj({ notes: { type: 'array', items: obj({ quote: s, outright: { type: 'boolean' }, span: s, means: s }) } })
let usd = 0
async function ask(instructions, input, format) {
  const t0 = performance.now()
  const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(45000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model, store: false, max_output_tokens: 4000, reasoning: { effort: 'low' }, instructions, input, ...(format && { text: { format: { type: 'json_schema', name: 'notes', strict: true, schema: format } } }) }) })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const r = await res.json(), p = PRICE[model]
  usd += (r.usage.input_tokens * p[0] + r.usage.output_tokens * p[2]) / 1e6
  return [r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('').trim(), Math.round(performance.now() - t0)]
}
const rows = await Promise.all(readJson(at('read-cases.json')).map(async c => {
  const [zh, a] = await ask(read('read'), `<message>\n${c.text}\n</message>`)
  const [notes, b] = await ask(read('subtext'), `<message>\n${c.text}\n</message>\n<chinese>\n${zh}\n</chinese>`, schema)
  return { ...c, zh, a, b, notes: JSON.parse(notes).notes.map(n => ({ ...n, ok: !n.outright && zh.split(n.span).length === 2 })) }
}))
for (const r of rows) console.log(`${r.id} ${r.text}\n   ${r.zh}\n   应当：${r.hidden || '没有'}\n   标了：${r.notes.map(n => `「${n.span}」${n.means}${n.ok ? '' : `（丢掉：${n.outright ? '已说明' : '对不上'}）`}`).join('；') || '没有'}`)
const mid = k => rows.map(r => r[k]).sort((x, y) => x - y)[rows.length >> 1]
console.log(`译文中位 ${mid('a')} 毫秒，标注中位 ${mid('b')} 毫秒，花费约 ${usd.toFixed(3)} 美元`)
