//! 设置窗口。中间是一张真的纸，放着用户自己的一句话，改哪一项都当场在上面看到变化；右边一栏是现在的设定；
//! 最下面的墨条说一句就改。密钥没接好时，墨条先管接密钥。
//!
//! 墨线是用户的选择，朱线是 AI 的猜测和提议，两种线不混用。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use rune::{
    Align, AppHandle, Color, Cx, El, FileDialogOptions, FocusGroupAxis, HasPopup, Key, KeyEvent, LoginItemOptions, ScrollSpec, SecretInput,
    Side, TextDecoration, TextEdit, TextStyle, Tx, WindowBackdrop, col, el, icon, login_item, row, text, text_input,
};

use crate::combo::Combo;
use crate::ear::{State, here};
use crate::habits::{self, Pair};
#[cfg(windows)]
use crate::leave;
use crate::pen::{self, Pen, Trouble};
use crate::reader::Reader;
use crate::service::{OPENAI, Service};
use crate::setup::{AUDIENCES, Choice, LANGUAGES, Setup};
use crate::slip::{Kept, Phase, Press, Slip, Step, Task};
use crate::update::{self, Arrived, News};
use crate::view::{Ink, NIB, SMALL, ink_of, written};
use crate::wording::Wording;
use crate::{brand, install, logo, tray, vault};

pub mod first;
mod key;
mod prompts;
mod rail;
mod samples;
mod say;
mod who;

pub const SIZE: (f32, f32) = (900.0, 630.0);
/// 再小就排不下了。
pub const LEAST: (f32, f32) = (820.0, 560.0);
pub const TITLEBAR: f32 = 44.0;
/// 设置页最多列这么多条固定译法。
const MOST_TERMS: usize = 6;
/// 左右留白。
const MARGIN: f32 = 36.0;
/// 等用户按新的快捷键，最多等这么久。等的时候旧的不管用，不能一直等。
const RECORDING: Duration = Duration::from_secs(12);

pub const SENTENCE: TextStyle = TextStyle { line_height: 46.0, tracking: -0.2, ..TextStyle::new(25.0, 500.0) };
pub const FINE: TextStyle = TextStyle { line_height: 22.0, ..TextStyle::new(13.0, 400.0) };

/// 改了什么，要告诉调度线程。
pub enum Change {
    Pen(Option<Arc<Pen>>),
    Setup(Setup),
    /// 改了提示词。
    Wording(Wording),
    /// 正在等用户按新的快捷键，或者不等了。
    Recording(bool),
    /// 想换成这个快捷键。
    Hotkey(Combo),
    /// 把这一家的密钥删掉。
    DropKey(Service),
    /// 这条固定译法不要了。
    Forget(String),
    /// 不再记着这条要求，给的是整条。
    DropManner(String),
    /// 不再记着这个人。
    DropPerson(String),
    /// 写给 `reader` 时，照着用户自己写的这段的口气。
    LikeThis {
        reader: String,
        text: String,
    },
    /// 不再照着这段写。
    DropSample(String),
    /// 以后都这样译。
    Term(Pair),
    /// 以后写给 `reader` 都这样。
    Wish {
        reader: String,
        text: String,
    },
    /// 刚才说过的几句，现在就忘。
    ForgetRecent,
    /// 在这个软件里打开或关掉边打边译。
    Live(Pair, bool),
    /// 下载在本机听写的模型，或者不要了。
    Ears(bool),
}

/// 密钥走到哪一步了。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    /// 等用户粘贴。`refused`：刚贴的那把不对。
    Typing {
        refused: bool,
    },
    /// 几家的密钥长得一样，先问清楚是哪家的。空着就是全没认出来。
    Whose(&'static [&'static str]),
    /// 在浏览器里登录，等它回来。
    Browser,
    /// 正在验，同时写第一句。
    Checking,
    /// 密钥能用，还没选模型。
    Model,
    Good,
    /// 能用，但没能存下来，重启后要重填。
    Unsaved,
    /// 问一句再删。
    Forgetting,
    Trouble(Trouble),
}

/// 从下面拉出来的一格：平时收着，右边只写有多少。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shelf {
    Memory,
    Live,
    Ears,
    /// 新版改了什么。
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Blank {
    Language,
    Audience,
}

impl Blank {
    fn key(self) -> &'static str {
        match self {
            Self::Language => "language",
            Self::Audience => "audience",
        }
    }

    fn all(self) -> &'static [Choice] {
        match self {
            Self::Language => &LANGUAGES,
            Self::Audience => &AUDIENCES,
        }
    }

    fn of(self, setup: &mut Setup) -> &mut &'static Choice {
        match self {
            Self::Language => &mut setup.language,
            Self::Audience => &mut setup.audience,
        }
    }
}

pub struct Settings {
    setup: Setup,
    pub link: Link,
    /// 正在粘贴的密钥。取走以后，内存里的这份马上擦掉。
    key: SecretInput,
    /// 正要接的是哪家。验过了才写进设置。
    aim: Service,
    /// 正在验一把新的。
    proving: bool,
    /// 密钥对方认了，能用这么多个模型。
    proof: Option<usize>,
    /// 登录的网页，浏览器没弹出来可以再打开。
    page: String,
    /// 什么时候动的笔，和过了多久写出第一个字。
    began: Option<Instant>,
    pace: Option<Duration>,
    /// 试写的那句中文。
    line: TextEdit,
    sample: Slip,
    /// 纸上这句是真写出来的，不是示例。
    real: bool,
    /// 写完之后又改了设定。
    stale: bool,
    pen: Option<Arc<Pen>>,
    open: Option<Blank>,
    pub at_login: bool,
    /// 装在哪个文件夹。没装过的是 `None`。
    pub home: Option<PathBuf>,
    /// 正在往别的文件夹搬。
    relocating: bool,
    /// 在系统里登记用的名字。
    pub id: &'static str,
    /// 记住的固定译法，和存它们的文件。
    pub terms: Vec<Pair>,
    /// 记住的要求：（整条，给用户看的话）。
    pub manners: Vec<Pair>,
    /// 说给过谁。
    pub people: Vec<Reader>,
    /// 用户自己写过的英文：（写给谁，那段英文）。
    pub samples: Vec<Pair>,
    /// 还记着刚才说过的几句。
    pub recent: usize,
    /// 正在教它一段。
    teaching: Option<samples::Teaching>,
    pub terms_file: Option<PathBuf>,
    /// 在哪些软件里边打边译，和最近用过、还没打开的：（程序名，给人看的名字）。
    pub live: Vec<Pair>,
    pub nearby: Vec<Pair>,
    /// 新版到哪一步了。
    pub news: News,
    /// 正在换上，马上就重新打开。
    switching: bool,
    /// 刚换上的这一版，用户还没看过改了什么。
    pub arrived: Option<Arrived>,
    /// 新版备好了却没换，上次是因为什么。
    held: Option<&'static str>,
    /// 纸条上没写进去的那句话，和纸条共用。
    pub kept: Kept,
    /// 要用户知道的一件事，比如快捷键被占用了。
    pub notice: Option<String>,
    /// Mac 上还差的那一步。办好以前一直说着，别的提示来了也不盖掉它。
    pub missing: Option<&'static str>,
    /// 从什么时候开始等用户按新的快捷键。
    recording: Option<Instant>,
    /// 拉开了哪一格。
    shelf: Option<Shelf>,
    /// 接好了，用户又点开来换或删。
    keying: bool,
    saying: say::Saying,
    /// 正在换谁来写，和填的地址、模型。
    moving: bool,
    address: TextEdit,
    model: TextEdit,
    /// 哪家的清单，和里面的模型。
    models: (&'static str, Vec<String>),
    /// 用的提示词，和正在改的。
    pub wording: Wording,
    editing: Option<prompts::Editing>,
    /// 填的哪里不对。
    wrong: Option<&'static str>,
    /// 第一次打开，走到哪一步了。
    pub first: Option<first::Stage>,
    /// 第几次试写，旧的写到一半就停。
    turn: Arc<AtomicU64>,
    /// 后台线程靠它把结果交回来。
    pub me: Option<AppHandle<Settings>>,
    tell: Box<dyn Fn(Change)>,
}

impl Settings {
    pub fn new(setup: Setup, tell: impl Fn(Change) + 'static) -> Self {
        Self {
            setup,
            link: Link::Typing { refused: false },
            key: SecretInput::empty().single_line(),
            aim: setup.service,
            proving: false,
            proof: None,
            page: String::new(),
            began: None,
            pace: None,
            line: TextEdit::new(pen::DEMO_SOURCE),
            sample: example(),
            real: false,
            stale: false,
            pen: None,
            open: None,
            at_login: false,
            home: None,
            relocating: false,
            id: brand::ID,
            terms: Vec::new(),
            manners: Vec::new(),
            people: Vec::new(),
            samples: Vec::new(),
            recent: 0,
            teaching: None,
            terms_file: None,
            live: Vec::new(),
            nearby: Vec::new(),
            news: News::default(),
            switching: false,
            arrived: None,
            held: None,
            kept: Kept::default(),
            notice: None,
            missing: None,
            recording: None,
            shelf: None,
            keying: false,
            saying: say::Saying::default(),
            moving: false,
            address: TextEdit::new(""),
            model: TextEdit::new(""),
            models: Default::default(),
            wording: Wording::default(),
            editing: None,
            wrong: None,
            first: None,
            turn: Arc::default(),
            me: None,
            tell: Box::new(tell),
        }
    }

    /// 接好 AI 了。
    pub fn has_pen(&self) -> bool {
        self.pen.is_some()
    }

    /// 启动时从系统里读到的密钥。
    pub fn found(&mut self, pen: Option<Arc<Pen>>) {
        self.pen = pen;
        self.link = self.settled();
    }

    /// 快捷键占上了哪个。换了就记下来。
    pub fn bound(&mut self, got: Option<Combo>, notice: Option<String>) {
        self.notice = notice;
        if let Some(got) = got.filter(|got| *got != self.setup.hotkey) {
            self.setup.hotkey = got;
            (self.tell)(Change::Setup(self.setup));
        }
    }

    fn record(&mut self, on: bool) {
        if on == self.recording.is_some() {
            return;
        }
        let began = on.then(Instant::now);
        self.recording = began;
        (self.tell)(Change::Recording(on));
        if let (true, Some(me)) = (on, self.me.clone()) {
            thread::spawn(move || {
                thread::sleep(RECORDING);
                me.update(move |s, _| {
                    if s.recording == began {
                        // 被别的软件占着的组合，按了也传不到这里来。
                        s.notice = Some(t!("combo.silent").into());
                        s.record(false);
                    }
                });
            });
        }
    }

