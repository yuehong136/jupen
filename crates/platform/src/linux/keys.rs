//! 模拟按键。X11 上用 XTEST，Wayland 上走系统授权的门户。

use std::thread;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, KeyButMask, Keycode};
use x11rb::protocol::xtest::ConnectionExt as _;

use crate::system::portal;
use crate::system::x::{X, on_wayland};

/// 键的名字在 X 和门户里是同一套编号。
pub const CONTROL: u32 = 0xffe3;
pub const SHIFT: u32 = 0xffe1;
const TAB: u32 = 0xff09;
const INSERT: u32 = 0xff63;

/// 两次按键事件之间隔这么久，有的软件太快会漏掉。
const GAP: Duration = Duration::from_millis(8);
/// Wayland 上问不出用户松开快捷键没有，只能等这么久。
const LET_GO: Duration = Duration::from_millis(250);

/// 按住前面几个，按一下最后一个，再倒着松开。
fn chord(keys: &[u32]) -> bool {
    if on_wayland() {
        return portal::chord(keys);
    }
    let press = || {
        let x = X::shared()?;
        // 先都找好再按，免得按到一半，Ctrl 一直按着。
        let codes: Vec<Keycode> = keys.iter().map(|key| x.keycode(*key)).collect::<Option<_>>()?;
        let down = codes.iter().map(|code| (KEY_PRESS_EVENT, *code));
        let up = codes.iter().rev().map(|code| (KEY_RELEASE_EVENT, *code));
        for (index, (kind, code)) in down.chain(up).enumerate() {
            if index > 0 {
                thread::sleep(GAP);
            }
            x.conn.xtest_fake_input(kind, code, x11rb::CURRENT_TIME, x.root, 0, 0, 0).ok()?.check().ok()?;
        }
        x.conn.flush().ok()
    };
    press().is_some()
}

impl X {
    /// 这个键在用户的键盘布局上是哪一个。只看不按 Shift 就打得出来的。
    fn keycode(&self, key: u32) -> Option<Keycode> {
        let (first, last) = (self.conn.setup().min_keycode, self.conn.setup().max_keycode);
        let map = self.conn.get_keyboard_mapping(first, last - first + 1).ok()?.reply().ok()?;
        let each = usize::from(map.keysyms_per_keycode);
        let place = |column: usize| map.keysyms.chunks(each).position(|keys| keys.get(column) == Some(&key));
        // 一个键有好几层：第 0 层是现在的布局，第 2 层是备用的那套，比如俄文键盘上的英文字母。
        let at = place(0).or_else(|| place(2))?;
        first.checked_add(u8::try_from(at).ok()?)
    }

    fn held(&self) -> KeyButMask {
        self.conn.query_pointer(self.root).ok().and_then(|asked| asked.reply().ok()).map_or(KeyButMask::default(), |said| said.mask)
    }
}

pub fn copy() -> bool {
    chord(&[CONTROL, u32::from(b'c')])
}

pub fn paste() -> bool {
    chord(&[CONTROL, u32::from(b'v')])
}

/// 终端里 Ctrl V 是别的意思。
pub fn paste_in_terminal() -> bool {
    chord(&[CONTROL, SHIFT, u32::from(b'v')])
}

/// 老式终端的粘贴键。
pub fn paste_the_old_way() -> bool {
    chord(&[SHIFT, INSERT])
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let began = Instant::now();
    while !done() {
        if began.elapsed() >= limit {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// 桌面是不是只把按键交给有焦点的窗口。是的话，纸条要自己拿着焦点，占不了别的软件里的 Enter 和数字键。
pub fn only_to_focus() -> bool {
    on_wayland()
}

/// 等用户松开 Tab。不等的话，和我们按下的键会凑成别的组合。
pub fn wait_tab_up(limit: Duration) {
    let Some((x, tab)) = X::shared().filter(|_| !on_wayland()).and_then(|x| Some((x, usize::from(x.keycode(TAB)?)))) else { return };
    wait_until(limit, || {
        let down = x.conn.query_keymap().ok().and_then(|asked| asked.reply().ok());
        down.is_none_or(|down| down.keys[tab / 8] & (1 << (tab % 8)) == 0)
    });
}

/// 用户正按着 Ctrl，多半是在自己复制或粘贴。
pub fn control_is_down() -> bool {
    X::shared().is_some_and(|x| x.held().contains(KeyButMask::CONTROL))
}

/// 等用户松开快捷键。超时返回 `false`。
pub fn wait_released(limit: Duration) -> bool {
    if on_wayland() {
        thread::sleep(LET_GO.min(limit));
        return true;
    }
    // Alt 和 Win 在 X 里叫 Mod1 和 Mod4。
    let conflicting = u16::from(KeyButMask::SHIFT | KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::MOD4);
    wait_until(limit, || X::shared().is_none_or(|x| u16::from(x.held()) & conflicting == 0))
}

/// 只有 Windows 上单按 Alt 会打开菜单。
pub fn keep_menu_closed() {}

pub use super::ime::{switch_back, write_chinese};

/// 只有 Windows 拦着不让程序自己把窗口切到前面。
pub fn earn_focus() -> bool {
    true
}
