// 语音转写对比：先把 voice-cases.json 念成录音，再按说话的速度喂给各个模型，量准确率和松手后的等待
// 用法：node voice.mjs --dir <放录音的目录> [--systems live-low,live-minimal,live-medium,turn,file] [--limit 5]
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { at, args, readJson } from './lib.mjs'

const o = args({ dir: '', systems: 'live-minimal,live-low,live-medium,turn,file', limit: 0, concurrency: 8 })
const KEY = process.env.OPENAI_API_KEY
if (!KEY || !o.dir) { console.error('要设 OPENAI_API_KEY，并用 --dir 指定放录音的目录'); process.exit(1) }
mkdirSync(o.dir, { recursive: true })
const { prompt, keywords, cases: all } = readJson(at('voice-cases.json')), cases = o.limit ? all.slice(0, o.limit) : all
const VOICES = ['alloy', 'ash', 'coral', 'echo', 'sage', 'verse']
const say = s => String(s).replaceAll(KEY, '***').replace(/sk-[\w*.-]{6,}/g, '***').slice(0, 300)
const sleep = ms => new Promise(r => setTimeout(r, ms))

// 念出来：24 kHz 单声道 16 位，正好是实时接口要的格式
async function speak(c, i) {
  const path = `${o.dir}/${c.id}.pcm`
  if (!existsSync(path)) {
    const r = await fetch('https://api.openai.com/v1/audio/speech', { method: 'POST', headers: { authorization: `Bearer ${KEY}`, 'content-type': 'application/json' }, body: JSON.stringify({ model: 'gpt-4o-mini-tts', voice: VOICES[i % VOICES.length], input: c.say, response_format: 'pcm', instructions: '像同事随口发语音，普通话，语速偏快，有停顿和语气词，不要播音腔。英文词按中国程序员的习惯念。' }) })
    if (!r.ok) throw new Error(say(await r.text()))
    writeFileSync(path, Buffer.from(await r.arrayBuffer()))
  }
  return readFileSync(path)
}

const FRAME = 24000 * 2 / 10 // 0.1 秒
function live(pcm, transcription) {
  return new Promise((ok, fail) => {
    const ws = new WebSocket('wss://api.openai.com/v1/realtime?intent=transcription', { headers: { authorization: `Bearer ${KEY}` } })
    const t0 = performance.now(), send = e => ws.send(JSON.stringify(e))
    let ready = 0, first = 0, released = 0, text = ''
    const die = why => { clearTimeout(timer); try { ws.close() } catch {} ; fail(new Error(say(why))) }
    const timer = setTimeout(() => die('等了 60 秒没有结果'), 60000)
    ws.onerror = e => die(e.message ?? '连不上')
    ws.onopen = () => send({ type: 'session.update', session: { type: 'transcription', audio: { input: { format: { type: 'audio/pcm', rate: 24000 }, transcription, turn_detection: null } } } })
    ws.onmessage = async m => {
      const e = JSON.parse(m.data)
      if (e.type === 'error') return die(JSON.stringify(e.error))
      if (e.type === 'session.updated' && !ready) {
        ready = performance.now()
        for (let i = 0; i < pcm.length; i += FRAME) {
          await sleep(Math.max(0, ready + i / FRAME * 100 - performance.now()))
          if (ws.readyState !== 1) return
          send({ type: 'input_audio_buffer.append', audio: pcm.subarray(i, i + FRAME).toString('base64') })
        }
        released = performance.now(); send({ type: 'input_audio_buffer.commit' })
      }
      if (e.type.endsWith('input_audio_transcription.delta')) { first ||= performance.now(); text += e.delta }
      if (e.type.endsWith('input_audio_transcription.completed')) {
        clearTimeout(timer); ws.close()
        ok({ text: e.transcript, connect: ready - t0, first: first - ready, wait: performance.now() - released, same: e.transcript.trim() === text.trim() })
      }
    }
  })
}

