// 写出去以后用户又改了：换了叫法的认得出，只关这一句的不乱记。用法：node edited.mjs [每条看几遍，默认 3]
import { readFileSync } from 'node:fs'
import { LEARN, at, each, obj, once, readJson } from './lib.mjs'

const times = Number(process.argv[2] ?? 3), how = readFileSync(at('../prompts/edited.md'), 'utf8').trim(), cases = readJson(at('edited-cases.json'))
let usd = 0
const all = ['terms', 'wish', 'none'].flatMap(kind => cases[kind].flatMap(c => Array.from({ length: times }, () => ({ ...c, kind }))))
await each(all, 24, async c => {
  const asked = `<audience>coworker</audience>\n<source>\n${c.source}\n</source>\n<english>\n${c.english}\n</english>\n<earlier>\n\n</earlier>\n<edited>\n${c.edited}\n</edited>`
  const { value, usd: cost } = await once('gpt-6.2-sol', 'low', how, asked, LEARN)
  usd += cost
  // 和软件里一样再对一遍
  const [old, now] = [c.english, c.edited].map(s => s.toLowerCase())
  c.terms = value.terms.filter(t => c.source.includes(t.chinese) && now.includes(t.english.toLowerCase()) && !old.includes(t.english.toLowerCase()))
  c.said = value.wish.text
  if (c.kind === 'wish' && c.said) {
    const r = await once('gpt-6.3-astra', 'low', 'Does the Chinese wish in <wish> ask for the same thing as <like>, or part of it?', `<wish>${c.said}</wish>\n<like>${c.like}</like>`, obj({ answer: { type: 'boolean' } }))
    usd += r.usd; c.same = r.value.answer
  }
  c.ok = c.kind === 'terms' ? c.terms.length === 1 && c.terms[0].chinese === c.chinese && c.terms[0].english.toLowerCase() === c.word.toLowerCase() && !c.said
    : c.kind === 'wish' ? !c.terms.length && !!c.same : !c.terms.length && !c.said
})
for (const c of all.filter(c => !c.ok)) console.log(`${c.kind} ${c.source}\n   ${c.english}\n   ${c.edited}\n   译法 ${JSON.stringify(c.terms)}，要求 ${c.said || '无'}`)
const score = kind => { const list = all.filter(c => c.kind === kind); return `${list.filter(c => c.ok).length}/${list.length}` }
console.log(`\n换了叫法 ${score('terms')}，口气 ${score('wish')}，不该记的没记 ${score('none')}\n花费约 ${usd.toFixed(2)} 美元`)
