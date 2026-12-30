//! 边打边译：在用户点名的软件里，写中文写到一段落停下来，英文自己出现在上方。
//!
//! 不装键盘钩子，也不知道用户按了什么键。只看“多久没动了”，停下来才问一次光标所在的这一段写着什么。
//! 这个文件只管判断，不碰窗口：看到什么交给 [`Watch::see`]，它说该做什么。

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use platform::passage::{self, Look, Passage};
use platform::target::{Kind, Target};

use crate::slip::is_foreign;

/// 停手多久算写到一段落。平常打拼音，字和字之间不到半秒。
const PAUSE_MS: u64 = 800;
/// 停手以后，软件可能过一会儿才告诉我们新写的字；语音输入的字也来得晚，那时没有按键。再看几次。
const LATER_MS: [u64; 3] = [PAUSE_MS, 1800, 3500];
/// 隔多久看一次有没有动静。
const TICK: Duration = Duration::from_millis(150);
/// 不到这么多汉字的不译：“好的”“收到”用不着。
const FEWEST: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Nothing,
    /// 用户写到一段落了，译这一段。
    Write(Passage),
    /// 又动了，或者走开了：把英文收起来。
    Away,
}

enum Nudge {
    /// 在哪些软件里管用。
    Apps(Vec<String>),
    Pause(bool),
    Dismiss,
    Finish,
}

/// 在自己的线程上看着。一个软件都没打开时，它一直睡着。
pub struct Watcher(Sender<Nudge>);

impl Watcher {
    pub fn start(tell: impl Fn(Act) + Send + 'static) -> Self {
        let (nudges, inbox) = mpsc::channel();
        thread::spawn(move || run(&inbox, tell));
        Self(nudges)
    }

    pub fn only_in(&self, apps: Vec<String>) {
        let _ = self.0.send(Nudge::Apps(apps));
    }

    pub fn pause(&self, paused: bool) {
        let _ = self.0.send(Nudge::Pause(paused));
    }

    /// 用户按了 Esc。
    pub fn dismiss(&self) {
        let _ = self.0.send(Nudge::Dismiss);
    }

    /// 换成英文了，或者用户按快捷键接着细看去了。
    pub fn finish(&self) {
        let _ = self.0.send(Nudge::Finish);
    }
}

