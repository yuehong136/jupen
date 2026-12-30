//! 说一句就改设置。本机认得出的当场认，认不出再问模型。要改的先用红笔标着，用户按 Enter 才算数，改完还能撤销。

use serde_json::{Value, json};

use super::*;
use crate::reader::EVERYONE;
use crate::view::{bar_text, button, ink_bar};

/// 右边那一栏里的一行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Language,
    Audience,
    Wording,
    Service,
    Key,
    Live,
    Around,
    Edits,
    Memory,
    Ears,
    Hotkey,
    Login,
    Place,
    Version,
}

/// 找一行时认的词。界面上写着的不用再列。
const ALSO: [(Item, &[&str]); 14] = [
    (Item::Language, &["语言", "翻译成", "language", "translate"]),
    (Item::Audience, &["对象", "读者", "受众", "audience", "reader"]),
    (Item::Wording, &["提示词", "写法", "prompt"]),
    (Item::Service, &["模型", "厂商", "model", "provider", "openai", "deepseek", "ollama", "kimi"]),
    (Item::Key, &["密钥", "登录", "余额", "用量", "api key", "sign in"]),
    (Item::Live, &["边打边译", "实时", "自动翻译", "as you type"]),
    (Item::Around, &["对话", "上下文", "聊天记录", "context", "chat"]),
    (Item::Edits, &["改法", "学习", "learn", "edits"]),
    (Item::Memory, &["记忆", "记住", "术语", "译法", "口气", "memory", "terms", "voice"]),
    (Item::Ears, &["语音", "说话", "麦克风", "离线", "dictation", "speech", "offline"]),
    (Item::Hotkey, &["快捷键", "按键", "shortcut", "hotkey"]),
    (Item::Login, &["开机", "启动", "startup", "login"]),
    (Item::Place, &["安装", "位置", "文件夹", "搬", "folder"]),
    (Item::Version, &["版本", "更新", "升级", "update", "version"]),
];

