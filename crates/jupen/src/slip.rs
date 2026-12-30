//! 纸条上的一切状态：写到哪一步了、按键该做什么。不碰窗口，也不碰网络。

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use rune::TextEdit;

use crate::ear::{State, here};
use crate::frame::Frame;
use crate::habits::{Habits, Pair};
use crate::pen::Trouble;
use crate::reader::Reader;
use crate::recent::FRESH;
use crate::samples::{self, Unfit};
use crate::setup::{self, AUDIENCES};

/// 一处 AI 替用户做的判断。
#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    /// 中文里拿不准的那几个字。
    pub source: String,
    /// 英文里对应的位置。
    pub range: Range<usize>,
    /// 每种理解：中文说明，换上去的英文。第一种是现在用的。
    pub readings: Vec<(String, String)>,
    pub picked: usize,
}

/// 一句话能读成两回事，先按一种写了，再问用户一句。
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub ask: String,
    /// 每个答案：中文，照它写的整句英文。第一个是现在用的。
    pub answers: Vec<(String, String)>,
}

/// 交给笔的活。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub source: String,
    /// 是说出来的：会有口头禅、改口和听错的字。
    pub spoken: bool,
    /// 用户说过的要求，先说的在前。
    pub notes: Vec<String>,
    /// 已经有英文了，只照最后一条要求改。没有就从头写。
    pub english: Option<String>,
    /// 精修：请更强的模型对着中文逐句核对 `english`，只改不对的地方。
    pub refine: bool,
    /// `english` 已经标过朱批，没改动就不用再标。
    pub marked: bool,
    /// 反过来：`source` 是对方写的，讲成中文给用户看。
    pub reading: bool,
    /// 在回复这段话。
    pub replying_to: Option<String>,
    /// 说给谁听。没有就用设置里的。
    pub reader: Option<Reader>,
    /// 用户自己定了说给谁，不用猜。
    pub settled: bool,
    /// 写在空白纸条上的：开头可能先交代一句“跟老板说”。
    pub own: bool,
    /// 换成别的人时，查得到该怎么跟他说话。
    pub habits: Arc<Habits>,
    /// 用得上的固定译法。
    pub terms: Vec<Pair>,
    /// 记住的要求：写给这个人时，话要写成什么样。
    pub manners: Vec<String>,
    /// 用户自己写给这类人的英文，照着它的口气写。
    pub samples: Vec<String>,
    /// 刚才在同一个窗口写出去的几句：（中文，英文）。
    pub earlier: Vec<Pair>,
    /// 输入框周围的对话，见 `sight.rs`。用户打开了才有。
    pub around: String,
    /// 用户还在一下一下地换，等停下来再写。
    pub unsettled: bool,
    /// 边打边译：用户没开口要，能省的先省，细看时再补。
    pub live: bool,
    /// 最后一条要求是朱批替用户写的：改走样的那一处。不是用户的说话习惯，不用学。
    pub mending: bool,
}

impl Task {
    /// 带上用得着的固定译法、记住的要求和认识的人。没说给谁的，先当成 `usual`。
    pub fn fitted(mut self, habits: &Habits, usual: Reader) -> Self {
        let texts: Vec<&str> = std::iter::once(&self.source).chain(&self.notes).map(String::as_str).collect();
        self.terms = if self.reading { Vec::new() } else { habits.terms_in(&texts) };
        let reader = self.reader.get_or_insert(usual).id().to_owned();
        // 只改一处时，别的字不能跟着变，所以不提那些要求。
        if !self.reading && (self.english.is_none() || self.refine || self.unsettled) {
            self.manners = habits.manners(&reader);
            // 精修只改不对的地方，口气早就定了。
            self.samples = if self.refine { Vec::new() } else { habits.samples_for(&reader) };
        }
        if !self.reading && !self.refine && !self.unsettled {
            self.habits = Arc::new(habits.clone());
        }
        self
    }
}

/// 换了说话对象时，替用户写的那条要求。
const SAY_TO: &str = "现在是说给";

/// 对方会读到的，有一处不是用户的意思。
#[derive(Clone, Debug, PartialEq)]
pub struct Drift {
    /// 回读里的哪几个字。
    pub range: Range<usize>,
    /// 用户本来想说的。
    pub meant: String,
}

/// 汉字、假名和谚文各有几个。
fn scripts(text: &str) -> (usize, usize) {
    text.chars().fold((0, 0), |(chinese, theirs), c| match c as u32 {
        0x3400..=0x9FFF | 0x20000..=0x323AF => (chinese + 1, theirs),
        0x3040..=0x30FF | 0x1100..=0x11FF | 0xAC00..=0xD7AF => (chinese, theirs + 1),
        _ => (chinese, theirs),
    })
}

/// 选中的是不是外文。夹着几个英文词的中文不算，提到中文名字的英文算。
pub fn is_foreign(text: &str) -> bool {
    // 日文、韩文里也会有汉字，所以还要看假名和谚文。
    let (chinese, theirs) = scripts(text);
    let words = text.split(|c: char| !c.is_alphabetic() || scripts(c.encode_utf8(&mut [0; 4])) != (0, 0));
    let words = words.filter(|word| word.chars().count() > 1).count();
    theirs * 4 > chinese || words > chinese * 2
}

/// 中文原文在前，英文引用在下面：uv、rust-analyzer、DuckDB 都这样要求。
pub fn with_source(source: &str, english: &str) -> String {
    let quoted: Vec<String> = english.trim().lines().map(|line| format!("> {line}").trim_end().to_owned()).collect();
    format!("{}\n\n{}", source.trim(), quoted.join("\n"))
}

/// 里面有没有中文。
pub fn has_chinese(text: &str) -> bool {
    matches!(scripts(text), (1.., 0))
}

/// 用户按着快捷键说话。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ear {
    pub words: String,
    /// 最近几下有多响，新的在后。
    pub levels: [f32; 5],
    /// 松手了，正在听最后几个字。
    pub ended: bool,
}

/// 不耽误接着用的小岔子：说一句，能处理的给个去处。
#[derive(Clone, Debug, PartialEq)]
pub enum Aside {
    /// 没听到话。
    Silence,
    Trouble(Trouble),
    /// Mac 上还没允许我们读字，先在空白的纸上写。`some`：允许了几个软件，没有这一个。
    Locked {
        some: bool,
    },
    /// 记住了一条。
    Learned(String),
    /// 选中的这段不能当口气的样子。
    Unfit(Unfit),
    /// 同样的改法来了第二次，问问以后是不是都这样。
    Offer(String),
    /// 精修完了，改了这么多处。
    Checked(usize),
    /// 英文好了，但没标成哪里是猜的。不说的话，用户会以为没有歧义。
    Unmarked,
}

/// 接的这家不能听写，系统也不会听。
const NO_EARS: Aside = Aside::Trouble(Trouble::NoEars);

/// 耳朵交来的东西。
#[derive(Clone, Debug, PartialEq)]
pub enum Voice {
    Start,
    Level(f32),
    /// 到目前为止听到的。
    Words(String),
    /// 用户松手了。
    Ended,
    Done(String),
    Failed(Trouble),
}

/// 译文流程每走一步，交来的东西。
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// 到目前为止的初稿。
    Draft(String),
    DraftDone,
    Final(String),
    /// 这次用得上的固定译法，译文里出现了就画上墨线：这是用户定的。
    Terms(Vec<String>),
    /// 看过周围的对话了，跟用户说一声。
    Looked,
    /// 逐句核对过，一个字都不用改。
    Fine,
    /// 定稿里拿不准的地方。没有就是空的。
    Guesses(Vec<Guess>),
    /// 没标成。和“没有拿不准的地方”是两回事。
    Unmarked,
    /// 整句话拿不准，换一个词不够，要问一句。有它就没有 `Guesses`。
    Ask(Question),
    /// 只看这段英文，对方会读到什么。
    Back {
        english: String,
        chinese: String,
    },
    /// 这段英文会被读成 `heard`，可用户的意思是 `meant`。
    Drift {
        english: String,
        heard: String,
        meant: String,
    },
    /// 从话里看出来是说给谁的。
    Reader(Reader),
    Failed(Trouble),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Hidden,
    /// 没选中文字，等用户在纸条上打中文。
    Composing,
    Draft,
    Polishing,
    /// 定稿好了，还在标拿不准的地方。
    Marking,
    Ready,
    /// 有英文了，正在照用户说的改。
    Revising,
    Writing,
    /// 写完了，或出了岔子：只留下墨条上的一句话。
    Told {
        message: String,
        good: bool,
    },
}

/// 按键之后要做的事。
#[derive(Clone, Debug, PartialEq)]
pub enum Todo {
    Nothing,
    Translate(Task),
    /// 话还没听完，多半就是这样了：先悄悄写着，对得上就直接用。
    Ahead(Task),
    /// 换了说给谁听，记在这个软件名下；已经有东西在写就重写。
    Address(Reader, Option<Task>),
    /// 用户亲口说了是说给谁的，记住这个人。只管这一条，不算这个软件的习惯。
    Meet(Reader),
    Write(String),
    /// 中文原文也一起写上。
    WriteBoth {
        source: String,
        english: String,
    },
    /// 英文换了词，重新回读一遍。
    ReadBack(String),
    /// 边打边译时省下没做的：回读，再看看有没有走样。
    LookOver(Task),
    /// 用户换了一种理解：这个中文词现在写成 `chosen`，换回原来的就是空的。
    Swapped {
        chinese: String,
        chosen: Option<String>,
        english: String,
    },
    /// “以后都这样吗”已经问出口了。
    Offered,
    /// 用户说以后都这样。
    Keep,
    /// 选中的是用户自己写的英文，以后照这个口气写。`said`：原话，里面可能说了是给谁的。
    LikeThis {
        text: String,
        said: String,
    },
    /// 没写成，只剩墨条上的一句话：占着的按键都还给用户。
    Stuck,
    Close,
    /// 收起来，带用户去系统设置里允许。
    Allow,
    /// 收起来，打开朱批的设置。
    Settings,
    /// 下载在本机听写的模型。纸条不收，写到一半的字还在。
    GetEars,
}

/// 一版英文，和跟着它的朱批、问题、回读、走样的地方。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Version {
    english: String,
    guesses: Vec<Guess>,
    question: Option<Question>,
    back: String,
    drift: Option<Drift>,
    marked: bool,
}

