//! 在这台电脑上听：不联网、不花钱，声音不出电脑。接的服务不会听写时靠它，会听写的也可以换成它。
//!
//! 用 Qwen3-ASR 0.6B。35 句真人的中英混说里它错 13.0%，OpenAI 的实时听写错 12.2%，见 `evals/findings.md`。
//! 没有单独的开关：模型下载了就用，删掉就不用。Mac 有系统自己的听写，不用这个。

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{Context, SHA256};
use transcribe_cpp::{Backend, Error, Model, ModelOptions, RunOptions, Session, SessionOptions};
use ureq::tls::{RootCerts, TlsConfig};

use super::State;
use crate::brand;
use crate::pen::Trouble;

const NAME: &str = "Qwen3-ASR-0.6B-Q8_0.gguf";
const SIZE: u64 = 850_423_456;
const SUM: &str = "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8";
/// 同一个文件，原来的和国内的镜像。哪边快用哪边，下完都照 `SUM` 核对。
const SOURCES: [&str; 2] = [
    "https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/resolve/7e7c69a577fa2725dfedbe34b5e999336e30a19b/",
    "https://modelscope.cn/models/ardsfsw/qwen3-asr-0.6b-q8/resolve/master/",
];
/// 先从每一边拿这么多，比谁快。
const TASTE: usize = 1 << 20;
/// 断了就接着下，最多试这么多次。
const TRIES: usize = 6;

/// 录音的采样率，和模型要的。
const FROM: usize = 24_000;
const TO: usize = 16_000;
/// 比这还短就是误碰，约 0.3 秒。
const SHORTEST: usize = FROM * 3 / 10;
/// 一帧 20 毫秒。
const FRAME: usize = FROM / 50;
/// 停 0.3 秒就趁空听。这个模型一遍要 0.35 秒，再加录音长度的五分之一，中途停不下来：
/// 定时重听的话，松手时多半正忙着听没用的半截，比什么都不做等得还久。
const PAUSE: usize = 15;
/// 说满 2.5 秒，到了停顿就定下来，不然话越长，最后一遍越久。
const ENOUGH: usize = 125;
/// 一口气说了 7 秒，挑后半截里最轻的地方切。
const LONG: usize = 350;
/// 模型装进内存要占一个多 GB，用完留这么久，接着说时不用再装。
const SPARE: Duration = Duration::from_secs(60);

const IDLE: u8 = u8::MAX;
static GETTING: AtomicU8 = AtomicU8::new(IDLE);
static STOP: AtomicBool = AtomicBool::new(false);
static READY: Mutex<Option<bool>> = Mutex::new(None);
static EARS: Mutex<Option<(Session, Instant)>> = Mutex::new(None);

fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
thread_local! {
    /// 测试一起跑，各看各的，也不去看这台电脑上到底有没有。
    static PRETEND: std::cell::Cell<State> = const { std::cell::Cell::new(State::Missing) };
}

/// 截图和测试时不看这台电脑上到底下载了没有。
pub fn pretend(state: State) {
    #[cfg(test)]
    PRETEND.set(state);
    let (percent, ready) = if let State::Getting(percent) = state { (percent, false) } else { (IDLE, state == State::Ready) };
    GETTING.store(percent, Ordering::SeqCst);
    *hold(&READY) = Some(ready);
}

/// 画界面时常问，只看一次文件，下载和删除时再改。
pub fn state() -> State {
    if !able() {
        return State::Unable;
    }
    #[cfg(test)]
    return PRETEND.get();
    #[cfg(not(test))]
    match GETTING.load(Ordering::SeqCst) {
        IDLE if *hold(&READY).get_or_insert_with(|| file().is_some_and(|file| whole(&file))) => State::Ready,
        IDLE => State::Missing,
        percent => State::Getting(percent),
    }
}

pub fn ready() -> bool {
    state() == State::Ready
}

