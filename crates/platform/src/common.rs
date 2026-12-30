//! 三个系统说法一样的部分：看到了什么、剪贴板怎么收尾、文字在哪。各系统的模块把自己用得上的再公开出去。

use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Normal,
    /// 选中的是屏幕上的输出，不是能改的文字；粘贴只会插到光标处，换行可能被当成执行。
    Terminal,
    /// 剪贴板要转手到另一台电脑，慢，而且来读的不是窗口所在的进程。
    RemoteDesktop,
    /// 权限比我们高，模拟按键会被系统悄悄丢掉。
    Elevated,
    /// 桌面、任务栏：没有地方可以粘贴。
    Shell,
    /// 我们自己的窗口。
    Own,
}

/// 从辅助功能接口看到的焦点位置。
#[derive(Clone, Debug, Default)]
pub struct Field {
    /// 对方回答了。没回答时，下面几项都不作数，包括是不是密码框。
    pub answered: bool,
    /// 软件提供了选区信息。`None` 是没提供，`Some("")` 是没选中。
    pub selected: Option<String>,
    /// 光标就停在这个输入框里，确定什么都没选中。
    pub nothing: bool,
    pub password: bool,
    pub read_only: Option<bool>,
}

/// 网页里的代码编辑器和终端自己画文字和选区，真正拿着焦点的是一个藏起来的输入框。它说“没选中”不算数。
#[cfg(any(windows, target_os = "macos", test))]
pub fn is_stand_in(classes: &str) -> bool {
    ["xterm-helper-textarea", "native-edit-context", "inputarea", "ace_text-input"].iter().any(|name| classes.contains(name))
}

/// 没法判断选中了什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unclear {
    /// 按键发不出去，剪贴板一直有人抢，或者用户剪贴板里的内容存不下来，不敢复制。
    CannotCopy,
    /// 复制到一整行。可能是选中了整行，也可能什么都没选。
    MaybeWholeLine,
}

/// 谁可以来取。
#[derive(Clone, Debug)]
pub enum Readers {
    /// 只给这些进程。查不出是谁来取的也给。
    Only(Vec<u32>),
    /// 谁都给。远程桌面这类由别的进程转手的情况用它。
    Anyone,
}

/// 剪贴板最后变成了什么样。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fate {
    /// 原来的内容放回去了。
    Restored,
    /// 放回去了，但这些格式当初就没能保存。
    RestoredWithout(Vec<String>),
    /// 等待期间有别的程序写了剪贴板，以它为准，没有动。
    LeftAlone,
    /// 留着英文，用户可以自己粘贴。
    HoldsText,
    /// 出错了，说明原因。
    Failed(String),
}

/// 目标来读了没有。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Receipt {
    /// 按下粘贴键之后，过了多久目标来读。`None` 表示一直没来。
    pub read_after: Option<Duration>,
    /// 认得出来读的就是目标，不是“查不出是谁”。
    pub sure: bool,
    /// 文字早就交给了别的程序。目标再来读，系统不会通知我们，所以没有回执也不说明没贴上。
    pub spent: bool,
}

/// 核对完之后，剪贴板怎么收尾。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// 贴好了，放回用户原来的内容。
    GiveBack,
    /// 看不出贴上没有。英文先留着，过这么久再放回原来的内容。
    GiveBackLater(Duration),
    /// 没贴上，英文一直留着，用户自己粘贴。
    LeaveText,
}

/// 一次承诺的结局。
#[derive(Clone, Debug)]
pub struct Settled {
    /// 来取但没给的进程。
    pub refused: Vec<u32>,
    /// 来取而且给了的进程；查不出是谁时记 0。
    pub served: Vec<u32>,
    pub fate: Fate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    /// 像个给人写字的地方，不是藏起来只为接按键的。
    pub fn is_roomy(&self) -> bool {
        self.right - self.left >= 60 && self.bottom - self.top >= 10
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// 选中的文字，从上到下，一行一块。纸条盖在上面。
    /// 文字贴着每块的底边：新版记事本会把全文第一行上方的空白也算进去。
    Text(Vec<Area>),
    /// 软件不说文字在哪，只知道光标。纸条贴在旁边。
    Caret(Area),
    /// 连光标都不知道，贴在鼠标旁边。
    Mouse(i32, i32),
}

/// 同一行的几块并成一块。有的软件按字体、按词分开报。
pub(crate) fn lines(mut areas: Vec<Area>) -> Vec<Area> {
    areas.retain(|area| area.right > area.left && area.bottom > area.top);
    areas.sort_by_key(|area| (area.top, area.left));
    let mut lines: Vec<Area> = Vec::new();
    for area in areas {
        // 上下重叠超过较矮那块的一半，就算同一行。
        let same = lines.last_mut().filter(|line| {
            let shared = line.bottom.min(area.bottom) - line.top.max(area.top);
            shared * 2 > (line.bottom - line.top).min(area.bottom - area.top)
        });
        match same {
            Some(line) => {
                line.left = line.left.min(area.left);
                line.top = line.top.min(area.top);
                line.right = line.right.max(area.right);
                line.bottom = line.bottom.max(area.bottom);
            }
            None => lines.push(area),
        }
    }
    lines
}

/// 软件只说得出一整块、第一个字和最后一个字在哪时，自己分成一行一行。
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn rows(whole: Area, first: Area, last: Area) -> Vec<Area> {
    let tall = (first.bottom - first.top).max(1);
    // 不到一行半高，就是一行。
    let count = (((whole.bottom - whole.top) as f32 / tall as f32).round() as i32).max(1);
    if count == 1 || last.top - first.top < tall / 2 {
        return vec![whole];
    }
    let step = (whole.bottom - whole.top) as f32 / count as f32;
    let at = |row: i32| whole.top + (step * row as f32).round() as i32;
    (0..count)
        .map(|row| Area {
            left: if row == 0 { first.left } else { whole.left },
            top: at(row),
            right: if row == count - 1 { last.right } else { whole.right },
            bottom: at(row + 1),
        })
        .collect()
}

/// `caret`（按 UTF-16 数）所在的一段，去掉两头的空白。返回它从哪开始和它的文字。
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn paragraph(all: &str, caret: usize) -> (usize, String) {
    let units: Vec<u16> = all.encode_utf16().collect();
    let caret = caret.min(units.len());
    let breaks = |unit: &u16| matches!(*unit, 0x0A | 0x0D | 0x2029);
    let from = units[..caret].iter().rposition(breaks).map_or(0, |at| at + 1);
    let to = units[caret..].iter().position(breaks).map_or(units.len(), |at| caret + at);
    let text = String::from_utf16_lossy(&units[from..to]);
    let rest = text.trim_start_matches(is_blank);
    let skipped = text[..text.len() - rest.len()].encode_utf16().count();
    (from + skipped, rest.trim_end_matches(is_blank).to_owned())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passage {
    /// 是哪个输入框。同一个输入框每次都一样。
    pub field: Vec<i32>,
    /// 这一段的文字，两头的空白不算。
    pub text: String,
    /// 整个输入框的文字，用来分清是用户刚写的，还是本来就有、只是点到了这里。太长时没有。
    pub all: Option<String>,
    /// 有字，光标却停在最前面。刚写完的字，光标在字后面；网页画的提示字（“在这里输入消息”）有的浏览器也当成正文报，
    /// 光标就总在它前面。
    pub caret_first: bool,
    /// 输入法还在组字，拼音可能混在文字里。
    pub composing: bool,
    /// 文字在屏幕上的哪里，一行一块。软件不说时是空的。
    pub lines: Vec<Area>,
}

/// 问到了什么。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// 焦点不在能写字的地方，软件不让看里面的字，或者用户选中了一段字、正在密码框里：不关我们的事。
    Nothing,
    At(Passage),
}

pub(crate) fn is_blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200b}' | '\u{feff}' | '\u{fffc}')
}

