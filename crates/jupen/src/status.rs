//! 朱批现在能不能用：开着没有、接好 AI 没有、系统允许没有。
//!
//! 给命令行问的，`jupen status`。agent 帮人安装时，靠它知道还差哪一步，不用猜。
//! 授权只有开着的那个自己说得准，所以是请它写在一个文件里，命令行再去读。

use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{fs, thread};

use serde_json::{Value, json};

use crate::settings::Settings;
use crate::{brand, setup};

pub const WORD: &str = "status";
/// 开着的那个多久没回话，就不等了。
const PATIENCE: Duration = Duration::from_secs(5);

fn file() -> Option<PathBuf> {
    Some(brand::spare_folder()?.join("status.json"))
}

/// 开着的那个：把现在的情形写下来。
pub fn answer(settings: &Settings) {
    let key = settings.has_pen();
    // 问系统可能要等一下，不占着界面。
    thread::spawn(move || {
        let Some(file) = file() else { return };
        let now = json!({
            "version": brand::VERSION, "build": brand::BUILD, "key": key, "allowed": platform::allowed(),
            "shortcut": setup::now().hotkey.to_string(),
        });
        let part = file.with_extension("part");
        if let Err(e) = fs::write(&part, now.to_string()).and_then(|()| fs::rename(&part, &file)) {
            log!("没能说清现在的情形：{e}");
        }
    });
}

/// 命令行：问开着的那个。
pub fn ask() -> Value {
    let file = file();
    if let Some(file) = &file {
        let _ = file.parent().map(fs::create_dir_all);
        let _ = fs::remove_file(file);
    }
    if !knock() {
        return told(None);
    }
    let began = Instant::now();
    while began.elapsed() < PATIENCE {
        if let Some(now) = file.as_ref().and_then(|file| serde_json::from_slice(&fs::read(file).ok()?).ok()) {
            return told(Some(now));
        }
        thread::sleep(Duration::from_millis(20));
    }
    // 开着，但还没准备好回话。
    told(Some(json!({ "version": brand::VERSION })))
}

/// 叫开着的那个来答。没有开着的，返回 `false`。
#[cfg(not(target_os = "macos"))]
fn knock() -> bool {
    // 已经开着一个的话，这一问也会把 `status` 这个词递给它。
    !rune::single_instance(brand::ID)
}

/// Mac 上启动参数递不到开着的那个，另开一扇只有这个用户敲得到的门。
#[cfg(target_os = "macos")]
fn knock() -> bool {
    door().is_some_and(|door| std::os::unix::net::UnixStream::connect(door).is_ok())
}

#[cfg(target_os = "macos")]
fn door() -> Option<PathBuf> {
    Some(brand::spare_folder()?.join("ask.sock"))
}

/// 有人敲门就叫 `answer`。没人敲时只是睡着。
#[cfg(target_os = "macos")]
pub fn listen(answer: impl Fn() + Send + 'static) {
    use std::os::unix::net::UnixListener;

    let Some(door) = door() else { return };
    // 上一个留下的。换新版时旧的那个还没走，它听的是已经拿掉的那一扇，不会抢着答。
    let _ = fs::remove_file(&door);
    match UnixListener::bind(&door) {
        Ok(listener) => drop(thread::spawn(move || listener.incoming().flatten().for_each(|_| answer()))),
        Err(e) => log!("命令行问不到这边的情形：{e}"),
    }
}

/// 补上“还差什么”。
fn told(now: Option<Value>) -> Value {
    let running = now.is_some();
    let mut now = now.unwrap_or_else(|| json!({ "version": brand::VERSION }));
    let yes = |what: &str| now[what].as_bool() == Some(true);
    let missing: Vec<&str> = if running { ["key", "allowed"].into_iter().filter(|what| !yes(what)).collect() } else { vec!["running"] };
    now["ready"] = missing.is_empty().into();
    now["missing"] = missing.into();
    now["running"] = running.into();
    now
}

/// 给人看的说法。
pub fn spoken(now: &Value) -> String {
    let word = |what: &str| now[what].as_str().unwrap_or_default();
    let missing = |what: &str| now["missing"].as_array().is_some_and(|all| all.iter().any(|one| one == what));
    if missing("running") {
        return "Jupen is not open. Start it with `jupen`.\n".into();
    }
    let mut lines = vec![format!("Jupen {} is open.", word("version"))];
    if missing("key") {
        lines.push("Next: connect an AI service. Paste an API key or sign in with ChatGPT in the Jupen window.".into());
    }
    if missing("allowed") {
        lines.push("Next: let it read what you select. The note next to System Settings says what to click.".into());
    }
    if lines.len() == 1 {
        lines.push(format!("Ready. Select some Chinese and press {}.", word("shortcut")));
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_names_exactly_what_is_left_to_do() {
        let said = |key: bool, allowed: bool| told(Some(json!({ "version": "1.0.0", "key": key, "allowed": allowed, "shortcut": "⌥E" })));
        assert_eq!(said(true, true)["ready"], true);
        assert!(spoken(&said(true, true)).contains("press ⌥E"));
        assert_eq!(said(false, true)["missing"], json!(["key"]));
        assert_eq!(said(false, false)["missing"], json!(["key", "allowed"]));
        assert_eq!((told(None)["running"].clone(), told(None)["missing"].clone()), (json!(false), json!(["running"])));
        assert_eq!(told(Some(json!({ "version": "1.0.0" })))["ready"], false, "还没回话，不能说好了");
    }
}
