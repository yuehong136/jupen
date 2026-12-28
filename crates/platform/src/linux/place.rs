//! 选中的文字在屏幕哪里，好把纸条盖在上面。坐标以屏幕左上角为原点，单位是像素。

use std::thread;
use std::time::Duration;

use x11rb::protocol::xproto::ConnectionExt as _;

use crate::common::{lines, rows};
use crate::system::atspi::Element;
use crate::system::selection::focused;
use crate::system::target::{Target, window};
use crate::system::x::{X, on_wayland};

pub use crate::common::{Area, Place};

/// 选了很多段时，只看前面这些。
const MOST_SPANS: usize = 60;

pub fn find(_: &Target, selected: bool) -> Place {
    // Wayland 上软件不知道自己的窗口在哪，说的位置都不作数。
    if !on_wayland()
        && let Ok(element) = focused()
    {
        let spans = selected.then(|| element.selected_spans()).flatten().unwrap_or_default();
        if let Some(first) = spans.first() {
            let measure = || {
                let some = spans.iter().take(MOST_SPANS);
                let found: Vec<Area> = some.filter_map(|span| boxes(&span.element, span.from, span.to)).flatten().collect();
                (!found.is_empty()).then(|| Place::Text(lines(found)))
            };
            let mut found = measure();
            // Chrome 第一次被问到位置时还没算好，会说大小是 0。
            for _ in 0..if first.element.is_new_here() { 6 } else { 0 } {
                if found.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(25));
                found = measure();
            }
            if let Some(found) = found {
                return found;
            }
        }
        if let Some(caret) = caret(&element.innermost()) {
            return Place::Caret(caret);
        }
    }
    let mouse = X::shared().and_then(|x| x.conn.query_pointer(x.root).ok()?.reply().ok());
    mouse.map_or(Place::Mouse(0, 0), |at| Place::Mouse(at.root_x.into(), at.root_y.into()))
}

/// 一段文字占的地方，一行一块。
pub(crate) fn boxes(element: &Element, from: i32, to: i32) -> Option<Vec<Area>> {
    let whole = on_screen(|window| element.bounds(from, to, window))?;
    let edge = |at| on_screen(|window| element.character(at, window));
    let found = lines(rows(whole, edge(from)?, edge(to - 1)?));
    (!found.is_empty()).then_some(found)
}

fn caret(element: &Element) -> Option<Area> {
    let at = element.caret()?;
    if let Some(next) = on_screen(|window| element.character(at, window)) {
        return Some(Area { right: next.left + 1, ..next });
    }
    // 光标后面没有字：看前一个字的右边。
    let before = (at > 0).then(|| on_screen(|window| element.character(at - 1, window))).flatten()?;
    Some(Area { left: before.right - 1, ..before })
}

/// 先要屏幕上的位置。GTK 4 只说得出在窗口里的位置，就加上窗口自己的位置。
fn on_screen(ask: impl Fn(bool) -> Option<Area>) -> Option<Area> {
    let (left, top, wide, tall) = X::shared()?.frame(window()?)?;
    let inside = |area: &Area| {
        area.right >= left && area.left <= left + wide && area.bottom >= top && area.top <= top + tall && (area.left, area.top) != (0, 0)
    };
    ask(false).filter(inside).or_else(|| {
        let near = ask(true)?;
        Some(Area { left: near.left + left, top: near.top + top, right: near.right + left, bottom: near.bottom + top }).filter(inside)
    })
}
