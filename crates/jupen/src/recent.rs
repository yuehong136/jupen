//! 刚才在这个窗口写出去的几句。有了它们，“他”“那个”“寄出去了”才译得准。
//!
//! 只在内存里，半小时就忘，退出就没了。换了窗口、换了聊天、换了说话的对象，都不带过去：
//! 上一句可能是说给别人的。

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::habits::Pair;
use crate::venue::bare;

const MOST: usize = 3;
pub const FRESH: Duration = Duration::from_secs(30 * 60);
/// 太长的只留开头，够听懂指的是什么。
const LONGEST: usize = 300;
/// 一共最多记这么多句，够在几个聊天之间来回切。
const ALL: usize = 24;

/// 在哪儿说的，说给谁的。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Talk {
    app: String,
    title: String,
    reader: String,
}

impl Talk {
    /// 窗口没有标题就认不出是不是同一个地方，不记。未读数变了不算换地方。
    pub fn new(app: &str, title: &str, reader: &str) -> Option<Self> {
        let title = bare(title);
        (!title.is_empty()).then(|| Self { app: app.into(), title, reader: reader.into() })
    }
}

#[derive(Default)]
pub struct Recent(VecDeque<(Talk, Instant, Pair)>);

impl Recent {
    pub fn add(&mut self, talk: Talk, chinese: &str, english: &str, now: Instant) {
        let short = |text: &str| text.trim().chars().take(LONGEST).collect::<String>();
        let said = (short(chinese), short(english));
        // 同一句改了又写，只留最后写出去的。
        self.0.retain(|(at, _, (old, _))| (at, old) != (&talk, &said.0));
        self.0.push_back((talk, now, said));
        while self.0.len() > ALL {
            self.0.pop_front();
        }
    }

    /// 过了时候的真的删掉，不只是不用。还剩的几句各到什么时候为止，先到的在前。
    pub fn tidy(&mut self, now: Instant) -> Vec<Instant> {
        self.0.retain(|(_, when, _)| now.saturating_duration_since(*when) < FRESH);
        self.0.iter().map(|(_, when, _)| *when + FRESH).collect()
    }

    /// 在这里刚说过的，先说的在前。
    pub fn at(&mut self, talk: &Talk, now: Instant) -> Vec<Pair> {
        self.tidy(now);
        let mut said: Vec<Pair> = self.0.iter().rev().filter(|(at, ..)| at == talk).take(MOST).map(|(.., said)| said.clone()).collect();
        said.reverse();
        said
    }
}

/// 给模型看的那一段。里面要是正好有收尾的标签，拆开它。
pub fn tag(earlier: &[Pair]) -> String {
    if earlier.is_empty() {
        return String::new();
    }
    let one = |(chinese, english): &Pair| format!("<sent>\n{}\n</sent>\n", format!("{chinese}\n{english}").replace("</", "< /"));
    format!("\n<earlier>\n{}</earlier>", earlier.iter().map(one).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(title: &str, reader: &str) -> Talk {
        Talk::new("wechat", title, reader).unwrap()
    }

    #[test]
    fn what_i_just_said_here_is_known_but_not_anywhere_else() {
        let (mut recent, now) = (Recent::default(), Instant::now());
        let here = talk("李姐", "coworker");
        for n in 0..5 {
            recent.add(here.clone(), &format!("第 {n} 句"), &format!("message {n}"), now);
        }
        let said: Vec<String> = recent.at(&here, now).into_iter().map(|(chinese, _)| chinese).collect();
        assert_eq!(said, ["第 2 句", "第 3 句", "第 4 句"]);
        assert_eq!(recent.at(&talk("(3) 李姐", "coworker"), now).len(), 3, "只是多了未读数");
        for elsewhere in [talk("王总", "coworker"), talk("李姐", "client")] {
            assert!(recent.at(&elsewhere, now).is_empty(), "换了聊天，或者换了说话的对象：{elsewhere:?}");
        }
        assert_eq!(Talk::new("wechat", " ", "coworker"), None);
    }

    #[test]
    fn it_is_forgotten_after_half_an_hour() {
        let (mut recent, now) = (Recent::default(), Instant::now());
        recent.add(talk("李姐", "coworker"), "报价改了一版", "I updated the quote.", now);
        assert_eq!(recent.at(&talk("李姐", "coworker"), now + Duration::from_secs(29 * 60)).len(), 1);
        assert!(recent.at(&talk("李姐", "coworker"), now + FRESH).is_empty());
        assert!(recent.0.is_empty(), "到时候就真的删掉，不只是不用");
        recent.add(talk("李姐", "coworker"), "报价改了一版", "I updated the quote.", now);
        assert_eq!(recent.tidy(now), [now + FRESH]);
        assert!(recent.tidy(now + FRESH).is_empty());
    }

    #[test]
    fn a_message_sent_again_counts_once() {
        let (mut recent, now) = (Recent::default(), Instant::now());
        let here = talk("李姐", "coworker");
        recent.add(here.clone(), "寄出去了", "I sent it.", now);
        recent.add(here.clone(), "寄出去了", "I sent them.", now);
        assert_eq!(recent.at(&here, now), [("寄出去了".to_owned(), "I sent them.".to_owned())]);
    }
}
