// node hints.mjs <chrome.exe 或 msedge.exe> <jupen.exe>：开着边打边译时，空输入框里的提示字不能拿去译，发出去以后也不能
import { basename } from 'node:path'
import { failures, lab, open, page, ready, record, sleep, temp, until } from './lib.mjs'
const exe = process.argv[2], app = basename(exe, '.exe'), dir = temp(app), address = await page(dir, 'blank.html'), typed = '明天的会改到三点，你能来吗'
await ready()
const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,900', address], t => t.type === 'page' && t.url.startsWith('file'))
try {
  await until(() => b.run('window.ready'), 30000, '编辑器加载'); await sleep(2000)
  for (const n of ['空的 ProseMirror，有提示字', '空的可编辑区，提示字是真的字', '空文本框，有提示字']) try {
    // 像聊天软件那样，按 Enter 就发出去，框又空了。提示字是真的字时，编辑器在打字时藏起它，空了再露出来。
    await b.run(`(()=>{const go=cases[${JSON.stringify(n)}].go;window.was=[];if(window.send)removeEventListener('keydown',send,true);window.send=e=>{if(e.key!=='Enter')return;e.preventDefault();e.stopPropagation();const at=document.activeElement;was.push(at.value??at.innerText);if('value'in at)at.value='';const hint=at.querySelector('[contenteditable=false]');if(hint){at.replaceChildren(hint);hint.style.display=''}go()};addEventListener('keydown',send,true);oninput=()=>{const hint=document.activeElement.querySelector('[contenteditable=false]');if(hint)hint.style.display='none'};go()})()`)
    await lab('passage', '--pid', b.pid, '--title', '朱批写回测试', '--panel')
    const said = await lab('hints', '--pid', b.pid, '--title', '朱批写回测试', '--app', process.argv[3], '--live', app, '--text', typed)
    const { seen } = JSON.parse(said.trim().split('\n').at(-1)), sent = (await b.run('was.join("|")')).trim()
    record(app, n, `去译了 ${JSON.stringify(seen)}`, [...(seen.length === 1 && seen[0] === typed ? [] : ['该只译打的那句']), ...(sent.includes(typed) ? [] : [`发出去的是 ${sent}`])])
  } catch (e) { record(app, n, '', [e.message]) }
} finally { await b.close() }
console.log('失败', failures()); process.exit(failures() ? 1 : 0)
