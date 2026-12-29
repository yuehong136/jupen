//! Windows 和 Linux 上，朱批就是一个程序文件，换新版就是换掉它。

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use super::quietly;

/// 换下来的旧程序先叫这个名字，下次启动时删掉。
pub const REPLACED: &str = if cfg!(windows) { "jupen.replaced.exe" } else { "jupen.replaced" };

/// 下载下来的文件，扩展名是什么。
pub const KIND: &str = env::consts::EXE_SUFFIX;

/// 要换的是哪一份。
pub fn mine() -> Option<PathBuf> {
    env::current_exe().ok()
}

pub fn movable() -> bool {
    true
}

/// 换下来的旧版先放在这里。
pub fn replaced(mine: &Path) -> PathBuf {
    mine.with_file_name(REPLACED)
}

/// 新版在换上之前放在这里。
pub fn fresh(mine: &Path) -> PathBuf {
    mine.with_file_name(format!("jupen.new{KIND}"))
}

/// 要运行的那个程序。
pub fn program(whole: &Path) -> PathBuf {
    whole.to_owned()
}

/// 把下载的放到 `to`。改名比复制快得多，杀毒软件也不用再扫一遍；不在一个盘上才复制。
pub fn unpack(got: &Path, to: &Path) -> io::Result<()> {
    super::patiently(|| fs::rename(got, to)).or_else(|_| fs::copy(got, to).map(drop))
}

/// 挪地方，不在一个盘上就复制过去。
pub fn carry(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to).or_else(|_| fs::copy(from, to).and_then(|_| fs::remove_file(from)))
}

/// 没换成，把新版放回去，下次不用重下。
pub fn put_back(fresh: &Path, got: &Path) {
    let _ = fs::rename(fresh, got);
}

pub fn remove(whole: &Path) -> io::Result<()> {
    fs::remove_file(whole)
}

pub fn start(whole: &Path, args: &[&str]) -> io::Result<u32> {
    quietly(whole).args(args).spawn().map(|child| child.id())
}

/// 下载下来的打得开，而且真是说好的那一版。
pub fn opens(got: &Path, version: &str) -> bool {
    super::says(got).as_deref() == Some(version)
}
