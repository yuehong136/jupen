// node passages.mjs <chrome.exe 或 msedge.exe> [只测哪些输入框，逗号分开]
// 边打边译：读到的是不是正在写的那一段，组字时认不认得出，换掉的是不是只有这一段。
import { basename } from 'node:path'
import { ENGLISH, TEXT, failures, lab, open, page, ready, record, settled, sleep, temp, until } from './lib.mjs'
const [exe, only] = process.argv.slice(2), app = basename(exe, '.exe'), dir = temp(app)
const ONE = '尾款麻烦这两天安排一下', TWO = '合同我晚点发你，你先看看有没有问题'
const address = await page(dir)
await ready()
const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,900', '--new-window', address], p => p.type === 'page' && p.url.startsWith('file:'))
try {
  await until(() => b.run('window.ready'), 30000, '编辑器加载')
  await sleep(1500)
  const names = (await b.run('Object.keys(fields)')).filter(n => !only || only.split(',').includes(n))
  const f = n => `fields[${JSON.stringify(n)}]`, get = n => b.run(`${f(n)}.get()`), flat = t => t.replace(/[\s\u200b\ufeff]+/g, '')
  const look = async (...more) => { const r = JSON.parse(await lab('passage', '--pid', b.pid, '--title', '朱批写回测试', ...more)); return { ...r, how: 'Asked', capture_ms: Math.round(r.us / 1000) } }
  // 刚换过内容，浏览器要过一会儿才告诉我们。真用的时候，停手之后还会再看。
  const soon = async (good, ...more) => { let r; for (let i = 0; i < 12; i++) { r = await look(...more); if (good(r)) break; await sleep(60) } return r }
  const insert = text => b.call('Input.insertText', { text })
  const enter = async () => { for (const type of ['keyDown', 'keyUp']) await b.call('Input.dispatchKeyEvent', { type, key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, ...(type === 'keyDown' ? { text: '\r' } : {}) }) }
  const fill = async (n, text) => { await b.run(`(async()=>{await ${f(n)}.set(0,${TEXT.length})})()`); await insert(text) }
  const say = (n, what, bad, r) => record(app, n, what, bad, r)
  const guard = async (n, what, work) => { try { await work() } catch (e) { say(n, what, [e.message]) } }
  // 浏览器被问过一次，窗口焦点再变过一次，才肯说网页里有什么。平时用着，切一次窗口就有了。
  const woke = Date.now(); await fill(names[0], ONE); await look('--panel')
  while ((await look()).look !== 'At' && Date.now() - woke < 8000) await sleep(100)
  console.log(`切过一次窗口，${Date.now() - woke} 毫秒后读得到`)
  for (const n of names) {
    if (['只读', '不能编辑的网页文字', '密码'].includes(n)) {
      await guard(n, '不该读', async () => { await b.run(`(async()=>{await ${f(n)}.set(${TEXT.length},${TEXT.length})})()`); await sleep(200); const r = await look(); say(n, '不该读', r.look === 'Nothing' ? [] : [JSON.stringify(r)], r) })
      continue
    }
    await guard(n, '一段', async () => {
      await fill(n, ONE); const r = await soon(r => r.text === ONE)
      say(n, '一段', [...(r.text === ONE ? [] : ['读到 ' + JSON.stringify(r.text ?? r.look)]), ...(r.whole ? [] : ['没认出只有这一段']), ...(r.composing ? ['误以为在组字'] : []), ...(r.lines?.length ? [] : ['没说在哪'])], r)
    })
    await guard(n, '组字时', async () => {
      const r = await look('--typing', 'mingtian')
      say(n, '组字时', r.composing ? [] : ['没认出来，读到 ' + JSON.stringify(r.text ?? r.look)], r)
      await sleep(200); const rest = await soon(r => r.text === ONE); if (rest.text !== ONE) say(n, '取消组字后', ['剩下 ' + JSON.stringify(rest.text ?? rest.look)], rest)
    })
    await guard(n, '选中了字就不管', async () => { await b.run(`(async()=>{await ${f(n)}.set(3,8)})()`); const r = await soon(r => r.look === 'Nothing'); say(n, '选中了字就不管', r.look === 'Nothing' ? [] : [JSON.stringify(r.text)], r) })
    await guard(n, '只换正在写的那段', async () => {
      await fill(n, ONE); const two = n !== 'input'
      if (two) { await enter(); await insert(TWO) }
      const now = two ? TWO : ONE, want = two ? ONE + ENGLISH : ENGLISH
      const seen = await soon(r => r.text === now)
      if (seen.text !== now) return say(n, '只换正在写的那段', ['读到 ' + JSON.stringify(seen.text ?? seen.look)], seen)
      const wrong = await look('--select', '别的字'); if (wrong.selected) return say(n, '只换正在写的那段', ['原文不对也选中了'], wrong)
      const r = await look('--select', now, '--english', ENGLISH)
      const text = await settled(async () => flat(await get(n)), flat(want), 2500)
      say(n, '只换正在写的那段', [...(r.outcome === 'Replaced' ? [] : ['结局 ' + r.outcome + (r.selected ? '' : '，没选中')]), ...(text === flat(want) ? [] : ['文字 ' + JSON.stringify(text)])], r)
    })
  }
} finally { await b.close() }
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
