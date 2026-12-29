//! 用久了记下来的习惯，都在 `%APPDATA%\Jupen`，一行一条“左 = 右”，用记事本就能改。
//!
//! - `terms.txt`：固定译法。
//! - `manners.txt`：说给谁听时，话要写成什么样。
//! - `samples.txt`：用户自己写过的英文，见 `samples.rs`。只有它是一段一段的。
//! - `readers.txt`：在哪个软件里说给谁听。
//! - `people.txt`：用户亲口说过的人，和写给他们要知道的。
//! - `live.txt`：在哪些软件里边打边译。
//! - `noticed.txt`：换过一次、还没记住的词。在纸条上换的，同样的换法来第二次才问；写出去以后又改的，
//!   下次用到这个词就问。都只问一次。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::reader::{AGENT, EVERYONE, Reader};
use crate::samples;
use crate::setup;
use crate::venue::Venue;

const TERMS: &str = "terms.txt";
const READERS: &str = "readers.txt";
const PEOPLE: &str = "people.txt";
const LIVE: &str = "live.txt";
const MANNERS: &str = "manners.txt";
const NOTICED: &str = "noticed.txt";
const SAMPLES: &str = "samples.txt";
/// 一条要求走到哪一步了：提过一次、问过要不要记住、记住了。
const ONCE: &str = "提过";
const ASKED: &str = "问过";
/// 又提了一次，可当时纸条已经收起来了：下次写给这个人时问。
const DUE: &str = "该问";
const KEPT: &str = "记住";
/// 问过的换法，后面打个勾。
const TICK: &str = " ✓";
/// 写出去以后用户自己改的，下次用到就问。
const PENCIL: &str = " ✎";
/// 一句话最多带这么多条译法。从表格粘进来几千条也不怕。
const MOST_TERMS: usize = 40;
/// 一次最多照着这么多条要求写，多了会互相打架。
const MOST_MANNERS: usize = 6;
/// 认“是不是又提了一次”时，往回看这么多条。
const LOOK_BACK: usize = 12;
/// 换来换去是在挑“谁”，不是在挑说法，记住了反而添乱。
const WHO: [&str; 18] =
    ["i", "me", "my", "we", "us", "our", "you", "your", "he", "him", "his", "she", "her", "they", "them", "their", "it", "its"];
/// 邮件软件里，没改过之前先当成写给客户。
const MAIL: [&str; 5] = ["outlook", "olk", "hxoutlook", "thunderbird", "foxmail"];
/// 整个软件就是用来跟 agent 说话的，没改过之前先当成写给它。VS Code 里还写文档和注释，不替用户猜。
/// 前一半是程序名，只看第一个词：Trae CN、Antigravity IDE 都算，Grok Build 是改名后的 Cursor，Devin 是改名后的 Windsurf。后一半是 Mac 上的标识。
const AGENTS: [&str; 30] = [
    "cursor",
    "grok",
    "windsurf",
    "devin",
    "claude",
    "codex",
    "chatgpt",
    "antigravity",
    "kiro",
    "trae",
    "opencode",
    "conductor",
    "codebuddy",
    "qoder",
    "com.todesktop.230313mzl4w4u92",
    "com.exafunction.windsurf",
    "com.anthropic.claudefordesktop",
    "com.openai.codex",
    "com.openai.chat",
    "com.google.antigravity",
    "com.google.antigravity-ide",
    "dev.kiro.desktop",
    "com.trae.app",
    "cn.trae.app",
    "ai.opencode.desktop",
    "com.conductor.app",
    "com.tencent.codebuddy",
    "com.tencent.codebuddycn",
    "com.qoder.app",
    "com.qodercn.app",
];
/// 按 Tab 换人时最多带上这么多个，再多就不如直接说。
const MOST_PEOPLE: usize = 6;
/// 听写时最多提示这么多个词，多了反而会乱听。
const MOST_WORDS: usize = 50;

pub type Pair = (String, String);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Habits {
    /// 自动测试没有文件夹，只记在内存里。
    folder: Option<PathBuf>,
    terms: Vec<Pair>,
    readers: Vec<Pair>,
    people: Vec<Pair>,
    /// 左边是“谁 要求”，例如 `client 语气软一点`，右边是走到哪一步了。
    manners: Vec<Pair>,
    noticed: Vec<Pair>,
    /// 程序名和给人看的名字，例如 `chrome = Google Chrome`。
    live: Vec<Pair>,
    /// 写给谁的，和那段英文。旧的在前。
    samples: Vec<Pair>,
}

impl Habits {
    pub fn load(live: bool) -> Self {
        let mut habits = Self { folder: setup::folder().filter(|_| live), ..Self::default() };
        habits.reload();
        habits
    }

    /// 用户可能刚用记事本改过，所以每次用之前都重读，几毫秒的事。设置页上列着的变了就返回 `true`。
    pub fn reload(&mut self) -> bool {
        let Some(folder) = &self.folder else { return false };
        // 不存在或读不了，就当还没记过。
        let read = |name| pairs(&String::from_utf8_lossy(&fs::read(folder.join(name)).unwrap_or_default()));
        let before = self.people();
        self.readers = read(READERS);
        self.people = read(PEOPLE);
        self.noticed = read(NOTICED);
        self.live = read(LIVE);
        let samples = samples::read(&String::from_utf8_lossy(&fs::read(folder.join(SAMPLES)).unwrap_or_default()));
        let new = (read(TERMS), read(MANNERS), samples);
        let changed = new.0 != self.terms || new.1 != self.manners || new.2 != self.samples;
        (self.terms, self.manners, self.samples) = new;
        changed || self.people() != before
    }

