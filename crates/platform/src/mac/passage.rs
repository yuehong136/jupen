//! 光标所在的这一段：边打边译用。只问，不按键，也不碰剪贴板。

use std::thread;
use std::time::{Duration, Instant};

use objc2_application_services::AXValueType;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRange, CFString, CFType};
use objc2_core_graphics::{
    CGEventSource, CGEventSourceStateID, CGEventType, CGSessionCopyCurrentDictionary, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGWindowOwnerPID,
};

use crate::common::paragraph;
use crate::system::ax::{self, Element};
use crate::system::place;
use crate::system::selection::{can_type, focused};
use crate::system::target::{front_pid, running};

pub use crate::common::{Look, Passage};
pub use crate::words::same_form;

/// 比这长的段落不译：停一下就要重写一遍，又慢又费钱。
pub const MAX_CHARS: usize = 600;
/// 选中以后，最多等软件这么久。
const SELECTED_WITHIN: Duration = Duration::from_millis(400);
/// 整个输入框最多看这么多字。
const MAX_ALL: i64 = 5000;

/// 现在看一眼。对方没回应也算不关我们的事，等下次。
pub fn look() -> Look {
    read().map_or(Look::Nothing, Look::At)
}

fn read() -> Option<Passage> {
    let element = focused().ok()?;
    if element.is_password() || !can_type(&element) {
        return None;
    }
    let caret = element.range("AXSelectedTextRange").filter(|range| range.length == 0)?;
    // 太长的，先问有多长再决定看不看，免得把整本书都搬过来。
    let long = element.number("AXNumberOfCharacters").is_some_and(|count| count > MAX_ALL);
    let (all, start, text) = if long {
        let (from, text) = around(&element, caret.location)?;
        (None, from, text)
    } else {
        let all = element.string("AXValue")?;
        let (from, text) = paragraph(&all, usize::try_from(caret.location).ok()?);
        (Some(all), from, text)
    };
    if text.chars().count() > MAX_CHARS {
        return None;
    }
    let range = CFRange { location: start as isize, length: text.encode_utf16().count() as isize };
    Some(Passage {
        field: identity(&element),
        caret_first: !text.is_empty() && caret.location == 0,
        composing: composing(&element),
        lines: if text.is_empty() { Vec::new() } else { place::boxes(&element, range).unwrap_or_default() },
        all: all.map(|all| same_form(&all)),
        text,
    })
}

/// 很长的文章里，只要光标附近的一小截。
fn around(element: &Element, caret: isize) -> Option<(usize, String)> {
    let reach = MAX_CHARS as isize * 2;
    let from = (caret - reach).max(0);
    let total = element.number("AXNumberOfCharacters")? as isize;
    let range = CFRange { location: from, length: (caret + reach).min(total) - from };
    let near = element.ask("AXStringForRange", ax::pack(&range, AXValueType::CFRange)?.as_ref())?;
    let near = near.downcast::<CFString>().ok()?.to_string();
    let (at, text) = paragraph(&near, (caret - from) as usize);
    Some((from as usize + at, text))
}

/// 同一个输入框每次都一样。系统不给编号，用它在哪个程序、排在什么位置来认。
fn identity(element: &Element) -> Vec<i32> {
    let mut id = vec![front_pid().unwrap_or_default() as i32];
    if let Some(frame) = element.frame() {
        // 打字时输入框会往下长，所以不算下边。
        id.extend([frame.left, frame.top, frame.right]);
    }
    id
}

/// 正在写字的输入框里的全文。密码框、只能看的和太长的都不看。
pub fn written() -> Option<String> {
    let element = focused().ok()?;
    let long = element.number("AXNumberOfCharacters").is_some_and(|count| count > MAX_ALL);
    (!long && !element.is_password() && can_type(&element)).then(|| element.string("AXValue")).flatten()
}

