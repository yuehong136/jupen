//! 取词和写回。
//!
//! 只有两步：按下快捷键时 [`capture`]，用户确认英文后 [`write_back`]。
//! 写不回去时，英文留在剪贴板上，用户按一次粘贴就能补上。
//! 原文通常没动；少数时候目标会贴进一段空白，把选中的原文删掉，光标还在原处，撤销能找回。

pub mod around;
mod common;
#[cfg(not(windows))]
mod later;
mod words;

#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "mac/mod.rs"]
mod system;
#[cfg(windows)]
#[path = "win/mod.rs"]
mod system;

/// 系统自带的听写。只有 Mac 有能用的。
#[cfg(not(target_os = "macos"))]
#[path = "deaf.rs"]
pub mod hear;
pub use system::{
    allowed, allowed_here, allowed_in, ask, ask_for, by_app, clipboard, keys, leave, mic, passage, place, prepare, selection, state, target,
};
#[cfg(target_os = "macos")]
pub use system::{app, forget_access, hear, keys_after_click, system_settings};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use clipboard::{Ending, Fate, Promise, Readers, Snapshot};
use selection::Unclear;
use target::{Kind, Target};

/// 拿着它，系统就先顾朱批，放下就恢复。只在人等着的那一会儿拿。
/// 只有 Windows 能这样，Linux 上要管理员才行。
pub struct Hurry(());

impl Hurry {
    pub fn up() -> Self {
        #[cfg(windows)]
        system::hurry(true);
        Self(())
    }
}

impl Drop for Hurry {
    fn drop(&mut self) {
        #[cfg(windows)]
        system::hurry(false);
    }
}

/// 选中文字最多这么长。再长就不写，免得只译了前面一截，却把整段换掉。
pub const MAX_CHARS: usize = 20_000;
/// 按下粘贴键后，等目标来读的时间。
const PATIENCE: Duration = Duration::from_secs(2);
/// 远程桌面要把剪贴板传到另一台电脑，慢得多。
const REMOTE_PATIENCE: Duration = Duration::from_secs(6);
/// 远程桌面里，新内容先传过去才能按粘贴。取自 Hex。
const REMOTE_DELAY: Duration = Duration::from_millis(400);
/// 没问到输入框里的全文时，隔这么久再问。
const ASK_AGAIN: Duration = Duration::from_millis(15);
/// 目标读走后，等原文被换掉的时间。
const LANDING_TIMEOUT: Duration = Duration::from_millis(600);
/// 看得到全文、里面却没有英文时，再多看一会儿。Chrome 告诉我们的内容，有时比屏幕上晚六百多毫秒。
const LATE_NEWS: Duration = Duration::from_secs(2);
/// 原文没了、英文也没有，这样持续多久才算真的丢了。有的网页先删原文，过一会儿才填进英文。
const LOST_FOR: Duration = Duration::from_secs(1);
/// 看不出贴上没有时，英文在剪贴板上多留这么久，让用户来得及补贴，再放回原来的内容。
pub const SECOND_CHANCE: Duration = Duration::from_secs(10);
/// 等用户松开快捷键的时间。
const RELEASE_TIMEOUT: Duration = Duration::from_secs(2);

/// 怎么读到选中文字的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// 界面自动化接口，没碰剪贴板。
    Asked,
    /// 模拟复制，剪贴板已恢复。
    Copied,
}

/// 按下快捷键那一刻的情况。
#[derive(Clone, Debug)]
pub struct Capture {
    pub target: Target,
    /// 选中的文字。`None` 时打开空白面板。
    pub selected: Option<(String, How)>,
    /// 焦点在密码框里：什么都没读，也不会写。
    pub password: bool,
    /// 软件明确说焦点处只能看、不能改。
    pub read_only: bool,
    /// 看不准有没有选中文字，或者是不是密码框。这时不能自动写，会盖掉仍选中的原文。
    pub unclear: bool,
    /// 选中的太长，没有读。
    pub too_long: bool,
}

