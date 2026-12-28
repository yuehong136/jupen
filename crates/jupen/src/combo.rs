//! 用户自己定的快捷键。写成“Alt E”这样，存文件和给人看是同一种写法。

use std::fmt;
use std::str::FromStr;

use rune::{Key, KeyEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows 的虚拟键码。字母和数字就是它们的 ASCII 码。
    pub key: u16,
}

const SPACE: u16 = 0x20;
/// F1 的前一个。
const F0: u16 = 0x6F;
/// 三个修饰键在键盘上印的是什么。Mac 上写成“⌥E”，中间不空格。
const CTRL: &str = if cfg!(target_os = "macos") { "⌃" } else { "Ctrl " };
const ALT: &str = if cfg!(target_os = "macos") { "⌥" } else { "Alt " };
const SHIFT: &str = if cfg!(target_os = "macos") { "⇧" } else { "Shift " };

impl Combo {
    pub const ALT_E: Self = Self { ctrl: false, alt: true, shift: false, key: b'E' as u16 };

    /// 用户在设置里按下的。不能用的说明为什么。
    pub fn pressed(event: &KeyEvent) -> Result<Self, &'static str> {
        let letter = |c: char| match c.to_ascii_uppercase() {
            ' ' => Some(SPACE),
            c if c.is_ascii_alphanumeric() => Some(c as u16),
            _ => None,
        };
        let key = match &event.key {
            Key::Text(text) => text.chars().next().and_then(letter),
            Key::Command(c) => letter(*c),
            Key::Function(n) => Some(F0 + u16::from(*n)),
            _ => None,
        };
        let mods = event.mods;
        let key = key.ok_or(t!("combo.need_key"))?;
        // 在 Windows 和 Linux 上，Rune 把 Ctrl 也算作 `cmd`。Mac 上这是两个键。
        if cfg!(target_os = "macos") && mods.cmd {
            return Err(t!("combo.command"));
        }
        Self { ctrl: mods.ctrl || mods.cmd, alt: mods.alt, shift: mods.shift, key }.check()
    }

    /// 交给 Rune 登记的写法。
    #[cfg(not(windows))]
    pub fn shortcut(self) -> Option<rune::Shortcut> {
        let mut words = String::new();
        for (on, name) in [(self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+")] {
            words.push_str(if on { name } else { "" });
        }
        words += &match self.key {
            SPACE => "space".into(),
            key if key > F0 => format!("f{}", key - F0),
            key => char::from(key as u8).to_ascii_lowercase().to_string(),
        };
        words.parse().ok()
    }

    /// 挤进一个数里，好交给快捷键线程。
    #[cfg(windows)]
    pub fn pack(self) -> usize {
        usize::from(self.key) | usize::from(self.ctrl) << 16 | usize::from(self.alt) << 17 | usize::from(self.shift) << 18
    }

    #[cfg(windows)]
    pub fn unpack(packed: usize) -> Self {
        let on = |bit: usize| packed >> bit & 1 == 1;
        Self { ctrl: on(16), alt: on(17), shift: on(18), key: packed as u16 }
    }

    /// 全局占用的键，别的软件就收不到了，所以常用的不让占。
    fn check(self) -> Result<Self, &'static str> {
        let function = self.key > F0;
        match (self.ctrl, self.alt, self.shift) {
            (false, false, _) if !function => Err(t!("combo.need_alt")),
            (true, false, false) if !function => Err(t!("combo.ctrl")),
            (false, true, false) if !cfg!(target_os = "macos") && (self.key == SPACE || self.key == F0 + 4) => Err(t!("combo.taken")),
            _ => Ok(self),
        }
    }
}

impl Combo {
    /// 存进文件的写法，不随界面语言变。
    pub fn stored(self) -> String {
        self.to_string().replace(t!("key.space"), "Space")
    }
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (_, name) in [(self.ctrl, CTRL), (self.alt, ALT), (self.shift, SHIFT)].into_iter().filter(|(on, _)| *on) {
            f.write_str(name)?;
        }
        match self.key {
            SPACE => f.write_str(t!("key.space")),
            key if key > F0 => write!(f, "F{}", key - F0),
            key => write!(f, "{}", char::from(key as u8)),
        }
    }
}

impl FromStr for Combo {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut combo = Self { ctrl: false, alt: false, shift: false, key: 0 };
        let text = text.replace('⌃', "ctrl ").replace('⌥', "alt ").replace('⇧', "shift ");
        for part in text.split_whitespace() {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => combo.ctrl = true,
                "alt" => combo.alt = true,
                "shift" => combo.shift = true,
                "空格" | "space" => combo.key = SPACE,
                key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => {
                    combo.key = key.to_ascii_uppercase().as_bytes()[0].into()
                }
                key => match key.strip_prefix('f').and_then(|n| n.parse().ok()) {
                    Some(n @ 1..=24) => combo.key = F0 + n,
                    _ => return Err(t!("combo.unreadable")),
                },
            }
        }
        if combo.key == 0 { Err(t!("combo.unreadable")) } else { combo.check() }
    }
}

#[cfg(test)]
mod tests {
    use rune::Mods;

    use super::*;

    #[test]
    fn it_reads_back_what_it_writes() {
        let names = ["Alt E", "Ctrl Shift 空格", "Ctrl Alt Shift 7", "F9", "Shift F12"];
        for (name, on_mac) in names.into_iter().zip(["⌥E", "⌃⇧空格", "⌃⌥⇧7", "F9", "⇧F12"]) {
            let combo = name.parse::<Combo>().unwrap();
            assert_eq!(combo.to_string(), if cfg!(target_os = "macos") { on_mac } else { name });
            assert_eq!(on_mac.parse(), Ok(combo), "两种写法都认");
            #[cfg(windows)]
            assert_eq!(Combo::unpack(combo.pack()), combo);
        }
        assert_eq!("Alt E".parse(), Ok(Combo::ALT_E));
        let taken: &[&str] = if cfg!(target_os = "macos") { &[] } else { &["Alt F4", "Alt 空格"] };
        for bad in ["", "Alt", "E", "Shift E", "Ctrl C", "Alt 中", "F99"].iter().chain(taken) {
            assert!(bad.parse::<Combo>().is_err(), "{bad} 不该收");
        }
    }

    #[test]
    fn what_is_pressed_is_what_is_kept() {
        // 在 Mac 上 Ctrl 和 ⌘ 是两个键，在别处 Rune 把它们算成一个。
        let cmd = |ctrl| ctrl && !cfg!(target_os = "macos");
        let press =
            |key, ctrl, alt, shift| Combo::pressed(&KeyEvent { key, mods: Mods { ctrl, cmd: cmd(ctrl), alt, shift, ..Mods::default() } });
        assert_eq!(press(Key::Text("e".into()), false, true, false), Ok(Combo::ALT_E));
        assert_eq!(press(Key::Command('w'), true, false, true), "Ctrl Shift W".parse());
        assert_eq!(press(Key::Function(9), false, false, false).unwrap().to_string(), "F9");
        assert!(press(Key::Command('c'), true, false, false).is_err());
        assert!(press(Key::Left, false, true, false).is_err());
    }
}
