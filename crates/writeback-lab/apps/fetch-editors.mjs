// 把测试页要用的几种网页编辑器下载到 target/editors.json，之后测试不再上网。只在缺文件时由 browser.mjs 调用。
// node --use-env-proxy fetch-editors.mjs
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname } from 'node:path'
import { EDITORS } from './lib.mjs'
const site = 'https://esm.sh', files = {}
// 网站按浏览器版本给不同的代码，要说自己是新版 Chrome。
const headers = { 'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36' }
async function get(path) {
  if (path in files) return
  files[path] = ''
  for (let tries = 1; ; tries++) try {
    const reply = await fetch(site + path, { headers, signal: AbortSignal.timeout(15000) })
    if (!reply.ok) throw Error(reply.status)
    files[path] = await reply.text(); break
  } catch (e) { if (tries === 3) throw Error(`下载不了 ${path}：${e.message}`) }
  const uses = [...files[path].matchAll(/(?:from|import)\s*\(?\s*"([./][^"\s]+)"/g)].map(m => new URL(m[1], site + path)).filter(u => u.origin === site)
  await Promise.all(uses.map(u => get(u.pathname + u.search)))
}
await Promise.all(['@tiptap/core', '@tiptap/starter-kit', 'quill', 'lexical', '@lexical/plain-text', '@lexical/history', 'codemirror', '@tiptap/extension-placeholder', '@xterm/xterm'].map(name => get('/' + name)))
mkdirSync(dirname(EDITORS), { recursive: true }); writeFileSync(EDITORS, JSON.stringify(files))
console.log(`下载了 ${Object.keys(files).length} 个文件`)
