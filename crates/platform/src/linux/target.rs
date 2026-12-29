//! 用户按快捷键时所在的软件：它是谁、能不能写、怎么回去。

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

use crate::system::atspi::{self, Element};
use crate::system::x::{X, on_wayland};
use crate::system::{clipboard, keys};

pub use crate::common::Kind;

/// 等原窗口回到前面的时间。
const RETURN_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub struct Target {
    /// X 窗口的编号。Wayland 上没有，只能靠焦点认。
    window: Option<u32>,
    focus: Option<Element>,
    pub pid: u32,
    pub pids: Vec<u32>,
    /// 程序文件名，小写，比如 `chrome`。
    pub app: String,
    pub kind: Kind,
}

impl Target {
    /// 现在在最前面的软件。
    pub fn foreground() -> Option<Self> {
        let window = window();
        let front = window.and_then(|window| X::shared()?.pid(window));
        // 自己的窗口不用问，也不能问：正在画界面的线程答不了自己。
        let own = front == Some(std::process::id());
        let focus = if own { None } else { atspi::focused(front).ok() };
        let pid = front.or_else(|| focus.as_ref()?.pid());
        // Wayland 上没接无障碍接口的软件，连它是谁都问不出来，但照样能复制和粘贴。
        if window.is_none() && pid.is_none() && !on_wayland() {
            return None;
        }
        let pid = pid.unwrap_or_default();
        let app = app_name(pid);
        let known = |list: &[&str]| list.contains(&app.as_str());
        let kind = if pid == std::process::id() {
            Kind::Own
        } else if known(REMOTE_DESKTOPS) {
            Kind::RemoteDesktop
        } else if is_terminal(&app) || focus.as_ref().is_some_and(Element::is_terminal) {
            Kind::Terminal
        } else if known(SHELLS) {
            Kind::Shell
        } else {
            Kind::Normal
        };
        Some(Self { window, focus, pid, pids: vec![pid], app, kind })
    }

    /// 窗口标题。Wayland 上问不到窗口，就没有。
    pub fn title(&self) -> String {
        self.window.and_then(|window| X::shared()?.title(window)).unwrap_or_default()
    }

    /// 老式终端：不认 Ctrl Shift V，按了反而会漏进去一个控制字符。
    pub fn is_console(&self) -> bool {
        OLD_TERMINALS.contains(&self.app.as_str())
    }

    /// 老式终端只认 Shift Insert，贴的是“选中的文字”，不是剪贴板。
    pub fn paste_by_menu(&self) -> bool {
        clipboard::also_as_picked() && keys::paste_the_old_way()
    }

    /// 没选中文字时，复制会给出光标所在的整行，而且不注明。
    pub fn copies_whole_lines(&self) -> bool {
        LINE_COPIERS.contains(&self.app.as_str())
    }

    /// 表格软件。贴进多行文字，下面几格会被盖掉。
    pub fn is_spreadsheet(&self) -> bool {
        SPREADSHEETS.contains(&self.app.as_str())
    }

    /// 是不是同一个窗口。
    pub fn same_window(&self, other: &Self) -> bool {
        self.window == other.window && (self.window.is_some() || self.pid == other.pid)
    }

    /// 还是当初那个窗口在前面，键盘焦点也没换地方。
    pub fn is_current(&self) -> bool {
        window() == self.window && self.focus.as_ref().is_none_or(Element::is_focused)
    }

    /// 回到当初的窗口。窗口没了或回不去时返回 `false`。
    pub fn bring_back(&self) -> bool {
        if self.is_current() {
            return true;
        }
        if let (Some(x), Some(window)) = (X::shared(), self.window) {
            // 2 表示是替用户切的，窗口管理器不会当成软件自己抢着露面。
            let raise = ClientMessageEvent::new(32, window, x.atoms._NET_ACTIVE_WINDOW, [2, x11rb::CURRENT_TIME, 0, 0, 0]);
            let to_manager = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            let _ = x.conn.send_event(false, x.root, to_manager, raise);
            let _ = x.conn.flush();
        }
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

/// 最前面的 X 窗口。Wayland 上不看它：前面是 Wayland 程序时，它说的是别的。
pub(crate) fn window() -> Option<u32> {
    X::shared().filter(|_| !on_wayland())?.active()
}

pub(crate) fn front_pid() -> Option<u32> {
    X::shared()?.pid(window()?)
}

const OLD_TERMINALS: &[&str] = &["xterm", "urxvt", "st"];

const TERMINALS: &[&str] = &[
    "gnome-terminal-server",
    "kgx",
    "ptyxis",
    "konsole",
    "xfce4-terminal",
    "xterm",
    "urxvt",
    "st",
    "alacritty",
    "kitty",
    "ghostty",
    "wezterm-gui",
    "foot",
    "tilix",
    "terminator",
    "tabby",
    "warp",
    "hyper",
    "rio",
    "lxterminal",
    "mate-terminal",
];

const LINE_COPIERS: &[&str] = &["code", "codium", "cursor", "windsurf", "obsidian", "sublime_text", "zed-editor", "java"];

const SPREADSHEETS: &[&str] = &["et", "gnumeric"];

const REMOTE_DESKTOPS: &[&str] =
    &["remmina", "xfreerdp", "wlfreerdp", "vncviewer", "krdc", "gnome-connections", "anydesk", "rustdesk", "teamviewer"];

/// 桌面、任务栏这些，没有地方可写。
const SHELLS: &[&str] = &["gnome-shell", "plasmashell", "xfdesktop", "xfce4-panel", "cosmic-panel"];

/// 程序文件名，小写。脚本写的程序，文件名只是解释器，改用它给自己起的名字。
pub fn app_name(pid: u32) -> String {
    let file = fs::read_link(format!("/proc/{pid}/exe")).ok();
    let file = file.and_then(|path| Some(path.file_name()?.to_string_lossy().trim_end_matches(" (deleted)").to_lowercase()));
    let named = || fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|name| name.trim().to_lowercase());
    match file {
        Some(file) if !file.starts_with("python") && file != "electron" && file != "node" => file,
        other => named().or(other).unwrap_or_default(),
    }
}

/// 给人看的软件名，比如“Google-chrome”。
pub fn app_title(pid: u32) -> String {
    let class = || X::shared()?.class(window().filter(|_| front_pid() == Some(pid))?);
    let said = || atspi::focused(Some(pid)).ok()?.program_name();
    class().or_else(said).unwrap_or_else(|| app_name(pid))
}

pub(crate) fn is_terminal(app: &str) -> bool {
    TERMINALS.contains(&app)
}
