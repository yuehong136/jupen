//! 以前叫 Zhupi，只在内部用过。装过的人换上新版，设置、记住的说法、密钥和开机启动都接过来，旧的卸掉。
//!
//! 旧版会自动更新：它把新版放在旧的位置、用旧的名字启动。这时先把自己装到新的位置，再从那里接手。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune::login_item;
use rune_update::win_install::{self, ProductSpec, location::InstallLocation, receipt, scheme::same_path};

use crate::{brand, install, settings, setup, vault};

const ID: &str = if brand::TRIAL { "app.zhupi.trial" } else { "app.zhupi" };
const NAME: &str = if brand::TRIAL { "朱批试验版" } else { "朱批" };
const FOLDER: &str = if brand::TRIAL { "Zhupi Trial" } else { "Zhupi" };
const PROGRAM: &str = "zhupi.exe";

fn product() -> ProductSpec {
    ProductSpec::new(NAME, ID, PROGRAM, brand::VERSION)
        .with_folder(FOLDER)
        .with_app_artifact("zhupi", "zhupi")
        .with_publisher("朱批")
        .with_scheme("")
}

fn root() -> Option<PathBuf> {
    win_install::installed_root(&product())
}

/// 是旧版自动更新换上来的：还在旧的位置，用着旧的名字。
pub fn in_its_place() -> bool {
    let here = std::env::current_exe().ok().and_then(|me| me.parent().map(Path::to_owned));
    root().zip(here).is_some_and(|(root, here)| same_path(&root, &here))
}

/// 只有装过旧版的电脑才有事做，只做一次。哪一步没成都不丢东西，下次启动接着来。
pub fn take_over(id: &str) {
    let Some(root) = root() else { return };
    let spec = product();
    // 先请它退出，免得一边搬一边写，快捷键也才让得出来。
    if !InstallLocation::resolve(&spec, None).is_ok_and(|place| install::close(&place)) {
        return log!("旧版没退出来，下次再接手");
    }
    if let (Some(new), Some(old)) = (setup::folder(), setup::folder().map(|new| new.with_file_name(FOLDER)))
        && old.is_dir()
        && !new.exists()
        && let Err(e) = fs::rename(&old, &new)
    {
        return log!("设置没搬过来：{e}");
    }
    if !vault::adopt(ID) {
        return;
    }
    let (before, now) = (settings::login(ID).display_name(NAME), settings::login(id));
    if login_item::status_with(&before).is_enabled()
        && let Err(e) = login_item::set_enabled_with(true, &now).and_then(|_| login_item::set_enabled_with(false, &before))
    {
        log!("开机启动没接过来：{e}");
    }
    if let Some(home) = install::home() {
        install::repin(&root.join(PROGRAM), &home);
    }
    win_install::unregister(&spec, &root);
    // 刚退出的程序，文件可能还被占着一小会儿。
    for _ in 0..20 {
        for ours in [PROGRAM, "zhupi.new.exe", "zhupi.replaced.exe", receipt::RECEIPT] {
            let _ = fs::remove_file(root.join(ours));
        }
        if !root.join(PROGRAM).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // 空了才删得掉，里面有别的东西就留着。
    let _ = fs::remove_dir(&root);
    if let Some(data) = std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join(FOLDER)) {
        for left in fs::read_dir(data.join("update")).into_iter().flatten().flatten() {
            let name = left.file_name().to_string_lossy().into_owned();
            if name == "ready.json" || name.starts_with("zhupi-") {
                let _ = fs::remove_file(left.path());
            }
        }
        let _ = fs::remove_dir(data.join("update"));
        let _ = fs::remove_dir(data);
    }
}
