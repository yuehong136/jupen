//! 有新版就悄悄下载好，等用户走开了自己换上，回来已经是新的。想马上用，点一下也行，约一秒。
//! 正开着纸条、开着设置、有话还没写进去，都不换。一直没等到空，下次启动时换。
//!
//! 更新地址和公钥在编译时给，源码里没有。没给就不检查更新，自己从源码编译的就是这样。
//!
//! 只认签名：清单用 Ed25519 签过，新程序的大小和 SHA-256 写在清单里。服务器被人动了手脚，也换不上假的。
//!
//! Mac 上换的是整个 `Jupen.app`。每一版都用同一张证书签名（`scripts/sign.mjs`），系统给过的授权就还在；密钥由旧版亲手交给新版，见 `update/keys.rs`。
//!
//! 下载完先让新程序自己报一次版本号，打不开的不换。这一步在后台做：杀毒软件头一次见到它要扫好几秒，不能等到换的时候。

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Once, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{Context, SHA256};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde_json::{Value, json};
use ureq::tls::{RootCerts, TlsConfig};

use crate::brand;
use keys::Keys;

#[path = "update/keys.rs"]
pub mod keys;

/// 清单的网址，比如 `https://example.com/jupen/latest.json`。
const FEED: Option<&str> = option_env!("JUPEN_UPDATE_URL");
/// 公钥，64 个十六进制字。
const KEY: Option<&str> = option_env!("JUPEN_UPDATE_KEY");
/// 签名时加在前面，免得别处签的东西被拿来冒充清单。
const SEAL: &str = "jupen update v1\n";
const PLATFORM: &str = match (std::env::consts::OS.as_bytes(), cfg!(target_arch = "aarch64")) {
    (b"windows", true) => "windows-aarch64",
    (b"windows", false) => "windows-x86_64",
    (b"macos", true) => "macos-aarch64",
    (b"macos", false) => "macos-x86_64",
    (_, true) => "linux-aarch64",
    (_, false) => "linux-x86_64",
};
/// 刚启动时先忙正事。
const FIRST_LOOK: Duration = Duration::from_secs(if brand::TRIAL { 2 } else { 15 });
const EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// 比这还大就不对劲了。
const BIGGEST: u64 = 400 << 20;
/// 键盘鼠标这么久没动，就当用户走开了。锁了屏不用等。
const AWAY: Duration = Duration::from_secs(5 * 60);
/// 上一句英文还可能要找回来，它只在内存里，这么久以内不换。
pub const LAST_MATTERS: Duration = Duration::from_secs(if brand::TRIAL { 0 } else { 30 * 60 });
const GLANCE: Duration = Duration::from_secs(if brand::TRIAL { 1 } else { 30 });
/// 换上以后要接着的：暂停着，或者是趁用户不在换的，别弹窗口出来。
pub const PAUSED: &str = "--paused";
pub const UNSEEN: &str = "--unseen";
/// 换上了哪一版、改了什么。新版启动时读，用户看过就删。
const ARRIVED: &str = "arrived.json";
/// 上一版先留着，用户看过改了什么、没说要换回去再删。
const PREVIOUS: &str = if cfg!(target_os = "macos") { "previous.app" } else { "previous" };
/// 用户自己要换回来的，带着这个启动。
pub const WENT_BACK: &str = "--went-back";
/// 换回旧版后，带着这个启动，好跟用户说一声。
pub const ROLLED_BACK: &str = "--rolled-back";

/// 旧版带着这个参数再启动一次，看着新版起来。
pub const STAND_BY: &str = "--stand-by";
/// 换上了、还没站稳的那一版。站稳了就删掉。
const LANDING: &str = "landing";
/// 起不来、换回去过的那一版，不再下。
const BAD: &str = "bad";
/// 新版这么久还没站稳，也没退出，就不管了：多半是电脑太忙。
const LANDS_WITHIN: Duration = Duration::from_secs(90);

/// 换的是什么、怎么换，各系统不一样。
#[cfg(target_os = "macos")]
#[path = "update/bundle.rs"]
mod whole;
#[cfg(not(target_os = "macos"))]
#[path = "update/file.rs"]
mod whole;

/// 换下来的旧程序叫什么，卸载时一起删。
#[cfg(windows)]
pub use whole::REPLACED;

/// 自己换不了自己，要用户去下载：放在不让改的文件夹里，或者从没装过，直接在下载文件夹里打开的。
pub fn by_hand() -> bool {
    static NOT_MOVABLE: LazyLock<bool> = LazyLock::new(|| !whole::movable());
    *NOT_MOVABLE
}
const PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");

