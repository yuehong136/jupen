//! 由谁来写：选一家，接上密钥，再从它的清单里挑模型。

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use rune::*;

use super::{FINE, Link, Settings, cost, field, key, panel};
use crate::pen::{Pen, Trouble};
use crate::service::{MAKERS, Maker, OPENAI, PLAN, Service};
use crate::signin::Way;
use crate::view::{button, button_with};
use crate::{logo, vault};

/// 一次最多列这么多个模型，再多就打字找。
const MOST: usize = 8;

impl Settings {
    pub(super) fn ask_who(&mut self) {
        let Service { address, model, .. } = self.setup.service;
        self.fill(if address == OPENAI.address { "" } else { address }, model);
        self.moving = true;
        // 清单每次打开都重新要，新出的模型当天就能选。
        let (Some(pen), Some(me)) = (self.pen.clone(), self.me.clone()) else { return };
        thread::spawn(move || {
            if let Ok(models) = pen.models() {
                me.update(move |s, _| s.models = (pen.service().address, models));
            }
        });
    }

    pub(super) fn fill(&mut self, address: &str, model: &str) {
        (self.address, self.model, self.wrong) = (TextEdit::new(address), TextEdit::new(model), None);
    }

    /// 照填的换。
    pub(super) fn move_to(&mut self) {
        match Service::new(&self.address.text, &self.model.text) {
            Err(why) => self.wrong = Some(why),
            Ok(service) => {
                let service = Service { plan: self.setup.service.plan && service.is_openai(), ..service };
                self.moving = false;
                if service != self.setup.service || !self.key.is_empty() {
                    self.switch(service);
                } else if service != self.aim {
                    // 本来要换别家，又选回了原来的。
                    self.stop();
                }
            }
        }
    }

    /// 换谁来写。密钥认地址：同一家的接着用，换了一家就用存过的那把，没存过就请用户贴。
    /// 新的验过了才换，在那之前原来的照常用。
    pub(super) fn switch(&mut self, service: Service) {
        self.show_example();
        self.aim = service;
        // 刚才贴的那把没认出是哪家的，现在知道了。
        if !self.key.is_empty() {
            let key = self.key.take_secret().expose_secret(ToOwned::to_owned);
            return self.connect(key, service);
        }
        let kept = self.pen.as_ref().and_then(|pen| pen.moved(service));
        if let Some(pen) = kept.or_else(|| service.is_local().then(|| Pen::new(String::new(), service))) {
            return self.adopt(pen);
        }
        self.link = Link::Typing { refused: false };
        let Some(me) = self.me.clone() else { return };
        thread::spawn(move || {
            if let Some(key) = vault::read(service) {
                me.update(move |s, _| {
                    if s.aim == service && s.link == (Link::Typing { refused: false }) && s.key.is_empty() {
                        s.adopt(Pen::new(key, service));
                    }
                });
            }
        });
    }

    /// 换上这支笔，当场写一句试试。
    pub(super) fn adopt(&mut self, pen: Pen) {
        let pen = Arc::new(pen);
        self.take(pen.clone());
        (self.link, self.proof) = (Link::Checking, None);
        self.write(pen, None);
    }

    /// 还没选模型：要来清单让用户挑。要得来，也就说明密钥能用。
    pub(super) fn list_models(&mut self, pen: Arc<Pen>, fresh: Option<String>) {
        self.link = Link::Checking;
        let turn = self.turn.fetch_add(1, Ordering::SeqCst) + 1;
        let (now, Some(me)) = (self.turn.clone(), self.me.clone()) else { return };
        thread::spawn(move || {
            let got = pen.check();
            if now.load(Ordering::SeqCst) != turn {
                return;
            }
            // 密钥本身不对才不存，和试写时一样。
            let works = !matches!(got, Err(Trouble::BadKey | Trouble::NoScope));
            if let Some(key) = fresh.filter(|_| works)
                && let Err(e) = vault::save(pen.service(), &key)
            {
                log!("密钥没存下来：{e:?}");
            }
            me.update(move |s, tx| {
                if now.load(Ordering::SeqCst) == turn {
                    s.listed(pen, got, tx);
                }
            });
        });
    }

    fn listed(&mut self, pen: Arc<Pen>, got: Result<Vec<String>, Trouble>, tx: &mut Tx) {
        match got {
            Err(Trouble::BadKey) if self.proving => return self.refused(tx),
            Err(Trouble::BadKey | Trouble::NoScope) => {}
            _ => self.take(pen.clone()),
        }
        match got {
            // 有的服务不给清单，就让用户自己填名字。
            Ok(_) | Err(Trouble::NoModel | Trouble::Refused) => {
                self.models = (pen.service().address, got.unwrap_or_default());
                self.link = Link::Model;
                self.fill(pen.service().address, "");
                self.moving = true;
            }
            Err(why) => self.link = Link::Trouble(why),
        }
    }