    /// 等新的快捷键时，按什么都归它。
    fn pressed(&mut self, event: &KeyEvent) -> bool {
        if self.recording.is_none() {
            return false;
        }
        match Combo::pressed(event) {
            _ if event.key == Key::Escape => {
                self.notice = None;
                self.record(false);
            }
            Ok(combo) if combo == self.setup.hotkey => {
                self.notice = None;
                self.record(false);
            }
            Ok(combo) => {
                (self.recording, self.notice) = (None, None);
                (self.tell)(Change::Hotkey(combo));
            }
            Err(why) => self.notice = Some(why.into()),
        }
        true
    }

    /// 用现在的设定重写一遍。
    fn again(&mut self) {
        if let Some(pen) = self.pen.clone().filter(|_| self.link != Link::Checking) {
            self.write(pen, None);
        }
    }

    /// 试写一句。`fresh`：这个密钥还没存过，写出第一个字就说明能用，马上存。
    fn write(&mut self, pen: Arc<Pen>, mut fresh: Option<String>) {
        if pen.service().model.is_empty() {
            return self.list_models(pen, fresh);
        }
        if self.line.text.trim().is_empty() {
            self.line = TextEdit::new(pen::DEMO_SOURCE);
        }
        let source = self.line.text.trim().to_owned();
        self.sample.begin(source.clone());
        (self.real, self.stale) = (true, false);
        (self.began, self.pace) = (Some(Instant::now()), None);
        let turn = self.turn.fetch_add(1, Ordering::SeqCst) + 1;
        if fresh.is_some() {
            self.prove(pen.clone(), turn);
        }
        let Some(me) = self.me.clone() else { return };
        let now = self.turn.clone();
        let (setup, trial) = self.trial();
        let samples = crate::samples::pick(&self.samples, setup.audience.id());
        thread::spawn(move || {
            let hand = &mut |step: Step| {
                if now.load(Ordering::SeqCst) != turn {
                    return false;
                }
                // 密钥本身不对才不存；没余额、断网这些，充值或联网后还能用它。
                let bad = step == Step::Failed(Trouble::BadKey);
                let works = !bad && step != Step::Failed(Trouble::NoScope);
                let saved = fresh.take_if(|_| works).is_none_or(|key| vault::save(pen.service(), &key).is_ok());
                let (now, pen) = (now.clone(), pen.clone());
                me.update_if(move |s, tx| {
                    let wanted = now.load(Ordering::SeqCst) == turn;
                    if wanted {
                        if bad && s.proving {
                            s.refused(tx);
                            return true;
                        }
                        if works && s.link == Link::Checking {
                            s.connected(pen, saved);
                        }
                        s.step(step);
                    }
                    wanted
                });
                true
            };
            pen.write(&Task { source, samples, ..trial }, setup, hand);
        });
    }

    fn step(&mut self, step: Step) {
        let why = if let Step::Failed(why) = step { Some(why) } else { None };
        if let Step::Draft(_) = step {
            self.pace = self.pace.or(self.began.map(|began| began.elapsed()));
        }
        self.sample.take(step);
        if let (Some(why), Phase::Told { .. }) = (why, &self.sample.phase) {
            self.link = Link::Trouble(why);
            self.show_example();
        }
    }

    fn show_example(&mut self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
        self.sample = example();
        self.line = TextEdit::new(pen::DEMO_SOURCE);
        (self.real, self.stale) = (false, false);
    }

    fn choose(&mut self, blank: Blank, choice: &'static Choice) {
        self.open = None;
        let slot = blank.of(&mut self.setup);
        if *slot == choice {
            return;
        }
        *slot = choice;
        (self.tell)(Change::Setup(self.setup));
        // 纸上是用户自己的话，就当场照新的重写。
        self.stale = self.real;
        if self.real {
            self.again();
        }
    }

    /// 多读屏幕上的字，都要用户自己打开。打开时说清楚读什么、发给谁。
    fn toggle_looks(&mut self) {
        self.setup.looks = !self.setup.looks;
        let whose = self.whose(t!("look.whose", host = self.setup.service.host()));
        self.notice = self.setup.looks.then(|| t!("look.on", whose = whose));
        (self.tell)(Change::Setup(self.setup));
    }

    fn toggle_learns(&mut self) {
        self.setup.learns = !self.setup.learns;
        let whose = self.whose(t!("learn.whose", host = self.setup.service.host()));
        self.notice = self.setup.learns.then(|| t!("learn.on", whose = whose));
        (self.tell)(Change::Setup(self.setup));
    }

    /// 用本机的模型，字就不出这台电脑，不用说发给谁。
    fn whose(&self, sent: String) -> String {
        if self.setup.service.is_local() { String::new() } else { sent }
    }

    /// 换上备好的新版：核对、改名、启动它，然后自己退出。
    pub fn switch_over(&mut self) {
        self.renew(&["--open"]);
    }

    /// 趁用户不在换上，回答换没换。`desk` 是纸条那头还有什么没了结。为什么没换记在日志里，免得一直不换也没人知道。
    pub fn switch_unseen(&mut self, desk: Option<&'static str>) -> bool {
        if update::by_hand() || !matches!(self.news, News::Ready(_)) {
            return false;
        }
        let holds = desk.or_else(|| self.holds());
        if let Some(why) = holds.filter(|_| holds != self.held) {
            log!("新版备好了，先不换：{why}");
        }
        self.held = holds;
        if holds.is_none() {
            self.renew(&[update::UNSEEN]);
        }
        holds.is_none()
    }

    /// 这时换新版会打断或弄丢什么。
    fn holds(&self) -> Option<&'static str> {
        let settled = matches!(self.link, Link::Good | Link::Typing { .. });
        let all = [
            // 最小化、被别的窗口盖住，都还是开着。
            (self.me.as_ref().is_some_and(|me| me.is_visible()), "设置窗口开着"),
            (self.relocating, "正在搬家"),
            (self.proving || !settled, "密钥还没弄好"),
            (!self.kept.is_empty(), "有话没写进去"),
        ];
        all.into_iter().find_map(|(holds, why)| holds.then_some(why))
    }

    /// 看过了，上一版可以删了。
    fn got_it(&mut self) {
        self.arrived = None;
        thread::spawn(update::seen);
    }

    fn go_back(&mut self) {
        let Some(me) = self.me.clone().filter(|_| !self.switching) else { return };
        self.switching = true;
        thread::spawn(move || match update::go_back() {
            Ok(()) => me.quit(),
            Err(why) => drop(me.update(move |s, _| (s.switching, s.arrived, s.notice) = (false, None, Some(why.into())))),
        });
    }

    fn renew(&mut self, more: &'static [&'static str]) {
        let News::Ready(release) = self.news.clone() else { return };
        let Some(me) = self.me.clone().filter(|_| !self.switching) else { return };
        self.switching = true;
        let paused = tray::paused().then_some(update::PAUSED);
        let more: Vec<&str> = more.iter().copied().chain(paused).collect();
        thread::spawn(move || match update::switch(&release, &more) {
            Ok(true) => me.quit(),
            Ok(false) => {
                me.update(|s, _| s.switching = false);
            }
            Err(why) => drop(me.update(move |s, _| (s.switching, s.news) = (false, News::Failed(why)))),
        });
    }

    /// 搬到用户选的文件夹，从那里重新打开。
    fn relocate(&mut self, picked: PathBuf) {
        let Some(me) = self.me.clone().filter(|_| !self.relocating && !self.switching) else { return };
        (self.relocating, self.notice) = (true, None);
        thread::spawn(move || match install::move_to(&picked) {
            Ok(()) => me.quit(),
            Err(why) => drop(me.update(move |s, _| (s.relocating, s.notice) = (false, Some(why)))),
        });
    }

    fn toggle_login(&mut self) {
        self.at_login = !self.at_login;
        let wanted = self.at_login;
        let Some(me) = self.me.clone() else { return };
        let id = self.id;
        thread::spawn(move || {
            let result = login_item::set_enabled_with(wanted, &login(id));
            me.update(move |s, _| {
                s.at_login = result.is_ok_and(|status| status.is_enabled());
                s.notice = (wanted && !s.at_login).then(|| login_refused().into());
            });
        });
    }
}

fn login_refused() -> &'static str {
    if cfg!(windows) {
        t!("settings.login.windows")
    } else if cfg!(target_os = "macos") {
        t!("settings.login.mac")
    } else {
        t!("settings.login.linux")
    }
}

/// 开机启动那一项。自动测试有自己的名字，不动用户的。
pub fn login(id: &str) -> LoginItemOptions {
    LoginItemOptions::new().app_id(id).display_name(brand::NAME)
}

/// 还没接上密钥时，纸上先放一句示例。
fn example() -> Slip {
    let mut slip = Slip::new(false, false, crate::slip::Kept::default(), |_| {});
    slip.begin(pen::DEMO_SOURCE.into());
    slip.take(Step::Final(pen::DEMO_FINAL.into()));
    slip.take(pen::demo_back(pen::DEMO_FINAL));
    slip.take(Step::Guesses(pen::demo_guesses()));
    slip.fresh.clear();
    slip
}

/// 窗口一出来，光标就在最下面的框里：没接密钥就直接粘贴，接好了就直接说要改什么。
pub fn shown(s: &mut Settings, tx: &mut Tx) {
    if s.first.is_none() {
        tx.focus_when_shown(if s.link == Link::Good && !s.keying { "say" } else { "key" }, false);
    }
}

/// 没有别的东西要 Esc 时，Esc 收起窗口。
pub fn key(s: &mut Settings, event: &KeyEvent, tx: &mut Tx) -> bool {
    // 有的桌面要等接好密钥才占得住快捷键，窗口开着时自己先认。
    let pressed = event.mods.alt && matches!(&event.key, Key::Text(text) if text.eq_ignore_ascii_case("e"));
    if s.first == Some(first::Stage::Stroke) && (pressed || event.key == Key::Enter) {
        s.first_stroke(tx);
        return true;
    }
    // 右边标着红的时候，光标不在按钮上也认。
    if event.key == Key::Enter && !s.offered().is_empty() {
        s.agree();
        tx.focus("say", false);
        return true;
    }
    let escape = event.key == Key::Escape;
    if escape && !s.saying.words.text.is_empty() {
        // 打了一半不要了，先清空，再按才关窗口。
        s.quiet();
        tx.focus("say", false);
    } else if escape {
        tx.close_window();
    }
    escape
}

