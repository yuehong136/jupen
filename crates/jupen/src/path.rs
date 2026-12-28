//! 让终端和 agent 直接敲 `jupen` 就找得到：把装着它的文件夹加进用户自己的 PATH。
//!
//! 只加减自己那一段，别的一个字不动；看不懂的就不碰。

use std::io;
use std::path::Path;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::w;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_SZ};
use winreg::{RegKey, RegValue};

pub fn add(folder: &Path) {
    change(folder, with);
}

pub fn remove(folder: &Path) {
    change(folder, without);
}

fn change(folder: &Path, edit: fn(&str, &str) -> Option<String>) {
    let Some(folder) = folder.to_str().filter(|folder| !folder.contains([';', '%'])) else { return };
    match rewrite(folder, edit) {
        // 已经打开的程序不会重读 PATH，但从桌面新开的终端会。
        Ok(true) => unsafe {
            let area = LPARAM(w!("Environment").0 as isize);
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), area, SMTO_ABORTIFHUNG, 1000, None);
        },
        Ok(false) => {}
        Err(e) => log!("PATH 没改成：{e}"),
    }
}

fn rewrite(folder: &str, edit: fn(&str, &str) -> Option<String>) -> io::Result<bool> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)?;
    let (now, kind) = match key.get_raw_value("Path") {
        Ok(value) if [REG_SZ, REG_EXPAND_SZ].contains(&value.vtype) => (text(&value.bytes)?, value.vtype),
        Ok(_) => return Err(io::Error::other("PATH 不是文字")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (String::new(), REG_EXPAND_SZ),
        Err(e) => return Err(e),
    };
    let Some(new) = edit(&now, folder) else { return Ok(false) };
    if new.is_empty() {
        key.delete_value("Path")?;
    } else {
        let bytes: Vec<u8> = new.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        key.set_raw_value("Path", &RegValue { bytes: bytes.into(), vtype: kind })?;
    }
    Ok(true)
}

/// 有一个字读不出来就不改，免得写回去时弄丢。
fn text(bytes: &[u8]) -> io::Result<String> {
    let wide: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
    String::from_utf16(&wide[..end]).map_err(io::Error::other)
}

fn is(part: &str, folder: &str) -> bool {
    part.trim().trim_matches('"').trim_end_matches('\\').eq_ignore_ascii_case(folder.trim_end_matches('\\'))
}

/// 已经有了就是 `None`。
fn with(path: &str, folder: &str) -> Option<String> {
    let there = path.split(';').any(|part| is(part, folder));
    let open = path.is_empty() || path.ends_with(';');
    (!there).then(|| if open { format!("{path}{folder};") } else { format!("{path};{folder}") })
}

/// 本来就没有是 `None`。
fn without(path: &str, folder: &str) -> Option<String> {
    let left: Vec<&str> = path.split(';').filter(|part| !is(part, folder)).collect();
    let left = left.join(";");
    (left != path).then_some(left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_and_goes_without_a_trace() {
        let home = r"C:\Users\me\AppData\Local\Programs\Jupen";
        for before in ["", r"C:\a;%USERPROFILE%\bin", r"C:\a;%USERPROFILE%\bin;", r"C:\a;;C:\b"] {
            let after = with(before, home).unwrap();
            assert!(after.starts_with(before), "{after}");
            assert_eq!(with(&after, home), None, "不加第二遍");
            assert_eq!(with(&after, &home.to_uppercase()), None);
            assert_eq!(without(&after, home).as_deref(), Some(before), "去掉以后和原来一样");
            assert_eq!(without(before, home), None);
        }
        assert_eq!(without(&format!(r"C:\a;{home}\;C:\b"), home).as_deref(), Some(r"C:\a;C:\b"), "用户自己加的，末尾多个斜杠");
        assert_eq!(without(&format!(r"C:\a;{home}Lab"), home), None, "名字更长的是别的文件夹");
    }

    #[test]
    fn an_unreadable_path_is_left_alone() {
        assert!(text(&[0x00, 0xd8, 0x41, 0x00]).is_err());
        assert_eq!(text(&[0x41, 0, 0x42, 0, 0, 0]).unwrap(), "AB");
    }
}