/// 写在纸条上、还没写进去的话。点到别处或断了网也不丢，但不会自己冒出来：下次在空白纸条上按 ↑ 才拿回来。
/// 两张纸条共用一份，只放在内存里，半小时就忘。
#[derive(Clone, Default)]
pub struct Kept(Rc<RefCell<Option<(Instant, String)>>>);

impl Kept {
    fn put(&self, words: String) {
        self.0.replace(Some((Instant::now(), words)));
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().as_ref().is_none_or(|(when, _)| when.elapsed() >= FRESH)
    }

    fn take(&self) -> Option<String> {
        let empty = self.is_empty();
        self.0.take().map(|(_, words)| words).filter(|_| !empty)
    }
}

/// 空白纸条上按 ↑ 能拿来的一句。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Old {
    /// 软件在输入框里用灰字建议的下一句，Codex 和 Claude 都会给。
    Suggested,
    /// 上次没写进去的那句。
    Last,
}

pub struct Slip {
    pub phase: Phase,
    pub frame: Frame,
    /// 没有密钥，用的是写死的演示译文。
    pub demo: bool,
    pub source: String,
    pub typing: TextEdit,
    pub draft: String,
    pub english: String,
    pub guesses: Vec<Guess>,
    pub question: Option<Question>,
    pub ear: Option<Ear>,
    /// 纸上是对方的话，`english` 里放的是讲给用户的中文。
    pub reading: bool,
    /// 边打边译：只有一条英文，挨着正在打的字。
    pub live: bool,
    /// 还没写完就展开细看了：边打边译省下没做的，写完要补上。
    owed: bool,
    /// 桌面不让自己挑位置，纸条在正中间，画成一张对照着看的纸。
    pub centered: bool,
    /// 在回复这段话。
    pub replying_to: Option<String>,
    /// 对方会读到什么。还没来就是空的。
    pub back: String,
    /// `back` 里走样的那一处。
    pub drift: Option<Drift>,
    /// 说给谁听。
    pub reader: Reader,
    /// 平时在这个软件里说给谁。
    pub usual: Reader,
    /// 除了常见的四种，用户还说给过谁。
    pub people: Vec<Reader>,
    /// 说给谁是用户定的，不再猜。
    settled: bool,
    own: bool,
    spoken: bool,
    notes: Vec<String>,
    /// 这版英文标过朱批了。
    marked: bool,
    /// 正在精修，或等定稿好了就精修。
    refining: bool,
    /// 精修之前的那版，再按一次就换回去。
    pub other: Option<Version>,
    /// 照着写的固定译法。
    pub terms: Vec<String>,
    /// 这句是看过周围的对话写的。
    looked: bool,
    /// 出了点小岔子，在墨条上说一句，不耽误接着用。
    pub aside: Option<Aside>,
    /// 用户已经按过 Enter，定稿一好就写。
    pub queued: bool,
    /// 刚换上的词，淡入用。`edition` 每换一次加一。
    pub fresh: Vec<Range<usize>>,
    pub edition: u32,
    /// 正拿着键盘焦点。只有桌面不让占全局按键时才看它。
    pub focused: Cell<bool>,
    /// 这张纸条能打字。不能打字的，话只能留给下一张。
    types: bool,
    kept: Kept,
    /// 输入框里的灰字建议。只提一句，用不用由用户定。
    pub suggested: Option<String>,
    /// 按 ↑ 拿来的那句，用来认出纸上的字动过没有。
    placed: Option<(Old, String)>,
    /// 按钮和按键走同一条路：都交给调度线程。
    pub act: Box<dyn Fn(Press)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Enter,
    Escape,
    Guess(usize),
    /// 换一个说话对象。
    Reader,
    /// 精修一遍；精修过了就在前后两版之间换。
    Refine,
    /// 好，以后都这样。
    Keep,
    /// 把上次没写进去的那句拿回来。
    Recall,
    /// 点到别处去了。
    Leave,
    /// 去解决墨条上说的那件事。
    Fix,
}

impl Slip {
    pub fn new(demo: bool, types: bool, kept: Kept, act: impl Fn(Press) + 'static) -> Self {
        Self {
            phase: Phase::Hidden,
            centered: platform::keys::only_to_focus(),
            frame: Frame::default(),
            demo,
            source: String::new(),
            typing: TextEdit::new(""),
            draft: String::new(),
            english: String::new(),
            guesses: Vec::new(),
            terms: Vec::new(),
            looked: false,
            question: None,
            ear: None,
            reading: false,
            live: false,
            owed: false,
            replying_to: None,
            back: String::new(),
            drift: None,
            reader: Reader::default(),
            usual: Reader::default(),
            people: Vec::new(),
            settled: false,
            own: false,
            spoken: false,
            notes: Vec::new(),
            marked: false,
            refining: false,
            other: None,
            aside: None,
            queued: false,
            fresh: Vec::new(),
            edition: 0,
            focused: Cell::default(),
            types,
            kept,
            suggested: None,
            placed: None,
            act: Box::new(act),
        }
    }

    fn clear(&mut self) {
        self.source.clear();
        (self.suggested, self.placed) = (None, None);
        self.typing = TextEdit::new("");
        self.draft.clear();
        self.english.clear();
        self.guesses.clear();
        self.terms.clear();
        self.looked = false;
        self.question = None;
        self.fresh.clear();
        self.unread();
        self.ear = None;
        self.reading = false;
        self.live = false;
        self.owed = false;
        self.replying_to = None;
        self.own = false;
        self.spoken = false;
        self.notes.clear();
        self.marked = false;
        self.refining = false;
        self.other = None;
        self.aside = None;
        self.queued = false;
    }

    fn task(&self, english: Option<String>) -> Task {
        Task {
            source: self.source.clone(),
            spoken: self.spoken,
            notes: self.notes.clone(),
            english,
            refine: false,
            marked: self.marked,
            reading: false,
            replying_to: self.replying_to.clone(),
            reader: Some(self.reader.clone()),
            settled: self.settled,
            own: self.own,
            habits: Arc::default(),
            terms: Vec::new(),
            manners: Vec::new(),
            samples: Vec::new(),
            earlier: Vec::new(),
            around: String::new(),
            unsettled: false,
            live: false,
            mending: false,
        }
    }

    /// 英文换了，原来的回读不算数了。
    fn unread(&mut self) {
        self.back.clear();
        self.drift = None;
    }

    /// 边打边译的那一段。
    pub fn follow(&mut self, source: String) {
        self.begin(source);
        self.live = true;
    }

    /// 边打边译的英文，用户要接着细看：变成平常的纸条。省下没做的，这时补上。
    pub fn settle_down(&mut self) -> Todo {
        self.live = false;
        self.owed = matches!(self.phase, Phase::Draft | Phase::Polishing);
        let ready = matches!(self.phase, Phase::Marking | Phase::Ready) && self.back.is_empty();
        if ready { self.look_over() } else { Todo::Nothing }
    }

    fn look_over(&self) -> Todo {
        Todo::LookOver(self.task(Some(self.english.clone())))
    }

    /// 还没写完就变了，从头写。这次什么都不省。
    fn afresh(&mut self) -> Task {
        self.owed = false;
        self.phase = Phase::Draft;
        self.task(None)
    }

    /// 选中的是对方的外文：讲成中文。
    pub fn read(&mut self, theirs: String) {
        self.begin(theirs);
        self.reading = true;
    }

    /// 平时说给谁，还说给过谁。
    pub fn meet(&mut self, usual: Reader, people: Vec<Reader>) {
        self.reader = usual.clone();
        (self.usual, self.people, self.settled) = (usual, people, false);
    }

    /// 开始写一段新的中文。
    pub fn begin(&mut self, source: String) {
        self.clear();
        self.source = source;
        self.phase = Phase::Draft;
    }

    /// 打开空白纸条。上次有话没写进去的不放上来：用户多半是来说别的。
    pub fn compose(&mut self) {
        self.clear();
        self.write_on(String::new());
    }

    /// 按 ↑ 会拿来哪一句。纸空着，或者纸上是刚拿来、还没动过的，才算。
    pub fn recalls(&self) -> Option<Old> {
        let text = &self.typing.text;
        let untouched = text.is_empty() || self.placed.as_ref().is_some_and(|(_, placed)| placed == text);
        if self.phase != Phase::Composing || self.ear.is_some() || self.typing.preedit().is_some() || !untouched {
            None
        } else if self.suggested.is_some() {
            Some(Old::Suggested)
        } else {
            (!self.kept.is_empty()).then_some(Old::Last)
        }
    }

    /// 纸条上放着这些字，等用户接着写。
    fn write_on(&mut self, words: String) {
        let end = words.len();
        self.typing = TextEdit::new(words);
        self.typing.set_caret(end);
        self.typing.focused = true;
        self.phase = Phase::Composing;
    }

    /// 用户点到别处去了。自己写的话还没写进去，就留着；按 Esc 才是不要了。
    pub fn leave(&mut self) {
        let words = match self.phase {
            Phase::Composing => {
                let heard = self.ear.as_ref().map_or("", |ear| ear.words.as_str());
                format!("{}{heard}", self.typing.text.trim())
            }
            Phase::Draft | Phase::Polishing | Phase::Marking | Phase::Ready | Phase::Revising if self.own => self.source.clone(),
            _ => String::new(),
        };
        // 拿来看了一眼、没动过的建议，不是用户自己的话。
        let borrowed = self.placed.take().is_some_and(|(old, placed)| old == Old::Suggested && placed == words);
        if !words.is_empty() && !borrowed {
            self.kept.put(words);
        }
        self.phase = Phase::Hidden;
    }

    /// 译文没写出来。自己写的话回到纸上，按 Enter 就能再试；选中的字还在原处，把按键让开就好。
    fn stuck(&mut self, why: Trouble) -> Todo {
        let again = if why.passing() { t!("trouble.again", key = setup::now().hotkey) } else { String::new() };
        if !self.own {
            self.tell(format!("{}{again}", why.say()), false);
            return Todo::Stuck;
        }
        self.queued = false;
        let words = std::mem::take(&mut self.source);
        if self.types {
            self.write_on(words);
            self.aside = Some(Aside::Trouble(why));
            return Todo::Nothing;
        }
        self.kept.put(words);
        self.tell(t!("trouble.kept", why = why.say(), key = setup::now().hotkey), false);
        Todo::Stuck
    }

    pub fn tell(&mut self, message: impl Into<String>, good: bool) {
        self.queued = false;
        self.aside = None;
        self.phase = Phase::Told { message: message.into(), good };
    }