pub fn view(s: &Settings, cx: &mut Cx<Settings>) -> El {
    let ink = ink_of(cx);
    // Rune 照 Mac 的习惯，只有空格能按下选中的按钮。Windows 上 Enter 也要行。
    cx.press_on_return();
    // 系统给了云母，就让桌面的颜色透上来。
    let ground = if cx.window_backdrop() == WindowBackdrop::None { ink.desk } else { Color::TRANSPARENT };
    let page = col().w_full().h_full().fill(ground).child(titlebar(cx.titlebar_inset(), &ink));
    if let Some(stage) = s.first {
        return page.child(first::view(s, stage, &ink)).children(s.moving.then(|| risen(who::view(s))));
    }
    let left = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(14.0)
        .child(headline(s, &ink))
        .child(sheet(s, &ink))
        .children(s.notice.clone().map(|notice| text(notice).font(SMALL).color(ink.text).role("alert").w_full().wrap()))
        .child(fine_print(s, &ink));
    let body = row().w_full().gap(36.0).items_start().child(left).child(rail::view(s, &ink));
    let service = s.setup.service;
    // 密钥没接好时先说密钥，别的都要等它。
    let settled = s.link == Link::Good && !s.keying;
    page.child(
        // 语言长、字多的时候放不下，中间这段能滚动，墨条始终看得见。
        col()
            .key("page")
            .w_full()
            .grow(1.0)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(16.0)
            .px(MARGIN)
            .pt(4.0)
            .pb(16.0)
            .gap(14.0)
            .children(news(s, &ink))
            // 不允许就什么都做不了，放在最上面，别让墨条挡住。
            .children(missing(s, &ink))
            .child(body),
    )
    .child(row().w_full().px(MARGIN).pb(24.0).child(if settled { say::view(s) } else { key::view(s) }))
    .children(s.open.map(|blank| choices(s, blank)))
    .children(s.shelf.filter(|_| s.teaching.is_none()).map(|shelf| risen(shelf_view(s, shelf))))
    .children(s.moving.then(|| risen(who::view(s))))
    .children(s.editing.as_ref().map(|editing| risen(prompts::view(editing))))
    .children(s.teaching.as_ref().map(|teaching| risen(samples::view(teaching, (!service.is_local()).then(|| service.host())))))
}

/// 怎么用，一句话。快捷键就在这句里换。
fn headline(s: &Settings, ink: &Ink) -> El {
    let mut keycap = Some(rail::keycap(s, ink));
    let more = if s.setup.service.hears() { t!("settings.how_talk") } else { t!("settings.how") };
    col()
        .w_full()
        .child(flow(t!("settings.say.write"), ink, |_| keycap.take()))
        .child(text(more).font(FINE).color(ink.mute).w_full().wrap())
}

/// 版本的事只占一行：新版备好了，或者刚换上。改了什么，点开看。
fn news(s: &Settings, ink: &Ink) -> Option<El> {
    let strip = |key: &'static str, title: String| {
        row()
            .key(key)
            .role("status")
            .w_full()
            .h(40.0)
            .pl(14.0)
            .pr(4.0)
            .gap(4.0)
            .items_center()
            .radius(20.0)
            .fill(ink.paper)
            .border(1.0, ink.line)
            .child(text(title).font(FINE).color(ink.text).grow(1.0).min_w(0.0).truncate())
    };
    let notes = || small("notes", t!("update.what"), ink).on_press(|s: &mut Settings| s.shelf = Some(Shelf::Notes));
    let quick = |key, label| pill(key, label, ink).h(32.0);
    if let News::Ready(release) = &s.news {
        let strip =
            strip("fresh", t!("update.fresh_later", version = release.name(), state = update::state(), otherwise = update::otherwise()));
        return Some(if s.switching {
            strip.child(waiting(t!("update.switching"), ink))
        } else {
            strip.child(notes()).child(quick("switch", update::act()).on_press(|s: &mut Settings| s.switch_over()))
        });
    }
    let arrived = s.arrived.as_ref()?;
    let strip = strip("arrived", t!("update.arrived", version = arrived.name));
    Some(if s.switching {
        strip.child(waiting(t!("update.going_back"), ink))
    } else {
        strip.child(notes()).child(quick("got-it", t!("update.ok")).on_press(|s: &mut Settings| s.got_it()))
    })
}

/// 拉出来的一格，画在墨色面板上。
fn shelf_view(s: &Settings, shelf: Shelf) -> El {
    let ink = crate::view::ink(true);
    let (key, label, from) = match shelf {
        Shelf::Memory => ("shelf-memory", t!("rail.memory"), "memory"),
        Shelf::Live => ("shelf-live", t!("rail.live"), "live"),
        Shelf::Ears => ("shelf-ears", t!("rail.ears"), "ears"),
        Shelf::Notes => ("shelf-notes", t!("update.what"), "notes"),
    };
    let inside = match shelf {
        Shelf::Memory => terms(s, &ink),
        Shelf::Live => live(s, &ink),
        Shelf::Ears => ears(s, &ink),
        Shelf::Notes => changes(s, &ink),
    };
    let close = |s: &mut Settings| s.shelf = None;
    let back = (shelf == Shelf::Notes && s.arrived.is_some() && !matches!(s.news, News::Ready(_)))
        .then(|| crate::view::button(t!("update.go_back"), "", false).on_press(|s: &mut Settings| (s.shelf = None, s.go_back()).1));
    let head = text(label).font(TextStyle { line_height: 26.0, ..TextStyle::new(16.0, 500.0) }).color(Color::WHITE);
    let act = (shelf == Shelf::Ears).then(ears_act).flatten();
    // 有要紧的事可点时，“好”退一步。
    let leads = act.is_some() && here::state() == State::Missing;
    let done = crate::view::button(t!("shelf.close"), "Esc", !leads).on_press(close);
    panel(key, label, from, close)
        .child(col().w_full().px(12.0).pt(10.0).gap(12.0).max_h(360.0).scroll(ScrollSpec::default()).child(head).child(inside))
        .child(row().w_full().justify_end().gap(4.0).children(back).children(act).child(done))
}

/// `lights`：Mac 窗口左上角那三个按钮占到哪里。别的系统上是 0。
fn titlebar(lights: f32, ink: &Ink) -> El {
    row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR)
        .pl(16_f32.max(lights + 10.0))
        .gap(8.0)
        .items_center()
        .window_drag()
        .child(icon(&NIB, 16.0).color(ink.text))
        .child(text(brand::name()).font(FINE).color(ink.mute))
}

/// 把一句话排开：字是字，空是能点的词。太长就折行，词后面的标点跟着词走，不会单独掉到下一行。
fn flow(words: &'static str, ink: &Ink, mut fill: impl FnMut(&str) -> Option<El>) -> El {
    /// 西文词与词之间空这么多。
    const SPACE: f32 = 6.5;
    /// 能点的词自己两边留了 4 的空，少补一点。
    const BESIDE: f32 = 2.5;
    let say = |words: &'static str| text(words).font(SENTENCE).color(ink.text);
    let line = |words: &'static str| {
        let mut items: Vec<El> = Vec::new();
        // 刚放下的能点的词。等看过后面跟的是不是标点，再一起放进去。
        let mut held: Option<El> = None;
        for part in rune_i18n::parts(words) {
            match part {
                rune_i18n::Part::Arg(name) => {
                    items.extend(held.take());
                    held = fill(name);
                }
                rune_i18n::Part::Text(mut words) => {
                    if let Some(word) = held.take() {
                        let end = words.find(|c: char| c.is_alphanumeric() || c.is_whitespace()).unwrap_or(words.len());
                        let (mark, rest) = words.split_at(end);
                        // 西文的标点窄，要贴着词；中文的标点自己带着空。
                        let near = if mark.is_ascii() { -3.0 } else { 0.0 };
                        let word = row().items_baseline().child(word).children((!mark.is_empty()).then(|| say(mark).ml(near)));
                        let gap = if mark.is_empty() { BESIDE } else { SPACE };
                        items.push(if rest.starts_with(' ') { word.mr(gap) } else { word });
                        words = rest.trim_start();
                    }
                    for piece in words.split_inclusive(' ') {
                        let (word, last) = (piece.trim_end(), piece.len() == words.len() || words.ends_with(piece));
                        let gap = if word.len() == piece.len() {
                            0.0
                        } else if last {
                            BESIDE
                        } else {
                            SPACE
                        };
                        items.push(say(word).mr(gap));
                    }
                }
            }
        }
        items.extend(held);
        row().w_full().flex_wrap().items_baseline().children(items)
    };
    col().w_full().children(words.lines().map(line))
}

/// 要用户点一下的事：左边说清楚，右边是按钮。
fn card(key: &'static str, ink: &Ink) -> El {
    row().key(key).w_full().pl(20.0).pr(12.0).py(12.0).gap(16.0).items_center().radius(10.0).fill(ink.paper).border(1.0, ink.line)
}

fn pill(key: &'static str, label: &'static str, ink: &Ink) -> El {
    el().key(key)
        .hit()
        .role("button")
        .focusable(true)
        .focus_ring(2.0, 2.0, ink.text)
        .shrink_by(0.0)
        .px(16.0)
        .h(36.0)
        .items_center()
        .radius(18.0)
        .fill(ink.text)
        .hover_fill(ink.text.alpha(0.85))
        .child(text(label).font(SMALL).color(ink.desk))
}

/// Mac 上还差的那一步：说清去哪里点，旁边就是去那里的按钮。
fn missing(s: &Settings, ink: &Ink) -> Option<El> {
    let words = text(s.missing?).font(SMALL).color(ink.text).grow(1.0).min_w(0.0).wrap();
    let go = pill("allow", t!("remedy.open"), ink).on_press(|_: &mut Settings| crate::open_access_page());
    Some(card("missing", ink).role("alert").child(words).child(go))
}

fn waiting(words: &'static str, ink: &Ink) -> El {
    text(words).font(FINE).color(ink.mute).role("status").px(14.0)
}

/// 改了什么，一条一行。写更新日志用的反引号不给用户看。
fn changes(s: &Settings, ink: &Ink) -> El {
    let notes = match (&s.news, &s.arrived) {
        (News::Ready(release), _) => &release.notes[..],
        (_, Some(arrived)) => &arrived.notes[..],
        _ => &[],
    };
    let line = |words: String| {
        row()
            .w_full()
            .gap(10.0)
            .child(text("·").font(SMALL).color(ink.mute))
            .child(text(words).font(SMALL).color(ink.text).grow(1.0).min_w(0.0).wrap())
    };
    let none = notes.is_empty().then(|| line(t!("settings.small_fixes").into()));
    col().w_full().gap(6.0).children(none).children(notes.iter().map(|note| line(note.replace('`', ""))))
}

fn small(key: &'static str, label: &'static str, ink: &Ink) -> El {
    el().key(key)
        .hit()
        .role("button")
        .focusable(true)
        .focus_ring(2.0, 0.0, ink.text)
        .shrink_by(0.0)
        .px(6.0)
        .radius(8.0)
        .hover_fill(ink.line.alpha(0.45))
        .child(text(label).font(FINE).color(ink.text))
}

