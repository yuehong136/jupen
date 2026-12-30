//! 光标所在的这一段：边打边译用。只问，不按键，也不碰剪贴板。
//!
//! 我们看不到用户按了什么键。停手以后才问一次“这一段现在写着什么”，而且只在用户点名的软件里问。

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationTextEditPattern, IUIAutomationTextPattern, IUIAutomationTextRange,
    IUIAutomationValuePattern, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character, TextUnit_Paragraph,
    UIA_TextEditPatternId, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
    WS_EX_TOPMOST,
};
use windows::core::PWSTR;

use crate::common::is_blank;
use crate::place::{self, Area};
use crate::selection::on_uia_thread;
use crate::target::class_of;

pub use crate::common::{Look, Passage};
pub use crate::words::same_form;

/// 比这长的段落不译：停一下就要重写一遍，又慢又费钱。
pub const MAX_CHARS: usize = 600;
/// 选中以后，最多等软件这么久。
const SELECTED_WITHIN: Duration = Duration::from_millis(400);
/// 整个输入框最多看这么多字。
const MAX_ALL: usize = 5000;

/// 现在看一眼。对方没回应也算不关我们的事，等下次。
pub fn look() -> Look {
    on_uia_thread(|automation| Some(read(automation))).unwrap_or(Look::Nothing)
}

/// 正在写字的输入框里的全文。密码框、只能看的和太长的都不看。
pub fn written() -> Option<String> {
    on_uia_thread(|automation| {
        let (_, pattern) = editable(automation)?;
        let all = unsafe { pattern.DocumentRange().ok()?.GetText(MAX_ALL as i32 + 1) }.ok()?;
        (all.len() <= MAX_ALL).then(|| String::from_utf16_lossy(&all))
    })
}

/// 选中这一段，好让写回把它换掉。写的字已经不是 `text` 了，或者软件不让选，就什么也不动。
pub fn select(text: &str) -> bool {
    let text = text.to_owned();
    on_uia_thread(move |automation| {
        let (_, pattern) = editable(automation)?;
        let range = paragraph(&caret(&pattern)?)?;
        (same_form(&words(&range)?) == same_form(&text)).then_some(())?;
        unsafe { range.Select() }.ok()?;
        // 浏览器过一会儿才真的选中。没等到就去读，会以为什么也没选。
        let began = Instant::now();
        while began.elapsed() < SELECTED_WITHIN {
            let now = unsafe { pattern.GetSelection().and_then(|all| all.GetElement(0)) };
            if now.ok().and_then(|range| words(&range)).is_some_and(|now| same_form(&now) == same_form(&text)) {
                return Some(());
            }
            thread::sleep(Duration::from_millis(15));
        }
        None
    })
    .is_some()
}

/// 最前面是哪个窗口。只用来看换没换。
pub fn front() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}

/// 用户多久没碰键盘和鼠标了。只有时间，不知道按的是什么。
pub fn idle() -> Duration {
    Duration::from_millis(u64::from(unsafe { GetTickCount() }.wrapping_sub(last_input())))
}

/// 锁屏了没有。问不出来就当没锁。
pub fn locked() -> bool {
    let (mut info, mut size) = (PWSTR::null(), 0);
    if unsafe { WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut info, &mut size) }.is_err() {
        return false;
    }
    let all = info.0.cast::<WTSINFOEXW>();
    let known = size as usize >= size_of::<WTSINFOEXW>() && unsafe { (*all).Level } == 1;
    let locked = known && unsafe { (*all).Data.WTSInfoExLevel1.SessionFlags } == WTS_SESSIONSTATE_LOCK as i32;
    unsafe { WTSFreeMemory(info.0.cast()) };
    locked
}

/// 用户上一次碰键盘或鼠标的时刻，用来看期间有没有再动过。
pub fn last_input() -> u32 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut last) };
    last.dwTime
}

fn read(automation: &IUIAutomation) -> Look {
    let Some((element, pattern)) = editable(automation) else { return Look::Nothing };
    let Some(caret) = caret(&pattern) else { return Look::Nothing };
    let passage = || {
        let range = paragraph(&caret)?;
        let text = words(&range)?;
        let all = unsafe { pattern.DocumentRange().ok()?.GetText(MAX_ALL as i32 + 1) }.ok()?;
        let lines = if text.is_empty() { Vec::new() } else { place::boxes(&range).unwrap_or_default() };
        let before = unsafe {
            let before = pattern.DocumentRange().ok()?;
            before.MoveEndpointByRange(TextPatternRangeEndpoint_End, &caret, TextPatternRangeEndpoint_Start).ok()?;
            before.GetText(1).ok()?
        };
        Some(Passage {
            field: place::whole_numbers(unsafe { element.GetRuntimeId() }.ok()?),
            all: (all.len() <= MAX_ALL).then(|| same_form(&String::from_utf16_lossy(&all))),
            caret_first: !text.is_empty() && before.is_empty(),
            composing: composing(&element).unwrap_or_else(|| candidates_near(&lines)),
            lines,
            text,
        })
    };
    passage().map_or(Look::Nothing, Look::At)
}

/// 焦点处能写字、也让看里面的字的输入框。
/// Chrome 和 Edge 刚打开时什么也不说：被问过一次，窗口焦点再变过一次，才肯说里面有什么。平时切一次窗口就有了。
fn editable(automation: &IUIAutomation) -> Option<(IUIAutomationElement, IUIAutomationTextPattern)> {
    unsafe {
        let element = automation.GetFocusedElement().ok()?;
        // 问不出是不是密码框，就当作是。
        if element.CurrentIsPassword().map_or(true, |yes| yes.as_bool()) {
            return None;
        }
        let value = element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId);
        if value.is_ok_and(|value| value.CurrentIsReadOnly().is_ok_and(|yes| yes.as_bool())) {
            return None;
        }
        let pattern = element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        Some((element, pattern))
    }
}