/// 只用哪种办法取词。正式使用选 `Auto`，其余给测试用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Auto,
    AskOnly,
    CopyOnly,
}

/// `patience`：有的软件要松开快捷键才能问，最多等这么久。等不到就算看不准。
pub fn capture(reading: Reading, patience: Duration) -> Option<Capture> {
    keys::keep_menu_closed();
    clipboard::settle_up();
    let target = Target::foreground()?;
    let mut result = Capture { target, selected: None, password: false, read_only: false, unclear: false, too_long: false };
    if matches!(result.target.kind, Kind::Elevated | Kind::Shell | Kind::Own) {
        return Some(result);
    }
    let mut field = selection::Field { answered: true, ..Default::default() };
    if reading != Reading::CopyOnly {
        field = selection::field();
        result.password = field.password;
        result.read_only = field.read_only == Some(true);
        if let Some(text) = field.selected.clone().filter(|text| !text.trim().is_empty()) {
            result.keep(text, How::Asked);
            return Some(result);
        }
    }
    // 终端里没选中时，复制键会原样传给里面的程序，变成多余的字符。
    // 输入框自己说没选中，就不再模拟复制：有的编辑器没选中也给出整行、整块，那不是用户选的。
    if result.password || field.nothing || result.target.kind == Kind::Terminal {
        return Some(result);
    }
    let copied = if reading == Reading::AskOnly {
        Ok(None)
    } else if keys::wait_released(patience) && result.target.is_current() {
        selection::by_copying_quietly(&result.target)
    } else {
        Err(Unclear::CannotCopy)
    };
    match copied {
        // 说了没选中，却复制到一整行：那是光标所在的行。
        Ok(Some(text)) if field.selected.is_some() && words::is_whole_line(&text) => {}
        // 密码框复制不出东西，所以复制得到就不是密码框。
        Ok(Some(text)) if !text.trim().is_empty() => result.keep(text, How::Copied),
        // 两边都说没选中才算数。对方没回答时，连是不是密码框都不知道。
        Ok(_) => result.unclear = !field.answered,
        Err(Unclear::MaybeWholeLine) => result.unclear = field.selected.is_none(),
        Err(Unclear::CannotCopy) => result.unclear = true,
    }
    Some(result)
}

impl Capture {
    fn keep(&mut self, text: String, how: How) {
        self.too_long = text.chars().count() > MAX_CHARS;
        if !self.too_long {
            self.selected = Some((text, how));
        }
    }
}

/// 为什么只复制、没写回。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// 窗口权限比我们高。
    Elevated,
    /// 桌面、任务栏或我们自己的窗口，没有地方可写。
    NowhereToWrite,
    Password,
    /// 原窗口关掉了、最小化了，或焦点回不去。
    TargetGone,
    /// 原文已经不是选中状态，贴进去会插错地方。
    SelectionChanged,
    /// 当初就没看准选中了什么，或者选中的太长。
    Unclear,
    /// 英文有好几行，而这里贴多行会盖掉别的内容，或者被逐行执行。
    ManyLines,
    /// 用户一直按着 Alt、Shift 或 Win。
    KeysHeld,
    /// 系统拒绝了模拟按键。
    KeysBlocked,
    /// 焦点处不能编辑，也没有选中文字。
    ReadOnly,
    /// 目标没来读剪贴板。
    NotRead,
    /// 目标读了剪贴板，英文却没出现。浏览器在不能编辑的网页上就是这样，原文还在；
    /// 也可能原文被删掉了，自动再贴一次还是没有。提示用户再按一次粘贴，两种情况都能补上。
    NotWritten,
    /// 目标读了剪贴板，原文不再选中，输入框里却找不到英文。
    NotConfirmed,
    /// 用户的剪贴板里有存不下来的内容，没有动它，所以英文也没复制。
    Irreplaceable,
    /// 剪贴板出错。
    Clipboard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// 换掉了选中的原文。
    Replaced,
    /// 插到了光标处。没有选中文字，或者是在终端里。
    Inserted,
    /// 已经粘贴，但这个软件不让看输入框里的字，没法核对。英文在剪贴板上再留 [`SECOND_CHANCE`]。
    Pasted,
    /// 没写，英文已复制，提示用户自己粘贴。
    Copied(Why),
    /// 没写，剪贴板也没放。
    Failed(Blocked),
}