/// 选项摆在一条小墨条上，紧贴着那个词。方向键移动，Enter 选，Esc 收起。
fn choices(s: &Settings, blank: Blank) -> El {
    let mut setup = s.setup;
    let now: &'static Choice = blank.of(&mut setup);
    let option = |choice: &'static Choice| {
        let on = choice == now;
        let (ground, ink) = if on { (Color::WHITE, 0x14191C) } else { (Color::TRANSPARENT, 0xEEF2F4) };
        // 打开时焦点落在当前这项上，方向键从这里开始走。
        let row = if on { row().autofocus() } else { row() };
        row.key(choice.name)
            .hit()
            .role("menuitemradio")
            .checked(on)
            .label(choice.label())
            .focusable(true)
            .focus_ring(2.0, -4.0, Color::srgb(0xA3B0B7))
            .h(40.0)
            .px(14.0)
            .items_center()
            .radius(20.0)
            .fill(ground)
            .hover_fill(if on { Color::WHITE } else { Color::srgb(0x2A3338) })
            .on_press(move |s: &mut Settings| s.choose(blank, choice))
            .child(text(choice.label()).font(TextStyle::new(14.0, if on { 500.0 } else { 400.0 })).color(Color::srgb(ink)))
    };
    row()
        .key("choices")
        .role("menu")
        .hit()
        .anchored(blank.key(), Side::Bottom, Align::Center, 4.0)
        .modal(true, |s: &mut Settings| s.open = None)
        .focus_group()
        .focus_group_axis(FocusGroupAxis::Both)
        .focus_return(blank.key())
        .padding(4.0)
        .gap(2.0)
        .radius(24.0)
        .fill(Color::srgb(0x14191C))
        .border(1.0, Color::srgb(0x445057))
        .shadow(8.0, 24.0, Color::BLACK.alpha(0.28))
        .children(blank.all().iter().map(option))
}

/// 大一点的面板从墨条的位置长上来，和它一样宽。贴着词往下开，会伸到窗口外面。
fn risen(panel: El) -> El {
    col().absolute(0.0, 0.0).w_full().h_full().px(MARGIN).pb(24.0).justify_end().child(panel)
}

/// 一块墨色面板。关掉以后，焦点回到打开它的那个词。
fn panel(key: &'static str, label: &'static str, from: &'static str, close: fn(&mut Settings)) -> El {
    col()
        .key(key)
        .role("dialog")
        .label(label)
        .hit()
        .modal(true, close)
        .focus_return(from)
        .w_full()
        .padding(8.0)
        .gap(8.0)
        .radius(26.0)
        .fill(Color::srgb(0x14191C))
        .border(1.0, Color::srgb(0x445057))
        .shadow(8.0, 24.0, Color::BLACK.alpha(0.28))
}

/// 面板里的一格：左边写着是什么，右边填。
fn field(
    name: &'static str,
    key: &'static str,
    hint: &'static str,
    edit: &TextEdit,
    pick: fn(&mut Settings) -> &mut TextEdit,
    done: fn(&mut Settings),
) -> El {
    let faint = Color::srgb(0xA3B0B7);
    row()
        .w_full()
        .h(40.0)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .radius(10.0)
        .fill(Color::srgb(0x2A3338))
        .child(text(name).font(FINE).color(faint).min_w(28.0))
        .child(
            text_input(edit, SMALL)
                .key(key)
                .grow(1.0)
                .min_w(0.0)
                .color(Color::WHITE)
                .caret(Color::WHITE, Color::srgb(0x445057))
                .placeholder(hint, faint)
                .label(name)
                .select_all_on_focus(true)
                .on_edit(pick)
                .on_submit(move |s: &mut Settings, _| done(s)),
        )
}

/// 一张真的纸条：中文能改，按 Enter 就写，朱批能点。
fn sheet(s: &Settings, ink: &Ink) -> El {
    let status = match (&s.sample.phase, s.real, s.stale) {
        (_, false, _) if s.setup.is_english() => t!("sample.example"),
        (_, false, _) => t!("sample.english"),
        (Phase::Draft, ..) => t!("sample.draft"),
        (Phase::Polishing, ..) => t!("sample.polish"),
        (Phase::Marking, ..) => t!("sample.mark"),
        (_, _, true) => t!("sample.changed"),
        _ => t!("sample.yours"),
    };
    let source = text_input(&s.line, TextStyle { line_height: 28.0, ..TextStyle::new(16.0, 400.0) })
        .key("line")
        .grow(1.0)
        .color(ink.text)
        .caret(ink.text, ink.select)
        .placeholder(t!("sample.hint"), ink.draft)
        .label(t!("sample.label"))
        .on_edit(|s: &mut Settings| &mut s.line)
        .on_submit(|s: &mut Settings, _| s.again());
    // 对方读到的是什么，写在最下面，和纸条上一样。
    let back = (s.sample.phase == Phase::Ready && !s.sample.back.is_empty()).then(|| {
        let lead = t!("slip.lead");
        let words = text(format!("{lead}{}", s.sample.back)).key("back").font(SMALL).color(ink.text).w_full().wrap();
        words.spans(vec![rune::text::Span::new(0, lead.len()).color(ink.mute)])
    });
    let rule = || el().w_full().h(1.0).fill(ink.line.alpha(0.7));
    col()
        .key("sheet")
        .w_full()
        .min_h(272.0)
        .px(24.0)
        .py(16.0)
        .gap(10.0)
        .radius(10.0)
        .fill(ink.paper)
        .border(1.0, ink.line)
        .shadow(10.0, 32.0, Color::BLACK.alpha(0.08))
        .child(row().w_full().gap(16.0).items_center().child(source).child(text(status).font(FINE).color(ink.mute).role("status")))
        .child(rule())
        .child(el().w_full().grow(1.0).child(written(&s.sample, ink, |s: &mut Settings, press: Press| {
            s.sample.press(press);
        })))
        .children(back)
}

/// 记住的译法和要求。没有时，教用户怎么让它记住。
fn terms(s: &Settings, ink: &Ink) -> El {
    let say = |words: String| text(words).font(FINE).color(ink.mute);
    let none = s.terms.is_empty() && s.manners.is_empty() && s.people.is_empty() && s.samples.is_empty();
    let lead = match (none, s.setup.service.hears()) {
        (false, _) => String::new(),
        (true, true) => t!("settings.teach", key = s.setup.hotkey),
        (true, false) => String::new(),
    };
    // 后面跟着打开文件的链接，没有文件时就不提。
    let lots = (none && s.terms_file.is_some()).then(|| say(t!("settings.lots").to_owned()).pl(if lead.is_empty() { 0.0 } else { 4.0 }));
    let one = |key: &str, words: String, drop: fn(String) -> Change| {
        let gone = key.to_owned();
        row()
            .key(format!("term-{key}"))
            .h(30.0)
            .pl(10.0)
            .pr(4.0)
            .gap(4.0)
            .items_center()
            .radius(15.0)
            .fill(ink.paper)
            .border(1.0, ink.line)
            .child(text(words.clone()).font(FINE).color(ink.text))
            .child(
                el().key(format!("forget-{key}"))
                    .hit()
                    .role("button")
                    .label(t!("settings.drop", words = words))
                    .focusable(true)
                    .focus_ring(2.0, 0.0, ink.text)
                    .px(6.0)
                    .radius(10.0)
                    .hover_fill(ink.line.alpha(0.45))
                    .on_press(move |s: &mut Settings| (s.tell)(drop(gone.clone())))
                    .child(text("×").font(FINE).color(ink.mute)),
            )
    };
    // 新记的在前。多了就到文件里看。
    let manners = s.manners.iter().rev().take(MOST_TERMS).map(|(key, words)| one(key, words.clone(), Change::DropManner));
    let terms = s.terms.iter().rev().take(MOST_TERMS);
    let terms = terms.map(|(chinese, english)| one(chinese, format!("{chinese} → {english}"), Change::Forget));
    let people = s.people.iter().map(|who| one(&who.name, who.describe(), Change::DropPerson));
    let voices = s.samples.iter().rev().map(|(who, text)| one(text, voice(who, text), Change::DropSample));
    let recent = (s.recent > 0).then(|| one("recent", t!("settings.recent", count = s.recent), |_| Change::ForgetRecent));
    let shown: Vec<El> = people.chain(voices).chain(manners).chain(terms).chain(recent).collect();
    let more = s.terms.len().saturating_sub(MOST_TERMS);
    let file = s.terms_file.is_some().then(|| {
        el().key("terms-file")
            .hit()
            .role("link")
            .focusable(true)
            .focus_ring(2.0, 0.0, ink.text)
            .px(6.0)
            .radius(8.0)
            .hover_fill(ink.line.alpha(0.45))
            .on_press(|s: &mut Settings| {
                if let Some(file) = &s.terms_file
                    && let Err(e) = habits::open_terms(file)
                {
                    log!("打不开固定译法：{e}");
                }
            })
            .child(
                text(if more > 0 {
                    t!("settings.more_terms", more = more)
                } else if none {
                    t!("settings.write_terms").into()
                } else {
                    t!("settings.open_terms").into()
                })
                .font(FINE)
                .color(ink.text),
            )
    });
    row()
        .key("terms")
        .w_full()
        .flex_wrap()
        .gap(if none { 0.0 } else { 8.0 })
        .items_center()
        .children((!lead.is_empty()).then(|| say(lead)))
        .children(shown)
        .children(lots)
        .children(file)
        .children(s.setup.is_english().then(|| {
            el().key("teach")
                .hit()
                .role("button")
                .focusable(true)
                .focus_ring(2.0, 0.0, ink.text)
                .px(6.0)
                .radius(8.0)
                .hover_fill(ink.line.alpha(0.45))
                .on_press(|s: &mut Settings| s.teach_voice())
                .child(text(t!("samples.title")).font(FINE).color(ink.text))
        }))
}

/// `写给同事：“hey, quick one…”`
fn voice(who: &str, text: &str) -> String {
    t!("samples.chip", whose = crate::samples::whose(who), opening = crate::samples::opening(text))
}

/// 边打边译：一个软件一个开关。实心的开着，虚的点一下就打开。
fn live(s: &Settings, ink: &Ink) -> El {
    let switch = |(app, title): &Pair, on: bool| {
        let pair = (app.clone(), title.clone());
        row()
            .key(format!("live-{app}"))
            .hit()
            .role("switch")
            .label(t!("live.in", title = title))
            .focusable(true)
            .focus_ring(2.0, 2.0, ink.text)
            .h(30.0)
            .px(12.0)
            .gap(6.0)
            .items_center()
            .radius(15.0)
            .fill(if on { ink.text } else { ink.paper })
            .hover_fill(if on { ink.text.alpha(0.86) } else { ink.line.alpha(0.45) })
            .border(1.0, if on { ink.text } else { ink.line })
            .on_press(move |s: &mut Settings| (s.tell)(Change::Live(pair.clone(), !on)))
            .child(text(title.clone()).font(FINE).color(if on { ink.paper } else { ink.mute }))
    };
    let lead = s.live.is_empty().then(|| text(t!("live.lead_off")).font(FINE).color(ink.mute).w_full());
    let whose = if s.setup.service.is_local() { "".into() } else { t!("live.whose", host = s.setup.service.host()) };
    let note = t!("live.note", whose = whose);
    col()
        .key("live")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .items_center()
                .children(lead)
                .children(s.live.iter().map(|app| switch(app, true)))
                .children(s.nearby.iter().map(|app| switch(app, false))),
        )
        .children((!s.live.is_empty()).then(|| text(note).font(FINE).color(ink.mute).w_full().wrap()))
}

