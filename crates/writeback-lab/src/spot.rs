//! 软件报告的文字位置准不准。只选中、只问，不按键盘上的字，也不碰剪贴板。

use std::time::Instant;

use platform::place::{self, Area, Place};
use platform::target::{Target, class_of};
use serde_json::{Value, json};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetWindowRect, IsWindowVisible};
use windows::core::BOOL;

/// `shot`：把那一小块屏幕存成 BMP，报告的位置画上红框，给人看准不准。
pub fn ask(window: HWND, selected: bool, shot: Option<&str>) -> Result<Value, String> {
    let target = Target::of(window);
    let began = Instant::now();
    let place = place::find(&target, selected);
    let took = began.elapsed();
    let (how, areas) = match &place {
        Place::Text(lines) => ("Text", lines.clone()),
        Place::Caret(caret) => ("Caret", vec![*caret]),
        Place::Mouse(..) => ("Mouse", vec![]),
    };
    if let Some(path) = shot
        && !areas.is_empty()
    {
        photograph(&areas, path)?;
    }
    Ok(json!({
        "app": target.app,
        "how": how,
        "areas": areas.iter().map(numbers).collect::<Vec<_>>(),
        "us": took.as_micros() as u64,
        "scale": f64::from(unsafe { GetDpiForWindow(window) }) / 96.0,
        "window": numbers(&bounds(window)),
        "page": page(window).map(|page| numbers(&page)),
    }))
}

fn numbers(area: &Area) -> [i32; 4] {
    [area.left, area.top, area.right, area.bottom]
}

pub fn bounds(window: HWND) -> Area {
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut rect) };
    Area { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
}

/// 浏览器里显示网页的那一块。网页知道文字离这块左上角多远，加起来就是真实位置。
fn page(window: HWND) -> Option<Area> {
    extern "system" fn visit(child: HWND, found: LPARAM) -> BOOL {
        // SAFETY: 指针来自下面的 `found`，EnumChildWindows 返回前一直有效。
        let found = unsafe { &mut *(found.0 as *mut Vec<Area>) };
        if class_of(child) == "Chrome_RenderWidgetHostHWND" && unsafe { IsWindowVisible(child) }.as_bool() {
            found.push(bounds(child));
        }
        true.into()
    }
    let mut found: Vec<Area> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(Some(window), Some(visit), LPARAM(&raw mut found as isize));
    }
    found.into_iter().max_by_key(|area| (area.right - area.left) * (area.bottom - area.top))
}

pub fn photograph(areas: &[Area], path: &str) -> Result<(), String> {
    const MARGIN: i32 = 16;
    let left = areas.iter().map(|a| a.left).min().unwrap_or(0) - MARGIN;
    let top = areas.iter().map(|a| a.top).min().unwrap_or(0) - MARGIN;
    let width = areas.iter().map(|a| a.right).max().unwrap_or(0) + MARGIN - left;
    let height = areas.iter().map(|a| a.bottom).max().unwrap_or(0) + MARGIN - top;
    if !(1..4000).contains(&width) || !(1..4000).contains(&height) {
        return Err(format!("位置不像话：{areas:?}"));
    }
    let mut pixels = vec![0u32; (width * height) as usize];
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        // 负数表示从上往下排。
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let copied = unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let done = BitBlt(memory, 0, 0, width, height, Some(screen), left, top, SRCCOPY);
        SelectObject(memory, old);
        let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let rows = GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        done.is_ok() && rows == height
    };
    if !copied {
        return Err("没能截下那一小块屏幕".into());
    }
    for area in areas {
        // 框画在文字外面一圈，不盖住字。
        let (l, t) = (area.left - left - 1, area.top - top - 1);
        let (r, b) = (area.right - left, area.bottom - top);
        for x in l..=r {
            pixels[(t * width + x) as usize] = 0xFF0000;
            pixels[(b * width + x) as usize] = 0xFF0000;
        }
        for y in t..=b {
            pixels[(y * width + l) as usize] = 0xFF0000;
            pixels[(y * width + r) as usize] = 0xFF0000;
        }
    }
    let data = pixels.len() as u32 * 4;
    let mut file = b"BM".to_vec();
    for number in [54 + data, 0, 54, 40, width as u32, (-height) as u32, 32 << 16 | 1, 0, data, 0, 0, 0, 0] {
        file.extend(number.to_le_bytes());
    }
    file.extend(pixels.iter().flat_map(|pixel| pixel.to_le_bytes()));
    std::fs::write(path, file).map_err(|e| e.to_string())
}
