//! 调度：听快捷键，取词，找位置，叫笔写，再把英文写回去。
//!
//! 这些事都可能要等，所以在自己的线程上做，界面线程只管画。

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use platform::keys;
use platform::mic::{self, Mic};
use platform::passage::{self, Passage};
use platform::place::{self, Area, Place};
use platform::target::{Kind, Target};
use platform::{Blocked, Capture, How, Outcome, Reading, Report, Why, capture, write_back, write_lines};
use rune::{AppHandle, DisplayTarget, OverlayHandle, OverlayPlacement};

use crate::brand;
use crate::combo::Combo;
use crate::ear::{State, here};
use crate::edits;
use crate::frame::{self, Anchor, Screen, Spot};
use crate::guide::{self, Ask};
use crate::habits::{self, Habits, Pair, Wish};
use crate::hotkeys::{Heard, Hold, Hotkeys};
use crate::install;
use crate::live::{Act, Grays, Watcher};
use crate::pen::{DEMO_MINE, DEMO_TEACH, Lesson, Pen, Trouble};
use crate::reader::{AGENT, EVERYONE};
use crate::recent::{self, Recent, Talk};
use crate::samples::{self, Unfit};
use crate::settings::{Change, Link, Settings};
use crate::setup::{self, Setup};
use crate::sight::Sight;
use crate::slip::{Aside, Press, Slip, Step, Task, Todo, Voice, has_chinese, is_foreign, with_source};
use crate::{tray, update};

/// 写入后头这么久多按的 Enter 会被拦下，免得把刚写好的话发出去。
const GUARD: Duration = Duration::from_millis(400);
/// 边打边译按了 Tab，选回那一段最多试这么久。软件忙的时候会慢半拍。
const PICK_UP: Duration = Duration::from_millis(1200);
/// 有的软件要松开快捷键才能问选中了什么。等过这么久还按着，就是要说话了。
const TAP: Duration = Duration::from_millis(320);
/// 写完以后，墨条留多久。
const GOOD_NEWS: Duration = Duration::from_millis(2600);
const BAD_NEWS: Duration = Duration::from_secs(10);
/// 新版改了什么，看完一句话的工夫。
const NEWS: Duration = Duration::from_secs(5);
/// 一次最多说这么久。万一没收到“松开”，也不会一直录下去。
const LONGEST: Duration = Duration::from_secs(300);
/// 一次最多写这么多字。再长，英文写不完就会断。
pub const MOST: usize = 6000;
/// 换说话对象时，停手这么久才去重写，免得连按几下就发几次请求。
const SETTLE: Duration = Duration::from_millis(350);
/// 点了“去允许”以后，等用户在系统设置里弄好，最多等这么久。
const PERMITTING: Duration = Duration::from_secs(300);
/// 设置页里列出最近用过的这么多个软件，点一下就在里面边打边译。
const MOST_NEARBY: usize = 5;
const WRITTEN: usize = 30;

pub enum Event {
    Heard(Heard),
    /// 第几次打开、耳朵听到了什么。
    Voice(u64, Voice),
    /// 第几件活、走到哪一步。
    Step(u64, Step),
    /// 第几次打开时、用户说了以后都要这么译的。
    /// 从用户的一句话里学到的，和问的时候列给模型看的以前的要求。
    Learned(u64, Lesson, Vec<Pair>),
    /// 写出去以后用户又改了，从改动里学到的。
    Taught(Lesson, Vec<Pair>),
    /// 写出去的英文被改了：说给谁的、中文、英文、改成了什么。
    Edited {
        reader: String,
        source: String,
        english: String,
        edited: String,
    },
    Todo(u64, Box<Todo>),
    /// 第几次打开时、纸条上有几个数字键管用。
    Digits(u64, usize, bool),
    Fade(u64),
    /// 第几次打开的纸条画不出来、为什么。
    Unseen(u64, String),
    /// 设置窗口里改了什么。
    Change(Change),
    /// 托盘里点了“暂停”。
    Pause,
    /// 新版备好了，用户又走开了。
    Away,
    /// 边打边译：用户停手了，或者又动了。
    Live(Act),
    /// 托盘里点了“在某某里边打边译”。
    ToggleLive,
    /// 从右键列表里点了“写一句”。
    Write,
    /// 从系统的“服务”菜单里点的，和按快捷键一样。
    Summon,
    /// 托盘里点了“复制上一句英文”。
    Last,
    /// 刚才说过的，有到时候该忘的了。
    Stale,
}

/// 现在开着的纸条。
pub struct Open {
    capture: Capture,
    /// 按什么记着在这里说给谁：标题上的人、网站，或者软件。
    venue: String,
    anchor: Anchor,
    /// 空白纸条，用户往上面写字。
    blank: bool,
    /// 已经写完，只剩墨条。
    told: bool,
    /// 英文写进去了。
    wrote: bool,
    /// 纸上是对方的话，没有东西要写回去。
    reading: bool,
    /// 看着对方的话直接说了怎么回：选中的是对方的话，不能盖掉。
    reply: bool,
    /// 正在看、正在回的那段话。
    theirs: Option<String>,
    /// 这段英文里，用户换过的词。
    picks: Vec<Pair>,
    /// 正在问要不要记住的那样。
    offer: Option<Offer>,
    /// 边打边译的那一条。
    live: Option<Live>,
    /// 写之前看到的周围的对话。用户没打开就没有。
    sight: Option<Arc<Sight>>,
}

impl Open {
    /// 纸条自己拿着键盘焦点，不用占全局按键。
    fn has_focus(&self) -> bool {
        self.blank || keys::only_to_focus()
    }
}

/// 用户没开口要，所以写出字来才露面，写不出来就算了。
#[derive(Clone, Copy, PartialEq)]
enum Live {
    Waiting,
    Shown,
}

/// 同样的改法来了第二次，问用户以后是不是都这样。
#[derive(Clone)]
enum Offer {
    Term(Pair),
    /// 说给谁听时要写成什么样，整条。
    Manner(String),
    /// 上次写出去以后，用户自己改的那个词。
    Fix(Pair),
}

/// 交给笔的活，编上号。笔每写一步都核对：又交了新的，旧的就停。
#[derive(Default)]
pub struct Jobs {
    count: AtomicU64,
    /// 写在纸条上的那件。
    now: AtomicU64,
    /// 先悄悄写着的那件。
    ahead: AtomicU64,
}

