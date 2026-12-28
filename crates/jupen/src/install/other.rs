//! macOS 和 Linux 上怎么装、怎么删，都照系统自己的习惯来，朱批不插手。这里只留两边都要的几样。

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use rune_notify::{Identity, Notification};

use crate::brand;

pub fn run_if_asked() {}

/// 等上一个朱批退出。
pub fn wait_for(pid: &str) {
    for _ in 0..200 {
        if gone(pid) {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// 这个进程退出了没有。不是数字的，当它早就退出了。
pub fn gone(pid: &str) -> bool {
    // SAFETY: 信号 0 什么也不做，只问这个进程还在不在。
    pid.parse::<libc::pid_t>().map_or(true, |pid| pid <= 0 || unsafe { libc::kill(pid, 0) } != 0)
}

/// 只有 Windows 版自己管装在哪。
pub fn home() -> Option<PathBuf> {
    None
}

pub fn move_to(_: &Path) -> Result<(), String> {
    Err(t!("move.drag").into())
}

pub fn settle_in(on_click: impl Fn() + Send + Sync + 'static) {
    #[cfg(target_os = "linux")]
    if let Err(e) = put_in_menu() {
        log!("没放进应用菜单：{e}");
    }
    if let Err(e) = rune_notify::adopt(&Identity::new(brand::ID, brand::NAME)) {
        log!("发不了系统通知：{e}");
    }
    rune_notify::on_click(move |_| on_click());
}

/// 让应用菜单里找得到它，窗口也有图标。只管自己装的那一份，发行版打包的由它自己放。
#[cfg(target_os = "linux")]
fn put_in_menu() -> std::io::Result<()> {
    use std::{env, fs};

    let (Some(home), me) = (env::var_os("HOME").map(PathBuf::from), env::current_exe()?) else { return Ok(()) };
    if me != home.join(".local/bin/jupen") {
        return Ok(());
    }
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let data = data.unwrap_or_else(|| home.join(".local/share"));
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Jupen\nName[zh_CN]=朱批 Jupen\nComment=Say it in Chinese, get English that means it\n\
         Comment[zh_CN]=选中中文，就地写成英文\nExec=\"{}\"\nIcon={ID}\nCategories=Utility;Office;\nStartupWMClass={ID}\n\
         Actions=write;settings;\n\n[Desktop Action write]\nName=Write something\nName[zh_CN]=写一句\nExec=\"{}\" --write\n\n\
         [Desktop Action settings]\nName=Settings\nName[zh_CN]=设置\nExec=\"{}\" --settings\n",
        me.display(),
        me.display(),
        me.display(),
        ID = brand::ID
    );
    let put = |path: PathBuf, body: &[u8]| {
        if fs::read(&path).is_ok_and(|now| now == body) {
            return Ok(());
        }
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::write(path, body)
    };
    put(data.join(format!("icons/hicolor/256x256/apps/{}.png", brand::ID)), include_bytes!("../../assets/jupen.png"))?;
    put(data.join(format!("applications/{}.desktop", brand::ID)), entry.as_bytes())
}

/// 发一条系统通知。
pub fn notify(title: &str, more: &str) -> bool {
    rune_notify::post(&Notification::new("update", title).body(more))
}
