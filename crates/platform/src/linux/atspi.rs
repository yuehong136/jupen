//! 系统的无障碍接口（AT-SPI，走 D-Bus）：焦点在哪，里面写了什么，选中了哪一段。
//!
//! 它不能直接问“焦点在哪”，只会在焦点变化时说一声，所以要一直听着。没听到的才自己去找。

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use rune_dbus::{Connection, DecodeBody, EncodeBody, MatchRule, ObjectPath, Value};

use crate::common::Area;

/// 对方不回应时，最多等这么久。
const PATIENCE: Duration = Duration::from_millis(300);
/// 自己去找焦点时，最多花这么久、看这么多个控件。
const SEARCH: Duration = Duration::from_millis(400);
const MOST_NODES: usize = 600;
/// 浏览器展开网页内容，最多等这么久。
const UNFOLDING: Duration = Duration::from_millis(800);
/// 一段文字里嵌着别的控件时，最多往里看这么多个。
const MOST_PARTS: usize = 300;

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const TEXT: &str = "org.a11y.atspi.Text";
const NODE: &str = "org.a11y.atspi.Accessible";
/// 文字里的这个字，代表嵌在里面的一个控件，比如网页编辑器里的一段。
pub const EMBEDDED: char = '\u{fffc}';

/// 控件的状态，是第几位。
const ACTIVE: u32 = 1;
const EDITABLE: u32 = 7;
const FOCUSED: u32 = 12;
const SHOWING: u32 = 25;
const READ_ONLY: u32 = 43;

/// 图片、标签、按钮、文字、链接、代码和加重、上下标、脚注、删改、荧光笔。
const INLINE: [u32; 11] = [27, 29, 43, 61, 88, 116, 119, 120, 124, 125, 127];
const PASSWORD: u32 = 40;
const TERMINAL: u32 = 60;

/// 一个控件：在哪个程序里，是哪一个。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    program: String,
    path: String,
}

/// 一截连着的文字，在哪个控件的第几个字到第几个字。
pub struct Span {
    pub element: Element,
    pub from: i32,
    pub to: i32,
    text: String,
    /// 另起一段。
    fresh: bool,
}

fn joined(spans: &[Span]) -> String {
    spans.iter().fold(String::new(), |mut all, span| {
        if span.fresh && !all.is_empty() && !all.ends_with('\n') {
            all.push('\n');
        }
        all + &span.text
    })
}

/// 为什么没找到焦点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// 软件回答了：没有焦点。
    Nothing,
    /// 软件没接上无障碍接口，或者没回应。
    Silent,
}

type Reference = (String, ObjectPath);

fn known() -> MutexGuard<'static, Option<Element>> {
    static KNOWN: Mutex<Option<Element>> = Mutex::new(None);
    KNOWN.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// 问话用的连接。听焦点变化的另开一条，互不耽误。
fn bus() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| {
        let (asking, listening) = (connect()?, connect()?);
        thread::spawn(move || listen(&listening));
        Some(asking)
    })
    .as_ref()
}

/// 开始听。越早越好：这之前就有焦点的，要自己去找。
pub fn start() {
    let _ = bus();
}

fn connect() -> Option<Connection> {
    let session = Connection::session().ok()?;
    // 不打开这个开关，浏览器和 Qt 程序不会说自己里面有什么。
    let _ = session.set_property("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status", "IsEnabled", Value::Bool(true), PATIENCE);
    let address: String =
        session.call(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &(), Duration::from_secs(5)).ok()?;
    Connection::connect_address(&address, Duration::from_secs(5)).ok()
}

fn listen(bus: &Connection) {
    let rule = MatchRule::signal().interface("org.a11y.atspi.Event.Object").member("StateChanged").arg(0, "focused");
    let Ok(changes) = bus.subscribe(rule, PATIENCE) else { return };
    // 没人登记的话，软件为了省事就不说。
    let wanted = &("object:state-changed:focused",);
    let _: Result<(), _> = bus.call(Some(REGISTRY), "/org/a11y/atspi/registry", Some(REGISTRY), "RegisterEvent", wanted, PATIENCE);
    while let Ok(message) = bus.wait_signal(changes, None, None) {
        let (Some(program), Some(path)) = (message.header.sender.clone(), &message.header.path) else { continue };
        let mut body = message.decoder();
        let gained = body.read_str().is_ok() && body.read_i32().is_ok_and(|on| on != 0);
        let element = Element { program, path: path.as_str().to_owned() };
        let mut known = known();
        if gained {
            *known = Some(element);
        } else if known.as_ref() == Some(&element) {
            *known = None;
        }
    }
}

