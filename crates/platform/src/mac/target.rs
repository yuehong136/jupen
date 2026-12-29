//! 用户按快捷键时所在的软件：它是谁、能不能写、怎么回去。

use std::thread;
use std::time::{Duration, Instant};

use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowBounds, kCGWindowLayer,
    kCGWindowOwnerPID,
};

use crate::system::ax::{self, Element};

pub use crate::common::Kind;

/// 等原窗口回到前面的时间。
const RETURN_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub struct Target {
    window: Option<Element>,
    focus: Option<Element>,
    pub pid: u32,
    pub pids: Vec<u32>,
    /// 软件的标识，小写，比如 `com.google.chrome`。
    pub app: String,
    pub kind: Kind,
}

impl Target {
    /// 现在在最前面的软件。
    pub fn foreground() -> Option<Self> {
        Some(Self::of(front_pid()?))
    }

    pub fn of(pid: u32) -> Self {
        let app = app_name(pid);
        let kind = if pid == std::process::id() {
            Kind::Own
        } else if REMOTE_DESKTOPS.contains(&app.as_str()) {
            Kind::RemoteDesktop
        } else if TERMINALS.contains(&app.as_str()) {
            Kind::Terminal
        } else if SHELLS.contains(&app.as_str()) {
            Kind::Shell
        } else {
            Kind::Normal
        };
        // 自己的窗口不用问，也不能问：正在画界面的线程答不了自己。
        let (window, focus) =
            if kind == Kind::Own { (None, None) } else { (Element::app(pid).element("AXFocusedWindow"), ax::focused(pid).ok()) };
        Self { window, focus, pid, pids: vec![pid], app, kind }
    }

    /// 窗口标题。
    pub fn title(&self) -> String {
        self.window.as_ref().and_then(|window| window.string("AXTitle")).unwrap_or_default()
    }

    pub fn is_console(&self) -> bool {
        false
    }

    pub fn paste_by_menu(&self) -> bool {
        false
    }

    /// 没选中文字时，复制会给出光标所在的整行，而且不注明。
    pub fn copies_whole_lines(&self) -> bool {
        LINE_COPIERS.contains(&self.app.as_str()) || self.app.starts_with("com.jetbrains.")
    }

    /// 表格软件。贴进多行文字，下面几格会被盖掉。
    pub fn is_spreadsheet(&self) -> bool {
        SPREADSHEETS.contains(&self.app.as_str())
    }

    /// 是不是同一个窗口。
    pub fn same_window(&self, other: &Self) -> bool {
        self.pid == other.pid && self.window == other.window
    }

    /// 还是当初那个窗口在前面，键盘焦点也没换地方。
    pub fn is_current(&self) -> bool {
        let same = |before: &Option<Element>, now: Option<Element>| before.as_ref().is_none_or(|before| now.as_ref() == Some(before));
        front_pid() == Some(self.pid)
            && same(&self.window, Element::app(self.pid).element("AXFocusedWindow"))
            && same(&self.focus, ax::focused(self.pid).ok())
    }

    /// 回到当初的窗口。软件退出了、窗口最小化了或回不去时返回 `false`。
    pub fn bring_back(&self) -> bool {
        if self.is_current() {
            return true;
        }
        let Some(app) = running(self.pid).filter(|app| !app.isTerminated()) else { return false };
        if let Some(window) = &self.window {
            if window.boolean("AXMinimized") == Some(true) {
                return false;
            }
            window.act("AXRaise");
        }
        app.activateWithOptions(NSApplicationActivationOptions::empty());
        let began = Instant::now();
        while !self.is_current() {
            if began.elapsed() >= RETURN_TIMEOUT {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        true
    }
}

const TERMINALS: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "com.mitchellh.ghostty",
    "org.alacritty",
    "net.kovidgoyal.kitty",
    "com.github.wez.wezterm",
    "dev.warp.warp-stable",
    "co.zeit.hyper",
    "org.tabby",
    "com.raphaelamorim.rio",
    "com.termius-dmg.mac",
];

const LINE_COPIERS: &[&str] = &["com.microsoft.vscode", "com.todesktop.230313mzl4w4u92", "md.obsidian", "com.sublimetext.4", "dev.zed.zed"];

const SPREADSHEETS: &[&str] = &["com.microsoft.excel", "com.apple.iwork.numbers", "com.apple.numbers"];

const REMOTE_DESKTOPS: &[&str] = &[
    "com.microsoft.rdc.macos",
    "com.microsoft.windowsapp",
    "com.apple.screensharing",
    "com.omnissa.horizon.client.mac",
    "com.teamviewer.teamviewer",
    "com.philandro.anydesk",
    "com.carriez.rustdesk",
];

/// 桌面、程序坞这些，没有地方可写。
const SHELLS: &[&str] = &["com.apple.finder", "com.apple.dock", "com.apple.loginwindow", "com.apple.controlcenter"];

pub fn front_pid() -> Option<u32> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    u32::try_from(app.processIdentifier()).ok()
}

/// 这个软件在最前面的话，它最大的那扇窗在哪。只问位置，不用授权。
pub fn front_window(id: &str) -> Option<[f64; 4]> {
    let pid = front_pid().filter(|pid| app_name(*pid) == id)?;
    let on_screen = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let list = CGWindowListCopyWindowInfo(on_screen, 0)?;
    // SAFETY: 系统给的就是一串字典，键都是字符串。
    let list = unsafe { CFRetained::cast_unchecked::<CFArray<CFDictionary<CFString, CFType>>>(list) };
    let number = |one: &CFDictionary<CFString, CFType>, key: &CFString| one.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
    list.iter()
        // SAFETY: 这几个键在系统里一直在，不会变。
        .filter(|one| unsafe { number(one, kCGWindowOwnerPID) == Some(i64::from(pid)) && number(one, kCGWindowLayer) == Some(0) })
        .filter_map(|one| {
            let bounds = one.get(unsafe { kCGWindowBounds })?.downcast::<CFDictionary>().ok()?;
            let mut rect = CGRect::default();
            // SAFETY: `rect` 在这一行里一直有效。
            unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) }.then_some([
                rect.origin.x,
                rect.origin.y,
                rect.size.width,
                rect.size.height,
            ])
        })
        .max_by(|a, b| (a[2] * a[3]).total_cmp(&(b[2] * b[3])))
}

pub fn running(pid: u32) -> Option<objc2::rc::Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid as libc::pid_t)
}

/// 软件的标识，小写。没有标识的是从命令行启动的，用它的名字。
pub fn app_name(pid: u32) -> String {
    let Some(app) = running(pid) else { return String::new() };
    app.bundleIdentifier().or_else(|| app.localizedName()).map(|name| name.to_string().to_lowercase()).unwrap_or_default()
}

/// 给人看的软件名，比如“Google Chrome”。
pub fn app_title(pid: u32) -> String {
    running(pid).and_then(|app| app.localizedName()).map(|name| name.to_string()).unwrap_or_else(|| app_name(pid))
}
