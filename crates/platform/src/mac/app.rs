//! 一个 Mac 软件是一整个 `.app` 文件夹。这里管三件事：自己在哪一个里面，怎么打开它，系统凭什么认它。

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 程序所在的那个 `.app`。单独一个程序文件，不在里面的，返回 `None`。
pub fn around(program: &Path) -> Option<PathBuf> {
    let inside = program.parent()?;
    inside.ends_with("Contents/MacOS").then(|| inside.parent()?.parent().map(Path::to_owned)).flatten()
}

/// 照系统的规矩另开一个，返回它的进程号。
///
/// 不能自己直接启动它：那样系统会把它当成我们的一部分，我们一退出，它的授权也跟着没了。
pub fn open(app: &Path, args: &[&str]) -> io::Result<u32> {
    let done = Command::new("/usr/bin/open").args(["-n", "-g"]).arg(app).arg("--args").args(args).stdin(Stdio::null()).output()?;
    if !done.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned()));
    }
    // `open` 不说进程号，照程序的位置去找。它可能一启动就崩了，所以只找一小会儿。
    let (inside, began) = (app.join("Contents/MacOS"), Instant::now());
    loop {
        if let Some(pid) = running_from(&inside) {
            return Ok(pid);
        }
        if began.elapsed() > Duration::from_secs(5) {
            return Err(io::ErrorKind::NotFound.into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 从这个文件夹里启动的程序，最新的那个。
fn running_from(folder: &Path) -> Option<u32> {
    let mut all = vec![0 as libc::pid_t; 16 << 10];
    let room = std::mem::size_of_val(all.as_slice()) as libc::c_int;
    // SAFETY: 缓冲区的大小照实给了，返回的是填了几个。
    let count = unsafe { libc::proc_listallpids(all.as_mut_ptr().cast(), room) };
    all.truncate(usize::try_from(count).ok()?);
    let me = std::process::id();
    let folder = folder.canonicalize().ok()?;
    all.into_iter()
        .filter(|pid| *pid as u32 != me && path_of(*pid).is_some_and(|path| path.starts_with(&folder)))
        .max()
        .map(|pid| pid as u32)
}

fn path_of(pid: libc::pid_t) -> Option<PathBuf> {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: 缓冲区的大小照实给了，返回的是写了几个字节。
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(String::from_utf8(path).ok()?.into())
}

/// 系统凭这句话认出一个软件：授权是给这句话的，换了新版还对得上，授权就还在。
pub fn known_as(app: &Path) -> Option<String> {
    let said = Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(app).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let said = String::from_utf8(said.stdout).ok()?;
    said.lines().find_map(|line| line.split_once("designated => ")).map(|(_, words)| words.trim().to_owned())
}
