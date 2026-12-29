//! 输入框周围的字。无障碍接口只能一个控件一个控件地问，所以从最近的问起，够了就停。
//! 位置都用“在窗口里的哪里”：只比上下左右，这样 Wayland 上也行。

use crate::around::{Around, Holds, Node, OWN, climb, head, tail};
use crate::common::Area;
use crate::system::atspi::{EMBEDDED, Element};
use crate::system::selection::focused;

const FRAME: [u32; 4] = [16, 23, 69, 75];
const WEB_PAGE: [u32; 2] = [82, 95];
/// 菜单、菜单栏、滚动条、工具栏。
const NOT_WORDS: [u32; 4] = [33, 34, 48, 63];
/// 标签、列表项、表格里的一格、网页上的一截字：有的不给全文，只有名字。
const NAMED: [u32; 4] = [29, 32, 56, 116];

/// `held`：认准了是哪个输入框，叫一声。
pub fn read(held: impl FnOnce()) -> Option<Around> {
    let element = focused();
    held();
    let element = element.ok()?;
    if element.is_password() {
        return None;
    }
    let (before, after) = own(&element.clone().innermost()).unwrap_or_default();
    let mut around = Around { above: String::new(), before, after };
    if let Some(area) = element.frame() {
        around.above = climb(&element, area, around.room());
    }
    Some(around)
}

/// 同一个输入框里，选中的字前面和后面各一小截。
fn own(element: &Element) -> Option<(String, String)> {
    let (caret, total) = (element.caret()?, element.length()?);
    let (from, to) = element.selection()?.unwrap_or((caret, caret));
    let plain = |text: String| text.replace(EMBEDDED, " ").trim().to_owned();
    let before = if from > 0 { element.text((from - OWN as i32).max(0), from).map(plain) } else { None };
    let after = if to < total { element.text(to, (to + OWN as i32).min(total)).map(plain) } else { None };
    Some((tail(&before.unwrap_or_default(), OWN), head(&after.unwrap_or_default(), OWN)))
}

impl Node for Element {
    fn parent(&self) -> Option<Self> {
        self.outer()
    }

    fn children(&self) -> Vec<Self> {
        self.inner()
    }

    fn area(&self) -> Option<Area> {
        self.frame()
    }

    fn holds(&self) -> Holds {
        let role = self.role().unwrap_or_default();
        if self.is_password() || NOT_WORDS.contains(&role) || !self.is_showing() {
            return Holds::Secret;
        }
        match self.text(0, -1) {
            // 只有嵌进来的控件，字在它们里面。
            Some(text) if text.chars().all(|c| c == EMBEDDED || c.is_whitespace()) => Holds::More,
            Some(text) if !text.contains(EMBEDDED) => Holds::Text(text),
            Some(_) => self.whole_text().map_or(Holds::More, Holds::Text),
            None if NAMED.contains(&role) => self.name().map_or(Holds::More, Holds::Text),
            None => Holds::More,
        }
    }

    fn is_edge(&self) -> bool {
        let role = self.role().unwrap_or_default();
        if WEB_PAGE.contains(&role) {
            // 网页里还可以套网页，最外面那层才是头。再往外是地址栏和标签页。
            let mut outer = self.outer();
            for _ in 0..12 {
                match outer {
                    Some(node) if WEB_PAGE.contains(&node.role().unwrap_or_default()) => return false,
                    Some(node) => outer = node.outer(),
                    None => break,
                }
            }
            return true;
        }
        role == 0 || FRAME.contains(&role)
    }
}
