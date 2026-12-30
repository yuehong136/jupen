//! 右边那一栏：现在的设定，一行一件。墨线是用户定的；AI 提议要改的画朱线，原来的那个划掉，等用户点头。

use super::say::{Edit, Item};
use super::*;
use crate::view::KEYCAP;

/// 这一栏多宽。
pub(super) const WIDTH: f32 = 272.0;
const LABEL: f32 = 84.0;
const VALUE: TextStyle = TextStyle { line_height: 22.0, ..TextStyle::new(14.0, 500.0) };

pub(super) fn key(item: Item) -> &'static str {
    match item {
        Item::Language => "language",
        Item::Audience => "audience",
        Item::Wording => "wording",
        Item::Service => "service",
        Item::Key => "link",
        Item::Live => "live",
        Item::Around => "around",
        Item::Edits => "edits",
        Item::Memory => "memory",
        Item::Ears => "ears",
        Item::Hotkey => "hotkey",
        Item::Login => "login",
        Item::Place => "relocate",
        Item::Version => "look",
    }
}

pub(super) fn name(item: Item) -> &'static str {
    match item {
        Item::Language => t!("rail.language"),
        Item::Audience => t!("rail.audience"),
        Item::Wording => t!("rail.wording"),
        Item::Service => t!("rail.service"),
        Item::Key => t!("rail.key"),
        Item::Live => t!("rail.live"),
        Item::Around => t!("rail.around"),
        Item::Edits => t!("rail.edits"),
        Item::Memory => t!("rail.memory"),
        Item::Ears => t!("rail.ears"),
        Item::Hotkey => t!("rail.hotkey"),
        Item::Login => t!("rail.login"),
        Item::Place => t!("rail.place"),
        Item::Version => t!("rail.version"),
    }
}

/// 一行：左边说是什么，右边是现在的样子。
struct Row<'a> {
    s: &'a Settings,
    ink: &'a Ink,
    found: Vec<Item>,
}

impl Row<'_> {
    fn line(&self, item: Item, value: String, lead: Option<El>) -> El {
        let ink = self.ink;
        let mine: Vec<&Edit> = self.s.offered().iter().filter(|edit| edit.item() == item).collect();
        let found = self.found.contains(&item);
        // 找东西时，对不上的都退到后面去。
        let faded = !self.found.is_empty() && !found || !self.s.offered().is_empty() && mine.is_empty();
        let label = text(name(item)).font(FINE).color(ink.mute).w(LABEL).shrink_by(0.0);
        let now = |words: &str| {
            let said = text(words.to_owned()).font(VALUE).truncate();
            if mine.is_empty() {
                said.color(ink.text)
                    .text_decoration(TextDecoration::underline(0..words.len()).color(ink.text.alpha(0.55)).thickness(1.0).offset(4.0))
            } else {
                said.color(ink.mute).strike(0, words.len(), Some(ink.mute))
            }
        };
        let to = |edit: &&Edit| {
            let words = edit.words();
            let end = words.len();
            text(words)
                .font(VALUE)
                .color(ink.red_text)
                .text_decoration(TextDecoration::underline(0..end).color(ink.red).thickness(1.4).offset(4.0))
                .truncate()
        };
        // 记忆那一行加的是新东西，没有哪个旧的要划掉。
        let adds = item == Item::Memory || item == Item::Live;
        let old = (mine.is_empty() || !adds).then(|| row().gap(6.0).items_center().min_w(0.0).children(lead).child(now(&value)));
        row()
            .key(key(item))
            .hit()
            .label(format!("{}{}{}", name(item), t!("colon"), value))
            .focusable(true)
            .focus_ring(2.0, 0.0, ink.text)
            .w_full()
            .min_h(32.0)
            .px(10.0)
            .py(5.0)
            .radius(8.0)
            .fill(if found { ink.line.alpha(0.45) } else { Color::TRANSPARENT })
            .hover_fill(ink.line.alpha(0.45))
            .opacity(if faded { 0.38 } else { 1.0 })
            .child(label)
            .child(col().grow(1.0).min_w(0.0).gap(2.0).children(old).children(mine.iter().map(to)))
    }

    fn switch(&self, item: Item, on: bool, words: &'static str, flip: fn(&mut Settings)) -> El {
        self.line(item, words.to_owned(), None).role("switch").checked(on).on_press(move |s: &mut Settings| flip(s))
    }
}

