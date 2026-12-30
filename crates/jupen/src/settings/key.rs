//! 接上谁来写。密钥贴上就验，每一步都看得见；也能用 ChatGPT 登录，不用找密钥。
//!
//! 验过才存，才换。没验过的话，原来那把照常用。

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use rune::*;

use super::{Change, Link, Settings};
use crate::pasted::{self, Owner, Pasted};
use crate::pen::{Pen, Trouble, USAGE_PAGE};
use crate::service::{OPENAI, PLAN, Service, named};
use crate::signin::{Attempt, Way};
use crate::vault;
use crate::view::{NIB, bar_text, button, button_with, go, ink_bar};
use crate::{brand, logo};

static CHECK: Icon = Icon {
    name: "check",
    view: 24.0,
    body: r#"<path d="M4.5 12.8 9.8 18 19.5 6.8" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

impl Settings {
    /// 没有什么事的时候，墨条上该是什么。
    pub(super) fn settled(&self) -> Link {
        match &self.pen {
            None => Link::Typing { refused: false },
            Some(pen) if pen.service().model.is_empty() => Link::Model,
            Some(_) => Link::Good,
        }
    }

    /// 请用户贴一把这一家的密钥。
    pub(super) fn ask_key(&mut self, service: Service) {
        self.aim = Service { plan: false, ..service };
        self.link = Link::Typing { refused: false };
    }

    /// 贴进来一段。里面找得到密钥就马上验，不用再按什么。
    pub(super) fn pasted(&mut self, text: &str) -> bool {
        let Some(Pasted { key, address }) = pasted::read(text) else { return false };
        self.notice = None;
        // 地址和密钥一起贴的，就是一对。
        if let Some(Ok(theirs)) = address.map(|address| Service::new(&address, "")) {
            self.connect(key, theirs);
            return true;
        }
        match pasted::owner(&key) {
            Owner::Of(address) => self.connect(key, Service::new(address, "").unwrap_or(OPENAI)),
            Owner::Cannot(why) => {
                self.notice = Some(why.into());
                self.key = SecretInput::empty().single_line();
            }
            // 用户自己选过是哪家，就听用户的。
            _ if !self.aim.is_openai() => self.connect(key, self.aim),
            whose => {
                self.key = SecretInput::new(key).single_line();
                self.link = Link::Whose(if let Owner::OneOf(names) = whose { names } else { &[] });
            }
        }
        true
    }

    /// 自己打的，或者没认出来的，按 Enter 就照着用。
    pub(super) fn submit(&mut self) {
        let typed = self.key.take_secret().expose_secret(|key| key.trim().to_owned());
        if !typed.is_empty() && !self.pasted(&typed) {
            self.connect(typed, self.aim);
        }
    }

    pub(super) fn connect(&mut self, key: String, service: Service) {
        // 还是原来那家，选好的模型就留着。
        let now = self.setup.service;
        let service = if service.model.is_empty() || service.is_openai() && now.is_openai() {
            Service { model: if now.host() == service.host() { now.model } else { service.model }, ..service }
        } else {
            service
        };
        self.key = SecretInput::empty().single_line();
        (self.aim, self.proof, self.proving, self.link) = (service, None, true, Link::Checking);
        self.write(Arc::new(Pen::new(key.clone(), service)), Some(key));
    }

    /// 问用户是哪家以后，用刚才贴的那把去接。
    fn it_is(&mut self, service: Service) {
        let key = self.key.take_secret().expose_secret(ToOwned::to_owned);
        self.connect(key, service);
    }

    /// 一边写第一句，一边问密钥行不行。通常比写出第一个字还早知道。
    pub(super) fn prove(&self, pen: Arc<Pen>, turn: u64) {
        let (now, Some(me)) = (self.turn.clone(), self.me.clone()) else { return };
        thread::spawn(move || {
            let got = pen.check();
            me.update(move |s, tx| {
                if now.load(Ordering::SeqCst) != turn {
                    return;
                }
                match got {
                    Ok(models) => {
                        s.proof = Some(models.len());
                        s.models = (pen.service().address, models);
                    }
                    // 有的中转站不让看清单，密钥却能用。这几家的说不对，就是真不对。
                    Err(Trouble::BadKey) if pen.service().keys_page().is_some() => s.refused(tx),
                    Err(_) => {}
                }
            });
        });
    }

    /// 密钥不对：直接回到输入框，再贴一把就行。
    pub(super) fn refused(&mut self, tx: &mut Tx) {
        self.show_example();
        self.proving = false;
        self.link = Link::Typing { refused: true };
        tx.focus("key", false);
    }

    /// 验过了。换了一家的话，设置里也跟着换。
    pub(super) fn connected(&mut self, pen: Arc<Pen>, saved: bool) {
        self.link = if saved { Link::Good } else { Link::Unsaved };
        self.keying = false;
        self.take(pen);
    }

    pub(super) fn take(&mut self, pen: Arc<Pen>) {
        self.proving = false;
        self.aim = pen.service();
        if self.setup.service != self.aim {
            self.setup.service = self.aim;
            (self.tell)(Change::Setup(self.setup));
        }
        self.pen = Some(pen.clone());
        (self.tell)(Change::Pen(Some(pen)));
    }

    /// 不等了：回到原来的样子。
    pub(super) fn stop(&mut self) {
        self.show_example();
        (self.proving, self.keying) = (false, false);
        self.link = self.settled();
        self.aim = self.setup.service;
    }

    pub(super) fn forget(&mut self) {
        self.show_example();
        self.pen = None;
        let left = self.setup.service;
        (self.tell)(Change::DropKey(left));
        (self.tell)(Change::Pen(None));
        if left.plan {
            self.setup.service = OPENAI;
            (self.tell)(Change::Setup(self.setup));
        }
        self.ask_key(self.setup.service);
    }

    /// 打开浏览器登录，好了自己接上。ChatGPT 上次登过、还没退出的，不用再登。
    pub(super) fn by_browser(&mut self, way: Way) {
        let Some(me) = self.me.clone() else { return };
        self.show_example();
        let turn = self.turn.fetch_add(1, Ordering::SeqCst) + 1;
        self.moving = false;
        self.aim = if way == Way::ChatGpt { PLAN } else { named("OpenRouter").unwrap_or(OPENAI) };
        self.link = Link::Browser;
        let now = self.turn.clone();
        thread::spawn(move || {
            let wanted = || now.load(Ordering::SeqCst) == turn;
            let got = if let Some(kept) = (way == Way::ChatGpt).then(|| vault::read(PLAN)).flatten() {
                Ok(kept)
            } else {
                Attempt::new(way).and_then(|attempt| {
                    let page = attempt.page.clone();
                    me.update(move |s, tx| {
                        s.page = page;
                        s.open_page(tx);
                    });
                    attempt.wait(&wanted)
                })
            };
            if !wanted() {
                return;
            }
            // 登录换来的凭据只发一次，马上存。密钥照旧，写得出字才存。
            let got = got.map(|kept| {
                let unsaved = way == Way::ChatGpt && vault::save(PLAN, &kept).is_err();
                (if way == Way::ChatGpt { Some(plan_pen(kept.clone())) } else { None }, kept, unsaved)
            });
            me.focus();
            me.update(move |s, _| {
                if s.turn.load(Ordering::SeqCst) != turn {
                    return;
                }
                match got {
                    Ok((Some(pen), _, unsaved)) => {
                        s.adopt(pen);
                        if unsaved {
                            s.notice = Some(t!("key.unsaved_login", system = brand::system()));
                        }
                    }
                    Ok((None, key, _)) => s.connect(key, s.aim),
                    Err(why) => s.link = Link::Trouble(why),
                }
            });
        });
    }

    /// 网址里有这次登录的随机数，不进日志。
    fn open_page(&self, tx: &mut Tx) {
        let _ = tx.open_url_redacted(&self.page);
    }
}

/// 套餐里能用的模型每个账号不一样。没有我们评测过的那个，就用它排在最前面的。
fn plan_pen(kept: String) -> Pen {
    let pen = Pen::new(kept, PLAN);
    let models = pen.models().unwrap_or_default();
    match models.first() {
        Some(first) if !models.iter().any(|model| model == PLAN.model) => {
            pen.moved(Service { model: first.clone().leak(), ..PLAN }).unwrap_or(pen)
        }
        _ => pen,
    }
}

/// 验过的一步：打个勾。
fn done(words: String) -> El {
    row().gap(5.0).items_center().child(icon(&CHECK, 15.0).color(Color::WHITE)).child(bar_text(words))
}

/// 最下面的墨条，只管接上谁。左边是它的标志，一眼看出是哪家。
pub(super) fn view(s: &Settings) -> El {
    let faint = Color::srgb(0xA3B0B7);
    let nib = || icon(&NIB, 20.0).color(Color::WHITE);
    // 还没定是哪家时，是朱批自己的笔。
    let undecided = matches!(s.link, Link::Typing { refused: false }) && s.aim.is_openai() || matches!(s.link, Link::Whose(_));
    let lead = logo::of(s.aim).filter(|_| !undecided).map_or_else(nib, |logo| logo.draw(20.0, Color::WHITE));
    let bar = ink_bar(lead).w_full();
    let say = |words: &str| bar_text(words.to_owned()).role("status").px(8.0).grow(1.0).min_w(0.0).truncate();
    let open =
        |label, page: &'static str| button(label, "", false).role("link").on_press(move |_: &mut Settings, tx: &mut Tx| go(page, tx));
    let another = |strong| {
        button(t!("key.another"), "", strong).on_press(|s: &mut Settings, tx: &mut Tx| {
            s.ask_key(s.setup.service);
            tx.focus("key", false);
        })
    };
    let sign_in = |label, strong| {
        button_with(
            logo::of(PLAN).map(|logo| logo.draw(17.0, if strong { Color::srgb(0x14191C) } else { Color::WHITE })),
            label,
            "",
            strong,
        )
        .on_press(|s: &mut Settings| s.by_browser(Way::ChatGpt))
    };
    // 按钮上写着 Esc 的，在哪儿按都管用，包括正在输入框里打字时。
    let back = |s: &mut Settings, _: &mut Tx| {
        s.key = SecretInput::empty().single_line();
        s.stop();
    };
    let (service, name) = (s.setup.service, s.aim.label());
    match s.link {
        Link::Typing { refused } => {
            let hint = match (refused, s.aim.is_openai()) {
                (true, _) => t!("key.refused", name = name),
                (false, true) => t!("key.any").into(),
                (false, false) => t!("key.of", name = name),
            };
            let field = secret_input(&s.key, TextStyle { line_height: 24.0, ..TextStyle::new(14.0, 400.0) })
                .key("key")
                .grow(1.0)
                .min_w(0.0)
                .px(8.0)
                .color(Color::WHITE)
                .caret(Color::WHITE, Color::srgb(0x445057))
                .label(hint.clone())
                .placeholder(hint, if refused { Color::WHITE } else { faint })
                .on_secret_edit(|s: &mut Settings| &mut s.key)
                .on_input_paste(|s: &mut Settings, content: &ClipboardContent, _| s.pasted(content.text()))
                .on_submit(|s: &mut Settings, _| s.submit());
            let bar = bar.child(field);
            let bar = bar.children(s.pen.is_some().then(|| button(t!("cancel"), "Esc", false).on_press(back).on_escape(back)));
            if !s.key.is_empty() {
                return bar.child(button(t!("key.connect"), "Enter", true).on_press(|s: &mut Settings| s.submit()));
            }
            let bar = bar.children(s.aim.keys_page().map(|page| open(t!("remedy.create"), page)));
            if s.aim.is_openrouter() {
                bar.child(button(t!("key.authorize"), "", true).on_press(|s: &mut Settings| s.by_browser(Way::OpenRouter)))
            } else if s.aim.is_openai() && !service.plan {
                bar.child(sign_in(t!("key.chatgpt"), true))
            } else {
                bar
            }
        }
        Link::Whose(names) => {
            let pick = |name: &'static str| {
                let service = named(name).unwrap_or(OPENAI);
                button_with(logo::of(service).map(|logo| logo.draw(17.0, Color::WHITE)), service.label(), "", false)
                    .on_press(move |s: &mut Settings| s.it_is(service))
            };
            bar.child(say(if names.is_empty() { t!("key.unknown") } else { t!("key.whose") }))
                .children(names.iter().map(|name| pick(name)))
                .child(button(if names.is_empty() { t!("key.pick") } else { t!("key.other") }, "", names.is_empty()).on_press(
                    |s: &mut Settings| {
                        s.ask_who();
                        s.fill("", "");
                    },
                ))
                .child(button(t!("cancel"), "Esc", false).on_press(back).on_escape(back))
        }
        Link::Browser => bar
            .child(say(t!("key.browser")))
            .child(button(t!("key.reopen"), "", false).on_press(|s: &mut Settings, tx: &mut Tx| s.open_page(tx)))
            .child(button(t!("key.stop_login"), "Esc", false).on_press(back).on_escape(back)),
        Link::Checking => {
            let steps = row().role("status").px(8.0).gap(14.0).grow(1.0).items_center();
            let steps = match s.proof {
                Some(models) => {
                    let known = s.aim.keys_page().is_some();
                    steps
                        .child(done(if known { t!("key.valid") } else { t!("key.connected") }.into()))
                        .children((models > 0).then(|| done(tn!("key.models", models))))
                        .child(bar_text(t!("key.first_line")))
                }
                None if !s.proving => steps.child(bar_text(if s.aim.model.is_empty() { t!("key.looking") } else { t!("key.trying") })),
                None => steps.child(bar_text(t!("key.asking", name = name))),
            };
            bar.child(steps)
                .child(button(t!("key.stop"), "Esc", false).on_press(|s: &mut Settings| s.stop()).on_escape(|s: &mut Settings, _| s.stop()))
        }
        Link::Model => {
            bar.child(say(t!("key.need_model"))).child(button(t!("key.pick_model"), "", true).on_press(|s: &mut Settings| s.ask_who()))
        }
        Link::Good => {
            let pace = s.pace.map(|pace| t!("key.pace", secs = format_args!("{:.1}", pace.as_secs_f32())));
            let words = match (service.plan, pace) {
                (true, Some(pace)) => t!("key.plan_pace", pace = pace),
                (true, None) => t!("key.plan").into(),
                (false, Some(pace)) => t!("key.good_pace", pace = pace),
                (false, None) => t!("key.good").into(),
            };
            let bar = bar.child(say(&words));
            if s.first.is_some() {
                let next = button(t!("first.next"), "Enter", true).on_press(|s: &mut Settings| s.all_set());
                return bar.child(another(false)).child(next);
            }
            let close = button(t!("shelf.close"), "Esc", true)
                .on_press(|s: &mut Settings| s.keying = false)
                .on_escape(|s: &mut Settings, _| s.keying = false);
            if service.is_local() {
                return bar.child(close);
            }
            let bar = bar.children(service.plan.then(|| open(t!("remedy.usage"), USAGE_PAGE)));
            bar.child(
                button(if service.plan { t!("key.sign_out") } else { t!("key.remove") }, "", false)
                    .on_press(|s: &mut Settings| s.link = Link::Forgetting),
            )
            .child(another(false))
            .child(close)
        }
        Link::Unsaved => bar.child(say(&t!("key.unsaved", system = brand::system()))).child(another(false)),
        Link::Forgetting => bar
            .child(say(if service.plan { t!("key.sign_out_what") } else { t!("key.remove_what") }))
            .child(
                button(if service.plan { t!("key.sign_out") } else { t!("key.remove") }, "", false).on_press(|s: &mut Settings| s.forget()),
            )
            .child(button(t!("key.keep"), "Esc", true).on_press(back).on_escape(back)),
        Link::Trouble(why) => {
            let remedy = why.remedy(s.aim).map(|(label, page)| open(label, page));
            let bar =
                bar.child(say(if why == Trouble::Offline && s.aim.is_local() { t!("key.local_down") } else { why.say() })).children(remedy);
            match why {
                Trouble::NoModel => bar.child(button(t!("key.change_model"), "", true).on_press(|s: &mut Settings| s.ask_who())),
                Trouble::SignedOut => bar.child(sign_in(t!("key.sign_in_again"), true)),
                Trouble::NotAllowed | Trouble::Slow if s.pen.is_none() || s.aim != service => bar
                    .child(button(t!("key.retry"), "", true).on_press(|s: &mut Settings| {
                        if s.aim.plan || s.aim.is_openrouter() {
                            s.by_browser(if s.aim.plan { Way::ChatGpt } else { Way::OpenRouter });
                        } else {
                            s.ask_key(s.aim);
                        }
                    }))
                    .child(button(t!("cancel"), "Esc", false).on_press(back).on_escape(back)),
                Trouble::BadKey | Trouble::NoScope | Trouble::NoPlan => bar.child(another(true)),
                _ if s.pen.is_none() => bar.child(another(true)),
                _ => bar.child(button(t!("key.retry"), "", true).on_press(|s: &mut Settings| s.again())),
            }
        }
    }
}

/// 面板里点一下就填好的一家，带着标志。
pub(super) fn maker(name: &'static str, on: bool) -> El {
    let service = named(name).unwrap_or(PLAN);
    let ink = if on { Color::srgb(0x14191C) } else { Color::WHITE };
    button_with(logo::of(service).map(|logo| logo.draw(17.0, ink)), service.label(), "", on)
}

/// 清单里的模型前面的标志。
pub(super) fn model_logo(name: &str, ink: Color) -> Option<El> {
    logo::of_model(name).map(|logo| logo.draw(14.0, ink))
}
