import { readFileSync, existsSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

export const ROOT = dirname(fileURLToPath(import.meta.url))
export const at = (...p) => join(ROOT, ...p)
export const readJson = p => JSON.parse(readFileSync(p, 'utf8'))
export const readLines = p => existsSync(p) ? readFileSync(p, 'utf8').split('\n').filter(l => l.trim()).map(l => JSON.parse(l)) : []
export const hash = (...x) => createHash('sha256').update(JSON.stringify(x)).digest('hex').slice(0, 16)

// 美元 / 每百万 token：[输入, 命中缓存的输入, 输出]，2026-12-25 查自 OpenAI 定价页
export const PRICE = { 'gpt-6.2-sol': [2, 0.1, 10], 'gpt-6.1-terra': [1, 0.05, 5], 'gpt-6-luna': [0.1, 0.01, 0.5], 'gpt-6.3-astra': [8, 0.4, 40] }

// 每个方案怎么写译文、怎么标歧义，见 systems.json：
//   write   写译文用的提示词（prompts/<名字>.md）；input 为 text 时只给中文原文，不说给谁
//   sections 一次请求里分段写，段间用 === 隔开：1 = 译文、标注，2 = 初稿、定稿，3 = 初稿、定稿、标注
//   polish  译文写完后，再发一次请求润色；effort 是思考强度，默认 low
//   marks   inline = 和译文一次写完；separate = 译文写完后，另发一次请求标注（提示词由 annotate 指定）
export const SYSTEMS = JSON.parse(readFileSync(join(ROOT, 'systems.json'), 'utf8'))

export function args(defaults) {
  const o = { ...defaults }
  const a = process.argv.slice(2)
  for (let i = 0; i < a.length; i++) {
    const k = a[i].replace(/^--/, '')
    if (!a[i].startsWith('--') || !(k in defaults)) throw new Error(`不认识的参数：${a[i]}。可用：${Object.keys(defaults).map(x => '--' + x).join(' ')}`)
    if (typeof defaults[k] === 'boolean') o[k] = true
    else {
      const v = a[++i]
      if (v === undefined) throw new Error(`参数 --${k} 后面缺少值`)
      o[k] = typeof defaults[k] === 'number' ? Number(v) : v
      if (typeof defaults[k] === 'number' && !Number.isFinite(o[k])) throw new Error(`参数 --${k} 要填数字`)
    }
  }
  return o
}

// 过滤不合格的标注：中文对不上原文、英文在译文里找不到或不止一处、换上去和原来一样的都丢掉，最多留两处
export function cleanMarks(row, c) {
  const all = row.judgments ?? [], same = s => s.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim(), kept = []
  for (const j of all) {
    const alternatives = j.alternatives.filter(a => a.replacement.trim() && same(a.replacement) !== same(j.span))
    const ok = !j.settled_by?.trim() && !j.same_action && j.source && c.zh.includes(j.source) && j.span && row.english.split(j.span).length === 2 && alternatives.length
    if (ok && kept.length < 2 && !kept.some(k => k.span === j.span)) kept.push({ ...j, alternatives })
  }
  return { kept, removed: all.length - kept.length }
}

// 几个小评测共用：发一次请求，等它写完。schema 有就按它返回 JSON
export async function once(model, effort, instructions, input, schema) {
  const t0 = performance.now()
  for (let n = 0; ; n++) {
    const res = await fetch('https://api.openai.com/v1/responses', { method: 'POST', signal: AbortSignal.timeout(120000), headers: { authorization: `Bearer ${process.env.OPENAI_API_KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model, store: false, max_output_tokens: 8000, reasoning: { effort }, instructions, input, ...(schema && { text: { format: { type: 'json_schema', name: 'answer', strict: true, schema } } }) }) })
    if ((res.status === 429 || res.status >= 500) && n < 4) { await new Promise(r => setTimeout(r, 1500 * 2 ** n)); continue }
    if (!res.ok) throw new Error(`${model} HTTP ${res.status} ${(await res.text()).replace(/sk-[\w*.-]{6,}/g, '***').slice(0, 200)}`)
    const r = await res.json(), p = PRICE[model], text = r.output.flatMap(x => x.content ?? []).map(x => x.text ?? '').join('').trim()
    return { text, value: schema && JSON.parse(text), ms: Math.round(performance.now() - t0), usd: (r.usage.input_tokens * p[0] + r.usage.output_tokens * p[2]) / 1e6 }
  }
}
const str = { type: 'string' }, int = { type: 'integer' }
export const obj = p => ({ type: 'object', additionalProperties: false, required: Object.keys(p), properties: p })
// 用户口头提了要求以后，问一句：有没有要长久记住的。`terms.mjs` 和 `manner.mjs` 都用它，和程序里发的一样。
export const LEARN = obj({
  terms: { type: 'array', items: obj({ chinese: str, english: str }) },
  wish: obj({ text: str, lasting: { type: 'boolean' }, reader: { type: 'string', enum: ['coworker', 'agent', 'client', 'opensource', 'public', 'everyone'] }, same_as: int, overturns: int }),
})
export const toLearn = c => `<audience>${c.reader ?? 'coworker'}</audience>\n<source>\n${c.source}\n</source>\n<english>\n${c.english}\n</english>\n<earlier>\n${(c.earlier ?? []).map((w, i) => `${i + 1}. ${w}`).join('\n')}\n</earlier>\n<notes>\n${c.note}\n</notes>`
// 最多同时跑 width 个
export async function each(list, width, run) {
  const out = [], next = list.entries()
  await Promise.all(Array.from({ length: width }, async () => { for (const [i, x] of next) out[i] = await run(x, i) }))
  return out
}