pub(super) fn view(s: &Settings, ink: &Ink) -> El {
    let rows = Row { s, ink, found: s.matching_rows() };
    let service = s.setup.service;
    let picker = |which: Blank, item: Item, now: &'static Choice| {
        rows.line(item, now.label().into(), None)
            .role("button")
            .has_popup(HasPopup::Menu)
            .expanded(s.open == Some(which))
            .on_press(move |s: &mut Settings| s.open = Some(which))
    };
    let opens = |item: Item, value: String, lead: Option<El>, open: bool| {
        rows.line(item, value, lead).role("button").has_popup(HasPopup::Dialog).expanded(open)
    };
    let model = if service.model.is_empty() { t!("settings.no_model") } else { service.model };
    let key_words = match s.link {
        Link::Good if service.is_local() => t!("rail.key.none"),
        Link::Good if service.plan => t!("rail.key.plan"),
        Link::Good => t!("rail.key.good"),
        Link::Unsaved => t!("rail.key.unsaved"),
        Link::Checking | Link::Browser => t!("rail.key.checking"),
        Link::Trouble(_) => t!("rail.key.trouble"),
        _ if s.pen.is_some() => t!("rail.key.good"),
        _ => t!("rail.key.missing"),
    };
    let live = match s.live.as_slice() {
        [] => t!("rail.live.off").to_owned(),
        [(_, one)] => one.clone(),
        [(_, one), rest @ ..] => t!("rail.live.some", app = one, count = rest.len() + 1),
    };
    let kept = s.terms.len() + s.manners.len() + s.people.len() + s.samples.len();
    let kept = if kept == 0 { t!("rail.memory.none").to_owned() } else { tn!("rail.memory.some", kept) };
    let how = [
        picker(Blank::Language, Item::Language, s.setup.language),
        picker(Blank::Audience, Item::Audience, s.setup.audience).help(t!("settings.fine.habit")),
        opens(
            Item::Wording,
            if s.wording.is_preset() { t!("rail.wording.preset") } else { t!("rail.wording.own") }.into(),
            None,
            s.editing.is_some(),
        )
        .on_press(|s: &mut Settings| s.edit_prompts()),
    ];
    let mut who = vec![
        opens(Item::Service, model.to_owned(), logo::of(service).map(|logo| logo.draw(16.0, ink.text)), s.moving)
            .on_press(|s: &mut Settings| s.ask_who()),
        opens(Item::Key, key_words.to_owned(), None, s.keying).on_press(|s: &mut Settings, tx: &mut Tx| {
            s.keying = true;
            if s.pen.is_none() {
                tx.focus("key", false);
            }
        }),
    ];
    let listener = match here::state() {
        State::Getting(percent) => t!("rail.ears.getting", percent = percent),
        _ => service.listener().map_or(t!("rail.ears.none"), |(name, _)| name).to_owned(),
    };
    who.push(opens(Item::Ears, listener, None, s.shelf == Some(Shelf::Ears)).on_press(|s: &mut Settings| s.shelf = Some(Shelf::Ears)));
    let knows = [
        opens(Item::Live, live, None, s.shelf == Some(Shelf::Live)).on_press(|s: &mut Settings| s.shelf = Some(Shelf::Live)),
        rows.switch(Item::Around, s.setup.looks, if s.setup.looks { t!("look.yes") } else { t!("look.no") }, Settings::toggle_looks),
        rows.switch(Item::Edits, s.setup.learns, if s.setup.learns { t!("learn.yes") } else { t!("learn.no") }, Settings::toggle_learns),
        opens(Item::Memory, kept, None, s.shelf == Some(Shelf::Memory)).on_press(|s: &mut Settings| s.shelf = Some(Shelf::Memory)),
    ];
    let login = if s.at_login { t!("rail.login.on") } else { t!("rail.login.off") };
    let mut here = vec![rows.switch(Item::Login, s.at_login, login, Settings::toggle_login)];
    here.extend(s.home.as_deref().map(|home| place(s, home, &rows)));
    here.push(version(s, &rows));

    let group = |lines: Vec<El>| col().w_full().children(lines);
    let rule = || el().w_full().px(10.0).py(6.0).child(el().w_full().h(1.0).fill(ink.line.alpha(0.7)));
    col()
        .key("rail")
        .w(WIDTH)
        .shrink_by(0.0)
        .child(group(how.into()))
        .child(rule())
        .child(group(who))
        .child(rule())
        .child(group(knows.into()))
        .child(rule())
        .child(group(here))
        .child(foot(s, ink))
}

