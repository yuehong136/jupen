//! 选中的文字在屏幕上的哪里。纸条要盖在那几行上，所以单位都是真实像素。
//! 只问，不按键，也不碰剪贴板。

use std::ffi::c_void;
use std::slice;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible, IUIAutomation, IUIAutomationTextRange};
use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetCursorPos, GetGUIThreadInfo, GetWindowThreadProcessId, OBJID_CARET};
use windows::core::Interface;

use crate::common::lines;
use crate::selection::{self, on_uia_thread};
use crate::target::{Kind, Target};

pub use crate::common::{Area, Place};

/// 浏览器第一次被问时，要现场准备这些信息，每问一次多准备好一点。最多反复问这么久。
const WARM_UP: Duration = Duration::from_millis(500);
const ASK_AGAIN: Duration = Duration::from_millis(30);

/// 问目标窗口：选中的文字在哪。依次退到光标、鼠标。
/// `selected`：已经知道有没有选中文字。没选中就直接找光标，不白等。
pub fn find(target: &Target, selected: bool) -> Place {
    // 权限比我们高的窗口什么都不会说，不用等。
    if target.kind != Kind::Elevated {
        if let Some(lines) = selected.then(|| text(target)).flatten() {
            return Place::Text(lines);
        }
        if let Some(caret) = caret(target) {
            return Place::Caret(caret);
        }
    }
    let mut mouse = POINT::default();
    let _ = unsafe { GetCursorPos(&mut mouse) };
    Place::Mouse(mouse.x, mouse.y)
}

fn text(target: &Target) -> Option<Vec<Area>> {
    // Chrome、Edge，和用同一套内核做的软件。
    let slow_start = target.class.starts_with("Chrome_WidgetWin");
    let began = Instant::now();
    loop {
        if let Some(lines) = on_uia_thread(chosen) {
            return Some(lines);
        }
        if !slow_start || began.elapsed() >= WARM_UP {
            return None;
        }
        thread::sleep(ASK_AGAIN);
    }
}

/// 选中的文字一行一块，至少有一块。
fn chosen(automation: &IUIAutomation) -> Option<Vec<Area>> {
    let mut areas = Vec::new();
    unsafe {
        let element = automation.GetFocusedElement().ok()?;
        if element.CurrentIsPassword().is_ok_and(|yes| yes.as_bool()) {
            return None;
        }
        let ranges = selection::pattern(automation, &element)?.0.GetSelection().ok()?;
        for index in 0..ranges.Length().ok()? {
            areas.extend(boxes(&ranges.GetElement(index).ok()?)?);
        }
    }
    let lines = lines(areas);
    (!lines.is_empty()).then_some(lines)
}

/// 一段文字在屏幕上占的地方，一行一块。
pub(crate) fn boxes(range: &IUIAutomationTextRange) -> Option<Vec<Area>> {
    let found = unsafe { numbers::<f64>(range.GetBoundingRectangles().ok()?) };
    Some(lines(
        found
            .as_chunks::<4>()
            .0
            .iter()
            .map(|n| Area {
                left: n[0].round() as i32,
                top: n[1].round() as i32,
                right: (n[0] + n[2]).round() as i32,
                bottom: (n[1] + n[3]).round() as i32,
            })
            .collect(),
    ))
}

/// 取出一串整数，比如输入框的编号。
pub(crate) fn whole_numbers(array: *mut SAFEARRAY) -> Vec<i32> {
    // SAFETY: 界面自动化接口交来的编号都是 `VT_I4` 数组，归我们所有。
    unsafe { numbers(array) }
}

/// 取出数组里的数，并释放它。
///
/// # Safety
/// `array` 是空指针，或者是归调用者所有、里面正好是 `T` 的数组。
unsafe fn numbers<T: Copy>(array: *mut SAFEARRAY) -> Vec<T> {
    if array.is_null() {
        return Vec::new();
    }
    let mut data: *mut c_void = std::ptr::null_mut();
    unsafe {
        let count = SafeArrayGetUBound(array, 1).map_or(0, |last| (last + 1).max(0) as usize);
        let mut found = Vec::new();
        if count > 0 && SafeArrayAccessData(array, &mut data).is_ok() {
            found = slice::from_raw_parts(data.cast::<T>(), count).to_vec();
            let _ = SafeArrayUnaccessData(array);
        }
        let _ = SafeArrayDestroy(array);
        found
    }
}

fn caret(target: &Target) -> Option<Area> {
    system_caret(target.window()).or_else(|| {
        let focus = target.focus().0 as isize;
        // 浏览器自己画光标，要这样问。对方卡住时也不能拖住我们，所以放到那个线程里。
        on_uia_thread(move |_| drawn_caret(HWND(focus as *mut _)))
    })
}

/// 用系统光标的软件：记事本、传统输入框。
fn system_caret(window: HWND) -> Option<Area> {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let mut origin = POINT::default();
    unsafe {
        GetGUIThreadInfo(GetWindowThreadProcessId(window, None), &mut info).ok()?;
        if info.hwndCaret.is_invalid() || !ClientToScreen(info.hwndCaret, &mut origin).as_bool() {
            return None;
        }
    }
    let caret = info.rcCaret;
    (caret.bottom > caret.top).then_some(Area {
        left: origin.x + caret.left,
        top: origin.y + caret.top,
        right: origin.x + caret.right,
        bottom: origin.y + caret.bottom,
    })
}

fn drawn_caret(window: HWND) -> Option<Area> {
    let (mut left, mut top, mut width, mut height) = (0, 0, 0, 0);
    unsafe {
        let mut found: *mut c_void = std::ptr::null_mut();
        AccessibleObjectFromWindow(window, OBJID_CARET.0 as u32, &IAccessible::IID, &mut found).ok()?;
        if found.is_null() {
            return None;
        }
        // SAFETY: 上面按 IAccessible 要的，成功时归我们所有。
        IAccessible::from_raw(found).accLocation(&mut left, &mut top, &mut width, &mut height, &VARIANT::from(0i32)).ok()?;
    }
    // 焦点离开输入框以后，浏览器还会报上一次的光标，宽度是零。
    (width > 0 && height > 0).then_some(Area { left, top, right: left + width, bottom: top + height })
}
