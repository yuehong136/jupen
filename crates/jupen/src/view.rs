//! 纸条和墨条长什么样。尺寸和颜色照 UI 稿。

use std::path::Path;

use rune::{
    Color, Cx, El, Family, Icon, InlineAlign, InlineBox, Key, KeyEvent, ScrollSpec, Span, SystemMaterial, TextDecoration, TextStyle, Tx,
    col, el, icon, row, text, text_input,
};

use crate::frame::{BAR, EDGE, GAP, PAD_BOTTOM, PAD_X};
use crate::setup;
use crate::slip::{Aside, Guess, Old, Phase, Press, Question, Slip};

mod sheet;

/// 空白纸条拿着键盘焦点，按键由它自己转交。打字时的 Enter 归输入框管，见 `on_submit`。
pub fn key(slip: &mut Slip, event: &KeyEvent, _: &mut Tx) -> bool {
    let press = match &event.key {
        Key::Enter if slip.phase != Phase::Composing && event.mods.shift => Press::Refine,
        Key::Enter if slip.phase != Phase::Composing => Press::Enter,
        Key::Escape => Press::Escape,
        Key::Tab if !slip.reading || slip.mixed() => Press::Reader,
        Key::Text(text) => match text.parse::<usize>() {
            Ok(0) if slip.offering() => Press::Keep,
            Ok(n) if (1..=slip.digits()).contains(&n) => Press::Guess(n - 1),
            _ => return false,
        },
        _ => return false,
    };
    (slip.act)(press);
    true
}

/// 朱红只用在一处：AI 替用户做的判断。别的地方只用墨色和冷灰。
pub struct Ink {
    pub text: Color,
    pub mute: Color,
    pub draft: Color,
    /// 纸条的底色。
    pub paper: Color,
    /// 纸条后面的桌面，只有设置窗口有。
    pub desk: Color,
    pub line: Color,
    pub red: Color,
    pub red_text: Color,
    pub select: Color,
}

/// 照系统的深浅来。用户开了高对比度，就用系统给的颜色，或者把灰的加深。
pub fn ink_of<S: 'static>(cx: &Cx<S>) -> Ink {
    let dark = cx.system_dark();
    if let Some(theirs) = cx.system_contrast() {
        return Ink {
            text: theirs.text,
            mute: theirs.text,
            draft: theirs.text,
            paper: theirs.window,
            desk: theirs.window,
            line: theirs.text,
            red: theirs.link,
            red_text: theirs.link,
            select: theirs.highlight.alpha(0.4),
        };
    }
    let ink = ink(dark);
    if !cx.system_increased_contrast() {
        return ink;
    }
    let of = |light: u32, night: u32| Color::srgb(if dark { night } else { light });
    Ink {
        mute: of(0x353F45, 0xD5DDE1),
        draft: of(0x353F45, 0xD5DDE1),
        line: of(0x5A666D, 0xA3B0B7),
        red_text: of(0x8A1C0E, 0xFFBDB1),
        ..ink
    }
}

pub fn ink(dark: bool) -> Ink {
    let of = |light: u32, night: u32| Color::srgb(if dark { night } else { light });
    Ink {
        text: of(0x14191C, 0xEEF2F4),
        mute: of(0x5A666D, 0xA3B0B7),
        draft: of(0x66727A, 0x98A5AC),
        paper: of(0xFFFFFF, 0x232B30),
        desk: of(0xF4F7F8, 0x171D20),
        line: of(0xC3CDD2, 0x445057),
        red: of(0xC2321E, 0xFF7A63),
        red_text: of(0xB02A18, 0xFF9A88),
        select: of(0xC9DDF2, 0x2C4A68),
    }
}

pub static NIB: Icon = Icon {
    name: "nib",
    view: 24.0,
    body: r#"<path d="M2.5 21.5C4 15.5 7 10 11.5 6.2 15.2 3 19.4 2 21.2 3.4 22.8 4.8 21.6 9 18.4 12.6 14.6 17 8.6 20.2 2.5 21.5Z" fill="currentColor"/>"#,
};

pub const SMALL: TextStyle = TextStyle { line_height: 24.0, ..TextStyle::new(14.0, 400.0) };
/// 行高留得大，朱批出现时字不用挪位置。
const LARGE: TextStyle = TextStyle { line_height: 58.0, tracking: -0.21, ..TextStyle::new(21.0, 500.0) };
/// 对方的话讲成中文，是拿来读的，可能很长。
const READING: TextStyle = TextStyle { line_height: 40.0, ..TextStyle::new(18.0, 400.0) };
/// 边打边译的英文挨着正在打的字，小一号，不抢眼。
const ALONG: TextStyle = TextStyle { line_height: 44.0, ..TextStyle::new(17.0, 500.0) };
pub const BRUSH: TextStyle = TextStyle { family: Family::Named(KAI), line_height: 19.0, ..TextStyle::new(17.0, 400.0) };
/// Mac 上的楷体是要另外下载的：一提它的名字，系统就弹窗问要不要下载，程序也停在那里等。所以只用自己带的。
const KAI: &str = if cfg!(target_os = "macos") { "Jupen Kai" } else { "KaiTi, Jupen Kai" };
const TYPING: TextStyle = TextStyle { line_height: 32.0, ..TextStyle::new(20.0, 400.0) };
const TINY: TextStyle = TextStyle::new(13.0, 400.0);
pub const KEYCAP: TextStyle = TextStyle { family: Family::SystemMono, ..TextStyle::new(12.0, 400.0) };