/// 为什么连剪贴板都没放。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// 里面有存不下来的内容，盖掉就找不回来了。
    Irreplaceable,
    /// 刚有了新内容，不是我们放的。
    Changed,
    /// 系统没让用，多半是别的软件占着。
    Clipboard(String),
}

#[derive(Clone, Debug)]
pub struct Report {
    pub outcome: Outcome,
    /// 从按下粘贴键到目标读走剪贴板。这是最接近“贴进去了”的证据，但不等于亲眼看见文字出现。
    pub read_after: Option<Duration>,
    /// 目标读走之后，过了多久在输入框里看见英文。没看见时是 `None`。
    pub seen_after: Option<Duration>,
    /// 第一次把原文弄丢了，又自动贴了一次。
    pub again: bool,
    /// 按粘贴键之前，等剪贴板安静下来花了多久。
    pub calm_after: Option<Duration>,
    /// 给了谁，拒绝了谁。
    pub served: Vec<u32>,
    pub refused: Vec<u32>,
    pub clipboard: Option<Fate>,
    pub took: Duration,
}

impl Report {
    fn blank() -> Self {
        Self {
            outcome: Outcome::Copied(Why::Clipboard),
            read_after: None,
            seen_after: None,
            again: false,
            calm_after: None,
            served: Vec::new(),
            refused: Vec::new(),
            clipboard: None,
            took: Duration::ZERO,
        }
    }
}

/// 没有选中什么，也不管焦点在哪：从右键列表里打开纸条时用。
pub fn blank() -> Option<Capture> {
    let target = Target::foreground()?;
    Some(Capture { target, selected: None, password: false, read_only: false, unclear: false, too_long: false })
}

/// 不往回写，只把英文放上剪贴板，让用户自己粘贴。
pub fn hand_over(english: &str) -> Report {
    let began = Instant::now();
    clipboard::settle_up();
    let mut report = Report::blank();
    report.outcome = leave_on_clipboard(english, Why::NowhereToWrite, &mut report);
    report.took = began.elapsed();
    report
}

/// 把英文写回当初的位置。原文只有一行时，英文也写成一行。
pub fn write_back(capture: &Capture, english: &str) -> Report {
    write(capture, english, false)
}

/// 用户就是要写成好几行，哪怕原文只有一行。
pub fn write_lines(capture: &Capture, text: &str) -> Report {
    write(capture, text, true)
}

fn write(capture: &Capture, english: &str, lines: bool) -> Report {
    let began = Instant::now();
    clipboard::settle_up();
    let mut report = Report::blank();
    report.outcome = match attempt(capture, english, lines, &mut report) {
        Ok(outcome) => outcome,
        Err(Why::Irreplaceable) => Outcome::Failed(Blocked::Irreplaceable),
        Err(why) => match report.clipboard {
            // 收尾时已经把英文留在剪贴板上了。
            Some(Fate::HoldsText) => Outcome::Copied(why),
            Some(Fate::LeftAlone) => Outcome::Failed(Blocked::Changed),
            _ => leave_on_clipboard(english, why, &mut report),
        },
    };
    report.took = began.elapsed();
    report
}

