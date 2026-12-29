//! 第一次打开。先落一笔看看它能做什么，再接上自己的 AI，最后说清楚平时去哪找它。
//!
//! 第一笔是内置的示范，不联网；接上以后那一句才是真写的。

use std::thread;
use std::time::Duration;

use rune::*;

use super::{Change, FINE, MARGIN, Settings, key, sheet};
use crate::pen;
use crate::slip::Step;
use crate::view::{Ink, NIB, SMALL, bar_text, button, ink_bar};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    /// 请用户按一次快捷键。
    Stroke,
    /// 看过了，接上自己的 AI。
    Connect,
    /// 接好了，说平时怎么用。
    Ready,
}

impl Settings {
    /// 落第一笔：先出初稿，再换成定稿和朱批，和平时一样的次序。
    pub fn first_stroke(&mut self, tx: &mut Tx) {
        if self.first != Some(Stage::Stroke) {
            return;
        }
        self.first = Some(Stage::Connect);
        self.sample.begin(pen::DEMO_SOURCE.into());
        self.sample.take(Step::Draft(pen::DEMO_DRAFT.into()));
        tx.focus("key", false);
        let Some(me) = self.me.clone() else { return self.show_example() };
        let (now, turn) = (self.turn.clone(), self.turn.load(std::sync::atomic::Ordering::SeqCst));
        thread::spawn(move || {
            for step in [Step::Final(pen::DEMO_FINAL.into()), Step::Guesses(pen::demo_guesses())] {
                thread::sleep(Duration::from_millis(550));
                let now = now.clone();
                me.update(move |s, _| {
                    // 已经贴了密钥、开始真写了，示范就让开。
                    if now.load(std::sync::atomic::Ordering::SeqCst) == turn {
                        s.sample.take(step);
                    }
                });
            }
        });
    }

    /// 最后一步。Mac 上到这时才请系统问授权：页面上正好说着为什么要。
    pub(super) fn all_set(&mut self) {
        self.first = Some(Stage::Ready);
        self.ask_to_be_allowed();
    }

    fn ask_to_be_allowed(&self) {
        if cfg!(target_os = "macos")
            && let Some(me) = self.me.clone()
        {
            thread::spawn(move || crate::ask_to_be_allowed(&me));
        }
    }

    fn started(&mut self) {
        self.first = None;
        self.ask_to_be_allowed();
        // 存下来，下次就不是第一次了。
        (self.tell)(Change::Setup(self.setup));
    }
}

pub(super) fn view(s: &Settings, stage: Stage, ink: &Ink) -> El {
    let (title, more) = match stage {
        Stage::Stroke => (t!("first.stroke"), t!("first.stroke_more", key = s.setup.hotkey)),
        Stage::Connect if s.pen.is_some() => (t!("first.yours"), t!("first.yours_more").to_owned()),
        Stage::Connect => (t!("first.connect"), t!("first.connect_more").to_owned()),
        Stage::Ready => (t!("first.ready"), t!("first.ready_more", key = s.setup.hotkey)),
    };
    let head = col()
        .key(format!("head-{stage:?}"))
        .w_full()
        .gap(6.0)
        .child(text(title).font(TextStyle { line_height: 46.0, tracking: -0.4, ..TextStyle::new(34.0, 600.0) }).color(ink.text))
        .child(text(more).font(TextStyle { line_height: 26.0, ..TextStyle::new(16.0, 400.0) }).color(ink.mute).w_full().wrap());
    let body = match stage {
        Stage::Stroke => chosen(ink),
        Stage::Connect => sheet(s, ink),
        Stage::Ready => ready(s, ink),
    };
    let fine = match stage {
        Stage::Stroke | Stage::Connect if s.pen.is_none() => Some(t!("first.offline")),
        Stage::Connect => Some(t!("first.cost")),
        _ => None,
    };
    let bar = match stage {
        Stage::Connect => key::view(s),
        _ => {
            let bar = ink_bar(icon(&NIB, 20.0).color(Color::WHITE)).w_full();
            let say = |words: String| bar_text(words).role("status").px(8.0).grow(1.0).min_w(0.0).truncate();
            if stage == Stage::Stroke {
                bar.child(say(t!("first.press").into()))
                    .child(button(t!("first.skip"), "", false).on_press(|s: &mut Settings| s.started()))
                    .child(button(t!("first.try"), "Enter", true).on_press(|s: &mut Settings, tx: &mut Tx| s.first_stroke(tx)))
            } else {
                bar.child(say(t!("first.close").into())).child(button(t!("first.go"), "Enter", true).on_press(
                    |s: &mut Settings, tx: &mut Tx| {
                        s.started();
                        // Mac 上只差允许这一步了，直接带过去，旁边有纸条指路。
                        if cfg!(target_os = "macos") {
                            thread::spawn(|| {
                                if !platform::allowed() {
                                    crate::open_access_page();
                                }
                            });
                        }
                        tx.close_window();
                    },
                ))
            }
        }
    };
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("page")
                .w_full()
                .grow(1.0)
                .scroll(ScrollSpec::default())
                .px(MARGIN)
                .pt(36.0)
                .pb(20.0)
                .gap(28.0)
                .child(head)
                .child(body)
                .children(fine.map(|words| text(words).font(FINE).color(ink.mute))),
        )
        .children(s.notice.clone().map(|notice| text(notice).font(SMALL).color(ink.text).role("alert").px(MARGIN).pb(12.0).wrap()))
        .children(super::missing(s, ink).map(|step| row().w_full().px(MARGIN).pb(12.0).child(step)))
        .child(row().w_full().px(MARGIN).pb(28.0).child(bar))
}

/// 一句已经选中的中文，等着落笔。
fn chosen(ink: &Ink) -> El {
    row()
        .key("chosen")
        .w_full()
        .px(20.0)
        .py(28.0)
        .radius(10.0)
        .fill(ink.paper)
        .border(1.0, ink.line)
        .child(text(pen::DEMO_SOURCE).font(TextStyle { line_height: 32.0, ..TextStyle::new(20.0, 400.0) }).color(ink.text).fill(ink.select))
}

/// 平时在哪找它，和要不要开机待命。
fn ready(s: &Settings, ink: &Ink) -> El {
    let line = |words: &'static str| text(words).font(SMALL).color(ink.text).w_full().wrap();
    let on = s.at_login;
    let knob = el().w(20.0).h(20.0).radius(10.0).fill(if on { ink.paper } else { ink.mute });
    let knob = if on { row().justify_end().child(knob) } else { row().child(knob) };
    let switch = knob.w(46.0).h(26.0).px(3.0).items_center().radius(13.0).fill(if on { ink.text } else { ink.line });
    let login = row()
        .key("login")
        .hit()
        .role("switch")
        .checked(on)
        .label(t!("first.login"))
        .focusable(true)
        .focus_ring(2.0, 2.0, ink.text)
        .w_full()
        .gap(16.0)
        .items_center()
        .on_press(|s: &mut Settings| s.toggle_login())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(line(t!("first.login")))
                .child(text(t!("first.login_more")).font(FINE).color(ink.mute).w_full().wrap()),
        )
        .child(switch);
    let place = if cfg!(windows) {
        t!("first.place_windows")
    } else if cfg!(target_os = "macos") {
        t!("first.place_mac")
    } else {
        t!("first.place_linux")
    };
    col()
        .key("ready")
        .w_full()
        .px(20.0)
        .py(20.0)
        .gap(18.0)
        .radius(10.0)
        .fill(ink.paper)
        .border(1.0, ink.line)
        .child(line(place))
        .child(login)
}
