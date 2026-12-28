// node places.mjs <存截图的目录> [chrome.exe 或 msedge.exe 的路径…] [notepad]
// 软件报告的文字位置，和网页自己算的真实位置比。只选中、只问，不打字，不碰剪贴板。
import { spawn } from 'node:child_process'
import { writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { CHOSEN, FROM, TEXT, TO, lab, open, page, ready, sleep, temp, until } from './lib.mjs'

const [shots, ...apps] = process.argv.slice(2), rows = []
const note = (app, where, what, bad, r) => { rows.push(bad); console.log(JSON.stringify({ 软件: app, 位置: where, 场景: what, 结果: bad ? '✗ ' + bad : '✓', ...r })) }
const place = async (...args) => JSON.parse(await lab('place', ...args))

// 在网页里执行：选中的文字一行一块，离网页左上角多少真实像素。
const truth = `(() => {
  let el = document.activeElement, rects, extra
  if (el.value !== undefined) { // 输入框不肯说，照着它的样子排一份一样的
    const s = getComputedStyle(el), r = el.getBoundingClientRect(), one = el.tagName === 'INPUT'
    extra = document.createElement('div')
    for (const k of ['fontFamily', 'fontSize', 'fontWeight', 'letterSpacing', 'lineHeight', 'padding', 'borderWidth', 'borderStyle']) extra.style[k] = s[k]
    Object.assign(extra.style, { position: 'fixed', left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px', boxSizing: 'border-box', whiteSpace: one ? 'pre' : 'pre-wrap', overflowWrap: 'break-word', minHeight: 0, ...(one ? { display: 'flex', alignItems: 'center' } : {}) })
    extra.textContent = el.value; document.body.append(extra)
    const g = document.createRange(); g.setStart(extra.firstChild, el.selectionStart); g.setEnd(extra.firstChild, el.selectionEnd); rects = [...g.getClientRects()]
  } else rects = [...getSelection().getRangeAt(0).getClientRects()]
  const lines = []
  for (const r of rects.filter(r => r.width && r.height).sort((a, b) => a.top - b.top || a.left - b.left)) {
    const l = lines.at(-1)
    if (l && (Math.min(l[3], r.bottom) - Math.max(l[1], r.top)) * 2 > Math.min(l[3] - l[1], r.height)) { l[0] = Math.min(l[0], r.left); l[1] = Math.min(l[1], r.top); l[2] = Math.max(l[2], r.right); l[3] = Math.max(l[3], r.bottom) }
    else lines.push([r.left, r.top, r.right, r.bottom])
  }
  extra?.remove()
  return lines.map(l => l.map(n => n * devicePixelRatio))
})()`

async function browser(exe) {
  const app = basename(exe, '.exe'), dir = temp(app)
  const b = await open(exe, dir, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-position=120,80', '--window-size=900,900', '--new-window', await page(dir)], p => p.type === 'page' && p.url.includes('page.html'))
  try {
    await until(() => b.run('window.ready'), 30000, '编辑器加载')
    const f = n => `fields[${JSON.stringify(n)}]`
    let shot = 0
    const check = async (n, what) => {
      const r = await place('--pid', b.pid, '--title', '朱批写回测试', '--shot', join(shots, `${app}-${++shot}.bmp`))
      const want = (await b.run(truth)).map(l => l.map((v, i) => Math.round(v + r.page[i % 2])))
      const off = r.areas.length === want.length ? r.areas.map((l, i) => l.map((v, k) => v - want[i][k])) : null
      const bad = r.how !== 'Text' ? '只拿到 ' + r.how : !off ? `行数 ${r.areas.length}，应为 ${want.length}` : Math.max(...off.flat().map(Math.abs)) > 2 ? '偏了' : (await b.run(`${f(n)}.get()`)).trim() !== TEXT ? '期间文字被改了' : ''
      note(app, n, what, bad, { 误差: off, 毫秒: r.us / 1000, 缩放: r.scale, ...(bad ? { 报告: r.areas, 真实: want } : {}), 图: shot })
    }
    const step = async (n, what, before = '') => { try { await b.run(`(async()=>{${before};await ${f(n)}.set(${FROM},${TO})})()`); await sleep(150); await check(n, what) } catch (e) { note(app, n, what, e.message) } }
    // 读懂对方时选中的是普通网页文字，焦点不在任何输入框里
    await b.run(`(()=>{const p=document.createElement('p');p.textContent=fields.textarea.get();document.body.append(p);fields['普通网页文字']={set:async(a,z)=>{document.activeElement.blur();const r=document.createRange();r.setStart(p.firstChild,a);r.setEnd(p.firstChild,z);const s=getSelection();s.removeAllRanges();s.addRange(r);p.scrollIntoView({block:'nearest'})},get:()=>p.innerText}})()`)
    // 两个浏览器顺序相反：刚打开时第一个被问的，情况最差
    const names = await b.run('Object.keys(fields)'); if (app !== 'chrome') names.reverse()
    for (const n of names) if (n !== '密码') await step(n, '一行')
    const box = i => `document.querySelectorAll('${i}')[0].style.width='190px'`
    await step('textarea', '自动换行', box('textarea'))
    await step('contenteditable', '自动换行', box('[contenteditable]'))
    await step('contenteditable', '页面滚动后', `document.body.style.height='3000px';scrollTo(0,37)`)
    // 密码框应该一点位置都不报
    await b.run(`${f('密码')}.set(${FROM},${TO})`); await sleep(150)
    const r = await place('--pid', b.pid, '--title', '朱批写回测试'); note(app, '密码', '不该报文字位置', r.how === 'Text' ? '报了' : '', { 得到: r.how, 毫秒: r.us / 1000 })
  } finally { await b.close() }
}

async function notepad() {
  const file = join(temp('notepad'), `jupen-test-${Date.now()}.txt`), title = basename(file)
  writeFileSync(file, `${TEXT}\r\n${TEXT.repeat(6)}`)
  spawn('notepad.exe', [file], { stdio: 'ignore' })
  await until(() => lab('kind', '--title', title), 20000, '记事本窗口'); await sleep(1200)
  // 记事本没法自己报真实位置：左右和底边看截图里的红框，高度和正文第二行比
  const seen = []
  for (const [i, what, text] of [[1, '一行', CHOSEN], [2, '自动换行', TEXT.repeat(5)]]) {
    try { const r = await place('--title', title, '--text', text, '--shot', join(shots, `notepad-${i}.bmp`)); seen.push(...r.areas.map(a => a[3] - a[1])); note('记事本', '编辑区', what, r.how === 'Text' ? '' : '只拿到 ' + r.how, { 报告: r.areas, 毫秒: r.us / 1000, 图: i }) } catch (e) { note('记事本', '编辑区', what, e.message) }
  }
  if (seen.length > 1) note('记事本', '编辑区', '第一行的高度', seen[0] > seen[1] * 1.2 ? `框高 ${seen[0]}，正常一行 ${seen[1]}` : '', {})
  await lab('press', '--key', 'W', '--title', title).catch(e => console.log(e.message))
}

await ready()
for (const app of apps) try { await (app === 'notepad' ? notepad() : browser(app)) } catch (e) { note(basename(app), '', '', e.message) }
console.log(`${rows.length} 项，失败 ${rows.filter(Boolean).length} 项`); process.exit(rows.some(Boolean) ? 1 : 0)
