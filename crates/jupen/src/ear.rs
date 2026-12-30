//! 听：把录到的声音边录边送给 OpenAI，文字边听边出来。
//!
//! 用 gpt-live-transcribe。24 句中英混说的合成录音里字错率 0.7%，松手后约 0.8 秒听完，见 `evals/voice.mjs`。

use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt;
use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::{HandshakeError, Message, WebSocket};

use crate::pen::{Trouble, refused};

#[cfg(not(target_os = "macos"))]
pub mod here;

/// Mac 用系统自己的听写，不下载模型。
#[cfg(target_os = "macos")]
pub mod here {
    use super::{Receiver, State, Trouble};

    pub fn state() -> State {
        State::Unable
    }

    pub fn ready() -> bool {
        false
    }

    pub fn pretend(_: State) {}

    pub fn listen(_: &[String], _: &Receiver<Vec<i16>>, _: &mut dyn FnMut(&str) -> bool) -> Result<String, Trouble> {
        Err(Trouble::NoEars)
    }

    pub fn fetch(_: impl Fn()) -> Result<(), &'static str> {
        Ok(())
    }

    pub fn remove() {}
}

/// 在本机听写的模型现在怎么样。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 这台电脑带不动，或者用不着。
    Unable,
    Missing,
    /// 正在下载，到了百分之几。
    Getting(u8),
    Ready,
}

const HOST: &str = "api.openai.com";
const MODEL: &str = "gpt-live-transcribe";
const CONNECT: Duration = Duration::from_secs(10);
/// 说完以后，最多等这么久。
const PATIENCE: Duration = Duration::from_secs(12);
/// 不说话的连接留这么久。
const SPARE: Duration = Duration::from_secs(60);
/// 比这还短就是误碰，不值得问。24 kHz，约 0.3 秒。
const SHORTEST: usize = 7200;

type Wire = WebSocket<StreamOwned<ClientConnection, TcpStream>>;

/// 连一次要一秒多，所以先连好放着，用完也留一会儿：接着说怎么改时，马上就能听。
/// 不说话的连接不计费，也不会送出任何声音。
#[derive(Default)]
pub struct Ear(Arc<Mutex<Option<(Wire, Instant)>>>);

/// 送出去多少、听到了什么。连接断了重来时整个清掉。
#[derive(Default)]
struct Progress {
    sent: usize,
    text: String,
    finished: Option<Instant>,
}

impl Ear {
    /// 趁用户还没开口，先连上。
    pub fn warm_up(&self, key: &str) {
        if self.take().map(|wire| self.keep(wire)).is_none()
            && let Ok(wire) = connect(key)
        {
            self.keep(wire);
        }
    }

    fn take(&self) -> Option<Wire> {
        let (wire, since) = self.0.lock().ok()?.take()?;
        (since.elapsed() < SPARE).then_some(wire)
    }

    fn keep(&self, wire: Wire) {
        if let Ok(mut spare) = self.0.lock() {
            *spare = Some((wire, Instant::now()));
        }
        // 一直没用上就断开，不白占着。
        let spare = self.0.clone();
        thread::spawn(move || {
            thread::sleep(SPARE);
            if let Ok(mut spare) = spare.lock()
                && spare.as_ref().is_some_and(|(_, since)| since.elapsed() >= SPARE)
            {
                *spare = None;
            }
        });
    }

    /// 听一段话。`sound` 断开就是说完了。`hear` 收到到目前为止的文字，返回 `false` 就不听了。
    /// 什么也没听到时，返回空的。
    pub fn listen(
        &self,
        key: &str,
        words: &[String],
        sound: &Receiver<Vec<i16>>,
        hear: &mut dyn FnMut(&str) -> bool,
    ) -> Result<String, Trouble> {
        // 说过的都留着，直到听完：放着的连接可能早断了，重连以后从头再送，一个字也不丢。
        let mut said: Vec<Vec<i16>> = Vec::new();
        if let Some(mut wire) = self.take() {
            match attend(&mut wire, words, sound, &mut said, hear) {
                Err(Trouble::CutOff) => {}
                Ok(text) => {
                    self.keep(wire);
                    return Ok(text);
                }
                Err(why) => return Err(why),
            }
        }
        let mut wire = connect(key)?;
        let text = attend(&mut wire, words, sound, &mut said, hear)?;
        self.keep(wire);
        Ok(text)
    }
}

