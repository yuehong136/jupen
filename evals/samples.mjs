// 照着用户自己写的英文来写：像不像本人、意思有没有走样、会不会把语病也学去。
// 用法：node samples.mjs voice <pool.json>    真人写的公开评论自己去取，不放进仓库。格式：{ 名字: [17 段英文] }
//      node samples.mjs grammar
// 前 5 段给模型看，中间 4 段给评审看，后 8 段译成中文再写回来，三份互不重叠。评审和写手不是同一个模型。
import { readFileSync, writeFileSync } from 'node:fs'
import { at, each, obj, once, readJson } from './lib.mjs'

const [part, file] = process.argv.slice(2), read = f => readFileSync(at(`../prompts/${f}.md`), 'utf8').trim()
const WRITER = 'gpt-6.2-sol', JUDGE = 'gpt-6.1-terra', STRICT = 'gpt-6.3-astra', audiences = readJson(at('../prompts/audiences.json')).v2
let usd = 0
const ask = async (model, ...a) => { const r = await once(model, 'low', ...a); usd += r.usd; return r }
const straight = s => s.replace(/[‘’]/g, "'").replace(/[“”]/g, '"')
// 和 crates/jupen/src/samples.rs 里的 tag、pen.rs 里的 told 拼得一样。
const tag = samples => samples.length ? `\n<voice>\n${samples.map(x => `<message>\n${x.replaceAll('</', '< /')}\n</message>\n`).join('')}</voice>` : ''
const write = async (chinese, reader, samples) => {
  const asked = `<audience>${audiences[reader]}</audience>\n<source>\n${chinese}\n</source>${tag(samples)}`, tell = f => samples.length ? `${read(f)}\n\n${read('samples')}` : read(f)
  const draft = straight((await ask(WRITER, tell('write'), asked)).text)
  return straight((await ask(WRITER, tell('polish'), `${asked}\n<draft>\n${draft}\n</draft>`)).text)
}
const BACK = 'Put this English message into Chinese the way its writer would have typed it in a chat if Chinese were their first language. Keep every point, how sure they are, how blunt or friendly they are, and jokes. Everyday spoken Chinese, no translation smell. Keep technical terms in English where a Chinese developer would. Output only the Chinese.'
const WHO = '<known> holds messages one person wrote. <a> and <b> say the same thing. One of them is meant to sound like that person. Judge only how it is written: how casual or careful, how it opens and ends, sentence length and rhythm, contractions, capitals, punctuation, choice of plain words. Ignore which one is better English and ignore small differences in content. An exaggerated imitation is less like the person, not more. Which one would someone who reads this person every day take for theirs?'
const TRUE = '<chinese> is what a writer wants to say. <a> and <b> are two English versions of it. Judge only the meaning: which one adds something, drops a point, or is more or less certain, blunt or committed than the Chinese in a way that could mislead the reader? Tone, small talk markers and word choice that change nothing do not count. Answer which one is more faithful, or same when neither would mislead.'
const which = (...all) => obj({ answer: { type: 'string', enum: all } })
// 两种顺序都问，返回 b 赢的份额：0、0.5、1。
const duel = async (model, how, before, a, b, tie) => {
  if (a === b) return 0.5
  const q = async (x, y) => (await ask(model, how, `${before}\n<a>\n${x}\n</a>\n<b>\n${y}\n</b>`, which('a', 'b', ...(tie ? ['same'] : [])))).value.answer
  const [one, two] = await Promise.all([q(a, b), q(b, a)]), won = (got, mine) => got === 'same' ? 0.5 : +(got === mine)
  return (won(one, 'b') + won(two, 'a')) / 2
}
const tell = (name, got) => {
  const n = [1, 0.5, 0].map(v => got.filter(g => g === v).length), mean = got.reduce((a, b) => a + b, 0) / got.length
  console.log(`${name}：${(mean * 100).toFixed(0)}%，胜平负 ${n.join('/')}`)
}