/// 新版怎么样了。
pub fn state() -> &'static str {
    if by_hand() { t!("update.out") } else { t!("update.ready") }
}

/// 按钮上写什么。
pub fn act() -> &'static str {
    if by_hand() { t!("update.download") } else { t!("update.switch") }
}

/// 点了会怎样。
pub fn hint() -> &'static str {
    if by_hand() { t!("update.hint_page") } else { t!("update.hint") }
}

/// 不点会怎样。
pub fn otherwise() -> &'static str {
    if by_hand() { "" } else { t!("update.otherwise") }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum News {
    /// 还没查过。
    #[default]
    Unknown,
    Checking,
    Latest,
    /// 正在下载，下了百分之几。
    Getting(String, u8),
    Ready(Release),
    Failed(&'static str),
}

/// 一个签过名的新版。
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    version: String,
    /// 编译的时刻，见 `brand::BUILD`。
    build: u64,
    /// 改了什么，一条一句。
    pub notes: Vec<String>,
    file: String,
    size: u64,
    sha256: String,
}

impl Release {
    /// 给人看的叫法。版本号没变，就带上日子，免得像是同一版。
    pub fn name(&self) -> String {
        if self.version != brand::VERSION {
            return self.version.clone();
        }
        let day = self.build / 10_000;
        t!("update.name", version = self.version, month = day / 100 % 100, day = day % 100)
    }
}

/// 截图用的一个新版。
pub fn demo() -> Release {
    let notes = ["能换厂商和模型了", "提示词可以自己改"].map(Into::into).to_vec();
    Release { version: "0.2.0".into(), build: 0, notes, file: String::new(), size: 0, sha256: String::new() }
}

/// 能不能检查更新。
pub fn wanted() -> bool {
    FEED.is_some() && KEY.is_some()
}

static LOOK: OnceLock<Sender<()>> = OnceLock::new();

/// 在后台隔一阵看一次。`tell` 收到每一步。
pub fn watch(tell: impl Fn(News) + Send + 'static) {
    let (Some(feed), Some(key), Some(folder)) = (FEED, KEY.and_then(unhex), folder()) else { return };
    let (look, asked) = mpsc::channel();
    let _ = LOOK.set(look);
    thread::spawn(move || {
        let mut wait = FIRST_LOOK;
        let mut ready: Option<Release> = None;
        loop {
            let by_user = match asked.recv_timeout(wait) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            wait = EVERY;
            if by_user {
                tell(News::Checking);
            }
            let got = look_for(feed, &key, &folder, ready.as_ref(), (!by_hand()).then_some(whole::opens), &tell);
            match got {
                Ok(Some(release)) => {
                    if by_user || ready.as_ref() != Some(&release) {
                        tell(News::Ready(release.clone()));
                    }
                    ready = Some(release);
                }
                // 已经备好一个了，这次没看成也不收回。
                _ if ready.is_some() => tell(News::Ready(ready.clone().unwrap())),
                Ok(None) => tell(News::Latest),
                Err(why) => {
                    log!("检查更新没成：{why}");
                    // 自己悄悄查的，没查成不打扰人。
                    if by_user {
                        tell(News::Failed(why));
                    }
                }
            }
        }
    });
}

/// 现在就看一次。
pub fn look_now() {
    if let Some(look) = LOOK.get() {
        let _ = look.send(());
    }
}

fn folder() -> Option<PathBuf> {
    Some(brand::spare_folder()?.join("update"))
}

/// 有比现在新的就下载好。下载过的不重下。`opens` 试新版打不打得开；没有它，就只说一声有新版。
fn look_for(
    feed: &str,
    key: &[u8],
    folder: &Path,
    have: Option<&Release>,
    opens: Option<fn(&Path, &str) -> bool>,
    tell: &impl Fn(News),
) -> Result<Option<Release>, &'static str> {
    let mut sealed = Vec::new();
    get(feed)?.take(1 << 20).read_to_end(&mut sealed).map_err(|_| t!("update.cut"))?;
    let Some(release) = open_seal(&sealed, key)? else { return Ok(None) };
    if !newer(&release) {
        return Ok(None);
    }
    let Some(opens) = opens else { return Ok(Some(release)) };
    let file = folder.join(download_name(&release));
    if have != Some(&release) || !file.is_file() {
        fs::create_dir_all(folder).map_err(|_| t!("update.no_room"))?;
        if !same(&file, &release) {
            clear(folder, None);
            tell(News::Getting(release.name(), 0));
            download(feed, &release, &file, tell)?;
        }
        if !opens(&file, &release.version) {
            let _ = fs::remove_file(&file);
            return Err(t!("update.broken"));
        }
        // 清单也留着，下次启动时照它再核对一遍。
        fs::write(folder.join("ready.json"), &sealed).map_err(|_| t!("update.no_room"))?;
        clear(folder, Some(&release));
    }
    Ok(Some(release))
}

