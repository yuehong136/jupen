//! 下载下来的就是朱批自己，双击就装好：放进自己的文件夹、开始菜单里有它、能在“已安装的应用”里卸载。不用管理员权限。
//!
//! 文件名以 `Jupen-Setup` 开头时才安装，别的名字都是直接运行。登记和卸载用 Rune 现成的。
//!
//! 装的时候不问放在哪，装好以后随时能搬（[`move_to`]）。要一次装到位的，用命令行：
//! `Jupen-Setup-1.2.3.exe --quiet --to D:\Apps`。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune_notify::{Identity, Notification};
use rune_update::win_install::{self, ProductSpec, cli, folders, location::InstallLocation, receipt, scheme::same_path, shortcut};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MESSAGEBOX_STYLE, MessageBoxW};
use windows::core::HSTRING;

use crate::{brand, former, leave, path, update};

const PROGRAM: &str = "jupen.exe";
/// 装的时候先叫这个名字，放好了再改名。
const FRESH: &str = "jupen.new.exe";

pub fn product() -> ProductSpec {
    ProductSpec::new(brand::NAME, brand::ID, PROGRAM, brand::VERSION)
        .with_folder(brand::FOLDER)
        .with_app_artifact("jupen", "jupen")
        .with_publisher("Jupen")
        // 通知是在自己进程里点的，用不着网址协议。
        .with_scheme("")
}

/// 是安装或卸载的话，做完就退出，不会回来。
pub fn run_if_asked() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words.first().is_some_and(|word| word.starts_with("--uninstall")) {
        if words[0] == "--uninstall" {
            if installed() && !words.iter().any(|word| word == "--quiet") {
                leave::ask();
            }
            leave::clear_up(words.iter().any(|word| word == "--purge"));
        }
        cli::run_if_asked_with_product(|| Some(product()), || None);
    }
    let Ok(me) = std::env::current_exe() else { return };
    let named = me.file_name().is_some_and(|name| name.to_string_lossy().to_lowercase().starts_with("jupen-setup"));
    // 旧版自动更新时，把这个程序放在它自己的位置启动了。
    let replaced = words.first().is_none_or(|word| word == "--after") && former::in_its_place();
    if replaced
        && let [after, pid, ..] = words.as_slice()
        && after == "--after"
    {
        wait_for(pid);
    }
    let Some((quiet, to)) = (if replaced { Some((false, None)) } else { asked(words.into_iter()).filter(|_| named) }) else { return };
    let code = match install(&me, to.as_deref(), quiet) {
        Ok(()) => 0,
        Err(why) => {
            log!("没装上：{why}");
            if !quiet {
                tell(&t!("install.failed", why = why), MB_ICONWARNING);
            }
            1
        }
    };
    std::process::exit(code);
}

/// 安装时能给的两样：`--quiet` 不弹窗也不打开，`--to 文件夹` 装到那里。有别的就不是来安装的。
fn asked(args: impl Iterator<Item = String>) -> Option<(bool, Option<PathBuf>)> {
    let (mut quiet, mut to, mut args) = (false, None, args);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quiet" => quiet = true,
            "--to" => to = Some(PathBuf::from(args.next()?)),
            _ => return None,
        }
    }
    Some((quiet, to))
}

fn install(me: &Path, to: Option<&Path>, quiet: bool) -> Result<(), String> {
    let spec = product();
    // 已经装在别处的，就在那里换新，不另装一份；真要换地方，装好的那个自己会搬。
    let to = to.filter(|_| win_install::installed_root(&spec).is_none()).map(home_in);
    let place = InstallLocation::resolve(&spec, to.as_deref())?;
    let root = place.root();
    // 装新版前先请旧版退出。只关这个文件夹里的，别处的不动。
    if !close(&place) {
        return Err(t!("install.running").into());
    }
    let program = root.join(PROGRAM);
    let put = || -> std::io::Result<()> {
        fs::create_dir_all(root)?;
        let fresh = root.join(FRESH);
        fs::copy(me, &fresh)?;
        fs::rename(&fresh, &program)
    };
    put().map_err(|e| t!("install.blocked", folder = root.display(), e = e))?;
    receipt::write_receipt(&spec, root)?;
    win_install::register(&spec, root, false)?;
    path::add(root);
    println!("装好了：{}", program.display());
    // 别处还开着一个的话，新的抢不到位置，得先请用户退出那个。
    if !rune::single_instance(brand::ID) {
        if !quiet {
            tell(t!("install.elsewhere"), MB_ICONINFORMATION);
        }
        return Ok(());
    }
    if quiet {
        return Ok(());
    }
    update::start_after_me(&program, &["--open"]).map(drop).map_err(|e| t!("install.not_started", e = e))
}

