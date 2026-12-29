//! 记着系统上次是以什么身份允许我们的。只有 Mac 要这样。
//!
//! 授权认的是签名。签名变了，名单里还列着我们、开关也开着，却不管用。这时先请系统忘掉旧的，用户就只要照新装的来，
//! 不用先移除再加。身份没变还是不管用，那是用户自己关掉的，不去动它。

use std::fs;
use std::path::PathBuf;

use crate::brand;

fn file() -> Option<PathBuf> {
    Some(brand::spare_folder()?.join("allowed-as"))
}

fn me() -> Option<String> {
    platform::app::known_as(&platform::app::around(&std::env::current_exe().ok()?)?)
}

/// 现在是允许的，记下来。
pub fn note() {
    if let (Some(file), Some(me)) = (file(), me())
        && fs::read_to_string(&file).ok().as_ref() != Some(&me)
        && let Err(e) = file.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&file, me))
    {
        log!("没记下是以什么身份被允许的：{e}");
    }
}

/// 现在不让用。要是上次允许的不是现在这个身份，就把旧的清掉，好重新问。
pub fn renew() {
    let Some(me) = me() else { return };
    let before = file().and_then(|file| fs::read_to_string(file).ok());
    if before.as_ref() != Some(&me) {
        log!("签名和上次允许时不一样，请系统忘掉旧的授权");
        platform::forget_access(brand::ID);
    }
}
