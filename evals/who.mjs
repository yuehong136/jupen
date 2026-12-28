// 说给谁听：猜得准不准，开头说了“跟老板说”的有没有照办。用法：node who.mjs [--model gpt-6-luna] [--write]
import { readFileSync } from 'node:fs'
import { args, at, each, obj, once, readJson } from './lib.mjs'

const o = args({ model: 'gpt-6-luna', effort: 'low', write: false })
const prompt = n => readFileSync(at(`../prompts/${n}.md`), 'utf8').trim(), text = { type: 'string' }, audiences = readJson(at('../prompts/audiences.json')).v2
const schema = obj({ reader: text, about: text, told: { type: 'boolean' } }), KNOWN = prompt('known').split('\n')
const cases = readJson(at('who-cases.json'))
const rows = await each(cases, 16, c => once(o.model, o.effort, prompt('who'), `<usual>${c.usual}</usual>\n<known>\n${[...KNOWN, ...c.known ?? []].join('\n')}\n</known>\n<source>\n${c.zh}\n</source>${c.said ? `\n<said>\n${c.said}\n</said>` : ''}`, schema))
let good = 0
cases.forEach((c, i) => {
  const v = rows[i].value, who = v.reader === c.usual ? '' : v.reader, ok = c.who.includes(who || (c.who.includes(c.usual) ? c.usual : '')) && (!who || v.told === !!c.told); good += ok
  console.log(`${ok ? '✓' : '✗'} ${c.usual}｜${c.zh}${c.said ? `（说：${c.said}）` : ''} → ${v.reader || '没线索'}${v.about ? `（${v.about}）` : ''}${v.told ? '，明说的' : ''}${ok ? '' : `，该是 ${c.who.map(w => w || '没线索').join('/')}`}`)
})
const ms = rows.map(r => r.ms).sort((a, b) => a - b)
console.log(`\n${o.model}：${good}/${cases.length}；中位 ${ms[ms.length >> 1]} 毫秒，九成 ${ms[Math.floor(ms.length * .9)]}；每次 ${(rows.reduce((a, r) => a + r.usd, 0) / rows.length).toFixed(5)} 美元`)
if (o.write) {
  const own = cases.filter(c => c.own), how = n => `${prompt(n)}\n\n${prompt('address')}`
  const said = await each([...own, { zh: '跟王总说过了，他说下周再定' }, { zh: '老板让我们周五前上线' }], 8, async c => { const asked = `<audience>${audiences['同事']}</audience>\n<source>\n${c.zh}\n</source>`, draft = (await once('gpt-6.2-sol', 'low', how('write'), asked)).text; return `${c.zh}\n   ${draft}\n   ${(await once('gpt-6.2-sol', 'low', how('polish'), `${asked}\n<draft>\n${draft}\n</draft>`)).text}` })
  console.log(`\n${said.join('\n')}`)
}