/// 请这个文件夹里的朱批退出。每次改动它都当场存好了，不用等它收尾；电脑忙的时候要多等一会儿才真的退干净。
pub fn close(place: &InstallLocation) -> bool {
    (0..10).any(|_| !place.running() || place.close_running(Duration::from_millis(300), false))
}

/// 总是装在一个自己的文件夹里，选中的那个不是就在里面建。卸载会删掉整个文件夹，不能和用户的东西放在一起。
fn home_in(picked: &Path) -> PathBuf {
    let ours = receipt::has_receipt(&product(), picked);
    let empty = fs::read_dir(picked).map_or(true, |mut all| all.next().is_none());
    let named = picked.file_name().is_some_and(|name| name.eq_ignore_ascii_case(brand::FOLDER));
    if ours || (empty && named) { picked.to_owned() } else { picked.join(brand::FOLDER) }
}

/// 搬到用户选的文件夹：放好一份、登记好，从新的地方启动。成了就该马上退出，旧的那份由新的来删。
/// 中途哪一步没成，都还是原来那个。
pub fn move_to(picked: &Path) -> Result<(), String> {
    let (spec, to) = (product(), home_in(picked));
    let from = home().ok_or(t!("move.portable"))?;
    if same_path(&to, &from) {
        return Err(t!("move.here").into());
    }
    if to.starts_with(&from) || from.starts_with(&to) {
        return Err(t!("move.inside").into());
    }
    let place = InstallLocation::resolve(&spec, Some(&to)).map_err(|e| {
        log!("不能装在这里：{e}");
        t!("move.unusable").to_owned()
    })?;
    let root = place.root();
    let program = root.join(PROGRAM);
    if program.exists() {
        return Err(t!("move.occupied").into());
    }
    let put = || -> Result<(), String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        fs::create_dir_all(root).and_then(|()| fs::copy(me, &program)).map_err(|e| e.to_string())?;
        receipt::write_receipt(&spec, root)
    };
    put().map_err(|e| {
        log!("放不进去：{e}");
        leave(root);
        t!("move.readonly").to_owned()
    })?;
    let settled = win_install::register(&spec, root, false).and_then(|()| {
        update::start_after_me(&program, &["--open", "--from", &from.to_string_lossy()]).map(drop).map_err(|e| e.to_string())
    });
    settled.map_err(|e| {
        log!("没搬成：{e}");
        if let Err(e) = win_install::register(&spec, &from, false) {
            log!("没登记回去：{e}");
        }
        leave(root);
        t!("move.failed").to_owned()
    })
}

