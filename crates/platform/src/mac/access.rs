//! 系统授权。没有它，什么也读不到，按键也发不出去。

use std::ffi::CStr;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use objc2_application_services::{AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::CGPreflightPostEventAccess;
use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};

use crate::system::ax::Element;
use crate::system::target::{front_pid, running};

/// 用户允许我们控制别的软件了，哪怕只允许了一个。随时可能被收回，所以每次都问系统。
pub fn granted() -> bool {
    // 只勾了几个软件时，前一问答什么，各处的说法不一样，所以再问一次最前面的那个。
    trusted() || granted_here()
}

fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// 最前面的软件，我们读不读得到、按不按得了键。
pub fn granted_here() -> bool {
    front_pid().map_or_else(trusted, granted_in)
}

/// 这个软件，我们读不读得到、按不按得了键。
pub fn granted_in(pid: u32) -> bool {
    // 自己的窗口不用谁允许，也不能问：正在画界面的线程答不了自己。
    let Some((target, all)) = names().filter(|_| pid != std::process::id()) else { return trusted() };
    let trusted = |whom: &CFString| check(&[(target, whom.as_ref())]);
    // 前两问只是查一下，不会惊动用户。选了“先询问”的软件要真的去读，系统才会问他，所以最后读一次。
    trusted(all) || bundle(pid).is_some_and(|id| trusted(&id)) || Element::app(pid).get("AXRole").is_ok()
}

fn bundle(pid: u32) -> Option<CFRetained<CFString>> {
    Some(CFString::from_str(&running(pid)?.bundleIdentifier()?.to_string()))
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

/// 只被允许控制几个软件。这时从最底下那一层发出的按键会被系统悄悄扔掉。
pub fn only_some() -> bool {
    by_app() && !CGPreflightPostEventAccess()
}

/// 问“能不能控制某个软件”时用的两个名字：问的是哪个软件，和“所有软件”。27.3 才有，所以运行时再找。
fn names() -> Option<(&'static CFString, &'static CFString)> {
    if !by_app() {
        return None;
    }
    let find = |name: &CStr| {
        // SAFETY: 这两个名字在系统里都是 `const CFStringRef`，一直在，不会变。
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()).cast::<Option<&'static CFString>>().as_ref().copied().flatten() }
    };
    Some((find(c"kAXTrustedCheckOptionTargetBundleIdentifier")?, find(c"kAXTrustedCheckTargetAllApplications")?))
}

fn check(about: &[(&CFString, &CFType)]) -> bool {
    let (keys, values): (Vec<&CFString>, Vec<&CFType>) = about.iter().copied().unzip();
    let options: CFRetained<CFDictionary<CFString, CFType>> = CFDictionary::from_slices(&keys, &values);
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

/// 向系统要授权。27.3 以前会弹窗；27.3 起不弹，只是在点“+”以后能直接选到我们。
pub fn ask() {
    check(&[(unsafe { kAXTrustedCheckOptionPrompt }, CFBoolean::new(true).as_ref())]);
}

/// 请系统忘掉给过我们的授权。只管这一个标识，别的软件不受影响。
pub fn forget(id: &str) {
    let _ = Command::new("/usr/bin/tccutil").args(["reset", "Accessibility", id]).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// 只要这一个软件的授权。27.3 以前没有这回事，要的总是全部。
pub fn ask_for(pid: u32) {
    if let Some((target, _)) = names()
        && let Some(id) = bundle(pid)
    {
        check(&[(target, id.as_ref()), (unsafe { kAXTrustedCheckOptionPrompt }, CFBoolean::new(true).as_ref())]);
    }
}