/// 还没碰过剪贴板就决定不写了：放上英文，让用户自己粘贴。放之前同样先看会不会弄丢东西。
fn leave_on_clipboard(english: &str, why: Why, report: &mut Report) -> Outcome {
    if Snapshot::take().is_ok_and(|now| now.irreplaceable) {
        return Outcome::Failed(Blocked::Irreplaceable);
    }
    match clipboard::copy(english) {
        Ok(()) => {
            report.clipboard = Some(Fate::HoldsText);
            Outcome::Copied(why)
        }
        Err(e) => Outcome::Failed(Blocked::Clipboard(e)),
    }
}

fn attempt(capture: &Capture, english: &str, lines: bool, report: &mut Report) -> Result<Outcome, Why> {
    let target = &capture.target;
    let terminal = target.kind == Kind::Terminal;
    let remote = target.kind == Kind::RemoteDesktop;
    match target.kind {
        Kind::Elevated => return Err(Why::Elevated),
        Kind::Shell | Kind::Own => return Err(Why::NowhereToWrite),
        _ if capture.password => return Err(Why::Password),
        _ if capture.unclear || capture.too_long => return Err(Why::Unclear),
        _ if capture.selected.is_none() && capture.read_only && !terminal => {
            return Err(Why::ReadOnly);
        }
        _ => {}
    }
    let text = shaped(capture, english, lines);
    if text.contains('\n') && (remote || target.is_spreadsheet()) {
        return Err(Why::ManyLines);
    }
    if !target.bring_back() {
        return Err(Why::TargetGone);
    }
    if !keys::wait_released(RELEASE_TIMEOUT) {
        return Err(Why::KeysHeld);
    }

    let job = Job { capture, text: &text, selected: capture.selected.as_ref(), lost: None };
    match paste(&job, report)? {
        Pasted::Done(outcome) => Ok(outcome),
        // Chrome 偶尔会读走英文，却只删了原文。这时光标就在原处，再贴一次。只补这一次。
        Pasted::Lost(all) => {
            report.again = true;
            match paste(&Job { selected: None, lost: Some(all), ..job }, report)? {
                Pasted::Done(_) => Ok(Outcome::Replaced),
                Pasted::Lost(_) => Err(Why::NotWritten),
            }
        }
    }
}

struct Job<'a> {
    capture: &'a Capture,
    text: &'a str,
    /// 要换掉的原文。
    selected: Option<&'a (String, How)>,
    /// 补贴时才有：上一次把原文弄丢以后，全文剩下什么。
    lost: Option<String>,
}

enum Pasted {
    Done(Outcome),
    /// 原文没了，英文没贴上。里面是剩下的全文；用户的剪贴板已经放回。
    Lost(String),
}