/// 刚从 `old` 搬过来：把任务栏上固定的图标指到新的位置，删掉旧的那份。
pub fn settle_from(old: &Path) {
    let (spec, Some(root)) = (product(), home()) else { return };
    // 只认自己装过的文件夹，而且真的已经不用了。
    if !receipt::has_receipt(&spec, old) || same_path(old, &root) {
        return;
    }
    let before = old.join(PROGRAM);
    repin(&before, &root);
    path::remove(old);
    path::add(&root);
    // 旧的那个刚退出，文件可能还被占着一小会儿。
    for _ in 0..20 {
        leave(old);
        if !before.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// 任务栏上固定的图标，从旧的程序指到 `root` 里这一个。
pub fn repin(before: &Path, root: &Path) {
    let (spec, now) = (product(), root.join(PROGRAM));
    for link in folders::taskbar_pins().and_then(|pins| fs::read_dir(pins).ok()).into_iter().flatten().flatten() {
        let link = link.path();
        if shortcut::target_of(&link).is_some_and(|target| same_path(&target, before)) {
            let clsid = spec.toast_activator();
            if let Err(e) = shortcut::create(&link, &now, brand::ID, Some(&clsid), brand::NAME, root) {
                log!("任务栏上的图标没改好：{e}");
            }
        }
    }
}

/// 只删自己放进去的那几个文件。里面还有别的东西的话，文件夹留着。
fn leave(root: &Path) {
    for ours in [PROGRAM, FRESH, update::REPLACED, receipt::RECEIPT] {
        let _ = fs::remove_file(root.join(ours));
    }
    let _ = fs::remove_dir(root);
}

fn tell(words: &str, style: MESSAGEBOX_STYLE) {
    let (words, title) = (HSTRING::from(words), HSTRING::from(brand::NAME));
    // SAFETY: 两个字符串都活到调用结束。
    unsafe { MessageBoxW(None, &words, &title, MB_OK | MB_SETFOREGROUND | style) };
}

/// 等上一个朱批退出。
pub fn wait_for(pid: &str) {
    for _ in 0..200 {
        if gone(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 这个进程退出了没有。不是数字的，当它早就退出了。
pub fn gone(pid: &str) -> bool {
    pid.parse().map_or(true, win_install::process_gone)
}

/// 这台电脑上装过没有，不管现在运行的是不是那一份。
pub fn installed() -> bool {
    win_install::installed_root(&product()).is_some()
}

/// 装在哪个文件夹。直接运行的、没装过的，是 `None`。
pub fn home() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let root = me.parent()?;
    matches!(win_install::settle_identity(&product(), root), win_install::Identity::Installed).then(|| root.to_owned())
}

/// 装好的才能发系统通知。顺便把“已安装的应用”里的版本号改对，自动更新后它还是旧的。
pub fn settle_in(on_click: impl Fn() + Send + Sync + 'static) {
    let Some(root) = home() else { return };
    if let Err(e) = win_install::refresh(&product(), &root) {
        log!("版本号没登记上：{e}");
    }
    match rune_notify::adopt(&Identity::new(brand::ID, brand::NAME)) {
        Ok(()) => rune_notify::on_click(move |_| on_click()),
        Err(e) => log!("发不了系统通知：{e}"),
    }
}

/// 发一条系统通知。没装过的（直接双击解压出来的程序）发不了。
pub fn notify(title: &str, more: &str) -> bool {
    let can = rune_notify::available();
    if can {
        rune_notify::post(&Notification::new("update", title).body(more));
    }
    can
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Option<(bool, Option<PathBuf>)> {
        asked(line.split(' ').filter(|word| !word.is_empty()).map(str::to_owned))
    }

    #[test]
    fn only_known_words_mean_install() {
        assert_eq!(words(""), Some((false, None)));
        assert_eq!(words("--quiet --to D:\\Apps"), Some((true, Some("D:\\Apps".into()))));
        // 更新前让新版报版本号，不是来安装的。
        assert_eq!(words("--version"), None);
        assert_eq!(words("--to"), None);
    }

    #[test]
    fn it_gets_a_folder_of_its_own() {
        let work = std::env::temp_dir().join(format!("jupen-home-{}", std::process::id()));
        fs::create_dir_all(&work).unwrap();
        assert_eq!(home_in(&work), work.join(brand::FOLDER), "空的也另建一个，以后用户可能往里放东西");
        assert_eq!(home_in(&work.join(brand::FOLDER)), work.join(brand::FOLDER), "已经选到自己的那个，就不再套一层");
        fs::write(work.join("别人的.txt"), "").unwrap();
        assert_eq!(home_in(&work), work.join(brand::FOLDER));
        assert_eq!(home_in(Path::new("Q:\\")), Path::new("Q:\\").join(brand::FOLDER), "不铺在盘的根上");
        // 搬走时只删自己的，别人的东西和文件夹都留着。
        fs::write(work.join(PROGRAM), "").unwrap();
        leave(&work);
        assert!(!work.join(PROGRAM).exists() && work.join("别人的.txt").exists());
        fs::remove_dir_all(&work).unwrap();
    }
}