impl Jobs {
    fn next(&self) -> u64 {
        self.count.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn now(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }

    fn wanted(&self, job: u64) -> bool {
        job == self.now() || job == self.ahead.load(Ordering::SeqCst)
    }

    /// 只要这一件，别的都停。0 就是全停。
    fn only(&self, job: u64) {
        self.now.store(job, Ordering::SeqCst);
        self.ahead.store(0, Ordering::SeqCst);
    }
}

pub struct Ahead {
    task: Task,
    job: u64,
    /// 已经写出来的，等着上纸条。
    steps: Vec<Step>,
}

impl Ahead {
    /// 最后要写的正是这一份，而且写得顺利。
    fn serves(&self, task: &Task) -> bool {
        self.task == *task && !self.steps.iter().any(|step| matches!(step, Step::Failed(_)))
    }
}

pub struct Desk {
    /// 盖在原文上的纸条，不抢焦点。
    pub over: OverlayHandle<Slip>,
    /// 空白纸条，要打字，所以拿焦点。
    pub blank: OverlayHandle<Slip>,
    pub settings: AppHandle<Settings>,
    /// 还没填密钥就没有笔。
    pub pen: Option<Arc<Pen>>,
    pub setup: Setup,
    pub habits: Habits,
    pub keys: Hotkeys,
    pub events: Sender<Event>,
    pub paused: bool,
    /// 趁用户不在时换上，才启动的。
    pub unseen: bool,
    /// 第几次打开。
    pub turn: Arc<AtomicU64>,
    pub jobs: Arc<Jobs>,
    /// 话还没听完，先悄悄写着的那一份。
    pub ahead: Option<Ahead>,
    pub open: Option<Open>,
    /// 用户从这个软件里点了“去允许”，和点的时候。允许了、回来了，就接着做。
    pub owed: Option<(Target, Instant)>,
    /// 正在录音。扔掉它就停。
    pub talk: Option<Sender<()>>,
    /// 快捷键按下时纸条已经开着，松开时再看是要重来，还是刚说完话。
    pub again: bool,
    pub watcher: Watcher,
    /// 最近用过的软件，刚用的在前。
    pub nearby: Vec<Pair>,
    /// 快捷键登记上了没有。
    pub bound: bool,
    /// 问过用户让不让按键了。
    pub asked: bool,
    /// 上一句英文，不小心关掉了还找得回来。只在内存里，退出就没了。
    pub last: String,
    /// 最近写出去的几段，只在内存里：教口气时，认得出哪些是朱批自己写的。
    pub written: VecDeque<String>,
    /// 刚才在哪个窗口说过什么，也只在内存里。
    pub recent: Recent,
    /// 正在写的这段中文，和说给谁的。写出去了才算“刚才说过的”。
    pub source: (String, String),
    /// 上一次收起纸条的时候。
    pub used: Option<Instant>,
    /// 写出去以后还在看着第几段有没有被改。写了新的，旧的就不看了。
    pub watching: Arc<AtomicU64>,
    /// 刚换上的新版改了什么。等用户写成一句，顺口说一声。
    pub news: Option<String>,
    /// 见过哪些输入框里的灰字。
    pub grays: Grays,
    /// 快捷键是在设置窗口里按的：接着说的话是要改设置，不上纸条。里面是那边现在听不听，不听就不开麦克风。
    pub to_settings: Option<Arc<AtomicBool>>,
}

impl Desk {
    pub fn run(mut self, inbox: &Receiver<Event>) {
        self.arrived();
        self.show_habits();
        for event in inbox {
            let now = self.turn.load(Ordering::SeqCst);
            if cfg!(debug_assertions) {
                note(&event, now);
            }
            match event {
                // 正看着边打边译的英文：接着细看它，按住就是说怎么改。
                Event::Heard(Heard::Summon) if self.following() == Some(Live::Shown) => {
                    if !self.look_closer() {
                        self.summon();
                    }
                }
                Event::Heard(Heard::Summon) if self.following().is_some() => self.summon(),
                // 纸条开着时先等等：按住是要说怎么改，点一下才是重来。
                Event::Heard(Heard::Summon) if self.open.as_ref().is_some_and(|open| !open.told) => self.again = true,
                Event::Heard(Heard::Summon) => self.summon(),
                Event::Heard(Heard::Tapped) if self.again => {
                    self.again = false;
                    if self.open.as_ref().is_none_or(|open| !open.blank) {
                        self.summon();
                    }
                }
                Event::Heard(Heard::Tapped) => {}
                Event::Heard(Heard::Held) => {
                    self.again = false;
                    self.listen();
                }
                Event::Heard(Heard::Released) => self.hush(),
                Event::Voice(turn, voice) if turn == now => self.voice(voice),
                Event::Heard(Heard::Press(press)) => self.press(press),
                Event::Heard(Heard::Moved) => {
                    self.moved();
                    self.arrived();
                    self.resume();
                }
                Event::Live(Act::Write(passage)) => self.write_along(passage),
                Event::Live(_) => {
                    if self.following().is_some() {
                        self.demo_says("边打边译：收起");
                        self.close();
                    }
                }
                Event::Unseen(turn, why) if turn == now => self.unseen(&why),
                Event::Unseen(..) => {}
                Event::Write => self.write_anywhere(),
                Event::Summon => self.summon(),
                Event::ToggleLive => {
                    if let Some(app) = self.nearby.first().cloned() {
                        let on = !self.lives_in(&app.0);
                        self.set_live(&app, on);
                    }
                }
                Event::Last => {
                    let kept = !matches!(platform::hand_over(&self.last).outcome, Outcome::Failed(_));
                    let (title, more) = if kept { (t!("done.last"), self.last.as_str()) } else { (t!("done.busy"), "") };
                    install::notify(title, more);
                }
                Event::Change(Change::Live(app, on)) => self.set_live(&app, on),
                Event::Change(Change::Ears(true)) => self.get_ears(),
                Event::Change(Change::Ears(false)) => {
                    here::remove();
                    self.settings.update(|_, _| ());
                }
                Event::Step(job, step) if job == self.jobs.now() => self.step(step),
                Event::Step(job, step) => {
                    if let Some(ahead) = self.ahead.as_mut().filter(|ahead| ahead.job == job) {
                        ahead.steps.push(step);
                    }
                }
                Event::Learned(turn, lesson, earlier) => self.learn(turn == now, lesson, &earlier),
                Event::Edited { reader, source, english, edited } => self.compare(&reader, source, english, edited),
                Event::Taught(lesson, earlier) => self.take_to_heart(lesson, &earlier),
                Event::Todo(turn, todo) if turn == now => self.carry_out(*todo),
                Event::Digits(turn, guesses, offer) if turn == now => {
                    if let Some(Open { blank: false, reading: false, told: false, live: None, .. }) = self.open {
                        self.keys.hold(Hold::Slip { guesses, offer });
                    }
                }
                Event::Heard(Heard::Bound { wanted, got }) => self.bound(wanted, got),
                Event::Fade(turn) if turn == now => {
                    let wrote = self.open.as_ref().is_some_and(|open| open.wrote);
                    match self.news.take_if(|_| wrote) {
                        Some(news) => {
                            self.over.update(move |slip, _| slip.tell(news, true));
                            self.fade(NEWS);
                        }
                        None => self.close(),
                    }
                }
                Event::Change(Change::Pen(pen)) => {
                    self.pen = pen;
                    self.warm_up();
                    self.ask_for_keys();
                }
                Event::Change(Change::Setup(setup)) => {
                    self.setup = setup;
                    setup::set_now(setup);
                }
                // 正在按新的快捷键，旧的先让开，不然按了旧的会弹出纸条。
                Event::Change(Change::Recording(on)) => self.keys.pause(on || self.paused),
                Event::Change(Change::Hotkey(combo)) => {
                    self.keys.bind(combo);
                    self.keys.pause(self.paused);
                }
                Event::Change(Change::DropKey(_) | Change::Wording(_)) => {}
                Event::Change(Change::Forget(chinese)) => {
                    if let Err(e) = self.habits.forget(&chinese) {
                        log!("删不掉：{e}");
                    }
                    self.show_habits();
                }
                Event::Change(Change::DropPerson(name)) => {
                    if let Err(e) = self.habits.drop_person(&name) {
                        log!("删不掉：{e}");
                    }
                    self.show_habits();
                }
                Event::Change(Change::LikeThis { reader, text }) => {
                    // 设置页自己先查过一遍，这里再查是不是朱批写的。
                    let refused = self.keep_sample(&reader, &text).err();
                    self.show_habits();
                    if let Some(why) = refused {
                        self.settings.update(move |settings, _| settings.notice = Some(why.say().into()));
                    }
                }
                Event::Stale => {
                    let now = Instant::now();
                    if let Some(next) = self.recent.tidy(now).first() {
                        self.forget_after(next.saturating_duration_since(now));
                    }
                    self.show_habits();
                }
                Event::Change(Change::ForgetRecent) => {
                    self.recent = Recent::default();
                    self.show_habits();
                }
                Event::Change(Change::Term((chinese, english))) => {
                    if let Err(e) = self.habits.learn(&chinese, &english) {
                        log!("没记住：{e}");
                    }
                    self.show_habits();
                }
                Event::Change(Change::Wish { reader, text }) => {
                    if let Err(e) = self.habits.wish(&Wish { text, reader, lasting: true, ..Wish::default() }, &[]) {
                        log!("没记住：{e}");
                    }
                    self.show_habits();
                }
                Event::Change(Change::DropSample(text)) => {
                    if let Err(e) = self.habits.drop_sample(&text) {
                        log!("删不掉：{e}");
                    }
                    self.show_habits();
                }
                Event::Change(Change::DropManner(key)) => {
                    if let Err(e) = self.habits.drop_manner(&key) {
                        log!("删不掉：{e}");
                    }
                    self.show_habits();
                }
                Event::Pause => {
                    self.paused = !self.paused;
                    self.close();
                    self.keys.pause(self.paused);
                    self.watcher.pause(self.paused);
                    tray::pause(self.paused);
                }
                // 手头没有东西，就趁这时换上新版。
                Event::Away => {
                    let all = [
                        (self.open.is_some() || self.talk.is_some(), "纸条开着"),
                        (self.owed.is_some(), "授权还没走完"),
                        (self.used.is_some_and(|at| at.elapsed() < update::LAST_MATTERS), "刚写过，英文可能还要找回来"),
                    ];
                    let holds = all.into_iter().find_map(|(holds, why)| holds.then_some(why));
                    self.settings.update_if(move |settings, _| settings.switch_unseen(holds));
                }
                // 上一次留下的，不管了。
                _ => {}
            }
        }
    }

