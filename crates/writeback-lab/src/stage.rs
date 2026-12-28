//! 布置测试现场：找窗口、切到前面、往剪贴板放东西、模拟快捷键和面板。

use std::io::{BufRead, BufReader, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use platform::clipboard::Snapshot;
use platform::keys;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetLastInputInfo, HOT_KEY_MODIFIERS, LASTINPUTINFO, MOD_ALT, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL,
    VK_E, VK_F24, VK_J, VK_MENU, VK_SHIFT, VK_Y,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetClassNameW,
    GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_REMOVE, PeekMessageW, SetForegroundWindow, SetWindowsHookExW,
    TranslateMessage, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
    WS_BORDER, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows::core::{BOOL, HSTRING, w};

pub fn use_real_pixels() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

pub fn title(window: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub fn find_window(pid: Option<u32>, part: Option<&str>) -> Option<HWND> {
    extern "system" fn visit(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: 指针来自下面的 `all`，EnumWindows 返回前一直有效。
        unsafe { &mut *(all.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut all as isize)) };
    all.into_iter().find(|window| unsafe {
        let mut owner = 0;
        GetWindowThreadProcessId(*window, Some(&mut owner));
        IsWindowVisible(*window).as_bool()
            && GetWindow(*window, GW_OWNER).is_err()
            && pid.is_none_or(|pid| pid == owner)
            && !title(*window).is_empty()
            && part.is_none_or(|part| title(*window).contains(part))
    })
}

/// 等用户停手，免得抢键盘。
pub fn wait_until_idle(idle: Duration, limit: Duration) -> Result<(), String> {
    let began = Instant::now();
    loop {
        let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let since = unsafe {
            let _ = GetLastInputInfo(&mut info);
            GetTickCount().wrapping_sub(info.dwTime)
        };
        if Duration::from_millis(u64::from(since)) >= idle {
            return Ok(());
        }
        if began.elapsed() >= limit {
            return Err("你一直在用键盘或鼠标，先不测了".into());
        }
        progress();
        thread::sleep(Duration::from_millis(100));
    }
}

// ---------------------------------------------------------------- 有没有外人插手

/// 真人按键、点鼠标的次数，和别的程序模拟的次数。只数次数，不看也不记是什么键。
static PEOPLE: AtomicU32 = AtomicU32::new(0);
static PROGRAMS: AtomicU32 = AtomicU32::new(0);

/// 开始数。我们自己发的按键带着标记，不算。
pub fn count_touches() {
    extern "system" fn visit(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: 键盘钩子和鼠标钩子的消息编号不重叠，指针在回调期间有效。
        let seen = (code >= 0).then_some(w.0 as u32).and_then(|message| unsafe {
            match message {
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    let key = &*(l.0 as *const KBDLLHOOKSTRUCT);
                    Some((key.dwExtraInfo, key.flags.contains(LLKHF_INJECTED)))
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    let click = &*(l.0 as *const MSLLHOOKSTRUCT);
                    Some((click.dwExtraInfo, click.flags & LLMHF_INJECTED != 0))
                }
                _ => None,
            }
        });
        if let Some((mark, injected)) = seen
            && mark != keys::OURS
        {
            if injected { &PROGRAMS } else { &PEOPLE }.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { CallNextHookEx(None, code, w, l) }
    }
    thread::spawn(|| unsafe {
        let _keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(visit), None, 0);
        let _mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(visit), None, 0);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {}
    });
}

/// 到现在为止：真人几次，别的程序几次。
pub fn touches() -> (u32, u32) {
    (PEOPLE.load(Ordering::Relaxed), PROGRAMS.load(Ordering::Relaxed))
}

// ---------------------------------------------------------------- 保险

/// 用户自己的剪贴板内容，和最近一次有进展的时间。
/// 另一个进程里的那一份。
static KEEPER: Mutex<Option<Child>> = Mutex::new(None);
static USERS: Mutex<Option<(Snapshot, Instant)>> = Mutex::new(None);

