// node browser.mjs <chrome.exe 或 msedge.exe> [只测哪些输入框，逗号分开]
import { basename } from 'node:path'
import { CHOSEN, ENGLISH, EXPECTED, FROM, TEXT, TO, failures, judge, lab, open, page, ready, record, settled, sleep, temp, until } from './lib.mjs'
const [exe, only] = process.argv.slice(2), app = basename(exe, '.exe'), dir = temp(app)
const address = await page(dir)
await ready()
const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,900', '--new-window', address], p => p.type === 'page' && p.url.includes('page.html'))
try {
  await until(() => b.run('window.ready'), 30000, '编辑器加载')
  // 全新的浏览器刚打开时要装公司策略里的扩展，这时粘贴可能是空的。装完、安静下来再测；忙的时候另外测。
  const pages = async () => (await b.call('Target.getTargets')).targetInfos.map(t => t.targetId).sort().join()
  for (let last, since = Date.now(), end = Date.now() + 40000; Date.now() < end; await sleep(500)) { const now = await pages(); if (now !== last) { last = now; since = Date.now() } if (Date.now() - since > 8000) break }
  const problems = await b.run('problems'); for (const [n, why] of Object.entries(problems)) if (!only || only.split(',').includes(n)) record(app, n, '加载', ['没加载出来：' + why])
  const names = (await b.run('Object.keys(fields)')).filter(n => !only || only.split(',').includes(n))
  const f = n => `fields[${JSON.stringify(n)}]`, set = n => b.run(`(async()=>{await ${f(n)}.set(${FROM},${TO})})()`), get = n => b.run(`${f(n)}.get()`)
  const go = (...more) => lab('run', '--pid', b.pid, '--title', '朱批写回测试', '--english', ENGLISH, ...more)
  for (const n of names) {
    const special = { 只读: { outcome: 'Copied(NotWritten)', text: TEXT }, 不能编辑的网页文字: { outcome: 'Copied(NotWritten)', text: TEXT }, 密码: { outcome: 'Copied(Password)', text: TEXT, selected: null } }[n]
    const tries = special ? [['弹出面板再写回', ['--panel']]] : [['Alt E，弹出面板再写回', ['--hotkey', '--panel']], ['只用模拟复制取词', ['--reading', 'copy', '--panel']]]
    let wrote = false
    for (const [what, more] of tries) try { await set(n); const r = await go(...more); if (special) await sleep(500); record(app, n, what, judge(r, special ? await get(n) : await settled(() => get(n), EXPECTED), special), r); wrote = r.outcome === 'Replaced' && (await get(n)).trim() !== TEXT } catch (e) { record(app, n, what, [e.message]) }
    if (special) {
      if (n !== '密码') try { await (n === '只读' ? b.run(`(async()=>{await ${f(n)}.set(${FROM},${FROM})})()`) : b.run('document.activeElement.blur(),getSelection().removeAllRanges()')); const r = await go('--panel'); await sleep(500); record(app, n, '没选中文字', judge(r, await get(n), { outcome: 'Copied(ReadOnly)', text: TEXT, selected: null }), r) } catch (e) { record(app, n, '没选中文字', [e.message]) }
      continue
    }
    if (!wrote) record(app, n, '撤销一次', ['没写进去，没法测撤销'])
    else try { await lab('press', '--key', 'Z', '--pid', b.pid, '--title', '朱批写回测试'); const t = (await settled(() => get(n), TEXT)).trim(); record(app, n, '撤销一次', t === TEXT ? [] : [`文字：${JSON.stringify(t)}`]) } catch (e) { record(app, n, '撤销一次', [e.message]) }
    try { await set(n); const r = await go('--cancel', '--hotkey'), p = await b.run(`${f(n)}.picked()`); record(app, n, '关掉面板不写', [...(p === CHOSEN ? [] : [`选区：${JSON.stringify(p)}`]), ...(r.back ? [] : ['焦点没回来']), ...(r.same_clipboard ? [] : ['剪贴板变了'])], r) } catch (e) { record(app, n, '关掉面板不写', [e.message]) }
  }
} finally { await b.close() }
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