    /// 快捷键占上了，或者没占上。
    fn bound(&mut self, wanted: Combo, got: Option<Combo>) {
        if let Some(got) = got {
            self.setup.hotkey = got;
            setup::set_now(self.setup);
            tray::pause(self.paused);
        }
        let notice = match got {
            // Wayland 上快捷键归桌面管，要用户点头。别怪到别的软件头上。
            None if keys::only_to_focus() => Some(t!("combo.portal", wanted = wanted)),
            Some(got) if got == wanted => None,
            Some(old) => Some(t!("combo.kept", wanted = wanted, old = old)),
            None => Some(t!("combo.busy", wanted = wanted)),
        };
        self.settings.update(move |settings, _| settings.bound(got, notice));
        self.bound = got.is_some();
        self.ask_for_keys();
        if got.is_none() {
            let settings = self.settings.clone();
            if self.unseen { update::when_back(move || settings.open()) } else { settings.open() }
        }
    }

    /// Wayland 桌面要用户允许一次，才能把英文贴回去。等快捷键和密钥都好了再问，一次只弹一个窗口。
    fn ask_for_keys(&mut self) {
        if keys::only_to_focus() && self.bound && self.pen.is_some() && !self.asked {
            self.asked = true;
            let settings = self.settings.clone();
            thread::spawn(move || crate::ask_to_be_allowed(&settings));
        }
    }

    pub fn warm_up(&self) {
        if let Some(pen) = &self.pen {
            pen.warm_up();
        }
    }

    fn slip(&self) -> &OverlayHandle<Slip> {
        if self.open.as_ref().is_some_and(Open::has_focus) { &self.blank } else { &self.over }
    }

    /// 只在演示时打印，自动测试靠它核对。
    fn demo_says(&self, words: &str) {
        if self.pen.as_ref().is_some_and(|pen| pen.is_demo()) {
            println!("{words}");
        }
    }

    /// 正在给用户看边打边译的英文，或者正在写。
    fn following(&self) -> Option<Live> {
        self.open.as_ref().filter(|open| !open.told).and_then(|open| open.live)
    }

    fn lives_in(&self, app: &str) -> bool {
        self.habits.live().iter().any(|(name, _)| name == app)
    }

    /// 换到别的软件了：记下来，托盘和设置页里好给它打开边打边译。
    fn arrived(&mut self) {
        let Some(front) = Target::foreground().filter(|front| front.kind == Kind::Normal && !front.app.is_empty()) else { return };
        if self.nearby.first().is_some_and(|(app, _)| *app == front.app) {
            return;
        }
        let known = self.nearby.iter().position(|(app, _)| *app == front.app).map(|at| self.nearby.remove(at));
        self.nearby.insert(0, known.unwrap_or_else(|| (front.app.clone(), platform::target::app_title(front.pid))));
        self.nearby.truncate(MOST_NEARBY);
        self.show_live();
    }

    fn set_live(&mut self, app: &Pair, on: bool) {
        if let Err(e) = self.habits.set_live(app, on) {
            log!("没记住边打边译的开关：{e}");
        }
        if !on && self.following().is_some() {
            self.close();
        }
        self.show_live();
    }

    fn show_live(&self) {
        let live = self.habits.live().to_vec();
        self.watcher.only_in(live.iter().map(|(app, _)| app.clone()).collect());
        tray::near(self.nearby.first().map(|(app, title)| (title.clone(), self.lives_in(app))));
        let nearby = self.nearby.iter().filter(|(app, _)| !self.lives_in(app)).cloned().collect();
        self.settings.update(move |settings, _| (settings.live, settings.nearby) = (live, nearby));
    }

    /// 用户写到一段落停下来了：先悄悄写，有字了才露面。
    fn write_along(&mut self, passage: Passage) {
        // 用户正看着自己叫出来的纸条，别打扰。
        if self.paused || self.pen.is_none() || self.open.as_ref().is_some_and(|open| !open.told && open.live.is_none()) {
            return;
        }
        let Some(target) = Target::foreground().filter(|front| front.kind == Kind::Normal && self.lives_in(&front.app)) else { return };
        self.close();
        self.turn.fetch_add(1, Ordering::SeqCst);
        let place = if passage.lines.is_empty() { place::find(&target, false) } else { Place::Text(passage.lines) };
        let anchor = match anchor(place) {
            Anchor::Over(spot) => Anchor::Near(spot),
            other => other,
        };
        self.habits.reload();
        let (venue, reader) = self.habits.reader(&target.app, &target.title(), target.kind == Kind::Terminal);
        let reader = reader.unwrap_or_else(|| self.setup.audience.into());
        let (source, usual, people) = (passage.text.clone(), reader.clone(), self.habits.people());
        let capture = Capture {
            target,
            selected: Some((passage.text.clone(), How::Asked)),
            password: false,
            read_only: false,
            unclear: false,
            too_long: false,
        };
        self.open = Some(Open {
            capture,
            venue,
            anchor,
            blank: false,
            told: false,
            wrote: false,
            reading: false,
            reply: false,
            theirs: None,
            picks: Vec::new(),
            offer: None,
            live: Some(Live::Waiting),
            sight: None,
        });
        self.over.update(move |slip, _| {
            slip.follow(source);
            slip.meet(usual, people);
        });
        self.write(Task { source: passage.text, reader: Some(reader), live: true, ..Task::default() });
    }

    /// 原文还在、还没变，就选中它。写回只认选中的字。
    fn pick_up(&mut self) -> bool {
        let Some(open) = &mut self.open else { return false };
        let text = open.capture.selected.as_ref().map(|(text, _)| text.clone()).unwrap_or_default();
        if !open.capture.target.is_current() || !passage::select(&text) {
            return false;
        }
        match capture(Reading::AskOnly, Duration::ZERO) {
            Some(now) if now.selected.is_some() && now.target.same_window(&open.capture.target) => {
                open.capture = now;
                true
            }
            _ => false,
        }
    }

    /// 边打边译的英文变成平常的纸条，盖在原文上，能换词、能精修、能说着改。
    fn look_closer(&mut self) -> bool {
        self.watcher.finish();
        if !self.pick_up() {
            return false;
        }
        let Some(open) = &mut self.open else { return false };
        open.live = None;
        if let Anchor::Near(spot) = open.anchor {
            open.anchor = Anchor::Over(spot);
        }
        let (events, turn) = (self.events.clone(), self.turn.load(Ordering::SeqCst));
        show(&self.over, open.anchor, false, move |slip| {
            let _ = events.send(Event::Todo(turn, Box::new(slip.settle_down())));
            let _ = events.send(Event::Digits(turn, slip.digits(), slip.offering()));
        });
        self.keys.hold(Hold::Slip { guesses: 0, offer: false });
        true
    }

    fn summon(&mut self) {
        self.to_settings = None;
        // 没有密钥，弹纸条也写不出字，直接带去填。第一次打开时，这一下就是落第一笔。
        if self.pen.is_none() {
            self.settings.open();
            return self.settings.update(|settings, tx| settings.first_stroke(tx));
        }
        let began = Instant::now();
        // Mac 上没有授权就读不到选中的字。照样给一张空白的纸，写好放进剪贴板，墨条上说清还差哪一步。
        let locked = (!platform::allowed_here()).then(|| Aside::Locked { some: platform::allowed() });
        if locked.is_some() {
            log!("系统没允许读字：{}", platform::state());
        }
        let Some(capture) = capture(if locked.is_some() { Reading::AskOnly } else { Reading::Auto }, TAP) else { return };
        if capture.target.kind == Kind::Own && self.open.is_none() {
            self.turn.fetch_add(1, Ordering::SeqCst);
            let hears = Arc::new(AtomicBool::new(false));
            self.to_settings = Some(hears.clone());
            return self.settings.update(move |settings, tx| {
                hears.store(settings.listens(), Ordering::SeqCst);
                if settings.listens() {
                    tx.focus("say", false);
                }
            });
        }
        // 密码框里不出现，也不读取。我们自己的纸条开着时，再按一次不算。
        if capture.password || matches!(capture.target.kind, Kind::Own | Kind::Shell) {
            return;
        }
        self.unfold(capture, began, locked.is_some(), locked);
    }

    /// 从任务栏或应用图标的右键列表里点的“写一句”。没有哪个软件等着接，写好就放进剪贴板。
    fn write_anywhere(&mut self) {
        if self.pen.is_none() {
            return self.settings.open();
        }
        let began = Instant::now();
        if let Some(capture) = platform::blank() {
            self.unfold(capture, began, true, None);
        }
    }