/// 朱批挂在词前面一个没有宽度的空位上。空位不能高过行高里基线以上的部分，否则会把行撑开。
const SLOT: InlineBox = InlineBox::new(0.0, 24.0).align(InlineAlign::Baseline);
/// 朱批的底边离词的顶边这么近。
const NOTE_RISE: f32 = 16.0;

pub fn view(s: &Slip, cx: &mut Cx<Slip>) -> El {
    let ink = ink_of(cx);
    // 用户点到别处去了，就收起来。拿到焦点以前不算。
    let left = platform::keys::only_to_focus() && s.focused.replace(cx.window_focused()) && !cx.window_focused();
    if left && !matches!(s.phase, Phase::Hidden | Phase::Writing) {
        (s.act)(Press::Leave);
    }
    let page = col().w_full().h_full().padding(EDGE).gap(GAP).items_start();
    let page = if s.frame.grow_up { page.justify_end() } else { page };
    // 不然 Tab 会先被输入框和按钮拿去换焦点。
    let page = page.on_key_preview(|s: &mut Slip, event: &KeyEvent, tx: &mut Tx| event.key == Key::Tab && key(s, event, tx));
    if s.live && s.paper() {
        return page.child(strip(s, &ink));
    }
    // 桌面把它放在正中间，不贴着原文，那就做成一张对照着看的纸。
    if s.centered && s.paper() {
        return page.child(sheet::view(s, &ink, cx.accent()));
    }
    page.children(s.paper().then(|| paper(s, &ink))).children((s.phase != Phase::Hidden).then(|| bar(s)))
}

/// 边打边译的一条：英文，和“换成英文”。别的都不放，用户还在打字。
fn strip(s: &Slip, ink: &Ink) -> El {
    /// 字上面留给朱批的地方。笔尖和按钮跟着往下让，好和字对齐。
    const HEAD: f32 = 12.0;
    let doubt = !s.guesses.is_empty() || s.question.is_some();
    let nib = icon(&NIB, 18.0).color(if doubt { ink.red } else { ink.mute });
    let take = |label: &'static str| {
        row()
            .key("take")
            .hit()
            .role("button")
            .label(label)
            .shrink_by(0.0)
            .h(36.0)
            .px(14.0)
            .gap(6.0)
            .items_center()
            .radius(18.0)
            .fill(ink.text)
            .hover_fill(ink.text.alpha(0.86))
            .on_press(|s: &mut Slip| (s.act)(Press::Enter))
            .child(text(label).font(TextStyle::new(14.0, 500.0)).color(ink.paper))
            .child(text("Tab").font(KEYCAP).color(ink.paper.alpha(0.72)))
    };
    // 整句拿不准时，一个词换不过来，请用户细看。
    let ask = s.question.as_ref().map(|asked| {
        let words = t!("slip.ask_more", ask = asked.ask, what = asked.answers[0].0, key = setup::now().hotkey);
        text(words).key("ask").font(TextStyle { line_height: SMALL.line_height, ..BRUSH }).color(ink.red_text).w_full().wrap().pb(8.0)
    });
    let english = col()
        .key("written")
        .grow(1.0)
        .min_w(0.0)
        .max_h((s.frame.height - 2.0 * EDGE - 8.0).max(ALONG.line_height))
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(12.0)
        // 第一行的朱批写在行的上方，留出地方，不然会被切掉。
        .pt(HEAD)
        .child(written(s, ink, |s: &mut Slip, press| (s.act)(press)))
        .children(ask);
    row()
        .key("paper")
        .hit()
        .w_full()
        .pl(16.0)
        .pr(6.0)
        .pb(2.0)
        .gap(12.0)
        .items_center()
        .radius(10.0)
        .fill(ink.paper)
        .border(1.0, ink.line)
        .shadow(6.0, 18.0, Color::BLACK.alpha(0.14))
        .child(nib.mt(HEAD))
        .child(english)
        .children(s.enter_label().map(|label| take(label).mt(HEAD)))
}