    pub fn terms(&self) -> &[Pair] {
        &self.terms
    }

    /// 这几段话里用得上的固定译法。
    pub fn terms_in(&self, texts: &[&str]) -> Vec<Pair> {
        let texts: Vec<String> = texts.iter().map(|text| text.to_lowercase()).collect();
        let used = |(chinese, _): &&Pair| texts.iter().any(|text| text.contains(&chinese.to_lowercase()));
        self.terms.iter().filter(used).take(MOST_TERMS).cloned().collect()
    }

    /// 听写时提示的词，新记的优先。
    pub fn words(&self) -> Vec<String> {
        self.terms.iter().rev().flat_map(|(chinese, english)| [chinese.clone(), english.clone()]).take(MOST_WORDS).collect()
    }

    pub fn learn(&mut self, chinese: &str, english: &str) -> io::Result<()> {
        put(&mut self.terms, chinese, Some(english));
        self.save(TERMS, t!("habits.file.terms"), chinese, Some(english))
    }

    /// 不要这条了。用户改英文时又换上它，也别再来问。
    pub fn forget(&mut self, chinese: &str) -> io::Result<()> {
        if let Some((_, english)) = self.terms.iter().find(|(c, _)| same(c, chinese)).cloned() {
            self.set_noticed(chinese, &format!("{english}{TICK}"))?;
        }
        put(&mut self.terms, chinese, None);
        self.save(TERMS, "", chinese, None)
    }

    /// 上次也是这么换的，还没问过：该问问要不要记住了。
    pub fn seen(&self, chinese: &str, english: &str) -> bool {
        self.noticed.iter().any(|(c, e)| same(c, chinese) && same(e.trim_end_matches(PENCIL), english))
            && !self.terms.iter().any(|(c, e)| same(c, chinese) && same(e, english))
    }

    /// 写出去以后，用户自己把 `chinese` 的英文改成了 `english`。已经记着的、问过的，不再记。
    pub fn corrected(&mut self, chinese: &str, english: &str) -> io::Result<()> {
        let known = self.terms.iter().any(|(c, e)| same(c, chinese) && same(e, english));
        let asked = self.noticed.iter().any(|(c, e)| same(c, chinese) && same(e, &format!("{english}{TICK}")));
        if known || asked || !tidy(chinese, english) {
            return Ok(());
        }
        self.set_noticed(chinese, &format!("{english}{PENCIL}"))
    }

    /// 这句话里有没有用户上次亲手改过的词：（中文，改成的英文）。
    pub fn correction_in(&self, source: &str) -> Option<Pair> {
        let source = source.to_lowercase();
        let used = |(chinese, english): &Pair| {
            let english = english.strip_suffix(PENCIL)?;
            source.contains(&chinese.to_lowercase()).then(|| (chinese.clone(), english.to_owned()))
        };
        self.noticed.iter().rev().find_map(used)
    }

    /// 问过了，不管用户点没点头，都不再问。
    pub fn asked_term(&mut self, (chinese, english): &Pair) -> io::Result<()> {
        self.set_noticed(chinese, &format!("{english}{TICK}"))
    }

    fn set_noticed(&mut self, chinese: &str, english: &str) -> io::Result<()> {
        put(&mut self.noticed, chinese, Some(english));
        self.save(NOTICED, t!("habits.file.noticed"), chinese, Some(english))
    }

    /// 用户照这个换法写出去了。
    pub fn notice(&mut self, chinese: &str, english: &str) -> io::Result<()> {
        if !tidy(chinese, english) {
            return Ok(());
        }
        let asked = format!("{english}{TICK}");
        let new = match self.noticed.iter().find(|(c, _)| same(c, chinese)) {
            Some((_, old)) if same(old, &asked) => return Ok(()),
            Some((_, old)) if same(old.trim_end_matches(PENCIL), english) => asked,
            _ => english.to_owned(),
        };
        self.set_noticed(chinese, &new)
    }

    /// 写给这类读者时，话要写成什么样。新记的在前。
    pub fn manners(&self, reader: &str) -> Vec<String> {
        let kept = self.manners.iter().rev().filter(|(_, step)| step == KEPT);
        kept.filter_map(|(key, _)| wish_for(key, reader)).take(MOST_MANNERS).map(str::to_owned).collect()
    }

    pub fn samples(&self) -> &[Pair] {
        &self.samples
    }

    /// 写给这个人时，照着写的那几段。agent 不看口气，不用照谁的。
    pub fn samples_for(&self, reader: &str) -> Vec<String> {
        if reader == AGENT { Vec::new() } else { samples::pick(&self.samples, reader) }
    }

    /// 以后写给 `reader` 都照这段的口气。`text` 是 `samples::fit` 收拾过的。
    pub fn add_sample(&mut self, reader: &str, text: &str) -> io::Result<()> {
        samples::add(&mut self.samples, reader, text);
        self.save_samples()
    }

