//! 选中的文字在屏幕哪里，好把纸条盖在上面。坐标以主屏左上角为原点，单位是点。

use objc2_application_services::AXValueType;
use objc2_core_foundation::CFRange;
use objc2_core_graphics::CGEvent;

use crate::common::{lines, rows};
use crate::system::ax::{self, Element};
use crate::system::selection::focused;
use crate::system::target::Target;

pub use crate::common::{Area, Place};

/// 最多分开问这么多行，再多就只问一整块。
const MOST_LINES: i64 = 60;

pub fn find(_: &Target, selected: bool) -> Place {
    if let Ok(element) = focused() {
        if let Some(lines) = selected.then(|| text(&element)).flatten() {
            return Place::Text(lines);
        }
        if let Some(caret) = caret(&element) {
            return Place::Caret(caret);
        }
    }
    let mouse = CGEvent::location(CGEvent::new(None).as_deref());
    Place::Mouse(mouse.x as i32, mouse.y as i32)
}

fn text(element: &Element) -> Option<Vec<Area>> {
    if let Some(range) = element.range("AXSelectedTextRange").filter(|range| range.length > 0)
        && let Some(lines) = boxes(element, range)
    {
        return Some(lines);
    }
    // 网页上不能编辑的文字：只问得到一整块。分不清有几行，就不敢盖，只当它是一行高以内的才用。
    let marks = element.get("AXSelectedTextMarkerRange").ok()?;
    let whole = ax::area(element.ask("AXBoundsForTextMarkerRange", &marks)?)?;
    (whole.bottom - whole.top <= 40).then(|| vec![whole])
}

/// 一段文字占的地方，一行一块。
pub(crate) fn boxes(element: &Element, range: CFRange) -> Option<Vec<Area>> {
    by_line(element, range).or_else(|| {
        let whole = element.bounds(range)?;
        let edge = |at| element.bounds(CFRange { location: at, length: 1 });
        let (first, last) = (edge(range.location)?, edge(range.location + range.length - 1)?);
        Some(rows(whole, first, last))
    })
}

/// 问软件每一行从哪到哪。浏览器不会答。
fn by_line(element: &Element, range: CFRange) -> Option<Vec<Area>> {
    let line_of = |at: isize| {
        let at = objc2_core_foundation::CFNumber::new_isize(at);
        element.ask("AXLineForIndex", at.as_ref())?.downcast::<objc2_core_foundation::CFNumber>().ok()?.as_i64()
    };
    let end = range.location + range.length;
    let (first, last) = (line_of(range.location)?, line_of(end - 1)?);
    if !(0..MOST_LINES).contains(&(last - first)) {
        return None;
    }
    let mut found = Vec::new();
    for line in first..=last {
        let line = objc2_core_foundation::CFNumber::new_i64(line);
        let whole: CFRange = ax::unpack(element.ask("AXRangeForLine", line.as_ref())?, AXValueType::CFRange)?;
        let from = whole.location.max(range.location);
        let to = (whole.location + whole.length).min(end);
        if to > from {
            found.push(element.bounds(CFRange { location: from, length: to - from })?);
        }
    }
    let found = lines(found);
    (!found.is_empty()).then_some(found)
}

fn caret(element: &Element) -> Option<Area> {
    let range = element.range("AXSelectedTextRange")?;
    let at = range.location + range.length;
    if let Some(caret) = element.bounds(CFRange { location: at, length: 0 }) {
        return Some(Area { right: caret.left + 1, ..caret });
    }
    // 有的软件只答得出有字的地方：看前一个字的右边。
    let before = (at > 0).then(|| element.bounds(CFRange { location: at - 1, length: 1 })).flatten()?;
    Some(Area { left: before.right - 1, ..before })
}
