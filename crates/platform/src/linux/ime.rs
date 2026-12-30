//! fcitx5 给每个输入框各记一份中英文，新来的都停在英文，原来的窗口正在打中文也一样。
//! 空白纸条是用来写中文的，所以露面时替用户切过去，收起前切回来。

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rune_dbus::{Connection, DecodeBody};

const FCITX: &str = "org.fcitx.Fcitx5";
const PATIENCE: Duration = Duration::from_millis(200);
/// 纸条拿到键盘，最多等这么久。开机后的第一张要先备好画笔，没有显卡的机器上要两三秒。
const COMING: Duration = Duration::from_secs(5);
/// `State` 回答的：停在英文，和正在打中文。
const ENGLISH: i32 = 1;
const CHINESE: i32 = 2;

struct Slip {
    /// 第几次打开。收起也算一次，还在等的就不等了。
    turn: u64,
    /// 替哪个输入框切到了中文。
    switched: Option<String>,
}

static SLIP: Mutex<Slip> = Mutex::new(Slip { turn: 0, switched: None });

fn slip() -> MutexGuard<'static, Slip> {
    SLIP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 没开 fcitx5 就不问：直接叫它，系统会把它启动起来。
fn fcitx() -> Option<Connection> {
    let bus = Connection::session_timeout(PATIENCE).ok()?;
    bus.name_has_owner(FCITX, PATIENCE).ok()?.then_some(bus)
}

fn ask<Reply: DecodeBody>(bus: &Connection, what: &str) -> Option<Reply> {
    bus.call(Some(FCITX), "/controller", Some("org.fcitx.Fcitx.Controller1"), what, &(), PATIENCE).ok()
}

/// 键盘在哪个输入框里。
fn focused(bus: &Connection) -> Option<String> {
    in_focus(&ask::<String>(bus, "DebugInfo")?)
}

/// 每个输入框一行，像这样：`IC [3f…] program:kate frontend:dbus cap:72 focus:1`。
fn in_focus(all: &str) -> Option<String> {
    let line = all.lines().find(|line| line.trim_end().ends_with("focus:1"))?;
    Some(line.split_once('[')?.1.split_once(']')?.0.to_owned())
}

/// 纸条露面之前叫。要等键盘真的到了纸条里才切，早了切的是原来的窗口。
pub fn write_chinese() {
    let Some(bus) = fcitx() else { return };
    let before = focused(&bus);
    let turn = {
        let mut slip = slip();
        slip.turn += 1;
        slip.turn
    };
    thread::spawn(move || {
        let began = Instant::now();
        while began.elapsed() < COMING {
            let now = focused(&bus);
            if now.is_some() && now != before {
                let mut slip = slip();
                if slip.turn == turn && ask(&bus, "State") == Some(ENGLISH) && ask::<()>(&bus, "Activate").is_some() {
                    slip.switched = now;
                }
                return;
            }
            if slip().turn != turn {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    });
}

/// 纸条收起之前叫。有人让所有窗口共用一份中英文，不切回来，原来的窗口也跟着变了。
pub fn switch_back() {
    let ours = {
        let mut slip = slip();
        slip.turn += 1;
        slip.switched.take()
    };
    // 键盘已经去了别处，或者用户自己切过，就不动。
    if let Some(ours) = ours
        && let Some(bus) = fcitx()
        && focused(&bus) == Some(ours)
        && ask(&bus, "State") == Some(CHINESE)
    {
        let _: Option<()> = ask(&bus, "Deactivate");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_with_the_keyboard_is_the_one_marked_so() {
        let all = "Group [x11::0] has 2 InputContext(s)\n  IC [aa01] program:kate frontend:dbus cap:72 focus:0\n  IC [bb02] program:jupen frontend:xim cap:0 focus:1\nInput Context without group\n";
        assert_eq!(in_focus(all).as_deref(), Some("bb02"));
        assert_eq!(in_focus("Group [x11::0] has 0 InputContext(s)\n"), None);
    }
}