    /// 把纸条打开。`to_clipboard`：写好了放进剪贴板，不往软件里写。`aside`：空白的纸上，墨条先说这一句。
    fn unfold(&mut self, capture: Capture, began: Instant, to_clipboard: bool, aside: Option<Aside>) {
        let read = began.elapsed();
        // 看着对方的话，点进回复框又按了 Alt E：接下来写的是回复。
        let answering = self
            .open
            .as_ref()
            .filter(|open| !open.told && open.capture.target.same_window(&capture.target))
            .and_then(|open| open.theirs.clone());
        self.close();
        self.turn.fetch_add(1, Ordering::SeqCst);
        // 上一段改到哪儿算哪儿，不再看了。
        self.watching.fetch_add(1, Ordering::SeqCst);

        let selected = capture.selected.as_ref().map(|(text, _)| text.trim().to_owned());
        let reading = selected.as_deref().is_some_and(is_foreign);
        // 边看边做别的，不耽误露面。已经知道在回哪句话，就不用看。
        let looks = self.setup.looks && !reading && answering.is_none() && !to_clipboard && !capture.too_long;
        let sight = (looks && capture.target.kind == Kind::Normal).then(|| Arc::new(Sight::look()));
        let anchor = match anchor(place::find(&capture.target, selected.is_some())) {
            Anchor::Over(spot) if reading => Anchor::Near(spot),
            other => other,
        };
        let found = began.elapsed();
        let refusal = if capture.target.kind == Kind::Elevated {
            Some(t!("done.above"))
        } else if capture.too_long || !reading && selected.as_ref().is_some_and(|text| text.chars().count() > MOST) {
            Some(t!("done.long"))
        } else {
            None
        };
        let blank = selected.is_none() && refusal.is_none();
        // 要趁纸条还没拿走焦点时看。
        let suggested = (blank && !to_clipboard && capture.target.kind == Kind::Normal)
            .then(|| self.grays.suggestion(passage::look(), Instant::now()))
            .flatten();
        let theirs = if reading { selected.clone() } else { answering };
        let replying_to = theirs.clone().filter(|_| !reading);
        if self.habits.reload() {
            self.show_habits();
        }
        let (venue, reader) = self.habits.reader(&capture.target.app, &capture.target.title(), capture.target.kind == Kind::Terminal);
        let reader = reader.unwrap_or_else(|| self.setup.audience.into());
        self.open = Some(Open {
            capture,
            venue,
            anchor,
            blank,
            told: refusal.is_some(),
            wrote: false,
            reading,
            reply: to_clipboard,
            theirs,
            picks: Vec::new(),
            offer: None,
            live: None,
            sight,
        });
        if let (true, Some(pen)) = (blank, &self.pen) {
            pen.warm_up();
            pen.prick_up_ears();
        }

        self.show_live();
        let (usual, people) = (reader.clone(), self.habits.people());
        let (source, answering) = (selected.clone(), replying_to.clone());
        let has_focus = blank || keys::only_to_focus();
        if has_focus && let Some(sight) = self.sight() {
            sight.hold();
        }
        if has_focus {
            keys::earn_focus();
        }
        show(self.slip(), anchor, has_focus, move |slip| {
            match source {
                _ if refusal.is_some() => slip.tell(refusal.unwrap_or_default(), false),
                Some(text) if reading => slip.read(text),
                Some(text) => slip.begin(text),
                None => {
                    slip.compose();
                    slip.suggested = suggested;
                    slip.aside = aside;
                }
            }
            slip.replying_to = answering;
            slip.meet(usual, people);
        });
        self.slip().after_presented(move |_, outcome, _| {
            println!(
                "露面 {} 毫秒（取词 {}，定位 {}）{}",
                began.elapsed().as_millis(),
                read.as_millis(),
                (found - read).as_millis(),
                if outcome.is_presented() { "" } else { "，没显示出来" },
            );
        });
        self.make_sure_it_shows();
        if refusal.is_some() {
            return self.fade(BAD_NEWS);
        }
        if has_focus && !cfg!(target_os = "macos") && !keys::only_to_focus() {
            self.make_sure_of_keys();
        }
        if !has_focus {
            let mixed = selected.as_deref().is_some_and(has_chinese);
            self.keys.hold(match (reading, mixed) {
                (false, _) => Hold::Slip { guesses: 0, offer: false },
                // 里面也有中文，说不定是用户自己的：Tab 换成写英文。
                (true, true) => Hold::Live,
                (true, false) => Hold::Escape,
            });
        }
        if let Some(text) = selected {
            self.write(Task { source: text, reading, replying_to, reader: Some(reader), ..Task::default() });
        }
    }