/// 引擎是照这几样指令编的，见 `.cargo/config.toml`。Windows 11 认的处理器都有，老一些的 Linux 电脑可能没有。
fn able() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        static ABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ABLE.get_or_init(|| {
            use std::arch::is_x86_feature_detected as has;
            has!("avx2") && has!("fma") && has!("f16c") && has!("bmi2")
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// 自动测试不看这台电脑上下载过没有。
fn file() -> Option<PathBuf> {
    if cfg!(test) { std::env::var_os("JUPEN_EARS").map(Into::into) } else { Some(folder()?.join(NAME)) }
}

fn folder() -> Option<PathBuf> {
    Some(brand::spare_folder()?.join("ears"))
}

fn whole(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|about| about.len() == SIZE)
}

// ---- 听 ----

/// 听一段话。`sound` 断开就是说完了。`hear` 收到到目前为止的文字，返回 `false` 就不听了。
/// 什么也没听到时，返回空的。
pub fn listen(words: &[String], sound: &Receiver<Vec<i16>>, hear: &mut dyn FnMut(&str) -> bool) -> Result<String, Trouble> {
    // 别的程序占满处理器时，要慢一半多。
    let _hurry = platform::Hurry::up();
    let (ask, asked) = mpsc::channel::<Vec<i16>>();
    let (answer, answers) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(move || {
            // 用户说话的时候装模型，不用他等。
            let mut session = match ears() {
                Ok(session) => session,
                Err(why) => return drop(answer.send(Err(why))),
            };
            for part in asked {
                if answer.send(hear_part(&mut session, &part, words)).is_err() {
                    break;
                }
            }
            keep(session);
        });
        let heard = follow(sound, hear, &ask, &answers);
        drop(ask);
        heard
    })
}

type Answer = Result<String, Trouble>;

