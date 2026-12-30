//! Linux：读字和找位置用无障碍接口（AT-SPI），剪贴板走 X11，按键在 X11 上直接发。
//!
//! Wayland 桌面不让程序随便按键，要用户在系统弹出的窗口里允许一次，见 `portal`。
//! 剪贴板在 Wayland 上也走 X11：桌面自带的 Xwayland 会在两边之间转接，而且谁来读过也看得到。

pub mod around;
mod atspi;
pub mod clipboard;
mod ime;
pub mod keys;
pub mod mic;
pub mod passage;
pub mod place;
mod portal;
pub mod selection;
pub mod target;
mod x;

/// 程序启动时叫一次：从现在起听着焦点在哪。第一次连接要等系统把服务拉起来，所以放到后台。
pub fn prepare() {
    std::thread::spawn(atspi::start);
}

/// 只有 Mac 要先请系统弹窗问。
pub fn ask() {}

/// 新的 macOS 可以只授权几个软件，别的系统没有这回事。
pub fn by_app() -> bool {
    false
}

/// 程序退出前叫一次。
pub fn leave() {
    clipboard::hand_over();
}

/// 系统让不让按键。X11 不拦；Wayland 要用户在桌面弹出的窗口里允许一次，这里会一直等到用户回答。
pub fn allowed() -> bool {
    !x::on_wayland() || portal::ask()
}

/// 最前面的软件也允许了。只有 Mac 会一个一个软件地分。
pub fn allowed_here() -> bool {
    true
}

/// 这个软件允许了。
pub fn allowed_in(_: &target::Target) -> bool {
    true
}

/// 只有 Mac 能单要一个软件的授权。
pub fn ask_for(_: &target::Target) {}

/// 诊断信息里要多说的，只有 Mac 有。
pub fn state() -> String {
    String::new()
}
