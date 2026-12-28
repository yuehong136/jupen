// 说话的习惯：该记的记、一时的不当成长久的、认得出又提了一次；记住的真的用上，又不动事实。用法：node manner.mjs [learn|use]
import { readFileSync } from 'node:fs'
import { at, each, LEARN, once, readJson, toLearn } from './lib.mjs'

const part = process.argv[2], read = f => readFileSync(at(`../prompts/${f}.md`), 'utf8').trim(), model = 'gpt-6.2-sol'
const audiences = readJson(at('../prompts/audiences.json')).v2
const { learn, use } = readJson(at('manner-cases.json'))
let usd = 0
const ask = async (...a) => { const r = await once(model, 'low', ...a); usd += r.usd; return r }
if (part !== 'use') {
  const got = await each(learn, 12, c => ask(read('learn'), toLearn(c), LEARN))
  let right = 0
  learn.forEach((c, i) => {
    const w = got[i].value.wish, has = !!w.text.trim(), t = c.want
    const ok = t ? has && w.lasting === t.lasting && w.reader === t.reader && w.same_as === t.same && w.overturns === t.over && !got[i].value.terms.length : !has
    right += ok
    console.log(`${ok ? '对' : '错'} [${c.reader}] ${c.note} → ${JSON.stringify(w)}${got[i].value.terms.length ? ` 译法 ${JSON.stringify(got[i].value.terms)}` : ''}${ok ? '' : `，应为 ${JSON.stringify(t)}`}`)
  })
  console.log(`记得对 ${right}/${learn.length}`)
}
if (part !== 'learn') {
  const write = async (c, manners) => {
    const asked = `<audience>${audiences[c.audience]}</audience>\n<source>\n${c.source}\n</source>` + (manners.length ? `\n<manner>\n${manners.map(m => `- ${m}`).join('\n')}\n</manner>` : ''), tell = f => manners.length ? `${read(f)}\n\n${read('manner')}` : read(f)
    return (await ask(tell('polish'), `${asked}\n<draft>\n${(await ask(tell('write'), asked)).text}\n</draft>`)).text
  }
  const rows = await each(use, 6, async c => [await write(c, []), await write(c, c.manners)])
  use.forEach((c, i) => console.log(`\n[${c.audience}] ${c.source}（${c.manners.join('；')}）\n   没有：${rows[i][0]}\n   记了：${rows[i][1]}`))
}
console.log(`花费约 ${usd.toFixed(3)} 美元`)