impl Settings {
    /// 按住说话了，可是还没有谁来听：把下载的那一格拉开。
    pub fn offer_ears(&mut self) {
        self.shelf = Some(Shelf::Ears);
    }
}

/// 说话由谁来听：接的服务，还是这台电脑。
fn ears(s: &Settings, ink: &Ink) -> El {
    let service = s.setup.service;
    let state = here::state();
    let words = match state {
        State::Ready => t!("ears.here"),
        // Mac 用系统自己的听写，没有要下载的。
        State::Unable if service.transcribes() => t!("ears.openai"),
        State::Unable if service.hears() => t!("settings.fine.system_ears"),
        State::Unable => t!("trouble.no_ears"),
        _ if service.transcribes() => t!("ears.why_swap"),
        _ => t!("ears.why"),
    };
    let done = if let State::Getting(percent) = state { Some(percent) } else { None };
    let bar = done.map(|percent| {
        col().w_full().gap(8.0).child(text(t!("ears.getting", percent = percent)).font(FINE).color(ink.text).role("status")).child(
            el().w_full()
                .h(4.0)
                .radius(2.0)
                .fill(ink.line)
                .child(el().h_full().w_frac(f32::from(percent) / 100.0).radius(2.0).fill(ink.text)),
        )
    });
    col().key("ears-shelf").w_full().gap(12.0).child(text(words).font(FINE).color(ink.mute).w_full().wrap()).children(bar)
}

/// 下载、不下了、删掉，和“好”摆在一排。
fn ears_act() -> Option<El> {
    let act =
        |key, label, on: bool| crate::view::button(label, "", on).key(key).on_press(move |s: &mut Settings| (s.tell)(Change::Ears(on)));
    match here::state() {
        State::Unable => None,
        State::Missing => Some(act("get-ears", t!("ears.get_size"), true)),
        State::Getting(_) => Some(act("stop-ears", t!("ears.stop"), false)),
        State::Ready => Some(act("drop-ears", t!("ears.drop"), false)),
    }
}

fn fine_print(s: &Settings, ink: &Ink) -> El {
    let service = s.setup.service;
    let line = |words: &str| text(words.to_owned()).font(FINE).color(ink.mute).w_full().wrap();
    let whose = if service.plan {
        t!("settings.fine.plan", vault = brand::vault())
    } else if service.is_openai() {
        // 听写已经改在本机了，就不能再说声音会发出去。
        let sent = if here::ready() { t!("settings.fine.text_only") } else { t!("settings.fine.text_and_voice") };
        t!("settings.fine.openai", vault = brand::vault(), sent = sent)
    } else if service.is_local() {
        t!("settings.fine.local").into()
    } else {
        t!("settings.fine.other", vault = brand::vault(), host = service.host())
    };
    // 这家不会听、系统会听的，说清是谁在听。
    let mic = if here::ready() {
        [t!("settings.fine.mic"), t!("settings.fine.ears_here")].join(t!("gap"))
    } else if service.transcribes() {
        t!("settings.fine.mic").to_owned()
    } else {
        [t!("settings.fine.mic"), t!("settings.fine.system_ears")].join(t!("gap"))
    };
    let hears = service.hears().then_some(mic);
    line(&std::iter::once(whose).chain(hears).collect::<Vec<_>>().join(t!("gap")))
}

/// 大约花多少钱，换谁来写时看。
fn cost(s: &Settings) -> String {
    let service = s.setup.service;
    let (first, then) = match (service == OPENAI, s.setup.is_english()) {
        _ if service.plan => (t!("settings.fine.cost_plan"), (!service.hears()).then(|| t!("settings.fine.plan_deaf"))),
        (true, english) => {
            let rest = [(!here::ready()).then(|| t!("settings.fine.cost_talk")), (!english).then(|| t!("settings.fine.only_english"))];
            return std::iter::once(t!("settings.fine.cost")).chain(rest.into_iter().flatten()).collect::<Vec<_>>().join(t!("gap"));
        }
        _ => (t!("settings.fine.untested"), None),
    };
    std::iter::once(first).chain(then).collect::<Vec<_>>().join(t!("gap"))
}

/// 截图用的画面。
impl Settings {
    pub fn scene_choosing(&mut self) {
        self.link = Link::Good;
        self.open = Some(Blank::Audience);
    }

    /// 正在换谁来写。`service`：现在用的是哪家。
    pub fn scene_who(&mut self, service: Option<Service>) {
        self.link = Link::Good;
        self.setup.service = service.unwrap_or(OPENAI);
        self.models = (OPENAI.address, Pen::Demo.models().unwrap_or_default());
        self.ask_who();
        self.moving = service.is_none();
    }

    /// 刚接上别家，从清单里挑。
    pub fn scene_models(&mut self) {
        self.setup.service = Service::new("https://openrouter.ai/api/v1", "").unwrap_or(OPENAI);
        self.link = Link::Model;
        self.models = (self.setup.service.address, (1..=60).map(|n| format!("maker{}/model-{n}-flash", n % 7)).collect());
        self.ask_who();
    }

    pub fn scene_prompts(&mut self, own: bool) {
        self.link = Link::Good;
        self.edit_prompts();
        if own {
            self.wording.set(crate::wording::Part::Write, "x");
            *self.editing_now() = TextEdit::new("译成英语。短句，口语，别客套。");
        }
    }

    pub fn scene_keying(&mut self) {
        (self.link, self.keying) = (Link::Good, true);
    }

    pub fn scene_live(&mut self) {
        self.shelf = Some(Shelf::Live);
    }

    /// `typed`：正在打的字。没给就是已经提了几处，等着点头。
    pub fn scene_saying(&mut self, typed: Option<&str>) {
        self.link = Link::Good;
        self.home = Some(r"C:\Users\someone\AppData\Local\Programs\Jupen".into());
        if let Some(typed) = typed {
            self.saying.words = TextEdit::new(typed);
            return;
        }
        self.saying.stage = say::Stage::Offered(vec![
            say::Edit::Audience(&AUDIENCES[2]),
            say::Edit::Login(true),
            say::Edit::Wish { reader: "client".into(), text: "语气软一点".into() },
        ]);
    }

    pub fn scene_ears(&mut self) {
        self.link = Link::Good;
        self.offer_ears();
    }

    pub fn scene_memory(&mut self) {
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        self.link = Link::Good;
        self.shelf = Some(Shelf::Memory);
        self.terms = vec![pair("需求", "feature request"), pair("排期", "timeline"), pair("灰度发布", "staged rollout")];
        self.people = Reader::named("王总", "客户，合作三年").into_iter().collect();
        self.manners = vec![pair("client 语气软一点", "给客户：语气软一点"), pair("everyone 不要用感叹号", "总是：不要用感叹号")];
        self.terms_file = Some("terms.txt".into());
        self.recent = 3;
    }

    pub fn scene_notes(&mut self) {
        self.link = Link::Good;
        self.arrived = Some(Arrived { name: "0.2.0".into(), notes: update::demo().notes });
        self.shelf = Some(Shelf::Notes);
    }

    pub fn scene_seeing(&mut self) {
        self.toggle_learns();
        self.toggle_looks();
    }

    pub fn scene_recording(&mut self) {
        self.link = Link::Good;
        self.recording = Some(Instant::now());
        self.notice = Some(t!("combo.need_alt").into());
    }

    /// 接密钥的各种时候。`service`：正在接的是哪家。
    pub fn scene_key(&mut self, service: Option<Service>, link: Link) {
        self.aim = service.unwrap_or(OPENAI);
        self.link = link;
        if link == Link::Checking {
            (self.proving, self.proof) = (true, Some(23));
        }
        if link == Link::Good {
            (self.setup.service, self.pace) = (self.aim, Some(Duration::from_millis(740)));
        }
    }

    pub fn scene_writing(&mut self) {
        self.link = Link::Checking;
        self.real = true;
        self.sample.begin(pen::DEMO_SOURCE.into());
        self.sample.take(Step::Draft("Let's not rush this request. I need".into()));
    }

    /// 最挤的时候：有提醒，译文又长。
    pub fn scene_crowded(&mut self) {
        self.link = Link::Trouble(Trouble::NoModel);
        self.setup.language = &LANGUAGES[5];
        self.at_login = true;
        self.notice = Some(t!("combo.busy", wanted = Combo::ALT_E));
        self.real = true;
        self.sample.begin(pen::DEMO_SOURCE.into());
        self.sample.take(Step::Final([pen::DEMO_FINAL; 3].join(" ")));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rune::{Env, Mods, Runtime};

    use super::*;

    /// 画在内存里的设置窗口，和它往外说的话。不联网，也不碰系统里的密钥。
    fn open(begin: impl FnOnce(&mut Settings)) -> (Runtime<Settings>, Rc<RefCell<Vec<String>>>) {
        open_tall(SIZE.1, begin)
    }

    /// 比真窗口高，要往下滚才看得见的也点得到。
    fn open_tall(height: f32, begin: impl FnOnce(&mut Settings)) -> (Runtime<Settings>, Rc<RefCell<Vec<String>>>) {
        let told = Rc::new(RefCell::new(Vec::new()));
        let mut settings = Settings::new(Setup::default(), {
            let told = told.clone();
            move |change| {
                told.borrow_mut().push(match change {
                    Change::Pen(pen) => format!("密钥：{}", pen.is_some()),
                    Change::Setup(setup) => format!("{}、{}", setup.language.name, setup.audience.name),
                    Change::Wording(wording) => format!("写法：{}", if wording.is_preset() { "预设" } else { "自己的" }),
                    Change::Forget(chinese) => format!("忘掉：{chinese}"),
                    Change::DropManner(key) => format!("不再要求：{key}"),
                    Change::DropPerson(name) => format!("不再记着：{name}"),
                    Change::LikeThis { reader, text } => format!("照这个写给 {reader}：{text}"),
                    Change::DropSample(text) => format!("不再照着写：{text}"),
                    Change::Term((chinese, english)) => format!("记住：{chinese} → {english}"),
                    Change::Wish { reader, text } => format!("以后写给 {reader}：{text}"),
                    Change::ForgetRecent => "忘掉刚才说的".into(),
                    Change::Live((app, _), on) => format!("边打边译：{app} {on}"),
                    Change::Ears(on) => format!("本机听写：{on}"),
                    Change::Recording(on) => format!("等快捷键：{on}"),
                    Change::Hotkey(combo) => format!("换成：{combo}"),
                    Change::DropKey(service) => format!("删密钥：{}", service.host()),
                });
            }
        });
        begin(&mut settings);
        let mut runtime = Runtime::new(settings, view, (SIZE.0, height), Env { system_dark: false, scale: 2.0 });
        runtime.on_key = Some(key);
        runtime.frame(0.0);
        (runtime, told)
    }

    #[test]
    fn reading_the_chat_and_learning_from_edits_start_off_and_say_what_they_do() {
        let (mut runtime, _) = open(had_a_key);
        assert!(!runtime.state.setup.looks && !runtime.state.setup.learns);
        click(&mut runtime, "around", 0.1);
        assert!(runtime.state.setup.looks && !runtime.state.setup.learns, "两件事各管各的");
        assert!(runtime.state.notice.as_ref().is_some_and(|words| words.contains("api.openai.com")), "说清发给谁");
        click(&mut runtime, "around", 0.2);
        assert!(!runtime.state.setup.looks && runtime.state.notice.is_none());
        click(&mut runtime, "edits", 0.3);
        assert!(runtime.state.setup.learns && runtime.state.notice.is_some());
    }

    #[test]
    fn the_dictation_row_says_who_listens_and_what_that_costs() {
        let listener = |s: &Settings| s.setup.service.listener().map(|(name, _)| name);
        let (mut runtime, told) = open(had_a_key);
        assert_eq!(listener(&runtime.state), Some("OpenAI"));
        assert!(cost(&runtime.state).contains(t!("settings.fine.cost_talk")));
        click(&mut runtime, "ears", 0.1);
        assert_eq!(runtime.state.shelf, Some(Shelf::Ears));
        if here::state() == State::Unable {
            return;
        }
        click(&mut runtime, "get-ears", 0.2);
        here::pretend(State::Getting(43));
        runtime.invalidate();
        runtime.frame(0.3);
        click(&mut runtime, "stop-ears", 0.4);
        here::pretend(State::Ready);
        runtime.invalidate();
        runtime.frame(0.5);
        assert_eq!(listener(&runtime.state), Some(t!("ears.by_here")));
        assert!(!cost(&runtime.state).contains(t!("settings.fine.cost_talk")), "本机听不花钱");
        click(&mut runtime, "drop-ears", 0.6);
        assert_eq!(*told.borrow(), ["本机听写：true", "本机听写：false", "本机听写：false"]);
    }

    #[test]
    fn writing_along_is_switched_app_by_app() {
        let (mut runtime, told) = open(|s| {
            s.live = vec![("feishu".into(), "飞书".into())];
            s.nearby = vec![("chrome".into(), "Google Chrome".into())];
        });
        click(&mut runtime, "live", 0.1);
        runtime.frame(1.0);
        click(&mut runtime, "live-chrome", 1.1);
        click(&mut runtime, "live-feishu", 1.2);
        assert_eq!(*told.borrow(), ["边打边译：chrome true", "边打边译：feishu false"]);
    }

    fn click(runtime: &mut Runtime<Settings>, key: &str, now: f64) {
        let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("界面上没有 {key}"));
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(now);
    }