    /// 没有显卡接口的电脑上纸条画不出来，多半是 Linux 没装 Mesa。每次都重新试，装好了不用重启。
    fn make_sure_it_shows(&self) {
        let (slip, turn, now) = (self.slip().clone(), self.turn.load(Ordering::SeqCst), self.turn.clone());
        let events = self.events.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            if now.load(Ordering::SeqCst) == turn
                && let Some(why) = slip.failure()
            {
                let _ = events.send(Event::Unseen(turn, why));
            }
        });
    }

    /// 看不见的纸条不能接着拿走 Enter 和 Esc，立刻收起，再说清楚缺什么。
    fn unseen(&mut self, why: &str) {
        log!("纸条画不出来：{why}");
        self.close();
        let more = if cfg!(target_os = "linux") { t!("slip.unseen_linux") } else { t!("slip.unseen_more") };
        install::notify(t!("slip.unseen"), more);
    }

    /// 正好在切换的那一刻松开快捷键，Windows 会不给键盘；X11 上窗口还没摆出来就要，也会被拒绝。
    /// 不给的话，字就打进了前面的软件。看一眼，没拿到就再要。
    fn make_sure_of_keys(&self) {
        let (slip, turn, now) = (self.slip().clone(), self.turn.load(Ordering::SeqCst), self.turn.clone());
        thread::spawn(move || {
            for _ in 0..6 {
                thread::sleep(Duration::from_millis(30));
                let ours = Target::foreground().is_none_or(|front| front.kind == Kind::Own);
                if ours || now.load(Ordering::SeqCst) != turn {
                    return;
                }
                keys::earn_focus();
                slip.request_keys();
            }
            log!("纸条露面了，却没拿到键盘");
        });
    }

    /// 按住了快捷键：打开麦克风，边录边听写。
    fn listen(&mut self) {
        let ready = match &self.to_settings {
            Some(hears) => hears.load(Ordering::SeqCst),
            None => self.open.as_ref().is_some_and(|open| !open.told),
        };
        let Some(pen) = self.pen.clone().filter(|_| ready) else { return };
        if !pen.hears() && self.to_settings.is_some() {
            return self.voice(Voice::Failed(Trouble::NoEars));
        }
        if !pen.hears() {
            return self.change(|slip| {
                slip.aside = Some(Aside::Trouble(Trouble::NoEars));
                Todo::Nothing
            });
        }
        let turn = self.turn.load(Ordering::SeqCst);
        let (stop, stopped) = mpsc::channel::<()>();
        let (sound, inbox) = mpsc::channel::<Vec<i16>>();
        self.talk = Some(stop);

        // 蓝牙耳机要一两秒才打开，不能让调度等它。真的开始录了才说“在听”，免得头几个字白说。
        let (events, demo) = (self.events.clone(), pen.is_demo());
        thread::spawn(move || {
            let began = Instant::now();
            let levels = events.clone();
            let hear = move |piece: &[i16]| {
                let _ = levels.send(Event::Voice(turn, Voice::Level(mic::loudness(piece))));
                let _ = sound.send(piece.to_vec());
            };
            if demo {
                let _ = events.send(Event::Voice(turn, Voice::Start));
                return pretend(hear, &stopped);
            }
            let mic = Mic::open(hear);
            let _ = events.send(Event::Voice(turn, Voice::Start));
            match mic {
                Ok(mic) => {
                    println!("麦克风打开用了 {} 毫秒", began.elapsed().as_millis());
                    if stopped.recv_timeout(LONGEST) == Err(mpsc::RecvTimeoutError::Timeout) {
                        let _ = events.send(Event::Voice(turn, Voice::Ended));
                    }
                    mic.finish();
                }
                Err(why) => {
                    let _ = events.send(Event::Voice(turn, Voice::Failed(why.into())));
                }
            }
        });
        let teaching = demo && self.open.as_ref().is_some_and(|open| open.theirs.as_deref() == Some(DEMO_MINE));
        let (events, now, words) = (self.events.clone(), self.turn.clone(), self.habits.words());
        thread::spawn(move || {
            if teaching {
                inbox.iter().for_each(drop);
                let _ = events.send(Event::Voice(turn, Voice::Done(DEMO_TEACH.into())));
                return;
            }
            let mut last = String::new();
            let heard = pen.listen(&words, &inbox, &mut |words| {
                if words != last {
                    last = words.to_owned();
                    let _ = events.send(Event::Voice(turn, Voice::Words(last.clone())));
                }
                now.load(Ordering::SeqCst) == turn
            });
            let _ = events.send(Event::Voice(turn, heard.map_or_else(Voice::Failed, Voice::Done)));
        });
    }

    /// 松手了。
    fn hush(&mut self) {
        if self.talk.take().is_some() {
            self.voice(Voice::Ended);
        }
    }

    fn voice(&mut self, voice: Voice) {
        if self.to_settings.is_none() {
            return self.change(move |slip| slip.hear(voice));
        }
        let (words, done) = match voice {
            Voice::Start => (String::new(), false),
            Voice::Words(words) => (words, false),
            Voice::Done(words) => (words, true),
            Voice::Failed(why) => {
                return self.settings.update(move |settings, _| {
                    if why == Trouble::NoEars && here::state() != State::Unable {
                        return settings.offer_ears();
                    }
                    settings.not_heard(why.say().into());
                });
            }
            Voice::Level(_) | Voice::Ended => return,
        };
        self.settings.update(move |settings, tx| {
            if settings.listens() {
                settings.dictated(&words, done, tx);
            }
        });
    }

    /// 叫笔写这一段。已经提前写着的话，接着用。
    fn write(&mut self, task: Task) {
        self.study(&task);
        let who = task.reader.clone().unwrap_or_else(|| self.setup.audience.into());
        self.source = (task.source.clone(), who.id().to_owned());
        match self.ahead.take().filter(|ahead| ahead.serves(&task)) {
            Some(ahead) => {
                self.jobs.only(ahead.job);
                self.demo_says("提前写的用上了");
                for step in ahead.steps {
                    self.step(step);
                }
            }
            None => {
                let job = self.jobs.next();
                self.jobs.only(job);
                self.hand_over(task, job);
            }
        }
    }

    /// 刚才在这个窗口跟同一个人说过的，听懂“他”“那个”用。看对方的话时用不着。
    fn just_said(&mut self, task: &Task) -> Vec<Pair> {
        if task.reading {
            return Vec::new();
        }
        let who = task.reader.clone().unwrap_or_else(|| self.setup.audience.into());
        self.talking_to(who.id()).map(|talk| self.recent.at(&talk, Instant::now())).unwrap_or_default()
    }

    /// 写出去了，记住这一句，后面的话可能接着它说。
    fn just_wrote(&mut self, said: Option<(Talk, String)>, english: &str) {
        let Some((talk, chinese)) = said else { return };
        let now = Instant::now();
        let first = self.recent.tidy(now).is_empty();
        self.recent.add(talk, &chinese, english, now);
        self.show_habits();
        if first {
            self.forget_after(recent::FRESH);
        }
    }

    /// 到时候把刚才说过的删掉。只要还有，就只有一个钟在走。
    fn forget_after(&self, wait: Duration) {
        let events = self.events.clone();
        thread::spawn(move || {
            thread::sleep(wait);
            let _ = events.send(Event::Stale);
        });
    }

    fn talking_to(&self, reader: &str) -> Option<Talk> {
        let target = &self.open.as_ref()?.capture.target;
        Talk::new(&target.app, &target.title(), reader)
    }

    /// 先悄悄写着，写出来的留着，不上纸条。
    fn write_ahead(&mut self, task: Task) {
        if self.ahead.as_ref().is_some_and(|ahead| ahead.serves(&task)) {
            return;
        }
        let job = self.jobs.next();
        self.jobs.ahead.store(job, Ordering::SeqCst);
        self.hand_over(task.clone(), job);
        self.ahead = Some(Ahead { task, job, steps: Vec::new() });
    }

    /// 用户这次说的话里，有没有以后也用得上的。
    fn study(&self, task: &Task) {
        let Some(pen) = self.pen.clone() else { return };
        let task = task.clone().fitted(&self.habits, self.setup.audience.into());
        if pen.is_demo() {
            // 只在演示时打印，自动测试靠它核对输入法打出了什么。
            println!("原文：{}", task.source);
            if let Some(note) = task.notes.last() {
                println!("要求：{note}");
            }
        }
        if !task.unsettled && !task.refine && !task.mending {
            let (pen, task, events) = (pen.clone(), task.clone(), self.events.clone());
            let turn = self.turn.load(Ordering::SeqCst);
            let earlier = task.reader.as_ref().map(|reader| self.habits.wishes(reader.id())).unwrap_or_default();
            thread::spawn(move || {
                let lesson = pen.learn(&task, &earlier);
                if lesson != Lesson::default() {
                    let _ = events.send(Event::Learned(turn, lesson, earlier));
                }
            });
        }
    }

    /// 交给笔，写一步交一步。
    fn hand_over(&mut self, task: Task, job: u64) {
        let Some(pen) = self.pen.clone() else { return };
        let mut task = task.fitted(&self.habits, self.setup.audience.into());
        task.earlier = self.just_said(&task);
        if !task.earlier.is_empty() || !task.samples.is_empty() {
            self.demo_says(&format!("带上：前文 {} 句，样子 {} 段", task.earlier.len(), task.samples.len()));
        }
        let (setup, events, jobs) = (self.setup, self.events.clone(), self.jobs.clone());
        let (sight, demo) = (self.sight(), pen.is_demo());
        thread::spawn(move || {
            if task.unsettled {
                thread::sleep(SETTLE);
                if !jobs.wanted(job) {
                    return;
                }
            }
            let mut hand = |step| jobs.wanted(job) && events.send(Event::Step(job, step)).is_ok();
            if let Some(sight) = sight {
                task.around = sight.words().to_owned();
                if demo {
                    println!("看到：{}", task.around.replace('\n', " / "));
                }
                if !task.around.is_empty() {
                    hand(Step::Looked);
                }
            }
            // 哪几个词是照用户记住的写的，画上墨线。
            hand(Step::Terms(task.terms.iter().map(|(_, english)| english.clone()).collect()));
            pen.write(&task, setup, &mut hand);
        });
    }

    fn sight(&self) -> Option<Arc<Sight>> {
        self.open.as_ref().and_then(|open| open.sight.clone())
    }

    /// 写出去以后接着看一会儿，用户改了就交回来。
    fn watch_edits(&self, english: &str) {
        let ((source, reader), english) = (self.source.clone(), english.to_owned());
        let (events, watching) = (self.events.clone(), self.watching.clone());
        let mine = watching.fetch_add(1, Ordering::SeqCst) + 1;
        thread::spawn(move || {
            if let Some(edited) = edits::watch(&english, || watching.load(Ordering::SeqCst) == mine) {
                let _ = events.send(Event::Edited { reader, source, english, edited });
            }
        });
    }

    /// 改动里有没有以后也用得上的，请笔看一看。
    fn compare(&self, reader: &str, source: String, english: String, edited: String) {
        let Some(pen) = self.pen.clone().filter(|_| self.setup.learns) else { return };
        self.demo_says(&format!("改成了：{edited}"));
        let reader = self.habits.reader_called(reader);
        let (task, events) =
            (Task { source, reader, ..Task::default() }.fitted(&self.habits, self.setup.audience.into()), self.events.clone());
        let earlier = task.reader.as_ref().map(|reader| self.habits.wishes(reader.id())).unwrap_or_default();
        thread::spawn(move || {
            let lesson = pen.compare(&task, &english, &edited, &earlier);
            if lesson != Lesson::default() {
                let _ = events.send(Event::Taught(lesson, earlier));
            }
        });
    }

    /// 从改动里学到的先放着，不打断用户；下次用得上时再问。
    fn take_to_heart(&mut self, lesson: Lesson, earlier: &[Pair]) {
        for (chinese, english) in lesson.terms {
            if let Err(e) = self.habits.corrected(&chinese, &english) {
                log!("没记下改过的词：{e}");
            }
        }
        let later = match lesson.wish.map(|wish| self.habits.wish(&wish, earlier)) {
            Some(Ok(habits::Heard::Again(key))) => self.habits.ask_later(&key),
            Some(Err(e)) => Err(e),
            _ => Ok(()),
        };
        if let Err(e) = later {
            log!("没记下改动里的要求：{e}");
        }
        self.demo_says("改动：记下了，下次问");
    }

    /// 英文好了：上次改过的词又用到了，或者有该问的要求，就问一句以后是不是都这样。
    fn ask_about_edits(&mut self) {
        if !self.setup.learns
            || self.open.as_ref().is_none_or(|open| open.told || open.reading || open.live.is_some() || open.offer.is_some())
        {
            return;
        }
        if let Some((chinese, chosen)) = self.habits.correction_in(&self.source.0) {
            let words = t!("habits.fixed", chinese = chinese, chosen = chosen);
            self.offer(Offer::Fix((chinese, chosen)), words);
        } else if let Some(key) = self.habits.due(&self.source.1) {
            let words = habits::question(&key);
            self.offer(Offer::Manner(key), words);
        }
    }

    /// 记下以后都用得上的。纸条还开着就说一声，关了也照样记。
    fn learn(&mut self, showing: bool, lesson: Lesson, earlier: &[Pair]) {
        let mut said = Vec::new();
        match lesson.wish.map(|wish| self.habits.wish(&wish, earlier)) {
            Some(Ok(habits::Heard::Kept(what))) => said.push(what),
            Some(Ok(habits::Heard::Again(key))) if showing => {
                let words = habits::question(&key);
                self.offer(Offer::Manner(key), words);
            }
            Some(Err(e)) => log!("没记住：{e}"),
            _ => {}
        }
        self.remember(showing, lesson.terms, said);
    }

    fn offer(&mut self, what: Offer, words: String) {
        if let Some(open) = self.open.as_mut().filter(|open| !open.told) {
            open.offer = Some(what);
            self.change(move |slip| slip.offer(words));
        }
    }

    fn remember(&mut self, showing: bool, terms: Vec<Pair>, mut said: Vec<String>) {
        for (chinese, english) in terms {
            match self.habits.learn(&chinese, &english) {
                Ok(()) => said.push(format!("{chinese} → {english}")),
                Err(e) => log!("没记住：{e}"),
            }
        }
        self.show_habits();
        if showing && !said.is_empty() {
            let said = said.join("，");
            if self.pen.as_ref().is_some_and(|pen| pen.is_demo()) {
                println!("记住：{said}");
            }
            self.change(move |slip| {
                slip.learned(&said);
                Todo::Nothing
            });
        }
    }

    fn show_habits(&mut self) {
        let (terms, manners, people) = (self.habits.terms().to_vec(), self.habits.kept_manners(), self.habits.people());
        let (samples, recent) = (self.habits.samples().to_vec(), self.recent.tidy(Instant::now()).len());
        self.settings.update(move |settings, _| {
            settings.recent = recent;
            (settings.terms, settings.manners, settings.people, settings.samples) = (terms, manners, people, samples);
        });
        self.show_live();
    }

    /// 选中的是用户自己写的英文，以后照这个口气写。没说给谁，就是平时在这个软件里说给的那个。
    fn write_like(&mut self, text: &str, said: &str) {
        let usual = || {
            let target = &self.open.as_ref()?.capture.target;
            self.habits.reader(&target.app, &target.title(), target.kind == Kind::Terminal).1
        };
        let who = samples::meant_for(said, &self.habits.people())
            .unwrap_or_else(|| usual().unwrap_or_else(|| self.setup.audience.into()).id().to_owned());
        // agent 不看口气，记在它名下就白教了。
        let who = if who == AGENT { EVERYONE.to_owned() } else { who };
        match self.keep_sample(&who, text) {
            Ok(()) => self.remember(true, Vec::new(), vec![samples::kept(&who)]),
            Err(why) => self.change(move |slip| {
                slip.aside = Some(Aside::Unfit(why));
                Todo::Nothing
            }),
        }
    }

    fn keep_sample(&mut self, who: &str, text: &str) -> Result<(), Unfit> {
        let text = samples::fit(text, &self.written)?;
        self.habits.add_sample(who, &text).map_err(|e| {
            log!("没记住口气：{e}");
            Unfit::Unsaved
        })
    }

    fn step(&mut self, step: Step) {
        let shows = match &step {
            Step::Draft(words) | Step::Final(words) => !words.trim().is_empty(),
            _ => false,
        };
        match self.following() {
            // 没人叫它，写不出来就悄悄收起，不弹设置也不报错。
            Some(_) if matches!(step, Step::Failed(_)) => return self.close(),
            Some(Live::Waiting) if shows => {
                let Some(open) = &mut self.open else { return };
                open.live = Some(Live::Shown);
                show(&self.over, open.anchor, false, move |slip| {
                    slip.take(step);
                });
                self.demo_says("边打边译：露面");
                return self.keys.hold(Hold::Live);
            }
            _ => {}
        }
        if let Step::Final(english) = &step
            && self.open.as_ref().is_some_and(|open| !open.reading)
        {
            self.last.clone_from(english);
            tray::written();
        }
        if let Step::Reader(who) = &step {
            self.source.1 = who.id().to_owned();
        }
        if let (Step::Guesses(notes), Some(Open { reading: true, .. })) = (&step, &self.open)
            && self.pen.as_ref().is_some_and(|pen| pen.is_demo())
        {
            println!("读完：{} 处话里有话", notes.len());
        }
        if let Step::Failed(why @ (Trouble::BadKey | Trouble::SignedOut)) = step {
            // 密钥被停用了，或者登录失效了，留在原地也没用，把设置打开。
            self.settings.update(move |settings, _| settings.link = Link::Trouble(why));
            self.settings.open();
        }
        let done = matches!(step, Step::Final(_));
        self.change(move |slip| slip.take(step));
        if done {
            self.ask_about_edits();
        }
    }

    fn press(&self, press: Press) {
        // 边打边译时 Tab 是换上，不是换人。
        let press = if self.following().is_some() && press == Press::Reader { Press::Enter } else { press };
        if self.open.is_some() {
            self.change(move |slip| slip.press(press));
        }
    }

    /// 在界面线程上改状态，要做的事再交回来。
    fn change(&self, change: impl FnOnce(&mut Slip) -> Todo + Send + 'static) {
        let (events, turn) = (self.events.clone(), self.turn.load(Ordering::SeqCst));
        self.slip().update(move |slip, tx| {
            let before = (slip.digits(), slip.offering());
            let todo = change(slip);
            if todo != Todo::Nothing {
                let _ = events.send(Event::Todo(turn, Box::new(todo)));
            }
            // 朱批来了就占住数字键，不算数了就还回去。
            let (guesses, offer) = (slip.digits(), slip.offering());
            if cfg!(target_os = "macos") && before.0 == 0 && guesses > 0 {
                // 朱批落下的那一下，触控板轻轻一震。系统里关了就没有。
                tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
            }
            if (guesses, offer) != before {
                let _ = events.send(Event::Digits(turn, guesses, offer));
            }
        });
    }

    fn carry_out(&mut self, todo: Todo) {
        match todo {
            Todo::Nothing => {}
            Todo::Translate(task) => {
                self.start_over();
                if let Some(open) = self.open.as_mut().filter(|open| open.reading && !task.reading) {
                    // 看完对方的话，接着说怎么回。
                    open.reading = false;
                    open.reply = task.replying_to.is_some();
                    open.theirs = task.replying_to.clone();
                    self.keys.hold(Hold::Slip { guesses: 0, offer: false });
                }
                self.write(task);
            }
            Todo::Ahead(task) => self.write_ahead(task),
            Todo::Address(reader, task) => {
                if self.pen.as_ref().is_some_and(|pen| pen.is_demo()) {
                    println!("说给：{}", reader.name);
                }
                if let Some(open) = &self.open
                    && let Err(e) = self.habits.remember_reader(&open.venue, &reader)
                {
                    log!("没记住说给谁：{e}");
                }
                if let Some(task) = task {
                    self.start_over();
                    self.write(task);
                }
            }
            Todo::Meet(who) => {
                if self.pen.as_ref().is_some_and(|pen| pen.is_demo()) {
                    println!("认得了：{}", who.name);
                }
                if let Err(e) = self.habits.meet(&who) {
                    log!("没记住说给谁：{e}");
                }
                self.show_habits();
            }
            Todo::ReadBack(english) => self.read_back(english),
            Todo::LookOver(task) => {
                let Some(pen) = self.pen.clone() else { return };
                let mut task = task.fitted(&self.habits, self.setup.audience.into());
                task.earlier = self.just_said(&task);
                let (setup, events, jobs, job) = (self.setup, self.events.clone(), self.jobs.clone(), self.jobs.now());
                let sight = self.sight();
                thread::spawn(move || {
                    task.around = sight.map(|sight| sight.words().to_owned()).unwrap_or_default();
                    pen.look_over(&task, setup, &mut |step| jobs.wanted(job) && events.send(Event::Step(job, step)).is_ok());
                });
            }
            Todo::Swapped { chinese, chosen, english } => {
                let Some(open) = &mut self.open else { return };
                open.picks.retain(|(c, _)| *c != chinese);
                if let Some(chosen) = chosen {
                    open.picks.push((chinese.clone(), chosen.clone()));
                    if self.habits.seen(&chinese, &chosen) {
                        let words = t!("habits.always_write", chosen = chosen);
                        self.offer(Offer::Term((chinese, chosen)), words);
                    }
                }
                self.read_back(english);
            }
            Todo::Offered => {
                let noted = match self.open.as_ref().and_then(|open| open.offer.as_ref()) {
                    Some(Offer::Manner(key)) => self.habits.asked_about(key),
                    Some(Offer::Fix(term)) => self.habits.asked_term(term),
                    _ => Ok(()),
                };
                if let Err(e) = noted {
                    log!("没记下问过了：{e}");
                }
            }
            Todo::Keep => match self.open.as_mut().and_then(|open| open.offer.take()) {
                Some(Offer::Term(term)) => self.remember(true, vec![term], Vec::new()),
                Some(Offer::Fix((chinese, chosen))) => {
                    self.remember(true, vec![(chinese.clone(), chosen.clone())], Vec::new());
                    self.change(move |slip| slip.use_term(&chinese, &chosen));
                }
                Some(Offer::Manner(key)) => match self.habits.keep_manner(&key) {
                    Ok(()) => self.remember(true, Vec::new(), vec![habits::kept(&key)]),
                    Err(e) => log!("没记住：{e}"),
                },
                None => {}
            },
            Todo::LikeThis { text, said } => self.write_like(&text, &said),
            Todo::Write(english) => self.put(&english, write_back),
            Todo::WriteBoth { source, english } => match &self.open {
                // 终端里贴不了好几行，只写英文。
                Some(open) if open.capture.target.kind == Kind::Terminal => self.put(&english, write_back),
                _ => self.put(&with_source(&source, &english), write_lines),
            },
            Todo::Stuck => {
                if let Some(open) = &mut self.open {
                    open.told = true;
                }
                self.keys.hold(Hold::Nothing);
                self.fade(BAD_NEWS);
            }
            Todo::Close => {
                if self.following().is_some() {
                    self.watcher.dismiss();
                }
                self.close();
            }
            Todo::GetEars => self.get_ears(),
            Todo::Settings => {
                self.close();
                self.settings.open();
            }
            Todo::Allow => {
                let target = self.open.as_ref().map(|open| open.capture.target.clone());
                self.close();
                let settings = self.settings.clone();
                // 一个软件都没允许过：设置窗口里也说清怎么点，允许了自己会收起来。
                if !platform::allowed() {
                    thread::spawn(move || crate::ask_to_be_allowed(&settings));
                }
                if let Some(target) = target {
                    platform::ask_for(&target);
                    self.owed = Some((target.clone(), Instant::now()));
                    thread::spawn(move || show_the_way(&target));
                }
                crate::open_access_page();
            }
        }
    }

    /// 下载在本机听写的模型。要好几分钟，用户多半已经去干别的了，好了、没成都说一声。
    fn get_ears(&self) {
        let (over, settings) = (self.over.clone(), self.settings.clone());
        thread::spawn(move || {
            // 百分之几由界面自己去问，这里只叫它们重画。
            let done = here::fetch(|| {
                over.update(|_, _| ());
                settings.update(|_, _| ());
            });
            match done {
                Ok(()) if here::ready() => install::notify(t!("ears.ready"), t!("ears.ready_more")),
                Ok(()) => false,
                Err(why) => {
                    log!("听写的模型没下成：{why}");
                    install::notify(t!("ears.failed"), why)
                }
            };
        });
    }

    /// 英文要重写了，之前换过的词不作数。
    fn start_over(&mut self) {
        if let Some(open) = &mut self.open {
            (open.picks, open.offer) = (Vec::new(), None);
        }
    }

    fn read_back(&self, english: String) {
        let Some(pen) = self.pen.clone() else { return };
        let (setup, events, job) = (self.setup, self.events.clone(), self.jobs.now());
        thread::spawn(move || {
            if let Some(step) = pen.read_back(&english, setup) {
                let _ = events.send(Event::Step(job, step));
            }
        });
    }

    /// 把英文写回去，然后只留墨条说一声。
    fn put(&mut self, english: &str, write: fn(&Capture, &str) -> Report) {
        for (chinese, chosen) in self.open.as_mut().map(|open| std::mem::take(&mut open.picks)).unwrap_or_default() {
            if let Err(e) = self.habits.notice(&chinese, &chosen) {
                log!("没记下这次的换法：{e}");
            }
        }
        let mut astray = false;
        if self.following().is_some() {
            self.watcher.finish();
            platform::keys::wait_tab_up(TAP);
            let began = Instant::now();
            while !self.pick_up() {
                if began.elapsed() > PICK_UP {
                    // 按 Tab 的同时字又变了：英文对不上了，不动原文，英文留在剪贴板上。
                    astray = true;
                    break;
                }
                thread::sleep(Duration::from_millis(40));
            }
        }
        let (chinese, reader) = &self.source;
        let said = self.talking_to(reader).map(|talk| (talk, chinese.clone()));
        self.last = english.to_owned();
        self.written.push_back(english.to_owned());
        if self.written.len() > WRITTEN {
            self.written.pop_front();
        }
        tray::written();
        let Some(open) = &mut self.open else { return };
        if open.has_focus() {
            // 焦点一回到原来的窗口，多按的 Enter 就会落进去，所以先占住。
            self.keys.hold(Hold::Slip { guesses: 0, offer: false });
            // 先让开，焦点才能回到原来的窗口。
            put_away(&self.blank);
            // 当时快捷键一直按着，没法问有没有选中文字。现在松开了，补问一次。
            if open.blank
                && open.capture.unclear
                && open.capture.target.bring_back()
                && let Some(now) = capture(Reading::Auto, TAP)
                && now.target.same_window(&open.capture.target)
                && now.selected.is_none()
            {
                open.capture = now;
            }
        }
        if open.reply
            && let Some(now) = capture(Reading::Auto, TAP)
            && now.target.same_window(&open.capture.target)
            && now.selected.is_none()
            && !now.unclear
            && !now.read_only
        {
            // 说完以后点进了回复框，直接写到光标处。
            open.capture = now;
            open.reply = false;
        }
        let watchable = self.setup.learns && !astray && !open.reply && open.capture.target.kind == Kind::Normal;
        let report = if astray || open.reply { platform::hand_over(english) } else { write(&open.capture, english) };
        let pressed = Instant::now();
        let (message, good) = if astray && matches!(report.outcome, Outcome::Copied(_)) {
            (t!("done.changed").into(), false)
        } else if open.reply && matches!(report.outcome, Outcome::Copied(_)) {
            (if open.theirs.is_some() { t!("done.reply", paste = brand::PASTE) } else { t!("done.ready", paste = brand::PASTE) }, true)
        } else {
            explain(&report, open.capture.selected.is_some())
        };
        println!("写回 {} 毫秒，{:?}", report.took.as_millis(), report.outcome);
        let said = said.filter(|_| good);
        // 两份都贴上的是照项目规矩写的，改动看不出口气。
        let watched = watchable && !has_chinese(english) && matches!(report.outcome, Outcome::Replaced | Outcome::Inserted);
        if cfg!(debug_assertions) {
            println!("  · {report:?}");
        }
        if keys::only_to_focus() {
            // 这时再露面会把焦点抢走。写成了不用说，看得见；没写成就发一条系统通知。
            if !matches!(report.outcome, Outcome::Replaced | Outcome::Inserted) {
                install::notify(brand::NAME, &message);
            }
            self.just_wrote(said, english);
            if watched {
                self.watch_edits(english);
            }
            return self.close();
        }
        open.blank = false;
        (open.told, open.wrote) = (true, good);
        show(&self.over, open.anchor, false, move |slip| slip.tell(message, good));
        self.just_wrote(said, english);
        if watched {
            self.watch_edits(english);
        }

        self.fade(if good { GOOD_NEWS } else { BAD_NEWS });
        thread::sleep(GUARD.saturating_sub(pressed.elapsed()));
        self.keys.hold(Hold::Nothing);
    }

    /// 墨条上的话说这么久就收起来。
    fn fade(&self, after: Duration) {
        let (events, turn) = (self.events.clone(), self.turn.load(Ordering::SeqCst));
        thread::spawn(move || {
            thread::sleep(after);
            let _ = events.send(Event::Fade(turn));
        });
    }

    /// 从系统设置允许完、回到原来的软件：接着做刚才被拦下的那件事，不用再按一次快捷键。
    fn resume(&mut self) {
        let Some((target, since)) = &self.owed else { return };
        if since.elapsed() > PERMITTING {
            self.owed = None;
        } else if self.open.is_none() && Target::foreground().is_some_and(|front| front.app == target.app) && platform::allowed_in(target) {
            self.owed = None;
            // 刚切回来，等光标回到原来的地方。
            thread::sleep(SETTLE);
            self.summon();
        }
    }

    /// 切到别的窗口就收起来：不收的话，别处的 Enter 也会被占着。
    fn moved(&mut self) {
        let Some(open) = self.open.as_ref().filter(|open| !open.told) else { return };
        let stays = match Target::foreground() {
            Some(front) if open.blank => front.kind == Kind::Own,
            Some(front) => front.same_window(&open.capture.target),
            // 切换的一瞬间可能谁都不在前面，等下一次通知。
            None => true,
        };
        if !stays {
            self.close();
        }
    }

    fn close(&mut self) {
        self.talk = None;
        if let Some(open) = self.open.take() {
            self.used = Some(Instant::now());
            self.turn.fetch_add(1, Ordering::SeqCst);
            self.jobs.only(0);
            self.ahead = None;
            self.keys.hold(Hold::Nothing);
            let slip = if open.has_focus() { &self.blank } else { &self.over };
            put_away(slip);
            slip.update(|slip, _| slip.leave());
            if open.blank && Target::foreground().is_none_or(|front| front.kind == Kind::Own) {
                open.capture.target.bring_back();
            }
        }
    }
}