fn attend(
    wire: &mut Wire,
    words: &[String],
    sound: &Receiver<Vec<i16>>,
    said: &mut Vec<Vec<i16>>,
    hear: &mut dyn FnMut(&str) -> bool,
) -> Result<String, Trouble> {
    let mut now = Progress::default();
    if !words.is_empty() {
        // 连接是提前接好的，用户的词可能刚记下。
        send(wire, &session(words))?;
    }
    // 上一段中途不听了的话，那头还留着半截声音。
    send(wire, &json!({ "type": "input_audio_buffer.clear" }))?;
    loop {
        let over = loop {
            match sound.try_recv() {
                Ok(piece) => said.push(piece),
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        for piece in &said[now.sent..] {
            let bytes: Vec<u8> = piece.iter().flat_map(|s| s.to_le_bytes()).collect();
            send(wire, &json!({ "type": "input_audio_buffer.append", "audio": base64(&bytes) }))?;
        }
        now.sent = said.len();
        if over && now.finished.is_none() {
            if said.iter().map(Vec::len).sum::<usize>() < SHORTEST {
                return Ok(String::new());
            }
            send(wire, &json!({ "type": "input_audio_buffer.commit" }))?;
            now.finished = Some(Instant::now());
        }
        if now.finished.is_some_and(|since| since.elapsed() > PATIENCE) {
            return Err(Trouble::Slow);
        }
        let message = match wire.read() {
            Ok(Message::Text(message)) => message,
            Ok(Message::Close(_)) => return Err(Trouble::CutOff),
            Ok(_) => continue,
            // 这一小会儿没有消息，回去接着送声音。
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if !hear(&now.text) {
                    return Ok(String::new());
                }
                continue;
            }
            Err(_) => return Err(Trouble::CutOff),
        };
        let event: Value = serde_json::from_str(message.as_str()).unwrap_or_default();
        match event["type"].as_str().unwrap_or_default() {
            "conversation.item.input_audio_transcription.delta" => {
                now.text.push_str(event["delta"].as_str().unwrap_or_default());
                if !hear(&now.text) {
                    return Ok(String::new());
                }
            }
            "conversation.item.input_audio_transcription.completed" if now.finished.is_some() => {
                return Ok(event["transcript"].as_str().unwrap_or(&now.text).trim().to_owned());
            }
            "conversation.item.input_audio_transcription.failed" => return Err(Trouble::Theirs),
            "error" => return Err(refused(400, event["error"]["code"].as_str().unwrap_or_default())),
            _ => {}
        }
    }
}

fn send(wire: &mut Wire, event: &Value) -> Result<(), Trouble> {
    wire.send(Message::text(event.to_string())).map_err(|_| Trouble::CutOff)
}

fn connect(key: &str) -> Result<Wire, Trouble> {
    let line = line().map_err(|e| if e.kind() == ErrorKind::TimedOut { Trouble::Slow } else { Trouble::Offline })?;
    let _ = line.set_nodelay(true);
    let _ = line.set_read_timeout(Some(CONNECT));
    let _ = line.set_write_timeout(Some(CONNECT));
    // 不写明用哪套加密，依赖里有两套时会直接崩。
    let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .and_then(BuilderVerifierExt::with_platform_verifier)
        .map_err(|_| Trouble::Offline)?
        .with_no_client_auth();
    let name = ServerName::try_from(HOST).map_err(|_| Trouble::Offline)?;
    let secure = ClientConnection::new(Arc::new(config), name).map_err(|_| Trouble::Offline)?;

    let mut request = format!("wss://{HOST}/v1/realtime?intent=transcription").into_client_request().map_err(|_| Trouble::Refused)?;
    let token = format!("Bearer {key}").parse().map_err(|_| Trouble::BadKey)?;
    request.headers_mut().insert("Authorization", token);
    let (mut wire, _) = tungstenite::client(request, StreamOwned::new(secure, line)).map_err(|e| match e {
        HandshakeError::Failure(tungstenite::Error::Http(answer)) => {
            let why: Value = answer.body().as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
            refused(answer.status().as_u16(), why["error"]["code"].as_str().unwrap_or_default())
        }
        HandshakeError::Interrupted(_) => Trouble::Slow,
        HandshakeError::Failure(_) => Trouble::Offline,
    })?;
    // 一条线既要送声音又要收文字，所以每次只等一小会儿。
    let _ = wire.get_ref().sock.set_read_timeout(Some(Duration::from_millis(10)));
    send(&mut wire, &session(&[]))?;
    Ok(wire)
}

/// `words`：用户自己的词，提示它们可能出现，听得更准。
fn session(words: &[String]) -> Value {
    let mut transcription = json!({
        "model": MODEL,
        "delay": "low",
        "languages": ["zh", "en"],
        "prompt": "一个人用普通话口述要发出去的消息，可能夹着英文术语。",
    });
    if !words.is_empty() {
        transcription["keywords"] = json!(words);
    }
    json!({ "type": "session.update", "session": { "type": "transcription", "audio": { "input": {
        "format": { "type": "audio/pcm", "rate": 24000 },
        "transcription": transcription,
        "turn_detection": null,
    } } } })
}

/// 连到 OpenAI。系统设了代理就走代理，和写译文时一样。
fn line() -> io::Result<TcpStream> {
    let proxy = ureq::Proxy::try_from_env().filter(|p| !HOST_URI.with(|uri| p.is_no_proxy(uri)));
    let Some(proxy) = proxy else { return dial(HOST, 443) };
    let mut line = dial(proxy.host(), proxy.port())?;
    line.set_read_timeout(Some(CONNECT))?;
    let login = match (proxy.username(), proxy.password()) {
        (Some(name), password) => {
            let pair = format!("{name}:{}", password.unwrap_or_default());
            format!("Proxy-Authorization: Basic {}\r\n", base64(pair.as_bytes()))
        }
        _ => String::new(),
    };
    write!(line, "CONNECT {HOST}:443 HTTP/1.1\r\nHost: {HOST}:443\r\n{login}\r\n")?;
    // 一个字节一个字节地读，免得把后面加密的内容也读走。
    let (mut answer, mut byte) = (Vec::new(), [0]);
    while !answer.ends_with(b"\r\n\r\n") && answer.len() < 8 << 10 {
        line.read_exact(&mut byte)?;
        answer.push(byte[0]);
    }
    let accepted = answer.split(|b| *b == b' ').nth(1) == Some(b"200");
    if accepted { Ok(line) } else { Err(io::Error::other("代理不让连")) }
}

thread_local! {
    static HOST_URI: ureq::http::Uri = ureq::http::Uri::from_static("https://api.openai.com");
}

fn dial(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::from(ErrorKind::NotFound);
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, CONNECT) {
            Ok(line) => return Ok(line),
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let all = three.iter().fold(0u32, |all, b| all << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..4 {
            let letter = LETTERS[(all >> (18 - 6 * i) & 63) as usize] as char;
            out.push(if i <= three.len() { letter } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        let of = |s: &str| base64(s.as_bytes());
        assert_eq!([of(""), of("f"), of("fo"), of("foo"), of("foob")], ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }

    /// 用假密钥真的连一次，不花钱：`cargo test -p jupen -- --ignored`。
    #[test]
    #[ignore = "要联网"]
    fn a_wrong_key_is_turned_away_here_too() {
        let (_sound, inbox) = mpsc::channel();
        assert_eq!(Ear::default().listen("sk-not-a-real-key", &["灰度发布".into()], &inbox, &mut |_| true), Err(Trouble::BadKey));
    }

    /// 按说话的速度送两遍录音，第二遍用留下的连接。
    /// 要 OPENAI_API_KEY，和 JUPEN_SOUND：24 kHz 单声道 16 位的文件。
    #[test]
    #[ignore = "要联网，花不到一美分"]
    fn it_hears_a_recording() {
        let (Ok(key), Ok(path)) = (std::env::var("OPENAI_API_KEY"), std::env::var("JUPEN_SOUND")) else { return };
        let samples: Vec<i16> = std::fs::read(path).unwrap().as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        let ear = Ear::default();
        for _ in 0..2 {
            let (sound, inbox) = mpsc::channel();
            let (began, samples) = (Instant::now(), samples.clone());
            let speaking = thread::spawn(move || {
                for (i, piece) in samples.chunks(1200).enumerate() {
                    let due = began + Duration::from_millis(50 * i as u64);
                    thread::sleep(due.saturating_duration_since(Instant::now()));
                    sound.send(piece.to_vec()).unwrap();
                }
                Instant::now()
            });
            let mut first = None;
            let text = ear.listen(&key, &["灰度发布".into(), "staged rollout".into()], &inbox, &mut |so_far| {
                if !so_far.is_empty() {
                    first.get_or_insert_with(|| began.elapsed());
                }
                true
            });
            let released = speaking.join().unwrap();
            println!("第一个字 {:?}，说完后又等 {:?}：{text:?}", first, released.elapsed());
            assert!(text.is_ok_and(|text| !text.is_empty()));
        }
    }
}
