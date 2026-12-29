//! 教它你的口气：贴一段自己写过的英文。存下就把试写的那句重写一遍，像不像当场看得见。

use rune::*;

use super::{Change, FINE, Settings, panel};
use crate::reader::{AGENT, EVERYONE};
use crate::samples::{self, Unfit};
use crate::setup::AUDIENCES;
use crate::view::button;

pub struct Teaching {
    /// 写给谁时照着这段。
    who: &'static str,
    draft: TextEdit,
    why: Option<Unfit>,
}

impl Settings {
    pub(super) fn teach_voice(&mut self) {
        // 先当成写给试写时的那个人，存下以后正好看得出变化。
        self.teaching = Some(Teaching { who: self.setup.audience.id(), draft: TextEdit::new(""), why: None });
    }

    pub fn keep_voice(&mut self) {
        let Some(teaching) = &mut self.teaching else { return };
        match samples::fit(&teaching.draft.text, None) {
            Err(why) => teaching.why = Some(why),
            Ok(text) => {
                let reader = teaching.who.to_owned();
                self.teaching = None;
                samples::add(&mut self.samples, &reader, &text);
                (self.tell)(Change::LikeThis { reader, text });
                self.again();
            }
        }
    }

    pub(super) fn teaching_now(&mut self) -> &mut TextEdit {
        if self.teaching.is_none() {
            self.teach_voice();
        }
        let teaching = self.teaching.get_or_insert_with(|| Teaching { who: EVERYONE, draft: TextEdit::new(""), why: None });
        teaching.why = None;
        &mut teaching.draft
    }

    pub fn scene_teaching(&mut self) {
        self.link = super::Link::Good;
        self.terms_file = Some("terms.txt".into());
        self.samples = vec![("client".into(), "Thanks for the update. We'll send the revised quote on Wednesday.".into())];
        self.teach_voice();
        *self.teaching_now() = TextEdit::new("hey, quick one - can you take a look at the PR when you get a sec? no rush");
    }
}

pub(super) fn view(teaching: &Teaching, host: Option<&str>) -> El {
    let faint = Color::srgb(0xA3B0B7);
    let tab = |(id, label): (&'static str, &'static str)| {
        let on = id == teaching.who;
        button(label, "", on).key(format!("voice-{id}")).role("tab").checked(on).on_press(move |s: &mut Settings| {
            if let Some(teaching) = &mut s.teaching {
                teaching.who = id;
            }
        })
    };
    let readers = AUDIENCES
        .iter()
        .filter(|choice| choice.id() != AGENT)
        .map(|choice| (choice.id(), choice.label()))
        .chain([(EVERYONE, t!("samples.anyone"))]);
    let back = |s: &mut Settings, _: &mut Tx| s.teaching = None;
    let edit = text_input(&teaching.draft, TextStyle { line_height: 21.0, ..TextStyle::new(13.5, 400.0) })
        .key("voice-text")
        .w_full()
        .min_h(116.0)
        .color(Color::WHITE)
        .caret(Color::WHITE, Color::srgb(0x445057))
        .placeholder(t!("samples.hint"), faint)
        .label(t!("samples.title"))
        .return_inserts_newline(true)
        .on_edit(|s: &mut Settings| s.teaching_now())
        .on_submit(|s: &mut Settings, _| s.keep_voice());
    let note = match (teaching.why, host) {
        (Some(why), _) => why.say().to_owned(),
        (None, Some(host)) => t!("samples.note", host = host),
        (None, None) => t!("samples.note_local").into(),
    };
    panel("voice", t!("samples.title"), "teach", |s| s.teaching = None)
        .child(row().w_full().role("tablist").children(readers.map(tab)))
        .child(col().w_full().h(140.0).px(14.0).py(12.0).radius(10.0).fill(Color::srgb(0x2A3338)).scroll(ScrollSpec::default()).child(edit))
        .child(text(note).font(FINE).color(if teaching.why.is_some() { Color::WHITE } else { faint }).role("status").px(12.0).wrap())
        .child(
            row()
                .w_full()
                .justify_end()
                .child(button(t!("prompts.leave"), "Esc", false).on_press(back).on_escape(back))
                .child(button(t!("slip.keep"), "Ctrl Enter", true).key("voice-keep").on_press(|s: &mut Settings| s.keep_voice())),
        )
}
