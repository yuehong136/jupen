//! macOS：辅助功能接口（AXUIElement）、系统剪贴板、模拟按键。
//!
//! 读字、找位置和模拟按键都要用户在“系统设置 → 隐私与安全性”里允许一次，见 `access.rs`。
//! 粘贴和剪贴板的做法参考了 Hex（MIT，见 THIRD_PARTY_NOTICES.md）。

mod access;
pub mod app;
pub mod around;
mod ax;
mod click;
pub mod clipboard;
pub mod hear;
mod ime;
pub mod keys;
pub mod mic;
pub mod passage;
pub mod place;
pub mod selection;
pub mod target;

/// 窗口建好以后，在主线程上叫一次：认一遍键盘布局，补上输入法要问的。
///
/// 早了不行：系统还没把我们登记成有界面的程序，这时问它键盘的事，它就当我们不用输入法，
/// 直到退出，拼音都只打得出字母。
pub fn prepare() {
    if let Some(main) = objc2::MainThreadMarker::new() {
        keys::learn_layout(main);
    }
    ime::help();
}

/// 从现在起，浮窗要用户点了才收键盘。只给露面时用户可能正在别处打字的那种程序用，浮窗露面以前叫。
pub fn keys_after_click() {
    click::only();
}

/// 程序退出前叫一次。
pub fn leave() {
    ime::switch_back();
}

/// 请系统弹窗问用户让不让。
pub fn ask() {
    access::ask();
}

/// 忘掉系统记着的旧授权。
///
/// 授权认的是签名。签名变了，名单里还列着我们、开关也开着，却不管用，用户得先移除再加一次。先替他清掉。
pub fn forget_access(id: &str) {
    access::forget(id);
}

/// 系统设置的窗口在屏幕上的哪里：左、上、宽、高。它不在最前面时返回 `None`。
pub fn system_settings() -> Option<[f64; 4]> {
    target::front_window("com.apple.systempreferences")
}

/// 授权可以只给几个软件。
pub fn by_app() -> bool {
    access::by_app()
}

/// 用户允许我们读字和按键了，哪怕只在一个软件里。
pub fn allowed() -> bool {
    access::granted()
}

/// 最前面的软件也允许了。
pub fn allowed_here() -> bool {
    access::granted_here()
}

/// 这个软件允许了。
pub fn allowed_in(target: &target::Target) -> bool {
    access::granted_in(target.pid)
}

/// 27.3 起可以只要这一个软件的授权。
pub fn ask_for(target: &target::Target) {
    access::ask_for(target.pid);
}

/// 诊断信息里说的几样：授权到哪一步、用的什么输入法、有没有软件挡着输入法。
pub fn state() -> String {
    let access = match (access::granted(), access::only_some()) {
        (false, _) => "none",
        (true, true) => "some apps",
        (true, false) => "all apps",
    };
    let Some(main) = objc2::MainThreadMarker::new() else { return format!("access: {access}") };
    let (input, secure) = keys::typing(main);
    format!("access: {access}, input source: {input}, secure input: {}", if secure { "on" } else { "off" })
}