/// 现在的键盘焦点。`pid`：最前面的窗口是谁的；Wayland 上问不出来，是 `None`。
pub fn focused(pid: Option<u32>) -> Result<Element, Missing> {
    let ours = |element: &Element| pid.is_none_or(|pid| element.pid() == Some(pid));
    let last = known().clone();
    if let Some(last) = last.filter(|last| last.has(FOCUSED) && ours(last)) {
        return Ok(last);
    }
    let root = Element { program: REGISTRY.into(), path: ROOT.into() };
    let programs: Vec<Element> = root.children().into_iter().filter(ours).collect();
    let windows: Vec<Element> = programs.iter().flat_map(Element::children).collect();
    let mut answer = seek(&windows, pid.is_some());
    if answer.is_err() && windows.iter().filter(|window| window.unfold()).count() > 0 {
        let began = Instant::now();
        while answer.is_err() && began.elapsed() < UNFOLDING {
            thread::sleep(Duration::from_millis(30));
            answer = seek(&windows, pid.is_some());
        }
    }
    let element = answer?;
    known().get_or_insert_with(|| element.clone());
    Ok(element)
}

/// 在这些窗口里找焦点。`sure`：已经知道是最前面那个软件的窗口。
fn seek(windows: &[Element], sure: bool) -> Result<Element, Missing> {
    let mut answer = if sure && !windows.is_empty() { Missing::Nothing } else { Missing::Silent };
    let active: Vec<&Element> = windows.iter().filter(|window| window.has(ACTIVE)).collect();
    // 浏览器刚接上时，不会说哪个窗口在最前面。
    let likely = if active.is_empty() && sure { windows.iter().collect() } else { active };
    for window in likely {
        match search(window.clone()) {
            Ok(element) => return Ok(element),
            Err(why) => answer = why,
        }
    }
    Err(answer)
}

/// 从窗口往里找有焦点的那个。
fn search(window: Element) -> Result<Element, Missing> {
    let (began, mut seen, mut waiting) = (Instant::now(), 0, vec![window]);
    let mut maybe = None;
    while let Some(element) = waiting.pop() {
        if element.has(FOCUSED) {
            // Chrome 的工具栏自己也是一个网页，也说有焦点。能写字的、选中了字的才是。
            if element.can_type() == Some(true) || element.selection().flatten().is_some() {
                return Ok(element);
            }
            maybe = Some(element.clone());
        }
        seen += 1;
        if seen > MOST_NODES || began.elapsed() > SEARCH {
            // 没找完，不能说没有。
            return maybe.ok_or(Missing::Silent);
        }
        waiting.extend(element.children());
    }
    maybe.ok_or(Missing::Nothing)
}

impl Element {
    fn from((program, path): Reference) -> Self {
        Self { program, path: path.as_str().to_owned() }
    }

    fn ask<A: EncodeBody, R: DecodeBody>(&self, interface: &str, question: &str, with: &A) -> Option<R> {
        bus()?.call(Some(&self.program), &self.path, Some(interface), question, with, PATIENCE).ok()
    }

    fn number(&self, name: &str) -> Option<i32> {
        bus()?.get_property(&self.program, &self.path, TEXT, name, PATIENCE).ok()
    }

    fn children(&self) -> Vec<Self> {
        let found: Option<Vec<Reference>> = self.ask(NODE, "GetChildren", &());
        // 还没准备好的控件，用一个空地址占位。
        found.unwrap_or_default().into_iter().map(Self::from).filter(|child| !child.path.ends_with("/null")).collect()
    }

    /// Chrome 一类的软件为了省事，平时不说网页里有什么；被问到属性，才知道有人要看。
    /// 每个软件只问一次。回答“刚问过，值得等一等”。
    fn unfold(&self) -> bool {
        static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut asked = ASKED.lock().unwrap_or_else(|broken| broken.into_inner());
        let name = format!("{}{}", self.program, self.path);
        if asked.contains(&name) {
            return false;
        }
        let answer: Option<HashMap<String, String>> = self.ask(NODE, "GetAttributes", &());
        let browser = answer.is_some() && self.children().is_empty();
        if browser {
            asked.push(name);
        }
        browser
    }

