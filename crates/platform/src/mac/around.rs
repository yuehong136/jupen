//! 输入框周围的字。辅助功能接口只能一个控件一个控件地问，所以从最近的问起，够了就停。

use objc2_application_services::AXValueType;
use objc2_core_foundation::CFRange;

use crate::around::{Around, Holds, Node, OWN, climb, head, tail};
use crate::common::Area;
use crate::system::ax::{self, Element};
use crate::system::selection::focused;

/// `held`：认准了是哪个输入框，叫一声。
pub fn read(held: impl FnOnce()) -> Option<Around> {
    let element = focused();
    held();
    let element = element.ok()?;
    if element.is_password() {
        return None;
    }
    let (before, after) = own(&element).unwrap_or_default();
    let mut around = Around { above: String::new(), before, after };
    if let Some(area) = element.frame() {
        around.above = climb(&element, area, around.room());
    }
    Some(around)
}

/// 同一个输入框里，选中的字前面和后面各一小截。
fn own(element: &Element) -> Option<(String, String)> {
    let chosen = element.range("AXSelectedTextRange")?;
    let total = element.number("AXNumberOfCharacters")? as isize;
    let part = |from: isize, to: isize| {
        let range = CFRange { location: from, length: to - from };
        let text = element.ask("AXStringForRange", ax::pack(&range, AXValueType::CFRange)?.as_ref())?;
        Some(ax::text(text)?.trim().to_owned())
    };
    let end = (chosen.location + chosen.length).min(total);
    // 按 UTF-16 数，多要一点，再按字截。
    let before = part((chosen.location - OWN as isize * 2).max(0), chosen.location).unwrap_or_default();
    let after = part(end, (end + OWN as isize * 2).min(total)).unwrap_or_default();
    Some((tail(&before, OWN), head(&after, OWN)))
}

impl Node for Element {
    fn parent(&self) -> Option<Self> {
        self.element("AXParent")
    }

    fn children(&self) -> Vec<Self> {
        self.elements("AXChildren")
    }

    fn area(&self) -> Option<Area> {
        self.frame()
    }

    fn holds(&self) -> Holds {
        if self.is_password() {
            return Holds::Secret;
        }
        match self.string("AXRole").as_deref() {
            Some("AXStaticText" | "AXTextArea" | "AXTextField") => self.string("AXValue").map_or(Holds::More, Holds::Text),
            Some("AXMenuBar" | "AXToolbar" | "AXScrollBar") => Holds::Secret,
            _ => Holds::More,
        }
    }

    fn is_edge(&self) -> bool {
        match self.string("AXRole").as_deref() {
            Some("AXWindow" | "AXApplication") | None => true,
            // 网页里还可以套网页，最外面那层才是头。再往外是地址栏和标签页。
            Some("AXWebArea") => {
                let mut outer = self.parent();
                for _ in 0..12 {
                    match outer {
                        Some(node) if node.string("AXRole").as_deref() == Some("AXWebArea") => return false,
                        Some(node) => outer = node.parent(),
                        None => break,
                    }
                }
                true
            }
            _ => false,
        }
    }
}
