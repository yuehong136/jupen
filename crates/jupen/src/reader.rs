//! 说给谁听。
//!
//! 先从用户写的话里猜，猜的画朱线；用户选的、亲口说的画墨线。常见的五种有现成的说明，其余的人就用用户自己的叫法。

use crate::setup::{AUDIENCES, Choice};

/// 名字要放在墨条上，长了会把按钮挤出去。
const LONGEST_NAME: usize = 12;
const LONGEST_NOTE: usize = 24;
/// 习惯里用它表示对谁都这样，不能当成一个人。
pub const EVERYONE: &str = "everyone";
pub const AGENT: &str = "agent";

#[derive(Clone, Debug, PartialEq)]
pub struct Reader {
    pub name: String,
    /// 写给这个人要知道的，例如“客户，头一次联系”。多半是空的。
    pub about: String,
    /// 是猜的，用户还没说过。
    pub guessed: bool,
    /// 贴的时候中文原文也附上，英文引用在下面。不少开源项目要求用 AI 翻译的人这样写。
    pub sourced: bool,
}

/// 说的是哪家的 agent 都一样写。
const AGENTS: [&str; 9] = ["ai", "claude", "claudecode", "codex", "cursor", "windsurf", "copilot", "chatgpt", "gemini"];

/// 附原文的只有开源社区。文件里写成 `opensource+source`。
const SOURCED: &str = "+source";

impl From<&Choice> for Reader {
    fn from(choice: &Choice) -> Self {
        Self { name: choice.name.into(), about: String::new(), guessed: false, sourced: false }
    }
}

impl Default for Reader {
    fn default() -> Self {
        Self::from(&AUDIENCES[0])
    }
}

impl Reader {
    /// 模型或用户说的名字。太长的、文件里存不下的不要。
    pub fn named(name: &str, about: &str) -> Option<Self> {
        let name: String = name.chars().filter(|c| !c.is_whitespace()).collect();
        let about: String = about.split_whitespace().collect::<Vec<_>>().join(" ");
        let fits = |text: &str, longest| text.chars().count() <= longest && !text.contains(['=', '＝']);
        let good = !name.is_empty() && fits(&name, LONGEST_NAME) && !name.starts_with('#') && name != EVERYONE;
        if name.eq_ignore_ascii_case(AGENT) || AGENTS.iter().any(|agent| name.eq_ignore_ascii_case(agent)) {
            return AUDIENCES.iter().find(|choice| choice.id() == AGENT).map(Self::from);
        }
        let about = if fits(&about, LONGEST_NOTE) && about != name { about } else { String::new() };
        good.then_some(Self { name, about, guessed: false, sourced: false })
    }

    /// 从文件里读回来。
    pub fn from_id(id: &str) -> Option<Self> {
        if let Some(who) = id.strip_suffix(SOURCED).and_then(Self::from_id).filter(Self::may_be_sourced) {
            return Some(Self { sourced: true, ..who });
        }
        AUDIENCES.iter().find(|choice| choice.id() == id).map(Self::from).or_else(|| Self::named(id, ""))
    }

    pub fn preset(&self) -> Option<&'static Choice> {
        AUDIENCES.iter().find(|choice| choice.name == self.name)
    }

    /// 写进文件的名字。常见的几种沿用原来的写法，以前记住的都还认得。
    pub fn id(&self) -> &str {
        self.preset().map_or(&self.name, |choice| choice.id())
    }

    /// 写代码的 AI。它照字面办事，写法和给人看的不一样：一步写成，不润色，也不学谁的口气。
    pub fn is_agent(&self) -> bool {
        self.id() == AGENT
    }

    pub fn may_be_sourced(&self) -> bool {
        self.id() == "opensource"
    }

    /// 记在文件里的写法，连要不要附原文一起。
    pub fn saved(&self) -> String {
        [self.id(), if self.sourced { SOURCED } else { "" }].concat()
    }

    /// 界面上的叫法。用户自己起的名字照原样。
    pub fn label(&self) -> &str {
        match self.preset() {
            Some(_) if self.sourced => t!("reader.sourced"),
            Some(choice) => choice.label(),
            None => &self.name,
        }
    }

    /// 给模型看的说明。
    pub fn prompt(&self) -> String {
        match (self.preset(), self.about.as_str()) {
            (Some(choice), "") => choice.prompt.into(),
            (Some(choice), about) => format!("{} {about}", choice.prompt),
            (None, "") => self.name.clone(),
            (None, about) => format!("{}：{about}", self.name),
        }
    }

    /// 设置页上列着的：`王总（客户，头一次联系）`。
    pub fn describe(&self) -> String {
        if self.about.is_empty() { self.name.clone() } else { format!("{}（{}）", self.name, self.about) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anyone_can_be_a_reader_but_the_label_stays_short() {
        let boss = Reader::named(" 王 总 ", "客户，合作三年").unwrap();
        assert_eq!(
            (boss.id(), boss.prompt().as_str(), boss.describe().as_str()),
            ("王总", "王总：客户，合作三年", "王总（客户，合作三年）")
        );
        for bad in ["", "a=b", "#王总", EVERYONE, "一个长得放不进墨条里的称呼真的太长了"] {
            assert_eq!(Reader::named(bad, ""), None, "{bad}");
        }
        assert_eq!(Reader::named("投资人", "投资人").unwrap().about, "", "说明和名字一样就是没有说明");
        let client = Reader::from_id("client").unwrap();
        assert_eq!((client.name.as_str(), client.id()), ("客户", "client"));
        assert_eq!(client.prompt(), "A client, in a message or email.", "评测过的说明一个字不改");
    }

    #[test]
    fn any_coding_agent_is_just_an_agent() {
        for name in ["agent", "Claude Code", "codex", "Cursor", "AI"] {
            let who = Reader::named(name, "改代码的").unwrap();
            assert!(who.is_agent() && who.about.is_empty(), "{name}");
        }
        assert!(!Reader::named("Claudia", "").unwrap().is_agent());
    }

    #[test]
    fn keeping_the_original_changes_what_is_pasted_not_what_is_asked() {
        let sourced = Reader::from_id("opensource+source").unwrap();
        let plain = Reader::from_id("opensource").unwrap();
        assert!(sourced.sourced && !plain.sourced);
        assert_eq!((sourced.id(), sourced.prompt()), (plain.id(), plain.prompt()), "给模型看的不变");
        assert_eq!((sourced.saved(), plain.saved()), ("opensource+source".into(), "opensource".into()));
        assert!(Reader::from_id("client+source").is_none_or(|who| !who.sourced), "只有开源社区能附原文");
    }
}