/// 边收声音边听，用户停一下就出一截字。
fn follow(
    sound: &Receiver<Vec<i16>>,
    hear: &mut dyn FnMut(&str) -> bool,
    ask: &Sender<Vec<i16>>,
    answers: &Receiver<Answer>,
) -> Result<String, Trouble> {
    let (mut said, mut over) = (Said::default(), false);
    // 定下来的文字，和它到第几帧为止。
    let (mut settled, mut from) = (String::new(), 0);
    // 后面的文字，和听到了第几帧。
    let (mut last, mut covered) = (String::new(), 0);
    // 正在听的这一遍到第几帧，听完算不算定下来。
    let mut pass: Option<(usize, bool)> = None;
    loop {
        if !over {
            match sound.recv_timeout(Duration::from_millis(20)) {
                Ok(piece) => std::iter::once(piece).chain(sound.try_iter()).for_each(|piece| said.take(&piece)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => over = true,
            }
        }
        if over && said.samples.len() < SHORTEST || !hear(&said.join(&settled, &last, from)) {
            return Ok(String::new());
        }
        if let Some((to, settles)) = pass {
            let heard = match answers.try_recv() {
                Ok(answer) => answer?,
                Err(TryRecvError::Empty) if over => answers.recv().map_err(|_| Trouble::EarsBroken)??,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => return Err(Trouble::EarsBroken),
            };
            (last, covered, pass) = (heard, to, None);
            if settles {
                settled = said.join(&settled, &last, from);
                (last, from) = (String::new(), to);
            }
        }
        let all = said.loud.len();
        let next = if over { (!said.quiet(covered, all)).then_some((all, false)) } else { said.next(from, covered) };
        if let Some((to, _)) = next {
            // 最后不满一帧的零头也带上。
            let end = if over { said.samples.len() } else { to * FRAME };
            // 耳朵没装起来时那头已经走了，为什么没装起来，在 `answers` 里。
            let _ = ask.send(said.samples[from * FRAME..end].to_vec());
            pass = next;
        } else if over {
            return Ok(said.join(&settled, &last, from));
        }
    }
}

/// 说过的话，和每一帧有多响。
#[derive(Default)]
struct Said {
    samples: Vec<i16>,
    loud: Vec<f32>,
}

impl Said {
    fn take(&mut self, piece: &[i16]) {
        self.samples.extend(piece);
        let done = self.loud.len() * FRAME;
        self.loud.extend(self.samples[done..].as_chunks::<FRAME>().0.iter().map(|frame| {
            let power: f32 = frame.iter().map(|s| f32::from(*s).powi(2)).sum();
            (power / FRAME as f32).sqrt()
        }));
    }

    /// 比这还轻就算没声音，要比这个人说话轻得多。多响算说话，取靠前的而不是最响的，磕一下桌子不算。
    /// 周围一直吵的话，哪里都不算没声音，宁可多听一遍。
    fn hush(&self) -> f32 {
        let mut all = self.loud.clone();
        all.sort_by(|a, b| b.total_cmp(a));
        (all.get(all.len() / 10).copied().unwrap_or_default() / 20.0).max(100.0)
    }

    fn quiet(&self, from: usize, to: usize) -> bool {
        let hush = self.hush();
        self.loud[from..to].iter().all(|loud| *loud < hush)
    }

    /// 接下来该听到第几帧，听完算不算定下来。`from`：前面的已经定了；`covered`：听到过这里。
    fn next(&self, from: usize, covered: usize) -> Option<(usize, bool)> {
        let all = self.loud.len();
        if all < covered + PAUSE || self.quiet(covered, all) {
            return None;
        }
        if self.quiet(all - PAUSE, all) {
            return Some((all, all - from >= ENOUGH));
        }
        // 刚停过的地方离得太近，切了也不划算，所以只看后半截；最后几帧可能正说到一半。
        let tail = from.max(all.saturating_sub(LONG / 2))..all - PAUSE;
        let softest = || tail.min_by(|a, b| self.loud[*a].total_cmp(&self.loud[*b]));
        (all - from >= LONG).then(softest).flatten().map(|at| (at, true))
    }

    /// 前面定下来的，接上后面的。中文直接连着写，两边都是英文才空一格。
    /// 听一截写一截，每一截末尾都是句号；只停了一下的，其实是逗号。
    fn join(&self, before: &str, after: &str, at: usize) -> String {
        let hush = self.hush();
        let still = |loud: &&f32| **loud < hush;
        let pause = self.loud[..at].iter().rev().take_while(still).count() + self.loud[at..].iter().take_while(still).count();
        let (before, comma) = match before.strip_suffix('。') {
            Some(rest) if !after.is_empty() && pause < 2 * PAUSE => (rest, "，"),
            _ => (before, ""),
        };
        let words = |c: char| c.is_ascii_alphanumeric();
        let space = comma.is_empty() && before.ends_with(|c: char| c.is_ascii_graphic()) && after.starts_with(words);
        format!("{before}{comma}{}{after}", if space { " " } else { "" })
    }
}

fn hear_part(session: &mut Session, part: &[i16], words: &[String]) -> Answer {
    // 不说明是中文，含糊的一句会被听成泰文。夹着的英文照样听得出。
    let options = RunOptions { language: Some("zh".into()), vocabulary: words.to_vec(), ..RunOptions::default() };
    match session.run(&to_16k(part), &options) {
        Ok(heard) => Ok(heard.text.trim().to_owned()),
        // 太长或者来回重复，听到多少算多少。
        Err(Error::OutputTruncated { partial: Some(heard), .. } | Error::OutputRepetition { partial: Some(heard), .. }) => {
            Ok(heard.text.trim().to_owned())
        }
        Err(_) => Err(Trouble::EarsBroken),
    }
}

fn ears() -> Result<Session, Trouble> {
    if let Some((session, _)) = hold(&EARS).take() {
        return Ok(session);
    }
    let file = file().filter(|file| whole(file)).ok_or(Trouble::NoEars)?;
    transcribe_cpp::disable_logging();
    let began = Instant::now();
    // 有几个真正的核就用几个，超线程只会更慢。八核上用八个比六个快一成左右，忙起来也是。
    let cores = thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 8);
    let session = Model::load_with(&file, &ModelOptions { backend: Backend::Cpu, ..ModelOptions::default() })
        .and_then(|model| model.session_with(&SessionOptions { n_threads: cores as i32, ..SessionOptions::default() }));
    log!("本机听写装好了没有：{}，{} 毫秒", session.is_ok(), began.elapsed().as_millis());
    session.map_err(|_| Trouble::EarsBroken)
}

/// 留一会儿，一直没用上就从内存里拿掉。
fn keep(session: Session) {
    *hold(&EARS) = Some((session, Instant::now()));
    thread::spawn(|| {
        thread::sleep(SPARE);
        let mut spare = hold(&EARS);
        if spare.as_ref().is_some_and(|(_, since)| since.elapsed() >= SPARE) {
            *spare = None;
        }
    });
}