/// 转写接口要的采样率。
pub const RATE: u32 = 24_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// 系统设置里没有允许使用麦克风。
    Blocked,
    /// 没有麦克风。
    Missing,
    /// 别的原因：被独占、驱动出错，或者录到一半拔掉了。
    Broken,
}

/// 系统自带的听写为什么听不了。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deaf {
    /// 这个系统不会听，或者不会听中文。
    Unable,
    /// 用户没允许。
    Blocked,
    /// 系统设置里没打开听写。
    Off,
    /// 别的原因。
    Broken,
}

/// 这一段有多响，0 到 1。按人耳的感觉取对数，轻声说话也看得出起伏。
pub fn loudness(sound: &[i16]) -> f32 {
    if sound.is_empty() {
        return 0.0;
    }
    let power = sound.iter().map(|s| (f32::from(*s) / 32768.0).powi(2)).sum::<f32>() / sound.len() as f32;
    // 房间的底噪大约在 -55 分贝，正常说话在 -30 到 -15。
    ((10.0 * power.max(1e-9).log10() + 52.0) / 37.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area { left, top, right, bottom }
    }

    #[test]
    fn pieces_of_one_line_become_one() {
        // 中英混排时两种字体高度不同。
        let pieces = vec![area(50, 12, 90, 28), area(10, 10, 50, 30)];
        assert_eq!(lines(pieces), [area(10, 10, 90, 30)]);
    }

    #[test]
    fn touching_lines_stay_apart() {
        let pieces = vec![area(80, 10, 200, 30), area(10, 30, 60, 50), area(10, 49, 40, 69)];
        assert_eq!(lines(pieces.clone()), pieces);
    }

    #[test]
    fn empty_pieces_are_dropped() {
        assert!(lines(vec![area(10, 10, 10, 30), area(10, 10, 20, 10)]).is_empty());
    }

    #[test]
    fn quiet_rooms_read_as_silence_and_speech_does_not() {
        let hum: Vec<i16> = (0..1200).map(|i| if i % 2 == 0 { 40 } else { -40 }).collect();
        let speech: Vec<i16> = (0..1200).map(|i| if i % 2 == 0 { 3000 } else { -3000 }).collect();
        assert!(loudness(&hum) < 0.05, "{}", loudness(&hum));
        assert!(loudness(&speech) > 0.6, "{}", loudness(&speech));
        assert_eq!(loudness(&[]), 0.0);
    }

    #[test]
    fn a_block_of_text_is_cut_into_its_lines() {
        let whole = area(100, 200, 500, 260);
        let (first, last) = (area(300, 200, 312, 220), area(150, 240, 162, 260));
        assert_eq!(rows(whole, first, last), [area(300, 200, 500, 220), area(100, 220, 500, 240), area(100, 240, 162, 260)]);
        let one = area(100, 200, 300, 224);
        assert_eq!(rows(one, area(100, 200, 112, 224), area(288, 200, 300, 224)), [one]);
    }

    #[test]
    fn a_paragraph_is_found_around_the_caret() {
        // 表情在 UTF-16 里占两格。
        let all = "第一段\n  😀明天上线。 \n第三段";
        assert_eq!(paragraph(all, 9), (6, "😀明天上线。".into()));
        assert_eq!(paragraph(all, 0), (0, "第一段".into()));
        assert_eq!(paragraph(all, 999), (15, "第三段".into()));
        assert_eq!(paragraph("甲\n\n乙", 2), (2, String::new()));
        assert_eq!(paragraph("", 0), (0, String::new()));
    }
}
