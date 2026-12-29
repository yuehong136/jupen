// 走样：拿用户的原话，和对方会读到的比一比，走样了要标出来。
// 用法：node drift.mjs [--set tune|test] [--real m1 --system two-step] [--model gpt-6-luna] [--fix]
//   每个例子有一句对的、一句故意写走样的。--real <results/ 里的文件夹> 再拿以前的真实译文量误报：标出来的都打印，人来看是不是真走样。
//   --fix 把查出来的照软件里那样改一遍，再查一次，看改对了没有。
import { readFileSync } from 'node:fs'
import { args, at, once, readJson, readLines } from './lib.mjs'

const o = args({ set: 'tune', real: '', system: 'two-step', model: '', fix: false })
const back = readFileSync(at('../prompts/back.md'), 'utf8').trim(), drift = readFileSync(at('../prompts/drift.md'), 'utf8').trim()
const text = { type: 'string' }
const schema = { type: 'object', additionalProperties: false, required: ['difference', 'heard', 'matters', 'meant'], properties: { difference: text, heard: text, matters: { type: 'boolean' }, meant: text } }
const systems = [['gpt-6-luna', 'none'], ['gpt-6-luna', 'low'], ['gpt-6.2-sol', 'low']].filter(([model]) => !o.model || model === o.model)

const cases = readJson(at('drift-cases.json')).filter(c => c.set === o.set).flatMap(c => [{ ...c, english: c.good, off: '' }, ...(c.bad ? [{ ...c, english: c.bad }] : [])])
if (o.real) {
  const source = Object.fromEntries(readLines(at(readJson(at('results', o.real, 'run.json')).file)).map(c => [c.id, c]))
  const rows = readLines(at('results', o.real, 'raw.jsonl')), one = rows.some(r => r.system === o.system) ? o.system : rows[0].system
  cases.push(...rows.filter(r => r.system === one).map(r => ({ zh: source[r.id].zh, audience: source[r.id].audience, english: r.english, off: '', real: true })))
}
/** 最多同时 12 个请求。 */
async function each(list, work) {
  const out = []; let next = 0
  await Promise.all(Array.from({ length: 12 }, async () => { while (next < list.length) { const i = next++; out[i] = await work(list[i]) } }))
  return out
}
let usd = 0, last = []
const heard = await each(cases, async c => { const r = await once('gpt-6-luna', 'none', back, `<message>\n${c.english}\n</message>`); usd += r.usd; return r.text })
for (const [model, effort] of systems) {
  const rows = await each(cases.map((c, i) => ({ ...c, heard: heard[i] })), async c => {
    const r = await once(model, effort, drift, `<audience>${c.audience ?? '同事'}</audience>\n<source>\n${c.zh}\n</source>${c.notes ? `\n<notes>\n${c.notes}\n</notes>` : ''}\n<message>\n${c.english}\n</message>\n<heard>\n${c.heard}\n</heard>`, schema)
    usd += r.usd
    return { ...c, ...r, said: r.value.matters && !!r.value.difference, exact: c.heard.split(r.value.heard).length === 2 }
  })
  last = rows
  const [bad, good, real] = [rows.filter(r => r.off), rows.filter(r => !r.off && !r.real), rows.filter(r => r.real)]
  const ms = rows.map(r => r.ms).sort((a, b) => a - b), count = list => `${list.filter(r => r.said).length}/${list.length}`
  console.log(`\n== ${model} ${effort}：走样的查出 ${count(bad)}，对的误报 ${count(good)}${o.real ? `，真实译文标出 ${count(real)}` : ''}；中位 ${ms[ms.length >> 1]} 毫秒，95% ${ms[Math.floor(ms.length * .95)]}；每次 ${(rows.reduce((a, r) => a + r.usd, 0) / rows.length).toFixed(5)} 美元；指得准 ${rows.filter(r => r.said && r.exact).length}/${rows.filter(r => r.said).length}`)
  for (const r of rows) if (r.said !== !!r.off) console.log(`${r.off ? '漏了' : '误报'}${r.real ? '（真实）' : ''} ${r.zh}\n     ${r.english}\n     读到：${r.heard}\n     ${r.off || `${r.value.difference}｜${r.value.heard} → ${r.value.meant}`}`)
}
if (o.fix) {
  const [model, effort] = systems.at(-1), revise = readFileSync(at('../prompts/revise.md'), 'utf8').trim()
  const about = c => `<audience>${c.audience ?? '同事'}</audience>\n<source>\n${c.zh}\n</source>`
  const fixed = await each(last.filter(r => r.off && r.said), async c => {
    const note = `“${c.value.heard}”走样了，对方会误会。我的意思是“${c.value.meant}”，照这个改，别的不动`
    const after = await once(model, effort, revise, `${about(c)}\n<notes>\n${note}\n</notes>\n<english>\n${c.english}\n</english>`)
    const heard = await once('gpt-6-luna', 'none', back, `<message>\n${after.text}\n</message>`)
    const again = await once(model, effort, drift, `${about(c)}\n<notes>\n${note}\n</notes>\n<message>\n${after.text}\n</message>\n<heard>\n${heard.text}\n</heard>`, schema)
    usd += after.usd + heard.usd + again.usd
    return { ...c, after: after.text, ms: after.ms, still: again.value.matters && again.value.difference }
  })
  console.log(`\n== 照着改一遍：改完不再走样的 ${fixed.filter(r => !r.still).length}/${fixed.length}`)
  for (const r of fixed) console.log(`${r.still ? '还不对' : '改好了'} ${r.zh}\n     ${r.english}\n  → ${r.after}${r.still ? `\n     ${r.still}` : ''}`)
}
console.log(`\n共花 ${usd.toFixed(3)} 美元`)