/// 24 kHz 变 16 kHz：先滤掉装不下的高音，再每一格半取一个点。
fn to_16k(said: &[i16]) -> Vec<f32> {
    use std::f64::consts::PI;
    const REACH: usize = 24;
    const CUT: f64 = TO as f64 / FROM as f64;
    // 取的点不是正好落在一个采样上，就是在两个的正中间。
    let taps = [0.0, 0.5].map(|half| {
        std::array::from_fn::<f32, { 2 * REACH + 1 }, _>(|i| {
            let x = REACH as f64 + half - i as f64;
            let wave = if x == 0.0 { CUT } else { (PI * CUT * x).sin() / (PI * x) };
            (wave * (0.5 + 0.5 * (PI * x / (REACH + 1) as f64).cos())) as f32
        })
    });
    (0..said.len() * TO / FROM)
        .map(|n| {
            let at = n * 3 / 2;
            let (near, skip) = (at.saturating_sub(REACH), REACH.saturating_sub(at));
            let sum: f32 = taps[n % 2][skip..].iter().zip(&said[near..]).map(|(tap, s)| tap * f32::from(*s)).sum();
            sum / 32768.0
        })
        .collect()
}

// ---- 下载 ----

/// 下载，每到新的百分之几就说一声。已经在下了就什么也不做。没下成时，返回给用户看的原因。
pub fn fetch(tell: impl Fn()) -> Result<(), &'static str> {
    if GETTING.compare_exchange(IDLE, 0, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Ok(());
    }
    STOP.store(false, Ordering::SeqCst);
    tell();
    let done = file().ok_or(t!("ears.no_room")).and_then(|file| {
        let sources = SOURCES.map(|source| format!("{source}{NAME}"));
        download(&file, &sources, SIZE, SUM, &mut |percent| {
            if GETTING.swap(percent, Ordering::SeqCst) != percent {
                tell();
            }
            !STOP.load(Ordering::SeqCst)
        })
    });
    *hold(&READY) = None;
    GETTING.store(IDLE, Ordering::SeqCst);
    tell();
    done
}

/// 删掉，正在下就不下了。以后又想要，再下就是。
pub fn remove() {
    STOP.store(true, Ordering::SeqCst);
    // 还装在内存里的话，Windows 不让删。
    *hold(&EARS) = None;
    if let Some(folder) = folder().filter(|_| !cfg!(test)) {
        let _ = fs::remove_dir_all(folder);
    }
    *hold(&READY) = None;
}

/// `go_on` 收到百分之几，返回 `false` 就不下了，下了一半的也不留。
fn download(file: &Path, sources: &[String], size: u64, sum: &str, go_on: &mut dyn FnMut(u8) -> bool) -> Result<(), &'static str> {
    let no_room = |_: io::Error| t!("ears.no_room");
    let part = file.with_extension("part");
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(no_room)?;
    }
    let mut out = OpenOptions::new().read(true).append(true).create(true).open(&part).map_err(no_room)?;
    let (mut hash, mut got, mut piece) = (Context::new(&SHA256), 0u64, vec![0; 256 << 10]);
    // 上次没下完就退出了，接着下。
    loop {
        let n = out.read(&mut piece).map_err(no_room)?;
        if n == 0 {
            break;
        }
        hash.update(&piece[..n]);
        got += n as u64;
    }
    let mut tries = 0;
    let mut why = t!("ears.offline");
    while got < size && tries < TRIES {
        let before = got;
        if let Some(mut body) = fastest(sources, got) {
            why = t!("ears.cut");
            while let Ok(n @ 1..) = body.read(&mut piece) {
                hash.update(&piece[..n]);
                out.write_all(&piece[..n]).map_err(no_room)?;
                got += n as u64;
                if !go_on((got * 100 / size).min(99) as u8) {
                    drop(out);
                    let _ = fs::remove_file(&part);
                    return Ok(());
                }
            }
        }
        // 只要还在往前走，就不算白试。
        if got - before > TASTE as u64 {
            tries = 0;
        } else {
            tries += 1;
            thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 500 << tries }));
        }
    }
    if got < size {
        return Err(why);
    }
    out.sync_all().map_err(no_room)?;
    drop(out);
    if got != size || crate::update::hex(hash.finish().as_ref()) != sum {
        let _ = fs::remove_file(&part);
        return Err(t!("ears.mismatch"));
    }
    fs::rename(&part, file).map_err(no_room)
}

