//! 系统授权。没有它，什么也读不到，按键也发不出去。

use std::sync::LazyLock;

use objc2_application_services::{AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CFType};
use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};

use crate::system::ax::Element;
use crate::system::target::front_pid;

/// 用户允许我们读字和按键了。随时可能被收回，所以每次都问系统。
pub fn granted() -> bool {
    let trusted = unsafe { AXIsProcessTrusted() };
    trusted || by_app() && front_answers()
}

/// macOS 27.3 起，授权搬到了“系统与 App 保护覆盖”，用户可以只勾几个软件。
pub fn by_app() -> bool {
    static NEW: LazyLock<bool> = LazyLock::new(|| {
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
            majorVersion: 27,
            minorVersion: 3,
            patchVersion: 0,
        })
    });
    *NEW
}

/// 只勾了几个软件时，系统怎么答“有没有授权”没有写明。直接问最前面的软件一句，答了就是允许。
fn front_answers() -> bool {
    front_pid().is_some_and(|pid| pid != std::process::id() && Element::app(pid).get("AXRole").is_ok())
}

/// 请系统弹出授权提示。用户点过“打开系统设置”以后，再问也不会重复弹。
pub fn ask() -> bool {
    unsafe {
        let options: objc2_core_foundation::CFRetained<CFDictionary<CFString, CFType>> =
            CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[CFBoolean::new(true).as_ref()]);
        AXIsProcessTrustedWithOptions(Some(options.as_opaque()))
    }
}