function wav(pcm) {
  const h = Buffer.alloc(44); h.write('RIFF'); h.writeUInt32LE(36 + pcm.length, 4); h.write('WAVEfmt ', 8); h.writeUInt32LE(16, 16); h.writeUInt16LE(1, 20); h.writeUInt16LE(1, 22)
  h.writeUInt32LE(24000, 24); h.writeUInt32LE(48000, 28); h.writeUInt16LE(2, 32); h.writeUInt16LE(16, 34); h.write('data', 36); h.writeUInt32LE(pcm.length, 40)
  return Buffer.concat([h, pcm])
}
async function file(pcm) {
  const form = new FormData(); form.set('model', 'gpt-transcribe'); form.set('file', new Blob([wav(pcm)]), 'say.wav'); form.set('prompt', prompt)
  for (const k of keywords) form.append('keywords[]', k)
  for (const l of ['zh', 'en']) form.append('languages[]', l)
  const t0 = performance.now(), r = await fetch('https://api.openai.com/v1/audio/transcriptions', { method: 'POST', headers: { authorization: `Bearer ${KEY}` }, body: form })
  if (!r.ok) throw new Error(say(await r.text()))
  return { text: (await r.json()).text, wait: performance.now() - t0 }
}
const hints = { prompt, keywords, languages: ['zh', 'en'] }
const SYSTEMS = {
  'live-minimal': p => live(p, { model: 'gpt-live-transcribe', delay: 'minimal', ...hints }),
  'live-low': p => live(p, { model: 'gpt-live-transcribe', delay: 'low', ...hints }),
  'live-medium': p => live(p, { model: 'gpt-live-transcribe', delay: 'medium', ...hints }),
  turn: p => live(p, { model: 'gpt-transcribe', ...hints }),
  file,
}

// 字错率：中文按字、英文按词算；标点、大小写、空格不算错
const units = s => s.toLowerCase().normalize('NFKC').match(/\p{Script=Han}|[a-z0-9]+/gu) ?? []
function distance(a, b) {
  let row = b.map((_, j) => j + 1); row.unshift(0)
  a.forEach((x, i) => { let diag = row[0]; row[0] = i + 1; b.forEach((y, j) => { const up = row[j + 1]; row[j + 1] = Math.min(up + 1, row[j] + 1, diag + (x !== y)); diag = up }) })
  return row[b.length]
}
const mid = (a, q = .5) => a.length ? Math.round(a.toSorted((x, y) => x - y)[Math.min(a.length - 1, Math.floor(a.length * q))]) : '无'

const rows = [], jobs = cases.flatMap((c, i) => o.systems.split(',').map(s => ({ c, i, s })))
await Promise.all(cases.map(speak))
await Promise.all(Array.from({ length: o.concurrency }, async () => {
  for (let j; (j = jobs.shift());) {
    const row = { id: j.c.id, system: j.s, want: j.c.say }
    try { Object.assign(row, await SYSTEMS[j.s](await speak(j.c, j.i))) } catch (e) { row.error = e.message }
    rows.push(row)
  }
}))
writeFileSync(`${o.dir}/rows.json`, JSON.stringify(rows, null, 1))
for (const s of o.systems.split(',')) {
  const mine = rows.filter(r => r.system === s), good = mine.filter(r => !r.error)
  let wrong = 0, total = 0, terms = 0, heard = 0
  for (const r of good) {
    const c = cases.find(c => c.id === r.id), w = units(c.say); wrong += distance(w, units(r.text)); total += w.length
    for (const t of c.terms ?? []) { terms++; if (units(r.text).join('').includes(units(t).join(''))) heard++ }
  }
  console.log(`${s}：${good.length}/${mine.length} 条，字错率 ${(wrong / total * 100).toFixed(1)}%，关键词 ${heard}/${terms}；松手后 ${mid(good.map(r => r.wait))}（95% ${mid(good.map(r => r.wait), .95)}）毫秒；第一个字 ${mid(good.filter(r => r.first > 0).map(r => r.first))} 毫秒；连接 ${mid(good.filter(r => r.connect).map(r => r.connect))} 毫秒`)
  for (const r of mine.filter(r => r.error).slice(0, 2)) console.log('  出错', r.id, r.error)
}