if (part === 'voice') {
  const pool = readJson(file), names = Object.keys(pool)
  const items = names.flatMap((name, i) => pool[name].slice(9, 17).map(real => ({ name, real: straight(real), mine: pool[name].slice(0, 5), refs: pool[name].slice(5, 9), others: pool[names[(i + 3) % names.length]].slice(0, 5) })))
  await each(items, 24, async it => {
    it.chinese = (await ask(WRITER, BACK, it.real)).text;
    [it.now, it.own, it.wrong] = await Promise.all([[], it.mine, it.others].map(samples => write(it.chinese, '开源社区', samples)))
    const known = `<known>\n${it.refs.map(m => `<message>\n${m}\n</message>`).join('\n')}\n</known>`, chinese = `<chinese>\n${it.chinese}\n</chinese>`;
    [it.byReal, it.byOwn, it.byWrong, it.kept] = await Promise.all([duel(JUDGE, WHO, known, it.now, it.real), duel(JUDGE, WHO, known, it.now, it.own), duel(JUDGE, WHO, known, it.now, it.wrong), duel(STRICT, TRUE, chinese, it.now, it.own, true)])
    const words = s => s.toLowerCase().match(/[a-z0-9']+/g) ?? [], runs = s => words(s).map((_, i, w) => w.slice(i, i + 6).join(' ')).filter(r => r.split(' ').length === 6)
    const seen = new Set(it.mine.flatMap(runs)); it.copied = runs(it.own).filter(r => seen.has(r) && !runs(it.now).includes(r))
  })
  tell('真人原文，比现在更像本人（对照）', items.map(i => i.byReal)); tell('照着本人的 5 段写', items.map(i => i.byOwn)); tell('照着别人的 5 段写（对照）', items.map(i => i.byWrong))
  tell('意思，照着写的比现在的更忠实（50% 是一样）', items.map(i => i.kept))
  for (const name of names) tell(`  ${name}`, items.filter(i => i.name === name).map(i => i.byOwn))
  console.log(`从样子里抄了六个词以上：${items.filter(i => i.copied.length).length} 句`)
  for (const i of items.filter(i => i.kept < 0.5)) console.log(`\n意思不如现在的 [${i.name}] ${i.chinese}\n   现在：${i.now}\n   照着写：${i.own}`)
  writeFileSync(file.replace(/\.json$/, '-out.json'), JSON.stringify(items, null, 1))
} else {
  const { writers } = readJson(at('samples-cases.json')), FAULTS = 'List the grammar or usage mistakes in <text> that a careful native reader would notice. Casual style, fragments, contractions, lower case openings and emoticons are not mistakes. Quote each mistake. Empty when there are none.'
  const faults = async text => (await ask(JUDGE, FAULTS, `<text>\n${text}\n</text>`, obj({ mistakes: { type: 'array', items: { type: 'string' } } }))).value.mistakes
  const all = writers.flatMap(w => w.sources.map(source => ({ ...w, source })))
  await each(all, 12, async it => {
    [it.now, it.own] = await Promise.all([[], it.samples].map(s => write(it.source, it.reader, s)));
    [it.bad, it.worse] = await Promise.all([faults(it.now), faults(it.own)])
  })
  const theirs = await each(writers.flatMap(w => w.samples), 12, faults)
  for (const it of all) console.log(`\n[${it.reader}] ${it.source}\n   现在：${it.now}${it.bad.length ? `  语病 ${JSON.stringify(it.bad)}` : ''}\n   照着写：${it.own}${it.worse.length ? `  语病 ${JSON.stringify(it.worse)}` : ''}`)
  console.log(`\n有语病：样子里 ${theirs.filter(m => m.length).length}/${theirs.length} 段，现在 ${all.filter(i => i.bad.length).length}/${all.length} 句，照着写 ${all.filter(i => i.worse.length).length}/${all.length} 句`)
}
console.log(`花费约 ${usd.toFixed(2)} 美元`)
