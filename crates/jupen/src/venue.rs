//! 在哪儿写：看窗口标题，认出是哪个网站、正和谁说话。
//!
//! 一个浏览器、一个聊天软件里，什么人都有，光记“在这个软件里说给谁”不够用。
//! 标题只在这台电脑上比对，不发给模型，也不进日志。

use crate::reader::Reader;

/// 标题里隔开各段的符号，两边都有空格才算。
const BREAKS: [&str; 7] = [" - ", " – ", " — ", " | ", " · ", " • ", " / "];
/// 一看就知道多半写给谁的网站。公司自己搭的 GitLab 不算，里面是同事。
const SITES: [(&str, &str, &str); 9] = [
    ("github", "github", "opensource"),
    ("gmail", "gmail", "client"),
    ("outlook", "outlook", "client"),
    ("x", "x", "public"),
    ("reddit", "reddit", "public"),
    ("hackernews", "hackernews", "public"),
    ("claude", "claude", "agent"),
    ("chatgpt", "chatgpt", "agent"),
    ("codex", "codex", "agent"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Venue {
    /// 按什么记“在这里说给谁”：标题上的人、网站，都没有就是软件。
    pub key: String,
    /// 还没选过时，多半是说给谁。
    pub likely: Option<String>,
}

impl Venue {
    pub fn of(app: &str, title: &str, people: &[Reader]) -> Self {
        let parts = parts(title);
        if let Some(who) = people.iter().find(|who| parts.iter().any(|part| *part == bare(&who.name))) {
            return Self { key: who.name.clone(), likely: Some(who.name.clone()) };
        }
        let site = if is_repository(title) { SITES.first() } else { SITES.iter().find(|(name, ..)| is_site(title, &parts, name)) };
        match site {
            Some((_, key, reader)) => Self { key: (*key).into(), likely: Some((*reader).into()) },
            None => Self { key: app.into(), likely: None },
        }
    }
}

fn is_site(title: &str, parts: &[String], name: &str) -> bool {
    // 一个字母太容易撞上，它总写成“… / X”。
    if name == "x" {
        title.split(" / ").skip(1).any(|rest| self::parts(rest).first().is_some_and(|part| part == name))
    } else {
        parts.iter().any(|part| part == name)
    }
}

/// 登录后的 GitHub 不写自己的名字，写“标题 · Issue #12 · 谁/哪个仓库”。
fn is_repository(title: &str) -> bool {
    let name = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let part = |part: &str| part.split_once('/').is_some_and(|(owner, repository)| name(owner) && name(repository));
    !title.contains("GitLab") && title.split(" · ").skip(1).any(|text| text.split(' ').next().is_some_and(part))
}

fn parts(title: &str) -> Vec<String> {
    let mut parts = vec![title];
    for by in BREAKS {
        parts = parts.into_iter().flat_map(|part| part.split(by)).collect();
    }
    parts.into_iter().map(bare).filter(|part| !part.is_empty()).collect()
}

/// 去掉空格、大小写和括号里的话：“(3) 王总 (DM)”就是“王总”。
pub fn bare(part: &str) -> String {
    let mut depth = 0_usize;
    let mut kept = String::new();
    for c in part.chars() {
        match c {
            '(' | '（' | '[' | '【' => depth += 1,
            ')' | '）' | ']' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 && !c.is_whitespace() => kept.extend(c.to_lowercase()),
            _ => {}
        }
    }
    kept.trim_matches(|c: char| !c.is_alphanumeric()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(title: &str) -> (String, Option<String>) {
        let people = ["王总", "John Smith", "老板"].map(|name| Reader::named(name, "").unwrap());
        let venue = Venue::of("chrome", title, &people);
        (venue.key, venue.likely)
    }

    #[test]
    fn the_window_title_says_who_is_reading() {
        for (title, key, likely) in [
            ("王总 (DM) - Acme - Slack", "王总", "王总"),
            ("(3) 王总", "王总", "王总"),
            ("Chat | John Smith | Microsoft Teams", "JohnSmith", "JohnSmith"),
            ("Window freezes on resize · Issue #12953 · anomalyco/rune - Google Chrome", "github", "opensource"),
            ("Fix the clipboard by someone · Pull Request #7 · yuehong136/jupen · GitHub — Mozilla Firefox", "github", "opensource"),
            ("Inbox (12) - me@example.com - Gmail - Google Chrome", "gmail", "client"),
            ("Home / X - Google Chrome", "x", "public"),
        ] {
            assert_eq!(at(title), (key.into(), Some(likely.into())), "{title}");
        }
    }

    #[test]
    fn a_title_that_only_mentions_someone_changes_nothing() {
        for title in [
            "",
            "微信",
            "给王总的报价.docx - Word",
            "老板要的报表.xlsx - Excel",
            "general (Channel) - Acme - Slack",
            "Fix login (#12) · Issues · web/portal · GitLab - Google Chrome",
            "X - notes - Obsidian",
            "and/or - Google Search - Google Chrome",
            "How GitHub works.md - Visual Studio Code",
        ] {
            assert_eq!(at(title), ("chrome".into(), None), "{title}");
        }
    }
}
