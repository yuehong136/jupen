//! 用 Mac 自带的听写听中文。接的服务自己不会听时用它：不要密钥，不花钱，先在本机听。
//!
//! 有三处要当心：没有 `NSSpeechRecognitionUsageDescription` 就去问用户，系统会直接结束我们；
//! 说话中间停顿以后，它给的文字会从头开始，前面的要自己留着；
//! 第一次用中文时，系统要现下识别包，约半分钟。这期间它可能一个字也不给，也不报错。

use std::ptr;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_avf_audio::{AVAudioCommonFormat, AVAudioFormat, AVAudioPCMBuffer};
use objc2_foundation::{NSArray, NSBundle, NSError, NSLocale, NSOperationQueue, NSString, ns_string};
use objc2_speech::{
    SFSpeechAudioBufferRecognitionRequest, SFSpeechRecognitionResult, SFSpeechRecognizer, SFSpeechRecognizerAuthorizationStatus as Permit,
};

pub use crate::common::Deaf;
use crate::common::RATE;

/// 第一次用时系统会问用户，等他答。
const ANSWER: Duration = Duration::from_secs(60);
/// 说完以后，最多等这么久。
const PATIENCE: Duration = Duration::from_secs(8);
/// 说完了却还一个字也没有，等这么久就换一处听。能听的话，边说边就有字了。
const SILENT: Duration = Duration::from_secs(3);
/// 等系统把识别包下载好，最多等这么久。
const DOWNLOAD: Duration = Duration::from_secs(40);
/// 比这还短就是误碰。约 0.3 秒。
const SHORTEST: usize = RATE as usize * 3 / 10;

enum Heard {
    /// 到目前为止的文字，这句完了没有，全完了没有。
    Words(String, bool, bool),
    /// 一个字也没听到。
    Nothing,
    Failed(Deaf),
}

fn recognizer() -> Option<Retained<SFSpeechRecognizer>> {
    let chinese = NSLocale::initWithLocaleIdentifier(NSLocale::alloc(), ns_string!("zh-CN"));
    unsafe { SFSpeechRecognizer::initWithLocale(SFSpeechRecognizer::alloc(), &chinese) }
}

/// 识别包在不在本机。
fn here(recognizer: &SFSpeechRecognizer) -> bool {
    unsafe { recognizer.supportsOnDeviceRecognition() }
}

/// 这台 Mac 听不听得了中文。画界面时常问，只查一次。
pub fn able() -> bool {
    static ABLE: OnceLock<bool> = OnceLock::new();
    *ABLE.get_or_init(|| {
        let explained = NSBundle::mainBundle().objectForInfoDictionaryKey(ns_string!("NSSpeechRecognitionUsageDescription")).is_some();
        // 问一声能不能在本机听，系统就会去下载识别包，等用户开口时多半已经好了。
        explained
            && recognizer().is_some_and(|recognizer| {
                let _ = here(&recognizer);
                true
            })
    })
}