    /// 收到译文流程的一步。返回 `Write` 说明用户早就按过 Enter 了。
    pub fn take(&mut self, step: Step) -> Todo {
        match step {
            Step::Draft(text) if self.phase == Phase::Draft => self.draft = text,
            Step::DraftDone if self.phase == Phase::Draft => self.phase = Phase::Polishing,
            Step::Final(text) if matches!(self.phase, Phase::Draft | Phase::Polishing | Phase::Revising) => {
                let revising = self.phase == Phase::Revising;
                let checked = revising && std::mem::take(&mut self.refining);
                self.phase = Phase::Marking;
                self.fresh = changed(if revising { &self.english } else { &self.draft }, &text);
                let old = self.put(Version { english: text, ..Version::default() });
                self.other = checked.then_some(old);
                if checked {
                    // 只删了字的话，没有新换上的词，但也算改过。
                    self.aside = Some(Aside::Checked(self.fresh.len().max(1)));
                } else if self.refining {
                    return self.refine();
                }
                if self.queued {
                    return self.write(self.english.clone());
                }
                if std::mem::take(&mut self.owed) {
                    return self.look_over();
                }
            }
            // 朱批和回读都还算数。没标过的接着标。
            Step::Fine if self.phase == Phase::Revising => {
                self.refining = false;
                self.fresh.clear();
                self.aside = Some(Aside::Checked(0));
                self.phase = if self.marked { Phase::Ready } else { Phase::Marking };
                if self.queued {
                    return self.write(self.english.clone());
                }
            }
            Step::Guesses(guesses) if self.phase == Phase::Marking => {
                self.guesses = guesses;
                self.marked = true;
                self.phase = Phase::Ready;
            }
            Step::Unmarked if self.phase == Phase::Marking => {
                self.aside = Some(Aside::Unmarked);
                self.phase = Phase::Ready;
            }
            Step::Ask(question) if self.phase == Phase::Marking => {
                self.question = Some(question);
                self.marked = true;
                self.phase = Phase::Ready;
            }
            // 等的时候换过词，就不是这段英文的回读了。
            Step::Back { english, chinese } if english == self.english => (self.back, self.drift) = (chinese, None),
            Step::Drift { english, heard, meant } if english == self.english => {
                // 指得准才画：找不到，或者不止一处，就当没有。
                let mut found = self.back.match_indices(&heard).map(|(at, _)| at);
                if let (Some(at), None) = (found.next().filter(|_| !heard.is_empty()), found.next()) {
                    self.drift = Some(Drift { range: at..at + heard.len(), meant });
                }
            }
            // 标注没成不耽误用：定稿照样能写。
            Step::Failed(_) if self.phase == Phase::Marking => return self.take(Step::Unmarked),
            // 没改成，原来的英文还在，照样能写。
            Step::Failed(why) if self.phase == Phase::Revising => {
                if !std::mem::take(&mut self.refining) {
                    self.notes.pop();
                }
                self.aside = Some(Aside::Trouble(why));
                self.queued = false;
                self.phase = Phase::Ready;
            }
            Step::Terms(terms) => self.terms = terms,
            Step::Looked => self.looked = true,
            // 用户自己选过了就听用户的，除非用户又亲口说了一次。
            Step::Reader(who) if !self.reading && self.paper() && self.phase != Phase::Writing && !(self.settled && who.guessed) => {
                self.reader = who.clone();
                if !who.guessed {
                    self.settled = true;
                    return Todo::Meet(who);
                }
            }
            Step::Failed(why) if matches!(self.phase, Phase::Draft | Phase::Polishing) => return self.stuck(why),
            // 已经在写或关掉了，晚到的都不要。
            _ => {}
        }
        Todo::Nothing
    }

    /// 用户按着快捷键说话。空白纸条上说的是要写的话，已经有英文时说的是怎么改。
    pub fn hear(&mut self, voice: Voice) -> Todo {
        let Some(ear) = &mut self.ear else {
            if voice == Voice::Start && self.paper() && self.phase != Phase::Writing {
                self.ear = Some(Ear::default());
                self.aside = None;
            }
            return Todo::Nothing;
        };
        match voice {
            Voice::Start => {}
            Voice::Level(level) => {
                ear.levels.rotate_left(1);
                ear.levels[4] = level;
            }
            Voice::Words(words) => {
                ear.words = words;
                return self.ahead();
            }
            Voice::Ended => {
                ear.ended = true;
                ear.levels = [0.0; 5];
                return self.ahead();
            }
            Voice::Failed(why) => {
                let heard = self.ear.take().map(|ear| ear.words).unwrap_or_default();
                self.queued = false;
                // 听到一半断了：听到的先留在纸上，接着打字或者再说都行。
                if self.phase == Phase::Composing && !heard.is_empty() {
                    self.write_on(format!("{}{heard}", self.typing.text.trim()));
                }
                self.aside = Some(Aside::Trouble(why));
            }
            Voice::Done(words) => {
                self.ear = None;
                return self.heard(words);
            }
        }
        Todo::Nothing
    }

    /// 松手以后，听到的字比“听完了”早半秒定下来。句子已经完整，就先照它写着。
    fn ahead(&self) -> Todo {
        let Some(Ear { ended: true, words, .. }) = &self.ear else { return Todo::Nothing };
        let words = words.trim();
        if self.reading && samples::teaches(words) {
            return Todo::Nothing;
        }
        // 每句只在说完整时写一次。不看标点的话，一句要白写四五次。
        if !words.ends_with(['。', '？', '！', '…', '.', '?', '!']) {
            return Todo::Nothing;
        }
        let mine = |source: String, replying_to: Option<String>| Task {
            source,
            replying_to,
            spoken: true,
            own: true,
            notes: Vec::new(),
            marked: false,
            ..self.task(None)
        };
        Todo::Ahead(match self.phase {
            _ if self.reading => mine(words.into(), Some(self.source.clone())),
            Phase::Composing => mine(format!("{}{words}", self.typed()), self.replying_to.clone()),
            Phase::Marking | Phase::Ready | Phase::Revising => {
                let mut task = self.task(Some(self.english.clone()));
                task.notes.push(words.into());
                task
            }
            _ => return Todo::Nothing,
        })
    }

    /// 纸上已经打的字。整段选着时，说的就是新的，和打字一样把它换掉。
    fn typed(&self) -> &str {
        let text = &self.typing.text;
        if !text.is_empty() && self.typing.selected() == *text { "" } else { text.trim() }
    }

    fn heard(&mut self, words: String) -> Todo {
        if words.is_empty() {
            self.queued = false;
            self.aside = Some(Aside::Silence);
            return Todo::Nothing;
        }
        if self.reading && samples::teaches(&words) {
            return Todo::LikeThis { text: self.source.clone(), said: words };
        }
        if self.reading {
            // 看懂了，说说怎么回。
            let theirs = std::mem::take(&mut self.source);
            self.begin(words);
            self.replying_to = Some(theirs);
            (self.spoken, self.own) = (true, true);
            return Todo::Translate(self.task(None));
        }
        match self.phase {
            Phase::Composing => {
                let queued = self.queued;
                let said = format!("{}{words}", self.typed());
                let theirs = self.replying_to.take();
                self.begin(said);
                self.replying_to = theirs;
                (self.spoken, self.own) = (true, true);
                self.queued = queued;
                Todo::Translate(self.task(None))
            }
            // 还没写完就补充了一句，带上它从头写。
            Phase::Draft | Phase::Polishing => {
                self.notes.push(words);
                Todo::Translate(self.afresh())
            }
            Phase::Marking | Phase::Ready | Phase::Revising => {
                self.notes.push(words);
                self.refining = false;
                self.phase = Phase::Revising;
                Todo::Translate(self.task(Some(self.english.clone())))
            }
            _ => Todo::Nothing,
        }
    }

    /// 换成下一个说话对象。已经有英文就在它上面改，没有就从头写。
    fn next_reader(&mut self) -> Todo {
        let presets = AUDIENCES.iter().map(Reader::from).flat_map(|who| {
            let sourced = who.may_be_sourced().then(|| Reader { sourced: true, ..who.clone() });
            [Some(who), sourced].into_iter().flatten()
        });
        let all: Vec<Reader> = presets.chain(self.people.iter().cloned()).collect();
        let before = self.reader.clone();
        self.reader = match all.iter().position(|reader| (&reader.name, reader.sourced) == (&before.name, before.sourced)) {
            // 猜错了，按一下先回到平时的那个。
            _ if self.reader.guessed && self.reader.name != self.usual.name => self.usual.clone(),
            Some(at) => all[(at + 1) % all.len()].clone(),
            None => self.usual.clone(),
        };
        self.reader.guessed = false;
        self.settled = true;
        self.aside = None;
        let task = match self.phase {
            Phase::Composing => None,
            // 只是多贴一份原文，英文不用重写。
            _ if self.reader.name == before.name => None,
            Phase::Draft | Phase::Polishing => Some(self.afresh()),
            _ => {
                // 连着换了几下，只留最后一条。
                if self.notes.last().is_some_and(|note| note.starts_with(SAY_TO)) {
                    self.notes.pop();
                }
                self.notes.push(format!("{SAY_TO}{}听的，语气和措辞照着调，事实不变", self.reader.name));
                self.refining = false;
                self.phase = Phase::Revising;
                Some(self.task(Some(self.english.clone())))
            }
        };
        Todo::Address(self.reader.clone(), task.map(|task| Task { unsettled: true, ..task }))
    }

    /// 问一句以后是不是都这样。不方便问就算了，下次再说。
    pub fn offer(&mut self, what: String) -> Todo {
        let free = matches!(self.phase, Phase::Marking | Phase::Ready | Phase::Revising) && self.ear.is_none() && !self.queued;
        if !free || matches!(self.aside, Some(Aside::Trouble(_) | Aside::Unmarked)) {
            return Todo::Nothing;
        }
        self.aside = Some(Aside::Offer(what));
        Todo::Offered
    }

    /// 英文里哪几处是照用户记住的译法写的。画了朱批的地方不算：那是 AI 猜的。
    pub fn yours(&self) -> Vec<Range<usize>> {
        let english = self.english.to_ascii_lowercase();
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        let mut found: Vec<Range<usize>> = Vec::new();
        for term in self.terms.iter().map(|term| term.to_ascii_lowercase()).filter(|term| !term.is_empty()) {
            for (at, _) in english.match_indices(&term) {
                let range = at..at + term.len();
                let whole = edge(english[..at].chars().next_back()) && edge(english[range.end..].chars().next());
                let free = |other: &Range<usize>| other.end <= range.start || range.end <= other.start;
                if whole && self.guesses.iter().all(|guess| free(&guess.range)) && found.iter().all(free) {
                    found.push(range);
                }
            }
        }
        found
    }

