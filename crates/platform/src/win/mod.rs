//! Windows：界面自动化接口、系统剪贴板、模拟按键。

pub mod around;
pub mod clipboard;
pub mod keys;
pub mod mic;
pub mod passage;
pub mod place;
pub mod selection;
pub mod target;

/// 程序启动时在主线程上叫一次。
pub fn prepare() {}

/// 只有 Mac 要先请系统弹窗问。
pub fn ask() {}

/// 新的 macOS 可以只授权几个软件，别的系统没有这回事。
pub fn by_app() -> bool {
    false
}

/// 程序退出前叫一次。
pub fn leave() {}

/// 系统让不让读字和按键。
pub fn allowed() -> bool {
    true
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