fn paper(s: &Slip, ink: &Ink) -> El {
    let page = col()
        .key("paper")
        .hit()
        .w_full()
        .pt(if s.reading { 0.0 } else { 12.0 })
        .pb(PAD_BOTTOM)
        .radius(10.0)
        .fill(ink.paper)
        .border(1.0, ink.line)
        .shadow(8.0, 24.0, Color::BLACK.alpha(0.16));
    if s.phase == Phase::Composing {
        if let Some(ear) = &s.ear {
            let words = format!("{}{}", s.typing.text.trim(), ear.words);
            let waiting = words.is_empty();
            return page.px(PAD_X).child(
                text(if waiting { t!("slip.go_ahead") } else { words.as_str() })
                    .key("hearing")
                    .font(TYPING)
                    .color(if waiting { ink.mute } else { ink.text })
                    .w_full()
                    .min_h(32.0)
                    .wrap(),
            );
        }
        // 整行都是用户的字。说给谁听写在下面的墨条上，字再长也碰不到。
        return page.px(PAD_X).child(line(s, ink));
    }
    // 对方的原文没有盖住，不用再抄一遍。
    let source = (!s.reading).then(|| {
        row()
            .w_full()
            .px(PAD_X)
            .gap(12.0)
            .items_start()
            .child(
                // 要问的话就写在原文这一行上，原文先让开，高矮不变。
                el().grow(1.0)
                    .min_w(0.0)
                    // 原文只留一行，长了末尾省略，不会压到右边的说给谁听。
                    .child(
                        text(s.source.as_str())
                            .key("source")
                            .w_full()
                            .font(SMALL)
                            .color(if s.question.is_some() { Color::TRANSPARENT } else { ink.mute })
                            .truncate(),
                    )
                    .children(s.question.as_ref().map(|asked| question(asked, ink))),
            )
            .children(s.question.is_none().then(|| reader(s, SMALL.line_height, [ink.text, ink.mute, ink.red_text], ink.line.alpha(0.45))))
    });
    let around = 2.0 * EDGE + BAR + GAP + PAD_BOTTOM + if s.reading { 0.0 } else { 12.0 + SMALL.line_height };
    page.children(source).child(
        col()
            .key("written")
            .w_full()
            .max_h((s.frame.height - around).max(2.0 * LARGE.line_height))
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(16.0)
            // 第一行的朱批写在行的上方，留出地方，不然会被切掉。
            .pt(if s.reading { 16.0 } else { 4.0 })
            .px(PAD_X)
            .child(written(s, ink, |s: &mut Slip, press| (s.act)(press)))
            .children((!s.reading).then(|| back(s, ink))),
    )
}

/// 打字的那一行。
fn line(s: &Slip, ink: &Ink) -> El {
    text_input(&s.typing, TYPING)
        .key("typing")
        .w_full()
        .wrap()
        .min_h(32.0)
        .max_h(256.0)
        .color(ink.text)
        .caret(ink.text, ink.select)
        .placeholder(s.invitation(), ink.mute)
        .label(t!("slip.typing"))
        .on_edit(|s: &mut Slip| &mut s.typing)
        .on_submit(|s: &mut Slip, _| (s.act)(Press::Enter))
        // 和终端、聊天软件一样：空着时按 ↑ 是上一句。纸上有字时，↑ 是移光标。
        .on_key_preview(|s: &mut Slip, event, _| {
            let recalls = event.key == Key::Up && s.recalls().is_some();
            if recalls {
                (s.act)(Press::Recall);
            }
            recalls
        })
}

/// 朱批问的一句，和几个答案。按数字或点一下。
fn question(asked: &Question, ink: &Ink) -> El {
    let brush = |words: &str| text(words).font(TextStyle { line_height: SMALL.line_height, ..BRUSH }).color(ink.red_text);
    let answer = |(number, (said, _)): (usize, &(String, String))| {
        row()
            .key(format!("answer-{number}"))
            .hit()
            .role("button")
            .label(said.as_str())
            .gap(3.0)
            .items_center()
            .on_press(move |s: &mut Slip| (s.act)(Press::Guess(number)))
            .child(text((number + 1).to_string()).font(KEYCAP).color(ink.red_text))
            .child(brush(said))
    };
    row()
        .key("question")
        .gap(14.0)
        .items_center()
        .pin(Some(0.0), Some(0.0), None, None)
        .child(brush(&asked.ask))
        .children(asked.answers.iter().enumerate().map(answer))
}

/// 墨条上的朱色，比纸上的亮一些才看得清。
pub const RED_ON_INK: u32 = 0xFF7A63;

/// 说给谁听。点一下或按 Tab 换下一个。名字下面画墨线是用户定的，画朱线是朱批从话里猜的。
fn reader(s: &Slip, height: f32, [strong, quiet, red]: [Color; 3], over: Color) -> El {
    let (name, guessed) = (s.reader.label(), s.reader.guessed);
    let line = if guessed { red } else { strong };
    row()
        .key("reader")
        .hit()
        .role("button")
        .label(if guessed { t!("slip.reader_guess", name = name) } else { t!("slip.reader_label", name = name) })
        .shrink_by(0.0)
        .h(height)
        .px(6.0)
        .gap(5.0)
        .items_center()
        .radius(6.0)
        .hover_fill(over)
        .on_press(|s: &mut Slip| (s.act)(Press::Reader))
        .child(text(t!("slip.for")).font(TINY).color(quiet))
        .child(
            text(name)
                .font(TINY)
                .color(line)
                .text_decoration(TextDecoration::underline(0..name.len()).color(line).thickness(1.2).offset(4.0)),
        )
        .child(text("Tab").font(TextStyle::new(11.0, 400.0)).color(quiet))
}

