//! 输入框周围的字。界面自动化接口能一次把一整块的字都要来，不用一个控件一个控件地问。

use std::time::Instant;

use windows::Win32::Foundation::RECT;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    AutomationElementMode_None, IUIAutomation, IUIAutomationCondition, IUIAutomationElement, IUIAutomationTextPattern,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Line, TreeScope_Descendants, TreeScope_Element,
    UIA_BoundingRectanglePropertyId, UIA_CONTROLTYPE_ID, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_FrameworkIdPropertyId, UIA_HyperlinkControlTypeId, UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_ListItemControlTypeId,
    UIA_NamePropertyId, UIA_TextControlTypeId, UIA_TextPatternId, UIA_ValueValuePropertyId, UIA_WindowControlTypeId,
};
use windows::core::{BSTR, Result};

use crate::around::{Around, ENOUGH, OWN, Piece, SEARCH, above, head, tail};
use crate::common::Area;
use crate::selection::on_uia_thread;

/// 往外多出这么高，才值得再问一次。
const TALLER: i32 = 60;
/// 从输入框到窗口，最多这么多层。
const DEEPEST: usize = 60;
/// 光标前后，各要这么多行。
const LINES: i32 = 20;

/// `held`：认准了是哪个输入框，叫一声。
pub fn read(held: impl FnOnce() + Send + 'static) -> Option<Around> {
    on_uia_thread(move |automation| {
        let element = unsafe { automation.GetFocusedElement() };
        held();
        let element = element.ok()?;
        // 问不出是不是密码框，就当作是。
        if unsafe { element.CurrentIsPassword() }.map_or(true, |yes| yes.as_bool()) {
            return None;
        }
        let (before, after) = own(&element).unwrap_or_default();
        let mut around = Around { above: String::new(), before, after };
        around.above = outside(automation, &element, around.room()).unwrap_or_default();
        Some(around)
    })
}

/// 同一个输入框里，选中的字前面和后面各一小截。
fn own(element: &IUIAutomationElement) -> Option<(String, String)> {
    unsafe {
        let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let chosen = pattern.GetSelection().ok()?.GetElement(0).ok()?;
        // 网页里按行往外数，会数到输入框外面去，连藏起来的字都带上。问不出边界就不读。
        let whole = pattern.DocumentRange().ok()?;
        let side = |from, to, step| {
            let range = chosen.Clone().ok()?;
            range.MoveEndpointByRange(from, &chosen, to).ok()?;
            range.MoveEndpointByUnit(to, TextUnit_Line, step).ok()?;
            let past = range.CompareEndpoints(to, &whole, to).ok()?;
            if past != 0 && (past > 0) == (step > 0) {
                range.MoveEndpointByRange(to, &whole, to).ok()?;
            }
            Some(String::from_utf16_lossy(&range.GetText(OWN as i32 * 8).ok()?).trim().replace("\r\n", "\n").replace('\r', "\n"))
        };
        let before = side(TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, -LINES).unwrap_or_default();
        let after = side(TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End, LINES).unwrap_or_default();
        Some((tail(&before, OWN), head(&after, OWN)))
    }
}

/// 从输入框往外，找到装着它和上方那些字的最小一块。
fn outside(automation: &IUIAutomation, element: &IUIAutomationElement, room: usize) -> Option<String> {
    let began = Instant::now();
    let field = area(unsafe { element.CurrentBoundingRectangle() }.ok()?);
    let walker = unsafe { automation.ControlViewWalker() }.ok()?;
    let mut outer: Vec<(IUIAutomationElement, UIA_CONTROLTYPE_ID)> = Vec::new();
    let mut at = element.clone();
    while outer.len() < DEEPEST && began.elapsed() < SEARCH {
        let Ok(parent) = (unsafe { walker.GetParentElement(&at) }) else { break };
        let kind = unsafe { parent.CurrentControlType() }.ok()?;
        outer.push((parent.clone(), kind));
        if kind == UIA_WindowControlTypeId {
            break;
        }
        at = parent;
    }
    // 网页外面是地址栏和标签页，跟对话没关系，网址里还可能有口令。
    if let Some(page) = outer.iter().rposition(|(_, kind)| *kind == UIA_DocumentControlTypeId) {
        outer.truncate(page + 1);
    } else if unsafe { element.CurrentFrameworkId() }.map_or(true, |name| name == "Chrome") {
        // 焦点就在地址栏上，或者网页还没准备好给人看。
        return None;
    }
    let (mut reach, mut best) = (0, String::new());
    for (part, _) in outer {
        let Ok(rect) = (unsafe { part.CurrentBoundingRectangle() }) else { continue };
        if field.top - rect.top < reach + TALLER {
            continue;
        }
        reach = field.top - rect.top;
        let seen = above(pieces(automation, &part).unwrap_or_default(), field, room);
        if seen.chars().count() > best.chars().count() {
            best = seen;
        }
        if best.chars().count() >= ENOUGH || began.elapsed() >= SEARCH {
            break;
        }
    }
    Some(best)
}

