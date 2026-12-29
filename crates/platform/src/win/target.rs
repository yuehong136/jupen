//! 用户按快捷键时所在的窗口：它是谁、能不能写、怎么回去。

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GUITHREADINFO, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindow, IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetForegroundWindow, WM_COMMAND, WM_NULL,
};
use windows::core::{BOOL, HSTRING, PWSTR};

pub use crate::common::Kind;

/// 等原窗口回到前面的时间。
const RETURN_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub struct Target {
    window: isize,
    focus: isize,
    pub pid: u32,
    /// 这个窗口里所有子窗口所属的进程。内嵌网页的软件由另一个进程读剪贴板。
    pub pids: Vec<u32>,
    /// 程序名，小写，不带扩展名。
    pub app: String,
    pub class: String,
    pub focus_class: String,
    pub kind: Kind,
}

impl Target {
    /// 现在在最前面的窗口。
    pub fn foreground() -> Option<Self> {
        let window = unsafe { GetForegroundWindow() };
        (!window.is_invalid()).then(|| Self::of(window))
    }

    pub fn of(window: HWND) -> Self {
        let pid = pid_of(window);
        let focus = focused_child(window);
        let mut pids = vec![pid];
        for other in [pid_of(focus)].into_iter().chain(child_pids(window)) {
            if other != 0 && !pids.contains(&other) {
                pids.push(other);
            }
        }
        let app = app_name(pid);
        let class = class_of(window);
        let kind = if pid == unsafe { GetCurrentProcessId() } {
            Kind::Own
        } else if is_shell(&class, &app) {
            Kind::Shell
        } else if is_elevated(pid) {
            Kind::Elevated
        } else if REMOTE_DESKTOPS.contains(&app.as_str()) {
            Kind::RemoteDesktop
        } else if TERMINAL_CLASSES.contains(&class.as_str()) || TERMINALS.contains(&app.as_str()) {
            Kind::Terminal
        } else {
            Kind::Normal
        };
        Self { window: window.0 as isize, focus: focus.0 as isize, pid, pids, app, class, focus_class: class_of(focus), kind }
    }

    /// 窗口标题。系统自己记着，对方卡住了也问得到。
    pub fn title(&self) -> String {
        let mut title = [0; 512];
        let length = unsafe { GetWindowTextW(self.window(), &mut title) };
        String::from_utf16_lossy(&title[..length.max(0) as usize])
    }

    pub fn window(&self) -> HWND {
        HWND(self.window as *mut _)
    }

    /// 是不是同一个窗口。
    pub fn same_window(&self, other: &Self) -> bool {
        self.window == other.window
    }

    /// 键盘焦点所在的子窗口。
    pub fn focus(&self) -> HWND {
        HWND(self.focus as *mut _)
    }

    /// 传统控制台。里面的程序会收到所有按键，粘贴要用窗口自己的菜单命令。
    pub fn is_console(&self) -> bool {
        self.class == "ConsoleWindowClass"
    }

    /// 执行传统控制台菜单里的“粘贴”。
    pub fn paste_by_menu(&self) -> bool {
        const PASTE: usize = 0xFFF1;
        unsafe { PostMessageW(Some(self.window()), WM_COMMAND, WPARAM(PASTE), LPARAM(0)) }.is_ok()
    }

    /// 窗口还在处理消息，没有卡住。
    pub fn is_responding(&self) -> bool {
        let answered = unsafe { SendMessageTimeoutW(self.window(), WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 100, None) };
        answered.0 != 0
    }

    /// 没选中文字时，复制会给出光标所在的整行，而且不注明。
    pub fn copies_whole_lines(&self) -> bool {
        LINE_COPIERS.contains(&self.app.as_str())
    }

    /// 表格软件。贴进多行文字，下面几格会被盖掉。
    pub fn is_spreadsheet(&self) -> bool {
        SPREADSHEETS.contains(&self.app.as_str())
    }

    /// 还是当初那个窗口在前面，键盘焦点也没换地方。
    pub fn is_current(&self) -> bool {
        let front = unsafe { GetForegroundWindow() };
        front == self.window() && (self.focus == 0 || focused_child(self.window()).0 as isize == self.focus)
    }

