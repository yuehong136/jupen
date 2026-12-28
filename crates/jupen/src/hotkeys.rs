//! 全局快捷键。纸条不抢键盘焦点，所以 Enter、Esc 和数字键靠系统登记，只在纸条开着时占用。
//!
//! 都用系统公开的登记办法，不装键盘钩子：别的按键我们看不到，也不想看到。

use std::time::Duration;

use crate::combo::Combo;
use crate::slip::Press;

#[cfg(not(windows))]
#[path = "hotkeys/other.rs"]
mod system;
#[cfg(windows)]
#[path = "hotkeys/win.rs"]
mod system;

pub use system::Hotkeys;

/// 按住这么久才算要说话。平常按一下不到 0.2 秒。
const HOLD: Duration = Duration::from_millis(280);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// 快捷键按下了。
    Summon,
    /// 点了一下就松开了。
    Tapped,
    /// 按住没松，是要说话。
    Held,
    /// 说话时松开了。
    Released,
    Press(Press),
    /// 用户切到了别的窗口。
    Moved,
    /// 想占 `wanted`，现在占着的是 `got`。
    Bound {
        wanted: Combo,
        got: Option<Combo>,
    },
}

/// 现在占用哪些键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// 只有打开纸条的那个。
    Nothing,
    /// 只有 Esc。看着对方的话打字回复时，Enter 还是原来软件的。
    Escape,
    /// Tab 和 Esc。边打边译时用户还在打字，Enter 和数字键都是原来软件的。
    Live,
    /// Enter、Shift Enter、Esc 和 Tab，加上前几个数字键。`offer`：正在问要不要记住，0 也占着。
    Slip { guesses: usize, offer: bool },
}