    /// 清单里对得上的几个，和没列出来的还有多少。地址改过，清单就不是它的了。
    pub(super) fn matching(&self) -> (Vec<&str>, usize) {
        let typed = self.model.text.trim().to_lowercase();
        let (address, models) = &self.models;
        if Service::new(&self.address.text, "").map(|service| service.address) != Ok(*address) {
            return (Vec::new(), 0);
        }
        let whole = typed.is_empty() || models.iter().any(|model| model.to_lowercase() == typed);
        let fit: Vec<&str> = models.iter().map(String::as_str).filter(|model| whole || model.to_lowercase().contains(&typed)).collect();
        let rest = fit.len().saturating_sub(MOST);
        (fit.into_iter().take(MOST).collect(), rest)
    }
}

pub(super) fn view(s: &Settings) -> El {
    let faint = Color::srgb(0xA3B0B7);
    let now = Service::new(&s.address.text, "").map_or("", Service::name);
    let plan = s.setup.service.plan;
    let known = |known: &'static Maker| {
        let openai = known.address == OPENAI.address;
        let on = known.name == now && !(plan && openai);
        key::maker(known.name, on).checked(on).on_press(move |s: &mut Settings, tx: &mut Tx| {
            if openai && s.setup.service.plan {
                // 从套餐换成按量付费，要一把密钥。
                s.moving = false;
                s.ask_key(OPENAI);
                return tx.focus("key", false);
            }
            s.fill(if openai { "" } else { known.address }, if openai { OPENAI.model } else { "" });
            tx.focus("model", false);
        })
    };
    let chatgpt = button_with(
        logo::of(PLAN).map(|logo| logo.draw(17.0, if plan { Color::srgb(0x14191C) } else { Color::WHITE })),
        t!("who.plan"),
        "",
        plan,
    )
    .checked(plan)
    .on_press(|s: &mut Settings| s.by_browser(Way::ChatGpt));
    let (models, rest) = s.matching();
    let model = |name: &str| {
        let pick = name.to_owned();
        let on = name == s.setup.service.model;
        el().key(format!("model-{name}"))
            .hit()
            .role("button")
            .label(t!("who.use", name = name))
            .focusable(true)
            .focus_ring(2.0, 0.0, faint)
            .h(32.0)
            .px(12.0)
            .items_center()
            .radius(16.0)
            .fill(if on { Color::WHITE } else { Color::srgb(0x2A3338) })
            .hover_fill(if on { Color::WHITE } else { Color::srgb(0x445057) })
            .on_press(move |s: &mut Settings| {
                s.model = TextEdit::new(&pick);
                s.move_to();
            })
            .gap(6.0)
            .children(key::model_logo(name, if on { Color::srgb(0x14191C) } else { Color::WHITE }))
            .child(text(name.to_owned()).font(FINE).color(if on { Color::srgb(0x14191C) } else { Color::WHITE }))
    };
    let list = (!models.is_empty()).then(|| {
        let more = (rest > 0).then(|| text(t!("who.more", rest = rest)).font(FINE).color(faint).px(4.0));
        row()
            .key("models")
            .w_full()
            .px(4.0)
            .flex_wrap()
            .gap(6.0)
            .items_center()
            .children(models.iter().map(|name| model(name)))
            .children(more)
    });
    let openai = Service::new(&s.address.text, "").is_ok_and(Service::is_openai);
    let advice = if openai { t!("who.openai") } else { t!("who.others") };
    let back = |s: &mut Settings, _: &mut Tx| s.moving = false;
    panel("who", t!("settings.who"), "service", |s| s.moving = false)
        .child(row().w_full().flex_wrap().child(chatgpt).children(MAKERS.iter().map(known)))
        .child(field(t!("who.address"), "address", "https://api.openai.com/v1", &s.address, |s| &mut s.address, |s| s.move_to()))
        .child(field(t!("who.model"), "model", t!("who.model_later"), &s.model, |s| &mut s.model, |s| s.move_to()))
        .children(list)
        .child(
            text(s.wrong.unwrap_or(advice))
                .font(FINE)
                .color(if s.wrong.is_some() { Color::WHITE } else { faint })
                .role(if s.wrong.is_some() { "alert" } else { "note" })
                .px(12.0)
                .wrap(),
        )
        .children((!s.setup.service.is_local()).then(|| text(cost(s)).font(FINE).color(faint).px(12.0).wrap()))
        .child(
            row()
                .w_full()
                .justify_end()
                .child(button(t!("who.leave"), "Esc", false).on_press(back).on_escape(back))
                .child(button(t!("who.switch"), "Enter", true).on_press(|s: &mut Settings| s.move_to())),
        )
}