/// 几处一起要，谁先送来头一兆就用谁。从第 `from` 个字节起。
fn fastest(sources: &[String], from: u64) -> Option<impl Read + use<>> {
    let (send, first) = mpsc::channel();
    for source in sources {
        let (send, source) = (send.clone(), source.clone());
        thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .https_only(!source.starts_with("http://127.0.0.1:"))
                .timeout_connect(Some(Duration::from_secs(10)))
                // 半路没了动静，或者慢下来了，过一会儿重新比一次。
                .timeout_recv_body(Some(Duration::from_secs(60)))
                .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
                .build()
                .into();
            let Ok(answer) = agent.get(&source).header("range", format!("bytes={from}-")).call() else { return };
            // 不肯从中间给的，接上去就错了。
            if from > 0 && answer.status() != 206 {
                return;
            }
            let mut body = answer.into_body().into_reader();
            let mut taste = Vec::with_capacity(TASTE);
            if body.by_ref().take(TASTE as u64).read_to_end(&mut taste).is_ok() || !taste.is_empty() {
                let _ = send.send(io::Cursor::new(taste).chain(body));
            }
        });
    }
    drop(send);
    first.recv().ok()
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// `seconds` 秒这么响的声音，24 kHz。
    fn tone(hz: f64, loud: f64, seconds: f64) -> Vec<i16> {
        (0..(seconds * FROM as f64) as usize).map(|n| (loud * (n as f64 * hz * std::f64::consts::TAU / FROM as f64).sin()) as i16).collect()
    }

    #[test]
    fn speech_survives_the_change_of_rate_and_the_hiss_does_not() {
        let power = |sound: &[f32]| (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32).sqrt();
        let voice = to_16k(&tone(1_000.0, 16_384.0, 1.0));
        assert_eq!(voice.len(), TO);
        // 一秒还是一千个来回，响度也没变。
        let turns = voice.windows(2).filter(|two| two[0] < 0.0 && two[1] >= 0.0).count();
        assert!((998..=1001).contains(&turns), "{turns}");
        assert!((power(&voice) - 0.3536).abs() < 0.01, "{}", power(&voice));
        // 16 kHz 里装不下 10 kHz，不滤掉就会变成 6 kHz 的怪声。
        assert!(power(&to_16k(&tone(10_000.0, 16_384.0, 1.0))) < 0.01);
        assert!(to_16k(&[]).is_empty());
    }

    fn said(parts: &[Vec<i16>]) -> Said {
        let mut said = Said::default();
        // 录音送来的长短不会正好是一帧。
        parts.concat().chunks(700).for_each(|piece| said.take(piece));
        said
    }

    fn talk(seconds: f64) -> Vec<i16> {
        tone(200.0, 8_000.0, seconds)
    }

    fn still(seconds: f64) -> Vec<i16> {
        vec![0; (seconds * FROM as f64) as usize]
    }

    #[test]
    fn it_listens_when_the_speaker_pauses_and_not_before() {
        assert_eq!(said(&[talk(2.0)]).next(0, 0), None, "话没停，先不听");
        assert_eq!(said(&[talk(2.0), still(0.2)]).next(0, 0), None, "字和字之间的空当不算");
        assert_eq!(said(&[talk(2.0), still(0.4)]).next(0, 0), Some((120, false)), "短的先写出来看看");
        assert_eq!(said(&[talk(3.0), still(0.4)]).next(0, 0), Some((170, true)), "够长就定下来");
        assert_eq!(said(&[talk(3.0), still(2.0)]).next(150, 160), None, "听过了，又一直没再说");
        assert_eq!(said(&[still(3.0)]).next(0, 0), None, "一句话都没说");
    }

    #[test]
    fn a_breathless_speech_is_cut_at_its_softest_moment() {
        let soft = tone(200.0, 2_000.0, 0.1);
        assert_eq!(said(&[talk(5.0), soft.clone(), talk(1.0)]).next(0, 0), None);
        let (cut, settles) = said(&[talk(5.0), soft, talk(2.5)]).next(0, 0).unwrap();
        assert!(settles && (250..255).contains(&cut), "{cut}");
    }

    #[test]
    fn silence_is_told_from_speech_by_how_loud_this_speaker_is() {
        let soft = tone(200.0, 1_500.0, 1.0);
        let whisper = said(&[tone(200.0, 32_000.0, 0.04), soft, tone(200.0, 60.0, 1.0)]);
        assert!(!whisper.quiet(2, 52), "磕一下桌子，不会让后面的轻声细语都算成没声音");
        assert!(whisper.quiet(53, 102));
    }

    #[test]
    fn pieces_join_the_way_people_write() {
        let (brief, long) = (said(&[talk(1.0), still(0.4), talk(1.0)]), said(&[talk(1.0), still(1.0), talk(1.0)]));
        assert_eq!(brief.join("先看下日志。", "再重启。", 60), "先看下日志，再重启。", "只停了一下");
        assert_eq!(long.join("先看下日志。", "再重启。", 60), "先看下日志。再重启。");
        assert_eq!(brief.join("先看下日志。", "", 60), "先看下日志。");
        assert_eq!(brief.join("merge the", "PR now", 60), "merge the PR now");
        assert_eq!(brief.join("", "你好", 0), "你好");
    }

    /// 本机的下载站。`cuts`：前几次送到一半就断。返回地址，和一共被要过几次。
    fn site(body: Vec<u8>, cuts: usize) -> (String, Arc<AtomicUsize>) {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/ears", door.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        thread::spawn(move || {
            for wire in door.incoming() {
                let (mut wire, mut head, mut byte) = (wire.unwrap(), Vec::new(), [0]);
                while !head.ends_with(b"\r\n\r\n") && wire.read(&mut byte).unwrap_or(0) > 0 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let from: usize = head.split("bytes=").nth(1).unwrap().split('-').next().unwrap().parse().unwrap();
                let rest = &body[from..];
                let cut = count.fetch_add(1, Ordering::SeqCst) < cuts;
                let _ = write!(wire, "HTTP/1.1 206 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", rest.len());
                let _ = wire.write_all(&rest[..if cut { rest.len() / 2 } else { rest.len() }]);
            }
        });
        (address, asked)
    }

    fn sum(body: &[u8]) -> String {
        crate::update::hex(aws_lc_rs::digest::digest(&SHA256, body).as_ref())
    }

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("jupen-ears-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder.join("model.gguf")
    }

    #[test]
    fn a_download_that_breaks_off_picks_up_where_it_stopped() {
        let body: Vec<u8> = (0..5_000_000u32).map(|n| (n / 7) as u8).collect();
        let (address, asked) = site(body.clone(), 2);
        let file = scratch("resume");
        let mut seen = Vec::new();
        let done = download(&file, &[address], body.len() as u64, &sum(&body), &mut |percent| {
            seen.push(percent);
            true
        });
        assert_eq!(done, Ok(()));
        assert!(fs::read(&file).unwrap() == body);
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        assert!(seen.is_sorted() && seen[0] > 0, "百分比只往前走");
        assert!(!file.with_extension("part").exists());
        let _ = fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_wrong_file_is_never_kept() {
        let body = vec![7; 100_000];
        let file = scratch("wrong");
        let done = download(&file, &[site(body.clone(), 0).0], body.len() as u64, SUM, &mut |_| true);
        assert_eq!(done, Err(t!("ears.mismatch")));
        assert!(!file.exists() && !file.with_extension("part").exists());
        let _ = fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn stopping_leaves_nothing_behind_and_no_site_says_so() {
        let body = vec![7; 3_000_000];
        let file = scratch("stop");
        assert_eq!(download(&file, &[site(body.clone(), 0).0], body.len() as u64, &sum(&body), &mut |_| false), Ok(()));
        assert!(!file.exists() && !file.with_extension("part").exists());
        // 接了电话就挂。
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let rude = [format!("http://{}/ears", door.local_addr().unwrap())];
        thread::spawn(move || door.incoming().for_each(drop));
        assert_eq!(download(&file, &rude, 10, SUM, &mut |_| true), Err(t!("ears.offline")));
        let _ = fs::remove_dir_all(file.parent().unwrap());
    }

    /// 真的下一遍，850 MB。`JUPEN_FETCH` 是放哪个文件夹。半路关掉再跑一次，就是接着下。
    #[test]
    #[ignore = "要联网，850 MB"]
    fn the_real_file_is_still_there_and_still_the_same() {
        let file = PathBuf::from(std::env::var_os("JUPEN_FETCH").expect("JUPEN_FETCH")).join(NAME);
        let (began, mut shown) = (Instant::now(), u8::MAX);
        let done = download(&file, &SOURCES.map(|source| format!("{source}{NAME}")), SIZE, SUM, &mut |percent| {
            if percent != shown && (shown == u8::MAX || percent % 10 == 0) {
                println!("{percent}%，{} 毫秒", began.elapsed().as_millis());
            }
            shown = percent;
            true
        });
        println!("{done:?}，{} 秒", began.elapsed().as_secs());
        assert!(done.is_ok() && whole(&file));
    }

    /// 这个进程占了多少内存，MB。
    #[cfg(windows)]
    fn memory() -> u64 {
        let of = format!("PID eq {}", std::process::id());
        let told = std::process::Command::new("tasklist").args(["/fo", "csv", "/nh", "/fi", &of]).output().unwrap().stdout;
        let told = String::from_utf8_lossy(&told).into_owned();
        let last = told.trim().rsplit("\",\"").next().unwrap();
        last.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap() / 1024
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "要一分多钟。用 JUPEN_EARS 指明模型"]
    fn a_minute_after_the_last_word_the_memory_is_given_back() {
        let hear = || {
            let (send, sound) = mpsc::channel();
            send.send(talk(1.0)).unwrap();
            drop(send);
            let began = Instant::now();
            listen(&[], &sound, &mut |_| true).unwrap();
            began.elapsed().as_millis()
        };
        let before = memory();
        let (first, second, during) = (hear(), hear(), memory());
        thread::sleep(SPARE + Duration::from_secs(3));
        let after = memory();
        println!("内存 {before} → {during} → {after} MB；第一次 {first} 毫秒，接着说 {second} 毫秒，过后再说 {} 毫秒", hear());
        assert!(during > before + 500, "模型没装进来");
        assert!(after < before + 150, "没还回去");
    }

    /// 照说话的快慢把录音放给它听，量松手后等多久。
    /// `JUPEN_EARS` 是模型，`JUPEN_SAID` 是放 24 kHz 录音（.pcm）的文件夹，`JUPEN_WORDS` 是空格隔开的词。
    #[test]
    #[ignore = "要模型和录音"]
    fn it_hears_recordings() {
        let folder = PathBuf::from(std::env::var_os("JUPEN_SAID").expect("JUPEN_SAID"));
        let words: Vec<String> = std::env::var("JUPEN_WORDS").unwrap_or_default().split_whitespace().map(Into::into).collect();
        let mut files: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
        files.retain(|file| file.extension().is_some_and(|kind| kind == "pcm"));
        files.sort();
        for file in files {
            let said: Vec<i16> = fs::read(&file).unwrap().as_chunks::<2>().0.iter().map(|two| i16::from_le_bytes(*two)).collect();
            let seconds = said.len() as f64 / FROM as f64;
            let (send, sound) = mpsc::channel();
            let player = thread::spawn(move || {
                for piece in said.chunks(FROM / 20) {
                    send.send(piece.to_vec()).unwrap();
                    thread::sleep(Duration::from_millis(50));
                }
                Instant::now()
            });
            let (began, mut first, mut before, mut changes) = (Instant::now(), None, String::new(), 0);
            let text = listen(&words, &sound, &mut |so_far| {
                if so_far != before {
                    first.get_or_insert(began.elapsed().as_millis());
                    (before, changes) = (so_far.to_owned(), changes + 1);
                }
                true
            });
            let waited = player.join().unwrap().elapsed().as_millis();
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            println!(
                "{}",
                serde_json::json!({ "name": name, "seconds": seconds, "wait": waited, "first": first, "changes": changes, "text": text.unwrap() })
            );
        }
    }
}
