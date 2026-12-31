//! 过目用的那张纸：右下角放上来，不抢键盘。上面是要紧的话，中间是中文，底下是墨条。

use std::ops::Range;
use std::time::{Duration, Instant};

use rune::{
    AnyWindowSpec, AppSpec, Color, Cx, Display, El, Key, KeyEvent, KeyPolicy, OverlayHandle, OverlayInput, OverlayLevel, OverlayOptions,
    OverlayPlacement, OverlaySpec, RunOptions, ScreenEdge, ScrollSpec, TextDecoration, TextEdit, TextStyle, Tx, WindowSpec, col, el, icon,
    row, text, text_input,
};

use super::tidy;
use crate::frame::{BAR, EDGE, GAP};
use crate::pen::{Look, Mark, Pen};
use crate::view::{BRUSH, Ink, KEYCAP, NIB, RED_ON_INK, SMALL, bar_text, bring_brush, button, ink_bar, ink_of};

pub const SIZE: (f32, f32) = (560.0, 660.0);
const PAD: f32 = 24.0;
/// 正文最高这么多，再长就滚。
const TALL: f32 = 340.0;
const BODY: TextStyle = TextStyle { line_height: 28.0, ..TextStyle::new(16.0, 400.0) };
const HEAD: TextStyle = TextStyle { line_height: 28.0, ..TextStyle::new(16.0, 600.0) };
const PLACE: TextStyle = TextStyle { line_height: 24.0, ..TextStyle::new(16.0, 600.0) };
/// 能点“发”以后，这么一会儿里的点击不算：多半是本来要点别的。
const STEADY: Duration = Duration::from_millis(700);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Send,
    /// 要改什么。
    Change(String),
    Stop,
}

pub struct Sheet {
    place: String,
    english: String,
    chinese: String,
    /// `chinese` 的哪几行是标题。
    heads: Vec<bool>,
    /// 中文讲完了。
    whole: bool,
    /// 替用户答应的、担保的。还没看完就是 `None`。
    marks: Option<Vec<Mark>>,
    /// 没讲成中文，或者没核对成。
    trouble: Option<String>,
    /// 在看英文。
    original: bool,
    wish: TextEdit,
    /// 从什么时候起能点“发”。
    ready: Option<Instant>,
    demo: bool,
    choose: Box<dyn Fn(Choice)>,
}

impl Sheet {
    pub fn new(place: String, english: String, demo: bool, choose: impl Fn(Choice) + 'static) -> Self {
        Self {
            place,
            english,
            chinese: String::new(),
            heads: Vec::new(),
            whole: false,
            marks: None,
            trouble: None,
            original: false,
            wish: TextEdit::new(""),
            ready: None,
            demo,
            choose: Box::new(choose),
        }
    }

    pub fn take(&mut self, look: Look) {
        match look {
            Look::SoFar(chinese) => (self.chinese, self.heads) = tidy(&chinese),
            Look::Whole(chinese) => {
                (self.chinese, self.heads) = tidy(&chinese);
                self.whole = true;
            }
            Look::Marks(marks) => {
                self.marks = Some(marks);
                self.ready = Some(Instant::now());
            }
            Look::Unmarked => {
                self.trouble = Some(t!("outgoing.unmarked").into());
                self.ready = Some(Instant::now());
            }
            // 讲不成中文也不能把人堵在这里：给看英文，自己定。
            Look::Failed(why) => {
                self.trouble = Some(t!("outgoing.untold", why = why));
                self.original = true;
                self.ready = Some(Instant::now());
            }
        }
    }

    /// 主要的那个按钮：打了字就是让它改，没打就是发。
    fn go(&mut self) {
        let wish = self.wish.text.trim();
        if !wish.is_empty() {
            (self.choose)(Choice::Change(wish.to_owned()));
        } else if self.ready.is_some_and(|since| since.elapsed() >= STEADY) {
            (self.choose)(Choice::Send);
        }
    }

    fn status(&self) -> &'static str {
        if self.whole { t!("outgoing.checking") } else { t!("outgoing.reading") }
    }
}

/// 开一个只有这张纸的程序。`then` 在界面建好以后跑，拿着纸的把手。
pub fn open(state: Sheet, then: impl FnOnce(OverlayHandle<Sheet>) + Send + 'static) {
    #[cfg(target_os = "linux")]
    rune::set_app_id(crate::brand::ID);
    rune::run_windows_with(RunOptions { accessory: true }, move |displays| -> Vec<AnyWindowSpec> {
        let mut app =
            AppSpec::without_init(crate::brand::name(), (320.0, 200.0), |_: &(), _| el()).with_state(()).keep_running().windowless();
        let spec = spec();
        #[cfg(target_os = "macos")]
        let spec = spec.on_created(|_| {
            platform::prepare();
            platform::keys_after_click();
        });
        app.handle().update(|state, tx| bring_brush(tx, state));
        let paper = app.overlay(spec, state);
        if let Some(display) = displays.iter().find(|display| display.primary).or(displays.first()) {
            paper.set_placement(Some(corner(taken(display))));
        }
        paper.show();
        then(paper);
        vec![WindowSpec::from_app("main", app).into()]
    });
}

