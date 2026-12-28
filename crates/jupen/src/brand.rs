//! 程序叫什么、装在哪、东西存在哪。
//!
//! 编译时设了 `JUPEN_TRIAL`，出来的是试验版：名字、设置、密钥和安装位置都和正式版分开，两个能同时开着，互不影响。
//! 自动更新和安装就是用它实测的。

use std::env;
use std::path::PathBuf;

pub const TRIAL: bool = option_env!("JUPEN_TRIAL").is_some();
pub const ID: &str = if TRIAL { "app.jupen.trial" } else { "app.jupen" };
pub const NAME: &str = if TRIAL { "Jupen 试验版" } else { "Jupen 朱批" };
/// 存设置的文件夹叫什么。Windows 上，装程序的文件夹也叫这个。
pub const FOLDER: &str = if TRIAL { "Jupen Trial" } else { "Jupen" };
pub const VERSION: &str = match option_env!("JUPEN_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
/// 发布时编译的时刻，写成 202612281530。同一个版本号重发时，靠它分先后。平时编的都是 0。
pub const BUILD: u64 = match option_env!("JUPEN_BUILD") {
    Some(build) => match u64::from_str_radix(build, 10) {
        Ok(build) => build,
        Err(_) => 0,
    },
    None => 0,
};

/// 界面上叫什么。登记给系统的名字是 [`NAME`]，不随语言变，不然换了语言就认不出自己装的东西。
pub fn name() -> &'static str {
    if TRIAL { t!("app.trial") } else { t!("app") }
}

/// 密钥存在哪。给人看的。
pub fn vault() -> &'static str {
    by_system(t!("brand.vault.windows"), t!("brand.vault.mac"), t!("brand.vault.linux"))
}

/// 系统叫什么。
pub fn system() -> &'static str {
    by_system("Windows", "macOS", t!("brand.system"))
}

pub const PASTE: &str = by_system("Ctrl V", "⌘V", "Ctrl V");
pub const UNDO: &str = by_system("Ctrl Z", "⌘Z", "Ctrl Z");

const fn by_system(windows: &'static str, mac: &'static str, linux: &'static str) -> &'static str {
    if cfg!(windows) {
        windows
    } else if cfg!(target_os = "macos") {
        mac
    } else {
        linux
    }
}

/// 设置、固定译法这些，换电脑时值得带走的。
pub fn settings_folder() -> Option<PathBuf> {
    place("APPDATA", "Library/Application Support", "XDG_CONFIG_HOME", ".config")
}

/// 下载好的新版这些，删了也没事的。
pub fn spare_folder() -> Option<PathBuf> {
    place("LOCALAPPDATA", "Library/Caches", "XDG_CACHE_HOME", ".cache")
}

fn place(windows: &str, mac: &str, linux: &str, linux_home: &str) -> Option<PathBuf> {
    let known = |name: &str| env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let root = if cfg!(windows) {
        known(windows)?
    } else if cfg!(target_os = "macos") {
        known("HOME")?.join(mac)
    } else {
        known(linux).or_else(|| Some(known("HOME")?.join(linux_home)))?
    };
    Some(root.join(FOLDER))
}
