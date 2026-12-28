//! 不用自己找密钥的两条路，都是打开浏览器登录，再由浏览器跳回本机的一个临时端口：
//! 用 ChatGPT 账号登录，花的是套餐里的用量；在 OpenRouter 点一下同意，它直接发一把密钥。
//!
//! ChatGPT 的登录凭据和密钥放在同一个地方。能续期的那份存着，每小时一换的那份只在内存里。

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use serde_json::{Value, json};

use crate::brand;
use crate::ear::base64;
use crate::pen::{Trouble, agent};
use crate::service::{OPENAI, PLAN};
use crate::vault;

const OPENAI_DOOR: &str = "https://auth.openai.com";
const OPENROUTER_DOOR: &str = "https://openrouter.ai";
/// 头一次登录时用的名字，登完会发一个这台电脑专用的。
const NEWCOMER: &str = "dynamic_agent_client";
/// 用套餐里的用量，要用户点头的就是这一条。
const SPEND: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// 等用户在浏览器里登录，最多等这么久。
const PATIENCE: Duration = Duration::from_secs(600);
/// 快到期就先换，不等它失效。
const EARLY: Duration = Duration::from_secs(120);
const CALLBACK: &str = "/auth/callback";

/// 记在系统里的。退出登录只抹掉 `refresh`：下次登录还是同一个登记，用户在 ChatGPT 里设的上限也还在。
#[derive(Clone, Debug, Default, PartialEq)]
struct Account {
    refresh: String,
    client: String,
    /// 这台电脑的编号，随机的，看不出是谁。
    host: String,
    subject: String,
}

impl Account {
    fn parse(kept: &str) -> Self {
        let kept: Value = serde_json::from_str(kept).unwrap_or_default();
        let word = |name: &str| kept[name].as_str().unwrap_or_default().to_owned();
        Self { refresh: word("refresh"), client: word("client"), host: word("host"), subject: word("subject") }
    }

    fn text(&self) -> String {
        json!({ "refresh": self.refresh, "client": self.client, "host": self.host, "subject": self.subject }).to_string()
    }
}

/// 存着的登录还能不能用。退出以后只剩登记，不算。
pub fn is_signed_in(kept: &str) -> bool {
    !Account::parse(kept).refresh.is_empty()
}

struct Ticket {
    token: String,
    since: SystemTime,
    until: SystemTime,
}

/// 登录着的 ChatGPT 账号。要用时给一张一小时内有效的票，快到期就自己换。
pub struct Plan {
    held: Mutex<(Account, Option<Ticket>)>,
    door: String,
    keep: Box<dyn Fn(&str) + Send + Sync>,
}

impl Plan {
    pub fn new(kept: &str) -> Self {
        Self {
            held: Mutex::new((Account::parse(kept), None)),
            door: OPENAI_DOOR.into(),
            keep: Box::new(|text| {
                if let Err(e) = vault::save(PLAN, text) {
                    log!("登录没存下来，下次要重新登：{e:?}");
                }
            }),
        }
    }

    fn held(&self) -> MutexGuard<'_, (Account, Option<Ticket>)> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 几个请求同时来要时，只换一次：旧的续期凭据换过就作废了。
    pub fn token(&self) -> Result<String, Trouble> {
        let mut held = self.held();
        if let Some(ticket) = &held.1
            && SystemTime::now() < ticket.until
        {
            return Ok(ticket.token.clone());
        }
        if held.0.refresh.is_empty() {
            return Err(Trouble::SignedOut);
        }
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", &held.0.client),
            ("refresh_token", &held.0.refresh),
            ("resource", OPENAI.address),
        ];
        match exchange(&self.door, &form) {
            Ok(got) => {
                if let Some(refresh) = got["refresh_token"].as_str() {
                    held.0.refresh = refresh.into();
                    (self.keep)(&held.0.text());
                }
                let ticket = ticket(&got).ok_or(Trouble::Theirs)?;
                let token = ticket.token.clone();
                held.1 = Some(ticket);
                Ok(token)
            }
            Err(Trouble::SignedOut) => {
                // 彻底失效了，留着也没用。登记还在，重新登录时接着用。
                held.0.refresh.clear();
                (self.keep)(&held.0.text());
                Err(Trouble::SignedOut)
            }
            Err(why) => Err(why),
        }
    }

    /// 对方说票不认了：扔掉，换一张再试。刚换过还不认，再换也没用。
    pub fn renew(&self) -> bool {
        let mut held = self.held();
        let stale = held.1.as_ref().is_some_and(|ticket| ticket.since.elapsed().is_ok_and(|age| age > Duration::from_secs(60)));
        if stale {
            held.1 = None;
        }
        stale
    }
}