/// 先存好用户的剪贴板。超过 `limit` 没有进展就放回去并退出，不留残局。
fn protect_clipboard(limit: Duration) -> Result<(), String> {
    let users = Snapshot::take()?;
    if users.irreplaceable || !users.lost.is_empty() {
        return Err(format!("剪贴板里有没法保存的内容 {:?}，先不测", users.lost));
    }
    *KEEPER.lock().unwrap() = Some(hire_keeper()?);
    *USERS.lock().unwrap() = Some((users, Instant::now()));
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(200));
            let mut users = USERS.lock().unwrap();
            match &*users {
                None => return,
                Some((_, at)) if at.elapsed() < limit => {}
                Some(_) => {
                    let (users, _) = users.take().unwrap();
                    let restored = users.restore();
                    eprintln!("卡住了，提前退出。剪贴板放回：{restored:?}");
                    std::process::exit(3);
                }
            }
        }
    });
    Ok(())
}

pub fn progress() {
    if let Some((_, at)) = &mut *USERS.lock().unwrap() {
        *at = Instant::now();
    }
}

/// 存好用户的剪贴板再干活。干完、出错或中途崩溃，都放回去。
pub fn guarded<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    protect_clipboard(Duration::from_secs(12))?;
    count_touches();
    let result = catch_unwind(AssertUnwindSafe(work));
    give_back_clipboard()?;
    result.unwrap_or_else(|_| Err("测试程序自己崩溃了，剪贴板已放回".into()))
}

/// 把用户的剪贴板放回去。
fn give_back_clipboard() -> Result<(), String> {
    let restored = match USERS.lock().unwrap().take() {
        Some((users, _)) => users.restore(),
        None => Ok(()),
    };
    // 放回去了才让保管的进程下班；没放成，就让它来放。
    if let (Some(mut keeper), true) = (KEEPER.lock().unwrap().take(), restored.is_ok()) {
        if let Some(mut line) = keeper.stdin.take() {
            let _ = line.write_all(b"done\n");
        }
        let _ = keeper.wait();
    }
    restored
}

/// 另开一个进程也存一份。测试程序被强行结束时，由它放回去。
fn hire_keeper() -> Result<Child, String> {
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut keeper = Command::new(own).arg("keep").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut line = String::new();
    let _ = BufReader::new(keeper.stdout.take().unwrap()).read_line(&mut line);
    if line.trim() == "ok" { Ok(keeper) } else { Err("保管剪贴板的进程没准备好".into()) }
}

/// 保管剪贴板的进程：存好就等着。对方说“done”就走，没说就断了线，说明它是被强行结束的。
pub fn keep() -> Result<bool, String> {
    let users = Snapshot::take()?;
    println!("ok");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    if line.trim() != "done" {
        users.restore()?;
    }
    Ok(true)
}

// ---------------------------------------------------------------- 快捷键

pub struct Hotkey(i32);

impl Hotkey {
    fn register(id: i32, modifiers: HOT_KEY_MODIFIERS, key: VIRTUAL_KEY) -> Result<Self, String> {
        unsafe { RegisterHotKey(None, id, modifiers | MOD_NOREPEAT, u32::from(key.0)) }.map_err(|e| format!("快捷键注册不上：{e}"))?;
        Ok(Self(id))
    }

    pub fn alt_e() -> Result<Self, String> {
        Self::register(1, MOD_ALT, VK_E)
    }