/// 卸载时，把下载的和日志都删掉。
#[cfg(windows)]
pub fn clear_up() {
    let Some(folder) = folder() else { return };
    clear(&folder, None);
    for name in ["ready.json", BAD, LANDING] {
        let _ = fs::remove_file(folder.join(name));
    }
    seen();
    crate::journal::forget();
    // 空了才删得掉，别的东西不会动。
    let _ = fs::remove_dir(&folder);
    let _ = folder.parent().map(fs::remove_dir);
}

fn download_name(release: &Release) -> String {
    format!("jupen-{}{}", release.version, whole::KIND)
}

/// 这个文件夹是我们自己的，里面只该有备好的那一版。
fn clear(folder: &Path, keep: Option<&Release>) {
    let keep = keep.map(download_name);
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with("jupen-");
        if ours && keep.as_ref() != Some(&name) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// 连不上时，再绕开系统代理试一次：内网的地址，代理往往到不了。
fn get(url: &str) -> Result<impl Read + use<>, &'static str> {
    let ask = |proxy: bool| {
        let config = ureq::Agent::config_builder();
        let config = if proxy { config } else { config.proxy(None) };
        let agent: ureq::Agent = config
            // 只有在本机试的时候才不加密。
            .https_only(!url.starts_with("http://127.0.0.1:"))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(20 * 60)))
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        agent.get(url).header("cache-control", "no-cache").call()
    };
    let answer = ask(true).or_else(|_| ask(false)).map_err(|e| match e {
        ureq::Error::StatusCode(404) => t!("update.nothing"),
        _ => t!("update.offline"),
    })?;
    Ok(answer.into_body().into_reader())
}

fn download(feed: &str, release: &Release, file: &Path, tell: &impl Fn(News)) -> Result<(), &'static str> {
    let base = feed.rfind('/').map_or("", |at| &feed[..=at]);
    let part = file.with_extension("part");
    let mut body = get(&format!("{base}{}", release.file))?.take(release.size + 1);
    let mut out = File::create(&part).map_err(|_| t!("update.no_room"))?;
    let (mut hash, mut got, mut shown, mut piece) = (Context::new(&SHA256), 0u64, 0, vec![0; 256 << 10]);
    loop {
        let n = body.read(&mut piece).map_err(|_| t!("update.cut"))?;
        if n == 0 {
            break;
        }
        hash.update(&piece[..n]);
        out.write_all(&piece[..n]).map_err(|_| t!("update.no_room"))?;
        got += n as u64;
        let percent = (got * 100 / release.size.max(1)).min(100) as u8;
        if percent >= shown + 5 || (percent == 100 && shown < 100) {
            shown = percent;
            tell(News::Getting(release.name(), percent));
        }
    }
    out.sync_all().map_err(|_| t!("update.no_room"))?;
    // 别的系统上，刚下载的文件不能直接运行。
    #[cfg(unix)]
    out.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|_| t!("update.no_room"))?;
    drop(out);
    if got != release.size || hex(hash.finish().as_ref()) != release.sha256 {
        let _ = fs::remove_file(&part);
        return Err(t!("update.mismatch"));
    }
    fs::rename(&part, file).map_err(|_| t!("update.no_room"))
}

fn same(file: &Path, release: &Release) -> bool {
    let sum = || -> io::Result<bool> {
        let mut file = File::open(file)?;
        if file.metadata()?.len() != release.size {
            return Ok(false);
        }
        let (mut hash, mut piece) = (Context::new(&SHA256), vec![0; 256 << 10]);
        loop {
            match file.read(&mut piece)? {
                0 => return Ok(hex(hash.finish().as_ref()) == release.sha256),
                n => hash.update(&piece[..n]),
            }
        }
    };
    sum().unwrap_or(false)
}

