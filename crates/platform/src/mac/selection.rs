//! 读出选中的文字。先问辅助功能接口，不碰剪贴板；读不到再模拟复制。

use std::thread;
use std::time::{Duration, Instant};

use objc2_application_services::AXError;
use objc2_core_foundation::{CFRetained, CFString};

use crate::system::ax::{self, Element};
use crate::system::clipboard::{self, Snapshot};
use crate::system::keys;
use crate::system::target::{Target, front_pid};
use crate::words::{is_whole_line, squashed};

pub use crate::common::{Field, Unclear};
pub use crate::words::{occurrences, only_lost, same_form};

/// 按下复制键后，等剪贴板变化的时间。
const COPY_TIMEOUT: Duration = Duration::from_millis(400);
pub const HELD_TIMEOUT: Duration = Duration::from_secs(2);
pub const CALM: Duration = Duration::ZERO;
/// 按下复制键后没动静，再替用户看着剪贴板这么久：晚到的复制会冲掉用户的内容。
const WATCH_LATE_COPY: Duration = Duration::from_secs(3);

/// 能打字的几种控件。
const FIELDS: &[&str] = &["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"];
/// 只能看的。
const SHOWN: &[&str] = &["AXWebArea", "AXStaticText", "AXImage", "AXLink", "AXButton", "AXHeading"];

pub(crate) fn focused() -> Result<Element, AXError> {
    ax::focused(front_pid().ok_or(AXError::NoValue)?)
}

/// 能写字的地方。
pub(crate) fn can_type(element: &Element) -> bool {
    element.settable("AXValue")
        || element.string("AXRole").is_some_and(|role| FIELDS.contains(&role.as_str())) && element.settable("AXSelectedText")
}

/// 读当前焦点。对方不回应就当作读不到。
pub fn field() -> Field {
    let element = match focused() {
        Ok(element) => element,
        // 对方好好答了，只是没有焦点。
        Err(AXError::NoValue) => return Field { answered: true, ..Field::default() },
        Err(_) => return Field::default(),
    };
    // 密码框不读内容。
    if element.is_password() {
        return Field { answered: true, password: true, ..Field::default() };
    }
    let shown = || element.string("AXRole").is_some_and(|role| SHOWN.contains(&role.as_str()));
    let typing = can_type(&element);
    // 替别人接按键的输入框说“没选中”，等于没说。
    let said = selected(&element).filter(|text| !text.is_empty() || !is_stand_in(&element));
    Field {
        answered: true,
        nothing: typing && said.as_deref() == Some("") && element.frame().is_some_and(|frame| frame.is_roomy()),
        selected: said,
        password: false,
        read_only: if typing { Some(false) } else { shown().then_some(true) },
    }
}

/// 网页里的元素，浏览器会说它的类名。
fn is_stand_in(element: &Element) -> bool {
    crate::common::is_stand_in(&element.strings("AXDOMClassList").join(" "))
}

fn selected(element: &Element) -> Option<String> {
    let said = element.string("AXSelectedText");
    if said.as_ref().is_some_and(|text| !text.is_empty()) {
        return said;
    }
    // 网页上不能编辑的文字，浏览器用另一套接口报选区。
    let marks = element.get("AXSelectedTextMarkerRange").ok();
    let marked = marks.and_then(|marks| element.ask("AXStringForTextMarkerRange", &marks));
    let marked = marked.and_then(|text| text.downcast::<CFString>().ok()).map(|text: CFRetained<CFString>| text.to_string());
    marked.filter(|text| !text.trim().is_empty()).or(said)
}

/// 当前输入框里的全文，去掉了空白，统一了引号，只用来比较。读不到时是 `None`。
pub fn whole() -> Option<String> {
    let element = focused().ok()?;
    if element.is_password() || element.number("AXNumberOfCharacters").is_some_and(|count| count > 200_000) {
        return None;
    }
    element.string("AXValue").map(|all| squashed(&all))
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
    thread::spawn(move || {
        let (began, front) = (Instant::now(), front_pid());
        while clipboard::sequence() == before {
            if began.elapsed() >= WATCH_LATE_COPY {
                return;
            }
            thread::sleep(Duration::from_millis(15));
        }
        // 用户自己按的复制不能动：这时 ⌘ 还按着，或者已经换了软件。
        if !keys::command_is_down() && front_pid() == front {
            let _ = original.restore();
        }
    });
}