    /// 这个软件是不是第一次被问到位置。
    pub fn is_new_here(&self) -> bool {
        static MET: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut met = MET.lock().unwrap_or_else(|broken| broken.into_inner());
        let new = !met.contains(&self.program);
        if new {
            met.push(self.program.clone());
        }
        new
    }

    /// 装着它的那个控件，和装在它里面的那些。
    pub fn outer(&self) -> Option<Self> {
        let outer: Value = bus()?.get_property(&self.program, &self.path, NODE, "Parent", PATIENCE).ok()?;
        let Value::Struct(outer) = &outer else { return None };
        let [Value::Str(program), Value::ObjectPath(path)] = outer.as_slice() else { return None };
        Some(Self { program: program.clone(), path: path.as_str().to_owned() }).filter(|outer| !outer.path.ends_with("/null"))
    }

    pub fn inner(&self) -> Vec<Self> {
        self.children()
    }

    /// 在窗口里占的那一块。
    pub fn frame(&self) -> Option<Area> {
        let ((x, y, wide, tall),): ((i32, i32, i32, i32),) = self.ask("org.a11y.atspi.Component", "GetExtents", &(1u32,))?;
        (tall > 0 && wide > 0).then_some(Area { left: x, top: y, right: x.checked_add(wide)?, bottom: y.checked_add(tall)? })
    }

    pub fn name(&self) -> Option<String> {
        let name: String = bus()?.get_property(&self.program, &self.path, NODE, "Name", PATIENCE).ok()?;
        (!name.is_empty()).then_some(name)
    }

    pub fn is_showing(&self) -> bool {
        self.has(SHOWING)
    }

    fn has(&self, state: u32) -> bool {
        let words: Option<Vec<u32>> = self.ask(NODE, "GetState", &());
        words.and_then(|words| words.get(state as usize / 32).copied()).is_some_and(|word| word & (1 << (state % 32)) != 0)
    }

    pub fn role(&self) -> Option<u32> {
        self.ask(NODE, "GetRole", &())
    }

    pub fn is_password(&self) -> bool {
        self.role() == Some(PASSWORD)
    }

    pub fn is_terminal(&self) -> bool {
        self.role() == Some(TERMINAL)
    }

    pub fn is_focused(&self) -> bool {
        self.has(FOCUSED)
    }

    /// 能写字的地方。`None` 是没回答。
    pub fn can_type(&self) -> Option<bool> {
        self.role()?;
        Some(self.has(EDITABLE) && !self.has(READ_ONLY))
    }

    /// 是哪个进程的。
    pub fn pid(&self) -> Option<u32> {
        let who = &(self.program.as_str(),);
        let daemon = "org.freedesktop.DBus";
        bus()?.call(Some(daemon), "/org/freedesktop/DBus", Some(daemon), "GetConnectionUnixProcessID", who, PATIENCE).ok()
    }

    /// 软件自己报的名字。
    pub fn program_name(&self) -> Option<String> {
        let program = Self { program: self.program.clone(), path: ROOT.into() };
        let name: String = bus()?.get_property(&program.program, &program.path, NODE, "Name", PATIENCE).ok()?;
        (!name.is_empty()).then_some(name)
    }

    /// 有多少个字。
    pub fn length(&self) -> Option<i32> {
        self.number("CharacterCount")
    }

    pub fn caret(&self) -> Option<i32> {
        self.number("CaretOffset").filter(|at| *at >= 0)
    }

    /// 第 `from` 到第 `to` 个字。`to` 是 -1 时一直到最后。
    pub fn text(&self, from: i32, to: i32) -> Option<String> {
        self.ask(TEXT, "GetText", &(from, to))
    }

    /// 选中了第几个字到第几个字。`Some(None)` 是软件说没选中。
    pub fn selection(&self) -> Option<Option<(i32, i32)>> {
        let count: i32 = self.ask(TEXT, "GetNSelections", &())?;
        if count < 1 {
            return Some(None);
        }
        let (from, to): (i32, i32) = self.ask(TEXT, "GetSelection", &(0i32,))?;
        Some((from != to).then(|| (from.min(to), from.max(to))))
    }

    /// 请它选中这一截。答得不准，成没成要自己再看。
    pub fn select(&self, from: i32, to: i32) {
        if self.ask(TEXT, "SetSelection", &(0i32, from, to)) != Some(true) {
            let _: Option<bool> = self.ask(TEXT, "AddSelection", &(from, to));
        }
    }