/// 对方会读到什么。没来时按原文的长短先占好地方，来了不会把字顶开。
fn back(s: &Slip, ink: &Ink) -> El {
    let lead = t!("slip.lead");
    let line = |words: &str| text(format!("{lead}{words}")).font(SMALL).w_full().wrap();
    let mut said = s.back.clone();
    if let Some(drift) = &s.drift {
        // 像改作文：走样的画线，后面写上用户本来说的。
        let number = s.mending().map_or(String::new(), |at| format!("{} ", at + 1));
        said.push_str(&format!("  {number}{}", t!("slip.meant", what = drift.meant)));
    }
    let longer = if said.chars().count() > s.source.chars().count() { &said } else { &s.source };
    let shown = (!s.back.is_empty()).then(|| {
        let mut spans = vec![Span::new(0, lead.len()).color(ink.mute)];
        let mut words = line(&said).key("back").color(ink.text);
        if let Some(drift) = &s.drift {
            let (start, end) = (lead.len() + drift.range.start, lead.len() + drift.range.end);
            spans.push(Span::new(lead.len() + s.back.len(), lead.len() + said.len()).color(ink.red_text));
            words = words.text_decoration(TextDecoration::underline(start..end).wavy().color(ink.red).thickness(1.4).offset(3.0));
        }
        if let (Some(at), Some(drift)) = (s.mending(), &s.drift) {
            words = words
                .hit()
                .role("button")
                .label(t!("slip.mend", heard = &s.back[drift.range.clone()], meant = drift.meant))
                .on_press(move |s: &mut Slip| (s.act)(Press::Guess(at)));
        }
        words.spans(spans).pin(Some(0.0), Some(0.0), Some(0.0), None)
    });
    el().w_full().mt(8.0).child(line(longer).color(Color::TRANSPARENT).a11y_hidden()).children(shown)
}

fn face(s: &Slip) -> TextStyle {
    match s {
        Slip { centered: true, reading: false, .. } => sheet::ENGLISH,
        Slip { reading: true, .. } => READING,
        Slip { live: true, .. } => ALONG,
        _ => LARGE,
    }
}

/// 英文和上面的朱批。`press`：点了朱批以后告诉谁。
pub fn written<S: 'static>(s: &Slip, ink: &Ink, press: fn(&mut S, Press)) -> El {
    let settled = matches!(s.phase, Phase::Marking | Phase::Ready | Phase::Revising | Phase::Writing) && !s.english.is_empty();
    if !settled {
        // 还没出字时也占着一行，免得纸条忽高忽低。
        return text(s.draft.as_str()).key("draft").font(face(s)).color(ink.draft).w_full().min_h(face(s).line_height).wrap();
    }
    // 同一段话叠两层：下层是没改的词，上层只有刚换上的词，淡入。
    let clear = |ranges: &mut dyn Iterator<Item = (usize, usize)>| -> Vec<Span> {
        ranges.filter(|(start, end)| start < end).map(|(start, end)| Span::new(start, end).color(Color::TRANSPARENT)).collect()
    };
    let kept = clear(&mut s.fresh.iter().map(|r| (r.start, r.end)));
    let starts = std::iter::once(0).chain(s.fresh.iter().map(|r| r.end));
    let ends = s.fresh.iter().map(|r| r.start).chain(std::iter::once(s.english.len()));
    let rest = clear(&mut starts.zip(ends));

    let mut base = layer(s, ink).spans(kept);
    // 照用户记住的译法写的，画墨线：这是用户定的，不是猜的。
    for range in s.yours() {
        base = base.text_decoration(TextDecoration::underline(range).color(ink.text).thickness(1.2).offset(4.0));
    }
    for (number, guess) in s.guesses.iter().enumerate() {
        base =
            base.text_decoration(TextDecoration::underline(guess.range.clone()).wavy().color(ink.red).thickness(1.6).offset(4.0)).inline(
                guess.range.start,
                SLOT,
                match s {
                    Slip { reading: true, .. } => aside(number, guess, ink),
                    _ => note(number, guess, ink, !s.live, press),
                },
            );
    }
    let mut top = layer(s, ink).spans(rest);
    for guess in &s.guesses {
        // 两层的断行要一模一样，所以上层也放同样大小的空位。
        top = top.inline(guess.range.start, SLOT, el());
    }
    el().w_full().child(base).child(top.key(format!("fresh-{}", s.edition)).pin(Some(0.0), Some(0.0), Some(0.0), None))
}

fn layer(s: &Slip, ink: &Ink) -> El {
    text(s.english.as_str()).font(face(s)).color(ink.text).w_full().min_h(face(s).line_height).wrap()
}