    pub fn drop_sample(&mut self, text: &str) -> io::Result<()> {
        self.samples.retain(|(_, old)| old != text);
        self.save_samples()
    }

    fn save_samples(&self) -> io::Result<()> {
        let Some(folder) = &self.folder else { return Ok(()) };
        fs::create_dir_all(folder)?;
        let path = folder.join(SAMPLES);
        let old = match fs::read(&path) {
            Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        replace(&path, &samples::write(&self.samples, old.as_deref()))
    }

    /// 这类读者名下提过的要求，记没记住的都算：（整条，要求）。
    pub fn wishes(&self, reader: &str) -> Vec<Pair> {
        let all = self.manners.iter().rev();
        all.filter_map(|(key, _)| Some((key.clone(), wish_for(key, reader)?.to_owned()))).take(LOOK_BACK).collect()
    }

    /// 设置页上列着的：（整条，给用户看的话）。
    pub fn kept_manners(&self) -> Vec<Pair> {
        self.manners.iter().filter(|(_, step)| step == KEPT).map(|(key, _)| (key.clone(), describe(key))).collect()
    }

    /// 用户提了一条以后也用得上的要求。`earlier` 是问的时候列给模型看的那份。
    pub fn wish(&mut self, wish: &Wish, earlier: &[Pair]) -> io::Result<Heard> {
        let told = |number: usize| number.checked_sub(1).and_then(|at| earlier.get(at)).map(|(key, _)| key.clone());
        let key = format!("{} {}", wish.reader, wish.text);
        let mine = |old: &String| old.split_once(' ').is_some_and(|(who, _)| who == wish.reader);
        let step = |habits: &Self, key: &str| habits.manners.iter().find(|(k, _)| same(k, key)).map(|(_, step)| step.clone());
        if wish.lasting {
            // 换了说法，或者改了主意，旧的那条就不要了。
            for old in [told(wish.same_as), told(wish.overturns)].into_iter().flatten().filter(mine).filter(|old| !same(old, &key)) {
                self.drop_manner(&old)?;
            }
            self.set_manner(&key, KEPT)?;
            return Ok(Heard::Kept(kept(&key)));
        }
        // 只说这一次要反着来，记住的不动；没记住的就当没提过。
        if let Some(old) = told(wish.overturns)
            && step(self, &old).is_some_and(|step| step != KEPT)
        {
            self.drop_manner(&old)?;
        }
        let again = told(wish.same_as).or_else(|| step(self, &key).map(|_| key.clone()));
        match again.and_then(|old| step(self, &old).map(|step| (old, step))) {
            Some((old, step)) if step == ONCE => Ok(Heard::Again(old)),
            Some(_) => Ok(Heard::Nothing),
            None => self.set_manner(&key, ONCE).map(|()| Heard::Nothing),
        }
    }

    /// 又提了一次，可纸条已经收起来了，留着下次问。
    pub fn ask_later(&mut self, key: &str) -> io::Result<()> {
        self.set_manner(key, DUE)
    }

    /// 写给 `reader` 时，该问的那一条。
    pub fn due(&self, reader: &str) -> Option<String> {
        self.manners.iter().find(|(key, step)| step == DUE && wish_for(key, reader).is_some()).map(|(key, _)| key.clone())
    }

    pub fn asked_about(&mut self, key: &str) -> io::Result<()> {
        self.set_manner(key, ASKED)
    }

    pub fn keep_manner(&mut self, key: &str) -> io::Result<()> {
        self.set_manner(key, KEPT)
    }

    pub fn drop_manner(&mut self, key: &str) -> io::Result<()> {
        put(&mut self.manners, key, None);
        self.save(MANNERS, "", key, None)
    }

    fn set_manner(&mut self, key: &str, step: &str) -> io::Result<()> {
        put(&mut self.manners, key, Some(step));
        let note = "# 说给谁听时话要写成什么样。写“记住”的才照着做，“提过”“问过”的只是记个次数。\n\
                    # coworker 同事，agent 写代码的 AI，client 客户，opensource 开源社区，public 所有人，everyone 对谁都这样。";
        self.save(MANNERS, note, key, Some(step))
    }

    /// 在哪些软件里边打边译：（程序名，给人看的名字）。
    pub fn live(&self) -> &[Pair] {
        &self.live
    }

    pub fn set_live(&mut self, (app, title): &Pair, on: bool) -> io::Result<()> {
        let title = on.then_some(title.as_str());
        put(&mut self.live, app, title);
        self.save(LIVE, t!("habits.file.live"), app, title)
    }

    /// 在这里说给谁听，和按什么记着：上次选的算数，没选过就看窗口标题，再看是什么软件。
    /// `terminal`：是终端。在那里要写成英文的，多半是给 agent 的吩咐。
    pub fn reader(&self, app: &str, title: &str, terminal: bool) -> (String, Option<Reader>) {
        let known: Vec<Reader> = self.people.iter().filter_map(|(name, _)| self.who(name)).collect();
        let Venue { key, likely } = Venue::of(app, title, &known);
        let picked = self.readers.iter().find(|(name, _)| *name == key).and_then(|(_, id)| self.who(id));
        let by_app = || match app {
            _ if MAIL.contains(&app) => Some("client".into()),
            _ if terminal || app.split(' ').next().is_some_and(|name| AGENTS.contains(&name)) => Some(AGENT.into()),
            _ => None,
        };
        let likely = likely.or_else(by_app);
        // 没选过的都是猜的，画朱线。
        let reader = picked.or_else(|| Some(Reader { guessed: true, ..self.who(&likely?)? }));
        (key, reader)
    }

    /// `key`：`reader` 说的“按什么记着”。
    pub fn remember_reader(&mut self, key: &str, reader: &Reader) -> io::Result<()> {
        let who = reader.saved();
        put(&mut self.readers, key, Some(&who));
        let note = t!("habits.file.readers");
        self.save(READERS, note, key, Some(&who))
    }

    /// 按名字找人：常见的几种，写中文或文件里的叫法都行；别的就是一个名字。
    pub fn reader_called(&self, name: &str) -> Option<Reader> {
        self.who(name.trim()).or_else(|| Reader::named(name, ""))
    }

    fn who(&self, id: &str) -> Option<Reader> {
        let about = self.people.iter().find(|(name, _)| name == id).map_or("", |(_, about)| about);
        Reader::from_id(id).map(|who| if who.preset().is_some() { who } else { Reader::named(id, about).unwrap_or(who) })
    }

    /// 常见的几种以外，用户还说给过谁。新的在前。
    pub fn people(&self) -> Vec<Reader> {
        let said = self.people.iter().rev().map(|(name, _)| name.as_str());
        let picked = self.readers.iter().rev().map(|(_, id)| id.as_str());
        let wished = self.manners.iter().rev().filter_map(|(key, _)| key.split_once(' ')).map(|(who, _)| who);
        let mut people: Vec<Reader> = Vec::new();
        for who in said.chain(picked).chain(wished).filter_map(|id| self.who(id)) {
            if people.len() == MOST_PEOPLE {
                break;
            }
            if who.preset().is_none() && people.iter().all(|known| known.name != who.name) {
                people.push(who);
            }
        }
        people
    }

    /// 用户亲口说了是写给谁的。
    pub fn meet(&mut self, who: &Reader) -> io::Result<()> {
        if who.preset().is_some() {
            return Ok(());
        }
        // 这次没说什么新的，别把以前记的冲掉。
        let about = match self.people.iter().find(|(name, _)| *name == who.name) {
            Some((_, known)) if who.about.is_empty() => known.clone(),
            _ if who.about.is_empty() => who.name.clone(),
            _ => who.about.clone(),
        };
        put(&mut self.people, &who.name, Some(&about));
        let note = t!("habits.file.people");
        self.save(PEOPLE, note, &who.name, Some(&about))
    }

    /// 不再记着这个人，对他的要求也一起删。
    pub fn drop_person(&mut self, name: &str) -> io::Result<()> {
        put(&mut self.people, name, None);
        self.save(PEOPLE, "", name, None)?;
        for (app, _) in self.readers.clone().into_iter().filter(|(key, id)| id == name || key == name) {
            put(&mut self.readers, &app, None);
            self.save(READERS, "", &app, None)?;
        }
        for (key, _) in self.manners.clone().into_iter().filter(|(key, _)| key.split_once(' ').is_some_and(|(who, _)| who == name)) {
            self.drop_manner(&key)?;
        }
        if self.samples.iter().any(|(who, _)| who == name) {
            self.samples.retain(|(who, _)| who != name);
            self.save_samples()?;
        }
        Ok(())
    }

    /// 固定译法存在哪个文件。
    pub fn terms_file(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(|folder| folder.join(TERMS))
    }

    /// 只动这一条，用户自己写的说明和别的条目原样留着。
    fn save(&self, name: &str, heading: &str, left: &str, right: Option<&str>) -> io::Result<()> {
        let Some(folder) = &self.folder else { return Ok(()) };
        fs::create_dir_all(folder)?;
        let path = folder.join(name);
        let old = match fs::read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => format!("{heading}\n"),
            // 正被占着、没权限：不能当成空的写回去，会冲掉用户记的东西。
            Err(e) => return Err(e),
        };
        let mut lines: Vec<String> =
            old.lines().filter(|line| pair(line).is_none_or(|(l, _)| !same(&l, left))).map(str::to_owned).collect();
        lines.extend(right.map(|right| format!("{left} = {right}")));
        replace(&path, &(lines.join("\n") + "\n"))
    }
}

