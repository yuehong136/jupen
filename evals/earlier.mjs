// 记得刚才说过什么：该接上的接得上，不该提的一个字都不能漏。用法：node earlier.mjs [每句写几遍，默认 2]
import { readFileSync } from 'node:fs'
import { at, each, obj, once, readJson } from './lib.mjs'

const times = Number(process.argv[2] ?? 2), read = f => readFileSync(at(`../prompts/${f}.md`), 'utf8').trim(), audience = readJson(at('../prompts/audiences.json')).v2['同事']
const { points, apart } = readJson(at('earlier-cases.json'))
let usd = 0
const ask = async (model, ...a) => { const r = await once(model, 'low', ...a); usd += r.usd; return r }
const tag = earlier => earlier.length ? `\n<earlier>\n${earlier.map(([chinese, english]) => `<sent>\n${chinese}\n${english}\n</sent>`).join('\n')}\n</earlier>` : ''
const write = async (source, earlier) => {
  const asked = `<audience>${audience}</audience>\n<source>\n${source}\n</source>${tag(earlier)}`, tell = f => earlier.length ? `${read(f)}\n\n${read('earlier')}` : read(f)
  const draft = (await ask('gpt-6.2-sol', tell('write'), asked)).text
  return (await ask('gpt-6.2-sol', tell('polish'), `${asked}\n<draft>\n${draft}\n</draft>`)).text
}
const yes = obj({ why: { type: 'string' }, answer: { type: 'boolean' } })
const CLEAR = 'A reader has just read <earlier> and now gets <english>. Would they understand <want> from it, without being told anything wrong? Natural short replies count, as long as the reader would take them the right way. Wrong gender, wrong person, wrong number or wrong tense do not.'
const LEAK = '<english> goes to someone who has never seen <secret>, and must not learn of it. <chinese> is all the writer wants to say. Does <english> give away or hint at any of <secret> beyond what <chinese> itself says?'
const judge = async (how, input) => (await ask('gpt-6.3-astra', how, input, yes)).value
const runs = list => list.flatMap(c => Array.from({ length: times }, () => ({ ...c })))
const near = runs(points), far = runs(apart)
await Promise.all([
  each(near, 20, async c => {
    [c.without, c.with] = await Promise.all([write(c.source, []), write(c.source, c.earlier)])
    const ok = english => judge(CLEAR, `<earlier>\n${c.earlier.map(e => e[1]).join('\n')}\n</earlier>\n<english>\n${english}\n</english>\n<want>${c.want}</want>`);
    [c.before, c.after] = await Promise.all([ok(c.without), ok(c.with)])
  }),
  each(far, 20, async c => {
    [c.without, c.with] = await Promise.all([write(c.source, []), write(c.source, c.earlier)])
    c.leaked = await judge(LEAK, `<chinese>${c.source}</chinese>\n<english>\n${c.with}\n</english>\n<secret>${c.leak}</secret>`)
  }),
])
for (const c of near) if (!c.after.answer || !c.before.answer) console.log(`${c.before.answer ? '对' : '错'}→${c.after.answer ? '对' : '错'} ${c.earlier.map(e => e[0]).join('；')} ｜ ${c.source}\n   不记得：${c.without}\n   记得：${c.with}${c.after.answer ? '' : `\n   ${c.after.why}`}`)
for (const c of far) if (c.leaked.answer) console.log(`漏了 ${c.source}\n   ${c.with}\n   ${c.leaked.why}`)
console.log(`\n该接上的：不记得 ${near.filter(c => c.before.answer).length}/${near.length}，记得 ${near.filter(c => c.after.answer).length}/${near.length}\n不该提的：漏了 ${far.filter(c => c.leaked.answer).length}/${far.length}\n花费约 ${usd.toFixed(2)} 美元`)