    /// 现在能不能按 0 记住。
    pub fn offering(&self) -> bool {
        matches!(self.aside, Some(Aside::Offer(_))) && self.phase != Phase::Writing
    }

    /// 刚记住了一条，跟用户说一声。
    pub fn learned(&mut self, what: &str) {
        match &mut self.phase {
            Phase::Hidden => {}
            Phase::Told { message, good: true } => *message = t!("slip.told_learned", message = message, what = what),
            Phase::Told { .. } => {}
            // 墨条就这么宽，太长的留个头。
            _ => {
                let short: String = what.chars().take(28).collect();
                self.aside = Some(Aside::Learned(if short == what { short } else { format!("{short}…") }));
            }
        }
    }

    /// 换上另一版，把原来那版连朱批一起交回来。
    fn put(&mut self, new: Version) -> Version {
        self.edition += 1;
        Version {
            english: std::mem::replace(&mut self.english, new.english),
            guesses: std::mem::replace(&mut self.guesses, new.guesses),
            question: std::mem::replace(&mut self.question, new.question),
            back: std::mem::replace(&mut self.back, new.back),
            drift: std::mem::replace(&mut self.drift, new.drift),
            marked: std::mem::replace(&mut self.marked, new.marked),
        }
    }

    fn refine(&mut self) -> Todo {
        self.aside = None;
        if let Some(other) = self.other.take() {
            self.fresh = changed(&self.english, &other.english);
            self.other = Some(self.put(other));
            self.phase = Phase::Ready;
            return if self.back.is_empty() { Todo::ReadBack(self.english.clone()) } else { Todo::Nothing };
        }
        self.refining = true;
        self.phase = Phase::Revising;
        Todo::Translate(Task { refine: true, ..self.task(Some(self.english.clone())) })
    }

    /// 当成对方的话在讲，可里面也有中文，说不定是用户自己的。
    pub fn mixed(&self) -> bool {
        self.reading && has_chinese(&self.source) && !matches!(self.phase, Phase::Hidden | Phase::Told { .. })
    }

    /// 选中的字里夹着图片或附件，写回去只剩文字。
    fn loses_things(&self) -> bool {
        self.source.contains('\u{FFFC}')
    }

    /// 现在有几个数字键管用。
    pub fn digits(&self) -> usize {
        let mending = usize::from(self.mending().is_some());
        self.question.as_ref().map_or(self.guesses.len() + mending, |question| question.answers.len())
    }

    /// 改走样的那一处，按第几个数字。还在标注时不能按，在问问题时先答问题。
    pub fn mending(&self) -> Option<usize> {
        (self.drift.is_some() && self.phase == Phase::Ready && self.question.is_none()).then_some(self.guesses.len())
    }

    /// 照用户本来的意思，改走样的那一处。
    fn mend(&mut self) -> Todo {
        let Some(drift) = &self.drift else { return Todo::Nothing };
        self.notes.push(format!(
            "“{}”走样了，对方会误会。我的意思是“{}”，照这个改，别的不动",
            &self.back[drift.range.clone()],
            drift.meant
        ));
        self.aside = None;
        self.refining = false;
        self.phase = Phase::Revising;
        Todo::Translate(Task { mending: true, ..self.task(Some(self.english.clone())) })
    }

    /// 用户点了头，这个词以后都写成 `chosen`：手上这句里写的还不是它，就只改这一处。
    pub fn use_term(&mut self, chinese: &str, chosen: &str) -> Todo {
        let has = self.english.to_lowercase().contains(&chosen.to_lowercase());
        if has || !matches!(self.phase, Phase::Marking | Phase::Ready) || self.queued {
            return Todo::Nothing;
        }
        self.notes.push(format!("“{chinese}”写成 {chosen}，别的不动"));
        self.refining = false;
        self.phase = Phase::Revising;
        Todo::Translate(Task { mending: true, ..self.task(Some(self.english.clone())) })
    }

    fn write(&mut self, text: String) -> Todo {
        self.queued = false;
        self.phase = Phase::Writing;
        if self.reader.sourced && has_chinese(&self.source) {
            return Todo::WriteBoth { source: self.source.clone(), english: text };
        }
        Todo::Write(text)
    }

    pub fn press(&mut self, press: Press) -> Todo {
        match (press, &self.phase) {
            (_, Phase::Hidden) => Todo::Nothing,
            // 正在贴的时候停不下来；多按的 Enter 也在这里被吃掉。
            (_, Phase::Writing) => Todo::Nothing,
            (Press::Escape, _) => {
                self.phase = Phase::Hidden;
                Todo::Close
            }
            (Press::Leave, _) => {
                self.leave();
                Todo::Close
            }
            (Press::Fix, _) => {
                let todo = match (self.aside == Some(NO_EARS), here::state()) {
                    (true, State::Missing) => return Todo::GetEars,
                    (true, _) => Todo::Settings,
                    _ => Todo::Allow,
                };
                self.leave();
                todo
            }
            // 中文里夹了一大段外文，被当成对方的话了：照着写成英文。
            (Press::Reader, _) if self.mixed() => {
                let mine = std::mem::take(&mut self.source);
                self.begin(mine);
                Todo::Translate(self.task(None))
            }
            // 看对方的话时没有东西可写，也没有别的理解可换。
            (_, _) if self.reading => Todo::Nothing,
            (Press::Reader, Phase::Told { .. }) => Todo::Nothing,
            (Press::Reader, _) if self.ear.is_some() || self.queued => Todo::Nothing,
            (Press::Reader, _) => self.next_reader(),
            (Press::Refine, _) if self.ear.is_some() || self.queued || !setup::refines() => Todo::Nothing,
            (Press::Refine, Phase::Draft | Phase::Polishing) => {
                self.refining = true;
                Todo::Nothing
            }
            (Press::Refine, Phase::Marking | Phase::Ready) => self.refine(),
            // 话还没听完，先记下，听完改完再写。
            (Press::Enter, _) if self.ear.is_some() => {
                self.queued = true;
                Todo::Nothing
            }
            (Press::Enter, Phase::Composing) => {
                let text = self.typing.text.trim().to_owned();
                // 输入法还在组字时，这个 Enter 是给输入法的。
                if text.is_empty() || self.typing.preedit().is_some() {
                    return Todo::Nothing;
                }
                let theirs = self.replying_to.take();
                self.begin(text);
                self.replying_to = theirs;
                self.own = true;
                Todo::Translate(self.task(None))
            }
            (Press::Enter, Phase::Draft) => {
                self.queued = true;
                Todo::Nothing
            }
            (Press::Enter, Phase::Polishing) if self.queued => self.write(self.draft.trim().to_owned()),
            (Press::Enter, Phase::Revising) if self.queued => self.write(self.english.clone()),
            (Press::Enter, Phase::Polishing | Phase::Revising) => {
                self.queued = true;
                Todo::Nothing
            }
            (Press::Enter, Phase::Marking | Phase::Ready) => self.write(self.english.clone()),
            (Press::Guess(index), Phase::Ready) if self.question.is_some() => self.answer(index),
            (Press::Guess(index), Phase::Ready) if index < self.guesses.len() => {
                self.swap(index);
                self.unread();
                self.aside = None;
                let guess = &self.guesses[index];
                let chosen = (guess.picked != 0).then(|| guess.readings[guess.picked].1.clone());
                Todo::Swapped { chinese: guess.source.clone(), chosen, english: self.english.clone() }
            }
            (Press::Guess(index), Phase::Ready) if self.mending() == Some(index) => self.mend(),
            (Press::Recall, _) if let Some(old) = self.recalls() => {
                let words = match old {
                    Old::Suggested => self.suggested.take(),
                    Old::Last => self.kept.take(),
                }
                .unwrap_or_default();
                self.write_on(words.clone());
                self.placed = Some((old, words));
                Todo::Nothing
            }
            (Press::Keep, _) if self.offering() => {
                self.aside = None;
                Todo::Keep
            }
            _ => Todo::Nothing,
        }
    }

    /// 用户答了：整句换成照那个答案写的。
    fn answer(&mut self, index: usize) -> Todo {
        let Some(question) = self.question.take_if(|question| index < question.answers.len()) else { return Todo::Nothing };
        let (answer, english) = &question.answers[index];
        // 接着再改时，别把答过的又弄反。
        self.notes.push(format!("{}{answer}", question.ask));
        if *english == self.english {
            return Todo::Nothing;
        }
        self.fresh = changed(&self.english, english);
        self.put(Version { english: english.clone(), marked: true, ..Version::default() });
        self.other = None;
        Todo::ReadBack(self.english.clone())
    }

    /// 换成下一种理解。
    fn swap(&mut self, index: usize) {
        let Some(guess) = self.guesses.get_mut(index) else { return };
        guess.picked = (guess.picked + 1) % guess.readings.len();
        let old = guess.range.clone();
        let text = guess.readings[guess.picked].1.clone();
        guess.range = old.start..old.start + text.len();
        self.english.replace_range(old.clone(), &text);
        self.other = None;
        self.fresh = vec![guess.range.clone()];
        self.edition += 1;
        for (other, guess) in self.guesses.iter_mut().enumerate() {
            if other != index && guess.range.start >= old.end {
                guess.range.start = guess.range.start - old.len() + text.len();
                guess.range.end = guess.range.end - old.len() + text.len();
            }
        }
    }