/// 屏幕右边和底下，被程序坞、任务栏占了多少。Windows 上框架自己会让开。
fn taken(display: &Display) -> (f32, f32) {
    if cfg!(windows) { (0.0, 0.0) } else { gaps((display.position, display.size), display.work_area(), display.scale) }
}

type Area = ((i32, i32), (u32, u32));

fn gaps((from, size): Area, (start, room): Area, scale: f64) -> (f32, f32) {
    let gap = |from: i32, size: u32, start: i32, room: u32| {
        let gap = i64::from(from) + i64::from(size) - i64::from(start) - i64::from(room);
        (gap.max(0) as f64 / scale) as f32
    };
    (gap(from.0, size.0, start.0, room.0), gap(from.1, size.1, start.1, room.1))
}

fn corner((right, bottom): (f32, f32)) -> OverlayPlacement {
    OverlayPlacement::Edge { edge: ScreenEdge::Bottom, margin: bottom, align: rune::Align::End, inset: right }
}

pub fn spec() -> OverlaySpec<Sheet> {
    let spec = OverlaySpec::new("outgoing", SIZE, view);
    #[cfg(windows)]
    let spec = spec.renderer(rune::RendererKind::Cpu);
    spec.options(OverlayOptions {
        placement: Some(corner((0.0, 0.0))),
        input: OverlayInput::Regions,
        level: OverlayLevel::AboveOverlays,
        // 放上来时不要键盘，点了才给：用户可能正在别处打字，一个 Enter 就等于替他点了“发”。
        keys: KeyPolicy::OnDemand,
        ..OverlayOptions::default()
    })
    .macos_level(crate::UNDER_CANDIDATES)
    .on_key(key)
}

/// 讲成中文，标出要紧的话，一步一步画到纸上。返回标了几处。
pub fn look(paper: &OverlayHandle<Sheet>, pen: Option<&Pen>, english: &str) -> usize {
    let Some(pen) = pen else {
        paper.update(|sheet, _| sheet.take(Look::Failed(t!("outgoing.no_key"))));
        return 0;
    };
    let mut found = 0;
    pen.vet(english, &mut |look| {
        if let Look::Marks(marks) = &look {
            found = marks.len();
        }
        paper.update(move |sheet, _| sheet.take(look));
        true
    });
    found
}

fn key(sheet: &mut Sheet, event: &KeyEvent, _: &mut Tx) -> bool {
    match event.key {
        Key::Enter => sheet.go(),
        // 打了一半的先清掉，再按一次才是不发。
        Key::Escape if !sheet.wish.text.is_empty() => sheet.wish = TextEdit::new(""),
        Key::Escape => (sheet.choose)(Choice::Stop),
        _ => return false,
    }
    true
}

pub fn view(s: &Sheet, cx: &mut Cx<Sheet>) -> El {
    let ink = ink_of(cx);
    let keys = cx.window_focused();
    col().w_full().h_full().padding(EDGE).gap(GAP).justify_end().child(paper(s, &ink)).child(bar(s, keys))
}

fn paper(s: &Sheet, ink: &Ink) -> El {
    let edge = || el().w_full().h(1.0).fill(ink.line.alpha(0.6));
    col()
        .key("paper")
        .hit()
        .role("dialog")
        .label(s.place.as_str())
        .w_full()
        .radius(14.0)
        .fill(ink.paper)
        .border(1.0, ink.line)
        .shadow(10.0, 30.0, Color::BLACK.alpha(0.2))
        .child(head(s, ink))
        .children(verdict(s, ink))
        .child(edge())
        .child(
            col()
                .key(if s.original { "english" } else { "chinese" })
                .w_full()
                .min_h(BODY.line_height * 3.0 + 28.0)
                .max_h(TALL)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(16.0)
                .px(PAD)
                .py(14.0)
                .children(body(s, ink)),
        )
}

