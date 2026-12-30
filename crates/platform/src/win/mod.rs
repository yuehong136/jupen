//! Windows：界面自动化接口、系统剪贴板、模拟按键。

pub mod around;
pub mod clipboard;
pub mod keys;
pub mod mic;
pub mod passage;
pub mod place;
pub mod selection;
pub mod target;

use windows::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, NORMAL_PRIORITY_CLASS, SetPriorityClass};

pub(crate) fn hurry(on: bool) {
    let class = if on { ABOVE_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS };
    // 不让就照常跑，只是慢一点。
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), class) };
}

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

#[cfg(test)]
mod tests {
    use windows::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass, NORMAL_PRIORITY_CLASS};

    #[test]
    fn other_programs_get_their_share_back_after_listening() {
        let class = || unsafe { GetPriorityClass(GetCurrentProcess()) };
        let hurry = crate::Hurry::up();
        assert_eq!(class(), ABOVE_NORMAL_PRIORITY_CLASS.0);
        drop(hurry);
        assert_eq!(class(), NORMAL_PRIORITY_CLASS.0);
    }
}