    /// 选中的文字，嵌在里面的控件也算上。
    pub fn selected_text(&self) -> Option<String> {
        self.selected_spans().map(|spans| joined(&spans))
    }

    /// 全文，嵌在里面的控件也算上。
    pub fn whole_text(&self) -> Option<String> {
        let mut spans = Vec::new();
        self.collect(0, -1, false, false, &mut MOST_PARTS.clone(), &mut spans)?;
        Some(joined(&spans))
    }

    /// 选中的是哪几截。没选中就是空的。
    pub fn selected_spans(&self) -> Option<Vec<Span>> {
        let mut spans = Vec::new();
        if let Some((from, to)) = self.selection()? {
            self.collect(from, to, true, false, &mut MOST_PARTS.clone(), &mut spans)?;
        }
        Some(spans)
    }

    /// 网页编辑器里，一段是一个嵌进来的控件，一个链接也是，要一个个往里看。太多就算看不到。
    fn collect(&self, from: i32, to: i32, selected: bool, fresh: bool, left: &mut usize, spans: &mut Vec<Span>) -> Option<()> {
        let near = self.text(from, to)?;
        // 前面有几个嵌进来的，就从第几个数起。
        let mut index = if from > 0 && near.contains(EMBEDDED) { self.text(0, from)?.matches(EMBEDDED).count() as i32 } else { 0 };
        let (mut at, mut fresh) = (from, fresh);
        for piece in near.split_inclusive(EMBEDDED) {
            let text = piece.trim_end_matches(EMBEDDED);
            let length = text.chars().count() as i32;
            if length > 0 {
                spans.push(Span { element: self.clone(), from: at, to: at + length, text: text.to_owned(), fresh });
                fresh = false;
            }
            at += length;
            if text.len() == piece.len() {
                continue;
            }
            at += 1;
            *left = left.checked_sub(1)?;
            if let Some(part) = self.part(index) {
                // 一头一尾的那两段可能只选中了一半，它们自己知道。
                let some = if selected { part.selection().flatten() } else { None };
                let (from, to) = some.unwrap_or((0, -1));
                let block = !part.is_inline();
                let _ = part.collect(from, to, selected, fresh || block, left, spans);
                fresh = block;
            }
            index += 1;
        }
        Some(())
    }

    /// 夹在一行字里的，比如链接。别的都自成一段。
    fn is_inline(&self) -> bool {
        self.role().is_some_and(|role| INLINE.contains(&role))
    }

    /// 第 `index` 个嵌进来的控件。
    fn part(&self, index: i32) -> Option<Self> {
        let (link,): (Reference,) = self.ask("org.a11y.atspi.Hypertext", "GetLink", &(index,))?;
        let (part,): (Reference,) = Self::from(link).ask("org.a11y.atspi.Hyperlink", "GetObject", &(0i32,))?;
        Some(Self::from(part))
    }

    /// 光标真正所在的那一段。
    pub fn innermost(self) -> Self {
        let mut at = self;
        for _ in 0..12 {
            let Some(caret) = at.caret() else { return at };
            // 光标在一段的开头时，嵌进来的那个字在它后面；在末尾时，在它前面。
            let inside = [caret, caret - 1].into_iter().filter(|from| *from >= 0).find_map(|from| {
                let here = at.text(from, from + 1)?;
                if !here.starts_with(EMBEDDED) {
                    return None;
                }
                let index = if from > 0 { at.text(0, from)?.matches(EMBEDDED).count() as i32 } else { 0 };
                at.part(index).filter(|part| part.caret().is_some())
            });
            match inside {
                Some(part) if part != at => at = part,
                _ => return at,
            }
        }
        at
    }

    /// 这一段字在哪。`window`：坐标是相对窗口的，不是相对屏幕的。
    pub fn bounds(&self, from: i32, to: i32, window: bool) -> Option<Area> {
        self.area("GetRangeExtents", &(from, to, u32::from(window)))
    }

    pub fn character(&self, at: i32, window: bool) -> Option<Area> {
        self.area("GetCharacterExtents", &(at, u32::from(window)))
    }

    fn area<A: EncodeBody>(&self, question: &str, with: &A) -> Option<Area> {
        let (x, y, wide, tall): (i32, i32, i32, i32) = self.ask(TEXT, question, with)?;
        (tall > 0 && wide >= 0).then_some(Area { left: x, top: y, right: x.checked_add(wide)?, bottom: y.checked_add(tall)? })
    }
}