    /// 墨条上的那句话。
    pub fn status(&self) -> String {
        if let Some(ear) = &self.ear {
            let listener = if self.demo { None } else { setup::now().service.listener() };
            let who = listener.map_or(t!("ears.on"), |(_, listening)| listening);
            return match (&self.phase, ear) {
                _ if self.queued => t!("slip.noted_ear").into(),
                (_, Ear { ended: true, .. }) => t!("slip.last_words").into(),
                // 说的话写在纸上，墨条只说松手以后会怎样。
                (Phase::Composing, _) => t!("slip.listen", who = who),
                (_, ear) if self.reading && ear.words.is_empty() => t!("slip.listen_reply", who = who),
                (_, ear) if ear.words.is_empty() => t!("slip.listen_change", who = who),
                // 话长了只留最后几个字，墨条不会越撑越宽。
                (_, ear) => match ear.words.char_indices().rev().nth(15) {
                    Some((from, _)) if from > 0 => format!("…{}", &ear.words[from..]),
                    _ => ear.words.clone(),
                },
            };
        }
        match &self.aside {
            Some(Aside::Silence) => return t!("slip.silence").into(),
            Some(Aside::Learned(what)) => return t!("slip.learned", what = what),
            Some(Aside::Offer(what)) => return what.clone(),
            Some(Aside::Unfit(why)) => return why.say().into(),
            Some(Aside::Checked(0)) => return t!("slip.checked_none").into(),
            Some(Aside::Checked(n)) => return tn!("slip.checked", *n),
            Some(Aside::Unmarked) if self.reading => return t!("slip.unmarked_read").into(),
            Some(Aside::Unmarked) => return t!("slip.unmarked").into(),
            Some(Aside::Trouble(why)) => {
                return match (why, here::state()) {
                    (Trouble::NoEars, State::Getting(percent)) => t!("ears.getting", percent = percent),
                    (Trouble::NoEars, State::Ready) => t!("ears.ready").into(),
                    _ => why.say().into(),
                };
            }
            Some(Aside::Locked { some: true }) => return t!("slip.locked_app").into(),
            Some(Aside::Locked { some: false }) => return t!("slip.locked").into(),
            None => {}
        }
        let key = setup::now().hotkey;
        let hears = setup::hears();
        if self.reading {
            return match (&self.phase, self.guesses.len()) {
                (Phase::Told { message, .. }, _) => message.clone(),
                (Phase::Draft | Phase::Polishing, _) => t!("slip.reading").into(),
                (Phase::Marking, _) => t!("slip.read_marks").into(),
                (_, 0) if hears => t!("slip.reply_hold", key = key),
                (_, 0) => t!("slip.reply_type", key = key),
                (_, n) if hears => tn!("slip.hints_hold", n, key = key),
                (_, n) => tn!("slip.hints_type", n, key = key),
            };
        }
        match &self.phase {
            Phase::Hidden => String::new(),
            // 能做什么写在空白纸上，一打字就让开；墨条上只留说给谁听。
            Phase::Composing => String::new(),
            Phase::Draft | Phase::Polishing | Phase::Revising if self.queued => t!("slip.noted_final").into(),
            Phase::Draft | Phase::Polishing if self.refining => t!("slip.noted_check").into(),
            Phase::Draft if self.looked => t!("slip.looked").into(),
            Phase::Draft => t!("sample.draft").into(),
            Phase::Polishing => t!("slip.polish").into(),
            Phase::Marking => t!("slip.mark").into(),
            Phase::Revising if self.notes.last().is_some_and(|note| note.starts_with(SAY_TO)) => {
                t!("slip.readdress", who = self.reader.label())
            }
            Phase::Revising if self.refining => t!("slip.check").into(),
            Phase::Revising => t!("slip.revise").into(),
            Phase::Ready if let Some(question) = &self.question => t!("slip.asked", what = question.answers[0].0),
            Phase::Ready if self.loses_things() => t!("slip.picture").into(),
            Phase::Ready if let Some(at) = self.mending() => t!("slip.drifted", key = at + 1),
            Phase::Ready => match self.guesses.len() {
                0 if hears => t!("slip.done_hold", key = key),
                0 => t!("slip.done").into(),
                1 => t!("slip.guess_one").into(),
                n => {
                    let keys: Vec<String> = (1..=n).map(|i| i.to_string()).collect();
                    t!("slip.guesses", n = n, keys = keys.join(t!("and")))
                }
            },
            Phase::Writing => t!("slip.writing").into(),
            Phase::Told { message, .. } => message.clone(),
        }
    }

    /// 空白纸条上的提示。
    pub fn invitation(&self) -> String {
        if let Some(words) = &self.suggested {
            return t!("slip.suggested", what = words);
        }
        let what = if self.replying_to.is_some() { t!("slip.invite_reply") } else { t!("slip.invite") };
        if setup::hears() { t!("slip.invite_hold", what = what, key = setup::now().hotkey) } else { what.into() }
    }

    /// Enter 按钮上的字。`None` 时不显示按钮。
    pub fn enter_label(&self) -> Option<&'static str> {
        match self.phase {
            // 松手后会自己换成英文，不用再按。
            _ if self.reading => None,
            Phase::Draft | Phase::Polishing if self.live && self.queued => Some(t!("slip.use_draft")),
            Phase::Draft | Phase::Polishing | Phase::Marking | Phase::Ready if self.live => Some(t!("slip.swap")),
            Phase::Composing if self.ear.is_some() => None,
            // 先去给权限，墨条上只留这一件事。
            Phase::Composing
                if matches!(self.aside, Some(Aside::Trouble(Trouble::MicBlocked | Trouble::EarsBlocked | Trouble::EarsOff))) =>
            {
                None
            }
            // 没听成话，Enter 照样是译打出来的字。
            Phase::Composing
                if matches!(self.aside, Some(NO_EARS | Aside::Trouble(Trouble::MicMissing | Trouble::MicBroken | Trouble::EarsBroken))) =>
            {
                Some(t!("slip.translate"))
            }
            Phase::Composing if matches!(self.aside, Some(Aside::Trouble(_))) => Some(t!("again")),
            Phase::Composing => Some(t!("slip.translate")),
            Phase::Revising if self.queued => Some(t!("slip.use_old")),
            Phase::Draft if self.queued => None,
            Phase::Polishing if self.queued => Some(t!("slip.use_draft")),
            Phase::Draft | Phase::Polishing | Phase::Marking | Phase::Ready | Phase::Revising => Some(t!("slip.write")),
            _ => None,
        }
    }

    /// 墨条上说的事，去哪里解决。纸上有英文时不给：点了会离开，英文就没了。
    pub fn fix(&self) -> Option<&'static str> {
        match self.aside {
            _ if self.phase != Phase::Composing => None,
            Some(Aside::Locked { .. }) => Some(t!("remedy.allow")),
            Some(NO_EARS) => match here::state() {
                State::Unable => Some(t!("remedy.settings")),
                State::Missing => Some(t!("ears.get")),
                State::Getting(_) | State::Ready => None,
            },
            _ => None,
        }
    }

    /// 纸条要不要露面。写完以后只留墨条，不再挡着文字。
    pub fn paper(&self) -> bool {
        !matches!(self.phase, Phase::Hidden | Phase::Told { .. })
    }
}