/// 写在词上方的一条朱批。`keyed`：按数字键也能换，把数字写上。
fn note<S: 'static>(number: usize, guess: &Guess, ink: &Ink, keyed: bool, press: fn(&mut S, Press)) -> El {
    el().child(
        row()
            .key(format!("note-{number}"))
            .hit()
            .gap(3.0)
            .items_center()
            .pin(Some(0.0), Some(-NOTE_RISE), None, None)
            .label(t!("slip.note", n = number + 1, said = guess.source, means = guess.readings[guess.picked].0))
            .on_press(move |s: &mut S| press(s, Press::Guess(number)))
            .children(keyed.then(|| text((number + 1).to_string()).font(KEYCAP).color(ink.red_text)))
            .child(text(guess.readings[guess.picked].0.as_str()).font(BRUSH).color(ink.red_text)),
    )
}

/// 批在对方话上的一条：只说明，没有别的理解可换。
fn aside(number: usize, guess: &Guess, ink: &Ink) -> El {
    el().child(text(guess.readings[guess.picked].0.as_str()).key(format!("note-{number}")).font(BRUSH).color(ink.red_text).pin(
        Some(0.0),
        Some(-NOTE_RISE),
        None,
        None,
    ))
}

/// 除了写入和取消，这会儿还能做的一件事。
fn more(s: &Slip) -> Option<(&'static str, &'static str, Press)> {
    let refine = matches!(s.phase, Phase::Marking | Phase::Ready)
        && !s.reading
        && s.ear.is_none()
        && s.question.is_none()
        && setup::refines()
        && matches!(s.aside, None | Some(Aside::Checked(_)));
    if let Some(old) = s.recalls() {
        let label = if old == Old::Suggested { t!("slip.use_suggested") } else { t!("slip.recall") };
        Some((label, "↑", Press::Recall))
    } else if s.offering() {
        Some((t!("slip.keep"), "0", Press::Keep))
    } else if s.mixed() {
        Some((t!("slip.write_instead"), "Tab", Press::Reader))
    } else if refine {
        Some((if s.other.is_some() { t!("slip.put_back") } else { t!("slip.refine") }, "⇧Enter", Press::Refine))
    } else {
        None
    }
}

/// 几个系统上常见的中文黑体，谁在就用谁。
const SANS_HAN: &str = if cfg!(target_os = "macos") {
    "PingFang SC"
} else {
    "Microsoft YaHei UI, Noto Sans CJK SC, Noto Sans SC, Source Han Sans SC, WenQuanYi Micro Hei, WenQuanYi Zen Hei, Droid Sans Fallback"
};

/// 系统里没有楷体时，用自己带的。朱批要一眼看出是手写的批注，不能变成黑体。
pub fn bring_brush<S>(tx: &mut Tx, _: &mut S) {
    let there = cfg!(windows) && std::env::var_os("WINDIR").is_some_and(|windows| Path::new(&windows).join("Fonts/simkai.ttf").exists());
    if !there {
        tx.add_static_font(include_bytes!("../assets/kai/jupen-kai.ttf"));
        // 自己带的字体会排在系统字体前面。不说清楚的话，界面上的中文也全成了楷体，红批就认不出来了。
        tx.set_script_fallback(*b"Hani", Some(SANS_HAN));
    }
}

fn bar(s: &Slip) -> El {
    let faint = Color::srgb(0xA3B0B7);
    let nib = match s.phase {
        Phase::Marking | Phase::Ready
            if !s.guesses.is_empty() || s.question.is_some() || s.drift.is_some() || s.phase == Phase::Marking =>
        {
            Color::srgb(RED_ON_INK)
        }
        _ => Color::WHITE,
    };
    let act = |label: &'static str, key, press: Press, strong| button(label, key, strong).on_press(move |s: &mut Slip| (s.act)(press));
    let lead = match &s.ear {
        Some(ear) if !ear.ended => wave(ear.levels, Color::WHITE),
        _ => icon(&NIB, 20.0).color(nib),
    };
    let status = bar_text(s.status()).role("status").px(8.0).min_w(0.0).shrink_by(1.0);
    // 没办成的事要说全，一行放不下就折行，不能省略成半句。
    let whole =
        matches!(s.phase, Phase::Told { .. }) || matches!(s.aside, Some(Aside::Trouble(_) | Aside::Locked { .. } | Aside::Unfit(_)));
    let mut status = if whole { status.wrap().py(6.0) } else { status.truncate() };
    // 这两句里有用户自己的词，可能很长，不能把“写入”挤出去。
    if matches!(s.aside, Some(Aside::Offer(_) | Aside::Learned(_))) {
        status = status.truncate().max_w(256.0);
    }
    let words = !s.status().is_empty();
    let mut bar = ink_bar(lead).children(words.then_some(status));
    if s.phase == Phase::Composing && s.aside.is_none() {
        bar = bar.child(reader(s, 32.0, [Color::WHITE, faint, Color::srgb(RED_ON_INK)], Color::srgb(0x2A3338)));
    }
    if let Some((label, address)) = match &s.aside {
        Some(Aside::Trouble(why)) => why.remedy(setup::now().service),
        _ => None,
    } {
        bar = bar.child(button(label, "", false).role("link").on_press(move |_: &mut Slip, tx: &mut Tx| go(address, tx)));
    }
    bar = bar.children(s.fix().map(|label| act(label, "", Press::Fix, false)));
    let refine = matches!(more(s), Some((.., Press::Refine)));
    if let Some((label, key, press)) = more(s) {
        bar = bar.child(act(label, key, press, false));
    } else if s.demo && s.paper() && s.aside.is_none() {
        bar = bar.child(text(t!("slip.demo")).font(TextStyle::new(12.0, 400.0)).color(faint).pr(8.0));
    }
    match &s.phase {
        Phase::Told { good: true, .. } => bar.child(el().w(8.0)),
        Phase::Told { .. } => bar.child(act(t!("slip.got_it"), "", Press::Escape, true)),
        Phase::Writing => bar.child(el().w(8.0)),
        // 正在问要不要记住时，把“停”的位置让给它，Esc 照样管用。
        _ => bar
            .children((!s.offering()).then(|| match (refine || s.fix().is_some(), s.reading && s.phase == Phase::Ready) {
                // 多一个按钮时地方紧，只留按键。
                (true, _) => act("", "Esc", Press::Escape, false).label(t!("key.stop")),
                (_, true) => act(t!("slip.fold"), "Esc", Press::Escape, false),
                _ => act(t!("key.stop"), "Esc", Press::Escape, false),
            }))
            .children(s.enter_label().map(|label| act(label, "Enter", Press::Enter, true))),
    }
}

