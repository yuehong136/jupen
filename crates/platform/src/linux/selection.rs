//! 读出选中的文字。先问无障碍接口，不碰剪贴板；读不到再模拟复制。

use std::thread;
use std::time::{Duration, Instant};

use crate::system::atspi::{self, Element, Missing};
use crate::system::clipboard::{self, Snapshot};
use crate::system::keys;
use crate::system::target::{Target, app_name, front_pid, window};
use crate::words::{is_whole_line, squashed};

pub use crate::common::{Field, Unclear};
pub use crate::words::{occurrences, only_lost, same_form};

/// 按下复制键后，等剪贴板变化的时间。
const COPY_TIMEOUT: Duration = Duration::from_millis(400);
pub const HELD_TIMEOUT: Duration = Duration::from_secs(2);
pub const CALM: Duration = Duration::ZERO;
/// 按下复制键后没动静，再替用户看着剪贴板这么久：晚到的复制会冲掉用户的内容。
const WATCH_LATE_COPY: Duration = Duration::from_secs(3);
/// Wayland 上看不出是不是用户自己按的复制，只多看这一小会儿：这么快用户还来不及动手。
const WATCH_BLINDLY: Duration = Duration::from_millis(500);

pub(crate) fn focused() -> Result<Element, Missing> {
    atspi::focused(front_pid())
}

/// 读当前焦点。对方不回应就当作读不到。
pub fn field() -> Field {
    let element = match focused() {
        Ok(element) => element,
        Err(Missing::Nothing) => return Field { answered: true, ..Field::default() },
        Err(Missing::Silent) => return in_a_plain_terminal(),
    };
    // 密码框不读内容。
    if element.is_password() {
        return Field { answered: true, password: true, ..Field::default() };
    }
    let Some(can_type) = element.can_type() else { return Field::default() };
    let selected = element.selected_text();
    let nothing = can_type && selected.as_deref() == Some("") && element.frame().is_some_and(|frame| frame.is_roomy());
    Field { answered: true, selected, nothing, password: false, read_only: Some(!can_type) }
}

/// Alacritty、kitty 这些终端没接无障碍接口，但用鼠标选中的字，X 那边直接要得到。
fn in_a_plain_terminal() -> Field {
    let Some(pid) = front_pid() else { return Field::default() };
    if !crate::system::target::is_terminal(&app_name(pid)) {
        return Field::default();
    }
    Field { answered: true, selected: clipboard::picked(&[pid]), ..Field::default() }
}

/// 当前输入框里的全文，去掉了空白，统一了引号，只用来比较。读不到时是 `None`。
pub fn whole() -> Option<String> {
    let element = focused().ok()?;
    if element.is_password() || element.length().is_some_and(|count| count > 200_000) {
        return None;
    }
    element.whole_text().map(|all| squashed(&all))
}

/// 模拟复制，读出文字。剪贴板会留下复制的内容，由调用者还原。
pub fn by_copying(target: &Target) -> Result<Option<String>, Unclear> {
    let before = clipboard::sequence();
    if !keys::copy() {
        return Err(Unclear::CannotCopy);
    }
    let began = Instant::now();
    while clipboard::sequence() == before {
        if began.elapsed() >= COPY_TIMEOUT {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(5));
    }
    clipboard::copied_for_us();
    let Some(text) = clipboard::text() else { return Ok(None) };
    if target.copies_whole_lines() && is_whole_line(&text) {
        return Err(Unclear::MaybeWholeLine);
    }
    Ok(Some(text))
}

/// 模拟复制，再把剪贴板恢复原样。
pub fn by_copying_quietly(target: &Target) -> Result<Option<String>, Unclear> {
    let original = Snapshot::take().map_err(|_| Unclear::CannotCopy)?;
    if original.irreplaceable {
        return Err(Unclear::CannotCopy);
    }
    let before = clipboard::sequence();
    let text = by_copying(target);
    if clipboard::sequence() == before {
        watch_for_late_copy(original, before);
    } else {
        let _ = original.restore();
    }
    text
}

/// 对方太慢，复制的结果可能过一会儿才到，把用户的内容冲掉。到了就放回去。
fn watch_for_late_copy(original: Snapshot, before: isize) {
    let limit = if keys::only_to_focus() { WATCH_BLINDLY } else { WATCH_LATE_COPY };
    thread::spawn(move || {
        let (began, front) = (Instant::now(), window());
        while clipboard::sequence() == before {
            if began.elapsed() >= limit {
                return;
            }
            thread::sleep(Duration::from_millis(15));
        }
        // 用户自己按的复制不能动：这时 Ctrl 还按着，或者已经换了窗口。
        if !keys::control_is_down() && window() == front {
            let _ = original.restore();
        }
    });
}