/// 光标。用户选中了一段字就不算。
fn caret(pattern: &IUIAutomationTextPattern) -> Option<IUIAutomationTextRange> {
    unsafe {
        let ranges = pattern.GetSelection().ok()?;
        let range = (ranges.Length().ok()? == 1).then(|| ranges.GetElement(0).ok()).flatten()?;
        range.GetText(1).ok()?.is_empty().then_some(range)
    }
}

/// 光标所在的一段，去掉两头的空白和换行：换掉时不能把换行也吃了。
fn paragraph(caret: &IUIAutomationTextRange) -> Option<IUIAutomationTextRange> {
    unsafe {
        let range = caret.Clone().ok()?;
        range.ExpandToEnclosingUnit(TextUnit_Paragraph).ok()?;
        for (end, step) in [(TextPatternRangeEndpoint_End, -1), (TextPatternRangeEndpoint_Start, 1)] {
            loop {
                let text = String::from_utf16_lossy(&range.GetText(MAX_CHARS as i32 * 2 + 2).ok()?);
                let edge = if step < 0 { text.chars().next_back() } else { text.chars().next() };
                // 有的软件把换行和回车各算一个字，所以每次只挪一格，挪完再看。
                if !edge.is_some_and(is_blank) || range.MoveEndpointByUnit(end, TextUnit_Character, step).ok()? == 0 {
                    break;
                }
            }
        }
        Some(range)
    }
}

/// 太长的返回 `None`。
fn words(range: &IUIAutomationTextRange) -> Option<String> {
    let text = String::from_utf16_lossy(&unsafe { range.GetText(MAX_CHARS as i32 * 2 + 2) }.ok()?);
    (text.chars().count() <= MAX_CHARS).then_some(text)
}

/// 软件不说的时候是 `None`。
fn composing(element: &IUIAutomationElement) -> Option<bool> {
    unsafe {
        let pattern: IUIAutomationTextEditPattern = element.GetCurrentPatternAs(UIA_TextEditPatternId).ok()?;
        let active = pattern.GetActiveComposition().ok().and_then(|range| range.GetText(1).ok());
        Some(active.is_some_and(|text| !text.is_empty()))
    }
}

/// 老式的输入框不说有没有在组字，拼音也不在它的文字里。看有没有输入法的小窗口：
/// 替老式输入框显示拼音的那个，只在组字时出现；没有它，再看有没有候选框紧贴着正在写的那一行。
fn candidates_near(lines: &[Area]) -> bool {
    // 不用 EnumWindows：Windows 自带输入法的候选框归系统界面管，它列不出来。
    let mut last = None;
    // 一边数一边有窗口开关，可能绕圈，数到这么多就算了。
    for _ in 0..5000 {
        match unsafe { FindWindowExW(None, last, None, None) } {
            Ok(window) if spells(window) || floating(window).is_some_and(|area| hugs(area, lines)) => return true,
            Ok(window) => last = Some(window),
            Err(_) => return false,
        }
    }
    false
}

/// 正在替前面的软件显示拼音。
fn spells(window: HWND) -> bool {
    let owner = |window| unsafe { GetWindowThreadProcessId(window, None) };
    class_of(window) == "MSCTFIME Composition"
        && unsafe { IsWindowVisible(window) }.as_bool()
        && owner(window) == owner(unsafe { GetForegroundWindow() })
}

/// 别的程序浮在最上面、现在看得见的小窗口。
fn floating(window: HWND) -> Option<Area> {
    unsafe {
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        let on_top = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        if !on_top || !IsWindowVisible(window).as_bool() || owner == std::process::id() || window == GetForegroundWindow() {
            return None;
        }
        // Windows 自带的输入法平时把候选框藏在桌面后面，不算看得见。
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        let mut area = RECT::default();
        GetWindowRect(window, &mut area).ok()?;
        (cloaked == 0).then_some(Area { left: area.left, top: area.top, right: area.right, bottom: area.bottom })
    }
}

/// 这个小窗口是不是紧贴在其中一行的下面或上面。
fn hugs(window: Area, lines: &[Area]) -> bool {
    lines.iter().any(|line| {
        let tall = line.bottom - line.top;
        let gap = (window.top - line.bottom).max(line.top - window.bottom);
        let across = (line.left - 2 * tall..=line.right + 4 * tall).contains(&window.left);
        // 候选框最多十来行；桌面上的歌词、悬浮球碰巧盖着文字，不算紧贴。
        across && (-tall / 2..=2 * tall).contains(&gap) && window.bottom - window.top <= 14 * tall && window.right > window.left
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, width: i32, height: i32) -> Area {
        Area { left, top, right: left + width, bottom: top + height }
    }

    #[test]
    fn a_candidate_window_hugs_the_line_being_written() {
        let line = [area(100, 200, 160, 24)];
        assert!(hugs(area(250, 232, 420, 90), &line), "在这一行下面");
        assert!(hugs(area(250, 100, 420, 90), &line), "屏幕底下放不开，到了上面");
        assert!(!hugs(area(250, 400, 420, 90), &line), "离得远");
        assert!(!hugs(area(900, 232, 420, 90), &line), "在别处");
        assert!(!hugs(area(0, 0, 1920, 1080), &line), "整屏的罩子");
        assert!(!hugs(area(250, 232, 420, 90), &[]), "不知道文字在哪");
    }
}
