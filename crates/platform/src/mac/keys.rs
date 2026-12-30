//! 模拟按键。发键的顺序和间隔参考 Hex 的 `keyboard.rs`（MIT，见 THIRD_PARTY_NOTICES.md）。

use std::ffi::c_void;
use std::sync::atomic::{AtomicU16, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use objc2_core_foundation::CFString;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGEventType};

use crate::system::access;
use crate::system::target::front_pid;

/// 我们自己发的按键都带这个标记，以后监听键盘时好认出来。
pub const OURS: i64 = 0x5A48_5550;

const COMMAND: u16 = 55;
const TAB: u16 = 48;
/// 两次按键事件之间隔这么久，有的软件太快会漏掉。
const GAP: Duration = Duration::from_millis(15);

/// C 和 V 在用户的键盘布局上是哪个键。先按美式键盘，程序启动后由 [`learn_layout`] 更正。
static KEY_C: AtomicU16 = AtomicU16::new(8);
static KEY_V: AtomicU16 = AtomicU16::new(9);

/// 松开这几个键之前不能模拟快捷键，否则会变成别的组合。
const CONFLICTING: CGEventFlags = CGEventFlags(CGEventFlags::MaskShift.0 | CGEventFlags::MaskAlternate.0 | CGEventFlags::MaskControl.0);

fn held(flags: CGEventFlags) -> bool {
    CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState).0 & flags.0 != 0
}

fn command(key: u16) -> bool {
    let Some(pid) = front_pid().filter(|pid| access::granted_in(*pid)) else { return false };
    let events = [
        (COMMAND, true, CGEventFlags::MaskCommand),
        (key, true, CGEventFlags::MaskCommand),
        (key, false, CGEventFlags::MaskCommand),
        (COMMAND, false, CGEventFlags(0)),
    ];
    // 先都造好再发，免得发到一半，⌘ 一直按着。
    let events = events.map(|(key, down, flags)| {
        let event = CGEvent::new_keyboard_event(None, key, down)?;
        if key == COMMAND {
            // 真键盘按修饰键时报的是“修饰键变了”，不是“按下”。
            CGEvent::set_type(Some(&event), CGEventType::FlagsChanged);
        }
        CGEvent::set_flags(Some(&event), flags);
        CGEvent::set_integer_value_field(Some(&event), CGEventField::EventSourceUserData, OURS);
        Some(event)
    });
    if events.iter().any(Option::is_none) {
        return false;
    }
    // 只被允许控制几个软件时，要指名发给那个软件才送得到，从最底下发的会被系统悄悄扔掉。
    let by_name = access::only_some();
    for (index, event) in events.iter().enumerate() {
        if index > 0 {
            thread::sleep(GAP);
        }
        if by_name {
            CGEvent::post_to_pid(pid.cast_signed(), event.as_deref());
        } else {
            CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
        }
    }
    true
}

pub fn copy() -> bool {
    command(KEY_C.load(Ordering::Relaxed))
}

pub fn paste() -> bool {
    command(KEY_V.load(Ordering::Relaxed))
}

pub fn paste_in_terminal() -> bool {
    paste()
}

/// 桌面是不是只把按键交给有焦点的窗口。是的话，纸条要自己拿着焦点，占不了别的软件里的 Enter 和数字键。
pub fn only_to_focus() -> bool {
    false
}

/// 等用户松开 Tab。不等的话，我们按下的 ⌘ 会和它凑成切换软件。
pub fn wait_tab_up(limit: Duration) {
    let began = Instant::now();
    while CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, TAB) && began.elapsed() < limit {
        thread::sleep(Duration::from_millis(5));
    }
}

/// 用户正按着 ⌘，多半是在自己复制或粘贴。
pub fn command_is_down() -> bool {
    held(CGEventFlags::MaskCommand)
}

/// 等用户松开快捷键。超时返回 `false`。
pub fn wait_released(limit: Duration) -> bool {
    let began = Instant::now();
    while held(CONFLICTING) {
        if began.elapsed() >= limit {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// 只有 Windows 上单按 Alt 会打开菜单。
pub fn keep_menu_closed() {}

/// 只有 Windows 拦着不让程序自己把窗口切到前面。
pub fn earn_focus() -> bool {
    true
}

pub use super::ime::{switch_back, write_chinese};

type Source = *const c_void;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;
    static kTISPropertyInputSourceID: &'static CFString;
    fn IsSecureEventInputEnabled() -> u8;
    fn TISCopyCurrentKeyboardInputSource() -> Source;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> Source;
    fn TISGetInputSourceProperty(source: Source, property: &CFString) -> *const c_void;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        most: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(value: *const c_void);
}

/// 认一遍键盘布局：德沃夏克键盘上，V 不在美式键盘的那个位置。系统只许在主线程上问，所以由程序启动时和按快捷键时调用。
pub fn learn_layout(_main: objc2::MainThreadMarker) {
    /// “正在按下”和“不要死键”。
    const DOWN: u16 = 0;
    const NO_DEAD_KEYS: u32 = 1;
    /// 按着 ⌘ 时的布局，有的布局这时会换回美式。
    const WITH_COMMAND: u32 = 1;
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return;
        }
        let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
        if !data.is_null() {
            let layout = CFDataGetBytePtr(data);
            for key in 0..50 {
                let (mut dead, mut length, mut text) = (0, 0, [0u16; 4]);
                let keyboard = u32::from(LMGetKbdType());
                let error = UCKeyTranslate(
                    layout,
                    key,
                    DOWN,
                    WITH_COMMAND,
                    keyboard,
                    NO_DEAD_KEYS,
                    &mut dead,
                    text.len(),
                    &mut length,
                    text.as_mut_ptr(),
                );
                match (error, length, text[0]) {
                    (0, 1, c) if c == u16::from(b'c') => KEY_C.store(key, Ordering::Relaxed),
                    (0, 1, c) if c == u16::from(b'v') => KEY_V.store(key, Ordering::Relaxed),
                    _ => {}
                }
            }
        }
        CFRelease(source);
    }
}

/// 正在用哪个输入法，和有没有软件开着“安全输入”。开着时，第三方输入法打不了中文。只在主线程上问。
pub fn typing(_main: objc2::MainThreadMarker) -> (String, bool) {
    unsafe {
        let source = TISCopyCurrentKeyboardInputSource();
        if source.is_null() {
            return (String::new(), IsSecureEventInputEnabled() != 0);
        }
        // SAFETY: 这一项是输入法自己拿着的 CFString，松手之前先抄下来。
        let name = TISGetInputSourceProperty(source, kTISPropertyInputSourceID).cast::<CFString>().as_ref();
        let name = name.map(ToString::to_string).unwrap_or_default();
        CFRelease(source);
        (name, IsSecureEventInputEnabled() != 0)
    }
}