    fn press(runtime: &mut Runtime<Settings>, key: Key, now: f64) {
        runtime.key(KeyEvent { key, mods: Mods::default() });
        runtime.frame(now);
    }

    fn had_a_key(s: &mut Settings) {
        s.found(Some(Arc::new(Pen::Demo)));
    }

    #[test]
    fn a_fixed_translation_can_be_dropped_here() {
        let (mut runtime, told) = open(|s| {
            (s.link, s.shelf) = (Link::Good, Some(Shelf::Memory));
            s.terms = (0..9).map(|n| (format!("词{n}"), format!("word {n}"))).collect();
        });
        assert!(runtime.find("term-词8").is_some() && runtime.find("term-词0").is_none(), "新记的在前，多的不列");
        let (x, y) = runtime.find("forget-词8").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
        assert_eq!(*told.borrow(), ["忘掉：词8"]);
    }

    #[test]
    fn it_learns_my_voice_from_a_message_i_paste() {
        let (mut runtime, told) = open(|s| s.link = Link::Good);
        click(&mut runtime, "memory", 0.1);
        runtime.frame(0.9);
        click(&mut runtime, "teach", 1.0);
        click(&mut runtime, "voice-client", 2.0);
        runtime.update(|s, _| *s.teaching_now() = TextEdit::new("ok thx"));
        runtime.frame(3.0);
        click(&mut runtime, "voice-keep", 4.0);
        assert!(told.borrow().is_empty() && runtime.state.teaching.is_some(), "太短的不收，也不关掉");
        let mine = "ok thx, will send the revised quote on Wednesday";
        runtime.update(|s, _| *s.teaching_now() = TextEdit::new(mine));
        runtime.frame(5.0);
        click(&mut runtime, "voice-keep", 6.0);
        assert!(runtime.state.teaching.is_none());
        assert_eq!(*told.borrow(), [format!("照这个写给 client：{mine}")]);
        runtime.frame(7.0);
        click(&mut runtime, &format!("forget-{mine}"), 8.0);
        assert_eq!(told.borrow().last().unwrap(), &format!("不再照着写：{mine}"));
    }

    #[test]
    fn i_can_type_as_soon_as_the_window_opens() {
        for (begin, key) in [(had_a_key as fn(&mut Settings), "say"), (|s: &mut Settings| s.found(None), "key")] {
            let (mut runtime, _) = open(begin);
            runtime.update(shown);
            runtime.frame(0.1);
            press(&mut runtime, Key::Text("abc".into()), 0.2);
            let typed = if key == "say" { runtime.state.saying.words.text == "abc" } else { !runtime.state.key.is_empty() };
            assert!(typed, "{key}");
        }
    }

    #[test]
    fn a_window_left_open_rests() {
        for begin in [had_a_key as fn(&mut Settings), |s: &mut Settings| s.found(None)] {
            let (mut runtime, _) = open(begin);
            runtime.update(shown);
            for _ in 0..200 {
                runtime.frame(0.025);
            }
            let drawn = (0..400).filter(|_| runtime.frame(0.025)).count();
            assert!(!runtime.animating(), "{:?}", runtime.animating_reasons());
            // 十秒里只有光标在闪，一秒两下。
            assert!(drawn <= 24, "十秒画了 {drawn} 次");
        }
    }

    fn say(runtime: &mut Runtime<Settings>, words: &str, now: f64) {
        runtime.update(|s, _| s.saying.words = TextEdit::new(words));
        runtime.frame(now);
        click(runtime, "say", now + 0.01);
        press(runtime, Key::Enter, now + 0.02);
        runtime.frame(now + 0.5);
    }

    /// 模型是这样答的。
    fn answered(runtime: &mut Runtime<Settings>, changes: serde_json::Value, now: f64) {
        let answer = serde_json::json!({ "changes": changes, "reply": "" });
        runtime.update(|s, tx| {
            let heard = s.understand(&answer);
            s.heard(heard, tx);
        });
        runtime.frame(now);
    }

    #[test]
    fn what_i_say_is_marked_first_and_changes_only_when_i_agree() {
        let (mut runtime, told) = open(had_a_key);
        say(&mut runtime, "日语", 0.1);
        assert!(told.borrow().is_empty() && runtime.state.setup.is_english(), "还没点头，什么都没改");
        assert_eq!(runtime.state.trial().0.language.name, "日语", "纸上先照新的试写");
        press(&mut runtime, Key::Enter, 1.0);
        assert_eq!(*told.borrow(), ["日语、同事"]);
        runtime.frame(2.0);
        click(&mut runtime, "改回去", 2.1);
        assert_eq!(told.borrow().last().unwrap(), "英语、同事");

        say(&mut runtime, "客户", 3.0);
        press(&mut runtime, Key::Escape, 4.0);
        assert_eq!((told.borrow().len(), runtime.state.setup.audience.id()), (2, "coworker"), "不要就当没说过");
    }

    #[test]
    fn several_changes_in_one_sentence_are_undone_together() {
        let (mut runtime, told) = open(|s| {
            had_a_key(s);
            s.nearby = vec![("chrome".into(), "Google Chrome".into())];
        });
        let changes = serde_json::json!([
            { "item": "wish", "value": "语气软一点", "more": "client" },
            { "item": "term", "value": "需求", "more": "feature request" },
            { "item": "as_you_type", "value": "chrome", "more": "on" },
        ]);
        answered(&mut runtime, changes, 0.1);
        assert!(told.borrow().is_empty());
        press(&mut runtime, Key::Enter, 0.2);
        let done = ["以后写给 client：语气软一点", "记住：需求 → feature request", "边打边译：chrome true"];
        assert_eq!(*told.borrow(), done);
        runtime.update(|s, _| s.undo());
        let back = ["边打边译：chrome false", "忘掉：需求", "不再要求：client 语气软一点"];
        assert_eq!(told.borrow()[3..], back);
    }

    #[test]
    fn an_answer_that_names_things_that_are_not_there_changes_nothing() {
        let (mut runtime, told) = open(had_a_key);
        let changes = serde_json::json!([
            { "item": "audience", "value": "boss", "more": "" },
            { "item": "as_you_type", "value": "chrome", "more": "on" },
            { "item": "forget_term", "value": "没记过", "more": "" },
            { "item": "wish", "value": "口语一点", "more": "不认识的人" },
            { "item": "drop_wish", "value": "3", "more": "" },
            { "item": "delete_everything", "value": "on", "more": "" },
        ]);
        answered(&mut runtime, changes, 0.1);
        assert!(matches!(runtime.state.saying.stage, say::Stage::Told(_)), "老实说做不到");
        press(&mut runtime, Key::Enter, 0.2);
        assert!(told.borrow().is_empty());
    }

