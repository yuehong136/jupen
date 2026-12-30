//! 任务栏上认得出是朱批。
//!
//! 窗口带着图标出来，任务栏却画成 Windows 的默认图标：它在窗口刚冒出来时来问，那时窗口正忙着画第一帧，没答上，
//! 以后就一直用默认的。重设一次小图标，它才会再来问；重设大图标没有用。

use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, TRUE, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_STYLE, GetWindowLongW, GetWindowThreadProcessId, ICON_SMALL, IMAGE_ICON, IsWindowVisible, LR_SHARED, LoadImageW,
    SendMessageW, WM_SETICON, WS_SYSMENU,
};
use windows::core::{BOOL, PCWSTR};

/// 窗口刚打开：等它看得见了，把图标再递一次。
pub fn show_icon() {
    thread::spawn(|| {
        for _ in 0..60 {
            thread::sleep(Duration::from_millis(50));
            if let Some(window) = window() {
                return hand_over(window);
            }
        }
    });
}

fn hand_over(window: HWND) {
    // SAFETY: 图标在程序文件里，编号 1（`build.rs` 放的）；共用的图标由系统收走。
    unsafe {
        let size = (GetDpiForWindow(window) / 4).clamp(24, 128).cast_signed();
        let me = GetModuleHandleW(None).unwrap_or_default();
        match LoadImageW(Some(me.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED) {
            Ok(icon) => {
                SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(icon.0 as isize)));
            }
            Err(e) => log!("取不到自己的图标：{e}"),
        }
    }
}

/// 自己的那张有标题栏的窗口。纸条没有标题栏，也不上任务栏。
fn window() -> Option<HWND> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut owner = 0;
        // SAFETY: `found` 指着下面的 `found`，枚举完以前一直在。
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut owner));
            let titled = GetWindowLongW(window, GWL_STYLE).cast_unsigned() & WS_SYSMENU.0 != 0;
            if owner == std::process::id() && titled && IsWindowVisible(window).as_bool() {
                *(found.0 as *mut Option<HWND>) = Some(window);
                return BOOL(0);
            }
        }
        TRUE
    }
    let mut found: Option<HWND> = None;
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut found) as isize)) };
    found
}
