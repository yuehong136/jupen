//! 托盘图标：左键打开设置，右键可以暂停和退出。有新版时，最上面多一行。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use rune::{Tray, TrayError, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::{setup, update};

/// 图标跟着程序走，程序在它就在。后一项是图标的名字，自动测试用别的名字，不会点错。
static TRAY: OnceLock<(Mutex<Tray>, &str)> = OnceLock::new();
static PAUSED: AtomicBool = AtomicBool::new(false);
/// 有没有上一句英文。
static LAST: AtomicBool = AtomicBool::new(false);
/// 备好了的新版。
static FRESH: Mutex<Option<String>> = Mutex::new(None);
/// 刚才在用的软件叫什么，和里面有没有打开边打边译。
static NEAR: Mutex<Option<(String, bool)>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Settings,
    Pause,
    /// 刚才在用的那个软件里，打开或关掉边打边译。
    Live,
    /// 把上一句英文放回剪贴板。
    Last,
    Update,
    Look,
    Quit,
}

pub fn start(id: &str, name: &'static str, pick: impl Fn(Pick) + Send + Sync + 'static) -> Result<(), TrayError> {
    // 单色图，系统会按任务栏的深浅自动上色。
    // Mac 的菜单栏图标四周要留白，不然比旁边的都大一圈。
    #[cfg(target_os = "macos")]
    let nib = include_bytes!("../assets/nib-mac.png");
    #[cfg(not(target_os = "macos"))]
    let nib = include_bytes!("../assets/nib.png");
    let icon = TrayIcon::from_png(nib)?.template(true);
    // Mac 上点图标就该出菜单，别的系统上左键是打开。
    let spec = TraySpec::new(id, name, icon).tooltip(tooltip(name)).menu(menu()).menu_on_primary_click(cfg!(target_os = "macos"));
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => pick(Pick::Settings),
        TrayEvent::Menu(id) => match id.as_str() {
            "settings" => pick(Pick::Settings),
            "pause" => pick(Pick::Pause),
            "live" => pick(Pick::Live),
            "last" => pick(Pick::Last),
            "update" => pick(Pick::Update),
            "look" => pick(Pick::Look),
            "quit" => pick(Pick::Quit),
            _ => {}
        },
        _ => {}
    })?;
    let _ = TRAY.set((Mutex::new(tray), name));
    // 刚才放图标的工夫，快捷键可能换了。
    refresh();
    Ok(())
}

pub fn pause(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed);
    refresh();
}

/// 写出过英文了，不小心关掉也找得回来。
pub fn written() {
    if !LAST.swap(true, Ordering::Relaxed) {
        refresh();
    }
}

/// 用户换了软件，或者在里面开关了边打边译。
pub fn near(app: Option<(String, bool)>) {
    let Ok(mut near) = NEAR.lock() else { return };
    if *near != app {
        *near = app;
        drop(near);
        refresh();
    }
}

pub fn paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

/// 有新版可以换。
pub fn offer(version: &str) {
    if let Ok(mut fresh) = FRESH.lock() {
        *fresh = Some(version.to_owned());
    }
    refresh();
}

/// 暂停了、换了快捷键、有了新版，图标上的字都跟着变。
pub fn refresh() {
    if let Some((tray, name)) = TRAY.get()
        && let Ok(tray) = tray.lock()
    {
        tray.set_menu(menu());
        tray.set_tooltip(tooltip(name));
    }
}

fn fresh() -> Option<String> {
    FRESH.lock().ok()?.clone()
}

fn tooltip(name: &str) -> String {
    let doing = if PAUSED.load(Ordering::Relaxed) { t!("tray.paused").into() } else { t!("tray.how", key = setup::now().hotkey) };
    let fresh = fresh().map(|version| t!("tray.fresh", version = version, state = update::state())).unwrap_or_default();
    format!("{name}：{doing}{fresh}")
}

fn menu() -> Vec<TrayItem> {
    let action = |id: &str, label: String| TrayItem::Action { id: id.into(), label, enabled: true };
    let update = fresh().map(|version| action("update", t!("tray.update", act = update::act(), version = version)));
    let look = (update.is_none() && update::wanted()).then(|| action("look", t!("update.look").into()));
    let paused = PAUSED.load(Ordering::Relaxed);
    let pause = t!("tray.pause", key = setup::now().hotkey);
    let pause = TrayItem::Check { id: "pause".into(), label: pause, enabled: true, checked: paused };
    let near = NEAR.lock().ok().and_then(|near| near.clone());
    let live =
        near.map(|(title, on)| TrayItem::Check { id: "live".into(), label: t!("live.in", title = title), enabled: true, checked: on });
    let last = LAST.load(Ordering::Relaxed).then(|| action("last", t!("tray.last").into()));
    let top = update
        .into_iter()
        .chain([action("settings", t!("tray.settings").into())])
        .chain(last)
        .chain(live)
        .chain([pause, TrayItem::Separator]);
    top.chain(look).chain([action("quit", t!("tray.quit").into())]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_comes_first() {
        let first = || match menu().into_iter().next() {
            Some(TrayItem::Action { id, label, .. }) => (id, label),
            _ => panic!("第一行不是能点的"),
        };
        assert_eq!(first().0, "settings");
        offer("0.2.0");
        assert_eq!(first(), ("update".into(), format!("{}新版 0.2.0", update::act())));
        assert!(tooltip("朱批").ends_with(&format!("新版 0.2.0 {}", update::state())));
        FRESH.lock().unwrap().take();
    }
}
