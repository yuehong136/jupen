// node stress.mjs <chrome.exe 或 msedge.exe> <秒数> [输入框，逗号分开] [--more 传给 run 的参数…]
// 同一件事反复做，量出偶发问题有多常见：写成了、原文还在、原文没了英文也没有、贴了两遍，以及报告和实际对不对得上。
import { basename } from 'node:path'
import { ENGLISH, EXPECTED, FROM, TEXT, TO, lab, open, page, ready, sleep, temp, until } from './lib.mjs'
const [exe, seconds, only] = process.argv.slice(2), more = process.argv.slice(process.argv.indexOf('--more') + 1 || process.argv.length)
// `--compare --某参数`：单数次加上这个参数，双数次不加，两种做法在同样的条件下比。
const compare = more[0] === '--compare' ? more.splice(0, 2)[1] : null
const dir = temp(basename(exe, '.exe')), address = await page(dir)
await ready()
const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,900', '--new-window', address], p => p.type === 'page' && p.url.includes('page.html'))
const tally = {}, odd = [], took = [], seen = []
try {
  await until(() => b.run('window.ready'), 30000, '编辑器加载'); await sleep(8000)
  const names = (only ?? 'Quill,CodeMirror,Lexical,ProseMirror,contenteditable,textarea').split(','), end = Date.now() + seconds * 1000
  for (let i = 0; Date.now() < end; i++) {
    const n = names[(compare ? i >> 1 : i) % names.length], f = `fields[${JSON.stringify(n)}]`
    await b.run(`(async()=>{await ${f}.set(${FROM},${TO})})()`)
    const r = await lab('run', '--pid', b.pid, '--title', '朱批写回测试', '--english', ENGLISH, ...more, ...(compare && i % 2 ? [compare] : []))
    await sleep(250); const t = (await b.run(`${f}.get()`)).trim()
    const real = t === EXPECTED ? '写成了' : t === TEXT ? '原文还在' : t.includes(ENGLISH) ? '贴得不对' : '原文没了'
    const honest = (real === '写成了') === ['Replaced', 'Pasted'].includes(r.outcome)
    const kind = `${compare ? (i % 2 ? compare : '原来的') + '：' : ''}${real}，报告${honest ? '相符' : '不符'}`; tally[kind] = (tally[kind] ?? 0) + 1
    took.push(r.took_ms); if (r.seen_ms != null) seen.push(r.seen_ms); if (real !== '写成了' || !honest || r.again) odd.push({ 第几次: i, n, real, again: r.again, outcome: r.outcome, how: r.how, read: r.read_ms, calm: r.calm_ms, took: r.took_ms, served: r.served.join(), refused: r.refused.join(), touched: r.touched.join(), trace: r.trace })
  }
} catch (e) { console.log('停在：' + e.message) } finally { await b.close() }
took.sort((x, y) => x - y); console.log(JSON.stringify(tally), `用时中位 ${took[took.length >> 1]}，最慢 ${took.at(-1)}；看见英文：中位 ${seen.sort((x, y) => x - y)[seen.length >> 1]}，最慢几次 ${seen.slice(-6)}`); for (const o of odd) console.log(JSON.stringify(o))
process.exit()
