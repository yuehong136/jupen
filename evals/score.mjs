// 汇总盲评结果。用法：node score.mjs --name m0 --ratings "评分-甲.json,评分-乙.json"
import { readFileSync, writeFileSync } from 'node:fs'
import { at, args, readJson, readLines } from './lib.mjs'

const o = args({ name: 'm0', ratings: '', out: '' })
const dir = at('results', o.name), K = readJson(`${dir}/answer-key.json`)
const files = o.ratings.split(',').map(s => s.trim()).filter(Boolean).map(f => ({ f, ...readJson(f) }))
if (!files.length) { console.error('用 --ratings 指定评分文件，多个用逗号隔开'); process.exit(1) }
for (const x of files) if (x.sheet !== K.sheet) { console.error(`${x.f} 不是这张盲评表的评分`); process.exit(1) }
const names = Object.keys(K.systems)
// 每种做法都和对照组（普通提示词、DeepL）比，做法之间也两两比
const isBase = n => n === 'plain-sol' || n === 'deepl', mine = names.filter(n => !isBase(n)), bases = names.filter(isBase)
const pairs = [...mine.flatMap(a => bases.map(b => [a, b])), ...mine.flatMap((a, i) => mine.slice(i + 1).map(b => [a, b]))]
const SCENE = { chat: '工作聊天', email: '邮件', github: '开源协作', social: '公开发帖' }

// 一条里：选为最好 = 2，没选 = 1，不能发 = 0
const level = (r, i) => r.best.includes(i) ? 2 : r.bad.includes(i) ? 0 : 1
const per = files.map(x => new Map(Object.entries(x.ratings).filter(([id, r]) => K.key[id] && (r.best.length || r.none)).map(([id, r]) => [id, Object.fromEntries(names.map(n => [n, level(r, K.key[id].findIndex(g => g.includes(n)))]))])))
const wilson = (w, n) => { if (!n) return [0, 1]; const z = 1.96, p = w / n, d = 1 + z * z / n, m = p + z * z / (2 * n), s = z * Math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)); return [(m - s) / d, (m + s) / d] }
const pct = x => `${Math.round(x * 100)}%`
// 多位评审先在同一条里合并，再计数，避免把同一条样本算成两份证据
const ids = [...new Set(per.flatMap(m => [...m.keys()]))]
const sign = (a, b, list, raters = per) => { let w = 0, l = 0, t = 0; for (const id of list) { const s = raters.reduce((q, m) => q + (m.has(id) ? Math.sign(m.get(id)[a] - m.get(id)[b]) : 0), 0); if (!raters.some(m => m.has(id))) continue; s > 0 ? w++ : s < 0 ? l++ : t++ } return { w, l, t } }

const L = [`# 盲评结果：${o.name}`, '', `评审 ${files.length} 位：${files.map((x, i) => `${x.rater}（${per[i].size} 条）`).join('、')}。样本 ${ids.length} 条。`, '', '## 两两比较', '', '| 比较 | 前者胜 | 平 | 后者胜 | 前者胜率（不算平） | 95% 区间 |', '| --- | --- | --- | --- | --- | --- |']
for (const [a, b] of pairs) { const { w, l, t } = sign(a, b, ids), n = w + l, [lo, hi] = wilson(w, n); L.push(`| ${K.systems[a].label} 对 ${K.systems[b].label} | ${w} | ${t} | ${l} | ${n ? pct(w / n) : '无'} | ${n ? `${pct(lo)} 至 ${pct(hi)}` : '无'} |`) }
L.push('', '## 每个方案', '', '| 方案 | 选为最好 | 不能发 |', '| --- | --- | --- |')
const all = per.flatMap(m => [...m.values()])
for (const n of names) L.push(`| ${K.systems[n].label} | ${pct(all.filter(r => r[n] === 2).length / all.length)} | ${pct(all.filter(r => r[n] === 0).length / all.length)} |`)
for (const [a, b] of pairs.filter(p => isBase(p[1]))) {
  L.push('', `## 分场景：${K.systems[a].label} 对 ${K.systems[b].label}`, '', '| 场景 | 胜 | 平 | 负 |', '| --- | --- | --- | --- |')
  for (const [s, zh] of Object.entries(SCENE)) { const x = sign(a, b, ids.filter(id => K.scenes[id] === s)); if (x.w + x.l + x.t) L.push(`| ${zh} | ${x.w} | ${x.t} | ${x.l} |`) }
}
if (files.length > 1) {
  L.push('', '## 评审之间', '')
  for (let i = 0; i < files.length; i++) for (let j = i + 1; j < files.length; j++) {
    let same = 0, n = 0
    for (const id of ids) if (per[i].has(id) && per[j].has(id)) for (const [a, b] of pairs) { const p = Math.sign(per[i].get(id)[a] - per[i].get(id)[b]), q = Math.sign(per[j].get(id)[a] - per[j].get(id)[b]); if (p && q) { n++; if (p === q) same++ } }
    L.push(`- ${files[i].rater} 和 ${files[j].rater}：都分出高下的比较里，${n ? pct(same / n) : '没有'}判断相同（共 ${n} 次）。`)
  }
}
const gate = pairs.filter(p => isBase(p[1]))
if (gate.length) {
  L.push('', '## 过关线：六成', '')
  for (const [a, b] of gate) { const { w, l } = sign(a, b, ids), n = w + l, [lo] = wilson(w, n); L.push(`- ${K.systems[a].label} 对 ${K.systems[b].label}：${!n ? '没有分出高下' : w / n < 0.6 ? '没过' : lo > 0.5 ? '过关，而且不像是碰巧' : '到了六成，但条数还少，可能是碰巧'}。`) }
}
const text = L.join('\n') + '\n'
writeFileSync(o.out || `${dir}/结果.md`, text); console.log(text)
