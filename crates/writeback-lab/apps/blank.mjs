// node blank.mjs <chrome.exe 或 msedge.exe>：什么都没选时按 Alt E，不能把别处的字当成选中的；真选中了又要读得到
import { basename } from 'node:path'
import { ENGLISH, failures, lab, open, page, ready, record, sleep, temp, until } from './lib.mjs'
const exe = process.argv[2], app = basename(exe, '.exe'), dir = temp(app), address = await page(dir, 'blank.html')
await ready()
const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,900', address], t => t.type === 'page' && t.url.startsWith('file'))
try {
  await until(() => b.run('window.ready'), 30000, '编辑器加载'); await sleep(2500)
  for (const n of await b.run('Object.keys(cases)')) try {
    const it = `cases[${JSON.stringify(n)}]`, want = await b.run(`${it}.want`)
    await b.run(`(async()=>{sent.length=0;await ${it}.go()})()`)
    const r = await lab('run', '--pid', b.pid, '--title', '朱批写回测试', '--english', ENGLISH, '--cancel', '--hotkey'), keys = await b.run('sent.join("")')
    const got = r.selected?.trim() ?? null
    record(app, n, `${r.unclear ? '看不准' : '看准了'}，取词 ${r.capture_ms} 毫秒`, [...(got === want ? [] : [`读到：${JSON.stringify(got)}`]), ...(keys ? [`终端收到了 ${JSON.stringify(keys)}`] : []), ...(r.same_clipboard ? [] : ['剪贴板变了'])], r)
  } catch (e) { record(app, n, '', [e.message]) }
} finally { await b.close() }
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