/// 摆好位置再露面，一步做完，不会先在旧位置闪一下。
/// 要键盘焦点也得排在露面之后，否则会被忽略。
fn show(overlay: &OverlayHandle<Slip>, anchor: Anchor, take_keys: bool, change: impl FnOnce(&mut Slip) + Send + 'static) {
    let handle = overlay.clone();
    overlay.update(move |slip, tx| {
        tx.instant();
        change(slip);
        let displays = rune::displays();
        let screens: Vec<Screen> = displays
            .iter()
            .map(|d| {
                // 和平台层说的坐标同一种单位：Windows 和 X11 是像素，macOS 和 Wayland 是点。
                let [left, top, width, height] = d.native_bounds();
                let points = f64::from(d.size.0) / d.scale;
                let taken = f64::from(d.work_area().0.1 - d.position.1).max(0.0) / d.scale;
                Screen {
                    left: left as i32,
                    top: top as i32,
                    width: width as i32,
                    height: height as i32,
                    scale: (width / points) as f32,
                    taken: taken as f32,
                }
            })
            .collect();
        let at = frame::screen_at(&screens, anchor.spot().middle());
        if let Some(screen) = screens.get(at) {
            let frame = if slip.centered { frame::center(screen) } else { frame::place(anchor, screen) };
            slip.frame = frame;
            handle.set_display(displays[at].id.clone().map_or(DisplayTarget::Primary, DisplayTarget::Id));
            handle.set_placement(Some(OverlayPlacement::Rect { x: frame.x, y: frame.y, width: frame.width, height: frame.height }));
        }
        if take_keys {
            keys::write_chinese();
        }
        handle.show();
        if take_keys {
            handle.request_keys();
        }
    });
}