fn ticket(got: &Value) -> Option<Ticket> {
    let since = SystemTime::now();
    let lasts = Duration::from_secs(got["expires_in"].as_u64().unwrap_or(3600)).saturating_sub(EARLY);
    Some(Ticket { token: got["access_token"].as_str()?.into(), since, until: since + lasts })
}

/// 退出登录：告诉 OpenAI 这份凭据作废，本机的也抹掉。返回对方有没有确认。
pub fn leave(kept: &str) -> (String, bool) {
    let account = Account::parse(kept);
    let form = [("token", account.refresh.as_str()), ("token_type_hint", "refresh_token"), ("client_id", &account.client)];
    let told = || {
        agent(OPENAI).post(format!("{OPENAI_DOOR}/api/accounts/oauth/revoke")).send_form(form).is_ok_and(|answer| answer.status() == 200)
    };
    let confirmed = account.refresh.is_empty() || told() || told();
    (Account { refresh: String::new(), ..account }.text(), confirmed)
}

/// 拿一样东西换凭据。
fn exchange(door: &str, form: &[(&str, &str)]) -> Result<Value, Trouble> {
    let sent = agent(OPENAI).post(format!("{door}/api/accounts/oauth/token")).send_form(form.iter().copied());
    let mut answer = sent.map_err(|_| Trouble::Offline)?;
    let status = answer.status().as_u16();
    let body: Value = serde_json::from_reader(answer.body_mut().as_reader().take(1 << 20)).unwrap_or_default();
    if status == 200 {
        return Ok(body);
    }
    let code = body["error"].as_str().or(body["error"]["code"].as_str()).unwrap_or_default();
    let ended = code == "invalid_grant" || code == "token_expired" || code.starts_with("refresh_token_") || code == "invalid_refresh_token";
    Err(if ended { Trouble::SignedOut } else { crate::pen::refused(status, code) })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    ChatGpt,
    OpenRouter,
}

/// 一次登录。随机数每次都换，别的网页冒充不了，截走跳回来的地址也没用。
pub struct Attempt {
    way: Way,
    door: String,
    listener: TcpListener,
    /// 要打开的网页。
    pub page: String,
    back: String,
    state: String,
    verifier: String,
    nonce: String,
    account: Account,
}

impl Attempt {
    pub fn new(way: Way) -> Result<Self, Trouble> {
        let known = if way == Way::ChatGpt { vault::raw(PLAN).unwrap_or_default() } else { String::new() };
        let door = if way == Way::ChatGpt { OPENAI_DOOR } else { OPENROUTER_DOOR };
        Self::at(door, way, &known)
    }

