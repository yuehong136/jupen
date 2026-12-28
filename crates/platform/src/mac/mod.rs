//! macOS：辅助功能接口（AXUIElement）、系统剪贴板、模拟按键。
//!
//! 读字、找位置和模拟按键都要用户在“系统设置 → 隐私与安全性 → 辅助功能”里允许一次。
//! 粘贴和剪贴板的做法参考了 Hex（MIT，见 THIRD_PARTY_NOTICES.md）。

mod access;
mod ax;
pub mod clipboard;
pub mod keys;
pub mod mic;
pub mod passage;
pub mod place;
pub mod selection;
pub mod target;

/// 程序启动时在主线程上叫一次：认一遍键盘布局。
pub fn prepare() {
    if let Some(main) = objc2::MainThreadMarker::new() {
        keys::learn_layout(main);
    }
}

/// 程序退出前叫一次。
pub fn leave() {}

/// 请系统弹窗问用户让不让。
pub fn ask() {
    access::ask();
}

/// 授权可以只给几个软件。
pub fn by_app() -> bool {
    access::by_app()
}

/// 用户允许我们读字和按键了。
pub fn allowed() -> bool {
    access::granted()
}