/// 选中这一段，好让写回把它换掉。写的字已经不是 `text` 了，或者软件不让选，就什么也不动。
pub fn select(text: &str) -> bool {
    let pick = || {
        let element = focused().ok()?;
        let caret = element.range("AXSelectedTextRange").filter(|range| range.length == 0)?;
        let all = element.string("AXValue")?;
        let (from, now) = paragraph(&all, usize::try_from(caret.location).ok()?);
        (same_form(&now) == same_form(text)).then_some(())?;
        let range = CFRange { location: from as isize, length: now.encode_utf16().count() as isize };
        // 软件忙的时候会答超时，其实只是慢。不看它怎么答，看下面是不是真的选中了。
        element.set("AXSelectedTextRange", ax::pack(&range, AXValueType::CFRange)?.as_ref());
        let began = Instant::now();
        while began.elapsed() < SELECTED_WITHIN {
            if element.string("AXSelectedText").is_some_and(|now| same_form(&now) == same_form(text)) {
                return Some(());
            }
            thread::sleep(Duration::from_millis(15));
        }
        None
    };
    pick().is_some()
}

/// 最前面是哪个软件。只用来看换没换。
pub fn front() -> isize {
    front_pid().unwrap_or_default() as isize
}

/// 键盘按下、鼠标点下和移动、滚轮。
const INPUTS: [CGEventType; 5] =
    [CGEventType::KeyDown, CGEventType::LeftMouseDown, CGEventType::RightMouseDown, CGEventType::MouseMoved, CGEventType::ScrollWheel];

/// 用户多久没碰键盘和鼠标了。只有时间，不知道按的是什么。
pub fn idle() -> Duration {
    let ago = |kind| CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::CombinedSessionState, kind);
    Duration::try_from_secs_f64(INPUTS.into_iter().map(ago).fold(f64::MAX, f64::min)).unwrap_or(Duration::MAX)
}

/// 锁屏了没有。问不出来就当没锁。
pub fn locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else { return false };
    // 只有锁着的时候才有这一项。
    let session = unsafe { session.cast_unchecked::<CFString, CFType>() };
    session.get(&CFString::from_str("CGSSessionScreenIsLocked")).is_some_and(|locked| {
        locked.downcast_ref::<CFBoolean>().is_some_and(CFBoolean::as_bool)
            || locked.downcast_ref::<CFNumber>().and_then(CFNumber::as_i64).is_some_and(|locked| locked != 0)
    })
}

/// 用户碰过几次键盘和鼠标，用来看期间有没有再动过。
pub fn last_input() -> u32 {
    let times = |kind| CGEventSource::counter_for_event_type(CGEventSourceStateID::CombinedSessionState, kind);
    INPUTS.into_iter().map(times).fold(0, u32::wrapping_add)
}

/// 输入法还在组字，拼音可能混在文字里。
fn composing(element: &Element) -> bool {
    match element.range("AXTextInputMarkedRange") {
        Some(range) => range.length > 0,
        // 软件不说，就看有没有输入法的候选框。
        None => candidates_shown(),
    }
}

/// 屏幕上有输入法的小窗口。只问窗口是谁的，不看里面，所以不用“录屏”权限。
fn candidates_shown() -> bool {
    let shown = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(windows) = CGWindowListCopyWindowInfo(shown, 0) else { return false };
    // SAFETY: 文档写明每一项都是字典，键是字符串。
    let windows = unsafe { windows.cast_unchecked::<CFDictionary<CFString, CFType>>() };
    let mut owners: Vec<i64> =
        windows.iter().filter_map(|window| window.get(unsafe { kCGWindowOwnerPID })?.downcast::<CFNumber>().ok()?.as_i64()).collect();
    owners.sort_unstable();
    owners.dedup();
    owners.into_iter().any(|pid| is_input_method(pid as u32))
}

/// 输入法都装在名叫“Input Methods”的文件夹里。
fn is_input_method(pid: u32) -> bool {
    let place = running(pid).and_then(|app| app.bundleURL()).and_then(|url| url.path());
    place.is_some_and(|place| place.to_string().contains("/Input Methods/"))
}