/// 先写到旁边再改名，断电也不会留下半个文件。
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let draft = path.with_extension("tmp");
    fs::write(&draft, text)?;
    fs::rename(draft, path)
}

/// 用户口头提的、别的消息也用得上的一条要求。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    pub text: String,
    /// 说了“以后都这样”。
    pub lasting: bool,
    pub reader: String,
    /// 和之前第几条是一回事，从 1 数，0 是没有。
    pub same_as: usize,
    /// 和之前第几条正相反。
    pub overturns: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Nothing,
    /// 记住了，这是给用户看的话。
    Kept(String),
    /// 又提了一次，该问问要不要记住：这是整条。
    Again(String),
}

/// `client 语气软一点` 里的要求，不是说给这类读者的就没有。
fn wish_for<'a>(key: &'a str, reader: &str) -> Option<&'a str> {
    let (who, wish) = key.split_once(' ')?;
    (who == reader || who == EVERYONE).then_some(wish.trim())
}

/// 拆成说给谁听（对谁都这样就是空的）和要求。
fn split(key: &str) -> (Option<Reader>, &str) {
    let (who, wish) = key.split_once(' ').unwrap_or((EVERYONE, key));
    (Reader::from_id(who), wish)
}

/// 设置页上列着的：`给客户：语气软一点`。
fn describe(key: &str) -> String {
    let (reader, wish) = split(key);
    reader.map_or_else(|| t!("habits.always", wish = wish), |reader| t!("habits.for", who = reader.label(), wish = wish))
}