/// 要改的一处。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Edit {
    Language(&'static Choice),
    Audience(&'static Choice),
    Hotkey(Combo),
    Model(String),
    Login(bool),
    Looks(bool),
    Learns(bool),
    Live(Pair, bool),
    Term(Pair),
    Forget(String),
    Wish { reader: String, text: String },
    DropWish(Pair),
    ForgetRecent,
}

impl Edit {
    /// 标在哪一行上。
    pub(super) fn item(&self) -> Item {
        match self {
            Self::Language(_) => Item::Language,
            Self::Audience(_) => Item::Audience,
            Self::Hotkey(_) => Item::Hotkey,
            Self::Model(_) => Item::Service,
            Self::Login(_) => Item::Login,
            Self::Looks(_) => Item::Around,
            Self::Learns(_) => Item::Edits,
            Self::Live(..) => Item::Live,
            _ => Item::Memory,
        }
    }

    /// 改成什么，写在那一行上。
    pub(super) fn words(&self) -> String {
        match self {
            Self::Language(choice) | Self::Audience(choice) => choice.label().to_owned(),
            Self::Hotkey(combo) => combo.to_string(),
            Self::Model(name) => name.clone(),
            Self::Login(on) => if *on { t!("rail.login.on") } else { t!("rail.login.off") }.into(),
            Self::Looks(on) => if *on { t!("look.yes") } else { t!("look.no") }.into(),
            Self::Learns(on) => if *on { t!("learn.yes") } else { t!("learn.no") }.into(),
            Self::Live((_, title), true) => t!("say.live_on", app = title),
            Self::Live((_, title), false) => t!("say.live_off", app = title),
            Self::Term((chinese, english)) => format!("{chinese} → {english}"),
            Self::Forget(chinese) => t!("say.forget", what = chinese),
            Self::Wish { reader, text } => t!("say.wish", who = whom(reader), what = text),
            Self::DropWish((_, words)) => t!("say.forget", what = words),
            Self::ForgetRecent => t!("say.forget_recent").into(),
        }
    }
}

/// 给人看的叫法。
fn whom(reader: &str) -> String {
    match AUDIENCES.iter().find(|choice| choice.id() == reader) {
        Some(choice) => choice.label().to_owned(),
        None if reader == EVERYONE => t!("samples.anyone").to_owned(),
        None => reader.to_owned(),
    }
}

/// 听出来要做什么。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Heard {
    Change(Vec<Edit>),
    /// 要用户自己动手的，带他去那里。
    Open(&'static str),
    /// 做不到，说一声。
    Told(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Stage {
    #[default]
    Idle,
    /// 正在听他说。
    Listening,
    Thinking,
    /// 标着红，等用户点头。
    Offered(Vec<Edit>),
    /// 改好了，这些能改回去。
    Done(Vec<Edit>),
    Told(String),
}

pub(super) struct Saying {
    pub(super) words: TextEdit,
    pub(super) stage: Stage,
    /// 有了结果时框里是什么字。再打字，结果就不用摆着了。
    settled: String,
    /// 第几句。旧的答案来晚了就不要。
    turn: u64,
}

impl Saying {
    fn now(&self) -> &Stage {
        match &self.stage {
            Stage::Done(_) | Stage::Told(_) if self.words.text != self.settled => &Stage::Idle,
            stage => stage,
        }
    }

    fn settle(&mut self, stage: Stage) {
        (self.settled, self.stage) = (self.words.text.clone(), stage);
    }
}

impl Default for Saying {
    fn default() -> Self {
        Self { words: TextEdit::new(""), stage: Stage::Idle, settled: String::new(), turn: 0 }
    }
}

/// 一个词就能认出来的：一种语言、一种对象，或者一个快捷键。
fn plain(said: &str) -> Option<Edit> {
    let bare = said.trim_start_matches(['写', '说', '译', '翻', '换', '改', '成', '给', '用']).trim_end_matches(['。', '吧', '.']).trim();
    let is = |choice: &&'static Choice| [choice.name, choice.label(), choice.prompt].iter().any(|name| name.eq_ignore_ascii_case(bare));
    let language = LANGUAGES.iter().find(is).map(Edit::Language);
    language.or_else(|| AUDIENCES.iter().find(is).map(Edit::Audience)).or_else(|| bare.parse().ok().map(Edit::Hotkey))
}

impl Settings {
    /// 打的字对得上哪几行。空着就是没在找。
    pub(super) fn matching_rows(&self) -> Vec<Item> {
        let said = self.saying.words.text.trim().to_lowercase();
        if said.is_empty() || *self.saying.now() != Stage::Idle {
            return Vec::new();
        }
        let hit = |word: &str| {
            let word = word.to_lowercase();
            word.contains(&said) || word.chars().count() > 1 && said.contains(&word)
        };
        let rows = ALSO.iter().filter(|(item, also)| also.iter().any(|word| hit(word)) || hit(super::rail::name(*item)));
        rows.map(|(item, _)| *item).collect()
    }

    pub(super) fn offered(&self) -> &[Edit] {
        if let Stage::Offered(edits) = &self.saying.stage { edits } else { &[] }
    }

    /// 按了 Enter：有等着点头的就照改，不然就看看这句要改什么。
    pub(super) fn say(&mut self, tx: &mut Tx) {
        if !self.offered().is_empty() {
            return self.agree();
        }
        let said = self.saying.words.text.trim().to_owned();
        if said.is_empty() {
            return;
        }
        if let Some(edit) = plain(&said) {
            return self.heard(Heard::Change(vec![edit]), tx);
        }
        // 短短一个词，多半是在找东西，不是在吩咐。
        if let ([only], true) = (self.matching_rows().as_slice(), said.chars().count() <= 6) {
            let key = super::rail::key(*only);
            self.quiet();
            return tx.focus(key, true);
        }
        let Some(pen) = self.pen.clone().filter(|_| self.link == Link::Good) else {
            self.saying.settle(Stage::Told(t!("say.no_pen").into()));
            return;
        };
        self.saying.turn += 1;
        self.saying.stage = Stage::Thinking;
        let (turn, now) = (self.saying.turn, self.state_now());
        let Some(me) = self.me.clone() else { return };
        thread::spawn(move || {
            let answer = pen.tune(&said, &now.to_string());
            me.update_if(move |s, tx| {
                let wanted = s.saying.turn == turn && s.saying.stage == Stage::Thinking;
                if wanted {
                    let heard = answer.map_or_else(|| Heard::Told(t!("say.no_answer").into()), |answer| s.understand(&answer));
                    s.heard(heard, tx);
                }
                wanted
            });
        });
    }

    /// 给模型看的现状。用户写过的英文和刚才说过的话都不带。
    pub(super) fn state_now(&self) -> Value {
        let on = |on: bool| if on { "on" } else { "off" };
        let apps = self.live.iter().map(|app| (app, true)).chain(self.nearby.iter().map(|app| (app, false)));
        json!({
            "language": self.setup.language.id(),
            "audience": self.setup.audience.id(),
            "hotkey": self.setup.hotkey.to_string(),
            "model": self.setup.service.model,
            "startup": on(self.at_login),
            "read_chat": on(self.setup.looks),
            "learn_edits": on(self.setup.learns),
            "apps": apps.map(|((id, name), live)| json!({ "id": id, "name": name, "as_you_type": on(live) })).collect::<Vec<_>>(),
            "terms": self.terms.iter().rev().take(40).map(|(chinese, _)| chinese).collect::<Vec<_>>(),
            "wishes": self.manners.iter().enumerate().map(|(i, (_, words))| format!("{}. {words}", i + 1)).collect::<Vec<_>>(),
            "people": self.people.iter().map(|who| &who.name).collect::<Vec<_>>(),
        })
    }

    /// 模型的话再对一遍：不在清单里的、看不懂的都不要。
    pub(super) fn understand(&self, answer: &Value) -> Heard {
        let mut edits: Vec<Edit> = Vec::new();
        for change in answer["changes"].as_array().into_iter().flatten() {
            let word = |name: &str| change[name].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            let (value, more) = (word("value"), word("more"));
            let on = |word: &str| match word {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            };
            let choice = |all: &'static [Choice]| all.iter().find(|choice| choice.id() == value);
            let fits = |word: &str| !word.is_empty() && !word.contains(['=', '＝']) && !word.starts_with('#');
            let edit = match change["item"].as_str().unwrap_or_default() {
                "language" => choice(&LANGUAGES).map(Edit::Language),
                "audience" => choice(&AUDIENCES).map(Edit::Audience),
                "hotkey" => value.parse().ok().map(Edit::Hotkey),
                "model" => (!value.is_empty() && !value.contains(' ')).then_some(Edit::Model(value)),
                "startup" => on(&value).map(Edit::Login),
                "read_chat" => on(&value).map(Edit::Looks),
                "learn_edits" => on(&value).map(Edit::Learns),
                "as_you_type" => {
                    let app = self.live.iter().chain(&self.nearby).find(|(id, _)| *id == value).cloned();
                    app.zip(on(&more)).map(|(app, on)| Edit::Live(app, on))
                }
                "term" => (fits(&value) && !more.is_empty()).then_some(Edit::Term((value, more))),
                "forget_term" => self.terms.iter().any(|(chinese, _)| *chinese == value).then_some(Edit::Forget(value)),
                "wish" => {
                    let known = more == EVERYONE
                        || AUDIENCES.iter().any(|choice| choice.id() == more)
                        || self.people.iter().any(|who| who.name == more);
                    (known && fits(&value) && value.chars().count() <= 24).then_some(Edit::Wish { reader: more, text: value })
                }
                "drop_wish" => value.parse::<usize>().ok().and_then(|n| self.manners.get(n.checked_sub(1)?).cloned()).map(Edit::DropWish),
                "forget_recent" => Some(Edit::ForgetRecent),
                "open" => {
                    let pages = ["key", "model", "prompts", "voice", "memory", "update", "folder", "uninstall"];
                    match pages.into_iter().find(|page| *page == value) {
                        Some(page) if edits.is_empty() => return Heard::Open(page),
                        _ => None,
                    }
                }
                _ => None,
            };
            edits.extend(edit.filter(|edit| !edits.contains(edit)));
        }
        if edits.is_empty() {
            let reply = answer["reply"].as_str().unwrap_or_default().trim();
            return Heard::Told(if reply.is_empty() || reply.chars().count() > 60 { t!("say.cannot").into() } else { reply.to_owned() });
        }
        Heard::Change(edits)
    }

    pub(super) fn heard(&mut self, heard: Heard, tx: &mut Tx) {
        match heard {
            Heard::Change(edits) => {
                let edits: Vec<Edit> = edits.into_iter().filter(|edit| !self.is_so(edit)).collect();
                if edits.is_empty() {
                    self.saying.settle(Stage::Told(t!("say.already").into()));
                    return;
                }
                self.saying.stage = Stage::Offered(edits);
                self.try_out();
                tx.focus("agree", false);
            }
            Heard::Open(page) => {
                self.quiet();
                match page {
                    "key" => self.keying = true,
                    "model" => self.ask_who(),
                    "prompts" => self.edit_prompts(),
                    "voice" if self.setup.is_english() => self.teach_voice(),
                    "voice" | "memory" => self.shelf = Some(Shelf::Memory),
                    "update" => update::look_now(),
                    #[cfg(windows)]
                    "uninstall" if self.home.is_some() => leave::ask_apart(),
                    // 选文件夹、卸载要用户自己点，带他到那一行。
                    _ => tx.focus(super::rail::key(if self.home.is_some() { Item::Place } else { Item::Version }), true),
                }
            }
            Heard::Told(words) => self.saying.settle(Stage::Told(words)),
        }
    }

    fn is_so(&self, edit: &Edit) -> bool {
        match edit {
            Edit::Language(choice) => *choice == self.setup.language,
            Edit::Audience(choice) => *choice == self.setup.audience,
            Edit::Hotkey(combo) => *combo == self.setup.hotkey,
            Edit::Model(name) => name == self.setup.service.model,
            Edit::Login(on) => *on == self.at_login,
            Edit::Looks(on) => *on == self.setup.looks,
            Edit::Learns(on) => *on == self.setup.learns,
            Edit::Live(app, on) => self.live.contains(app) == *on,
            Edit::Term(pair) => self.terms.contains(pair),
            Edit::ForgetRecent => self.recent == 0,
            _ => false,
        }
    }

    /// 点头以前，先在自己的那句话上看看会变成什么样。
    fn try_out(&mut self) {
        let shows = |edit: &Edit| matches!(edit, Edit::Language(_) | Edit::Audience(_) | Edit::Term(_) | Edit::Wish { .. });
        if self.offered().iter().any(shows) {
            self.again();
        }
    }

    /// 试写时照着的设定：点头以前，标红的也算上。
    pub(super) fn trial(&self) -> (Setup, Task) {
        let (mut setup, mut task) = (self.setup, Task::default());
        for edit in self.offered() {
            match edit {
                Edit::Language(choice) => setup.language = choice,
                Edit::Audience(choice) => setup.audience = choice,
                Edit::Term(pair) => task.terms.push(pair.clone()),
                Edit::Wish { reader, text } => {
                    task.manners.push(text.clone());
                    if let Some(choice) = AUDIENCES.iter().find(|choice| choice.id() == reader) {
                        setup.audience = choice;
                    }
                }
                _ => {}
            }
        }
        (setup, task)
    }

    pub fn agree(&mut self) {
        let Stage::Offered(edits) = std::mem::take(&mut self.saying.stage) else { return };
        let mut back: Vec<Edit> = edits.into_iter().filter_map(|edit| self.apply(edit)).collect();
        back.reverse();
        self.saying.words = TextEdit::new("");
        self.saying.settle(Stage::Done(back));
    }

    /// 不要这次说的。试写过的那句也改回来。
    pub(super) fn quiet(&mut self) {
        let tried = !self.offered().is_empty() && self.real;
        self.saying.turn += 1;
        self.saying.stage = Stage::Idle;
        self.saying.words = TextEdit::new("");
        if tried {
            self.again();
        }
    }

    pub(super) fn undo(&mut self) {
        let Stage::Done(back) = std::mem::take(&mut self.saying.stage) else { return };
        for edit in back {
            self.apply(edit);
        }
        self.saying.settle(Stage::Told(t!("say.undone").into()));
        if self.real {
            self.again();
        }
    }

    /// 真的改，返回怎么改回去。
    fn apply(&mut self, edit: Edit) -> Option<Edit> {
        match edit {
            Edit::Language(choice) => {
                let old = std::mem::replace(&mut self.setup.language, choice);
                (self.tell)(Change::Setup(self.setup));
                Some(Edit::Language(old))
            }
            Edit::Audience(choice) => {
                let old = std::mem::replace(&mut self.setup.audience, choice);
                (self.tell)(Change::Setup(self.setup));
                Some(Edit::Audience(old))
            }
            Edit::Hotkey(combo) => {
                (self.tell)(Change::Hotkey(combo));
                Some(Edit::Hotkey(self.setup.hotkey))
            }
            Edit::Model(name) => {
                let old = self.setup.service;
                self.switch(Service::new(old.address, &name).ok()?);
                Some(Edit::Model(old.model.into()))
            }
            Edit::Login(_) => {
                self.toggle_login();
                Some(Edit::Login(!self.at_login))
            }
            Edit::Looks(_) => {
                self.toggle_looks();
                Some(Edit::Looks(!self.setup.looks))
            }
            Edit::Learns(_) => {
                self.toggle_learns();
                Some(Edit::Learns(!self.setup.learns))
            }
            Edit::Live(app, on) => {
                (self.tell)(Change::Live(app.clone(), on));
                Some(Edit::Live(app, !on))
            }
            Edit::Term(pair) => {
                let old = self.terms.iter().find(|(chinese, _)| *chinese == pair.0).cloned();
                let back = old.map_or_else(|| Edit::Forget(pair.0.clone()), Edit::Term);
                (self.tell)(Change::Term(pair));
                Some(back)
            }
            Edit::Forget(chinese) => {
                let old = self.terms.iter().find(|(known, _)| *known == chinese).cloned();
                (self.tell)(Change::Forget(chinese));
                old.map(Edit::Term)
            }
            Edit::Wish { reader, text } => {
                let key = format!("{reader} {text}");
                (self.tell)(Change::Wish { reader, text: text.clone() });
                Some(Edit::DropWish((key, text)))
            }
            Edit::DropWish((key, words)) => {
                (self.tell)(Change::DropManner(key.clone()));
                let (reader, text) = key.split_once(' ')?;
                let _ = words;
                Some(Edit::Wish { reader: reader.into(), text: text.into() })
            }
            Edit::ForgetRecent => {
                (self.tell)(Change::ForgetRecent);
                None
            }
        }
    }

    /// 按住快捷键说的话，一个字一个字出现在这里。
    pub fn dictated(&mut self, words: &str, done: bool, tx: &mut Tx) {
        self.saying.words = TextEdit::new(words);
        self.saying.stage = if done { Stage::Idle } else { Stage::Listening };
        if done {
            self.say(tx);
        }
    }

    /// 没听成。
    pub fn not_heard(&mut self, why: String) {
        self.saying.settle(Stage::Told(why));
    }

    /// 现在能不能在这里说：接好了，也没有别的面板开着。
    pub fn listens(&self) -> bool {
        self.first.is_none() && self.link == Link::Good && !self.moving && self.editing.is_none() && self.teaching.is_none()
    }
}

/// 最下面的墨条：说一句就改。
pub(super) fn view(s: &Settings) -> El {
    let faint = Color::srgb(0xA3B0B7);
    let bar = ink_bar(icon(&NIB, 20.0).color(Color::WHITE)).w_full();
    let say = |words: String| bar_text(words).role("status").px(8.0).grow(1.0).min_w(0.0).truncate();
    let no = |label| {
        button(label, "Esc", false).on_press(|s: &mut Settings| s.quiet()).on_escape(|s: &mut Settings, tx: &mut Tx| {
            s.quiet();
            tx.focus("say", false);
        })
    };
    let stage = s.saying.now();
    match stage {
        Stage::Offered(edits) => {
            return bar.child(say(tn!("say.offer", edits.len()))).child(no(t!("say.no"))).child(
                button(t!("say.yes"), "Enter", true).key("agree").on_press(|s: &mut Settings, tx: &mut Tx| {
                    s.agree();
                    tx.focus("say", false);
                }),
            );
        }
        Stage::Thinking => return bar.child(say(t!("say.thinking").into())).child(no(t!("cancel"))),
        Stage::Listening => {
            let words = if s.saying.words.text.is_empty() {
                s.setup.service.listener().map_or_else(|| t!("ears.on").to_owned(), |(_, on)| t!("say.listening", who = on))
            } else {
                s.saying.words.text.clone()
            };
            return bar.child(say(words));
        }
        Stage::Idle | Stage::Done(_) | Stage::Told(_) => {}
    }
    let hint = match stage {
        Stage::Told(why) => why.clone(),
        Stage::Done(_) => t!("say.done").into(),
        _ if s.setup.service.hears() => t!("say.hint_talk", key = s.setup.hotkey),
        _ => t!("say.hint").into(),
    };
    let told = *stage != Stage::Idle;
    let undo = match stage {
        Stage::Done(back) if !back.is_empty() => Some(button(t!("say.undo"), "", false).on_press(|s: &mut Settings| s.undo())),
        _ => None,
    };
    let field = text_input(&s.saying.words, TextStyle { line_height: 24.0, ..TextStyle::new(14.0, 400.0) })
        .key("say")
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .color(Color::WHITE)
        .caret(Color::WHITE, Color::srgb(0x445057))
        .placeholder(hint, if told { Color::WHITE } else { faint })
        .label(t!("say.label"))
        .on_edit(|s: &mut Settings| &mut s.saying.words)
        .on_submit(|s: &mut Settings, tx| s.say(tx));
    // 打的字还在框里，就把要说的写在后面。
    let beside = match stage {
        Stage::Told(why) if !s.saying.words.text.is_empty() => Some(why.clone()),
        _ => None,
    };
    if let Some(why) = beside {
        return bar.child(field).child(bar_text(why).role("alert").px(12.0).max_w(420.0).truncate());
    }
    let bar = bar.child(field).children(undo);
    if s.saying.words.text.is_empty() {
        bar
    } else {
        bar.child(button(t!("say.go"), "Enter", true).on_press(|s: &mut Settings, tx: &mut Tx| s.say(tx)))
    }
}
