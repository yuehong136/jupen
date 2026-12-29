// 松手以后，听到的字比“听完了”早多久到齐？等到句末有标点就提前写，用得上几句、省多久
// 用法：node ahead.mjs --dir <voice.mjs 念好的录音> [--quiet 300]，quiet 是说完到松手隔多少毫秒
import { readFileSync } from 'node:fs'
import { at, args, readJson } from './lib.mjs'

const o = args({ dir: '', quiet: 300, concurrency: 8 }), KEY = process.env.OPENAI_API_KEY
if (!KEY || !o.dir) { console.error('要设 OPENAI_API_KEY，并用 --dir 指定放录音的目录'); process.exit(1) }
const { prompt, cases } = readJson(at('voice-cases.json')), sleep = ms => new Promise(r => setTimeout(r, ms))
const FRAME = 24000 * 2 / 10 // 0.1 秒

// 去掉录音末尾的静音，再补上规定的那么长
function trim(pcm) {
  let end = pcm.length - 2
  while (end > 0 && Math.abs(pcm.readInt16LE(end)) < 350) end -= 2
  return Buffer.concat([pcm.subarray(0, end + 2), Buffer.alloc(48 * o.quiet)])
}

// 请求和 crates/jupen/src/ear.rs 一样
function listen(pcm) {
  return new Promise((ok, fail) => {
    const ws = new WebSocket('wss://api.openai.com/v1/realtime?intent=transcription', { headers: { authorization: `Bearer ${KEY}` } }), send = e => ws.send(JSON.stringify(e))
    const seen = [], transcription = { model: 'gpt-live-transcribe', delay: 'low', prompt, languages: ['zh', 'en'] }
    let ready = 0, released = 0, text = ''
    const die = why => { clearTimeout(timer); ws.close(); fail(new Error(why)) }, timer = setTimeout(() => die('等了 40 秒没有结果'), 40000)
    ws.onerror = () => die('连不上')
    ws.onopen = () => send({ type: 'session.update', session: { type: 'transcription', audio: { input: { format: { type: 'audio/pcm', rate: 24000 }, transcription, turn_detection: null } } } })
    ws.onmessage = async m => {
      const e = JSON.parse(m.data), now = performance.now()
      if (e.type === 'error') return die(e.error?.code ?? '出错了')
      if (e.type === 'session.updated' && !ready) {
        ready = now
        for (let i = 0; i < pcm.length; i += FRAME) {
          await sleep(Math.max(0, ready + i / FRAME * 100 - performance.now()))
          send({ type: 'input_audio_buffer.append', audio: pcm.subarray(i, i + FRAME).toString('base64') })
        }
        await sleep(Math.max(0, ready + pcm.length / 48 - performance.now()))
        released = performance.now(); send({ type: 'input_audio_buffer.commit' })
      }
      if (e.type.endsWith('input_audio_transcription.delta')) { text += e.delta; seen.push([now, text]) }
      if (e.type.endsWith('input_audio_transcription.completed')) { clearTimeout(timer); ws.close(); ok({ seen, released, done: now, final: e.transcript.trim() }) }
    }
  })
}

const rows = [], jobs = [...cases]
await Promise.all(Array.from({ length: o.concurrency }, async () => {
  for (let c; (c = jobs.shift());) try { rows.push(await listen(trim(readFileSync(`${o.dir}/${c.id}.pcm`)))) } catch (e) { console.log('  出错', c.id, e.message) }
}))
const mid = (a, q = .5) => a.length ? Math.round(a.toSorted((x, y) => x - y)[Math.floor(a.length * q)]) : '无'
console.log(`说完 ${o.quiet} 毫秒后松手，${rows.length} 条，松手到听完 ${mid(rows.map(r => r.done - r.released))} 毫秒`)
for (const [name, whole] of [['每变一次就写', () => true], ['句末有标点才写', t => /[。？！….?!]$/.test(t.trim())]]) {
  let starts = 0, hits = 0
  const saved = rows.map(r => {
    // 松手时已经听到的，也算一次
    const before = r.seen.filter(([t]) => t <= r.released).at(-1), after = r.seen.filter(([t]) => t > r.released)
    const tries = [...(before ? [[r.released, before[1]]] : []), ...after].filter(([, t]) => whole(t)), last = tries.at(-1), good = last?.[1].trim() === r.final
    starts += tries.length; hits += good
    return good ? r.done - last[0] : 0
  })
  console.log(`  ${name}：一句写 ${(starts / rows.length).toFixed(1)} 次，用得上 ${hits} 条，早 ${mid(saved)} 毫秒（25% ${mid(saved, .25)}，75% ${mid(saved, .75)}）`)
}