/// 发到哪，和“看英文”。
fn head(s: &Sheet, ink: &Ink) -> El {
    let label = if s.original { t!("outgoing.chinese") } else { t!("outgoing.original") };
    let turn = row()
        .key("turn")
        .hit()
        .role("button")
        .label(label)
        .shrink_by(0.0)
        .h(32.0)
        .px(12.0)
        .items_center()
        .radius(8.0)
        .hover_fill(ink.line.alpha(0.42))
        .on_press(|s: &mut Sheet| s.original = !s.original)
        .child(text(label).font(SMALL).color(ink.mute));
    let to = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(t!("outgoing.for")).font(TextStyle { line_height: 20.0, ..TextStyle::new(13.0, 400.0) }).color(ink.mute))
        .child(text(s.place.as_str()).key("place").font(PLACE).color(ink.text).w_full().truncate());
    row().w_full().pl(PAD).pr(12.0).pt(16.0).pb(12.0).gap(12.0).items_center().child(to).children((!s.chinese.is_empty()).then_some(turn))
}

/// 要紧的话先说：替用户答应了什么。长文里画在下面的红线可能要滚很久才看得到。
fn verdict(s: &Sheet, ink: &Ink) -> Option<El> {
    let list = col().key("verdict").w_full().px(PAD).pb(12.0).gap(2.0);
    if let Some(why) = &s.trouble {
        return Some(list.role("alert").child(text(why.as_str()).font(SMALL).color(ink.text).w_full().wrap()));
    }
    let marks = s.marks.as_ref()?;
    if marks.is_empty() {
        return Some(list.role("status").child(text(t!("outgoing.clear")).font(SMALL).color(ink.mute).w_full().wrap()));
    }
    let one = |(number, mark): (usize, &Mark)| {
        row()
            .key(format!("mark-{number}"))
            .w_full()
            .gap(10.0)
            .items_center()
            .child(text(mark.says.as_str()).font(TextStyle { line_height: 26.0, ..BRUSH }).color(ink.red_text).shrink_by(0.0))
            .child(text(&s.chinese[mark.range.clone()]).font(SMALL).color(ink.mute).min_w(0.0).truncate())
    };
    Some(list.role("alert").children(marks.iter().enumerate().map(one)))
}

/// 一行一行画。红线跟着字走，跨行也接得上。
fn body(s: &Sheet, ink: &Ink) -> Vec<El> {
    let shown = if s.original { &s.english } else { &s.chinese };
    let marks: Vec<Range<usize>> = s
        .marks
        .iter()
        .flatten()
        .filter_map(|mark| if s.original { place_of(shown, &mark.quote) } else { Some(mark.range.clone()) })
        .collect();
    let color = if s.original || s.whole { ink.text } else { ink.draft };
    let mut from = 0;
    let one = |(number, line): (usize, &str)| {
        let at = from;
        from += line.len() + 1;
        if line.is_empty() {
            return el().key(format!("line-{number}")).h(10.0);
        }
        let head = !s.original && s.heads.get(number) == Some(&true);
        let mut words = text(line).key(format!("line-{number}")).font(if head { HEAD } else { BODY }).color(color).w_full().wrap();
        for mark in &marks {
            let (start, end) = (mark.start.max(at), mark.end.min(at + line.len()));
            if start < end {
                let line = TextDecoration::underline(start - at..end - at).wavy().color(ink.red).thickness(1.6).offset(4.0);
                words = words.text_decoration(line);
            }
        }
        words
    };
    shown.split('\n').enumerate().map(one).collect()
}

fn place_of(text: &str, quote: &str) -> Option<Range<usize>> {
    let at = text.find(quote).filter(|_| !quote.is_empty())?;
    Some(at..at + quote.len())
}

/// 墨条。还在看的时候只能说“不发”，看完了才有“发”；一打字，“发”就变成“让它改”。
fn bar(s: &Sheet, keys: bool) -> El {
    let faint = Color::srgb(0xA3B0B7);
    let cap = |key| if keys { key } else { "" };
    let red = s.marks.as_ref().is_some_and(|marks| !marks.is_empty()) || s.whole && s.ready.is_none();
    let nib = icon(&NIB, 20.0).color(if red { Color::srgb(RED_ON_INK) } else { Color::WHITE });
    let field = || {
        text_input(&s.wish, TextStyle { line_height: 24.0, ..TextStyle::new(14.0, 400.0) })
            .key("wish")
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .py(10.0)
            .color(Color::WHITE)
            .caret(Color::WHITE, Color::srgb(0x445057))
            .placeholder(t!("outgoing.wish"), faint)
            .label(t!("outgoing.wish"))
            .on_edit(|s: &mut Sheet| &mut s.wish)
            .on_submit(|s: &mut Sheet, _| s.go())
            // 不然第一下 Esc 被输入框拿去，只是不再打字。
            .on_key_preview(|s: &mut Sheet, event, tx| event.key == Key::Escape && key(s, event, tx))
    };
    let middle = if s.ready.is_some() { field() } else { bar_text(s.status()).role("status").px(8.0).grow(1.0).min_w(0.0).truncate() };
    let stop = button(t!("outgoing.stop"), cap("Esc"), false).on_press(|s: &mut Sheet| (s.choose)(Choice::Stop));
    // 打了字就是要改，别的先收起来，把地方留给字。清掉字，“不发”又回来。
    let idle = s.wish.text.trim().is_empty();
    let go = if idle { t!("outgoing.send") } else { t!("outgoing.change") };
    ink_bar(nib)
        .w_full()
        .min_h(BAR)
        .child(middle)
        .children((s.demo && idle).then(|| text(t!("slip.demo")).font(KEYCAP).color(faint).shrink_by(0.0)))
        .children(idle.then_some(stop))
        .children(s.ready.is_some().then(|| button(go, cap("Enter"), true).on_press(Sheet::go)))
}

