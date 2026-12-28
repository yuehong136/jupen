//! 照什么写法来写：默认用评测过的预设，也能自己改。

use rune::*;

use super::{Change, FINE, Settings, panel};
use crate::view::button;
use crate::wording::{Part, Wording};

/// 正在改的四份，和现在看的是哪一份。切来切去，改了一半的都还在。
pub struct Editing {
    part: Part,
    drafts: [TextEdit; 4],
}

impl Editing {
    fn draft(&self) -> &TextEdit {
        &self.drafts[self.part as usize]
    }
}

impl Settings {
    pub(super) fn edit_prompts(&mut self) {
        self.editing = Some(Editing { part: Part::Write, drafts: Part::ALL.map(|part| TextEdit::new(self.wording.text(part))) });
    }

    /// 存下，马上用新写法把试写的那句重写一遍，好坏当场看得见。
    pub(super) fn keep_prompts(&mut self) {
        let Some(editing) = self.editing.take() else { return };
        let mut new = Wording::default();
        for (part, draft) in Part::ALL.into_iter().zip(&editing.drafts) {
            new.set(part, &draft.text);
        }
        if new != self.wording {
            self.wording = new.clone();
            (self.tell)(Change::Wording(new));
            self.again();
        }
    }

    pub(super) fn editing_now(&mut self) -> &mut TextEdit {
        let editing = self.editing.get_or_insert_with(|| Editing { part: Part::Write, drafts: Part::ALL.map(|_| TextEdit::new("")) });
        &mut editing.drafts[editing.part as usize]
    }
}

pub(super) fn view(editing: &Editing) -> El {
    let faint = Color::srgb(0xA3B0B7);
    let part = editing.part;
    let tab = |which: Part| {
        let on = which == part;
        button(which.name(), "", on).role("tab").checked(on).on_press(move |s: &mut Settings| {
            if let Some(editing) = &mut s.editing {
                editing.part = which;
            }
        })
    };
    let own = part.own(&editing.draft().text).is_some();
    let back = |s: &mut Settings, _: &mut Tx| s.editing = None;
    let edit = text_input(editing.draft(), TextStyle { line_height: 21.0, ..TextStyle::new(13.5, 400.0) })
        .key(format!("prompt-{}", part as usize))
        .w_full()
        .min_h(276.0)
        .color(Color::WHITE)
        .caret(Color::WHITE, Color::srgb(0x445057))
        .placeholder(t!("prompts.empty"), faint)
        .label(t!("prompts.label", part = part.name()))
        .return_inserts_newline(true)
        .on_edit(|s: &mut Settings| s.editing_now())
        .on_submit(|s: &mut Settings, _| s.keep_prompts());
    panel("prompts", t!("settings.prompts"), "wording", |s| s.editing = None)
        .child(row().w_full().role("tablist").children(Part::ALL.map(tab)))
        .child(
            col()
                .key(format!("paper-{}", part as usize))
                .w_full()
                .h(300.0)
                .px(14.0)
                .py(12.0)
                .radius(10.0)
                .fill(Color::srgb(0x2A3338))
                .scroll(ScrollSpec::default())
                .child(edit),
        )
        .child(text(t!("prompts.hint", parts = part.hint())).font(FINE).color(faint).role("note").px(12.0).wrap())
        .child(
            row()
                .w_full()
                .justify_end()
                .children(own.then(|| {
                    button(t!("prompts.preset"), "", false)
                        .on_press(move |s: &mut Settings| *s.editing_now() = TextEdit::new(part.preset()))
                }))
                .child(button(t!("prompts.leave"), "Esc", false).on_press(back).on_escape(back))
                .child(button(t!("prompts.keep"), "Ctrl Enter", true).on_press(|s: &mut Settings| s.keep_prompts())),
        )
}
