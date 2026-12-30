//! 和 X 服务器说话：哪个窗口在前面，窗口是谁的，鼠标在哪。

use std::os::fd::AsRawFd;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        TARGETS,
        MULTIPLE,
        TIMESTAMP,
        SAVE_TARGETS,
        DELETE,
        INSERT_SELECTION,
        INSERT_PROPERTY,
        INCR,
        TEXT,
        UTF8_STRING,
        PLAIN: b"text/plain",
        PLAIN_UTF8: b"text/plain;charset=utf-8",
        // Klipper 这些剪贴板工具看到它，就不把内容记进历史。
        SECRET_HINT: b"x-kde-passwordManagerHint",
        JUPEN_BOX,
        JUPEN_WAKE,
        _NET_ACTIVE_WINDOW,
        _NET_WM_PID,
        _NET_WM_NAME,
    }
}

pub struct X {
    pub conn: RustConnection,
    pub root: Window,
    pub atoms: Atoms,
}

impl X {
    pub fn connect() -> Option<Self> {
        let (conn, screen) = RustConnection::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
        Some(Self { conn, root, atoms })
    }

    /// 只用来问话的那条连接。剪贴板自己另开，免得互相抢消息。
    pub fn shared() -> Option<&'static Self> {
        static SHARED: OnceLock<Option<X>> = OnceLock::new();
        SHARED.get_or_init(Self::connect).as_ref()
    }

    fn number(&self, window: Window, property: Atom, kind: AtomEnum) -> Option<u32> {
        self.conn.get_property(false, window, property, kind, 0, 1).ok()?.reply().ok()?.value32()?.next().filter(|number| *number != 0)
    }

    /// 最前面的窗口。在 Wayland 上，只有前面是 X 程序时才有。
    ///
    /// 纸条不归窗口管理器管：键盘在它手里时，`_NET_ACTIVE_WINDOW` 写的还是原来的软件，要直接问服务器。
    pub fn active(&self) -> Option<Window> {
        // 0 是没有焦点，1 是跟着鼠标走。
        let focus = self.conn.get_input_focus().ok().and_then(|asked| asked.reply().ok()).map(|reply| reply.focus);
        if let Some(own) = focus.filter(|window| *window > 1 && self.pid(*window) == Some(std::process::id())) {
            return Some(own);
        }
        self.number(self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW)
    }

    /// 窗口是哪个进程的。先问服务器，它知道连接是谁开的；沙盒里的程序自己写的编号不作数。
    pub fn pid(&self, window: Window) -> Option<u32> {
        let spec = ClientIdSpec { client: window, mask: ClientIdMask::LOCAL_CLIENT_PID };
        let asked = self.conn.res_query_client_ids(&[spec]).ok().and_then(|asked| asked.reply().ok());
        let known = asked.and_then(|reply| reply.ids.into_iter().find_map(|id| id.value.first().copied())).filter(|pid| *pid != 0);
        known.or_else(|| self.number(window, self.atoms._NET_WM_PID, AtomEnum::CARDINAL))
    }

    /// 窗口报的软件名，比如“Google-chrome”。
    pub fn class(&self, window: Window) -> Option<String> {
        let said = self.conn.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256).ok()?.reply().ok()?.value;
        said.split(|byte| *byte == 0).filter(|part| !part.is_empty()).nth(1).map(|part| String::from_utf8_lossy(part).into_owned())
    }

    /// 窗口标题。
    pub fn title(&self, window: Window) -> Option<String> {
        let (name, kind) = (self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING);
        let said = self.conn.get_property(false, window, name, kind, 0, 256).ok()?.reply().ok()?.value;
        Some(String::from_utf8_lossy(&said).into_owned())
    }

    /// 窗口左上角在屏幕上的位置，和它的宽高。
    pub fn frame(&self, window: Window) -> Option<(i32, i32, i32, i32)> {
        let size = self.conn.get_geometry(window).ok()?.reply().ok()?;
        let at = self.conn.translate_coordinates(window, self.root, 0, 0).ok()?.reply().ok()?;
        Some((at.dst_x.into(), at.dst_y.into(), size.width.into(), size.height.into()))
    }
}

/// 等下一条消息，最多等到 `until`。
pub fn next_event(conn: &RustConnection, until: Option<Instant>) -> Option<Event> {
    loop {
        match conn.poll_for_event() {
            Ok(Some(event)) => return Some(event),
            Ok(None) => {}
            Err(_) => return None,
        }
        let left = match until {
            Some(until) => i32::try_from(until.checked_duration_since(Instant::now())?.as_millis()).unwrap_or(i32::MAX).max(1),
            None => -1,
        };
        let mut ready = libc::pollfd { fd: conn.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: 只给了一项，指针在调用期间有效。
        unsafe { libc::poll(&raw mut ready, 1, left) };
        if ready.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
            return None;
        }
    }
}

/// 这是 Wayland 桌面：窗口在哪、按键往哪去，X 都说了不算。
pub fn on_wayland() -> bool {
    static WAYLAND: OnceLock<bool> = OnceLock::new();
    *WAYLAND.get_or_init(|| std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty()))
}

/// 用户多久没碰键盘和鼠标了。
pub fn idle() -> Option<Duration> {
    use x11rb::protocol::screensaver::ConnectionExt as _;
    let x = X::shared()?;
    let said = x.conn.screensaver_query_info(x.root).ok()?.reply().ok()?;
    Some(Duration::from_millis(said.ms_since_user_input.into()))
}