    fn at(door: &str, way: Way, known: &str) -> Result<Self, Trouble> {
        // 只在本机听，端口由系统挑一个空着的。
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| Trouble::Refused)?;
        listener.set_nonblocking(true).map_err(|_| Trouble::Refused)?;
        let port = listener.local_addr().map_err(|_| Trouble::Refused)?.port();
        let (state, verifier, nonce) = (random()?, random()?, random()?);
        let challenge = base64url(digest(&SHA256, verifier.as_bytes()).as_ref());
        let mut account = Account::parse(known);
        if account.host.is_empty() {
            account.host = format!("urn:uuid:{}", uuid()?);
        }
        // OpenRouter 按说明要写 localhost，OpenAI 只认 127.0.0.1。
        let back = format!("http://{}:{port}{CALLBACK}", if way == Way::ChatGpt { "127.0.0.1" } else { "localhost" });
        let mut asked = vec![("code_challenge_method", "S256"), ("code_challenge", &challenge), ("state", &state)];
        let path = match way {
            Way::ChatGpt => {
                let newcomer = account.client.is_empty();
                asked.extend([
                    ("client_id", if newcomer { NEWCOMER } else { &account.client }),
                    ("ext_agent_host_id", &account.host),
                    ("response_type", "code"),
                    ("redirect_uri", &back),
                    ("scope", SCOPES),
                    ("resource", OPENAI.address),
                    ("nonce", &nonce),
                ]);
                if newcomer {
                    asked.push(("agent_name_hint", brand::NAME));
                }
                "/api/accounts/authorize"
            }
            Way::OpenRouter => {
                asked.extend([("callback_url", back.as_str()), ("key_label", brand::NAME)]);
                "/auth"
            }
        };
        let asked: Vec<String> = asked.iter().map(|(name, value)| format!("{name}={}", escape(value))).collect();
        let page = format!("{door}{path}?{}", asked.join("&"));
        Ok(Self { way, door: door.into(), listener, page, back, state, verifier, nonce, account })
    }

    /// 等浏览器回来，返回要存的东西：登录凭据，或者一把密钥。`wanted` 说不要了就停。
    pub fn wait(mut self, wanted: &dyn Fn() -> bool) -> Result<String, Trouble> {
        let began = Instant::now();
        while wanted() {
            if began.elapsed() > PATIENCE {
                return Err(Trouble::Slow);
            }
            let Ok((mut wire, _)) = self.listener.accept() else {
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            let Some(said) = asked(&mut wire) else { continue };
            let word = |name: &str| said.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone()).unwrap_or_default();
            // 对不上号的不是我们等的那个，接着等。不能停，不然哪个网页都能搅黄登录。
            // OpenRouter 点了拒绝时，不带号回来。
            if word("state") != self.state && !(self.way == Way::OpenRouter && !word("error").is_empty()) {
                show(&mut wire, 400, t!("page.expired"), t!("page.expired_what"));
                continue;
            }
            let got = self.finish(&word("code"), &word("client_id"), &word("iss"));
            match got {
                Ok(_) => show(&mut wire, 200, t!("page.done"), t!("page.done_what")),
                Err(why) => show(&mut wire, 200, t!("page.failed"), why.say()),
            }
            return got;
        }
        Err(Trouble::NotAllowed)
    }

    fn finish(&mut self, code: &str, client: &str, issuer: &str) -> Result<String, Trouble> {
        if code.is_empty() {
            return Err(Trouble::NotAllowed);
        }
        if self.way == Way::OpenRouter {
            let body = json!({ "code": code, "code_verifier": self.verifier, "code_challenge_method": "S256" });
            let mut answer = agent(OPENAI).post(format!("{}/api/v1/auth/keys", self.door)).send_json(body).map_err(|_| Trouble::Offline)?;
            let body: Value = serde_json::from_reader(answer.body_mut().as_reader().take(1 << 20)).unwrap_or_default();
            return body["key"].as_str().map(str::to_owned).ok_or(Trouble::Refused);
        }
        // 头一次登录会发一个编号；以后再登，编号变了就不是同一个登记，不能收。
        if !issuer.is_empty() && issuer.trim_end_matches('/') != self.door
            || !self.account.client.is_empty() && !client.is_empty() && client != self.account.client
        {
            return Err(Trouble::Refused);
        }
        if self.account.client.is_empty() {
            self.account.client = client.into();
        }
        if self.account.client.is_empty() || self.account.client == NEWCOMER {
            return Err(Trouble::Refused);
        }
        let got = exchange(
            &self.door,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &self.account.client),
                ("code", code),
                ("code_verifier", &self.verifier),
                ("redirect_uri", &self.back),
                ("resource", OPENAI.address),
            ],
        )?;
        let mut answer = agent(OPENAI).get(format!("{}/.well-known/jwks.json", self.door)).call().map_err(|_| Trouble::Offline)?;
        let keys: Value = serde_json::from_reader(answer.body_mut().as_reader().take(1 << 20)).unwrap_or_default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs());
        let expected = Expected { issuer: &self.door, client: &self.account.client, nonce: &self.nonce, now };
        let subject = identity(got["id_token"].as_str().unwrap_or_default(), &keys, &expected).ok_or(Trouble::Refused)?;
        // 登录成功不等于同意用套餐。
        if !got["scope"].as_str().unwrap_or_default().split(' ').any(|scope| scope == SPEND) {
            return Err(Trouble::NotAllowed);
        }
        self.account.subject = subject;
        self.account.refresh = got["refresh_token"].as_str().ok_or(Trouble::Refused)?.into();
        Ok(self.account.text())
    }
}