/// 装在哪个盘，点一下搬到别处。
fn place(s: &Settings, home: &Path, rows: &Row) -> El {
    if s.relocating {
        return text(t!("move.doing")).font(FINE).color(rows.ink.mute).role("status").px(10.0).h(32.0);
    }
    let whole = home.display().to_string();
    let disk = match whole.as_bytes() {
        [letter, b':', ..] => t!("move.drive", letter = char::from(*letter).to_ascii_uppercase()),
        _ => t!("move.network").into(),
    };
    let above = home.parent().map(Into::into);
    rows.line(Item::Place, disk, None).role("button").help(whole).on_press(move |_: &mut Settings, tx: &mut Tx| {
        let options = FileDialogOptions { title: t!("move.title").into(), directory: above.clone(), ..Default::default() };
        tx.open_folder(options, |s: &mut Settings, picked, _| match picked {
            Ok(Some(folder)) => s.relocate(folder),
            Ok(None) => {}
            Err(e) => {
                log!("选不了文件夹：{e}");
                s.notice = Some(t!("move.no_picker").into());
            }
        });
    })
}

/// 现在是哪一版。点一下看看有没有新的。
fn version(s: &Settings, rows: &Row) -> El {
    let doing = match &s.news {
        News::Unknown => None,
        News::Checking => Some(t!("rail.version.looking").to_owned()),
        News::Latest => Some(t!("rail.version.latest").into()),
        News::Getting(_, 100) => Some(t!("rail.version.checking").into()),
        News::Getting(_, percent) => Some(format!("{percent}%")),
        News::Ready(release) => Some(t!("rail.version.ready", version = release.name())),
        News::Failed(why) => Some((*why).to_owned()),
    };
    let words = doing.map_or_else(|| brand::VERSION.to_owned(), |doing| format!("{} · {doing}", brand::VERSION));
    let asks = matches!(s.news, News::Unknown | News::Latest | News::Failed(_)) && (update::wanted() || cfg!(test));
    let line = rows.line(Item::Version, words, None);
    if asks {
        line.role("button").help(t!("update.look")).on_press(|_: &mut Settings| update::look_now())
    } else {
        // 没什么可点的时候换个名字，免得读屏和测试以为还能点。
        line.key("version").role("status")
    }
}

/// 最下面不常用的两件事。
fn foot(s: &Settings, ink: &Ink) -> El {
    // 出了问题要告诉别人时，一次拿全。
    let diagnose = small("diagnose", t!("settings.diagnose"), ink).on_press(|s: &mut Settings, tx: &mut Tx| {
        tx.copy(crate::journal::report());
        s.notice = Some(t!("settings.diagnosed").into());
    });
    #[cfg(windows)]
    let gone = s.home.is_some().then(|| small("leave", t!("settings.uninstall"), ink).on_press(|_: &mut Settings| leave::ask_apart()));
    #[cfg(not(windows))]
    let gone: Option<El> = {
        let _ = s;
        None
    };
    row().w_full().pl(4.0).pt(10.0).gap(8.0).child(diagnose).children(gone)
}

/// 大标题里的快捷键，点一下就换。
pub(super) fn keycap(s: &Settings, ink: &Ink) -> El {
    let recording = s.recording.is_some();
    let wanted = s.offered().iter().find(|edit| edit.item() == Item::Hotkey).map(Edit::words);
    let found = s.matching_rows().contains(&Item::Hotkey);
    let combo = if recording { t!("settings.recording").into() } else { wanted.clone().unwrap_or_else(|| s.setup.hotkey.to_string()) };
    let color = if wanted.is_some() { ink.red_text } else { ink.text };
    el().key("hotkey")
        .hit()
        .role("button")
        .label(t!("settings.hotkey"))
        .focusable(true)
        .focus_ring(2.0, 2.0, ink.text)
        .px(10.0)
        .ml(6.0)
        .mr(1.0)
        .radius(8.0)
        .fill(if found { ink.line } else { ink.paper })
        .hover_fill(ink.line.alpha(0.45))
        .border(if recording { 2.0 } else { 1.0 }, if wanted.is_some() { ink.red } else { ink.text })
        .on_press(|s: &mut Settings, tx: &mut Tx| {
            s.record(true);
            tx.focus("hotkey", false);
        })
        .on_key_preview(|s: &mut Settings, event: &KeyEvent, tx: &mut Tx| tx.key_repeat() && s.recording.is_some() || s.pressed(event))
        .on_focus_lost(|s: &mut Settings, _: &mut Tx| s.record(false))
        .child(text(combo).font(TextStyle { size: 18.0, line_height: 30.0, ..KEYCAP }).color(color))
}