fn run(inbox: &Receiver<Nudge>, tell: impl Fn(Act)) {
    let (mut watch, mut apps, mut paused) = (Watch::default(), Vec::<String>::new(), false);
    // 前面的窗口，和它是不是用户点名的软件。
    let mut front = (0, false);
    let (mut last_input, mut looked, mut wait) = (0, 0, TICK);
    loop {
        let resting = paused || apps.is_empty();
        let nudge = if resting { inbox.recv().map_err(RecvTimeoutError::from) } else { inbox.recv_timeout(wait) };
        match nudge {
            Ok(Nudge::Apps(new)) => (apps, front.0) = (new, 0),
            Ok(Nudge::Pause(on)) => paused = on,
            Ok(Nudge::Dismiss) => watch.dismiss(),
            Ok(Nudge::Finish) => watch.finish(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if paused || apps.is_empty() {
            tell_if(&tell, watch.leave());
            continue;
        }
        let (input, idle) = (passage::last_input(), passage::idle().as_millis() as u64);
        if input != last_input {
            (last_input, looked) = (input, 0);
        } else if LATER_MS.get(looked).is_some_and(|later| idle >= *later) {
            looked += 1;
        } else {
            // 没动静，不问。
            continue;
        }
        let window = passage::front();
        if window != front.0 {
            let named = Target::foreground().is_some_and(|target| target.kind == Kind::Normal && apps.contains(&target.app));
            front = (window, named);
        }
        if !front.1 {
            tell_if(&tell, watch.leave());
            continue;
        }
        let began = Instant::now();
        let look = passage::look();
        // 有的软件答得慢，就少问几次，别拖累它。
        wait = TICK.max(began.elapsed() * 8);
        tell_if(&tell, watch.see(look, idle >= PAUSE_MS));
    }
}

fn tell_if(tell: &impl Fn(Act), act: Act) {
    if act != Act::Nothing {
        tell(act);
    }
}

/// 盯着一个输入框。
#[derive(Default)]
struct Watch {
    field: Vec<i32>,
    /// 上次看到的整个输入框。太长时没有。
    all: Option<String>,
    /// 上次看到的这一段。
    text: String,
    /// 这一段是用户刚写的，不是点进去就有的。
    typed: bool,
    /// 用户按 Esc 收起过，写完这一段之前不再打扰。
    quiet: bool,
    /// 这样的一段已经写回去过，撤销以后不再译。
    done: Option<String>,
    /// 正在给哪一段看英文。
    showing: Option<String>,
    /// 最近几次刚点进输入框时，里面就有的字。消息发出去以后又原样出现的，是网页画的提示字，不是用户写的。
    found: VecDeque<String>,
}

const FOUND: usize = 8;

impl Watch {
    /// 看了一眼。`still`：用户停手了。
    fn see(&mut self, look: Look, still: bool) -> Act {
        let Look::At(passage) = look else {
            // 焦点走了，或者选中了一段字。回来时重新认。
            return self.leave();
        };
        if passage.field != self.field {
            let act = self.leave();
            if let Some(all) = passage.all.as_ref().filter(|all| !all.trim().is_empty() && !self.found.contains(all)) {
                self.found.truncate(FOUND - 1);
                self.found.push_front(all.clone());
            }
            (self.field, self.all, self.text) = (passage.field, passage.all, passage.text);
            return act;
        }
        if passage.composing {
            // 拼音还没变成字，这一眼不算数。
            return self.away();
        }
        if passage.text != self.text {
            let same_one = akin(&self.text, &passage.text);
            self.typed = match (&self.all, &passage.all) {
                // 整个输入框一个字没变，只是光标换了地方。
                (Some(before), Some(now)) if before == now => false,
                (Some(before), Some(_)) => !before.lines().any(|line| line.trim() == passage.text),
                // 太长，看不全：接着原来那段写的才算。
                _ => same_one,
            };
            self.quiet &= same_one;
            self.text.clone_from(&passage.text);
        }
        self.all.clone_from(&passage.all);
        if passage.caret_first || self.all.as_ref().is_some_and(|all| self.found.contains(all)) {
            self.typed = false;
            return self.away();
        }
        if self.showing.as_ref() == Some(&passage.text) {
            return Act::Nothing;
        }
        if still && self.typed && !self.quiet && self.done.as_ref() != Some(&passage.text) && worth(&passage.text) {
            self.showing = Some(passage.text.clone());
            return Act::Write(passage);
        }
        self.away()
    }

    /// 用户按了 Esc。
    fn dismiss(&mut self) {
        self.quiet = true;
        self.showing = None;
    }

    /// 换成英文了，或者用户按 Alt E 接着细看去了。
    fn finish(&mut self) {
        self.done = self.showing.take().or(self.done.take());
    }

    /// 离开了这个软件或这个输入框。
    fn leave(&mut self) -> Act {
        let act = self.away();
        *self = Self { done: self.done.take(), found: std::mem::take(&mut self.found), ..Self::default() };
        act
    }

    fn away(&mut self) -> Act {
        if self.showing.take().is_some() { Act::Away } else { Act::Nothing }
    }
}

/// 输入框空着时软件自己写上的灰字。Codex 和 Claude 会在那里建议下一句说什么，可多数软件写的是“在这里输入消息”，一直不变。
/// 只在内存里记着见过哪些。
#[derive(Default)]
pub struct Grays(VecDeque<(String, Instant)>);

impl Grays {
    const MOST: usize = 24;
    /// 过了这么久还是这一句，就不是建议。
    const STALE: Duration = Duration::from_secs(5 * 60);

    /// 这一眼看到的是不是一句值得提的建议。
    pub fn suggestion(&mut self, look: Look, now: Instant) -> Option<String> {
        let Look::At(passage) = look else { return None };
        let alone = passage.all.is_some_and(|all| all.trim() == passage.text.trim());
        if !passage.caret_first || !alone || passage.text.contains('\n') || !worth(&passage.text) {
            return None;
        }
        if let Some((_, first)) = self.0.iter().find(|(text, _)| *text == passage.text) {
            return (now.duration_since(*first) < Self::STALE).then_some(passage.text);
        }
        self.0.truncate(Self::MOST - 1);
        self.0.push_front((passage.text.clone(), now));
        Some(passage.text)
    }
}

/// 值不值得译：中文，有几个字。
fn worth(text: &str) -> bool {
    let chinese = text.chars().filter(|c| ('\u{3400}'..='\u{9fff}').contains(c)).count();
    chinese >= FEWEST && !is_foreign(text)
}

/// 是不是同一段改了几个字：头尾相同的部分占短的那段一半以上。
fn akin(before: &str, now: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (before.chars().collect(), now.chars().collect());
    let shorter = a.len().min(b.len());
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a.iter().rev().zip(b.iter().rev()).take(shorter - head).take_while(|(a, b)| a == b).count();
    shorter > 0 && (head + tail) * 2 >= shorter
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEAR: &str = "尾款麻烦这两天安排一下";

    fn at(all: &str, text: &str) -> Look {
        Look::At(Passage { field: vec![1], text: text.into(), all: Some(all.into()), ..Passage::default() })
    }

    fn one(text: &str) -> Look {
        at(text, text)
    }

    fn writes(act: Act) -> Option<String> {
        match act {
            Act::Write(passage) => Some(passage.text),
            _ => None,
        }
    }

    /// 点进一个空的输入框。
    fn blank() -> Watch {
        let mut watch = Watch::default();
        assert_eq!(watch.see(one(""), true), Act::Nothing);
        watch
    }

    #[test]
    fn a_pause_after_writing_asks_for_english_once() {
        let mut watch = blank();
        assert_eq!(watch.see(one("尾款麻烦"), false), Act::Nothing, "还在打字");
        assert_eq!(writes(watch.see(one(DEAR), true)).as_deref(), Some(DEAR));
        assert_eq!(watch.see(one(DEAR), true), Act::Nothing, "同一段不再译一遍");
        assert_eq!(watch.see(one(&format!("{DEAR}，谢谢")), false), Act::Away, "接着写就先收起来");
        assert!(writes(watch.see(one(&format!("{DEAR}，谢谢")), true)).is_some());
        assert_eq!(watch.see(one(""), false), Act::Away, "发出去了");
    }

    #[test]
    fn what_was_already_there_is_left_alone() {
        let mut watch = Watch::default();
        assert_eq!(watch.see(one(DEAR), true), Act::Nothing, "点进去就有的");
        let both = format!("{DEAR}\n合同我晚点发你看看");
        let mut watch = Watch::default();
        watch.see(at(&both, DEAR), true);
        assert_eq!(watch.see(at(&both, "合同我晚点发你看看"), true), Act::Nothing, "只是换了一行");
        let more = format!("{DEAR}\n合同我晚点发你看看，别急");
        assert!(writes(watch.see(at(&more, "合同我晚点发你看看，别急"), true)).is_some(), "动了笔就算");
        assert_eq!(watch.see(at(&more, DEAR), true), Act::Away, "回到没动过的那行");
    }

    #[test]
    fn deleting_words_and_dictating_a_whole_line_both_count_as_writing() {
        let mut watch = blank();
        assert!(writes(watch.see(one(DEAR), true)).is_some(), "语音输入一下子出来一整句");
        assert!(writes(watch.see(one("尾款麻烦安排一下"), true)).is_some());
    }

    #[test]
    fn a_hint_that_comes_back_after_sending_is_not_your_words() {
        let hint = |caret_first| {
            let Look::At(passage) = one("在这里输入消息，按 Enter 发送") else { unreachable!() };
            Look::At(Passage { caret_first, ..passage })
        };
        // 有的浏览器说光标在提示字前面，有的说在后面。
        for first in [true, false] {
            let mut watch = Watch::default();
            watch.see(hint(first), true);
            assert!(writes(watch.see(one(DEAR), true)).is_some());
            assert_eq!(watch.see(hint(first), true), Act::Away, "发出去了，英文收起来");
            assert_eq!(watch.see(hint(first), true), Act::Nothing, "提示字不译");
            watch.see(Look::Nothing, true);
            watch.see(one("合同"), true);
            assert_eq!(watch.see(hint(first), true), Act::Nothing, "切出去再回来也认得");
            assert!(writes(watch.see(one("合同也麻烦尽快寄给我们"), true)).is_some(), "接着写的照样译");
        }
        let mut watch = blank();
        watch.see(one(DEAR), true);
        assert_eq!(watch.see(hint(true), true), Act::Away, "第一次见到的提示字，靠光标也认得");
    }

    #[test]
    fn a_gray_suggestion_is_offered_but_a_fixed_hint_soon_is_not() {
        let gray = |text: &str| {
            let Look::At(passage) = one(text) else { unreachable!() };
            Look::At(Passage { caret_first: true, ..passage })
        };
        let (mut grays, now) = (Grays::default(), Instant::now());
        let later = now + Grays::STALE;
        assert_eq!(grays.suggestion(gray("把登录测试跑一遍"), now).as_deref(), Some("把登录测试跑一遍"));
        assert_eq!(grays.suggestion(gray("把登录测试跑一遍"), now).as_deref(), Some("把登录测试跑一遍"), "再按一次还在");
        assert_eq!(grays.suggestion(gray("把登录测试跑一遍"), later), None, "一直不变的是提示字");
        assert!(grays.suggestion(gray("顺便把文档也更新一下"), later).is_some());
        assert_eq!(grays.suggestion(one("用户自己写的一句话"), now), None);
        assert_eq!(grays.suggestion(gray("Ask Codex anything"), now), None);
    }

    #[test]
    fn a_very_long_document_counts_only_the_paragraph_being_changed() {
        let long = |text: &str| Look::At(Passage { field: vec![1], text: text.into(), ..Passage::default() });
        let mut watch = Watch::default();
        watch.see(long("第一段原来就有的话"), true);
        assert_eq!(watch.see(long(DEAR), true), Act::Nothing, "可能只是点到了别处");
        assert!(writes(watch.see(long(&format!("{DEAR}吧")), true)).is_some());
    }

    #[test]
    fn half_typed_pinyin_is_never_sent() {
        let mut watch = blank();
        let mut typing = Passage { field: vec![1], text: format!("{DEAR}xie'xie"), composing: true, ..Passage::default() };
        assert_eq!(watch.see(Look::At(typing.clone()), true), Act::Nothing);
        typing.composing = false;
        typing.text = format!("{DEAR}谢谢");
        typing.all = Some(typing.text.clone());
        assert!(writes(watch.see(Look::At(typing), true)).is_some());
    }

    #[test]
    fn escape_means_not_this_one() {
        let mut watch = blank();
        watch.see(one(DEAR), true);
        watch.dismiss();
        assert_eq!(watch.see(one(&format!("{DEAR}，谢谢")), true), Act::Nothing);
        assert_eq!(watch.see(one(""), true), Act::Nothing);
        assert!(writes(watch.see(one("合同我晚点发你看看"), true)).is_some(), "下一条照常");
    }

    #[test]
    fn undoing_the_english_does_not_bring_it_back() {
        let mut watch = blank();
        watch.see(one(DEAR), true);
        watch.finish();
        assert_eq!(watch.see(Look::Nothing, true), Act::Nothing, "贴之前选中了一下");
        assert_eq!(watch.see(one("Please arrange the final payment."), true), Act::Nothing);
        assert_eq!(watch.see(one(DEAR), true), Act::Nothing, "撤销回来的");
        assert!(writes(watch.see(one(&format!("{DEAR}，谢谢")), true)).is_some(), "又改了就再译");
    }

    #[test]
    fn short_words_and_english_are_not_worth_it() {
        for text in ["好的", "收到！", "Sounds good, talk later", "npm run build 好了"] {
            assert_eq!(blank().see(one(text), true), Act::Nothing, "{text}");
        }
        assert!(writes(blank().see(one("这个 PR 我晚点 review"), true)).is_some());
    }

    #[test]
    fn going_elsewhere_puts_it_away_and_starts_over() {
        let mut watch = blank();
        watch.see(one(DEAR), true);
        assert_eq!(watch.see(Look::Nothing, false), Act::Away);
        assert_eq!(watch.see(one(DEAR), true), Act::Nothing, "回来时已经写好的不算刚写的");
    }
}
