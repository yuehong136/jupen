// 调用各个翻译方案，把译文逐条写进 results/<名字>/raw.jsonl。中断后重跑会跳过已完成的。
// 用法：node run.mjs --name m0 --systems ours-sol,plain-sol [--cases cases.jsonl] [--pilot] [--limit 10] [--split dev] [--text-from m0:plain-sol]
// 密钥只从环境变量读取：OPENAI_API_KEY（必需），DEEPL_API_KEY（可选，有就加入对比）。
import { mkdirSync, appendFileSync, readFileSync, writeFileSync } from 'node:fs'
import { at, args, readJson, readLines, hash, PRICE, SYSTEMS } from './lib.mjs'

const o = args({ name: 'm0', pilot: false, limit: 0, systems: '', cases: 'cases.jsonl', split: '', 'text-from': '', concurrency: 6, 'max-usd': 5, 'base-url': 'https://api.openai.com/v1', 'deepl-url': '' })
const KEY = process.env.OPENAI_API_KEY, DEEPL = process.env.DEEPL_API_KEY
const names = (o.systems || 'plain-sol,one-call,two-step').split(',').concat(!o.systems && DEEPL ? ['deepl'] : [])
for (const n of names) if (!SYSTEMS[n]) { console.error(`没有这个方案：${n}`); process.exit(1) }
if (names.some(n => SYSTEMS[n].kind !== 'deepl') && !KEY) { console.error('没有找到环境变量 OPENAI_API_KEY'); process.exit(1) }
if (names.includes('deepl') && !DEEPL) { console.error('没有找到环境变量 DEEPL_API_KEY'); process.exit(1) }

// 名字用加号连起来，就把几份提示词依次拼在一起
const prompt = n => (prompt.memo ??= {})[n] ??= n.split('+').map(f => readFileSync(at(`../prompts/${f}.md`), 'utf8').trim()).join('\n\n')
const audiences = readJson(at('../prompts/audiences.json'))
const obj = properties => ({ type: 'object', additionalProperties: false, required: Object.keys(properties), properties })
const JUDGMENTS = { type: 'array', items: obj({
  source: { type: 'string', description: 'The unclear Chinese words, copied exactly' },
  span: { type: 'string', description: 'Exact substring of the English' },
  chosen: { type: 'string', description: 'The meaning the English has now, in Chinese' },
  effect: { type: 'string', description: 'What the reader would get wrong, in Chinese' },
  alternatives: { type: 'array', items: obj({ meaning: { type: 'string', description: 'In Chinese' }, replacement: { type: 'string', description: 'English that replaces span' } }) },
}) }
const json = (name, schema) => ({ text: { format: { type: 'json_schema', name, strict: true, schema } } })
const base = (model, instructions, input, effort = 'low') => ({ model, store: false, stream: true, max_output_tokens: 8000, reasoning: { effort }, instructions, input })

const source = (sys, c) => sys.input === 'text' ? c.zh : `<audience>${audiences[sys.audiences ?? 'v2'][c.audience]}</audience>\n<source>\n${c.zh}\n</source>`
const writeReq = (sys, c) => ({ ...base(sys.model, prompt(sys.write), source(sys, c), sys.effort), ...(sys.marks === 'inline' && json('rewrite', obj({ english: { type: 'string' }, judgments: JUDGMENTS }))) })
const polishReq = (sys, c, draft) => base(sys.model, prompt(sys.polish), `${source(sys, c)}\n<draft>\n${draft}\n</draft>`)
const MARKS = { plain: obj({ judgments: JUDGMENTS }), copy: obj({ english: { type: 'string' }, judgments: JUDGMENTS }), settle: obj({ judgments: { type: 'array', items: obj({ source: JUDGMENTS.items.properties.source, settled_by: { type: 'string' }, same_action: { type: 'boolean' }, ...JUDGMENTS.items.properties }) } }) }
const markReq = (sys, c, english) => ({ ...base(sys.annotate_model ?? sys.model, prompt(sys.annotate), `<audience>${audiences[sys.audiences ?? 'v2'][c.audience]}</audience>\n<source>\n${c.zh}\n</source>\n<english>\n${english}\n</english>`, sys.annotate_effort), ...json('marks', MARKS[sys.marks_as ?? 'plain']) })

class Fatal extends Error {}
class Retry extends Error { constructor(m, wait) { super(m); this.wait = wait } }
const scrub = s => [KEY, DEEPL].filter(Boolean).reduce((t, k) => t.replaceAll(k, '***'), String(s)).replace(/sk-[\w*.-]{6,}/g, '***').slice(0, 300)

