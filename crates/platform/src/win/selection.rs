//! 读出选中的文字。先用界面自动化接口，不碰剪贴板；读不到再模拟复制。

use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationValuePattern,
    UIA_IsTextPatternAvailablePropertyId, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::core::{BSTR, Interface};

use crate::clipboard::{self, Snapshot};
use crate::common::{self, Area};
use crate::keys;
use crate::target::Target;
use crate::words::{is_whole_line, squashed};

pub use crate::common::{Field, Unclear};
pub use crate::words::{occurrences, only_lost, same_form};

/// 对方软件卡住时，最多等这么久。
const UIA_TIMEOUT: Duration = Duration::from_millis(400);
/// 按下复制键后，等剪贴板变化的时间。
const COPY_TIMEOUT: Duration = Duration::from_millis(400);
/// 剪贴板一直被占着时，等对方松手的时间。
pub const HELD_TIMEOUT: Duration = Duration::from_secs(2);
/// 只占了这么一会儿的不算卡住：剪贴板工具读一下就是这样。
const BRIEFLY_HELD: Duration = Duration::from_millis(20);
/// 改过剪贴板之后，等它安静这么久再按键。
pub const CALM: Duration = Duration::from_millis(40);
/// 对方松手后，再等晚到的复制结果。
const LATE_COPY: Duration = Duration::from_millis(200);
/// 按下复制键后没动静，再替用户看着剪贴板这么久：对方可能只是慢，晚到的复制会冲掉用户的内容。
const WATCH_LATE_COPY: Duration = Duration::from_secs(3);

/// 读当前焦点。对方不回应就当作读不到。
pub fn field() -> Field {
    on_uia_thread(|automation| {
        let element = unsafe { automation.GetFocusedElement() }.ok()?;
        let password = unsafe { element.CurrentIsPassword() }.is_ok_and(|yes| yes.as_bool());
        // 密码框不读内容。
        let said = if password { None } else { selected(automation, &element) };
        let nothing = matches!(&said, Some((text, true)) if text.is_empty()) && is_roomy(&element);
        // 替别人接按键的输入框说“没选中”，等于没说。
        let said = said.filter(|(text, _)| !text.is_empty() || !is_stand_in(&element));
        Some(Field {
            answered: true,
            nothing: nothing && said.is_some(),
            selected: said.map(|(text, _)| text),
            password,
            read_only: unsafe { element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
                .and_then(|value| unsafe { value.CurrentIsReadOnly() })
                .ok()
                .map(|yes| yes.as_bool()),
        })
    })
    .unwrap_or_default()
}

/// 当前输入框里这段文字出现了几次。读不到时是 `None`。
pub fn count(text: &str) -> Option<usize> {
    whole().map(|all| occurrences(&all, text))
}

/// 当前输入框里的全文，去掉了空白，统一了引号，只用来比较。读不到时是 `None`。
pub fn whole() -> Option<String> {
    on_uia_thread(|automation| {
        let element = unsafe { automation.GetFocusedElement() }.ok()?;
        let pattern: IUIAutomationTextPattern = unsafe { element.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
        let all = unsafe { pattern.DocumentRange().ok()?.GetText(200_000) }.ok()?;
        Some(squashed(&String::from_utf16_lossy(&all)))
    })
}

/// 在当前焦点处找到这段文字并选中它，给测试用。
pub fn pick(text: &str) -> bool {
    let text = text.to_owned();
    on_uia_thread(move |automation| unsafe {
        // 这种字符串不能跨线程传，到了那边再转。
        let text = BSTR::from(text);
        let element = automation.GetFocusedElement().ok()?;
        let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let range = pattern.DocumentRange().ok()?.FindText(&text, false, false).ok()?;
        range.Select().ok()
    })
    .is_some()
}

/// 问谁能拿到选区。网页上不能编辑的文字，自己答不了，要问装着它的整个网页，这时后一项是 `false`。
pub(crate) fn pattern(automation: &IUIAutomation, element: &IUIAutomationElement) -> Option<(IUIAutomationTextPattern, bool)> {
    unsafe {
        if let Ok(own) = element.GetCurrentPatternAs(UIA_TextPatternId) {
            return Some((own, true));
        }
        let knows = automation.CreatePropertyCondition(UIA_IsTextPatternAvailablePropertyId, &VARIANT::from(true)).ok()?;
        let outer = automation.CreateTreeWalker(&knows).ok()?.NormalizeElement(element).ok()?;
        Some((outer.GetCurrentPatternAs(UIA_TextPatternId).ok()?, false))
    }
}

fn is_roomy(element: &IUIAutomationElement) -> bool {
    unsafe { element.CurrentBoundingRectangle() }
        .is_ok_and(|area| Area { left: area.left, top: area.top, right: area.right, bottom: area.bottom }.is_roomy())
}

/// 网页里的元素，类名就是它在网页里的类名。
fn is_stand_in(element: &IUIAutomationElement) -> bool {
    unsafe { element.CurrentClassName() }.is_ok_and(|classes| common::is_stand_in(&String::from_utf16_lossy(&classes)))
}

/// 选中的字，和这是不是焦点那一块自己说的。
fn selected(automation: &IUIAutomation, element: &IUIAutomationElement) -> Option<(String, bool)> {
    let (pattern, own) = pattern(automation, element)?;
    let ranges = unsafe { pattern.GetSelection() }.ok()?;
    let mut text = String::new();
    for index in 0..unsafe { ranges.Length() }.ok()? {
        let range = unsafe { ranges.GetElement(index) }.ok()?;
        text.push_str(&String::from_utf16_lossy(&unsafe { range.GetText(crate::MAX_CHARS as i32 * 2 + 2) }.ok()?));
    }
    // 整个网页说没选中，不代表焦点那一块没选中：有的编辑器自己画选区。
    (own || !text.trim().is_empty()).then_some((text, own))
}

/// 每次开一个线程来问，对方卡住也不会拖住我们。
pub(crate) fn on_uia_thread<T: Send + 'static>(work: impl FnOnce(&IUIAutomation) -> Option<T> + Send + 'static) -> Option<T> {
    let (answer, answers) = channel();
    thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok().and_then(|automation| {
            if let Ok(timeouts) = automation.cast::<IUIAutomation2>() {
                let limit = UIA_TIMEOUT.as_millis() as u32;
                let _ = timeouts.SetConnectionTimeout(limit);
                let _ = timeouts.SetTransactionTimeout(limit);
            }
            work(&automation)
        });
        let _ = answer.send(result);
        if com.is_ok() {
            CoUninitialize();
        }
    });
    answers.recv_timeout(UIA_TIMEOUT * 2).ok().flatten()
}