struct Expected<'a> {
    issuer: &'a str,
    client: &'a str,
    nonce: &'a str,
    now: u64,
}

/// 核对身份凭据：OpenAI 签的，签给我们的，是这一次的，还没过期。返回账号的编号。
fn identity(token: &str, keys: &Value, expected: &Expected) -> Option<String> {
    let (signed, seal) = token.rsplit_once('.')?;
    let (head, body) = signed.split_once('.')?;
    let read = |part: &str| serde_json::from_slice::<Value>(&unbase64url(part)?).ok();
    let (head, claims) = (read(head)?, read(body)?);
    let key = keys["keys"].as_array()?.iter().find(|key| key["kid"] == head["kid"] && key["kty"] == "RSA")?;
    let number = |name: &str| unbase64url(key[name].as_str()?);
    let key = RsaPublicKeyComponents { n: number("n")?, e: number("e")? };
    key.verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &unbase64url(seal)?).ok()?;
    let ours = claims["aud"] == expected.client || claims["aud"].as_array().is_some_and(|all| all.iter().any(|one| one == expected.client));
    // 电脑的钟可能不准，差五分钟以内都算。
    let fresh = claims["exp"].as_u64()? + 300 > expected.now;
    let sound =
        head["alg"] == "RS256" && claims["iss"].as_str()?.trim_end_matches('/') == expected.issuer && claims["nonce"] == expected.nonce;
    (ours && fresh && sound).then(|| claims["sub"].as_str().map(str::to_owned))?
}

