//! 写出去以后，用户又把英文改成了什么。用户在设置里打开了才看。
//!
//! 只看刚写进去的那一段：发出去了、换了窗口、改了别处，或者过了三分钟，就不再看。
//! 学到的先记成“改过一次”，下次用得上时问一声，用户点头才算记住。

use std::thread;
use std::time::{Duration, Instant};

use platform::passage;

use crate::slip::has_chinese;

/// 隔这么久看一眼。用户没碰过键盘就不看。
const TICK: Duration = Duration::from_millis(250);
const LONGEST: Duration = Duration::from_secs(180);
/// 有的软件过一会儿才说里面有什么。
const APPEARS: Duration = Duration::from_secs(3);

/// 那一段英文在输入框的哪里：前面是什么，后面是什么。
#[derive(Debug, PartialEq)]
struct Spot {
    before: String,
    after: String,
}

impl Spot {
    /// 找不到，或者有不止一处，就不知道该看哪一段。
    fn find(all: &str, english: &str) -> Option<Self> {
        let mut found = all.match_indices(english);
        let (Some((at, _)), None) = (found.next(), found.next()) else { return None };
        Some(Self { before: all[..at].into(), after: all[at + english.len()..].into() })
    }

    /// 那一段现在写着什么。前后也变了，多半是发出去了。
    fn now<'a>(&self, all: &'a str) -> Option<&'a str> {
        all.strip_prefix(&self.before)?.strip_suffix(&self.after)
    }
}

/// 看着刚写进去的 `english`，直到用户改完。改过就交回改成的样子。`still`：还要不要接着看。
pub fn watch(english: &str, still: impl Fn() -> bool) -> Option<String> {
    let english = plain(english);
    let (began, window) = (Instant::now(), passage::front());
    let spot = loop {
        if let Some(spot) = passage::written().and_then(|all| Spot::find(&plain(&all), &english)) {
            break spot;
        }
        if began.elapsed() > APPEARS || !still() {
            return None;
        }
        thread::sleep(TICK);
    };
    // 停下来一拍、字没再变，才算改好了：打到一半就发出去的，不能当成一个词。
    let (mut last, mut typing, mut touched) = (english.clone(), english.clone(), passage::last_input());
    while still() && began.elapsed() < LONGEST && passage::front() == window {
        thread::sleep(TICK);
        let input = passage::last_input();
        if input == touched {
            last.clone_from(&typing);
            continue;
        }
        touched = input;
        // 问不到、对不上，都当作这一段已经不在了。
        let Some(all) = passage::written().map(|all| plain(&all)) else { break };
        match spot.now(&all) {
            Some(now) if !now.trim().is_empty() => {
                let now = now.trim().to_owned();
                if now == typing {
                    last.clone_from(&now);
                }
                typing = now;
            }
            _ => break,
        }
    }
    corrected(&english, &last).then_some(last)
}

/// 改了几个词才算。只在后面接着写、撤销回中文、整句重写，都看不出用户的习惯。
fn corrected(english: &str, now: &str) -> bool {
    if now.contains(english) || has_chinese(now) {
        return false;
    }
    let (old, new) = (words(english), words(now));
    old != new && shared(&old, &new) * 2 >= old.len().min(new.len()).max(1)
}

fn words(text: &str) -> Vec<String> {
    let word = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    text.split_whitespace().map(word).filter(|word| !word.is_empty()).collect()
}

/// 前后顺序不变时，最多有几个词是一样的。
fn shared(old: &[String], new: &[String]) -> usize {
    let mut row = vec![0; new.len() + 1];
    for word in old {
        let mut corner = 0;
        for (at, other) in new.iter().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if word == other { corner + 1 } else { above.max(row[at]) };
            corner = above;
        }
    }
    row[new.len()]
}

/// 编辑器会自己换引号和空白，那不是用户改的。
fn plain(text: &str) -> String {
    passage::same_form(text).replace(['‘', '’'], "'").replace(['“', '”'], "\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: &str = "I need to check with my manager first.";

    #[test]
    fn it_watches_only_the_part_it_wrote() {
        let spot = Spot::find("Hi Bob,\nI need to check with my manager first.\nThanks", ENGLISH).unwrap();
        assert_eq!(spot.now("Hi Bob,\nI need to check with my boss first.\nThanks"), Some("I need to check with my boss first."));
        assert_eq!(spot.now(""), None, "发出去了");
        assert_eq!(spot.now("Hello Bob,\nI need to check with my boss first.\nThanks"), None, "改的是别处");
        assert_eq!(Spot::find(&format!("{ENGLISH} {ENGLISH}"), ENGLISH), None, "有两处，不知道是哪个");
    }

    #[test]
    fn only_a_real_correction_counts() {
        assert!(corrected(ENGLISH, "I need to check with my boss first."));
        assert!(corrected(ENGLISH, "need to check with my manager"));
        for (now, why) in [
            (ENGLISH, "没改"),
            ("I need to check with my manager first. Will ping you after.", "接着往下写"),
            ("i need to check with my manager first", "只动了大小写和标点"),
            ("等我跟老板对一下", "撤销了"),
            ("Never mind, let's talk tomorrow at the office", "整句重写"),
        ] {
            assert!(!corrected(ENGLISH, now), "{why}");
        }
    }
}
