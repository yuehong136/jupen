// 只看中文找歧义，再按门槛筛。找得多，但乱标也多，没有用上。用法：
//   node doubts.mjs --name d1 [--prompt doubts] [--effort low] [--split dev]   发请求并打分
//   node doubts.mjs --name d1 --score [--list]                                 只打分
import { appendFileSync, mkdirSync, readFileSync } from 'node:fs'
import { at, args, readJson, readLines, PRICE } from '../lib.mjs'

const o = args({ name: 'd1', prompt: 'doubts', effort: 'low', model: 'gpt-6.2-sol', split: 'dev', cases: 'cases-3.jsonl', concurrency: 12, score: false, list: false, chance: 0, harm: 0, weight: 0 })
const dir = at('results', 'doubts'), file = `${dir}/${o.name}.jsonl`
const cases = readLines(at(o.cases)).filter(c => !o.split || c.split === o.split)
const obj = p => ({ type: 'object', additionalProperties: false, required: Object.keys(p), properties: p })
const s = { type: 'string' }, n = { type: 'integer' }
const schema = obj({ doubts: { type: 'array', items: obj({ source: s, a: s, b: s, do_a: s, do_b: s, chance: n, harm: n }) } })

if (!o.score) {
  mkdirSync(dir, { recursive: true })
  const audiences = readJson(at('../prompts/audiences.json')).v2, instructions = readFileSync(at(`tried/prompts/${o.prompt}.md`), 'utf8').trim()
  const done = new Set(readLines(file).map(r => r.id)), jobs = cases.filter(c => !done.has(c.id)), failed = []
  let usd = 0
  const ask = async c => {
    const t0 = performance.now()
    const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(60000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model: o.model, store: false, max_output_tokens: 8000, reasoning: { effort: o.effort }, instructions, input: `<audience>${audiences[c.audience]}</audience>\n<source>\n${c.zh}\n</source>`, text: { format: { type: 'json_schema', name: 'doubts', strict: true, schema } } }) })
    if (!res.ok) throw new Error(`HTTP ${res.status}`)
    const r = await res.json(), u = r.usage, p = PRICE[o.model], cached = u.input_tokens_details?.cached_tokens ?? 0
    const cost = ((u.input_tokens - cached) * p[0] + cached * p[1] + u.output_tokens * p[2]) / 1e6
    const text = r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('')
    usd += cost
    appendFileSync(file, JSON.stringify({ id: c.id, ms: Math.round(performance.now() - t0), usd: cost, ...JSON.parse(text) }) + '\n')
  }
  await Promise.all(Array.from({ length: o.concurrency }, async () => { while (jobs.length) { const c = jobs.shift(); for (let i = 0; ; i++) try { await ask(c); break } catch (e) { if (i >= 3) { failed.push(`${c.id} ${e.message}`); break } await new Promise(r => setTimeout(r, 1500 * 2 ** i)) } } }))
  console.log(`花费约 ${usd.toFixed(3)} 美元${failed.length ? `，失败 ${failed.length}：${failed.slice(0, 5).join('；')}` : ''}`)
}

const rows = new Map(readLines(file).map(r => [r.id, r])), mine = cases.filter(c => rows.has(c.id))
const touch = (zh, a, b) => { const i = zh.indexOf(a), j = zh.indexOf(b); return i >= 0 && j >= 0 && i < j + b.length && j < i + a.length }
// weight = 可能性 × 后果：不太可能但很要命的，和很可能但没那么要紧的，一样值得问
const pick = (c, chance, harm, weight = 0) => rows.get(c.id).doubts.filter(d => c.zh.includes(d.source) && d.chance >= chance && d.harm >= harm && d.chance * d.harm >= weight).sort((x, y) => y.chance * y.harm - x.chance * x.harm).slice(0, 2)
const pct = (a, b) => `${b ? Math.round(a / b * 100) : 0}%（${a}/${b}）`
const score = (chance, harm, weight) => {
  let gold = 0, found = 0, marks = 0, hit = 0, clean = 0, noisy = 0
  for (const c of mine) {
    const kept = pick(c, chance, harm, weight)
    gold += c.ambiguity.length; marks += kept.length
    found += c.ambiguity.filter(g => kept.some(d => touch(c.zh, g.source, d.source))).length
    hit += kept.filter(d => c.ambiguity.some(g => touch(c.zh, g.source, d.source))).length
    if (!c.ambiguity.length) { clean++; if (kept.length) noisy++ }
  }
  return `找到 ${pct(found, gold)}  标得准 ${pct(hit, marks)}  没歧义却标了 ${pct(noisy, clean)}`
}
const ms = mine.map(c => rows.get(c.id).ms).sort((a, b) => a - b)
console.log(`${o.name}：${mine.length} 条，中位 ${ms[ms.length >> 1]} 毫秒，95% ${ms[Math.floor(ms.length * 0.95)]} 毫秒`)
if (o.chance || o.harm || o.weight) console.log(`可能性 ≥${o.chance}、后果 ≥${o.harm}、乘积 ≥${o.weight}：${score(o.chance, o.harm, o.weight)}`)
else for (const w of [0, 15, 20, 25, 30, 40, 50, 60, 75]) console.log(`乘积 ≥${String(w).padStart(2)}：${score(0, 1, w)}`)
if (o.list) for (const c of mine) {
  const kept = pick(c, o.chance, o.harm, o.weight)
  for (const d of kept) if (!c.ambiguity.some(g => touch(c.zh, g.source, d.source))) console.log(`  多标 ${c.id}「${d.source}」${d.a} / ${d.b}（${d.chance}，${d.harm}）${c.trap ? `｜陷阱：${c.trap}` : ''}`)
  for (const g of c.ambiguity) if (!kept.some(d => touch(c.zh, g.source, d.source))) { const near = rows.get(c.id).doubts.find(d => touch(c.zh, g.source, d.source)); console.log(`  漏标 ${c.id}「${g.source}」${g.readings.join(' / ')}（${g.kind}）${near ? `｜其实列了：${near.chance}，${near.harm}` : ''}`) }
}