/// 收起之前先把输入法换回去，焦点回到原来的窗口时，用户的键盘还是原来的样子。
fn put_away(slip: &OverlayHandle<Slip>) {
    let handle = slip.clone();
    slip.update(move |_, _| {
        keys::switch_back();
        handle.hide();
    });
}

/// 调试版把经过的事记下来，偶发的毛病靠它查。不记文字内容。
fn note(event: &Event, now: u64) {
    static BEGAN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let ms = BEGAN.get_or_init(Instant::now).elapsed().as_millis();
    match event {
        Event::Heard(heard) => println!("  · {ms} {heard:?}（第 {now} 次）"),
        Event::Voice(_, Voice::Level(_) | Voice::Words(_)) | Event::Step(_, Step::Draft(_)) => {}
        Event::Voice(turn, voice) => println!("  · {ms} 听 {turn} {:?}", std::mem::discriminant(voice)),
        Event::Step(turn, step) => println!("  · {ms} 写 {turn} {:?}", std::mem::discriminant(step)),
        Event::Stale => println!("  · {ms} 该忘的忘掉"),
        Event::Todo(turn, todo) => println!("  · {ms} 做 {turn} {:?}", std::mem::discriminant(&**todo)),
        Event::Fade(turn) => println!("  · {ms} 收起 {turn}"),
        Event::Unseen(turn, _) => println!("  · {ms} 画不出来 {turn}"),
        Event::Learned(turn, lesson, _) => {
            println!("  · {ms} 学到 {turn} 译法 {} 条，要求 {} 条", lesson.terms.len(), usize::from(lesson.wish.is_some()))
        }
        Event::Edited { .. } => println!("  · {ms} 写出去的又改了"),
        Event::Taught(lesson, _) => {
            println!("  · {ms} 从改动里学到译法 {} 条，要求 {} 条", lesson.terms.len(), usize::from(lesson.wish.is_some()))
        }
        Event::Write | Event::Summon => println!("  · {ms} 从系统菜单里点的"),
        Event::Live(act) => println!("  · {ms} 边打边译 {:?}", std::mem::discriminant(act)),
        Event::Change(_) | Event::Pause | Event::Away | Event::ToggleLive | Event::Last | Event::Digits(..) => {}
    }
}