/// 听一段话。`sound` 断开就是说完了。`hear` 收到到目前为止的文字，返回 `false` 就不听了。
/// 什么也没听到时，返回空的。
pub fn listen(words: &[String], sound: &Receiver<Vec<i16>>, hear: &mut dyn FnMut(&str) -> bool) -> Result<String, Deaf> {
    if !able() {
        return Err(Deaf::Unable);
    }
    permitted()?;
    let ready = || recognizer().is_some_and(|recognizer| here(&recognizer));
    // 换一处听时，把已经录下的从头给它，用户不用重说。
    let mut spoken = Vec::new();
    let local = ready();
    let mut heard = autoreleasepool(|_| attend(words, local, sound, &mut spoken, hear));
    if heard == Err(Deaf::Broken) && local {
        heard = autoreleasepool(|_| attend(words, false, sound, &mut spoken, hear));
    } else if heard == Err(Deaf::Broken) {
        let since = Instant::now();
        while !ready() {
            if since.elapsed() > DOWNLOAD {
                return heard;
            }
            if !hear("") {
                return Ok(String::new());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        heard = autoreleasepool(|_| attend(words, true, sound, &mut spoken, hear));
    }
    heard
}

fn permitted() -> Result<(), Deaf> {
    let mut permit = unsafe { SFSpeechRecognizer::authorizationStatus() };
    if permit == Permit::NotDetermined {
        let (tell, told) = mpsc::channel();
        let answer = RcBlock::new(move |permit: Permit| {
            let _ = tell.send(permit);
        });
        // SAFETY: `able` 看过用途说明写了，问用户不会被系统结束掉。
        unsafe { SFSpeechRecognizer::requestAuthorization(&answer) };
        permit = told.recv_timeout(ANSWER).unwrap_or(Permit::Denied);
    }
    if permit == Permit::Authorized { Ok(()) } else { Err(Deaf::Blocked) }
}

/// `local` 是只在本机听。`spoken` 是到现在为止录下的，换一处听的时候从头给它。
fn attend(
    words: &[String],
    local: bool,
    sound: &Receiver<Vec<i16>>,
    spoken: &mut Vec<i16>,
    hear: &mut dyn FnMut(&str) -> bool,
) -> Result<String, Deaf> {
    let recognizer = recognizer().ok_or(Deaf::Unable)?;
    let (tell, told) = mpsc::channel();
    let answer = RcBlock::new(move |result: *mut SFSpeechRecognitionResult, error: *mut NSError| {
        // SAFETY: 系统给的要么是空，要么在叫完之前一直有效。
        unsafe {
            if let Some(result) = result.as_ref() {
                let words = result.bestTranscription().formattedString().to_string();
                let _ = tell.send(Heard::Words(words, result.speechRecognitionMetadata().is_some(), result.isFinal()));
            }
            if let Some(error) = error.as_ref() {
                let _ = tell.send(why(&error.domain().to_string(), error.code()));
            }
        }
    });
    // SAFETY: 都是刚建好的对象，按文档用。结果在它自己的队列上来，不占主线程。
    let (request, format, task) = unsafe {
        recognizer.setQueue(&NSOperationQueue::new());
        let request = SFSpeechAudioBufferRecognitionRequest::new();
        request.setShouldReportPartialResults(true);
        request.setAddsPunctuation(true);
        request.setRequiresOnDeviceRecognition(local);
        let words: Vec<_> = words.iter().map(|word| NSString::from_str(word)).collect();
        request.setContextualStrings(&NSArray::from_retained_slice(&words));
        let format = AVAudioFormat::initWithCommonFormat_sampleRate_channels_interleaved(
            AVAudioFormat::alloc(),
            AVAudioCommonFormat::PCMFormatInt16,
            f64::from(RATE),
            1,
            false,
        )
        .ok_or(Deaf::Broken)?;
        let task = recognizer.recognitionTaskWithRequest_resultHandler(&request, &answer);
        (request, format, task)
    };

    let mut text = Passage::default();
    println!("听写：{}", if local { "在本机听" } else { "交给苹果听" });
    let mut finished = None::<Instant>;
    append(&request, &format, spoken);
    loop {
        while finished.is_none() {
            match sound.try_recv() {
                Ok(piece) => {
                    append(&request, &format, &piece);
                    spoken.extend(piece);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) if spoken.len() < SHORTEST => {
                    unsafe { task.cancel() };
                    return Ok(String::new());
                }
                Err(TryRecvError::Disconnected) => {
                    unsafe { request.endAudio() };
                    finished = Some(Instant::now());
                }
            }
        }
        match told.recv_timeout(Duration::from_millis(40)) {
            Ok(Heard::Words(words, ended, last)) => {
                text.hear(words, ended);
                if last {
                    return Ok(text.whole());
                }
            }
            Ok(Heard::Nothing) => return Ok(text.whole()),
            Ok(Heard::Failed(why)) => return if text.is_empty() { Err(why) } else { Ok(text.whole()) },
            Err(_) => {}
        }
        if !hear(&text.whole()) {
            unsafe { task.cancel() };
            return Ok(String::new());
        }
        let patience = if text.is_empty() { SILENT } else { PATIENCE };
        if finished.is_some_and(|since| since.elapsed() > patience) {
            unsafe { task.cancel() };
            return if text.is_empty() { Err(Deaf::Broken) } else { Ok(text.whole()) };
        }
    }
}

fn append(request: &SFSpeechAudioBufferRecognitionRequest, format: &AVAudioFormat, sound: &[i16]) {
    let Ok(length) = u32::try_from(sound.len()) else { return };
    // SAFETY: 格式是 16 位单声道，第 0 道正好放得下 `length` 个采样。
    unsafe {
        let Some(buffer) = AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), format, length) else { return };
        let to = buffer.int16ChannelData();
        if to.is_null() {
            return;
        }
        ptr::copy_nonoverlapping(sound.as_ptr(), (*to).as_ptr(), sound.len());
        buffer.setFrameLength(length);
        request.appendAudioPCMBuffer(&buffer);
    }
}

fn why(domain: &str, code: isize) -> Heard {
    match (domain, code) {
        ("kAFAssistantErrorDomain", 1110) => Heard::Nothing,
        // “Siri 和听写都关着”。
        ("kLSRErrorDomain", 201) => Heard::Failed(Deaf::Off),
        _ => {
            // 只记编号，没有用户说的话。
            println!("系统的听写报错：{domain} {code}");
            Heard::Failed(Deaf::Broken)
        }
    }
}

/// 攒起来的一段话。系统在停顿以后会把文字清掉重来。
#[derive(Default)]
struct Passage {
    kept: String,
    now: String,
    /// 上一次来的是一句的结尾。
    ended: bool,
}

impl Passage {
    fn hear(&mut self, words: String, ended: bool) {
        if words.is_empty() {
            return;
        }
        let (before, after) = (self.now.chars().count(), words.chars().count());
        let same = self.now.chars().zip(words.chars()).take_while(|(a, b)| a == b).count();
        // 改几个字还是同一句；几乎没有一样的，又变短了一大截，就是重来了。
        if same * 2 < before && (self.ended || after * 2 <= before) {
            self.kept = self.whole();
        }
        self.now = words;
        self.ended = ended;
    }

    fn whole(&self) -> String {
        let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii() && !c.is_whitespace());
        let gap = if latin(self.kept.chars().last()) && latin(self.now.chars().next()) { " " } else { "" };
        format!("{}{gap}{}", self.kept, self.now)
    }

    fn is_empty(&self) -> bool {
        self.kept.is_empty() && self.now.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(pieces: &[(&str, bool)]) -> String {
        let mut text = Passage::default();
        for (words, ended) in pieces {
            text.hear((*words).to_owned(), *ended);
        }
        text.whole()
    }

    #[test]
    fn pausing_does_not_lose_what_was_said() {
        assert_eq!(heard(&[("今天", false), ("今天先不上线。", true), ("等", false), ("等测完再说", false)]), "今天先不上线。等测完再说");
        assert_eq!(heard(&[("今天先不上线", false), ("等", false), ("等测完再说", false)]), "今天先不上线等测完再说");
        assert_eq!(heard(&[("先看 PR", true), ("OK", false)]), "先看 PR OK");
    }

    #[test]
    fn a_correction_replaces_the_words() {
        assert_eq!(heard(&[("上县", false), ("上线", false), ("上线之前", true), ("上线之前，先测", false)]), "上线之前，先测");
    }
}