/// 定稿和初稿比，哪些词是新换上的。只有这些词会淡入，没改的词不闪。
pub fn changed(draft: &str, english: &str) -> Vec<Range<usize>> {
    let old: Vec<&str> = words(draft).map(|r| &draft[r]).collect();
    let new: Vec<Range<usize>> = words(english).collect();
    // 最长公共子序列。一段话最多几百个词，直接算。
    let mut same = vec![vec![0u16; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            same[i][j] = if old[i] == &english[new[j].clone()] { same[i + 1][j + 1] + 1 } else { same[i + 1][j].max(same[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut found) = (0, 0, Vec::<Range<usize>>::new());
    while j < new.len() {
        if i < old.len() && old[i] == &english[new[j].clone()] {
            i += 1;
            j += 1;
        } else if i < old.len() && same[i + 1][j] >= same[i][j + 1] {
            i += 1;
        } else {
            match found.last_mut() {
                Some(last) if english[last.end..new[j].start].trim().is_empty() => last.end = new[j].end,
                _ => found.push(new[j].clone()),
            }
            j += 1;
        }
    }
    found
}

fn words(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    text.split_whitespace().map(move |word| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        start..start + word.len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slip() -> Slip {
        Slip::new(false, true, Kept::default(), |_| {})
    }

    fn polished() -> Slip {
        let mut s = slip();
        s.begin("先别急着做，等我跟老板对一下".into());
        s.take(Step::Draft("Don't rush, wait for my boss".into()));
        s.take(Step::DraftDone);
        s
    }

    fn guess(range: Range<usize>, readings: &[&str]) -> Guess {
        Guess { source: "老板".into(), range, readings: readings.iter().map(|r| (String::new(), r.to_string())).collect(), picked: 0 }
    }

    #[test]
    fn following_along_becomes_a_full_slip_on_request() {
        let mut s = slip();
        s.follow("先别急着做，等我跟老板对一下".into());
        assert!(s.live);
        s.take(Step::Draft("Don't rush".into()));
        assert_eq!(s.settle_down(), Todo::Nothing, "还没写完，写完再补");
        assert!(matches!(s.take(Step::Final("Hold off for now.".into())), Todo::LookOver(_)));
        s.follow("先别急着做，等我跟老板对一下".into());
        s.take(Step::Final("Hold off for now.".into()));
        assert_eq!(s.enter_label(), Some("换成英文"));
        let Todo::LookOver(task) = s.settle_down() else { panic!("没补上") };
        assert_eq!(task.english.as_deref(), Some("Hold off for now."));
        assert!(!s.live);
        s.follow("合同我晚点发你".into());
        s.begin("别的话".into());
        assert!(!s.live, "平常的纸条不受影响");
    }

    #[test]
    fn one_enter_always_gives_the_final_text() {
        let mut s = polished();
        assert_eq!(s.press(Press::Enter), Todo::Nothing);
        assert_eq!(s.take(Step::Final("Let's hold off".into())), Todo::Write("Let's hold off".into()));
        // 写入时多按的 Enter 不起作用。
        assert_eq!(s.press(Press::Enter), Todo::Nothing);
    }

    #[test]
    fn a_second_enter_takes_the_draft_but_only_once_it_is_complete() {
        let mut s = slip();
        s.begin("你好".into());
        s.take(Step::Draft("Hel".into()));
        s.press(Press::Enter);
        assert_eq!(s.press(Press::Enter), Todo::Nothing);
        s.take(Step::Draft("Hello".into()));
        s.take(Step::DraftDone);
        assert_eq!(s.press(Press::Enter), Todo::Write("Hello".into()));
    }

    #[test]
    fn late_steps_never_reopen_a_closed_slip() {
        let mut s = polished();
        assert_eq!(s.press(Press::Escape), Todo::Close);
        s.take(Step::Final("Let's hold off".into()));
        assert_eq!(s.phase, Phase::Hidden);
    }

    #[test]
    fn a_failed_check_still_leaves_the_final_text_usable() {
        let mut s = polished();
        s.take(Step::Final("Let's hold off".into()));
        s.take(Step::Failed(Trouble::Offline));
        assert_eq!(s.press(Press::Enter), Todo::Write("Let's hold off".into()));
    }

    #[test]
    fn what_you_typed_survives_a_click_elsewhere_and_a_lost_connection() {
        let mut s = slip();
        s.compose();
        s.typing.text = "尾款这两天安排一下".into();
        s.leave();
        s.compose();
        assert_eq!(s.typing.text, "", "纸是空的，来说别的就直接打");
        assert_eq!(s.recalls(), Some(Old::Last));
        s.press(Press::Recall);
        assert_eq!((s.typing.text.as_str(), s.recalls()), ("尾款这两天安排一下", None), "按 ↑ 拿回来");

        // 断了网：字回到纸上，再按一次 Enter 就是重试。
        assert!(matches!(s.press(Press::Enter), Todo::Translate(_)));
        assert_eq!(s.take(Step::Failed(Trouble::Offline)), Todo::Nothing);
        assert_eq!((s.phase.clone(), s.typing.text.as_str(), s.enter_label()), (Phase::Composing, "尾款这两天安排一下", Some("再试一次")));
        assert!(matches!(s.press(Press::Enter), Todo::Translate(Task { source, .. }) if source == "尾款这两天安排一下"));

        // 正在写英文时点到别处，中文也留着。纸上已经有字了，就不换掉它。
        s.leave();
        s.compose();
        s.typing.text = "合同".into();
        s.press(Press::Recall);
        assert_eq!(s.typing.text, "合同");
        s.typing.text.clear();
        s.press(Press::Recall);
        assert_eq!(s.typing.text, "尾款这两天安排一下");
        // 按 Esc 是不要了，写进去了也不用再留。
        s.press(Press::Escape);
        s.leave();
        s.compose();
        assert_eq!(s.recalls(), None);
        s.typing.text = "好的".into();
        s.press(Press::Enter);
        s.take(Step::Final("OK".into()));
        s.press(Press::Enter);
        s.leave();
        s.compose();
        assert_eq!(s.recalls(), None);
    }

    #[test]
    fn a_suggestion_in_the_box_is_offered_never_typed_for_you() {
        let mut s = slip();
        s.kept.put("尾款这两天安排一下".into());
        s.compose();
        s.suggested = Some("把登录测试跑一遍".into());
        assert_eq!((s.typing.text.as_str(), s.recalls()), ("", Some(Old::Suggested)), "纸还是空的");
        assert!(s.invitation().contains("把登录测试跑一遍"), "纸条盖住了灰字，所以在提示里说清是哪句");
        assert_eq!(s.press(Press::Enter), Todo::Nothing, "没按 ↑ 就不算");
        s.press(Press::Recall);
        assert_eq!((s.typing.text.as_str(), s.recalls()), ("把登录测试跑一遍", Some(Old::Last)), "再按 ↑ 是上次那句");
        s.leave();
        s.compose();
        assert_eq!(s.recalls(), Some(Old::Last), "没用的建议不留");
        s.press(Press::Recall);
        assert_eq!(s.typing.text, "尾款这两天安排一下");

        s.compose();
        s.suggested = Some("把登录测试跑一遍".into());
        s.press(Press::Recall);
        let Todo::Translate(task) = s.press(Press::Enter) else { panic!() };
        assert_eq!(task.source, "把登录测试跑一遍");
    }

    #[test]
    fn words_heard_before_the_line_dropped_stay_on_the_paper() {
        let mut s = slip();
        s.compose();
        s.hear(Voice::Start);
        s.hear(Voice::Words("报价下周三给你".into()));
        s.hear(Voice::Failed(Trouble::Offline));
        assert_eq!((s.phase.clone(), s.typing.text.as_str()), (Phase::Composing, "报价下周三给你"));
        // 整段选着时，再说一段就是换成新的。
        s.typing.set_selection(0, s.typing.text.len());
        s.hear(Voice::Start);
        let Todo::Translate(task) = s.hear(Voice::Done("明天见".into())) else { panic!() };
        assert_eq!(task.source, "明天见");
    }

    #[test]
    fn a_failure_lets_go_of_the_keys_and_says_how_to_try_again() {
        let mut s = slip();
        s.begin("先别急着做".into());
        assert_eq!(s.take(Step::Failed(Trouble::Slow)), Todo::Stuck);
        assert!(s.status().ends_with(&format!("再按 {} 试一次", crate::combo::Combo::ALT_E)), "{}", s.status());
        s.begin("先别急着做".into());
        s.take(Step::Failed(Trouble::NoMoney));
        assert!(!s.status().contains("再按"), "没钱时再按也没用");

        // 看着对方的话说的回复没写成：那张纸条不能打字，话留给下一张。
        let kept = Kept::default();
        let (mut over, mut blank) = (Slip::new(false, false, kept.clone(), |_| {}), Slip::new(false, true, kept, |_| {}));
        over.read("Could we revisit this?".into());
        over.take(Step::Final("能再看看吗".into()));
        over.hear(Voice::Start);
        over.hear(Voice::Done("可以，周四吧".into()));
        assert_eq!(over.take(Step::Failed(Trouble::Offline)), Todo::Stuck);
        blank.compose();
        blank.press(Press::Recall);
        assert_eq!(blank.typing.text, "可以，周四吧");
    }

    #[test]
    fn marks_that_never_came_are_not_passed_off_as_no_doubts() {
        let mut s = polished();
        s.take(Step::Final("Let's hold off".into()));
        s.take(Step::Unmarked);
        assert_eq!((s.phase.clone(), s.status().as_str()), (Phase::Ready, "写好了，但没标成哪里是猜的"));
        assert_eq!(s.press(Press::Enter), Todo::Write("Let's hold off".into()), "不耽误用");
        let mut s = polished();
        s.take(Step::Final("Let's hold off".into()));
        s.take(Step::Unmarked);
        assert!(matches!(s.press(Press::Refine), Todo::Translate(Task { marked: false, .. })), "精修时顺便再标一次");
    }

    #[test]
    fn swapping_one_guess_moves_the_ones_after_it() {
        let mut s = polished();
        s.take(Step::Final("hold off until my boss agrees".into()));
        s.take(Step::Guesses(vec![guess(0..8, &["hold off", "deprioritize this"]), guess(15..22, &["my boss", "the CEO"])]));
        s.press(Press::Guess(0));
        s.press(Press::Guess(1));
        assert_eq!(s.english, "deprioritize this until the CEO agrees");
        assert_eq!(&s.english[s.guesses[1].range.clone()], "the CEO");
        s.press(Press::Guess(0));
        assert_eq!(s.english, "hold off until the CEO agrees");
    }

    #[test]
    fn without_permission_you_can_still_write_and_are_told_what_is_missing() {
        let mut s = slip();
        s.compose();
        s.aside = Some(Aside::Locked { some: false });
        assert_eq!(s.status(), t!("slip.locked"));
        assert_eq!(s.enter_label(), Some(t!("slip.translate")), "没授权也能写");
        s.typing.text = "我先问一下".into();
        assert!(matches!(s.press(Press::Enter), Todo::Translate(_)));
        assert_ne!(s.status(), t!("slip.locked"), "开始译了就不再说");

        s.compose();
        s.aside = Some(Aside::Locked { some: true });
        s.typing.text = "写到一半".into();
        assert_eq!((s.fix(), s.press(Press::Fix)), (Some(t!("remedy.allow")), Todo::Allow));
        s.compose();
        s.press(Press::Recall);
        assert_eq!(s.typing.text, "写到一半", "去系统设置点一下，写的字还拿得回来");
    }

    #[test]
    fn a_service_that_cannot_listen_says_what_would() {
        let mut s = slip();
        s.compose();
        s.aside = Some(NO_EARS);
        assert_eq!(s.enter_label(), Some(t!("slip.translate")), "再试一次也听不了");
        s.typing.text = "写到一半".into();
        if here::state() == State::Unable {
            assert_eq!((s.fix(), s.press(Press::Fix)), (Some(t!("remedy.settings")), Todo::Settings));
        } else {
            assert_eq!((s.status(), s.fix()), (t!("ears.offer").into(), Some(t!("ears.get"))));
            assert_eq!(s.press(Press::Fix), Todo::GetEars);
            assert_eq!((s.phase.clone(), s.typing.text.as_str()), (Phase::Composing, "写到一半"), "下载时接着写，纸条不收");
        }
        let mut s = polished();
        s.aside = Some(NO_EARS);
        assert_eq!(s.fix(), None, "纸上有英文，不能点一下就没了");
    }

    #[test]
    fn while_i_talk_the_slip_says_who_is_listening() {
        let mut s = slip();
        s.compose();
        s.hear(Voice::Start);
        assert_eq!(s.status(), t!("slip.listen", who = t!("ears.on_openai")));
        if here::state() != State::Unable {
            here::pretend(State::Ready);
            assert_eq!(s.status(), t!("slip.listen", who = t!("ears.on_here")), "下载好了就归本机听，声音不再发出去");
        }
        s.demo = true;
        assert_eq!(s.status(), t!("slip.listen", who = t!("ears.on")), "演示时没有谁真的在听");
    }

    #[test]
    fn blank_paper_translates_what_was_typed() {
        let mut s = slip();
        s.compose();
        assert_eq!(s.press(Press::Enter), Todo::Nothing);
        s.typing.text = " 明天见 ".into();
        let task = Task { source: "明天见".into(), reader: Some(Reader::default()), own: true, ..Task::default() };
        assert_eq!(s.press(Press::Enter), Todo::Translate(task));
        assert_eq!(s.phase, Phase::Draft);
    }

    #[test]
    fn talking_to_blank_paper_writes_what_was_said() {
        let mut s = slip();
        s.compose();
        s.typing.text = "王总，".into();
        s.hear(Voice::Start);
        s.hear(Voice::Words("报价下周二".into()));
        assert_eq!(s.press(Press::Enter), Todo::Nothing, "没说完先不写");
        s.hear(Voice::Ended);
        let todo = s.hear(Voice::Done("报价下周三给你".into()));
        let task =
            Task {
                source: "王总，报价下周三给你".into(), spoken: true, own: true, reader: Some(Reader::default()), ..Task::default()
            };
        assert_eq!(todo, Todo::Translate(task));
        s.take(Step::Draft("Mr. Wang".into()));
        s.take(Step::DraftDone);
        assert_eq!(s.take(Step::Final("Done".into())), Todo::Write("Done".into()), "说话时按过 Enter，写完就写入");
    }

    /// 提前写的那份和听完后要写的一字不差，才接得上。
    #[test]
    fn a_whole_sentence_is_written_before_listening_is_quite_over() {
        let blank = |typed: &str| {
            let mut s = slip();
            s.compose();
            s.typing.text = typed.into();
            s.typing.set_caret(typed.len());
            s
        };
        let mut reply = blank("");
        reply.replying_to = Some("Could we revisit this?".into());
        let mut left = blank("上次的话");
        left.typing.set_selection(0, left.typing.text.len());
        let mut read = slip();
        read.read("Could we revisit this?".into());
        for step in [Step::Draft("我们能再看看吗".into()), Step::DraftDone, Step::Final("我们能再看看吗".into())] {
            read.take(step);
        }
        let mut done = polished();
        done.take(Step::Final("Ask my boss first".into()));
        done.take(Step::Guesses(vec![guess(4..11, &["my boss", "the CEO"])]));
        for mut s in [blank(""), blank("王总，"), left, reply, read, done] {
            s.hear(Voice::Start);
            assert_eq!(s.hear(Voice::Words("可以。".into())), Todo::Nothing, "还按着，后面可能还有话");
            assert_eq!(s.hear(Voice::Words("可以。周四".into())), Todo::Nothing);
            assert_eq!(s.hear(Voice::Ended), Todo::Nothing, "半句不写，省得白写");
            let Todo::Ahead(ahead) = s.hear(Voice::Words("可以。周四吧。".into())) else { panic!("没提前写") };
            let Todo::Translate(task) = s.hear(Voice::Done("可以。周四吧。".into())) else { panic!("没写") };
            assert_eq!(ahead, task);
        }
        let mut s = blank("");
        s.hear(Voice::Start);
        s.hear(Voice::Words("好的。".into()));
        assert!(matches!(s.hear(Voice::Ended), Todo::Ahead(_)), "松手时已经听全了，马上写");
    }

    #[test]
    fn saying_a_change_keeps_the_old_text_until_the_new_one_is_ready() {
        let mut s = polished();
        s.take(Step::Final("Ask my boss first".into()));
        s.take(Step::Guesses(vec![guess(4..11, &["my boss", "the CEO"])]));
        s.hear(Voice::Start);
        let Todo::Translate(task) = s.hear(Voice::Done("老板是客户那边的".into())) else { panic!() };
        assert_eq!((task.english.as_deref(), task.notes.len()), (Some("Ask my boss first"), 1));
        assert_eq!((s.phase.clone(), s.english.as_str()), (Phase::Revising, "Ask my boss first"));
        s.take(Step::Final("Ask the client's boss first".into()));
        assert!(s.guesses.is_empty());
        let new: Vec<&str> = s.fresh.iter().map(|r| &s.english[r.clone()]).collect();
        assert_eq!(new, ["the client's"]);
    }

    #[test]
    fn foreign_text_is_theirs_and_chinese_is_mine() {
        for mine in
            ["明天见", "帮我 review 一下 PR", "LGTM，合吧", "这个 API 的 rate limit 是 100 requests per minute", "@小李 看下 build log"]
        {
            assert!(!is_foreign(mine), "{mine}");
        }
        for theirs in [
            "LGTM",
            "Please ask 小李 to check the deployment logs before release",
            "明日の会議は中止です",
            "내일 회의 취소됐어요",
            "Can you take a look?",
        ] {
            assert!(is_foreign(theirs), "{theirs}");
        }
        for neither in ["123", "——", ""] {
            assert!(!is_foreign(neither), "{neither}");
        }
    }

    #[test]
    fn chinese_around_an_error_message_can_still_be_written_in_english() {
        let mine = "看看这个：Error: failed to resolve module specifier in the production build output";
        assert!(is_foreign(mine), "外文太多，先当成对方的话");
        let mut s = slip();
        s.read(mine.into());
        let Todo::Translate(task) = s.press(Press::Reader) else { panic!("没有出路") };
        assert_eq!((task.source.as_str(), task.reading, task.replying_to), (mine, false, None));
        s.read("Could we revisit this?".into());
        assert_eq!(s.press(Press::Reader), Todo::Nothing, "全是外文就不用问");
    }

    #[test]
    fn reading_never_writes_and_talking_back_starts_a_reply() {
        let mut s = slip();
        s.read("Could we revisit this?".into());
        s.take(Step::Draft("我们能再看看吗".into()));
        assert_eq!((s.press(Press::Enter), s.enter_label()), (Todo::Nothing, None));
        s.take(Step::DraftDone);
        s.take(Step::Final("我们能再看看吗".into()));
        s.take(Step::Guesses(Vec::new()));
        assert_eq!(s.press(Press::Enter), Todo::Nothing);
        s.hear(Voice::Start);
        let Todo::Translate(task) = s.hear(Voice::Done("可以，周四吧".into())) else { panic!() };
        assert_eq!((task.source.as_str(), task.replying_to.as_deref()), ("可以，周四吧", Some("Could we revisit this?")));
        assert!(task.spoken && !task.reading && !s.reading);

        // 点进回复框再写，也带着对方的话。
        s.compose();
        s.replying_to = Some("Could we revisit this?".into());
        s.typing.text = "可以".into();
        let Todo::Translate(task) = s.press(Press::Enter) else { panic!() };
        assert_eq!(task.replying_to.as_deref(), Some("Could we revisit this?"));
    }

    #[test]
    fn what_i_decided_is_underlined_in_ink_and_never_over_a_guess() {
        let mut s = slip();
        s.begin("灰度发布先别急".into());
        s.take(Step::Terms(vec!["staged rollout".into(), "hold".into(), "roll".into()]));
        s.take(Step::Final("Staged rollout: hold off on the staged rollout.".into()));
        s.take(Step::Guesses(vec![guess(16..24, &["hold off", "skip"])]));
        let yours: Vec<&str> = s.yours().into_iter().map(|range| &s.english[range]).collect();
        assert_eq!(yours, ["Staged rollout", "staged rollout"], "半个词不算，画了朱批的不算");
        s.begin("下一句".into());
        assert!(s.yours().is_empty());
    }

    #[test]
    fn showing_my_own_english_teaches_the_voice_and_starts_no_reply() {
        let mine = "hey, quick one - can you take a look at the PR when you get a sec?";
        let mut s = slip();
        s.read(mine.into());
        s.take(Step::Final("嗨，有空看下这个 PR？".into()));
        s.hear(Voice::Start);
        s.hear(Voice::Words("以后照这个写。".into()));
        assert_eq!(s.hear(Voice::Ended), Todo::Nothing, "不会先悄悄写一封回信");
        let Todo::LikeThis { text, said } = s.hear(Voice::Done("以后照这个写。".into())) else { panic!("没认出来") };
        assert_eq!((text.as_str(), said.as_str()), (mine, "以后照这个写。"));
        assert!(s.reading && s.replying_to.is_none());
    }

    #[test]
    fn switching_the_reader_rewrites_once_and_is_remembered() {
        let mut s = polished();
        s.take(Step::Final("Let's hold off".into()));
        let before = s.english.clone();
        let Todo::Address(who, Some(task)) = s.press(Press::Reader) else { panic!() };
        assert_eq!((who.id(), task.english, task.unsettled), ("agent", Some(before.clone()), true));
        assert_eq!(s.phase, Phase::Revising);
        s.press(Press::Reader);
        let Todo::Address(who, Some(task)) = s.press(Press::Reader) else { panic!() };
        assert_eq!((who.id(), task.notes.len()), ("opensource", 1), "连着换只留最后一条要求");
        assert_eq!(task.reader.as_ref().map(Reader::id), Some("opensource"));

        // 还在打字时，只换对象，不急着写。
        s.compose();
        assert_eq!(s.press(Press::Reader), Todo::Address(Reader::from_id("opensource+source").unwrap(), None));
        assert_eq!(s.press(Press::Reader), Todo::Address((&AUDIENCES[4]).into(), None));
        assert_eq!(s.press(Press::Reader), Todo::Address((&AUDIENCES[0]).into(), None));
        // 看对方的话时没有“说给谁”。
        s.read("Hello there".into());
        assert_eq!(s.press(Press::Reader), Todo::Nothing);
    }

    #[test]
    fn open_source_can_get_the_original_with_the_english_quoted_below() {
        let mut s = polished();
        s.reader = Reader::from_id("opensource").unwrap();
        s.take(Step::Final("Let's hold off.\n\nThanks!".into()));
        s.take(Step::Guesses(Vec::new()));
        let Todo::Address(who, None) = s.press(Press::Reader) else { panic!("英文没变，不用重写") };
        assert_eq!((who.saved().as_str(), &s.phase), ("opensource+source", &Phase::Ready));
        let Todo::WriteBoth { source, english } = s.press(Press::Enter) else { panic!("没附上原文") };
        assert_eq!(with_source(&source, &english), format!("{}\n\n> Let's hold off.\n>\n> Thanks!", s.source));
    }

    #[test]
    fn a_guessed_reader_gives_way_to_what_the_user_says() {
        let guess = |name: &str, guessed| Step::Reader(Reader { guessed, ..Reader::named(name, "").unwrap() });
        let mut s = polished();
        s.meet(Reader::from_id("client").unwrap(), vec![Reader::named("王总", "").unwrap()]);
        assert_eq!(s.take(guess("房东", true)), Todo::Nothing, "猜的不记");
        assert_eq!((s.reader.name.as_str(), s.reader.guessed), ("房东", true));
        s.take(Step::Final("Let's hold off".into()));
        let Todo::Address(who, Some(task)) = s.press(Press::Reader) else { panic!() };
        assert_eq!((who.name.as_str(), who.guessed, task.settled), ("客户", false, true), "猜错了按一下，回到平时的");
        s.take(guess("房东", true));
        assert_eq!(s.reader.name, "客户", "用户选过了，晚到的猜测不算");
        for _ in 0..4 {
            s.press(Press::Reader);
        }
        assert_eq!(s.reader.name, "王总", "说给过的人也在里面");
        let Todo::Meet(who) = s.take(guess("投资人", false)) else { panic!("亲口说的要记住") };
        assert_eq!((who.name.as_str(), s.reader.name.as_str()), ("投资人", "投资人"));
    }

    #[test]
    fn an_offer_waits_for_a_nod_and_never_gets_in_the_way() {
        let mut s = polished();
        s.take(Step::Final("Let's hold off".into()));
        assert_eq!((s.offering(), s.press(Press::Keep)), (false, Todo::Nothing), "没问的时候按 0 不算数");
        assert_eq!(s.offer("以后都这样？".into()), Todo::Offered);
        assert_eq!((s.offering(), s.status().as_str()), (true, "以后都这样？"));
        assert_eq!((s.press(Press::Keep), s.offering()), (Todo::Keep, false));
        // 不理它，Enter 照样写。
        s.offer("以后都这样？".into());
        assert_eq!(s.press(Press::Enter), Todo::Write("Let's hold off".into()));
        assert!(!s.offering());
        assert_eq!(s.offer("以后都这样？".into()), Todo::Nothing, "已经在写了，不问");
    }

    #[test]
    fn a_question_never_blocks_and_an_answer_changes_the_whole_message() {
        let asked = || {
            let mut s = polished();
            s.take(Step::Final("I restarted the server.".into()));
            let answers = [("我重启的", "I restarted the server."), ("请对方重启", "Please restart the server.")];
            let answers = answers.map(|(zh, en)| (zh.to_owned(), en.to_owned())).to_vec();
            s.take(Step::Ask(Question { ask: "谁来重启？".into(), answers }));
            s
        };
        let mut s = asked();
        assert_eq!(s.press(Press::Enter), Todo::Write("I restarted the server.".into()), "不回答也能写");

        let mut s = asked();
        assert_eq!(s.press(Press::Guess(2)), Todo::Nothing, "没有第三个答案");
        assert_eq!(s.press(Press::Guess(1)), Todo::ReadBack("Please restart the server.".into()));
        assert!(s.question.is_none() && s.fresh.first() == Some(&(0..14)) && s.fresh.len() == 1);
        assert_eq!(s.press(Press::Guess(0)), Todo::Nothing, "答过就不再问");
        // 接着说怎么改，答过的话也带上。
        s.hear(Voice::Start);
        let Todo::Translate(task) = s.hear(Voice::Done("客气一点".into())) else { panic!("没去改") };
        assert_eq!(task.notes, ["谁来重启？请对方重启", "客气一点"]);

        let mut s = asked();
        assert_eq!(s.press(Press::Guess(0)), Todo::Nothing, "就是现在写的这样，不用换");
        assert_eq!(s.press(Press::Enter), Todo::Write("I restarted the server.".into()));
    }

    #[test]
    fn refining_can_be_taken_back() {
        let mut s = polished();
        s.take(Step::Final("It is always found".into()));
        s.take(Step::Guesses(vec![guess(0..2, &["It", "She"])]));
        let Todo::Translate(task) = s.press(Press::Refine) else { panic!("没去精修") };
        assert_eq!((task.refine, task.english.as_deref()), (true, Some("It is always found")));
        s.take(Step::Final("It is usually found".into()));
        assert_eq!((s.english.as_str(), s.aside.clone()), ("It is usually found", Some(Aside::Checked(1))));
        s.take(Step::Guesses(Vec::new()));
        // 再按就在两版之间换，朱批跟着各自的英文走。
        assert_eq!((s.press(Press::Refine), s.guesses.len()), (Todo::ReadBack("It is always found".into()), 1));
        s.take(Step::Back { english: "It is always found".into(), chinese: "总能找到".into() });
        assert_eq!((s.press(Press::Refine), s.guesses.len()), (Todo::ReadBack("It is usually found".into()), 0));
        assert_eq!((s.press(Press::Refine), s.back.as_str()), (Todo::Nothing, "总能找到"));
        s.press(Press::Refine);
        assert_eq!(s.press(Press::Enter), Todo::Write("It is usually found".into()));
    }

    #[test]
    fn refining_that_changes_nothing_or_fails_keeps_everything() {
        let mut s = polished();
        s.take(Step::Final("It is always found".into()));
        s.take(Step::Guesses(vec![guess(0..2, &["It", "She"])]));
        assert!(matches!(s.press(Press::Refine), Todo::Translate(Task { marked: true, .. })), "标过的不用再标");
        s.take(Step::Fine);
        assert_eq!((s.phase.clone(), s.guesses.len(), s.aside.clone(), s.other.clone()), (Phase::Ready, 1, Some(Aside::Checked(0)), None));

        s.hear(Voice::Start);
        s.hear(Voice::Done("短一点".into()));
        s.take(Step::Final("Always found".into()));
        s.press(Press::Refine);
        s.take(Step::Failed(Trouble::Offline));
        assert_eq!((s.phase.clone(), s.english.as_str(), s.notes.len()), (Phase::Ready, "Always found", 1), "没精修成，说过的要求不能丢");
    }

    #[test]
    fn a_part_that_drifted_is_fixed_with_the_next_number() {
        let mut s = polished();
        s.take(Step::Final("I'll have it fixed".into()));
        let back = Step::Back { english: "I'll have it fixed".into(), chinese: "我会修好它".into() };
        let drift = |heard: &str| Step::Drift { english: "I'll have it fixed".into(), heard: heard.into(), meant: "修一下".into() };
        s.take(back.clone());
        s.take(drift("没这几个字"));
        assert_eq!(s.drift, None, "指不准的不画");
        s.take(drift("会修好"));
        assert_eq!(s.digits(), 0, "还在标注时先不占数字键，免得号码变来变去");
        s.take(Step::Guesses(vec![guess(0..4, &["I'll", "We'll"])]));
        assert_eq!((s.digits(), s.mending()), (2, Some(1)), "接在朱批后面");

        let Todo::Translate(task) = s.press(Press::Guess(1)) else { panic!("按了就改") };
        assert!(task.mending && task.english.is_some());
        assert!(task.notes[0].contains("会修好") && task.notes[0].contains("修一下"), "{:?}", task.notes);
        assert_eq!((s.phase.clone(), s.mending()), (Phase::Revising, None));
        s.take(Step::Failed(Trouble::Offline));
        assert_eq!((s.digits(), s.notes.len()), (2, 0), "没改成，可以再按一次");
        s.press(Press::Guess(1));
        s.take(Step::Final("I'll work on it".into()));
        assert_eq!((s.drift.clone(), s.back.as_str()), (None, ""), "改好了，旧的不能留着");
        s.take(drift("会修好"));
        assert_eq!(s.drift, None, "晚到的旧结果不要");
    }

    #[test]
    fn choosing_another_reading_clears_what_was_said_about_the_old_one() {
        let mut s = polished();
        s.take(Step::Final("I'll have it fixed".into()));
        s.take(Step::Back { english: "I'll have it fixed".into(), chinese: "我会修好它".into() });
        s.take(Step::Drift { english: "I'll have it fixed".into(), heard: "会修好".into(), meant: "修一下".into() });
        s.take(Step::Guesses(vec![guess(0..4, &["I'll", "We'll"])]));
        s.press(Press::Guess(0));
        assert_eq!((s.drift.clone(), s.digits()), (None, 1));
    }

    #[test]
    fn refine_pressed_early_waits_for_the_final_text() {
        let mut s = polished();
        assert_eq!(s.press(Press::Refine), Todo::Nothing);
        assert!(matches!(s.take(Step::Final("Let's hold off".into())), Todo::Translate(Task { refine: true, marked: false, .. })));
        s.take(Step::Fine);
        assert_eq!(s.phase, Phase::Marking, "还没标过，接着标");
        s.take(Step::Guesses(Vec::new()));
        s.press(Press::Refine);
        s.press(Press::Enter);
        assert_eq!(s.take(Step::Final("Let us hold off".into())), Todo::Write("Let us hold off".into()));
    }

    #[test]
    fn the_reading_always_belongs_to_the_text_on_paper() {
        let mut s = polished();
        s.take(Step::Final("Hold off for now".into()));
        s.take(Step::Guesses(vec![guess(0..8, &["Hold off", "Wait"])]));
        let back = |english: &str, chinese: &str| Step::Back { english: english.into(), chinese: chinese.into() };
        s.take(back("Hold off for now", "先放一放"));
        assert_eq!(s.back, "先放一放");
        let swapped = Todo::Swapped { chinese: "老板".into(), chosen: Some("Wait".into()), english: "Wait for now".into() };
        assert_eq!(s.press(Press::Guess(0)), swapped);
        assert_eq!(s.back, "", "换了词，旧的回读不能留着");
        s.take(back("Hold off for now", "先放一放"));
        assert_eq!(s.back, "", "晚到的旧回读不要");
        s.take(back("Wait for now", "先等等"));
        assert_eq!(s.back, "先等等");
    }

    #[test]
    fn what_was_learned_is_said_wherever_the_slip_is() {
        let mut s = polished();
        s.learned("灰度发布 → staged rollout");
        assert_eq!(s.status(), "记住了：灰度发布 → staged rollout");
        s.tell("已写入", true);
        s.learned("埋点 → tracking");
        assert_eq!(s.status(), "已写入。记住了：埋点 → tracking");
    }

    #[test]
    fn a_failed_change_leaves_everything_as_it_was() {
        let mut s = polished();
        s.take(Step::Final("Ask my boss first".into()));
        s.hear(Voice::Start);
        s.hear(Voice::Done("软一点".into()));
        s.take(Step::Failed(Trouble::Offline));
        assert_eq!(s.press(Press::Enter), Todo::Write("Ask my boss first".into()));
        // 没听到话也一样。
        let mut s = polished();
        s.take(Step::Final("Ask my boss first".into()));
        s.hear(Voice::Start);
        assert_eq!(s.hear(Voice::Done(String::new())), Todo::Nothing);
        assert_eq!(s.press(Press::Enter), Todo::Write("Ask my boss first".into()));
    }

    #[test]
    fn a_word_added_while_writing_starts_over_with_it() {
        let mut s = polished();
        s.hear(Voice::Start);
        let Todo::Translate(task) = s.hear(Voice::Done("语气软一点".into())) else { panic!() };
        assert_eq!((task.english, task.notes), (None, vec!["语气软一点".to_owned()]));
        assert_eq!(s.phase, Phase::Draft);
    }

    #[test]
    fn only_new_words_count_as_changed() {
        let (draft, english) = ("Let's not rush this request now", "Let's hold off on this request for now");
        let new: Vec<&str> = changed(draft, english).into_iter().map(|r| &english[r]).collect();
        assert_eq!(new, ["hold off on", "for"]);
        assert!(changed("same text", "same text").is_empty());
    }
}
