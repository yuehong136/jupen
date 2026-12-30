//! 卸载。先问一句：密钥和记住的说法要不要一起删。从“已安装的应用”和设置里点，都是这个窗口。
//!
//! 选好以后，用 `--uninstall --quiet` 再启动自己一次，由它来删；`--purge` 是连东西一起删。

use std::fs;
use std::process::{Command, Stdio};

use rune::{
    AppHandle, AppSpec, Cx, El, Key, KeyEvent, RunOptions, Titlebar, Tx, WindowOptions, WindowSpec, col, el, icon, login_item, row, text,
};
use rune_update::win_install::location::InstallLocation;

use crate::ear::here;
use crate::settings::{self, FINE, SENTENCE, TITLEBAR};
use crate::view::{NIB, ink_of};
use crate::{brand, install, path, setup, update, vault};

pub const SIZE: (f32, f32) = (480.0, 372.0);

/// 用户还没决定。
pub struct Leaving {
    me: Option<AppHandle<Leaving>>,
    going: bool,
    wrong: bool,
}

/// 从别处点了“卸载”：另开一个自己来问。
pub fn ask_apart() {
    let started = std::env::current_exe().and_then(|me| Command::new(me).arg("--uninstall").spawn());
    if let Err(e) = started {
        log!("卸载的窗口打不开：{e}");
    }
}

/// 打开窗口问，不会回来。
pub fn ask() -> ! {
    rune::set_app_icon_resource(1);
    rune::run_windows_with(RunOptions::default(), |_| vec![window("leave")]);
    std::process::exit(0)
}

pub fn window(id: &'static str) -> WindowSpec<Leaving> {
    let app = AppSpec { on_key: Some(key), ..AppSpec::without_init(brand::name(), SIZE, view) }
        .with_state(Leaving { me: None, going: false, wrong: false })
        .window_options(WindowOptions::default().resizable(false))
        .titlebar(Titlebar::new(TITLEBAR))
        .centered();
    let me = app.handle();
    app.handle().update(move |s, _| s.me = Some(me));
    WindowSpec::from_app(id, app)
}

impl Leaving {
    fn go(&mut self, purge: bool) {
        self.going = true;
        let Some(me) = self.me.clone() else { return };
        std::thread::spawn(move || {
            let program = std::env::current_exe();
            let mut words = vec!["--uninstall", "--quiet"];
            words.extend(purge.then_some("--purge"));
            let begun = program.and_then(|program| {
                Command::new(program).args(words).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
            });
            match begun {
                Ok(_) => me.quit(),
                Err(e) => {
                    log!("没卸成：{e}");
                    me.update(|s, _| (s.going, s.wrong) = (false, true));
                }
            }
        });
    }
}

fn key(_: &mut Leaving, event: &KeyEvent, tx: &mut Tx) -> bool {
    let esc = event.key == Key::Escape;
    if esc {
        tx.close_window();
    }
    esc
}

pub fn view(s: &Leaving, cx: &mut Cx<Leaving>) -> El {
    let ink = ink_of(cx);
    cx.press_on_return();
    let say = |words: &'static str| text(words).font(FINE).color(ink.mute);
    // 两种走法各说清后果。留着的在前：选错了还能重来。
    let way = |key: &'static str, name: &'static str, means: &'static str, purge: bool| {
        col()
            .key(key)
            .hit()
            .role("button")
            .label(name)
            .focusable(true)
            .focus_ring(2.0, 2.0, ink.text)
            .w_full()
            .px(18.0)
            .py(12.0)
            .radius(10.0)
            .fill(ink.paper)
            .hover_fill(ink.line.alpha(0.45))
            .border(1.0, ink.line)
            .on_press(move |s: &mut Leaving| s.go(purge))
            .child(text(name).font(rune::TextStyle { line_height: 24.0, ..rune::TextStyle::new(15.0, 500.0) }).color(ink.text))
            .child(say(means))
    };
    let body = if s.going {
        col().w_full().child(text(t!("leave.doing")).font(SENTENCE).color(ink.text).role("status")).child(say(t!("leave.wait")))
    } else {
        col()
            .w_full()
            .gap(12.0)
            .child(col().w_full().child(text(t!("leave.ask")).font(SENTENCE).color(ink.text)).child(say(if s.wrong {
                t!("leave.again")
            } else {
                t!("leave.what")
            })))
            .child(way("keep", t!("leave.keep"), t!("leave.keep_what"), false))
            .child(way("purge", t!("leave.purge"), t!("leave.purge_what"), true))
            .child(
                row().w_full().justify_end().child(
                    el().key("stay")
                        .hit()
                        .role("button")
                        .focusable(true)
                        .focus_ring(2.0, 0.0, ink.text)
                        .px(12.0)
                        .py(6.0)
                        .radius(8.0)
                        .hover_fill(ink.line.alpha(0.45))
                        .on_press(|_: &mut Leaving, tx: &mut Tx| tx.close_window())
                        .child(text(t!("leave.stay")).font(FINE).color(ink.text)),
                ),
            )
    };
    col()
        .w_full()
        .h_full()
        .fill(ink.desk)
        .child(
            row()
                .key("titlebar")
                .w_full()
                .h(TITLEBAR)
                .pl(16.0)
                .gap(8.0)
                .items_center()
                .window_drag()
                .child(icon(&NIB, 16.0).color(ink.text))
                .child(say(brand::name())),
        )
        .child(col().w_full().px(32.0).pt(8.0).child(body))
}

/// 删程序之前先收拾：请正在用的退出，撤掉开机启动，删掉下载了一半的新版。`purge`：密钥、设置和记住的说法也删。
pub fn clear_up(purge: bool) {
    if !install::installed() {
        return;
    }
    // 先关掉它，免得一边删它一边写。
    if let Ok(place) = InstallLocation::resolve(&install::product(), None) {
        install::close(&place);
    }
    if let Err(e) = login_item::set_enabled_with(false, &settings::login(brand::ID)) {
        log!("开机启动没撤掉：{e}");
    }
    if let Some(home) = install::home() {
        path::remove(&home);
    }
    update::clear_up();
    // 听写的模型有 850 MB，留着设置也不留它。
    here::remove();
    if purge {
        vault::forget_all();
        if let Some(folder) = setup::folder() {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime};

    use super::*;

    #[test]
    fn it_asks_before_leaving() {
        let mut runtime =
            Runtime::new(Leaving { me: None, going: false, wrong: false }, view, SIZE, Env { system_dark: false, scale: 2.0 });
        runtime.frame(0.0);
        let ((_, keep), (_, purge)) = (runtime.find("keep").unwrap(), runtime.find("purge").unwrap());
        assert!(keep < purge && runtime.find("stay").is_some(), "能反悔的在前");
        let (x, y) = runtime.find("purge").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
        assert!(runtime.state.going && runtime.find("purge").is_none(), "只点得了一次");
    }
}