async function check(res) {
  if (res.ok) return
  const body = await res.text()
  let e = {}; try { e = JSON.parse(body).error ?? {} } catch {}
  const msg = scrub(`HTTP ${res.status} ${e.code ?? ''} ${e.message ?? body}`)
  if (e.code === 'insufficient_quota' || [400, 401, 403, 404, 456].includes(res.status)) throw new Fatal(msg)
  throw new Retry(msg, Number(res.headers.get('retry-after')) * 1000 || 0)
}

const CUT = /^={3,}\s*$/m
// 发一次请求，边收边拼；firstText 用来认出“英文开始出现”的那一刻
async function ask(body, firstText) {
  const cuts = []
  const t0 = performance.now()
  const res = await fetch(`${o['base-url']}/responses`, { method: 'POST', signal: AbortSignal.timeout(90000), headers: { authorization: `Bearer ${KEY}`, 'content-type': 'application/json' }, body: JSON.stringify(body) })
  await check(res)
  let text = '', first = 0, final = null, buf = ''
  const dec = new TextDecoder()
  const onEvent = block => {
    const data = block.split('\n').filter(l => l.startsWith('data:')).map(l => l.slice(5).trimStart()).join('\n')
    if (!data || data === '[DONE]') return
    const e = JSON.parse(data)
    if (e.type === 'response.output_text.delta') { text += e.delta; if (!first && firstText.test(text)) first = performance.now() - t0; while (cuts.length < text.split(CUT).length - 1) cuts.push(Math.round(performance.now() - t0)) }
    else if (['response.completed', 'response.incomplete', 'response.failed'].includes(e.type)) final = e.response
    else if (e.type === 'error') throw new Retry(scrub(e.message ?? e.error?.message ?? 'stream error'), 0)
  }
  for await (const chunk of res.body) {
    buf += dec.decode(chunk, { stream: true }).replaceAll('\r\n', '\n')
    let i; while ((i = buf.indexOf('\n\n')) >= 0) { onEvent(buf.slice(0, i)); buf = buf.slice(i + 2) }
  }
  if (buf.trim()) onEvent(buf)
  if (!final) throw new Retry('连接中断，没有收到结束标记', 0)
  if (final.status !== 'completed') throw new Retry(scrub(`状态 ${final.status} ${final.incomplete_details?.reason ?? final.error?.message ?? ''}`), 0)
  const refusal = final.output?.flatMap(x => x.content ?? []).find(x => x.type === 'refusal')
  const u = final.usage ?? {}, cached = u.input_tokens_details?.cached_tokens ?? 0, p = PRICE[body.model]
  const usage = { input: u.input_tokens ?? 0, cached, output: u.output_tokens ?? 0, reasoning: u.output_tokens_details?.reasoning_tokens ?? 0 }
  let value = text.trim()
  if (body.text && !refusal) try { value = JSON.parse(text) } catch { throw new Retry('返回的 JSON 不完整', 0) }
  return { value, cuts, refused: refusal && scrub(refusal.refusal), first: Math.round(first), total: Math.round(performance.now() - t0), model: final.model, usage, usd: ((usage.input - cached) * p[0] + cached * p[1] + usage.output * p[2]) / 1e6 }
}

// --text-from 结果名:方案
const TEXT = o['text-from'] && (([n, s]) => new Map(readLines(at(`results/${n}/raw.jsonl`)).filter(r => r.system === s && !r.error).map(r => [r.id, r.english])))(o['text-from'].split(':'))

// 解析写在译文后面的标注；格式不对就当没有标注，不影响译文
const looseMarks = s => { try { const a = JSON.parse(s.slice(s.indexOf('['), s.lastIndexOf(']') + 1)); return a.filter(j => j.source && j.span && Array.isArray(j.alternatives)) } catch { return null } }

async function openai(sys, c) {
  if (TEXT) { // 只重跑标注：译文用另一轮的结果
    const m = await ask(markReq(sys, c, TEXT.get(c.id)), /\S/)
    return { ms_first: 0, ms_total: 0, model: m.model, usage: m.usage, usd: m.usd, english: TEXT.get(c.id), judgments: m.refused ? [] : m.value.judgments, ms_marks: m.total }
  }
  const inline = sys.marks === 'inline'
  const w = await ask(writeReq(sys, c), inline ? /"english"\s*:\s*"[^"]/ : /\S/)
  const r = { ms_first: w.first, ms_total: w.total, model: w.model, usage: w.usage, usd: w.usd }
  if (w.refused) return { ...r, english: '', refused: w.refused }
  if (sys.sections) {
    const parts = w.value.split(CUT).map(s => s.trim()), twice = sys.sections > 1, english = parts[+twice]
    if (!english) throw new Retry(`只写了 ${parts.length} 段`, 0)
    const marks = sys.sections === 2 ? undefined : looseMarks(parts[1 + twice] ?? '')
    return { ...r, english, ...(twice && { draft: parts[0], ms_draft: w.cuts[0] }), ms_text: w.cuts[+twice] ?? w.total, ...(sys.sections !== 2 && { judgments: marks ?? [], marks_ok: !!marks }) }
  }
  let english = (inline ? w.value.english : w.value).trim()
  if (!english) throw new Retry('译文是空的', 0)
  if (inline) return { ...r, english, judgments: w.value.judgments }
  if (sys.polish) {
    const p = await ask(polishReq(sys, c, english), /\S/)
    Object.assign(r, { draft: english, ms_draft: w.total, ms_final_first: w.total + p.first, ms_total: w.total + p.total, usd: r.usd + p.usd })
    if (!p.refused && p.value) english = p.value
  }
  if (sys.marks !== 'separate') return { ...r, english }
  const m = await ask(markReq(sys, c, english), /\S/)
  return { ...r, english, judgments: m.refused ? [] : m.value.judgments, ms_marks: m.total, usd: r.usd + m.usd, usage_marks: m.usage }
}