/// 换上英文，按一次粘贴，核对，再放回用户的剪贴板。
fn paste(job: &Job, report: &mut Report) -> Result<Pasted, Why> {
    let (target, text) = (&job.capture.target, job.text);
    let terminal = target.kind == Kind::Terminal;
    let remote = target.kind == Kind::RemoteDesktop;

    // 记下贴之前的全文，贴完多出一处英文才算数。和下面几步同时做，不多花时间。
    // 浏览器刚被问到时还没准备好，所以趁这会儿一直问，问到原文在里面为止。
    let hurry = Arc::new(AtomicBool::new(false));
    let before = (!terminal && !remote).then(|| {
        let (hurry, wanted) = (hurry.clone(), job.selected.map(|(text, _)| text.clone()));
        thread::spawn(move || {
            loop {
                let all = selection::whole();
                let good = all.as_ref().is_some_and(|all| wanted.as_ref().is_none_or(|text| selection::occurrences(all, text) > 0));
                if good || hurry.load(Ordering::Acquire) {
                    return all.filter(|_| good);
                }
                thread::sleep(ASK_AGAIN);
            }
        })
    });

    // 用户原来的内容先存好。存不下来就什么也不碰。
    let original = Snapshot::take().map_err(|_| Why::Clipboard)?;
    if original.irreplaceable {
        return Err(Why::Irreplaceable);
    }
    let copied = matches!(job.selected, Some((_, How::Copied)));
    let mut copiers = Vec::new();
    if let Some((before, How::Copied)) = job.selected
        && !terminal
    {
        // 剪贴板只在最后还原一次。
        copiers.clone_from(&target.pids);
        let now = selection::by_copying(target);
        if !matches!(&now, Ok(Some(now)) if alike(now, before)) {
            let _ = original.restore();
            return Err(Why::SelectionChanged);
        }
    }

    let readers = if remote { Readers::Anyone } else { Readers::Only(target.pids.clone()) };
    let patience = if remote { REMOTE_PATIENCE } else { PATIENCE };
    let promise = match Promise::publish(text, readers, original, copiers, patience) {
        Ok(promise) => promise,
        Err(e) => {
            if e == clipboard::CHANGED {
                report.clipboard = Some(Fate::LeftAlone);
            }
            return Err(Why::Clipboard);
        }
    };
    if remote {
        thread::sleep(REMOTE_DELAY);
    }
    // 等赶来读的程序都走了再按粘贴，免得目标读的时候撞上它们。
    report.calm_after = clipboard::wait_until_calm(selection::CALM, selection::HELD_TIMEOUT);
    // 到这时选中的原文还不在里面，说明给我们看的不是真内容。Cursor 就只给一句“现在看不了”。
    hurry.store(true, Ordering::Release);
    let before = before.and_then(|reading| reading.join().ok().flatten());

    // 最后一刻再核对一遍，别贴进刚弹出来的窗口，也别盖掉用户刚改选的字。
    let ready = if report.calm_after.is_none() || !promise.is_up() {
        Err(Why::Clipboard)
    } else if !keys::wait_released(RELEASE_TIMEOUT) {
        Err(Why::KeysHeld)
    } else if job.lost.is_some() && job.lost != before {
        // 英文其实晚到了，或者用户自己动了手，再贴就重了。
        Err(Why::NotConfirmed)
    } else {
        unchanged(job).and_then(|()| if target.is_current() { Ok(()) } else { Err(Why::TargetGone) })
    };
    let sent = ready.and_then(|()| {
        promise.pressing();
        let sent = if target.is_console() {
            target.paste_by_menu()
        } else if terminal {
            keys::paste_in_terminal()
        } else {
            keys::paste()
        };
        if sent { Ok(()) } else { Err(Why::KeysBlocked) }
    });

    // 先核对，再动剪贴板：看不出贴上没有时，英文要留着。
    let mut copiers = Vec::new();
    let (result, ending) = match sent {
        Err(why) => (Err(why), Ending::LeaveText),
        Ok(()) => {
            let receipt = promise.wait();
            report.read_after = receipt.read_after;
            if receipt.read_after.is_none() && !receipt.spent {
                (Err(Why::NotRead), Ending::LeaveText)
            } else if remote {
                // 那头的输入框看不到。
                (Ok(Pasted::Done(Outcome::Pasted)), Ending::GiveBackLater(SECOND_CHANCE))
            } else if terminal {
                let ending = if receipt.sure { Ending::GiveBack } else { Ending::GiveBackLater(SECOND_CHANCE) };
                (Ok(Pasted::Done(Outcome::Inserted)), ending)
            } else {
                if copied {
                    // 核对时要复制，会换掉剪贴板。等它读完再来。
                    thread::sleep(clipboard::QUIET);
                    copiers.clone_from(&target.pids);
                }
                let done = if job.selected.is_some() { Outcome::Replaced } else { Outcome::Inserted };
                let began = Instant::now();
                let found = landed(job, before.as_deref());
                report.seen_after = (found == Landed::Yes).then(|| began.elapsed());
                match found {
                    Landed::Yes => (Ok(Pasted::Done(done)), Ending::GiveBack),
                    Landed::Lost(all) => (Ok(Pasted::Lost(all)), Ending::GiveBack),
                    Landed::Still => (Err(Why::NotWritten), Ending::LeaveText),
                    Landed::Missing => (Err(Why::NotConfirmed), Ending::LeaveText),
                    // 补贴时看得到全文，没看见就是没有。
                    Landed::Unknown if job.lost.is_some() => (Err(Why::NotWritten), Ending::LeaveText),
                    Landed::Unknown => (Ok(Pasted::Done(Outcome::Pasted)), Ending::GiveBackLater(SECOND_CHANCE)),
                }
            }
        }
    };
    let settled = promise.finish(ending, copiers);
    report.served = settled.served;
    report.refused = settled.refused;
    report.clipboard = Some(settled.fate);
    result
}