/// 模拟复制，读出文字。`Ok(None)` 是没选中。剪贴板会留下复制的内容，由调用者还原。
/// `calm`：先等剪贴板安静这么久再按复制键。刚改过剪贴板时要等，否则会撞上赶来读的程序。
fn copy_out(target: &Target, calm: Duration) -> Result<Option<String>, Unclear> {
    for _ in 0..2 {
        clipboard::wait_until_calm(calm, HELD_TIMEOUT).ok_or(Unclear::CannotCopy)?;
        let before = clipboard::sequence();
        if !keys::copy() {
            return Err(Unclear::CannotCopy);
        }
        match wait_for_copy(before) {
            Waited::Copied => return copied_text(target),
            Waited::Nothing => return Ok(None),
            Waited::Contended => {
                // 对方可能写不进去而悄悄放弃，也可能晚一点才写。等安静了看一眼，没有就重来。
                clipboard::wait_until_calm(LATE_COPY, HELD_TIMEOUT).ok_or(Unclear::CannotCopy)?;
                if clipboard::sequence() != before {
                    return copied_text(target);
                }
            }
        }
    }
    Err(Unclear::CannotCopy)
}

fn copied_text(target: &Target) -> Result<Option<String>, Unclear> {
    if clipboard::copied_without_selection() {
        return Ok(None);
    }
    let text = clipboard::text().ok_or(Unclear::CannotCopy)?;
    if target.copies_whole_lines() && is_whole_line(&text) {
        return Err(Unclear::MaybeWholeLine);
    }
    Ok(Some(text).filter(|text| !text.is_empty()))
}

enum Waited {
    Copied,
    /// 剪贴板一直空闲，却什么也没来：没有选中文字。
    Nothing,
    /// 什么也没来，但期间有人占着剪贴板，说明不了问题。
    Contended,
}

fn wait_for_copy(before: u32) -> Waited {
    let began = Instant::now();
    let mut held_since: Option<Instant> = None;
    let mut contended = false;
    while clipboard::sequence() == before {
        if began.elapsed() >= COPY_TIMEOUT {
            return if contended { Waited::Contended } else { Waited::Nothing };
        }
        if clipboard::is_held() {
            contended |= held_since.get_or_insert_with(Instant::now).elapsed() >= BRIEFLY_HELD;
        } else {
            held_since = None;
        }
        thread::sleep(Duration::from_millis(3));
    }
    Waited::Copied
}

/// 模拟复制，读出文字。剪贴板会留下复制的内容，由调用者还原。
pub fn by_copying(target: &Target) -> Result<Option<String>, Unclear> {
    copy_out(target, CALM)
}

/// 模拟复制，再把剪贴板恢复原样。
pub fn by_copying_quietly(target: &Target) -> Result<Option<String>, Unclear> {
    let original = Snapshot::take().map_err(|_| Unclear::CannotCopy)?;
    if original.irreplaceable {
        return Err(Unclear::CannotCopy);
    }
    let before = clipboard::sequence();
    let text = copy_out(target, Duration::ZERO);
    if clipboard::sequence() == before {
        watch_for_late_copy(original, before, target.pids.clone());
    } else {
        let _ = original.restore();
    }
    match text {
        // 对方卡住了，没动静不等于没选中。
        Ok(None) if !target.is_responding() => Err(Unclear::CannotCopy),
        text => text,
    }
}

/// 对方太慢，复制的结果可能过一会儿才到，把用户的内容冲掉。到了就放回去。
fn watch_for_late_copy(original: Snapshot, before: u32, pids: Vec<u32>) {
    thread::spawn(move || {
        let began = Instant::now();
        while clipboard::sequence() == before {
            if began.elapsed() >= WATCH_LATE_COPY {
                return;
            }
            thread::sleep(Duration::from_millis(15));
        }
        // 别的程序写的、用户自己按的复制，都不能动。
        if !keys::ctrl_is_down() && pids.contains(&clipboard::owner()) {
            let _ = original.restore();
        }
    });
}