/// 演示时不碰麦克风，每 0.05 秒交一段起伏的假声音。
fn pretend(mut hear: impl FnMut(&[i16]), stopped: &Receiver<()>) {
    for i in 0..LONGEST.as_millis() / 50 {
        if stopped.recv_timeout(Duration::from_millis(50)) != Err(mpsc::RecvTimeoutError::Timeout) {
            return;
        }
        let height = [600, 4000, 1500, 7000, 2500][i as usize % 5];
        hear(&[height; mic::RATE as usize / 20]);
    }
}

fn anchor(place: Place) -> Anchor {
    let spot = |a: Area| Spot { left: a.left, top: a.top, right: a.right, bottom: a.bottom };
    match place {
        Place::Text(lines) => match Spot::around(&lines.into_iter().map(spot).collect::<Vec<_>>()) {
            Some(all) => Anchor::Over(all),
            None => Anchor::Beside(Spot { left: 0, top: 0, right: 0, bottom: 0 }),
        },
        Place::Caret(area) => Anchor::Beside(spot(area)),
        Place::Mouse(x, y) => Anchor::Beside(Spot { left: x, top: y, right: x, bottom: y }),
    }
}

/// 陪用户走到系统设置里那一步。允许了却没看见纸条的，发个通知，好让他知道可以回去了。
fn show_the_way(target: &Target) {
    let ask = if platform::allowed() { Ask::More(platform::target::app_title(target.pid)) } else { Ask::first() };
    let allowed = || platform::allowed_in(target);
    if !guide::lead(ask, allowed) && allowed() {
        install::notify(t!("main.allowed"), t!("main.allowed_more"));
    }
}

fn explain(report: &Report, replaced: bool) -> (String, bool) {
    let message = match &report.outcome {
        // 贴了两次，有的软件要撤销两次。
        Outcome::Replaced if report.again => return (t!("done.written_twice", undo = brand::UNDO), true),
        Outcome::Replaced => return (t!("done.written", undo = brand::UNDO), true),
        Outcome::Inserted => return (t!("done.inserted").into(), true),
        Outcome::Pasted => return (t!("done.pasted", paste = brand::PASTE), true),
        Outcome::Copied(Why::ReadOnly | Why::NowhereToWrite) => t!("done.readonly").into(),
        Outcome::Copied(Why::TargetGone) => t!("done.gone").into(),
        Outcome::Copied(Why::SelectionChanged) => t!("done.changed").into(),
        Outcome::Copied(Why::Unclear) => t!("done.unclear").into(),
        Outcome::Copied(Why::ManyLines) => t!("done.lines").into(),
        Outcome::Copied(Why::NotConfirmed) if replaced => t!("done.unsure", paste = brand::PASTE),
        Outcome::Copied(_) => t!("done.failed", paste = brand::PASTE),
        Outcome::Failed(Blocked::Irreplaceable) => t!("done.irreplaceable", key = setup::now().hotkey),
        Outcome::Failed(Blocked::Changed) => t!("done.fresh_copy").into(),
        Outcome::Failed(Blocked::Clipboard(_)) => t!("done.clipboard").into(),
    };
    (message, false)
}
