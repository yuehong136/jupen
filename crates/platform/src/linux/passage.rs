//! 光标所在的这一段：边打边译用。只问，不按键，也不碰剪贴板。

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rune_dbus::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, MapState};

use crate::common::paragraph;
use crate::system::atspi::{self, EMBEDDED, Element};
use crate::system::place;
use crate::system::selection::focused;
use crate::system::target::window;
use crate::system::x::{self, X, on_wayland};

pub use crate::common::{Look, Passage};
pub use crate::words::same_form;

/// 比这长的段落不译：停一下就要重写一遍，又慢又费钱。
pub const MAX_CHARS: usize = 600;
/// 选中以后，最多等软件这么久。
const SELECTED_WITHIN: Duration = Duration::from_millis(400);
/// 整个输入框最多看这么多字。
const MAX_ALL: i32 = 5000;

/// 现在看一眼。对方没回应也算不关我们的事，等下次。
pub fn look() -> Look {
    read().map_or(Look::Nothing, Look::At)
}

fn read() -> Option<Passage> {
    // Wayland 上不知道字在屏幕哪里，也不知道输入法是不是正在组字，译文会盖在别处。
    if on_wayland() {
        return None;
    }
    let field = focused().ok()?;
    if field.is_password() || field.can_type() != Some(true) || field.selection()?.is_some() {
        return None;
    }
    let element = field.clone().innermost();
    let here = Here::read(&element)?;
    if here.text.chars().count() > MAX_CHARS {
        return None;
    }
    let mut id = DefaultHasher::new();
    format!("{field:?}").hash(&mut id);
    let id = id.finish();
    Some(Passage {
        field: vec![id as i32, (id >> 32) as i32],
        caret_first: !here.text.is_empty() && element.caret() == Some(0),
        composing: composing(),
        lines: if here.text.is_empty() { Vec::new() } else { place::boxes(&element, here.from, here.to).unwrap_or_default() },
        all: here.whole.then(|| field.whole_text()).flatten().map(|all| same_form(&all)),
        text: here.text,
    })
}

/// 光标所在的一段：文字，和它从第几个字到第几个字。
struct Here {
    text: String,
    from: i32,
    to: i32,
    /// 输入框不长，看得了全文。
    whole: bool,
}

impl Here {
    fn read(element: &Element) -> Option<Self> {
        let (caret, length) = (element.caret()?, element.length()?);
        // 太长的只要光标附近的一小截，免得把整本书都搬过来。
        let whole = length <= MAX_ALL;
        let reach = MAX_CHARS as i32 * 2;
        let (start, end) = if whole { (0, -1) } else { ((caret - reach).max(0), (caret + reach).min(length)) };
        let near = element.text(start, end)?;
        // 接口按字数，`paragraph` 按 UTF-16 数。
        let units = |count: i32| near.chars().take(count.max(0) as usize).map(char::len_utf16).sum();
        let (at, text) = paragraph(&near, units(caret - start));
        if text.contains(EMBEDDED) {
            return None;
        }
        let mut left = at;
        let before = near.chars().take_while(|c| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some() && at > 0).count();
        let from = start + before as i32;
        Some(Self { to: from + text.chars().count() as i32, from, text, whole })
    }
}

/// 正在写字的输入框里的全文。密码框、只能看的和太长的都不看。
pub fn written() -> Option<String> {
    let field = focused().ok()?;
    let long = field.length().is_some_and(|count| count > MAX_ALL);
    (!long && !field.is_password() && field.can_type() == Some(true)).then(|| field.whole_text()).flatten()
}

/// 选中这一段，好让写回把它换掉。写的字已经不是 `text` 了，或者软件不让选，就什么也不动。
pub fn select(text: &str) -> bool {
    let pick = || {
        let element = focused().ok()?.innermost();
        let here = Here::read(&element)?;
        (same_form(&here.text) == same_form(text)).then_some(())?;
        let began = Instant::now();
        while began.elapsed() < SELECTED_WITHIN {
            // 软件忙的时候会答“没选成”，其实只是慢。不听它怎么说，只看是不是真的选中了。
            element.select(here.from, here.to);
            if element.selected_text().is_some_and(|now| same_form(&now) == same_form(text)) {
                return Some(());
            }
            thread::sleep(Duration::from_millis(15));
        }
        None
    };
    pick().is_some()
}

/// 最前面是哪个窗口。只用来看换没换。
pub fn front() -> isize {
    match window() {
        Some(window) => window as isize,
        // Wayland 上没有窗口编号，用焦点在哪个程序里来认。
        None => atspi::focused(None).ok().and_then(|element| element.pid()).unwrap_or_default() as isize,
    }
}

/// 用户多久没碰键盘和鼠标了。只有时间，不知道按的是什么。
pub fn idle() -> Duration {
    x::idle().unwrap_or(Duration::ZERO)
}

/// 锁屏了没有。问不出来就当没锁。Wayland 上问不到空闲多久，只能靠它知道人走开了。
pub fn locked() -> bool {
    const PLACES: [(&str, &str); 2] =
        [("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"), ("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver")];
    let Ok(bus) = Connection::session() else { return false };
    let active = |(name, at)| bus.call(Some(name), at, Some(name), "GetActive", &(), Duration::from_secs(2)).unwrap_or(false);
    PLACES.into_iter().any(active)
}

/// 用户最后一次碰键盘或鼠标的标记，用来看期间有没有再动过。
pub fn last_input() -> u32 {
    static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
    static LAST: Mutex<u32> = Mutex::new(0);
    // 系统只说“多久以前”，每次算出来会差几毫秒。差得不多就还是同一次。
    let at = (BEGAN.elapsed().as_millis() as i64 - idle().as_millis() as i64) as u32;
    let mut last = LAST.lock().unwrap_or_else(|broken| broken.into_inner());
    if last.abs_diff(at) > 30 {
        *last = at;
    }
    *last
}

/// 输入法还在组字：屏幕上有它的候选框。
fn composing() -> bool {
    let shown = || {
        let x = X::shared()?;
        let windows = x.conn.query_tree(x.root).ok()?.reply().ok()?.children;
        // 候选框总是最上面的几个之一。
        windows.into_iter().rev().take(12).find(|window| {
            let state = x.conn.get_window_attributes(*window).ok().and_then(|asked| asked.reply().ok());
            state.is_some_and(|state| state.map_state == MapState::VIEWABLE)
                && x.class(*window).is_some_and(|class| INPUT_METHODS.iter().any(|name| class.to_lowercase().starts_with(name)))
        })
    };
    shown().is_some()
}

const INPUT_METHODS: &[&str] = &["fcitx", "ibus", "sogou"];