fn alike(one: &str, other: &str) -> bool {
    selection::same_form(one) == selection::same_form(other)
}

/// 按下粘贴键前，选中的还是不是当初那些字。靠复制取词的已经在前面核对过了。
fn unchanged(job: &Job) -> Result<(), Why> {
    if job.capture.target.kind == Kind::Terminal {
        return Ok(());
    }
    let field = match job.selected {
        Some((_, How::Copied)) => return Ok(()),
        _ => selection::field(),
    };
    match job.selected {
        // 网页里换了输入框，窗口还是那个，所以要重新问是不是密码框。
        _ if field.password => Err(Why::Password),
        _ if !field.answered => Err(Why::Unclear),
        Some((before, _)) if field.selected.as_deref().is_some_and(|now| alike(now, before)) => Ok(()),
        Some(_) => Err(Why::SelectionChanged),
        // 当初没选中，回来时却选中了一段：有的输入框一拿到焦点就全选，贴进去会盖掉。
        None if field.selected.is_some_and(|now| !now.trim().is_empty()) => Err(Why::SelectionChanged),
        None => Ok(()),
    }
}

/// 目标读走之后，英文真的在里面了吗。读走不等于贴上：浏览器在不能编辑的地方也会读，
/// 对方正忙或剪贴板有人抢时，读走了也可能什么都没贴。
#[derive(Clone, Debug, PartialEq, Eq)]
enum Landed {
    /// 亲眼看到了。
    Yes,
    /// 原文还选中着，什么也没变。
    Still,
    /// 看得到全文，里面没有英文，原文也不再选中。
    Missing,
    /// 原文没了，别处一个字没变，英文也一直没出现。里面是剩下的全文。
    Lost(String),
    /// 软件不让看里面的字。
    Unknown,
}

/// 看一眼之后能不能下结论。`more`：英文比贴之前多了没有，看不到全文时是 `None`。
/// `now`：现在选中的是什么。
fn judge(before: Option<&str>, english: &str, more: Option<bool>, now: Option<&str>) -> Landed {
    let still = before.zip(now).is_some_and(|(before, now)| alike(before, now));
    // 有的软件会自动选中刚贴的英文。原文本来就和译文一样时，换没换都没差别。
    let became = now.is_some_and(|now| alike(now, english));
    match more {
        Some(true) => Landed::Yes,
        _ if became => Landed::Yes,
        _ if still => Landed::Still,
        Some(false) if before.is_some() => Landed::Missing,
        _ => Landed::Unknown,
    }
}

