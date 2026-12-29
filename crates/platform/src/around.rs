//! 输入框周围的字：对方刚说了什么。只在用户打开了“看对话”、又按下快捷键时读一次。
//!
//! 只问界面接口，不截图；密码框和滚到看不见的地方不读。三个系统问法不同，挑哪些字是一样的。

use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::common::{Area, is_blank};

/// 一共最多要这么多个字，够看清最近几句。
pub const MOST: usize = 1200;
/// 输入框里、光标前后，各最多要这么多个字。
pub(crate) const OWN: usize = 500;
/// 有这么多就够听懂了，不再往外找。
pub(crate) const ENOUGH: usize = 200;
/// 往外找最多花这么久。
pub(crate) const SEARCH: Duration = Duration::from_millis(300);
/// 从输入框到窗口，最多这么多层。
pub(crate) const DEEPEST: usize = 60;
/// 从近到远，连着这么多个都滚出去了，再远的也不会露着。
const MISSES: usize = 20;
/// 认准焦点在哪个输入框，最多等这么久。
const HOLD: Duration = Duration::from_millis(120);

/// 看到的字，都是别人能改的：只能当成资料，不能当成吩咐。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    /// 输入框上方的，从上到下。
    pub above: String,
    /// 同一个输入框里，光标或选中的字前面的。
    pub before: String,
    /// 后面的。回邮件时，对方的信多半在这里。
    pub after: String,
}

impl Around {
    pub fn count(&self) -> usize {
        [&self.above, &self.before, &self.after].iter().map(|text| text.chars().count()).sum()
    }

    /// 输入框里的占了一些以后，上方还能要多少。
    pub(crate) fn room(&self) -> usize {
        MOST.saturating_sub(self.count())
    }
}

/// 正在看。
pub struct Looking {
    holding: Receiver<()>,
    answers: Receiver<Around>,
}

impl Looking {
    /// 等到认准了是哪个输入框。会拿走焦点的窗口，露面之前要等这一下。
    pub fn hold(&self) {
        let _ = self.holding.recv_timeout(HOLD);
    }

    /// 看到的字，最多等 `limit`。
    pub fn wait(&self, limit: Duration) -> Option<Around> {
        // 图片和表情在界面接口里是一个占位的字，没有意思。
        let words = |text: String| text.replace('\u{fffc}', "").trim().to_owned();
        self.answers.recv_timeout(limit).ok().map(|Around { above, before, after }| Around {
            above: words(above),
            before: words(before),
            after: words(after),
        })
    }
}

/// 在另一个线程上开始看，马上返回。
pub fn look() -> Looking {
    let (held, holding) = channel::<()>();
    let (answer, answers) = channel();
    thread::spawn(move || {
        if let Some(found) = crate::system::around::read(move || drop(held)).filter(|found| found.count() > 0) {
            let _ = answer.send(found);
        }
    });
    Looking { holding, answers }
}

/// 屏幕上的一小块字。
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub area: Area,
    pub text: String,
}

/// 输入框正上方的字，从上到下，离输入框近的先留。旁边的联系人列表和菜单不在正上方，不要。
pub(crate) fn above(mut pieces: Vec<Piece>, field: Area, room: usize) -> String {
    pieces.retain(|piece| !piece.text.chars().all(is_blank) && is_above(piece.area, field));
    pieces.sort_by_key(|piece| (piece.area.top, piece.area.left));
    let mut lines: Vec<(Area, String)> = Vec::new();
    for Piece { area, text } in pieces {
        let text = text.split(is_blank).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
        // 上下重叠超过较矮那块的一半，就算同一行：名字和时间常常挨着。
        let beside = lines.last_mut().filter(|(line, _)| {
            let shared = line.bottom.min(area.bottom) - line.top.max(area.top);
            shared * 2 > (line.bottom - line.top).min(area.bottom - area.top)
        });
        match beside {
            Some((_, line)) => *line = format!("{line} {text}"),
            None => lines.push((area, text)),
        }
    }
    let (mut left, mut kept) = (room, Vec::new());
    for (_, line) in lines.iter().rev() {
        let count = line.chars().count();
        if count > left {
            // 最上面那句装不下，只留后半截；太短的半截没有用。
            kept.extend((left > 40).then(|| tail(line, left)));
            break;
        }
        kept.push(line.clone());
        left -= (count + 1).min(left);
    }
    kept.reverse();
    kept.join("\n")
}