/// 这一块里看得见的字，一次要来。
fn pieces(automation: &IUIAutomation, part: &IUIAutomationElement) -> Result<Vec<Piece>> {
    unsafe {
        let is = |property, value: VARIANT| automation.CreatePropertyCondition(property, &value);
        let kinds = [
            UIA_TextControlTypeId,
            UIA_HyperlinkControlTypeId,
            UIA_ListItemControlTypeId,
            UIA_EditControlTypeId,
            UIA_DocumentControlTypeId,
        ];
        let kinds: Vec<Option<IUIAutomationCondition>> =
            kinds.into_iter().map(|kind| is(UIA_ControlTypePropertyId, VARIANT::from(kind.0)).ok()).collect();
        let shown = automation.CreateAndCondition(
            &is(UIA_IsOffscreenPropertyId, VARIANT::from(false))?,
            &is(UIA_IsPasswordPropertyId, VARIANT::from(false))?,
        )?;
        let wanted = automation.CreateAndCondition(&shown, &automation.CreateOrConditionFromNativeArray(&kinds)?)?;
        let cache = automation.CreateCacheRequest()?;
        for property in [
            UIA_NamePropertyId,
            UIA_ValueValuePropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_ControlTypePropertyId,
            UIA_FrameworkIdPropertyId,
        ] {
            cache.AddProperty(property)?;
        }
        cache.SetTreeScope(TreeScope_Element)?;
        cache.SetAutomationElementMode(AutomationElementMode_None)?;
        let found = part.FindAllBuildCache(TreeScope_Descendants, &wanted, &cache)?;
        let (mut texts, mut items) = (Vec::new(), Vec::new());
        for index in 0..found.Length()? {
            let one = found.GetElement(index)?;
            let (kind, area) = (one.CachedControlType()?, area(one.CachedBoundingRectangle()?));
            let name = || one.CachedName().map(|name| String::from_utf16_lossy(&name));
            let value =
                || BSTR::try_from(&one.GetCachedPropertyValue(UIA_ValueValuePropertyId)?).map(|value| String::from_utf16_lossy(&value));
            if kind == UIA_TextControlTypeId {
                texts.push(Piece { area, text: name()? });
            } else if kind == UIA_ListItemControlTypeId || kind == UIA_HyperlinkControlTypeId {
                // 链接上只要看得见的字，不要网址。
                items.push(Piece { area, text: name()? });
            } else if kind == UIA_EditControlTypeId || one.CachedFrameworkId()? != "Chrome" {
                // Chrome 说网页的“值”是网址，不要。
                texts.push(Piece { area, text: value()? });
            }
        }
        // 微信的一条消息只写在列表项的名字上；别的软件里，列表项和链接的名字常常是把里面的字又说了一遍。
        let inside = |outer: Area, inner: Area| {
            outer.left <= inner.left && inner.right <= outer.right && outer.top <= inner.top && inner.bottom <= outer.bottom
        };
        items.retain(|item| texts.iter().all(|text| !inside(item.area, text.area)));
        texts.append(&mut items);
        Ok(texts)
    }
}

fn area(rect: RECT) -> Area {
    Area { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
}