/// 核对签名，读出里面的新版。`None`：签名没错，但没有给这种电脑的。
fn open_seal(sealed: &[u8], key: &[u8]) -> Result<Option<Release>, &'static str> {
    let wrong = t!("update.forged");
    let sealed: Value = serde_json::from_slice(sealed).map_err(|_| wrong)?;
    let (Some(payload), Some(signature)) = (sealed["payload"].as_str(), sealed["signature"].as_str().and_then(unhex)) else {
        return Err(wrong);
    };
    let signed = [SEAL, payload].concat();
    UnparsedPublicKey::new(&ED25519, key).verify(signed.as_bytes(), &signature).map_err(|_| wrong)?;
    let list: Value = serde_json::from_str(payload).map_err(|_| wrong)?;
    let one = &list["files"][PLATFORM];
    let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    if !one.is_object() {
        return Ok(None);
    }
    let lines =
        |key: &str| -> Vec<String> { list[key].as_array().into_iter().flatten().map(word).filter(|note| !note.is_empty()).collect() };
    // 界面是中文就说中文，别的都说英文。只写了一种的，有什么说什么。
    let (ours, other) = if crate::words::tag().starts_with("zh") { ("notes", "notes_en") } else { ("notes_en", "notes") };
    let notes = Some(lines(ours)).filter(|notes| !notes.is_empty()).unwrap_or_else(|| lines(other));
    let release = Release {
        version: word(&list["version"]),
        build: list["build"].as_u64().unwrap_or_default(),
        notes,
        file: word(&one["file"]),
        size: one["size"].as_u64().unwrap_or_default(),
        sha256: word(&one["sha256"]),
    };
    // 签过名的也查一遍：文件名要拼进网址和路径里。
    let plain =
        |text: &str| !text.is_empty() && !text.contains("..") && text.chars().all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c));
    let fine = numbers(&release.version).is_some() && plain(&release.file) && !release.file.starts_with('/') && release.sha256.len() == 64;
    if fine && (1..=BIGGEST).contains(&release.size) { Ok(Some(release)) } else { Err(wrong) }
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let three = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(three)
}

fn newer(release: &Release) -> bool {
    let bad = folder().and_then(|folder| fs::read_to_string(folder.join(BAD)).ok());
    bad.as_deref() != Some(&mark(release)) && later((&release.version, release.build), (brand::VERSION, brand::BUILD))
}

/// 认出是哪一版的记号。
fn mark(release: &Release) -> String {
    format!("{} {}", release.version, release.build)
}

/// 先比版本号，一样再比编译的时刻。只往新的换，绝不往回换。
fn later((version, build): (&str, u64), (than, before): (&str, u64)) -> bool {
    matches!((numbers(version), numbers(than)), (Some(new), Some(old)) if (new, build) > (old, before))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let pairs = (0..text.len()).step_by(2).map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok());
    pairs.collect()
}

/// 新版备好以后，用户每次走开都告诉一声，由界面那头看能不能换。
pub fn when_away(tell: impl Fn() -> bool + Send + 'static) {
    // 实测更新时电脑一直没人动，别的几项要它先别动手。要它动手的，写明几秒算走开。
    let asked = || std::env::var("JUPEN_AWAY").ok()?.parse().ok().map(Duration::from_secs);
    let Some(away) = (if brand::TRIAL { asked() } else { Some(AWAY) }) else { return };
    if by_hand() {
        return;
    }
    thread::spawn(move || {
        loop {
            thread::sleep(GLANCE);
            if (platform::passage::idle() >= away || platform::passage::locked()) && !tell() {
                return;
            }
        }
    });
}

/// 趁用户不在时换上的，有话要说也等人回来：碰了键盘鼠标，屏幕也没锁着。
pub fn when_back(then: impl FnOnce() + Send + 'static) {
    const LOOK: Duration = Duration::from_secs(2);
    thread::spawn(move || {
        while platform::passage::idle() > LOOK * 2 || platform::passage::locked() {
            thread::sleep(LOOK);
        }
        then();
    });
}

/// 刚换上的这一版：叫什么，改了什么。
#[derive(Clone, Debug, PartialEq)]
pub struct Arrived {
    pub name: String,
    pub notes: Vec<String>,
}

/// 用户还没看过的话才有。
pub fn arrived() -> Option<Arrived> {
    let said: Value = serde_json::from_slice(&fs::read(folder()?.join(ARRIVED)).ok()?).ok()?;
    let notes = said["notes"].as_array()?.iter().filter_map(|note| Some(note.as_str()?.to_owned())).collect();
    (said["build"] == brand::BUILD).then(|| Arrived { name: said["name"].as_str().unwrap_or(brand::VERSION).into(), notes })
}

