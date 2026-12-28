//! 系统授权。没有它，什么也读不到，按键也发不出去。

use objc2_application_services::{AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CFType};

/// 用户允许我们读字和按键了。随时可能被收回，所以每次都问系统。
pub fn granted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// 请系统弹出授权提示。用户点过“打开系统设置”以后，再问也不会重复弹。
pub fn ask() -> bool {
    unsafe {
        let options: objc2_core_foundation::CFRetained<CFDictionary<CFString, CFType>> =
            CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[CFBoolean::new(true).as_ref()]);
        AXIsProcessTrustedWithOptions(Some(options.as_opaque()))
    }
}