    /// 回到当初的窗口。窗口没了、最小化了或回不去时返回 `false`。
    pub fn bring_back(&self) -> bool {
        if self.is_current() {
            return true;
        }
        let window = self.window();
        unsafe {
            // 句柄会被系统重复使用，所以还要核对进程。
            if !IsWindow(Some(window)).as_bool()
                || !IsWindowVisible(window).as_bool()
                || IsIconic(window).as_bool()
                || pid_of(window) != self.pid
            {
                return false;
            }
            let _ = SetForegroundWindow(window);
        }
        let began = Instant::now();
        while !self.is_current() {
            if began.elapsed() >= RETURN_TIMEOUT {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

const TERMINAL_CLASSES: &[&str] = &["CASCADIA_HOSTING_WINDOW_CLASS", "ConsoleWindowClass", "mintty", "PuTTY"];

const TERMINALS: &[&str] = &[
    "windowsterminal",
    "alacritty",
    "wezterm-gui",
    "kitty",
    "ghostty",
    "rio",
    "warp",
    "hyper",
    "tabby",
    "conemu",
    "conemu64",
    "mobaxterm",
    "termius",
    "xshell",
    "securecrt",
    "putty",
    "windterm",
    "finalshell",
    "electerm",
    "contour",
];

/// JetBrains 全家、Obsidian、Sublime Text、Zed。VS Code、Visual Studio、Notepad++ 会注明，不用列。
const LINE_COPIERS: &[&str] = &[
    "idea64",
    "pycharm64",
    "webstorm64",
    "phpstorm64",
    "goland64",
    "clion64",
    "rider64",
    "rubymine64",
    "datagrip64",
    "dataspell64",
    "rustrover64",
    "studio64",
    "obsidian",
    "sublime_text",
    "zed",
];

/// WPS 的表格可能单独开一个进程，也可能和文字一起在 `wps` 里，后一种认不出来。
const SPREADSHEETS: &[&str] = &["excel", "et"];

const REMOTE_DESKTOPS: &[&str] =
    &["mstsc", "msrdc", "horizon-client", "vmware-view", "todesk", "sunloginclient", "anydesk", "teamviewer", "parsecd"];

fn is_shell(class: &str, app: &str) -> bool {
    app == "explorer"
        && matches!(
            class,
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
        )
}

fn pid_of(window: HWND) -> u32 {
    let mut pid = 0;
    if !window.is_invalid() {
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    }
    pid
}

pub fn class_of(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// 这个窗口所在线程里，接收键盘输入的那个子窗口。
fn focused_child(window: HWND) -> HWND {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        match GetGUIThreadInfo(thread, &mut info) {
            Ok(()) => info.hwndFocus,
            Err(_) => HWND::default(),
        }
    }
}

fn child_pids(window: HWND) -> Vec<u32> {
    extern "system" fn visit(child: HWND, found: LPARAM) -> BOOL {
        // SAFETY: 指针来自下面的 `found`，EnumChildWindows 返回前一直有效。
        let found = unsafe { &mut *(found.0 as *mut Vec<u32>) };
        found.push(pid_of(child));
        true.into()
    }
    let mut found: Vec<u32> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(Some(window), Some(visit), LPARAM(&raw mut found as isize));
    }
    found
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// 程序名，小写，不带扩展名。
pub fn app_name(pid: u32) -> String {
    program(pid).and_then(|path| Path::new(&path).file_stem().map(|stem| stem.to_string_lossy().to_lowercase())).unwrap_or_default()
}

/// 给人看的软件名，比如“Google Chrome”，写在程序文件的版本信息里。没写就用程序名。
pub fn app_title(pid: u32) -> String {
    let said = || unsafe {
        let path = HSTRING::from(program(pid)?);
        let mut info = vec![0u8; GetFileVersionInfoSizeW(&path, None) as usize];
        GetFileVersionInfoW(&path, None, info.len() as u32, info.as_mut_ptr().cast()).ok()?;
        let ask = |what: &str| {
            let (mut at, mut length) = (std::ptr::null_mut(), 0);
            let found = VerQueryValueW(info.as_ptr().cast(), &HSTRING::from(what), &mut at, &mut length).as_bool();
            (found && length > 0).then_some((at, length as usize))
        };
        // 先问是哪种语言写的，再问那种语言的说明。
        let (at, _) = ask(r"\VarFileInfo\Translation").filter(|(_, length)| *length >= 4)?;
        let [language, page] = at.cast::<[u16; 2]>().read_unaligned();
        let (at, length) = ask(&format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"))?;
        let words = String::from_utf16_lossy(std::slice::from_raw_parts(at.cast::<u16>(), length));
        let words = words.trim_end_matches('\0').trim();
        (!words.is_empty() && words.chars().count() <= 24).then(|| words.to_owned())
    };
    said().unwrap_or_else(|| app_name(pid))
}

/// 程序文件在哪。
fn program(pid: u32) -> Option<String> {
    unsafe {
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length).ok()?;
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

/// 完整性级别，数字越大权限越高。
fn integrity(process: HANDLE) -> Option<u32> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Handle(token);
        // 用 u64 保证对齐。
        let mut buffer = [0u64; 16];
        let mut length = 0;
        GetTokenInformation(token.0, TokenIntegrityLevel, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut length)
            .ok()?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, last))
    }
}

fn is_elevated(pid: u32) -> bool {
    let Some(ours) = integrity(unsafe { GetCurrentProcess() }) else {
        return false;
    };
    let theirs =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Handle).and_then(|process| integrity(process.0));
    // 读不到级别，就当作比我们高：写错地方比多点一次粘贴严重。
    theirs.is_none_or(|theirs| theirs > ours)
}