/// `whole`：贴之前的全文，读不到时是 `None`。
fn landed(job: &Job, whole: Option<&str>) -> Landed {
    let before = job.selected.map(|(text, how)| (text.as_str(), *how));
    // 原文里本来就带着的那几处，换掉以后也没了。
    let gone = before.map_or(0, |(text, _)| selection::occurrences(text, job.text));
    let had = whole.map_or(0, |whole| selection::occurrences(whole, job.text));
    let began = Instant::now();
    let mut lost_since = None;
    let mut still_copied = false;
    loop {
        let all = whole.and_then(|_| selection::whole());
        let more = all.as_deref().map(|all| selection::occurrences(all, job.text) > had.saturating_sub(gone));
        let early = began.elapsed() < LANDING_TIMEOUT;
        // 剪贴板正有人抢，这一次没问成，不等于什么都看不到。复制不出来、软件却说还选中着，也是没问成。
        let mut missed = false;
        let now = match before {
            _ if more == Some(true) => None,
            Some((_, How::Asked)) => selection::field().selected,
            Some((_, How::Copied)) if early && job.capture.target.is_current() => {
                let copied = selection::by_copying(&job.capture.target);
                missed = match &copied {
                    Err(_) => true,
                    Ok(None) => selection::field().selected.is_some_and(|now| !now.trim().is_empty()),
                    Ok(Some(_)) => false,
                };
                copied.ok().flatten()
            }
            _ => None,
        };
        let verdict = judge(before.map(|(text, _)| text), job.text, more, now.as_deref());
        if let (Some(whole), Some(all), Some((text, how))) = (whole, all, before) {
            // 复制出来的还是原文：按键是排着队处理的，所以粘贴已经处理完，确实没贴上。
            still_copied |= verdict == Landed::Still && how == How::Copied;
            if verdict != Landed::Yes && selection::only_lost(whole, &all, text) {
                if lost_since.get_or_insert_with(Instant::now).elapsed() >= LOST_FOR {
                    return Landed::Lost(all);
                }
            } else {
                lost_since = None;
            }
        }
        // 有的软件读走后要过一会儿才改完文字；怎么问都看不到的，等也没用。
        let hopeless = verdict == Landed::Unknown && more.is_none() && !missed;
        // 看得到全文就多等等；不能改的地方，等也不会变。
        let limit = if more.is_some() && !still_copied && !job.capture.read_only { LATE_NEWS } else { LANDING_TIMEOUT };
        if verdict == Landed::Yes || hopeless || began.elapsed() >= limit {
            return verdict;
        }
        thread::sleep(Duration::from_millis(30));
    }
}

/// 终端里，或者原文只有一行时，英文也写成一行。没认出来的终端多半也只选得中一行，这样就不会被逐行执行。
/// `lines`：用户要的就是好几行，那只有终端还压成一行。
fn shaped(capture: &Capture, english: &str, lines: bool) -> String {
    let single = !lines && capture.selected.as_ref().is_some_and(|(text, _)| !selection::same_form(text).contains('\n'));
    if single || capture.target.kind == Kind::Terminal { one_line(english) } else { english.to_owned() }
}

/// 终端把换行当成回车，贴多行可能会直接执行；别的控制字符也可能被当成命令。
fn one_line(text: &str) -> String {
    text.split(char::is_control).map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::{Landed, judge, one_line};

    #[test]
    fn only_new_english_counts_as_written() {
        let judge = |more, now| judge(Some("你好"), "Hi", more, now);
        assert_eq!(judge(Some(true), None), Landed::Yes);
        // 软件自动选中了刚贴的英文。
        assert_eq!(judge(None, Some("Hi\r\n")), Landed::Yes);
        // 原文还选中着：哪怕看不到全文，也知道没换。
        assert_eq!(judge(None, Some("你好")), Landed::Still);
        assert_eq!(judge(Some(false), Some("你好\n")), Landed::Still);
        // 原文没了，全文里也没有多出英文，不能说换好了。
        assert_eq!(judge(Some(false), Some("")), Landed::Missing);
        // 什么都看不到，不能说成功，也不能说失败。
        assert_eq!(judge(None, None), Landed::Unknown);
    }

    #[test]
    fn inserting_without_a_selection_is_checked_too() {
        assert_eq!(judge(None, "Hi", Some(true), None), Landed::Yes);
        assert_eq!(judge(None, "Hi", Some(false), None), Landed::Unknown);
    }

    #[test]
    fn nothing_pasted_into_a_terminal_can_press_enter() {
        assert_eq!(one_line("rm x\r\n\r\n  then y\n"), "rm x then y");
        assert_eq!(one_line("a\rb\u{1b}[201~c"), "a b [201~c");
    }
}