/// 截图用的几个画面。
pub const SCENES: &[(&str, fn(&mut Sheet))] = &[
    ("reading", |s| play(s, 1)),
    ("checking", |s| play(s, 2)),
    ("marks", |s| play(s, 3)),
    ("english", |s| {
        play(s, 3);
        s.original = true;
    }),
    ("change", |s| {
        play(s, 3);
        s.wish = TextEdit::new("周五那句去掉，别替我答应时间");
    }),
    ("clear", |s| {
        play(s, 2);
        s.take(Look::Marks(Vec::new()));
    }),
    ("trouble", |s| s.take(Look::Failed(crate::pen::Trouble::Offline.say()))),
];

fn play(s: &mut Sheet, steps: usize) {
    for look in crate::pen::demo_looks().into_iter().take(steps) {
        s.take(look);
    }
}

pub fn still() -> Sheet {
    Sheet::new(t!("outgoing.pr", repo = "yuehong136/jupen"), crate::pen::DEMO_OUTGOING.into(), false, |_| {})
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    fn sheet() -> (Sheet, Rc<RefCell<Vec<Choice>>>) {
        let chosen: Rc<RefCell<Vec<Choice>>> = Rc::default();
        let keep = chosen.clone();
        (Sheet::new("甲".into(), "It is done.".into(), false, move |choice| keep.borrow_mut().push(choice)), chosen)
    }

    #[test]
    fn the_paper_stays_clear_of_the_dock() {
        let screen = ((-1920, 40), (3840, 2160));
        // 菜单栏在上面，不碍事；程序坞在底下，或者在右边。像素是两倍的屏幕，让的是一半。
        assert_eq!(gaps(screen, ((-1920, 90), (3840, 1970)), 2.0), (0.0, 70.0));
        assert_eq!(gaps(screen, ((-1920, 90), (3700, 2110)), 2.0), (70.0, 0.0));
        assert_eq!(gaps(screen, screen, 2.0), (0.0, 0.0));
    }

    /// 刚能点的那一下多半是本来要点别的，不能就这么发出去。
    #[test]
    fn nothing_goes_out_by_accident() {
        let (mut s, chosen) = sheet();
        s.go();
        s.take(Look::Whole("做完了。".into()));
        s.go();
        s.take(Look::Marks(Vec::new()));
        s.go();
        assert!(chosen.borrow().is_empty(), "还没看就发了");
        s.ready = Instant::now().checked_sub(STEADY);
        s.go();
        assert_eq!(*chosen.borrow(), [Choice::Send]);
    }

    #[test]
    fn a_wish_is_never_mistaken_for_a_yes() {
        let (mut s, chosen) = sheet();
        s.take(Look::Marks(Vec::new()));
        s.ready = Instant::now().checked_sub(STEADY);
        s.wish = TextEdit::new("  语气软一点 ");
        s.go();
        assert_eq!(*chosen.borrow(), [Choice::Change("语气软一点".into())]);
    }

    /// 没网、没密钥时也看得到原文，自己能定。
    #[test]
    fn it_never_locks_the_user_out() {
        let (mut s, _) = sheet();
        s.take(Look::Failed("连不上"));
        assert!(s.original && s.ready.is_some());
    }

    #[test]
    fn every_demo_mark_lands_on_its_words() {
        let mut s = still();
        play(&mut s, 3);
        let marks = s.marks.as_ref().unwrap();
        assert_eq!(marks.len(), 2);
        assert!(marks.iter().all(|mark| s.chinese.get(mark.range.clone()).is_some() && place_of(&s.english, &mark.quote).is_some()));
    }
}