    #[test]
    #[ignore = "要联网，要花钱"]
    fn asked_in_my_own_words_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), crate::service::OPENAI);
        let (mut runtime, told) = open(|s| {
            had_a_key(s);
            s.nearby = vec![("feishu".into(), "飞书".into())];
        });
        let asked = [
            ("以后给客户都软一点", 1),
            ("开机就自己打开吧，顺便在飞书里边打边译", 2),
            ("“灰度发布”固定译成 staged rollout", 1),
            ("明天天气怎么样", 0),
        ];
        for (i, (said, count)) in asked.into_iter().enumerate() {
            let began = std::time::Instant::now();
            let answer = pen.tune(said, &runtime.state.state_now().to_string()).expect("有回答");
            let took = began.elapsed().as_millis();
            let heard = runtime.state.understand(&answer);
            println!("{said}：{heard:?}，{took} 毫秒");
            match heard {
                say::Heard::Change(edits) => assert_eq!(edits.len(), count, "{said}"),
                _ => assert_eq!(count, 0, "{said}"),
            }
            answered(&mut runtime, answer["changes"].clone(), i as f64 + 0.1);
            assert!(told.borrow().is_empty(), "没点头，什么都没改");
            runtime.update(|s, _| s.saying = Default::default());
        }
    }

    #[test]
    fn a_short_word_finds_the_row() {
        let (mut runtime, told) = open(had_a_key);
        runtime.update(|s, _| s.saying.words = TextEdit::new("开机"));
        assert_eq!(runtime.state.matching_rows(), [say::Item::Login]);
        say(&mut runtime, "开机", 0.1);
        assert!(told.borrow().is_empty() && runtime.state.saying.words.text.is_empty());
        press(&mut runtime, Key::Text(" ".into()), 1.0);
        assert!(runtime.find("login").is_some());
    }

    #[test]
    fn without_a_key_it_still_finds_and_switches_what_it_can() {
        let (mut runtime, _) = open(|s| s.found(None));
        assert!(runtime.find("say").is_none() && runtime.find("key").is_some(), "先把密钥接好");
        click(&mut runtime, "edits", 0.1);
        assert!(runtime.state.setup.learns, "右边的照样能点");
    }

    #[test]
    fn a_word_in_the_sentence_changes_the_setting() {
        let (mut runtime, told) = open(had_a_key);
        click(&mut runtime, "audience", 0.1);
        runtime.frame(1.0);
        click(&mut runtime, "客户", 1.1);
        assert_eq!(runtime.state.open, None);
        assert_eq!(*told.borrow(), ["英语、客户"]);
    }

    #[test]
    fn it_says_where_it_lives_only_when_installed() {
        let (runtime, _) = open(had_a_key);
        assert!(runtime.find("relocate").is_none() && runtime.find("leave").is_none(), "没装过，没什么可搬、可卸的");
        let (mut runtime, _) = open(|s| (s.link, s.home) = (Link::Good, Some("D:\\Apps\\Jupen".into())));
        assert!(runtime.find("relocate").is_some());
        runtime.update(|s, _| s.relocating = true);
        runtime.frame(0.1);
        assert!(runtime.find("relocate").is_none(), "正在搬，不能再点");
    }

    #[test]
    fn a_new_version_shows_on_top_and_is_never_forced() {
        let news = |news: News| move |s: &mut Settings| (s.link, s.news) = (Link::Good, news);
        let (runtime, _) = open(news(News::Latest));
        assert!(runtime.find("look").is_some() && runtime.find("switch").is_none(), "没有新版，只能再看一次");
        let (runtime, _) = open(news(News::Getting("0.2.0".into(), 100)));
        assert!(runtime.find("look").is_none() && runtime.find("switch").is_none(), "没备好之前不拿出来");
        let (mut runtime, _) = open(news(News::Ready(update::demo())));
        let ((_, card), (_, sentence)) = (runtime.find("switch").unwrap(), runtime.find("audience").unwrap());
        assert!(card < sentence, "在最上面");
        runtime.update(|s, _| s.switching = true);
        runtime.frame(0.1);
        assert!(runtime.find("switch").is_none(), "正在换，不能再点");
    }

    #[test]
    fn the_keyboard_alone_is_enough() {
        let (mut runtime, told) = open(had_a_key);
        // 快捷键、试写的句子，然后是右边第一行。
        for n in 1..=3 {
            press(&mut runtime, Key::Tab, f64::from(n) / 100.0);
        }
        press(&mut runtime, Key::Enter, 0.2);
        assert_eq!(runtime.state.open, Some(Blank::Language));
        runtime.frame(1.0);
        press(&mut runtime, Key::Right, 1.1);
        press(&mut runtime, Key::Enter, 1.2);
        assert_eq!(*told.borrow(), ["日语、同事"]);
    }

    #[test]
    fn the_keycap_takes_the_next_combination() {
        let (mut runtime, told) = open(had_a_key);
        click(&mut runtime, "hotkey", 0.1);
        press(&mut runtime, Key::Text("e".into()), 0.2);
        assert!(runtime.state.notice.is_some() && runtime.state.recording.is_some(), "光一个字母不行，接着等");
        // 在 Mac 上 Ctrl 和 ⌘ 是两个键，在别处 Rune 把它们算成一个。
        let cmd = !cfg!(target_os = "macos");
        runtime.key(KeyEvent { key: Key::Command('w'), mods: Mods { ctrl: true, cmd, shift: true, ..Mods::default() } });
        runtime.frame(0.3);
        let new = "Ctrl Shift W".parse::<Combo>().unwrap();
        assert_eq!(*told.borrow(), ["等快捷键：true".to_owned(), format!("换成：{new}")]);
        assert_eq!(runtime.state.setup.hotkey, Combo::ALT_E, "占上了才算换");
        runtime.state.bound(Some(new), None);
        assert_eq!(runtime.state.setup.hotkey, new);
    }

    #[test]
    fn escape_or_leaving_gives_the_old_hotkey_back() {
        let (mut runtime, told) = open(had_a_key);
        click(&mut runtime, "hotkey", 0.1);
        press(&mut runtime, Key::Escape, 0.2);
        click(&mut runtime, "hotkey", 0.3);
        runtime.frame(0.4);
        click(&mut runtime, "line", 0.5);
        assert_eq!(*told.borrow(), ["等快捷键：true", "等快捷键：false", "等快捷键：true", "等快捷键：false"]);
    }

    #[test]
    fn another_service_starts_without_the_old_key() {
        let (mut runtime, told) = open(|s| s.found(Some(Arc::new(Pen::new("sk-test".into(), OPENAI)))));
        click(&mut runtime, "service", 0.1);
        runtime.frame(1.0);
        click(&mut runtime, "本机 Ollama", 1.1);
        click(&mut runtime, "换上", 1.2);
        assert_eq!((runtime.state.setup.service.model, runtime.state.link), ("", Link::Checking), "本机的不用密钥，直接去要清单");
        runtime.update(|s, _| s.stop());
        assert_eq!(runtime.state.link, Link::Model);
        runtime.frame(2.0);
        click(&mut runtime, "service", 2.1);
        runtime.frame(3.0);
        click(&mut runtime, "DeepSeek", 3.1);
        click(&mut runtime, "换上", 3.2);
        assert_eq!((runtime.state.aim.host(), runtime.state.link), ("api.deepseek.com", Link::Typing { refused: false }));
        assert!(runtime.state.setup.service.is_local() && runtime.state.pen.is_some(), "新的没验过，原来的照常用");
        runtime.frame(4.0);
        click(&mut runtime, "算了", 4.1);
        assert_eq!((runtime.state.link, runtime.state.aim.is_local()), (Link::Model, true));
        assert_eq!(*told.borrow(), ["英语、同事", "密钥：true"]);
    }

    #[test]
    fn a_model_is_picked_from_the_list_of_its_own_service() {
        let deepseek = Service::new("https://api.deepseek.com", "").unwrap();
        let (mut runtime, told) = open(|s| {
            s.setup.service = deepseek;
            s.found(Some(Arc::new(Pen::new("sk-test".into(), deepseek))));
        });
        assert_eq!(runtime.state.link, Link::Model, "接上了还没选模型，不能说接好了");
        click(&mut runtime, "选模型", 0.1);
        runtime.update(|s, _| s.models = (deepseek.address, (0..20).map(|n| format!("model-{n}")).collect()));
        runtime.frame(1.0);
        assert!(runtime.find("model-model-7").is_some() && runtime.find("model-model-8").is_none(), "一次只列几个");
        runtime.update(|s, _| s.model = TextEdit::new("19"));
        runtime.frame(1.1);
        click(&mut runtime, "model-model-19", 1.2);
        assert_eq!((runtime.state.setup.service.model, runtime.state.moving), ("model-19", false));
        assert_eq!(runtime.state.link, Link::Checking, "选完当场写一句试试");
        assert_eq!(*told.borrow(), ["英语、同事", "密钥：true"]);

        runtime.state.ask_who();
        runtime.state.address = TextEdit::new("https://openrouter.ai/api/v1");
        assert!(runtime.state.matching().0.is_empty(), "换了地址，清单就不是它的了");
    }

    #[test]
    fn prompts_can_be_changed_and_put_back() {
        let (mut runtime, told) = open(had_a_key);
        click(&mut runtime, "wording", 0.1);
        runtime.frame(1.0);
        assert!(runtime.find("用回预设").is_none(), "没改过就没什么可还原");
        runtime.update(|s, _| *s.editing_now() = TextEdit::new("短句，口语"));
        runtime.frame(1.1);
        click(&mut runtime, "润色", 1.2);
        click(&mut runtime, "写初稿", 1.3);
        assert_eq!(runtime.state.editing_now().text, "短句，口语", "切来切去，改的还在");
        click(&mut runtime, "存下", 1.4);
        assert_eq!(runtime.state.wording.text(crate::wording::Part::Write), "短句，口语");
        runtime.frame(2.0);
        click(&mut runtime, "wording", 2.1);
        runtime.frame(3.0);
        click(&mut runtime, "用回预设", 3.1);
        click(&mut runtime, "存下", 3.2);
        runtime.frame(4.0);
        click(&mut runtime, "wording", 4.1);
        runtime.frame(5.0);
        runtime.update(|s, _| *s.editing_now() = TextEdit::new("不要了"));
        press(&mut runtime, Key::Escape, 5.1);
        assert!(runtime.state.editing.is_none());
        assert_eq!(*told.borrow(), ["写法：自己的", "写法：预设"]);
    }

    #[test]
    fn a_new_model_keeps_the_key_and_a_local_one_needs_none() {
        let (mut runtime, _) = open(|s| s.found(Some(Arc::new(Pen::new("sk-test".into(), OPENAI)))));
        runtime.state.switch(Service::new("", "gpt-6.1-terra").unwrap());
        assert_eq!((runtime.state.link, runtime.state.pen.as_ref().unwrap().service().model), (Link::Checking, "gpt-6.1-terra"));
        runtime.state.switch(Service::new("localhost:11434/v1", "qwen3:8b").unwrap());
        assert_eq!((runtime.state.link, runtime.state.pen.as_ref().unwrap().service().is_local()), (Link::Checking, true));
    }

    #[test]
    fn escape_only_closes_the_choices() {
        let (mut runtime, told) = open(had_a_key);
        click(&mut runtime, "audience", 0.1);
        press(&mut runtime, Key::Escape, 0.2);
        assert_eq!(runtime.state.open, None);
        assert!(told.borrow().is_empty());
    }

    #[test]
    fn one_escape_keeps_the_old_key() {
        let (mut runtime, _) = open(had_a_key);
        click(&mut runtime, "link", 0.05);
        click(&mut runtime, "换一个", 0.1);
        runtime.frame(1.0);
        click(&mut runtime, "key", 1.1);
        press(&mut runtime, Key::Escape, 1.2);
        assert_eq!(runtime.state.link, Link::Good);
    }

    const OPENAI_KEY: &str = concat!("sk-proj-0123456789", "T3BlbkFJ0123456789");
    const SHARED_SHAPE: &str = concat!("sk-0123456789abcdef", "0123456789abcdef");

    fn paste(runtime: &mut Runtime<Settings>, text: &str, now: f64) {
        click(runtime, "key", now);
        runtime.paste(text);
        runtime.frame(now + 0.1);
    }

    #[test]
    fn a_pasted_key_is_checked_at_once_and_never_stays_on_screen() {
        let (mut runtime, told) = open(|s| s.found(None));
        paste(&mut runtime, &format!("export OPENAI_API_KEY=\"{OPENAI_KEY}\"\n"), 0.1);
        assert_eq!((runtime.state.link, runtime.state.aim), (Link::Checking, OPENAI));
        assert!(runtime.state.key.is_empty() && runtime.state.sample.phase == Phase::Draft);
        assert!(told.borrow().is_empty(), "没验过，什么都不改");
        // 不对的话直接回到输入框，再贴一把就行。
        runtime.update(|s, tx| s.refused(tx));
        runtime.frame(0.3);
        assert_eq!((runtime.state.link, runtime.state.real), (Link::Typing { refused: true }, false));
        runtime.paste(OPENAI_KEY);
        runtime.frame(0.4);
        assert_eq!(runtime.state.link, Link::Checking, "光标还在输入框里，不用再点");
    }

    #[test]
    fn a_key_goes_to_whoever_made_it() {
        let (mut runtime, told) = open(|s| s.found(Some(Arc::new(Pen::new("sk-test".into(), OPENAI)))));
        click(&mut runtime, "link", 0.05);
        click(&mut runtime, "换一个", 0.1);
        runtime.frame(1.0);
        paste(&mut runtime, "sk-or-v1-0123456789abcdef", 1.1);
        assert_eq!((runtime.state.link, runtime.state.aim.name()), (Link::Checking, "OpenRouter"));
        assert_eq!(runtime.state.setup.service, OPENAI);
        // 验过了才换。
        let pen = Arc::new(Pen::new("sk-or-v1".into(), runtime.state.aim));
        runtime.update(|s, _| s.connected(pen, true));
        assert_eq!((runtime.state.setup.service.name(), runtime.state.link), ("OpenRouter", Link::Good));
        assert_eq!(*told.borrow(), ["英语、同事", "密钥：true"]);
        runtime.frame(2.0);
        click(&mut runtime, "link", 2.05);
        click(&mut runtime, "换一个", 2.1);
        runtime.frame(3.0);
        paste(&mut runtime, "sk-ant-api03-0123456789abcdef", 3.1);
        assert!(runtime.state.notice.is_some() && runtime.state.link == Link::Typing { refused: false }, "用不了的，说明白");
        paste(&mut runtime, "OPENAI_BASE_URL=https://gateway.example/v1\nOPENAI_API_KEY=sk-0123456789abcdefXYZ", 3.3);
        assert_eq!(runtime.state.aim.address, "https://gateway.example/v1", "地址和密钥一起贴的是一对");
    }

    #[test]
    fn a_key_that_could_be_anyones_is_not_sent_anywhere_before_asking() {
        let (mut runtime, _) = open(|s| s.found(None));
        paste(&mut runtime, SHARED_SHAPE, 0.1);
        assert_eq!(runtime.state.link, Link::Whose(&["DeepSeek", "通义千问"]));
        assert!(!runtime.state.proving);
        runtime.frame(1.0);
        click(&mut runtime, "通义千问", 1.1);
        assert_eq!((runtime.state.link, runtime.state.aim.name()), (Link::Checking, "通义千问"));

        let (mut runtime, _) = open(|s| s.found(None));
        paste(&mut runtime, "7f3c2a10-1111-4222-8333-944445555666", 0.1);
        assert_eq!(runtime.state.link, Link::Whose(&[]));
        runtime.frame(1.0);
        click(&mut runtime, "选一家", 1.1);
        runtime.frame(2.0);
        click(&mut runtime, "豆包", 2.1);
        click(&mut runtime, "换上", 2.2);
        assert_eq!((runtime.state.link, runtime.state.aim.name()), (Link::Checking, "豆包"), "刚才贴的那把接着用，不用再贴");
        assert!(runtime.state.key.is_empty());
    }

    #[test]
    fn choosing_the_present_maker_still_uses_the_new_key() {
        let (mut runtime, _) = open(|s| s.found(Some(Arc::new(Pen::new("sk-old".into(), OPENAI)))));
        click(&mut runtime, "link", 0.05);
        click(&mut runtime, "换一个", 0.1);
        runtime.frame(1.0);
        paste(&mut runtime, "7f3c2a10-1111-4222-8333-944445555666", 1.1);
        runtime.frame(2.0);
        click(&mut runtime, "选一家", 2.1);
        runtime.frame(3.0);
        click(&mut runtime, "OpenAI", 3.1);
        click(&mut runtime, "换上", 3.2);
        assert_eq!(
            (runtime.state.link, runtime.state.aim, runtime.state.proving),
            (Link::Checking, OPENAI, true),
            "验的是刚贴的，不是旧的"
        );
        // 要换别家，又改主意选回来。
        runtime.update(|s, _| s.stop());
        runtime.update(|s, _| s.ask_key(crate::service::named("Kimi").unwrap()));
        runtime.update(|s, _| {
            s.fill("", OPENAI.model);
            s.move_to();
        });
        assert_eq!((runtime.state.link, runtime.state.aim), (Link::Good, OPENAI));
    }

    #[test]
    fn an_empty_field_offers_other_ways_in() {
        let (mut runtime, _) = open(|s| s.found(None));
        assert!(runtime.find("用 ChatGPT 登录").is_some() && runtime.find("去创建").is_some() && runtime.find("接上").is_none());
        click(&mut runtime, "key", 0.1);
        press(&mut runtime, Key::Enter, 0.2);
        assert_eq!(runtime.state.link, Link::Typing { refused: false }, "空着按 Enter 什么也不做");
        runtime.update(|s, _| s.ask_key(crate::service::named("OpenRouter").unwrap()));
        runtime.frame(0.3);
        assert!(runtime.find("一键授权").is_some() && runtime.find("用 ChatGPT 登录").is_none());
    }

    #[test]
    fn a_plan_is_shown_as_one_and_signing_out_goes_back_to_keys() {
        let (mut runtime, told) = open(|s| {
            s.setup.service = crate::service::PLAN;
            s.found(Some(Arc::new(Pen::new(String::new(), crate::service::PLAN))));
        });
        click(&mut runtime, "link", 0.05);
        assert!(runtime.find("看用量").is_some());
        click(&mut runtime, "退出", 0.1);
        runtime.frame(1.0);
        click(&mut runtime, "退出", 1.1);
        assert_eq!(*told.borrow(), ["删密钥：api.openai.com", "密钥：false", "英语、同事"]);
        assert_eq!((runtime.state.setup.service, runtime.state.link), (OPENAI, Link::Typing { refused: false }));
    }

    #[test]
    fn deleting_asks_first() {
        let (mut runtime, told) = open(had_a_key);
        assert!(runtime.find("删掉").is_none(), "平时不摆出来");
        click(&mut runtime, "link", 0.05);
        click(&mut runtime, "删掉", 0.1);
        assert!(told.borrow().is_empty(), "还没确认就删了");
        runtime.frame(1.0);
        click(&mut runtime, "删掉", 1.1);
        assert_eq!(*told.borrow(), ["删密钥：api.openai.com", "密钥：false"]);
        assert_eq!(runtime.state.link, Link::Typing { refused: false });
    }

    #[test]
    fn a_failure_says_why_and_brings_the_example_back() {
        let (mut runtime, _) = open(had_a_key);
        runtime.state.again();
        runtime.state.step(Step::Failed(Trouble::NoMoney));
        assert_eq!(runtime.state.link, Link::Trouble(Trouble::NoMoney));
        assert!(!runtime.state.real);
        // 只是没标出猜的地方，译文还在，不算失败。
        runtime.state.again();
        runtime.state.step(Step::Final("Hi".into()));
        runtime.state.step(Step::Failed(Trouble::Slow));
        assert!(runtime.state.real);
    }

    #[test]
    fn the_ink_bar_stays_in_the_window_when_it_is_crowded() {
        let (mut runtime, _) = open(Settings::scene_crowded);
        runtime.frame(1.0);
        let (_, y) = runtime.find("bar").unwrap();
        assert!(y < SIZE.1 - 40.0, "墨条被挤出去了：{y}");
    }

    /// 从粘贴密钥到写出第一句，真的走一遍。密钥只进内存，不碰系统里存的那份：
    /// `RUNE_CREDENTIALS=memory OPENAI_API_KEY=… cargo test -p jupen -- --ignored --nocapture first_sentence`
    #[test]
    #[ignore = "要联网，要花钱"]
    fn the_first_sentence_is_real() {
        use std::time::{Duration, Instant};
        assert_eq!(std::env::var("RUNE_CREDENTIALS").as_deref(), Ok("memory"));
        let key = std::env::var("OPENAI_API_KEY").unwrap();

        let app = rune::AppSpec::without_init("朱批", SIZE, view).with_state(Settings::new(Setup::default(), |_| {}));
        let me = app.handle();
        let mut runtime = app.headless_runtime(SIZE, Env { system_dark: false, scale: 2.0 });
        runtime.state.me = Some(me);
        runtime.state.found(None);
        for (source, setup) in [
            (pen::DEMO_SOURCE, Setup::default()),
            ("你那边要是方便的话，帮我看下这个接口为什么老超时", Setup::default()),
            (
                "不好意思，今天临时有事，评审能不能挪到明天上午",
                Setup { language: &LANGUAGES[1], audience: &AUDIENCES[2], ..Setup::default() },
            ),
        ] {
            runtime.state.line = TextEdit::new(source);
            runtime.state.setup = setup;
            let began = Instant::now();
            if runtime.state.pen.is_none() {
                assert!(runtime.state.pasted(&format!("export OPENAI_API_KEY='{key}'")));
            } else {
                runtime.state.again();
            }
            let (mut seen, mut proof) = (Vec::new(), None);
            while runtime.state.sample.phase != Phase::Ready && began.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(10));
                runtime.invalidate();
                runtime.frame(began.elapsed().as_secs_f64());
                proof = proof.or(runtime.state.proof.map(|models| (models, began.elapsed().as_millis())));
                let sample = &runtime.state.sample;
                let now = if sample.english.is_empty() && sample.draft.is_empty() { None } else { Some(sample.phase.clone()) };
                if seen.last().map(|(phase, _)| phase) != now.as_ref() {
                    seen.extend(now.map(|phase| (phase, began.elapsed().as_millis())));
                }
            }
            let sample = &runtime.state.sample;
            println!(
                "{source}\n  {}\n  猜的地方：{:?}\n  {seen:?}，密钥有效（模型数，毫秒）：{proof:?}，墨条上写的出字时间：{:?}",
                sample.english,
                sample.guesses.iter().map(|g| &g.source).collect::<Vec<_>>(),
                runtime.state.pace
            );
            assert_eq!(runtime.state.link, Link::Good);
            assert!(sample.phase == Phase::Ready && runtime.state.real);
        }
        assert!(vault::read(OPENAI).as_deref() == Some(key.as_str()), "密钥没存好");
        vault::forget(OPENAI).unwrap();
        assert!(vault::read(OPENAI).is_none(), "密钥没删掉");
    }
}