fn is_above(area: Area, field: Area) -> bool {
    let slack = (field.right - field.left) / 7;
    let middle = i32::midpoint(area.left, area.right);
    let real = area.right > area.left && area.bottom > area.top;
    real && area.bottom <= field.top + 4 && (field.left - slack..=field.right + slack).contains(&middle)
}

/// 只留最后这么多个字。
pub(crate) fn tail(text: &str, most: usize) -> String {
    let skip = text.chars().count().saturating_sub(most);
    text.chars().skip(skip).collect()
}

/// 只留开头这么多个字。
pub(crate) fn head(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// 界面上的一个控件。Mac 和 Linux 只能一个一个地问，每问一次都是一次跨进程调用。
#[cfg_attr(windows, allow(dead_code))]
pub(crate) trait Node: Clone + PartialEq {
    fn parent(&self) -> Option<Self>;
    fn children(&self) -> Vec<Self>;
    fn area(&self) -> Option<Area>;
    fn holds(&self) -> Holds;
    /// 再往外就出了这个窗口，或者出了网页、到了地址栏那一层。
    fn is_edge(&self) -> bool;
}

#[cfg_attr(windows, allow(dead_code))]
pub(crate) enum Holds {
    Text(String),
    /// 字在它里面的控件上。
    More,
    /// 密码框、藏起来的，不看。
    Secret,
}

/// 从输入框一层一层往外，每层从近到远看它前面的兄弟，够了就停。
///
/// Mac 不说一个控件是不是滚出去了，所以自己算：窗口和一层层的滚动区，露出来的部分越往里越小，落在外面的就是看不见的。
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn climb<N: Node>(field: &N, area: Area, room: usize) -> String {
    let began = Instant::now();
    let mut outers: Vec<(N, Option<Area>)> = Vec::new();
    let mut at = field.clone();
    while outers.len() < DEEPEST && began.elapsed() < SEARCH {
        let Some(outer) = at.parent() else { break };
        outers.push((outer.clone(), None));
        at = outer;
    }
    let mut view = None;
    for (outer, shown) in outers.iter_mut().rev() {
        // 和输入框都不沾边的，报的位置信不过。
        view = outer.area().filter(|outer| meets(*outer, area)).map_or(view, |outer| Some(within(view, outer)));
        *shown = view;
    }

    let (mut found, mut count, mut at) = (Vec::new(), 0, field.clone());
    for (outer, view) in outers {
        if count >= room || began.elapsed() >= SEARCH || at.is_edge() {
            break;
        }
        let mut waiting: Vec<(N, Option<Area>)> =
            outer.children().into_iter().take_while(|child| *child != at).map(|child| (child, view)).collect();
        let mut missed = 0;
        // 后放进去的先看，所以最近的那个在最后。
        while let Some((node, view)) = waiting.pop() {
            if count >= room || began.elapsed() >= SEARCH || missed >= MISSES {
                break;
            }
            let place = node.area().filter(|place| place.right > place.left && place.bottom > place.top);
            // 整块都在旁边或下面的，不往里看。问不出位置的可能只是个空壳。
            if place.is_some_and(|place| place.top >= area.top || place.right <= area.left || place.left >= area.right) {
                continue;
            }
            if let (Some(place), Some(view)) = (place, view)
                && !meets(place, view)
            {
                missed += 1;
                continue;
            }
            match (node.holds(), place) {
                (Holds::Text(text), Some(place)) if is_above(place, area) && view.is_none_or(|view| shows(place, view)) => {
                    missed = 0;
                    count += text.chars().count();
                    found.push(Piece { area: place, text });
                }
                (Holds::More, _) => {
                    let view = place.map_or(view, |place| Some(within(view, place)));
                    waiting.extend(node.children().into_iter().map(|child| (child, view)));
                }
                _ => {}
            }
        }
        if count >= ENOUGH {
            break;
        }
        at = outer;
    }
    above(found, area, room)
}

/// 两块上下重叠的部分。左右不管：滚动区几乎都是上下滚。
fn within(view: Option<Area>, place: Area) -> Area {
    view.map_or(place, |view| Area { top: view.top.max(place.top), bottom: view.bottom.min(place.bottom), ..place })
}

fn meets(one: Area, other: Area) -> bool {
    one.top < other.bottom && one.bottom > other.top
}

/// 至少露出一半。
fn shows(place: Area, view: Area) -> bool {
    (view.top..view.bottom).contains(&i32::midpoint(place.top, place.bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELD: Area = Area { left: 300, top: 800, right: 1000, bottom: 860 };

    fn piece(left: i32, top: i32, wide: i32, text: &str) -> Piece {
        Piece { area: Area { left, top, right: left + wide, bottom: top + 20 }, text: text.into() }
    }

    #[test]
    fn it_reads_the_chat_above_and_not_the_contacts_beside() {
        let screen = vec![
            piece(320, 760, 200, "那个合同\u{200b}客户签了吗"),
            piece(320, 700, 60, "李姐"),
            piece(390, 702, 50, "10:32"),
            piece(20, 700, 200, "王总：下周涨薪的事先别说"),
            piece(700, 820, 100, "正在打的字"),
            piece(320, 880, 100, "发送"),
            piece(900, 730, 90, "好的"),
        ];
        assert_eq!(above(screen, FIELD, MOST), "李姐 10:32\n好的\n那个合同 客户签了吗");
    }

    #[test]
    fn when_there_is_too_much_the_nearest_words_win() {
        let screen = (0..20).map(|n| piece(320, 100 + n * 30, 300, &format!("第 {n:02} 句，一共十二个字"))).collect();
        let seen = above(screen, FIELD, 45);
        assert_eq!(seen, "第 17 句，一共十二个字\n第 18 句，一共十二个字\n第 19 句，一共十二个字");
        assert_eq!(above(vec![piece(320, 100, 600, &"很".repeat(3000))], FIELD, MOST).chars().count(), MOST);
    }

    #[derive(Clone, PartialEq)]
    struct Fake(&'static [(usize, i32, i32, &'static str)], usize);

    impl Node for Fake {
        fn parent(&self) -> Option<Self> {
            (self.1 != 0).then(|| Self(self.0, self.0[self.1].0))
        }
        fn children(&self) -> Vec<Self> {
            (1..self.0.len()).filter(|&n| self.0[n].0 == self.1).map(|n| Self(self.0, n)).collect()
        }
        fn area(&self) -> Option<Area> {
            let (_, left, top, text) = self.0[self.1];
            let tall = if text == "滚动区" { 500 } else { 20 };
            (!text.is_empty()).then_some(Area { left, top, right: left + 200, bottom: top + tall })
        }
        fn holds(&self) -> Holds {
            match self.0[self.1].3 {
                "" | "滚动区" => Holds::More,
                "密码" => Holds::Secret,
                text => Holds::Text(text.into()),
            }
        }
        fn is_edge(&self) -> bool {
            self.1 == 1
        }
    }

    #[test]
    fn it_climbs_outward_and_never_leaves_the_page() {
        // 0 窗口，1 网页，2 消息区，3 输入区，4 输入框；地址栏在网页外面。
        const TREE: &[(usize, i32, i32, &str)] = &[
            (0, 0, 0, ""),
            (0, 0, 0, ""),
            (1, 0, 0, ""),
            (1, 0, 0, ""),
            (3, 300, 800, "输入框"),
            (2, 320, 600, "报价发了吗"),
            (2, 320, 700, "客户在催"),
            (2, 320, 750, "密码"),
            (0, 320, 10, "https://example.com/?token=1"),
        ];
        let field = Fake(TREE, 4);
        assert_eq!(climb(&field, FIELD, MOST), "报价发了吗\n客户在催");
    }

    #[test]
    fn what_has_scrolled_away_is_not_read() {
        // 滚动区从 300 到 800，更早的话还在界面上，只是滚到它上面去了。
        const TREE: &[(usize, i32, i32, &str)] = &[
            (0, 0, 0, ""),
            (0, 0, 0, ""),
            (1, 300, 200, "群名"),
            (1, 300, 300, "滚动区"),
            (1, 300, 800, "输入框"),
            (3, 320, -900, "上周的话"),
            (3, 320, 210, "刚滚上去"),
            (3, 320, 282, "只露一点"),
            (3, 320, 294, "露出多半"),
            (3, 320, 700, "客户在催"),
        ];
        assert_eq!(climb(&Fake(TREE, 4), FIELD, MOST), "群名\n露出多半\n客户在催");
        // 整页一起滚：输入框和对话在同一个滚动区里。
        const PAGE: &[(usize, i32, i32, &str)] = &[
            (0, 0, 0, ""),
            (0, 0, 0, ""),
            (1, 300, 400, "滚动区"),
            (2, 320, 100, "滚上去了"),
            (2, 320, 600, "看得见"),
            (2, 300, 800, "输入框"),
        ];
        assert_eq!(climb(&Fake(PAGE, 5), FIELD, MOST), "看得见");
    }
}