    pub fn wait(&self) {
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            if message.message == WM_HOTKEY && message.wParam.0 as i32 == self.0 {
                return;
            }
        }
    }

    fn wait_for(&self, limit: Duration) -> bool {
        let began = Instant::now();
        let mut message = MSG::default();
        while began.elapsed() < limit {
            // 只取快捷键消息。别的消息不分发就取，会反复拿到同一条重绘消息，出不来。
            while unsafe { PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
                if message.wParam.0 as i32 == self.0 {
                    return true;
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        false
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        let _ = unsafe { UnregisterHotKey(None, self.0) };
    }
}

/// 收到快捷键的程序才有权切换前台窗口，所以借一个没人用的键 F24。
pub fn bring_to_front(window: HWND) -> Result<(), String> {
    let front = || unsafe { GetForegroundWindow() } == window;
    for _ in 0..3 {
        if front() {
            // 刚切过来的窗口要一点时间把键盘交给里面的输入框。
            thread::sleep(Duration::from_millis(150));
            if front() {
                return Ok(());
            }
        }
        let hotkey = Hotkey::register(2, HOT_KEY_MODIFIERS(0), VK_F24)?;
        keys::send(&[keys::event(VK_F24, false), keys::event(VK_F24, true)]);
        hotkey.wait_for(Duration::from_millis(500));
        let _ = unsafe { SetForegroundWindow(window) };
        let began = Instant::now();
        while !front() && began.elapsed() < Duration::from_millis(500) {
            thread::sleep(Duration::from_millis(5));
        }
    }
    Err("没能把测试窗口切到最前面".into())
}

/// 还没松开的 Alt E。丢掉它时会等到松开为止，免得程序先退出，把 Alt 留在按下的状态。
pub struct Held(Option<JoinHandle<()>>);

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(release) = self.0.take() {
            let _ = release.join();
        }
    }
}

/// 按下 Alt E，120 毫秒后松开，和真人差不多。返回时快捷键已经收到，Alt 可能还按着。
pub fn press_alt_e() -> Result<(Hotkey, Held), String> {
    // 用户自己开着朱批时，Alt E 归它。换一个 Alt 组合键，测的是同一件事：触发时 Alt 还按着。
    const SPARES: [VIRTUAL_KEY; 3] = [VK_E, VK_J, VK_Y];
    let (hotkey, key) = SPARES
        .into_iter()
        .find_map(|key| Some((Hotkey::register(1, MOD_ALT, key).ok()?, key)))
        .ok_or("Alt E、Alt J、Alt Y 都被别的程序占用了")?;
    keys::send(&[keys::event(VK_MENU, false), keys::event(key, false)]);
    let held = Held(Some(thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        keys::send(&[keys::event(key, true), keys::event(VK_MENU, true)]);
    })));
    if hotkey.wait_for(Duration::from_secs(1)) { Ok((hotkey, held)) } else { Err("没收到 Alt E".into()) }
}

/// 按一次 Ctrl 加字母，可以再加 Shift。
pub fn tap(key: VIRTUAL_KEY) {
    keys::send(&[keys::event(key, false), keys::event(key, true)]);
}

/// 这个程序有没有窗口正露着面。不问它自己，从外面看。
pub fn showing(pid: u32) -> bool {
    let mut last = None;
    while let Ok(window) = unsafe { FindWindowExW(None, last, None, None) } {
        last = Some(window);
        let (mut owner, mut area, mut cloaked) = (0u32, RECT::default(), 0u32);
        unsafe {
            GetWindowThreadProcessId(window, Some(&raw mut owner));
            if owner != pid || !IsWindowVisible(window).as_bool() {
                continue;
            }
            let _ = GetWindowRect(window, &mut area);
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        }
        if cloaked == 0 && area.right - area.left > 100 && area.bottom - area.top > 40 {
            return true;
        }
    }
    false
}

/// 现在浮在最上面、看得见的窗口：类名和位置。查输入法的候选框用。
pub fn floating() -> Vec<String> {
    let (mut found, mut last) = (Vec::new(), None);
    while let Ok(window) = unsafe { FindWindowExW(None, last, None, None) } {
        last = Some(window);
        let (mut name, mut area, mut cloaked) = ([0u16; 128], RECT::default(), 0u32);
        unsafe {
            let length = GetClassNameW(window, &mut name) as usize;
            let _ = GetWindowRect(window, &mut area);
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let on_top = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            if IsWindowVisible(window).as_bool() && cloaked == 0 && area.right > area.left && (on_top || area.bottom - area.top < 600) {
                let name = String::from_utf16_lossy(&name[..length]);
                let mark = if on_top { "" } else { "（不在最上层）" };
                found.push(format!("{name}{mark} {},{} {}×{}", area.left, area.top, area.right - area.left, area.bottom - area.top));
            }
        }
        if found.len() > 200 {
            break;
        }
    }
    found
}