/// 问用户的话：`以后给客户都语气软一点？`。
pub fn question(key: &str) -> String {
    t!("habits.ask", what = kept(key))
}

/// 记住以后说一声：`给客户都语气软一点`。
pub fn kept(key: &str) -> String {
    let (reader, wish) = split(key);
    match reader {
        Some(reader) => t!("habits.kept_for", who = reader.label(), wish = wish),
        None => t!("habits.kept", wish = wish),
    }
}

/// 像一个词的才值得记：不是半句话，也不是在挑“谁”。
fn tidy(chinese: &str, english: &str) -> bool {
    let word = (2..=8).contains(&chinese.chars().count()) && chinese.chars().all(char::is_alphanumeric);
    word && english.chars().count() <= 24 && !english.to_lowercase().split_whitespace().all(|word| WHO.contains(&word))
}

fn put(pairs: &mut Vec<Pair>, left: &str, right: Option<&str>) {
    pairs.retain(|(l, _)| !same(l, left));
    pairs.extend(right.map(|right| (left.to_owned(), right.to_owned())));
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn pairs(text: &str) -> Vec<Pair> {
    text.lines().filter_map(pair).collect()
}

/// 一行里的左右两边。空行、`#` 开头的说明、只有一边的都不算。
/// 没有等号时，当成从表格里粘来的：Excel 用制表符隔开，CSV 用逗号，只看前两列。
fn pair(line: &str) -> Option<Pair> {
    let line = line.trim_start_matches('\u{feff}').trim();
    if line.starts_with('#') {
        return None;
    }
    let (left, right) = match line.split_once(['=', '＝']) {
        Some((left, right)) => (left.trim().to_owned(), right.trim().to_owned()),
        None => {
            let (left, rest) = cell(line, if line.contains('\t') { '\t' } else { ',' });
            (left, cell(rest?.0, rest?.1).0)
        }
    };
    (!left.is_empty() && !right.is_empty()).then_some((left, right))
}

/// 表格里的一格，和后面还没读的部分。带引号的格子里可以有逗号，两个引号算一个。
fn cell(text: &str, comma: char) -> (String, Option<(&str, char)>) {
    let (quotes, mut quoted) = (text.trim_start().starts_with('"'), false);
    let end = text.char_indices().find(|&(_, c)| {
        quoted ^= quotes && c == '"';
        c == comma && !quoted
    });
    let (cell, rest) = end.map_or((text, None), |(at, _)| (&text[..at], Some((&text[at + comma.len_utf8()..], comma))));
    let cell = cell.trim();
    let bare = cell.strip_prefix('"').and_then(|cell| cell.strip_suffix('"')).unwrap_or(cell);
    (bare.replace("\"\"", "\"").trim().to_owned(), rest)
}

/// 用记事本打开固定译法。还没有这个文件就先建一个，写明怎么填。
pub fn open_terms(file: &Path) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    match fs::OpenOptions::new().write(true).create_new(true).open(file) {
        Ok(mut new) => new.write_all(format!("{}\n", t!("habits.file.terms")).as_bytes())?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    std::process::Command::new("notepad").arg(file).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个测试一个自己的文件夹，用完删掉。
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("jupen-habits-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }

        fn habits(&self) -> Habits {
            let mut habits = Habits { folder: Some(self.0.clone()), ..Habits::default() };
            habits.reload();
            habits
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_was_learned_is_there_next_time_and_can_be_replaced_or_forgotten() {
        let folder = Folder::new("learn");
        let mut habits = folder.habits();
        habits.learn("灰度发布", "canary release").unwrap();
        habits.learn("埋点", "tracking events").unwrap();
        habits.learn("灰度发布", "staged rollout").unwrap();
        assert_eq!(folder.habits().terms(), habits.terms());
        assert_eq!(habits.terms_in(&["下周灰度发布"]), [("灰度发布".into(), "staged rollout".into())]);
        assert_eq!(habits.words()[..2], ["灰度发布".to_owned(), "staged rollout".to_owned()]);
        habits.forget("灰度发布").unwrap();
        assert_eq!(folder.habits().terms().len(), 1);
    }

    #[test]
    fn my_own_english_is_kept_by_reader_and_goes_away_with_them() {
        let folder = Folder::new("samples");
        let mut habits = folder.habits();
        habits.add_sample("client", "Thanks for the update.\n\nWe'll send the quote on Wednesday.").unwrap();
        habits.add_sample("王总", "Morning! Quote's on its way, will be there by noon.").unwrap();
        let back = folder.habits();
        assert_eq!(back.samples(), habits.samples());
        assert_eq!(back.samples_for("client"), ["Thanks for the update.\n\nWe'll send the quote on Wednesday."]);
        assert!(back.samples_for("coworker").is_empty());
        habits.drop_person("王总").unwrap();
        assert_eq!(folder.habits().samples().len(), 1, "不再记着这个人，写给他的也删掉");
        habits.drop_sample("Thanks for the update.\n\nWe'll send the quote on Wednesday.").unwrap();
        assert!(folder.habits().samples().is_empty());
    }

    /// 用久了记住几千条，每次用之前重读和查找要多久：`cargo test --release -p jupen -- --ignored --nocapture remembering_is_instant`
    #[test]
    #[ignore = "只量速度"]
    fn remembering_is_instant() {
        for many in [300, 3000] {
            let folder = Folder::new(&format!("speed-{many}"));
            fs::create_dir_all(&folder.0).unwrap();
            let lines = |of: &dyn Fn(usize) -> String| (0..many).map(|n| of(n) + "\n").collect::<String>();
            fs::write(folder.0.join(TERMS), lines(&|n| format!("专有名词{n} = proper noun {n}"))).unwrap();
            fs::write(folder.0.join(MANNERS), lines(&|n| format!("读者{} 语气软一点{n} = 记住", n % 50))).unwrap();
            fs::write(folder.0.join(PEOPLE), lines(&|n| format!("读者{n} = 客户，合作{n}年"))).unwrap();
            let mut habits = folder.habits();
            let text = "这个需求先别急着做，等我跟老板对一下专有名词42再说。".repeat(20);
            let mut took: Vec<u128> = (0..200)
                .map(|_| {
                    let began = std::time::Instant::now();
                    habits.reload();
                    assert_eq!((habits.terms_in(&[&text]).len() > 1, habits.manners("读者7").len()), (true, MOST_MANNERS));
                    began.elapsed().as_micros()
                })
                .collect();
            took.sort_unstable();
            println!("各 {many} 条：中位 {} 微秒，95% 在 {} 微秒内", took[100], took[190]);
        }
    }

    #[test]
    fn writing_along_is_remembered_for_each_app() {
        let folder = Folder::new("live");
        let mut habits = folder.habits();
        let (chrome, feishu) = (("chrome".to_owned(), "Google Chrome".to_owned()), ("feishu".to_owned(), "飞书".to_owned()));
        habits.set_live(&chrome, true).unwrap();
        habits.set_live(&feishu, true).unwrap();
        habits.set_live(&chrome, false).unwrap();
        assert_eq!(folder.habits().live(), [feishu]);
    }

    #[test]
    fn lines_the_user_wrote_by_hand_survive() {
        let folder = Folder::new("hand");
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(folder.0.join(TERMS), "\u{feff}# 我的说明\r\n需求＝request\r\n\r\n乱写的一行\r\n").unwrap();
        let mut habits = folder.habits();
        assert_eq!(habits.terms(), [("需求".to_owned(), "request".to_owned())]);
        habits.learn("排期", "timeline").unwrap();
        let text = fs::read_to_string(folder.0.join(TERMS)).unwrap();
        assert!(text.contains("# 我的说明") && text.contains("需求＝request") && text.contains("乱写的一行"), "{text}");
        // 改了文件，下次用之前会知道。
        fs::write(folder.0.join(TERMS), "需求 = ask\n").unwrap();
        assert!(habits.reload() && !habits.reload());
        assert_eq!(habits.terms()[0].1, "ask");
    }

    #[test]
    fn columns_pasted_from_a_spreadsheet_are_terms_too() {
        let of = |line: &str| pair(line).map(|(chinese, english)| format!("{chinese}|{english}"));
        for (line, want) in [
            ("灰度发布 = staged rollout", "灰度发布|staged rollout"),
            ("灰度发布\tstaged rollout\t工程", "灰度发布|staged rollout"),
            ("埋点,tracking events", "埋点|tracking events"),
            ("先不做,\"hold off, for now\",备注", "先不做|hold off, for now"),
            ("\"他说\"\"行\"\"\",he said \"\"yes\"\"", "他说\"行\"|he said \"yes\""),
            ("6\"屏,6-inch screen", "6\"屏|6-inch screen"),
            ("好，那就这样\tOK, let's go", "好，那就这样|OK, let's go"),
        ] {
            assert_eq!(of(line).as_deref(), Some(want), "{line}");
        }
        for line in ["", "# 说明, 不算", "只有一边", "只有一边,", ",only", "中文，用的是全角逗号"] {
            assert_eq!(of(line), None, "{line}");
        }
    }

    #[test]
    fn the_same_swap_twice_is_worth_asking_about_once() {
        let folder = Folder::new("notice");
        let mut habits = folder.habits();
        assert!(!habits.seen("排期", "timeline"));
        habits.notice("排期", "timeline").unwrap();
        assert!(folder.habits().seen("排期", "timeline") && !habits.seen("排期", "schedule"));
        habits.notice("排期", "timeline").unwrap();
        assert!(!folder.habits().seen("排期", "timeline"), "问过一次，没理，就不再问");
        habits.notice("排期", "schedule").unwrap();
        assert!(habits.seen("排期", "schedule"), "改了主意，重新数");
        habits.learn("排期", "schedule").unwrap();
        assert!(!habits.seen("排期", "schedule"), "已经记住了");
        for (chinese, english) in [("他", "she"), ("他们", "you"), ("好，那就这样", "OK then"), ("那边", "you")] {
            habits.notice(chinese, english).unwrap();
            assert!(!habits.seen(chinese, english), "{chinese} → {english} 是在说谁，不是说法");
        }
    }

    #[test]
    fn a_word_i_fixed_afterwards_is_asked_about_once_the_next_time_it_comes_up() {
        let folder = Folder::new("fixed");
        let mut habits = folder.habits();
        habits.corrected("客户", "client").unwrap();
        assert!(habits.terms().is_empty(), "没点头，不算记住");
        assert_eq!(habits.correction_in("评审改到明天"), None);
        let term = folder.habits().correction_in("跟客户说一声").unwrap();
        assert_eq!(term, ("客户".into(), "client".into()));
        habits.asked_term(&term).unwrap();
        assert_eq!(habits.correction_in("跟客户说一声"), None, "问过了");
        habits.corrected("客户", "client").unwrap();
        assert_eq!(folder.habits().correction_in("跟客户说一声"), None, "没点头的，再改一次也不来烦");
        habits.corrected("我跟老板说过这件事了", "I told my boss").unwrap();
        assert_eq!(habits.correction_in("我跟老板说过这件事了"), None, "半句话不是词");
    }

    #[test]
    fn a_word_i_dropped_does_not_come_back_from_my_edits() {
        let folder = Folder::new("dropped");
        let mut habits = folder.habits();
        habits.learn("工单", "ticket").unwrap();
        habits.corrected("工单", "ticket").unwrap();
        assert_eq!(habits.correction_in("工单转给你了"), None, "已经记着了");
        habits.forget("工单").unwrap();
        habits.corrected("工单", "ticket").unwrap();
        assert_eq!(folder.habits().correction_in("工单转给你了"), None);
    }

    #[test]
    fn a_wish_seen_twice_in_my_edits_waits_for_the_next_message_to_that_reader() {
        let folder = Folder::new("later");
        let mut habits = folder.habits();
        let wish = |same_as| Wish { text: "不用感叹号".into(), reader: "coworker".into(), lasting: false, same_as, overturns: 0 };
        assert!(matches!(habits.wish(&wish(0), &[]), Ok(Heard::Nothing)));
        let earlier = habits.wishes("coworker");
        let Ok(Heard::Again(key)) = habits.wish(&wish(1), &earlier) else { panic!("第二次该问了") };
        habits.ask_later(&key).unwrap();
        assert_eq!(folder.habits().due("client"), None);
        assert_eq!(folder.habits().due("coworker"), Some(key.clone()));
        assert!(!matches!(habits.wish(&wish(1), &earlier), Ok(Heard::Again(_))), "等着问的，不重复排");
        habits.asked_about(&key).unwrap();
        assert_eq!(habits.due("coworker"), None);
    }

    #[test]
    fn a_wish_is_kept_when_said_so_and_asked_about_when_repeated() {
        let folder = Folder::new("wish");
        let mut habits = folder.habits();
        let wish =
            |text: &str, lasting, same_as, overturns| Wish { text: text.into(), lasting, reader: "client".into(), same_as, overturns };
        assert_eq!(habits.wish(&wish("语气软一点", false, 0, 0), &[]).unwrap(), Heard::Nothing);
        assert!(habits.manners("client").is_empty(), "只说了一次，不能当成长久的");

        let earlier = folder.habits().wishes("client");
        assert_eq!(earlier, [("client 语气软一点".into(), "语气软一点".into())]);
        let Heard::Again(key) = habits.wish(&wish("别太生硬", false, 1, 0), &earlier).unwrap() else { panic!("第二次该问") };
        habits.asked_about(&key).unwrap();
        assert_eq!(habits.wish(&wish("再软一点", false, 1, 0), &earlier).unwrap(), Heard::Nothing, "只问一次");
        habits.keep_manner(&key).unwrap();
        assert_eq!((folder.habits().manners("client"), habits.manners("coworker").len()), (vec!["语气软一点".to_owned()], 0));
        assert_eq!((habits.kept_manners()[0].1.as_str(), question(&key).as_str()), ("给客户：语气软一点", "以后给客户都语气软一点？"));
        assert_eq!(question("everyone 不要用感叹号"), "以后都不要用感叹号？");

        // 这一次反着来，记住的不动；说了“以后”，旧的才作废。
        habits.wish(&wish("直接点", false, 0, 1), &earlier).unwrap();
        assert_eq!(habits.manners("client"), ["语气软一点"]);
        assert_eq!(habits.wish(&wish("直接点", true, 0, 1), &earlier).unwrap(), Heard::Kept("给客户都直接点".into()));
        assert_eq!(folder.habits().manners("client"), ["直接点"]);
        habits.wish(&Wish { reader: EVERYONE.into(), ..wish("不要用感叹号", true, 0, 0) }, &[]).unwrap();
        assert_eq!(habits.manners("coworker"), ["不要用感叹号"]);
        habits.drop_manner("everyone 不要用感叹号").unwrap();
        assert!(folder.habits().manners("coworker").is_empty());
    }

    #[test]
    fn each_app_remembers_who_is_reading() {
        let folder = Folder::new("reader");
        let mut habits = folder.habits();
        let at = |habits: &Habits, app: &str| habits.reader(app, "", false).1.map(|who| (who.id().to_owned(), who.guessed));
        assert_eq!(at(&habits, "olk"), Some(("client".into(), true)));
        assert_eq!(habits.reader("feishu", "飞书", false), ("feishu".into(), None));
        habits.remember_reader("olk", &Reader::default()).unwrap();
        assert_eq!(at(&folder.habits(), "olk"), Some(("coworker".into(), false)));
    }

    #[test]
    fn where_people_talk_to_agents_the_reader_is_an_agent_until_they_say_otherwise() {
        let folder = Folder::new("agent");
        let mut habits = folder.habits();
        let at = |habits: &Habits, app: &str, title: &str, terminal| {
            habits.reader(app, title, terminal).1.map(|who| (who.id().to_owned(), who.guessed))
        };
        let guessed = Some((AGENT.to_owned(), true));
        assert_eq!(at(&habits, "windowsterminal", "✳ Fix login", true), guessed);
        assert_eq!(at(&habits, "cursor", "login.tsx - portal - Cursor", false), guessed);
        assert_eq!(at(&habits, "com.anthropic.claudefordesktop", "Claude", false), guessed);
        assert_eq!(at(&habits, "grok build", "login.tsx - portal", false), guessed, "Cursor 改名以后");
        assert_eq!(at(&habits, "trae cn", "login.tsx - portal", false), guessed);
        assert_eq!(at(&habits, "chrome", "Claude - Google Chrome", false), guessed);
        assert_eq!(at(&habits, "code", "README.md - jupen - Visual Studio Code", false), None, "里面还写文档，不替用户猜");
        assert_eq!(at(&habits, "chrome", "How Claude works - Blog - Google Chrome", false), None);
        habits.remember_reader("windowsterminal", &Reader::default()).unwrap();
        assert_eq!(at(&folder.habits(), "windowsterminal", "", true), Some(("coworker".into(), false)), "改过就照改的来");
    }

    #[test]
    fn one_browser_can_hold_many_readers_and_a_correction_sticks() {
        const ISSUE: &str = "Freezes on resize · Issue #12 · someone/project - Google Chrome";
        let folder = Folder::new("venue");
        let mut habits = folder.habits();
        habits.remember_reader("chrome", &Reader::default()).unwrap();
        habits.meet(&Reader::named("王总", "客户").unwrap()).unwrap();
        let at = |habits: &Habits, title: &str| habits.reader("chrome", title, false).1.map(|who| (who.name, who.guessed));
        assert_eq!(at(&habits, "New tab - Google Chrome"), Some(("同事".into(), false)));
        assert_eq!(at(&habits, ISSUE), Some(("开源社区".into(), true)));
        assert_eq!(at(&habits, "王总 - Slack"), Some(("王总".into(), true)));
        let (key, _) = habits.reader("chrome", ISSUE, false);
        habits.remember_reader(&key, &Reader::from_id("client").unwrap()).unwrap();
        let again = folder.habits();
        assert_eq!(at(&again, ISSUE), Some(("客户".into(), false)), "改过一次，以后都照改的来");
        assert_eq!(at(&again, "New tab - Google Chrome"), Some(("同事".into(), false)), "别的网页不受影响");
    }

    #[test]
    fn people_are_remembered_by_name_and_forgotten_whole() {
        let folder = Folder::new("people");
        let mut habits = folder.habits();
        let boss = Reader::named("王总", "客户，合作三年").unwrap();
        habits.meet(&boss).unwrap();
        habits.meet(&Reader::named("王总", "").unwrap()).unwrap();
        habits.meet(&Reader::named("投资人", "").unwrap()).unwrap();
        habits.meet(&Reader::from_id("client").unwrap()).unwrap();
        habits.remember_reader("olk", &boss).unwrap();
        habits.keep_manner("王总 别太客气").unwrap();
        habits.keep_manner("房东 短一点").unwrap();
        let again = folder.habits();
        let names: Vec<String> = again.people().iter().map(Reader::describe).collect();
        assert_eq!(names, ["投资人", "王总（客户，合作三年）", "房东"]);
        assert_eq!(again.reader("olk", "", false).1, Some(boss), "只提名字时，以前记的说明还在");
        assert_eq!((again.manners("王总"), again.kept_manners()[0].1.as_str()), (vec!["别太客气".to_owned()], "给王总：别太客气"));
        habits.drop_person("王总").unwrap();
        let again = folder.habits();
        assert!(again.people().iter().all(|who| who.name != "王总") && again.manners("王总").is_empty());
        assert_eq!(id_of(&again, "olk"), "client", "忘了以后，邮件软件还是先当成写给客户");
    }

    fn id_of(habits: &Habits, app: &str) -> String {
        habits.reader(app, "", false).1.unwrap().id().to_owned()
    }
}
