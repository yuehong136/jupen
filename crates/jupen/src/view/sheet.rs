//! 居中的一张纸，给不让软件自己挑位置的桌面（GNOME 等）用：原文在上，英文在下，红色序号一一对上。
//!
//! 按 GNOME 的习惯，取消和写入在标题栏的两头，写入用系统的强调色。

use rune::{Color, El, InlineAlign, InlineBox, ScrollSpec, TextDecoration, TextStyle, Tx, col, el, icon, row, text};

use super::*;

pub(super) const ENGLISH: TextStyle = TextStyle { line_height: 60.0, tracking: -0.2, ..TextStyle::new(22.0, 500.0) };
const CHINESE: TextStyle = TextStyle { line_height: 34.0, ..TextStyle::new(17.0, 400.0) };
const RADIUS: f32 = 15.0;
const PAD: f32 = 28.0;

pub(super) fn view(s: &Slip, ink: &Ink, accent: Color) -> El {
    let edge = ink.line.alpha(0.6);
    let page = col()
        .key("paper")
        .hit()
        .w_full()
        .radius(RADIUS)
        .fill(ink.paper)
        .border(1.0, ink.line)
        .shadow(12.0, 36.0, Color::BLACK.alpha(0.22))
        .child(head(s, ink, accent));
    let body = if s.phase == Phase::Composing {
        col().w_full().px(PAD).pt(6.0).pb(22.0).child(typing(s, ink))
    } else {
        let around = 2.0 * EDGE + 58.0 + 52.0;
        let english =
            col().w_full().px(PAD).pt(if s.reading { 14.0 } else { 6.0 }).child(written(s, ink, |s: &mut Slip, press| (s.act)(press)));
        col()
            .key("written")
            .w_full()
            .max_h((s.frame.height - around).max(3.0 * ENGLISH.line_height))
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(16.0)
            .pb(16.0)
            .child(col().w_full().px(PAD).pb(8.0).child(source(s, ink)))
            .children(s.question.as_ref().map(|asked| el().w_full().h(SMALL.line_height).px(PAD).child(el().child(question(asked, ink)))))
            .child(el().w_full().px(PAD).child(el().w_full().h(1.0).fill(edge)))
            .child(english)
            .children((!s.reading).then(|| el().w_full().px(PAD).child(back(s, ink))))
    };
    page.child(body).child(el().w_full().h(1.0).fill(edge)).child(foot(s, ink))
}

/// 取消｜说给谁｜写入。
fn head(s: &Slip, ink: &Ink, accent: Color) -> El {
    let side = || row().grow(1.0).w(0.0);
    let face = |label: &'static str, key: &'static str, ground: Color, ink: Color| {
        row()
            .key(label)
            .hit()
            .role("button")
            .label(label)
            .shrink_by(0.0)
            .h(38.0)
            .px(16.0)
            .gap(8.0)
            .items_center()
            .radius(9.0)
            .fill(ground)
            .hover_fill(ground.alpha(0.86))
            .child(text(label).font(TextStyle::new(14.0, 600.0)).color(ink))
            .child(text(key).font(KEYCAP).color(ink.alpha(0.72)))
    };
    let stop = face(if s.reading { t!("slip.fold") } else { t!("cancel") }, "Esc", ink.line.alpha(0.42), ink.text)
        .on_press(|s: &mut Slip| (s.act)(Press::Escape));
    // 强调色是用户在系统里挑的，深色模式下常常偏浅，白字压上去看不清。
    let on_accent = if accent.luminance() > 0.36 { Color::BLACK } else { Color::WHITE };
    let write = s.enter_label().map(|label| face(label, "Enter", accent, on_accent).on_press(|s: &mut Slip| (s.act)(Press::Enter)));
    row()
        .w_full()
        .h(58.0)
        .px(10.0)
        .gap(12.0)
        .items_center()
        .child(side().child(stop))
        .children((!s.reading).then(|| reader(s, 38.0, [ink.text, ink.mute, ink.red_text], ink.line.alpha(0.42))))
        .child(side().justify_end().children(write))
}

fn typing(s: &Slip, ink: &Ink) -> El {
    if let Some(ear) = &s.ear {
        let words = format!("{}{}", s.typing.text.trim(), ear.words);
        let waiting = words.is_empty();
        let shown = if waiting { t!("slip.go_ahead") } else { words.as_str() };
        return text(shown).key("hearing").font(TYPING).color(if waiting { ink.mute } else { ink.text }).w_full().min_h(64.0).wrap();
    }
    line(s, ink).min_h(64.0)
}

/// 原文。猜过的那几个字画上红线、标上号，和下面英文上的号对得上。
fn source(s: &Slip, ink: &Ink) -> El {
    let mut words = text(s.source.as_str()).key("source").font(CHINESE).color(if s.reading { ink.mute } else { ink.text }).w_full().wrap();
    if s.reading {
        return words;
    }
    let mut from = 0;
    for (number, guess) in s.guesses.iter().enumerate() {
        // 按先后找：同样的字出现两次时，各认各的。
        let Some(at) = s.source[from..].find(&guess.source).map(|at| at + from).or_else(|| s.source.find(&guess.source)) else { continue };
        let end = at + guess.source.len();
        from = end;
        let mark =
            text((number + 1).to_string()).font(TextStyle::new(11.0, 500.0)).color(ink.red_text).pin(Some(1.0), Some(0.0), None, None);
        words = words.text_decoration(TextDecoration::underline(at..end).color(ink.red).thickness(1.4).offset(5.0)).inline(
            end,
            InlineBox::new(9.0, 20.0).align(InlineAlign::Baseline),
            el().child(mark),
        );
    }
    words
}

/// 现在到哪一步了，和用得少一些的操作。
fn foot(s: &Slip, ink: &Ink) -> El {
    let listening = s.ear.as_ref().filter(|ear| !ear.ended);
    let red = !s.guesses.is_empty() || s.question.is_some() || s.phase == Phase::Marking;
    let lead = match listening {
        Some(ear) => wave(ear.levels, ink.text),
        None => icon(&NIB, 18.0).color(if red { ink.red } else { ink.mute }),
    };
    let act = |label: &'static str, key: &'static str, press: Press| {
        row()
            .key(label)
            .hit()
            .role("button")
            .label(label)
            .shrink_by(0.0)
            .h(34.0)
            .px(10.0)
            .gap(6.0)
            .items_center()
            .radius(8.0)
            .hover_fill(ink.line.alpha(0.42))
            .on_press(move |s: &mut Slip| (s.act)(press))
            .child(text(label).font(TINY).color(ink.text))
            .children((!key.is_empty()).then(|| text(key).font(KEYCAP).color(ink.mute)))
    };
    let foot = row()
        .key("bar")
        .w_full()
        .min_h(52.0)
        .pl(PAD)
        .pr(14.0)
        .gap(8.0)
        .items_center()
        .child(lead)
        .child(text(s.status()).font(TINY).color(ink.mute).role("status").grow(1.0).min_w(0.0).truncate());
    let remedy = match &s.aside {
        Some(Aside::Trouble(why)) => why.remedy(setup::now().service),
        _ => None,
    };
    let foot = foot.children(
        remedy
            .map(|(label, address)| act(label, "", Press::Escape).role("link").on_press(move |_: &mut Slip, tx: &mut Tx| go(address, tx))),
    );
    foot.children(more(s).map(|(label, key, press)| act(label, key, press)))
}