pub fn control(letter: char, shift: bool) {
    let key = VIRTUAL_KEY(letter as u16);
    let mut events = vec![keys::event(VK_CONTROL, false)];
    if shift {
        events.push(keys::event(VK_SHIFT, false));
    }
    events.extend([keys::event(key, false), keys::event(key, true)]);
    if shift {
        events.push(keys::event(VK_SHIFT, true));
    }
    events.push(keys::event(VK_CONTROL, true));
    keys::send(&events);
}

// ---------------------------------------------------------------- 面板

pub fn pump(limit: Duration) {
    let began = Instant::now();
    let mut message = MSG::default();
    while began.elapsed() < limit {
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// 弹出一个会拿走键盘的小窗口，过一会儿关掉。
pub fn show_panel(stay: Duration) -> Result<(), String> {
    let panel = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("EDIT"),
            w!("测试面板"),
            WS_POPUP | WS_VISIBLE | WS_BORDER,
            300,
            300,
            420,
            120,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|e| format!("建不了面板：{e}"))?;
    // 真实使用时，用户刚按过我们的快捷键，所以有权切到前面。
    let result = bring_to_front(panel);
    pump(stay);
    let _ = unsafe { DestroyWindow(panel) };
    result
}

// ---------------------------------------------------------------- 剪贴板内容

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect()
}

pub const OLD: &str = "测试前剪贴板里的旧内容";

pub fn seed(kind: &str) -> Result<Snapshot, String> {
    let named = |name: &str| unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) };
    Ok(Snapshot::of(match kind {
        "empty" => vec![],
        "text" => vec![(13, wide(OLD))],
        "html" => vec![
            (named("HTML Format"), html(&format!("<b>{OLD}</b>")).into_bytes()),
            (named("Rich Text Format"), br"{\rtf1\ansi old}".to_vec()),
            (named("JupenLabPrivate"), (0..=255).collect()),
            (13, wide(OLD)),
        ],
        "image" => vec![(8, picture())],
        "files" => vec![(15, dropped_file(r"C:\Windows\win.ini")), (named("Preferred DropEffect"), 5u32.to_ne_bytes().to_vec())],
        // 邮件附件、压缩包里的文件：只有清单，内容要向原程序要。
        "attachment" => vec![(named("FileGroupDescriptorW"), vec![1; 596])],
        other => return Err(format!("不认识的剪贴板内容：{other}")),
    }))
}

fn html(body: &str) -> String {
    let start = "<html><body><!--StartFragment-->";
    let end = "<!--EndFragment--></body></html>";
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n")
    };
    let from = head(0, 0, 0, 0).len();
    let first = from + start.len();
    let last = first + body.len();
    format!("{}{start}{body}{end}", head(from, last + end.len(), first, last))
}

/// 64×64、32 位色的 DIB。
fn picture() -> Vec<u8> {
    let mut bytes = Vec::new();
    for field in [40u32, 64, 64, 1 | 32 << 16, 0, 64 * 64 * 4, 0, 0, 0, 0] {
        bytes.extend(field.to_le_bytes());
    }
    bytes.extend((0..64 * 64u32).flat_map(|i| (i * 0x0001_0305).to_le_bytes()));
    bytes
}

fn dropped_file(path: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for field in [20u32, 0, 0, 0, 1] {
        bytes.extend(field.to_le_bytes());
    }
    bytes.extend(wide(path));
    bytes.extend([0, 0]);
    bytes
}