/// 用户看过了，没说要换回去：上一版不用留了。
pub fn seen() {
    if let Some(folder) = folder() {
        let _ = fs::remove_file(folder.join(ARRIVED));
        let _ = whole::remove(&folder.join(PREVIOUS));
    }
}

/// 换回上一版并启动它。这一版以后不再装，等下一版。
pub fn go_back() -> Result<(), &'static str> {
    let (Some(folder), Some(me)) = (folder(), whole::mine()) else { return Err(t!("update.lost")) };
    let (old, new) = (whole::replaced(&me), whole::fresh(&me));
    let back = whole::carry(&folder.join(PREVIOUS), &old).and_then(|()| swap(&me, &new, &old));
    back.map_err(|e| {
        log!("换不回去：{e}");
        t!("update.no_way_back")
    })?;
    let _ = fs::write(folder.join(BAD), format!("{} {}", brand::VERSION, brand::BUILD));
    let _ = fs::remove_file(folder.join("ready.json"));
    seen();
    let _keys = Keys::hand_over(&whole::program(&me));
    start_after_me(&me, &["--open", WENT_BACK]).map(drop).map_err(|_| t!("update.no_way_back"))
}

/// 换上备好的新版并启动它。返回 `true` 就该马上退出，让它接手。`more`：新版要接着的，见 `PAUSED`。
pub fn switch(release: &Release, more: &[&str]) -> Result<bool, &'static str> {
    if by_hand() {
        return Command::new("open").arg(PAGE).spawn().map(|_| false).map_err(|_| t!("update.no_page"));
    }
    if more.contains(&UNSEEN) && !Keys::in_hand() {
        static SAID: Once = Once::new();
        SAID.call_once(|| log!("新版备好了，先不换：钥匙串锁着"));
        return Ok(false);
    }
    let folder = folder().ok_or(t!("update.missing"))?;
    let new = folder.join(download_name(release));
    if !same(&new, release) {
        return Err(t!("update.touched"));
    }
    let me = whole::mine().ok_or(t!("update.lost"))?;
    put_in_place(&new, &me).map_err(|e| {
        log!("换不上：{e}");
        t!("update.readonly")
    })?;
    let _ = fs::write(folder.join(LANDING), mark(release));
    // 连着换了几版、用户还没看过的，一起说。
    let earlier = arrived().into_iter().flat_map(|arrived| arrived.notes);
    let notes: Vec<String> = release.notes.iter().cloned().chain(earlier).collect();
    let _ = fs::write(folder.join(ARRIVED), json!({ "build": release.build, "name": release.name(), "notes": notes }).to_string());
    let old = whole::replaced(&me);
    let keys = Keys::hand_over(&whole::program(&me));
    match start_after_me(&me, more) {
        Ok(pid) => {
            // 自己马上要退出，让旧版的程序文件另起一个看着。
            let watching = quietly(&whole::program(&old)).args([STAND_BY, &pid.to_string()]).arg(&me).stdin(Stdio::piped()).spawn();
            if let Err(e) = watching.and_then(|mut watching| keys.send(watching.stdin.take())) {
                log!("没人看着新版：{e}");
            }
            Ok(true)
        }
        Err(e) => {
            log!("新版没启动起来：{e}");
            let _ = fs::write(folder.join(BAD), mark(release));
            let _ = fs::remove_file(folder.join(LANDING));
            seen();
            let _ = whole::remove(&me);
            let _ = fs::rename(&old, &me);
            keys.give(&whole::program(&me));
            Err(t!("update.rolled_back"))
        }
    }
}

/// 新版站稳了：窗口、快捷键都好了。旧版可以走了。
pub fn landed() {
    if let Some(folder) = folder() {
        let _ = fs::remove_file(folder.join(LANDING));
    }
}