/// 墨条：整个软件里唯一的操作台，纸条下面和设置窗口里是同一条。
pub fn ink_bar(lead: El) -> El {
    // 苹果的规矩：玻璃只给控件，内容不透明。玻璃会顶掉墨条自己的底色，而它在浅色桌面上是浅的，所以里面再铺一层墨，白字才看得清。
    // 没有玻璃时（比如用户开了“减少透明度”）用回墨条自己的底色。
    let glass = cfg!(target_os = "macos");
    let tint = || el().absolute(0.0, 0.0).w_full().h_full().radius(BAR / 2.0).fill(Color::srgb(0x14191C).alpha(0.78));
    let bar = row()
        .key("bar")
        .hit()
        // 有的语言话长：先省略，说结果的那句折成两行，按钮不能被挤出去。
        .min_h(BAR)
        .max_w_full()
        .pl(16.0)
        .pr(4.0)
        .gap(4.0)
        .items_center()
        .radius(BAR / 2.0)
        .fill(Color::srgb(0x14191C))
        .border(1.0, Color::srgb(0x445057))
        .shadow(8.0, 20.0, Color::BLACK.alpha(0.28))
        .children(glass.then(tint))
        .child(lead);
    if glass { bar.system_material(SystemMaterial::Glass) } else { bar }
}

/// 打开网页，或者系统设置里的某一页。
pub fn go(address: &'static str, tx: &mut Tx) {
    if address.starts_with("https:") {
        let _ = tx.open_url(address);
    } else {
        // 系统设置里的某一页，界面框架只肯打开网页。
        let _ = std::process::Command::new(if cfg!(windows) { "explorer" } else { "open" }).arg(address).spawn();
    }
}

/// 说话时的波形，占的地方和笔尖一样大。高低跟着声音走，不是装饰动画。
fn wave(levels: [f32; 5], ink: Color) -> El {
    row().w(20.0).h(20.0).gap(2.0).items_center().children(levels.map(|level| el().w(2.4).h(4.0 + 16.0 * level).radius(1.2).fill(ink)))
}

pub fn bar_text(words: impl Into<String>) -> El {
    text(words.into()).font(TextStyle::new(14.0, 400.0)).color(Color::WHITE)
}

/// 墨条上的按钮。`strong` 是主要的那个，白底黑字。
pub fn button(label: &'static str, key: &'static str, strong: bool) -> El {
    button_with(None, label, key, strong)
}

