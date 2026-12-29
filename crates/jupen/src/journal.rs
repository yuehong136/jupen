//! 出了问题时能看的日志：只记做到哪一步、用了多久、为什么没成。
//!
//! 绝不记用户写的字、译文和密钥。给人看的话里夹着这些的，用 `println!`，那只在自动测试时有人看。

use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::brand;

/// 一份写满就换一份，只留上一份。加起来不到半兆。
const FULL: u64 = 200 << 10;
/// 复制诊断信息时带上最近这么多行。
const RECENT: usize = 60;

static FILE: Mutex<Option<File>> = Mutex::new(None);

/// 记一行，同时写到标准错误。
macro_rules! log {
    ($($what:tt)*) => { $crate::journal::note(&format_args!($($what)*)) };
}

fn path() -> Option<PathBuf> {
    Some(brand::spare_folder()?.join("jupen.log"))
}

/// 开始往文件里记。自动测试和截图不调用，只写到标准错误。
pub fn start() {
    let open = || -> Option<File> {
        let path = path()?;
        fs::create_dir_all(path.parent()?).ok()?;
        if fs::metadata(&path).is_ok_and(|now| now.len() > FULL) {
            let _ = fs::rename(&path, path.with_extension("old.log"));
        }
        OpenOptions::new().create(true).append(true).open(path).ok()
    };
    if let Ok(mut file) = FILE.lock() {
        *file = open();
    }
    // 只记在哪一行出的事：出错的说明里可能带着用户写的字。
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map_or_else(String::new, |at| format!("{}:{}", at.file(), at.line()));
        log!("程序自己出错了：{at}");
        usual(info);
    }));
    log!("启动 {} 构建 {}，{} {}", brand::VERSION, brand::BUILD, std::env::consts::OS, std::env::consts::ARCH);
}

/// 卸载时，连日志也删掉。
#[cfg(windows)]
pub fn forget() {
    if let Ok(mut file) = FILE.lock() {
        *file = None;
    }
    if let Some(path) = path() {
        let _ = fs::remove_file(path.with_extension("old.log"));
        let _ = fs::remove_file(path);
    }
}

pub fn note(what: &dyn Display) {
    let line = discreet(&what.to_string());
    eprintln!("{line}");
    if let Ok(mut file) = FILE.try_lock()
        && let Some(file) = file.as_mut()
    {
        let _ = writeln!(file, "{}  {line}", stamp(SystemTime::now()));
    }
}

/// 路径里有用户的名字，换成 `~`。
fn discreet(line: &str) -> String {
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    if home.len() > 3 { line.replace(&home, "~") } else { line.to_owned() }
}

/// 贴给别人看的诊断信息：版本、系统、界面语言和最近的日志。
pub fn report() -> String {
    let service = crate::setup::now().service;
    // 自己填的地址可能是公司内网的，不写出来。
    let maker = if crate::service::named(service.name()).is_some() { service.name() } else { "自定义" };
    let log = path().and_then(|path| fs::read(path).ok()).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let from = log.lines().count().saturating_sub(RECENT);
    let recent: Vec<&str> = log.lines().skip(from).collect();
    let state = platform::state();
    format!(
        "Jupen {} ({})\n{} {}, {}, {maker}\n{state}\n{}\n",
        brand::VERSION,
        brand::BUILD,
        std::env::consts::OS,
        std::env::consts::ARCH,
        crate::words::tag(),
        recent.join("\n")
    )
}

/// `2026-12-28 13:05:09Z`。世界时，不同时区的人对得上。
fn stamp(now: SystemTime) -> String {
    let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let (days, rest) = (seconds / 86400, seconds % 86400);
    // 从 0000-03-01 数起，闰日总在一年的最后，年月日都能直接除出来。
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (day, month) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let year = year + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn times_read_like_a_calendar() {
        let at = |seconds| stamp(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01 00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(at(1_798_463_109), "2026-12-28 13:05:09Z");
    }

    #[test]
    fn the_name_of_the_user_stays_out() {
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert_eq!(discreet(&format!("存不下：{home}/x.json")), "存不下：~/x.json");
    }
}