/// 看着新版起来。它还没站稳就没了，便把旧版换回去重新打开，这一版以后也不再下。
pub fn stand_by(pid: &str, me: &Path) {
    let Some(folder) = folder() else { return };
    let keys = Keys::received();
    let landing = folder.join(LANDING);
    let began = Instant::now();
    while began.elapsed() < LANDS_WITHIN {
        if !landing.exists() {
            return;
        }
        if crate::install::gone(pid) {
            // 退出的那一下可能正好在删记号，再看一眼。
            thread::sleep(Duration::from_millis(300));
            if landing.exists() {
                fall_back(&folder, me, &keys);
            }
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn fall_back(folder: &Path, me: &Path, keys: &Keys) {
    let Some(old) = whole::mine() else { return };
    let bad = fs::read_to_string(folder.join(LANDING)).unwrap_or_default();
    log!("新版 {bad} 起不来，换回旧版");
    let _ = fs::write(folder.join(BAD), &bad);
    let _ = fs::remove_file(folder.join(LANDING));
    let _ = fs::remove_file(folder.join("ready.json"));
    seen();
    let broken = whole::fresh(me);
    let back = patiently(|| fs::rename(me, &broken)).and_then(|()| patiently(|| fs::rename(&old, me)));
    if back.is_ok() {
        keys.give(&whole::program(me));
    }
    if let Err(e) = back.and_then(|()| start_after_me(me, &[ROLLED_BACK]).map(drop)) {
        log!("没换回来：{e}");
    }
    let _ = whole::remove(&broken);
}

/// 正在运行的程序不能覆盖，但能改名。中途哪一步没成，都还是原来那个。
fn put_in_place(new: &Path, me: &Path) -> io::Result<()> {
    let (fresh, old) = (whole::fresh(me), whole::replaced(me));
    whole::unpack(new, &fresh)?;
    let _ = whole::remove(&old);
    // 没换成就把新版放回去，下次不用重下。
    swap(me, &old, &fresh).inspect_err(|_| whole::put_back(&fresh, new))
}

/// `me` 挪到 `aside`，`next` 放到 `me` 的位置。
fn swap(me: &Path, aside: &Path, next: &Path) -> io::Result<()> {
    patiently(|| fs::rename(me, aside))?;
    patiently(|| fs::rename(next, me)).inspect_err(|_| drop(fs::rename(aside, me)))
}

/// 杀毒软件会把刚写好、刚运行过的文件占住一小会儿，等它松手。
fn patiently(mut step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        match step() {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                log!("文件正被占着，等一下再试：{e}");
                thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
    step()
}

/// 让一个程序报上版本号。缺东西、被安全软件拦下，都报不出来。
fn says(program: &Path) -> Option<String> {
    const PATIENCE: Duration = Duration::from_secs(60);
    let mut child =
        Command::new(program).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let began = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if began.elapsed() > PATIENCE {
            let _ = child.kill();
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let mut said = String::new();
    child.stdout?.read_to_string(&mut said).ok()?;
    Some(said.trim().to_owned())
}

/// 启动另一个朱批，它会等我退出了再露面。
pub fn start_after_me(whole: &Path, more: &[&str]) -> io::Result<u32> {
    let me = std::process::id().to_string();
    whole::start(whole, &[&["--after", &me], more].concat())
}

fn quietly(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// 换下来的那一版，从程序的文件夹里收走。要等新版站稳，看着它的那个进程也退出。
fn tidy() {
    let (Some(folder), Some(me)) = (folder(), whole::mine()) else { return };
    let (old, new) = (whole::replaced(&me), whole::fresh(&me));
    thread::spawn(move || {
        for _ in 0..200 {
            thread::sleep(Duration::from_millis(500));
            if folder.join(LANDING).exists() {
                continue;
            }
            // 刚换上的还可能要换回去，挪到一边；别的都是剩下的。
            let kept = arrived().is_some() && old.exists() && {
                let _ = whole::remove(&folder.join(PREVIOUS));
                whole::carry(&old, &folder.join(PREVIOUS)).is_ok()
            };
            let gone = |path: &Path| whole::remove(path).is_ok() || !path.exists();
            if (kept || gone(&old)) && gone(&new) {
                return;
            }
        }
    });
}

/// 启动时先做的：上次备好了没换的，现在换；换完剩下的，收拾掉。返回 `true` 就该退出，新版已经接手。
pub fn settle(just_switched: bool) -> bool {
    let done = catch_up(just_switched);
    if !done {
        tidy();
    }
    done
}

fn catch_up(just_switched: bool) -> bool {
    let (Some(folder), Some(key)) = (folder(), KEY.and_then(unhex)) else { return false };
    let Ok(sealed) = fs::read(folder.join("ready.json")) else { return false };
    let staged = open_seal(&sealed, &key).ok().flatten().filter(newer);
    // 刚换过的不再换，免得换来换去停不下来。
    let done = !just_switched && staged.as_ref().is_some_and(|release| switch(release, &[]).inspect_err(|why| log!("{why}")) == Ok(true));
    // 只是这次没换成，就留着：过一会儿核对一遍还能用，不用重下。
    if !done && (just_switched || !staged.is_some_and(|release| same(&folder.join(download_name(&release)), &release))) {
        let _ = fs::remove_file(folder.join("ready.json"));
        clear(&folder, None);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    /// 和 `scripts/release.mjs` 写出来的一样。
    fn payload(version: &str, file: &str, body: &[u8]) -> String {
        let mut hash = Context::new(&SHA256);
        hash.update(body);
        let one = json!({ "file": file, "size": body.len(), "sha256": hex(hash.finish().as_ref()) });
        json!({ "version": version, "notes": ["更快了"], "files": { PLATFORM: one } }).to_string()
    }

    fn seal(payload: &str, pair: &Ed25519KeyPair) -> Vec<u8> {
        let signature = hex(pair.sign([SEAL, payload].concat().as_bytes()).as_ref());
        json!({ "payload": payload, "signature": signature }).to_string().into_bytes()
    }

    fn pair() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("jupen-update-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// 编译时给了正式的地址和公钥，就去真的看一眼：签名对得上，程序下得来，指纹也对。
    #[test]
    #[ignore = "要联网"]
    fn the_live_feed_holds_up() {
        let (feed, key) = (FEED.expect("编译时要给 JUPEN_UPDATE_URL"), unhex(KEY.unwrap()).unwrap());
        let folder = std::env::temp_dir().join(format!("jupen-live-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut sealed = Vec::new();
        get(feed).unwrap().read_to_end(&mut sealed).unwrap();
        let release = open_seal(&sealed, &key).unwrap().expect("没有给这种电脑的");
        let file = folder.join(download_name(&release));
        let began = Instant::now();
        let got = download(feed, &release, &file, &|_| {});
        println!("{} 下载用了 {} 毫秒，打得开：{}", release.version, began.elapsed().as_millis(), whole::opens(&file, &release.version));
        let same = same(&file, &release);
        assert_eq!(look_for(feed, &key, &folder, None, Some(whole::opens), &|_| {}).map(|new| new.is_some()), Ok(newer(&release)));
        patiently(|| fs::remove_dir_all(&folder)).unwrap();
        assert!(got.is_ok() && same);
    }

    /// 只在本机答应的一个小网站。
    fn site(files: Vec<(&'static str, Vec<u8>)>, times: usize) -> String {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/jupen/", door.local_addr().unwrap());
        thread::spawn(move || {
            for _ in 0..times {
                let (mut wire, _) = door.accept().unwrap();
                let (mut asked, mut byte) = (Vec::new(), [0]);
                while !asked.ends_with(b"\r\n\r\n") && wire.read(&mut byte).unwrap() > 0 {
                    asked.push(byte[0]);
                }
                let path = String::from_utf8_lossy(&asked).split(' ').nth(1).unwrap_or_default().trim_start_matches("/jupen/").to_owned();
                match files.iter().find(|(name, _)| *name == path) {
                    Some((_, body)) => {
                        write!(wire, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).unwrap();
                        let _ = wire.write_all(body);
                    }
                    None => write!(wire, "HTTP/1.1 404 X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap(),
                }
            }
        });
        address
    }

    #[test]
    fn only_a_signed_list_counts() {
        let pair = pair();
        let key = pair.public_key().as_ref();
        let payload = payload("9.0.0", "9.0.0/jupen.exe", b"new");
        assert_eq!(open_seal(&seal(&payload, &pair), key).unwrap().unwrap().notes, ["更快了"]);
        let both = payload.replace(r#""notes":["更快了"]"#, r#""notes":["更快了"],"notes_en":["Faster"]"#);
        assert_ne!(both, payload);
        let faster = if crate::words::tag().starts_with("zh") { "更快了" } else { "Faster" };
        assert_eq!(open_seal(&seal(&both, &pair), key).unwrap().unwrap().notes, [faster], "用界面的语言说");
        let tampered = String::from_utf8(seal(&payload, &pair)).unwrap().replace("9.0.0/", "9.9.9/");
        assert!(open_seal(tampered.as_bytes(), key).is_err(), "改过一个字就不认");
        let stranger = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        assert!(open_seal(&seal(&payload, &stranger), key).is_err(), "别人签的不认");
        for bad in ["../../evil.exe", "/etc/passwd", "a b.exe", "https://evil.example/x.exe"] {
            assert!(open_seal(&seal(&self::payload("9.0.0", bad, b"new"), &pair), key).is_err(), "{bad}");
        }
        let elsewhere = json!({ "version": "9.0.0", "files": { "plan9-mips": {} } }).to_string();
        assert_eq!(open_seal(&seal(&elsewhere, &pair), key), Ok(None), "没有给这种电脑的");
    }

    #[test]
    fn it_never_goes_back() {
        let newer = |version, than| later((version, 1), (than, 1));
        assert!(newer("0.1.10", "0.1.9") && newer("1.0.0", "0.99.99"));
        for (version, than) in [("0.1.9", "0.1.10"), ("0.1.0", "0.1.0"), ("0.2", "0.1.0"), ("0.2.0-beta", "0.1.0"), ("", "0.1.0")] {
            assert!(!newer(version, than), "{version} 不该算比 {than} 新");
        }
        let (morning, evening) = (202612281300, 202612281530);
        assert!(later(("0.1.0", evening), ("0.1.0", morning)), "同一个版本号重发，也算新的");
        assert!(!later(("0.1.0", morning), ("0.1.0", evening)) && !later(("0.1.0", evening), ("0.1.1", morning)), "版本号在前，时刻在后");
    }

    #[test]
    fn a_new_version_is_fetched_checked_and_kept() {
        let (pair, folder) = (pair(), scratch("fetch"));
        let key = pair.public_key().as_ref();
        let body = vec![42; 700_000];
        let sealed = seal(&payload("9.0.0", "9.0.0/a.exe", &body), &pair);
        let feed = site(vec![("latest.json", sealed), ("9.0.0/a.exe", body.clone())], 3) + "latest.json";
        let steps = std::cell::RefCell::new(Vec::new());
        let tell = |news| steps.borrow_mut().push(news);
        let release = look_for(&feed, key, &folder, None, Some(|_, version| version == "9.0.0"), &tell).unwrap().unwrap();
        assert_eq!(fs::read(folder.join(download_name(&release))).unwrap(), body);
        assert!(folder.join("ready.json").is_file());
        assert_eq!(steps.borrow().last(), Some(&News::Getting("9.0.0".into(), 100)));
        steps.borrow_mut().clear();
        assert_eq!(look_for(&feed, key, &folder, Some(&release), Some(|_, _| false), &tell), Ok(Some(release)), "下过的不重下");
        assert!(steps.borrow().is_empty());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_swapped_program_is_thrown_away() {
        let (pair, folder) = (pair(), scratch("swapped"));
        let key = pair.public_key().as_ref();
        let sealed = seal(&payload("9.0.0", "a.exe", b"good"), &pair);
        let feed = site(vec![("latest.json", sealed), ("a.exe", b"evil".to_vec())], 2) + "latest.json";
        assert_eq!(look_for(&feed, key, &folder, None, Some(|_, _| true), &|_| ()), Err("下载的和签名对不上，没有换"));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "假的一个字节都不留");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_that_will_not_open_is_not_offered() {
        let (pair, folder) = (pair(), scratch("broken"));
        let sealed = seal(&payload("9.0.0", "a.exe", b"broken"), &pair);
        let feed = site(vec![("latest.json", sealed), ("a.exe", b"broken".to_vec())], 2) + "latest.json";
        assert_eq!(
            look_for(&feed, pair.public_key().as_ref(), &folder, None, Some(whole::opens), &|_| ()),
            Err("新版在这台电脑上打不开，没有换")
        );
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn one_that_cannot_replace_itself_only_hears_about_it() {
        let (pair, folder) = (pair(), scratch("hears"));
        let feed = site(vec![("latest.json", seal(&payload("9.0.0", "a.zip", b"new"), &pair))], 1) + "latest.json";
        let release = look_for(&feed, pair.public_key().as_ref(), &folder, None, None, &|_| ());
        assert_eq!(release.unwrap().unwrap().version, "9.0.0");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "没有悄悄下载");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn the_old_program_comes_back_when_the_new_one_cannot_move_in() {
        let folder = scratch("place");
        let (me, new) = (folder.join("jupen.exe"), folder.join("n.exe"));
        fs::write(&me, "old").unwrap();
        assert!(put_in_place(&new, &me).is_err());
        assert_eq!(fs::read(&me).unwrap(), b"old");
        fs::write(&new, "new").unwrap();
        put_in_place(&new, &me).unwrap();
        assert_eq!((fs::read(&me).unwrap(), fs::read(whole::replaced(&me)).unwrap()), (b"new".to_vec(), b"old".to_vec()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn hex_goes_both_ways() {
        assert_eq!(unhex(&hex(&[0, 15, 255])), Some(vec![0, 15, 255]));
        assert_eq!((unhex("0"), unhex("zz"), unhex("中文")), (None, None, None));
    }
}