/// 读一次请求，返回地址后面带的那些。不是跳回来的那一页就回绝。
fn asked(wire: &mut TcpStream) -> Option<Vec<(String, String)>> {
    // 浏览器会提前多连一条，什么也不发，不能一直等它。
    wire.set_nonblocking(false).ok()?;
    wire.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    let (mut head, mut piece) = (Vec::new(), [0; 4096]);
    // 要读到空行为止。没读完就关掉，系统会当成出错，浏览器显示的是“连接已重置”，不是我们的那一页。
    while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < 32 << 10 {
        match wire.read(&mut piece) {
            Ok(0) => return None,
            Ok(n) => head.extend_from_slice(&piece[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    let line = String::from_utf8_lossy(&head).lines().next()?.to_owned();
    let address = line.strip_prefix("GET ")?.split(' ').next()?;
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    if path != CALLBACK {
        show(wire, 404, t!("page.nothing"), "");
        return None;
    }
    Some(query.split('&').filter_map(|pair| pair.split_once('=')).map(|(name, value)| (name.to_owned(), unescape(value))).collect())
}

/// 给浏览器的那一页，和朱批的纸条一个样子。地址里带着一次性的凭据，马上从地址栏抹掉。
fn show(wire: &mut TcpStream, status: u16, title: &str, more: &str) {
    let (lang, tab) = (crate::words::tag(), t!("page.title", title = title));
    let page = format!(
        "<!doctype html><html lang={lang}><meta charset=utf-8><meta name=viewport content='width=device-width'><title>{tab}</title>\
         <style>:root{{color-scheme:light dark}}body{{margin:0;min-height:100vh;display:grid;place-content:center;gap:10px;padding:24px;\
         background:light-dark(#eef1f3,#14191c);color:light-dark(#14191c,#eef2f4);font:16px/1.7 'Segoe UI','Microsoft YaHei UI',system-ui,sans-serif}}\
         h1{{margin:0;font-size:28px;font-weight:600}}h1::before{{content:'';display:block;width:36px;height:4px;margin-bottom:18px;background:#d8402b}}\
         p{{margin:0;opacity:.72}}</style><h1>{title}</h1><p>{more}</p><script>history.replaceState(null,'','/')</script></html>"
    );
    let _ = write!(
        wire,
        "HTTP/1.1 {status} OK\r\ncontent-type: text/html; charset=utf-8\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{page}",
        page.len()
    );
}

fn random() -> Result<String, Trouble> {
    let mut bytes = [0; 32];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| Trouble::Refused)?;
    Ok(base64url(&bytes))
}

fn uuid() -> Result<String, Trouble> {
    let mut b = [0; 16];
    aws_lc_rs::rand::fill(&mut b).map_err(|_| Trouble::Refused)?;
    (b[6], b[8]) = (b[6] & 0x0f | 0x40, b[8] & 0x3f | 0x80);
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

fn base64url(bytes: &[u8]) -> String {
    base64(bytes).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

fn unbase64url(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut held, mut bits) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0);
    for b in text.trim_end_matches('=').bytes() {
        let six = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        (held, bits) = (held << 6 | u32::from(six), bits + 6);
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

fn escape(text: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    text.bytes().map(|b| if safe(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn unescape(text: &str) -> String {
    let (mut out, mut rest) = (Vec::new(), text.as_bytes());
    while let [first, more @ ..] = rest {
        let hex = more.get(..2).filter(|_| *first == b'%').and_then(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok());
        rest = if hex.is_some() { &more[2..] } else { more };
        out.push(hex.unwrap_or(if *first == b'+' { b' ' } else { *first }));
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};

    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{KeyPair, RSA_PKCS1_SHA256, RsaKeyPair};

    use super::*;

    /// 冒充 OpenAI 的登录服务，收到的都交出来。`answer`：对每个请求回什么。
    fn door(answer: impl Fn(&str, &str) -> (u16, String) + Send + 'static) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            for wire in listener.incoming() {
                let mut wire = wire.unwrap();
                let (mut all, mut piece) = (Vec::new(), [0; 4096]);
                let (head, body) = loop {
                    let n = wire.read(&mut piece).unwrap();
                    all.extend_from_slice(&piece[..n]);
                    let text = String::from_utf8_lossy(&all).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length = head
                        .lines()
                        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ").map(|n| n.parse::<usize>().unwrap()));
                    if body.len() >= length.unwrap_or(0) {
                        break (head.to_owned(), body.to_owned());
                    }
                };
                let path = head.split(' ').nth(1).unwrap().to_owned();
                let (status, said) = answer(&path, &body);
                write!(wire, "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len()).unwrap();
                if tell.send(format!("{path} {body}")).is_err() {
                    return;
                }
            }
        });
        (address, told)
    }

    fn query(page: &str, name: &str) -> String {
        let (_, query) = page.split_once('?').unwrap();
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| unescape(value))
            .unwrap_or_default()
    }

    /// 像浏览器那样跳回来，返回看到的那一页。
    fn come_back(back: &str, with: &str) -> String {
        let (host, path) = back.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut wire = TcpStream::connect(host.replace("localhost", "127.0.0.1")).unwrap();
        write!(wire, "GET /{path}?{with} HTTP/1.1\r\n").unwrap();
        // 后半截晚到一点，也要看到完整的一页，而不是“连接已重置”。
        thread::sleep(Duration::from_millis(30));
        write!(wire, "host: {host}\r\n\r\n").unwrap();
        let mut page = String::new();
        wire.read_to_string(&mut page).unwrap();
        page
    }

    struct Signer(RsaKeyPair);

    impl Signer {
        fn new() -> Self {
            Self(RsaKeyPair::generate(KeySize::Rsa2048).unwrap())
        }

        fn keys(&self) -> Value {
            // 2048 位的公钥，两个数在固定的位置。
            let key = self.0.public_key().as_ref();
            assert_eq!(key.len(), 270);
            json!({ "keys": [{ "kty": "RSA", "kid": "k1", "alg": "RS256", "n": base64url(&key[9..265]), "e": base64url(&key[267..]) }] })
        }

        fn token(&self, claims: &Value) -> String {
            let part = |value: &Value| base64url(value.to_string().as_bytes());
            let signed = format!("{}.{}", part(&json!({ "alg": "RS256", "kid": "k1" })), part(claims));
            let mut seal = vec![0; self.0.public_modulus_len()];
            self.0.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut seal).unwrap();
            format!("{signed}.{}", base64url(&seal))
        }
    }

    #[test]
    fn a_forged_or_borrowed_identity_is_turned_away() {
        let (signer, stranger) = (Signer::new(), Signer::new());
        let claims = |change: &dyn Fn(&mut Value)| {
            let mut claims = json!({ "iss": "https://auth.openai.com", "aud": "oaiapp_1", "sub": "user-1", "exp": 2000, "nonce": "n" });
            change(&mut claims);
            claims
        };
        let expected = Expected { issuer: OPENAI_DOOR, client: "oaiapp_1", nonce: "n", now: 1000 };
        let check = |token: &str| identity(token, &signer.keys(), &expected);
        assert_eq!(check(&signer.token(&claims(&|_| {}))).as_deref(), Some("user-1"));
        assert_eq!(check(&signer.token(&claims(&|c| c["aud"] = json!(["other", "oaiapp_1"])))).as_deref(), Some("user-1"));
        for (name, value) in
            [("aud", json!("oaiapp_2")), ("nonce", json!("old")), ("iss", json!("https://evil.example")), ("exp", json!(600))]
        {
            assert_eq!(check(&signer.token(&claims(&|c| c[name] = value.clone()))), None, "{name} 不对也收了");
        }
        assert_eq!(check(&stranger.token(&claims(&|_| {}))), None, "别人签的");
        assert_eq!(check("not.a.token"), None);
    }

    /// 从打开网页到拿到能续期的凭据，全程走一遍。
    #[test]
    fn signing_in_brings_back_a_lasting_pass() {
        let signer = Arc::new(Signer::new());
        let nonce = Arc::new(Mutex::new(String::new()));
        let (seen, sign) = (nonce.clone(), signer.clone());
        let (issuer, known) = (Arc::new(Mutex::new(String::new())), Arc::new(Mutex::new(SCOPES.to_owned())));
        let (at, scopes) = (issuer.clone(), known.clone());
        let (address, told) = door(move |path, _| {
            if path.ends_with("jwks.json") {
                return (200, sign.keys().to_string());
            }
            let claims =
                json!({ "iss": *at.lock().unwrap(), "aud": "oaiapp_7", "sub": "user-1", "exp": u32::MAX, "nonce": *seen.lock().unwrap() });
            (200, json!({ "access_token": "a", "refresh_token": "r1", "expires_in": 3600, "scope": *scopes.lock().unwrap(), "id_token": sign.token(&claims) }).to_string())
        });
        *issuer.lock().unwrap() = address.clone();
        let sign_in = |known: &str, client: &str| {
            let attempt = Attempt::at(&address, Way::ChatGpt, known).unwrap();
            let page = attempt.page.clone();
            *nonce.lock().unwrap() = query(&page, "nonce");
            let (back, state) = (query(&page, "redirect_uri"), query(&page, "state"));
            let waiting = thread::spawn(move || attempt.wait(&|| true));
            assert!(come_back(&back, "code=stolen&state=wrong").contains("400"), "号对不上的不理");
            let shown = come_back(&back, &format!("code=c%2F1&state={state}&client_id={client}"));
            (page, waiting.join().unwrap(), shown)
        };

        let (page, got, shown) = sign_in("", "oaiapp_7");
        let kept = Account::parse(&got.unwrap());
        assert!(shown.contains("登录好了") && !shown.contains("c/1"));
        assert_eq!((kept.refresh.as_str(), kept.client.as_str(), kept.subject.as_str()), ("r1", "oaiapp_7", "user-1"));
        assert_eq!((query(&page, "client_id").as_str(), query(&page, "agent_name_hint").as_str()), (NEWCOMER, brand::NAME));
        assert_eq!((query(&page, "ext_agent_host_id"), query(&page, "scope").as_str()), (kept.host.clone(), SCOPES));
        assert!(
            kept.host.starts_with("urn:uuid:") && kept.host.len() == 45 && query(&page, "redirect_uri").starts_with("http://127.0.0.1:")
        );
        let sent = told.recv().unwrap();
        assert!(sent.contains("code=c%2F1") && sent.contains("client_id=oaiapp_7"), "{sent}");
        let verifier = sent.split("code_verifier=").nth(1).unwrap().split('&').next().unwrap();
        assert_eq!(base64url(digest(&SHA256, verifier.as_bytes()).as_ref()), query(&page, "code_challenge"));

        // 退出以后再登录，还是同一个登记，不再报名字。
        let left = Account { refresh: String::new(), ..kept.clone() }.text();
        assert!(!is_signed_in(&left) && is_signed_in(&kept.text()));
        let (page, got, _) = sign_in(&left, "");
        assert_eq!(
            (query(&page, "client_id").as_str(), query(&page, "agent_name_hint").as_str(), query(&page, "ext_agent_host_id")),
            ("oaiapp_7", "", kept.host.clone())
        );
        assert_eq!(Account::parse(&got.unwrap()), kept);
        assert_eq!(sign_in(&left, "oaiapp_8").1, Err(Trouble::Refused), "换了登记的不收");
        *known.lock().unwrap() = "openid email".into();
        assert_eq!(sign_in("", "oaiapp_7").1, Err(Trouble::NotAllowed), "没同意用套餐，不能算接上");
    }

    #[test]
    fn saying_no_in_the_browser_ends_it() {
        let attempt = Attempt::at("http://127.0.0.1:1", Way::ChatGpt, "").unwrap();
        let (back, state) = (query(&attempt.page, "redirect_uri"), query(&attempt.page, "state"));
        let waiting = thread::spawn(move || attempt.wait(&|| true));
        assert!(come_back(&back, &format!("error=access_denied&state={state}")).contains("没有同意"));
        assert_eq!(waiting.join().unwrap(), Err(Trouble::NotAllowed));
    }

    #[test]
    fn one_press_on_openrouter_brings_a_key() {
        let (address, told) = door(|_, _| (200, json!({ "key": "sk-or-v1-new" }).to_string()));
        let attempt = Attempt::at(&address, Way::OpenRouter, "").unwrap();
        let (back, state) = (query(&attempt.page, "callback_url"), query(&attempt.page, "state"));
        let waiting = thread::spawn(move || attempt.wait(&|| true));
        come_back(&back, &format!("code=c&state={state}"));
        assert_eq!(waiting.join().unwrap().as_deref(), Ok("sk-or-v1-new"));
        assert!(told.recv().unwrap().starts_with("/api/v1/auth/keys"));
    }

    fn plan(door: String) -> (Plan, Arc<Mutex<Vec<String>>>) {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let seen = kept.clone();
        let account = Account { refresh: "r1".into(), client: "oaiapp_7".into(), host: "h".into(), subject: "s".into() };
        let keep = Box::new(move |text: &str| seen.lock().unwrap().push(Account::parse(text).refresh));
        (Plan { held: Mutex::new((account, None)), door, keep }, kept)
    }

    #[test]
    fn a_ticket_is_changed_once_even_when_many_ask() {
        let (address, told) = door(|_, _| (200, json!({ "access_token": "a", "refresh_token": "r2", "expires_in": 3600 }).to_string()));
        let (plan, kept) = plan(address);
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert_eq!(plan.token().as_deref(), Ok("a")));
            }
        });
        assert!(told.recv().unwrap().contains("refresh_token=r1"));
        assert_eq!(*kept.lock().unwrap(), ["r2"], "新的马上存，旧的已经作废了");
        assert!(told.try_recv().is_err() && !plan.renew(), "刚换过的，再换也没用");
    }

    #[test]
    fn an_ended_login_asks_to_sign_in_again_but_a_bad_line_does_not() {
        let (address, _told) = door(|_, _| (400, json!({ "error": "invalid_grant" }).to_string()));
        let (ended, kept) = plan(address);
        assert_eq!((ended.token(), ended.token()), (Err(Trouble::SignedOut), Err(Trouble::SignedOut)));
        assert_eq!(*kept.lock().unwrap(), [""]);
        let (address, _told) = door(|_, _| (503, String::new()));
        let (down, kept) = plan(address);
        assert_eq!(down.token(), Err(Trouble::Theirs));
        let (gone, _) = plan("http://127.0.0.1:1".into());
        assert_eq!(gone.token(), Err(Trouble::Offline));
        assert!(kept.lock().unwrap().is_empty() && down.held().0.refresh == "r1", "断网不能把登录弄没");
    }
}