async function deepl(_, c) {
  const url = o['deepl-url'] || (DEEPL.endsWith(':fx') ? 'https://api-free.deepl.com/v2' : 'https://api.deepl.com/v2'), t0 = performance.now()
  const res = await fetch(`${url}/translate`, { method: 'POST', signal: AbortSignal.timeout(30000), headers: { authorization: `DeepL-Auth-Key ${DEEPL}`, 'content-type': 'application/json' }, body: JSON.stringify({ text: [c.zh], source_lang: 'ZH', target_lang: 'EN-US' }) })
  await check(res)
  const ms = Math.round(performance.now() - t0)
  return { ms_first: ms, ms_total: ms, model: 'deepl', usd: 0, english: (await res.json()).translations[0].text.trim() }
}

async function call(sys, c) {
  for (let n = 0; ; n++) {
    try { return await (sys.kind === 'deepl' ? deepl : openai)(sys, c) }
    catch (e) {
      if (e instanceof Fatal || n >= 4) throw e
      await new Promise(r => setTimeout(r, e.wait || Math.min(20000, 1000 * 2 ** n) * (0.7 + Math.random() * 0.6)))
    }
  }
}

const dir = at('results', o.name); mkdirSync(dir, { recursive: true })
const file = `${dir}/raw.jsonl`
let cases = readLines(at(o.cases)).filter(c => !!c.pilot === o.pilot && (!o.split || c.split === o.split))
if (o.limit) cases = cases.slice(0, o.limit)
const stamp = (n, c) => { const s = SYSTEMS[n]; return s.kind === 'deepl' ? hash('deepl', c.zh) : hash(writeReq(s, c), s.polish && polishReq(s, c, ''), s.marks === 'separate' && markReq(s, c, '')) }
const done = new Set(readLines(file).map(r => `${r.id}|${r.system}|${r.stamp}`))
const jobs = cases.flatMap(c => names.map(n => ({ c, n, stamp: stamp(n, c) }))).filter(j => !done.has(`${j.c.id}|${j.n}|${j.stamp}`))
console.log(`${cases.length} 条样本，${names.length} 个方案，还要请求 ${jobs.length} 次`)

let usd = 0, ok = 0, stop = '', failed = []
const total = jobs.length, t0 = Date.now()
async function worker() {
  while (jobs.length && !stop) {
    const { c, n, stamp } = jobs.shift()
    try {
      const r = await call(SYSTEMS[n], c)
      usd += r.usd; ok++
      appendFileSync(file, JSON.stringify({ id: c.id, system: n, stamp, at: new Date().toISOString(), ...r }) + '\n')
      if (ok % 30 === 0) console.log(`${ok}/${total}，约 ${usd.toFixed(2)} 美元，${Math.round((Date.now() - t0) / 1000)} 秒`)
      if (usd > o['max-usd']) stop = `已花约 ${usd.toFixed(2)} 美元，超过上限 ${o['max-usd']}`
    } catch (e) {
      failed.push(`${c.id} ${n}：${scrub(e.message)}`)
      if (e instanceof Fatal) stop = scrub(e.message)
    }
  }
}
await Promise.all(Array.from({ length: Math.max(1, o.concurrency) }, worker))
writeFileSync(`${dir}/run.json`, JSON.stringify({ file: o.cases, systems: Object.fromEntries(names.map(n => [n, SYSTEMS[n]])), cases: cases.map(c => c.id), stamps: Object.fromEntries(cases.flatMap(c => names.map(n => [`${c.id}|${n}`, stamp(n, c)]))) }))
console.log(`完成 ${ok} 次，约 ${usd.toFixed(3)} 美元，用时 ${Math.round((Date.now() - t0) / 1000)} 秒`)
if (failed.length) console.log(`失败 ${failed.length} 次：\n${failed.slice(0, 10).join('\n')}`)
if (stop) console.log(`提前停止：${stop}`)
process.exitCode = failed.length || stop ? 1 : 0