/// `lead` 画在字的前面，比如一家的标志。
pub fn button_with(lead: Option<El>, label: &'static str, key: &'static str, strong: bool) -> El {
    let (ground, over, ink, hint) = if strong {
        (Color::WHITE, 0xE4EAED, Color::srgb(0x14191C), Color::srgb(0x5A666D))
    } else {
        (Color::TRANSPARENT, 0x2A3338, Color::srgb(0xEEF2F4), Color::srgb(0xA3B0B7))
    };
    row()
        .key(label)
        .hit()
        .role("button")
        .label(label)
        .focusable(true)
        .focus_ring(2.0, -4.0, hint)
        .shrink_by(0.0)
        .h(44.0)
        .px(if strong { 18.0 } else { 14.0 })
        .gap(6.0)
        .items_center()
        .radius(22.0)
        .fill(ground)
        .hover_fill(Color::srgb(over))
        .children(lead)
        .children((!label.is_empty()).then(|| text(label).font(TextStyle::new(14.0, if strong { 500.0 } else { 400.0 })).color(ink)))
        .children((!key.is_empty()).then(|| text(key).font(KEYCAP).color(hint)))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rune::{Env, Ime, Mods, Runtime};

    use super::*;
    use crate::pen::{DEMO_DRAFT, DEMO_FINAL, DEMO_SOURCE, DEMO_UNCLEAR, demo_back, demo_guesses, demo_question};
    use crate::slip::Step;

    /// 一张画在内存里的纸条，和它听到的按键。
    fn open(begin: impl FnOnce(&mut Slip)) -> (Runtime<Slip>, Rc<RefCell<Vec<Press>>>) {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut slip = Slip::new(false, true, crate::slip::Kept::default(), {
            let heard = heard.clone();
            move |press| heard.borrow_mut().push(press)
        });
        // 不管测试跑在什么桌面上，都画盖在原文上的那一种。
        slip.centered = false;
        slip.frame.grow_up = true;
        begin(&mut slip);
        let mut runtime = Runtime::new(slip, view, (576.0, 420.0), Env { system_dark: false, scale: 2.0 });
        runtime.on_key = Some(key);
        runtime.frame(0.0);
        (runtime, heard)
    }

    #[test]
    fn marks_never_move_the_text() {
        let (mut runtime, _) = open(|s| {
            s.begin(DEMO_SOURCE.into());
            s.take(Step::Draft(DEMO_DRAFT.into()));
            s.take(Step::DraftDone);
            s.take(Step::Final(DEMO_FINAL.into()));
        });
        runtime.frame(2.0);
        let before = runtime.find("paper").unwrap();
        runtime.state.take(Step::Guesses(demo_guesses()));
        runtime.state.take(demo_back(DEMO_FINAL));
        runtime.invalidate();
        runtime.frame(2.1);
        runtime.frame(4.0);
        assert!(runtime.find("note-1").is_some(), "朱批没画出来");
        assert!(runtime.find("back").is_some(), "回读没画出来");
        assert_eq!(runtime.find("paper").unwrap(), before);
    }

    #[test]
    fn following_along_is_one_line_that_a_press_accepts() {
        let (mut runtime, heard) = open(|s| {
            s.follow(DEMO_SOURCE.into());
            s.take(Step::Draft("Let's hold off".into()));
        });
        runtime.frame(2.0);
        assert!(runtime.find("bar").is_none() && runtime.find("source").is_none(), "只有一条");
        let (x, y) = runtime.find("take").expect("没有“换成英文”");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.state.take(Step::DraftDone);
        runtime.state.take(Step::Final(DEMO_FINAL.into()));
        runtime.invalidate();
        runtime.frame(2.1);
        runtime.frame(4.0);
        let before = runtime.find("paper").unwrap();
        runtime.state.take(Step::Guesses(demo_guesses()));
        runtime.invalidate();
        runtime.frame(4.1);
        runtime.frame(6.0);
        assert_eq!(runtime.find("paper").unwrap(), before, "朱批来了字不动");
        assert!(runtime.find("note-0").is_some());
        assert_eq!(*heard.borrow(), [Press::Enter]);
    }

    #[test]
    fn a_question_takes_the_source_line_and_moves_nothing() {
        let (mut runtime, heard) = open(|s| {
            s.begin(DEMO_UNCLEAR.into());
            s.take(Step::Final(demo_question().answers[0].1.clone()));
        });
        runtime.frame(2.0);
        let before = runtime.find("paper").unwrap();
        runtime.state.take(Step::Ask(demo_question()));
        runtime.invalidate();
        runtime.frame(2.1);
        runtime.frame(4.0);
        assert_eq!(runtime.find("paper").unwrap(), before);
        let (x, y) = runtime.find("answer-1").expect("答案没画出来");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(4.1);
        assert_eq!(*heard.borrow(), [Press::Guess(1)]);
    }

    #[test]
    fn notes_on_their_words_never_move_the_text_and_long_ones_stay_inside() {
        use crate::pen::{DEMO_READ, DEMO_THEIRS, demo_subtext};
        let (mut runtime, _) = open(|s| {
            s.read(DEMO_THEIRS.into());
            s.take(Step::Final(DEMO_READ.into()));
        });
        runtime.frame(2.0);
        let before = runtime.find("paper").unwrap();
        runtime.state.take(Step::Guesses(demo_subtext()));
        runtime.invalidate();
        runtime.frame(2.1);
        runtime.frame(4.0);
        assert!(runtime.find("note-0").is_some(), "朱批没画出来");
        assert_eq!(runtime.find("paper").unwrap(), before);

        let (mut runtime, _) = open(|s| {
            s.frame.height = 420.0;
            s.read(DEMO_THEIRS.into());
            s.take(Step::Final(DEMO_READ.repeat(40)));
        });
        runtime.frame(2.0);
        let (_, middle) = runtime.find("paper").unwrap();
        assert!((EDGE..420.0 - EDGE).contains(&middle), "长文把纸条撑出了窗口：{middle}");
    }

    /// Wayland 上居中的那张纸：原文和英文都在，猜过的词按得到，写入只有一个按钮。
    #[test]
    fn the_centered_sheet_shows_both_languages_and_works_by_mouse() {
        let (mut runtime, heard) = open(|s| {
            s.centered = true;
            s.begin(DEMO_SOURCE.into());
            s.take(Step::Final(DEMO_FINAL.into()));
            s.take(Step::Guesses(demo_guesses()));
        });
        runtime.frame(2.0);
        let (source, note) = (runtime.find("source").expect("没有原文"), runtime.find("note-0").expect("没有朱批"));
        assert!(source.1 < note.1, "原文在上，英文和朱批在下：{source:?} {note:?}");
        let write = runtime.state.enter_label().unwrap();
        let (x, y) = runtime.find(write).expect("没有写入按钮");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(2.1);
        assert_eq!(*heard.borrow(), [Press::Enter]);
    }

    #[test]
    fn tab_and_a_press_both_switch_the_reader() {
        let tab = || KeyEvent { key: Key::Tab, mods: Mods::default() };
        let (mut runtime, heard) = open(Slip::compose);
        runtime.key(tab());
        runtime.frame(0.1);
        assert_eq!(*heard.borrow(), [Press::Reader], "打字时 Tab 只换说话对象");
        let (x, y) = runtime.find("reader").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.2);
        assert_eq!(*heard.borrow(), [Press::Reader, Press::Reader]);
    }

    #[test]
    fn up_brings_back_the_last_words_only_while_the_paper_is_blank() {
        let up = || KeyEvent { key: Key::Up, mods: Mods::default() };
        let (mut runtime, heard) = open(Slip::compose);
        runtime.key(up());
        runtime.frame(0.1);
        assert!(runtime.find(t!("slip.recall")).is_none() && heard.borrow().is_empty(), "没有上一句，就不提");
        runtime.state.typing.text = "尾款这两天安排一下".into();
        runtime.state.leave();
        runtime.state.compose();
        runtime.invalidate();
        runtime.frame(0.2);
        assert!(runtime.find(t!("slip.recall")).is_some());
        runtime.key(up());
        runtime.frame(0.3);
        assert_eq!(*heard.borrow(), [Press::Recall]);
        runtime.ime(Ime::Commit("合同".into()));
        runtime.frame(0.4);
        runtime.key(up());
        runtime.frame(0.5);
        assert_eq!(runtime.state.typing.text, "合同");
        assert_eq!(*heard.borrow(), [Press::Recall], "打了字，↑ 照样移光标");
        assert!(runtime.find(t!("slip.recall")).is_none(), "也不再提");
    }

    #[test]
    fn long_typing_wraps_and_never_meets_the_reader() {
        let (mut runtime, _) = open(Slip::compose);
        runtime.frame(1.0);
        let one = runtime.find("typing").unwrap();
        runtime.ime(Ime::Commit("尾款麻烦这两天安排一下，我们这边好排发货，顺便把上次说的合同扫描件也发我一份，周五前要归档".into()));
        for i in 0..8 {
            runtime.frame(1.1 + f64::from(i) * 0.2);
        }
        let (two, reader, bar) = (runtime.find("typing").unwrap(), runtime.find("reader").unwrap(), runtime.find("bar").unwrap());
        assert!(two.1 < one.1 - 10.0, "长了要换行，纸条往上长：{one:?} {two:?}");
        assert!((reader.1 - bar.1).abs() < 1.0, "说给谁听在墨条上：{reader:?} {bar:?}");
    }

    #[test]
    fn pressing_a_note_asks_for_another_reading() {
        let (mut runtime, heard) = open(|s| {
            s.begin(DEMO_SOURCE.into());
            s.take(Step::Draft(DEMO_DRAFT.into()));
            s.take(Step::Final(DEMO_FINAL.into()));
            s.take(Step::Guesses(demo_guesses()));
        });
        let (x, y) = runtime.find("note-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
        assert_eq!(*heard.borrow(), [Press::Guess(1)]);
    }

    #[test]
    fn the_input_method_types_chinese_and_keeps_its_own_enter() {
        let enter = || KeyEvent { key: Key::Enter, mods: Mods::default() };
        let (mut runtime, heard) = open(Slip::compose);
        runtime.ime(Ime::Preedit("ming'tian".into(), None, Vec::new()));
        runtime.frame(0.1);
        assert!(runtime.state.typing.preedit().is_some());
        assert_eq!(runtime.state.press(Press::Enter), crate::slip::Todo::Nothing, "组字时不能提交");

        runtime.ime(Ime::Commit("明天见".into()));
        runtime.frame(0.2);
        assert_eq!(runtime.state.typing.text, "明天见");
        assert!(runtime.state.typing.preedit().is_none());
        heard.borrow_mut().clear();
        runtime.key(enter());
        runtime.frame(0.3);
        assert_eq!(*heard.borrow(), [Press::Enter], "一次 Enter 只能算一次");

        // 换成英文以后，输入框没了，Enter 照样要管用，也只算一次。
        runtime.state.press(Press::Enter);
        runtime.invalidate();
        runtime.frame(0.4);
        heard.borrow_mut().clear();
        runtime.key(enter());
        runtime.frame(0.5);
        assert_eq!(*heard.borrow(), [Press::Enter]);
    }
}
