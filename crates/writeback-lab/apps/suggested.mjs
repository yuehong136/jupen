// node suggested.mjs <chrome.exe 或 msedge.exe> <jupen.exe>：输入框里有灰字建议时，按 Alt E、↑、Enter，写进去的是它的英文
import { basename } from 'node:path'
import { failures, lab, open, page, ready, record, sleep, temp, until } from './lib.mjs'
const exe = process.argv[2], app = basename(exe, '.exe'), dir = temp(app), address = await page(dir, 'blank.html')
await ready()
const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,900', address], t => t.type === 'page' && t.url.startsWith('file'))
try {
  await until(() => b.run('window.ready'), 30000, '编辑器加载'); await sleep(2000)
  const it = 'cases["空的 ProseMirror，有提示字"]'
  await b.run(`${it}.go()`)
  // Chrome 刚打开时，要先被问过一次才肯说里面有什么。
  await lab('passage', '--pid', b.pid, '--title', '朱批写回测试', '--panel')
  const said = await lab('suggested', '--pid', b.pid, '--title', '朱批写回测试', '--app', process.argv[3])
  // 前面几行是启动用了多久，结果在最后。
  const { source } = JSON.parse(said.trim().split('\n').at(-1))
  const now = await b.run(`document.querySelector('.ProseMirror').innerText.trim()`)
  record(app, '灰字建议', `原文：${source}`, [...(source === '在这里输入消息，按 Enter 发送' ? [] : ['送去译的不是它']), ...(/^[\x20-\x7e’]+$/.test(now) ? [] : [`写进去的是：${JSON.stringify(now)}`])])
} finally { await b.close() }
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
