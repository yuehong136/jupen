// node around.mjs <chrome.exe 或 msedge.exe>：网页里的聊天和邮件，看得见的对话读得到，不该读的读不到
import { basename, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { HERE, failures, lab, open, ready, record, sleep, temp, until } from './lib.mjs'
const exe = process.argv[2], app = basename(exe, '.exe'), dir = temp(app), file = join(HERE, 'chat.html')
await ready()
const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,700', pathToFileURL(file).href], t => t.title === '朱批写回测试')
const look = async () => { const r = JSON.parse(await lab('around', '--pid', b.pid, '--title', '朱批写回测试')); console.log(JSON.stringify(r)); return r }
const never = ['hunter2', '藏起来', '张总', '李姐', 'token', 'secret', 'file:', '第 0 句', '第 20 句']
const check = (where, r, has) => { const all = [r.above, r.before, r.after].join('\n'); record(app, where, `认准 ${r.held_ms} 毫秒，共 ${r.took_ms}`, [...has.filter(w => !all.includes(w)).map(w => '没读到：' + w), ...never.filter(w => all.includes(w)).map(w => '不该读：' + w), ...(r.took_ms > 400 ? ['太慢'] : [])]) }
try {
  await until(() => b.run('typeof mail === "function"'), 20000, '页面'); await sleep(1500)
  const talk = ['Tom 10:32', 'three signed contracts', 'The client is asking.']
  await b.run(`box.textContent = '昨天就寄出去了', pick(box, 0, 7)`); await look(); await sleep(600)
  check('可编辑区里选中一句', await look(), talk)
  await b.run(`box.textContent = '', box.focus()`); await sleep(300); check('可编辑区空着', await look(), talk)
  await b.run(`document.querySelector('textarea').value = '昨天就寄出去了', pick(document.querySelector('textarea'), 0, 7)`); await sleep(300); check('文本框里选中一句', await look(), talk)
  await b.run('mail()'); await sleep(400); check('回邮件，对方的信在下面', await look(), ['Daniel wrote', '12% discount'])
  await b.run(`document.querySelector('input').focus()`); await sleep(300)
  const r = await look(); record(app, '焦点在密码框', '什么都不读', r.above + r.before + r.after ? ['读了：' + (r.above + r.before + r.after).length + ' 字'] : [])
} finally { await b.close() }
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
