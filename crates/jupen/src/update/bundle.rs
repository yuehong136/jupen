//! Mac 上，朱批是一整个 `Jupen.app`，下载的是它的压缩包。换新版就是换掉整个文件夹。

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs, io};

use platform::app;

pub const KIND: &str = ".zip";

/// 要换的是哪一份。直接运行一个程序文件的，没有 `.app` 可换。
pub fn mine() -> Option<PathBuf> {
    app::around(&env::current_exe().ok()?)
}

/// 自己换得了自己吗。从下载文件夹里直接打开的，系统会把它挪到一个只读的临时位置运行，换不了。
pub fn movable() -> bool {
    let Some(mine) = mine() else { return false };
    let Some(folder) = mine.parent().and_then(|folder| CString::new(folder.as_os_str().as_bytes()).ok()) else { return false };
    // SAFETY: `folder` 以零结尾，这一问只看能不能写。
    let writable = unsafe { libc::access(folder.as_ptr(), libc::W_OK) } == 0;
    writable && !mine.components().any(|part| part.as_os_str() == "AppTranslocation")
}

/// 换下来的旧版先放在这里。名字不以 `.app` 结尾，系统就不会当成又装了一个。
pub fn replaced(mine: &Path) -> PathBuf {
    mine.with_file_name(".jupen.replaced")
}

/// 新版在换上之前放在这里。
pub fn fresh(mine: &Path) -> PathBuf {
    mine.with_file_name(".jupen.new")
}

/// 要运行的那个程序。
pub fn program(whole: &Path) -> PathBuf {
    whole.join("Contents/MacOS/jupen")
}

/// 把压缩包解开，里面那个 `.app` 放到 `to`。
pub fn unpack(got: &Path, to: &Path) -> io::Result<()> {
    let folder = to.with_extension("unpack");
    let _ = remove(&folder);
    let done =
        Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(got).arg(&folder).stdin(Stdio::null()).stderr(Stdio::null()).status()?;
    let _ = remove(to);
    let moved = if done.success() { fs::rename(folder.join("Jupen.app"), to) } else { Err(io::ErrorKind::InvalidData.into()) };
    let _ = remove(&folder);
    moved
}

/// 挪地方，不在一个盘上就复制过去。
pub fn carry(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to).or_else(|_| {
        let copied = Command::new("/usr/bin/ditto").arg(from).arg(to).stdin(Stdio::null()).stderr(Stdio::null()).status()?;
        if copied.success() { remove(from) } else { Err(io::ErrorKind::Other.into()) }
    })
}

/// 没换成。压缩包还在，解开的不要了。
pub fn put_back(fresh: &Path, _: &Path) {
    let _ = remove(fresh);
}

pub fn remove(whole: &Path) -> io::Result<()> {
    fs::remove_dir_all(whole)
}

pub fn start(whole: &Path, args: &[&str]) -> io::Result<u32> {
    app::open(whole, args)
}

/// 下载下来的解得开、打得开，而且真是说好的那一版。
pub fn opens(got: &Path, version: &str) -> bool {
    let trial = got.with_extension("trial");
    let fine = unpack(got, &trial).is_ok() && super::says(&program(&trial)).as_deref() == Some(version);
    let _ = remove(&trial);
    fine
}
