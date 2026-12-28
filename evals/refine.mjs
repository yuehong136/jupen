// 精修：同一份定稿，几种精修并排，打乱顺序写成盲评表。用法：node refine.mjs --name r2 [--from r1]，结果在 results/<名字>/
// --from 沿用那一轮的定稿，只重跑精修
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { args, at, each, hash, once, readJson } from './lib.mjs'

const o = args({ name: 'r2', from: '' })
const past = o.from && readJson(at('results', o.from, 'raw.json'))
const prompt = n => readFileSync(at(`../prompts/${n}.md`), 'utf8').trim(), audiences = readJson(at('../prompts/audiences.json')).v2
const systems = { 'astra-low': ['gpt-6.3-astra', 'low', 'refine'], 'astra-medium': ['gpt-6.3-astra', 'medium', 'refine'], 'sol-medium': ['gpt-6.2-sol', 'medium', 'refine'] }
const rows = await each(readJson(at('refine-cases.json')), 12, async (c, n) => {
  const asked = `<audience>${audiences[c.audience]}</audience>\n<source>\n${c.zh}\n</source>`
  let now = past && past[n].got.now
  if (!now) {
    const draft = await once('gpt-6.2-sol', 'low', prompt('write'), asked), final = await once('gpt-6.2-sol', 'low', prompt('polish'), `${asked}\n<draft>\n${draft.text}\n</draft>`)
    now = { text: final.text, ms: draft.ms + final.ms, usd: draft.usd + final.usd }
  }
  const got = { now }
  await Promise.all(Object.entries(systems).map(async ([name, [model, effort, p]]) => {
    got[name] = await once(model, effort, prompt(p), `${asked}\n<english>\n${now.text}\n</english>`)
  }))
  return { n, ...c, got }
})
const dir = at('results', o.name); mkdirSync(dir, { recursive: true })
writeFileSync(`${dir}/raw.json`, JSON.stringify(rows, null, 1))
// 顺序由内容的指纹决定，看不出哪个是哪个；写得一模一样的合成一条
const letters = 'ABCDE', key = {}
writeFileSync(`${dir}/sheet.md`, rows.map(r => {
  const texts = [...new Set(Object.values(r.got).map(g => g.text))].sort((a, b) => hash(a, r.n) < hash(b, r.n) ? -1 : 1)
  key[r.n] = Object.fromEntries(texts.map((t, i) => [letters[i], Object.keys(r.got).filter(s => r.got[s].text === t)]))
  return `## ${r.n}（${r.audience}）\n${r.zh}\n\n${texts.map((t, i) => `**${letters[i]}** ${t}`).join('\n\n')}\n`
}).join('\n'))
writeFileSync(`${dir}/key.json`, JSON.stringify(key))
for (const s of ['now', ...Object.keys(systems)]) {
  const ms = rows.map(r => r.got[s].ms).sort((a, b) => a - b), usd = rows.reduce((a, r) => a + r.got[s].usd, 0)
  console.log(`${s}：中位 ${ms[ms.length >> 1]} 毫秒，最慢 ${ms.at(-1)}，每次 ${(usd / rows.length).toFixed(4)} 美元，和定稿一样的 ${rows.filter(r => r.got[s].text === r.got.now.text).length} 条`)
}
