//! 模拟按键。按键规则参考 Hex 的 `windows/paste.rs`（MIT，见 THIRD_PARTY_NOTICES.md）。

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, MapVirtualKeyExW, RegisterHotKey, SendInput,
    UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_TAB, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, MSG, PM_REMOVE, PeekMessageW, WM_HOTKEY};

/// 我们自己发的按键都带这个标记，以后监听键盘时好认出来。
pub const OURS: usize = 0x5A48_5550;

/// 系统没有分配用途的键，用来占位。
const UNASSIGNED: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// 松开这几个键之前不能模拟快捷键，否则会变成别的组合。按着 Ctrl 不碍事。
const CONFLICTING: [VIRTUAL_KEY; 4] = [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];

fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

/// 用户正按着 Ctrl，多半是在自己复制或粘贴。
pub fn ctrl_is_down() -> bool {
    down(VK_CONTROL)
}

pub fn event(key: VIRTUAL_KEY, up: bool) -> INPUT {
    // Chromium 按扫描码认键，VS Code 的终端没有扫描码就不认 Ctrl V。
    let scan = unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        MapVirtualKeyExW(u32::from(key.0), MAPVK_VK_TO_VSC, Some(GetKeyboardLayout(thread))) as u16
    };
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    // 不加这个标记，Insert 会被当成小键盘的 0。
    if [VK_INSERT, VK_LWIN, VK_RWIN].contains(&key) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OURS } },
    }
}

pub fn send(events: &[INPUT]) -> bool {
    unsafe { SendInput(events, size_of::<INPUT>() as i32) as usize == events.len() }
}

/// 一次发完整个组合键，中间不会插进别的按键。
fn chord(modifier: VIRTUAL_KEY, key: VIRTUAL_KEY) -> bool {
    // 用户正按着 Ctrl 时不要替他松开。
    let held = down(modifier);
    let mut events = Vec::with_capacity(4);
    if !held {
        events.push(event(modifier, false));
    }
    events.push(event(key, false));
    events.push(event(key, true));
    if !held {
        events.push(event(modifier, true));
    }
    let sent = send(&events);
    if !sent {
        // 只发出去一半时，别让修饰键卡住。
        send(&events[events.len() - 1..]);
    }
    sent
}

/// 复制用 Ctrl Insert，不用 Ctrl C：终端里没有选中文字时，Ctrl C 会中断正在跑的程序。
pub fn copy() -> bool {
    chord(VK_CONTROL, VK_INSERT)
}

pub fn paste() -> bool {
    chord(VK_CONTROL, VK_V)
}

/// 终端都认 Shift Insert；Ctrl V 在 mintty 等终端里不是粘贴。
pub fn paste_in_terminal() -> bool {
    chord(VK_SHIFT, VK_INSERT)
}

/// 桌面是不是只把按键交给有焦点的窗口。是的话，纸条要自己拿着焦点，占不了别的软件里的 Enter 和数字键。
pub fn only_to_focus() -> bool {
    false
}

/// 每个窗口各记各的中英文，纸条一露面就是中文，不用换。
pub fn write_chinese() {}

pub fn switch_back() {}

/// 系统只许刚收到过按键的程序把自己的窗口切到前面。快捷键归我们，可松开它的那几下又给了前面的软件，资格就没了，
/// 纸条会露面却拿不到键盘。所以先把没人用的键注册成自己的，按一下，由自己收到。
pub fn earn_focus() -> bool {
    const ID: i32 = 0x4A50;
    const WAIT: Duration = Duration::from_millis(20);
    // 按着的修饰键要对得上才收得到。用户可能正好在这一刻松开，所以多试一次。
    (0..2).any(|_| {
        let mut held = MOD_NOREPEAT;
        for (keys, modifier) in
            [(&[VK_MENU][..], MOD_ALT), (&[VK_CONTROL], MOD_CONTROL), (&[VK_SHIFT], MOD_SHIFT), (&[VK_LWIN, VK_RWIN], MOD_WIN)]
        {
            if keys.iter().any(|key| down(*key)) {
                held |= modifier;
            }
        }
        if unsafe { RegisterHotKey(None, ID, held, u32::from(UNASSIGNED.0)) }.is_err() {
            return false;
        }
        send(&[event(UNASSIGNED, false), event(UNASSIGNED, true)]);
        let (began, mut message, mut heard) = (Instant::now(), MSG::default(), false);
        while !heard && began.elapsed() < WAIT {
            heard = unsafe { PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool();
            if !heard {
                thread::sleep(Duration::from_millis(1));
            }
        }
        let _ = unsafe { UnregisterHotKey(None, ID) };
        heard
    })
}

/// 等用户松开 Tab。不等的话，我们按下的 Ctrl 会和它凑成切换标签页。
pub fn wait_tab_up(limit: Duration) {
    let began = Instant::now();
    while down(VK_TAB) && began.elapsed() < limit {
        thread::sleep(Duration::from_millis(5));
    }
}

/// 等用户松开快捷键。超时返回 `false`。
pub fn wait_released(limit: Duration) -> bool {
    let began = Instant::now();
    while CONFLICTING.into_iter().any(down) {
        if began.elapsed() >= limit {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// 快捷键带 Alt 时，目标软件只看到 Alt 按下又松开，会跳到菜单栏。
/// 趁 Alt 还按着时插一个没用的键，它就不会这么想了。
pub fn keep_menu_closed() {
    if down(VK_MENU) || down(VK_LWIN) || down(VK_RWIN) {
        send(&[event(UNASSIGNED, false), event(UNASSIGNED, true)]);
    }
}
