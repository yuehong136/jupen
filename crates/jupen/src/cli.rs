//! 命令行：给 agent 和脚本用。和纸条是同一支笔，设置、密钥和记住的说法也是同一份。
//!
//! 加 `--json` 时，标准输出只有一个 JSON；出错也是。说明写在 `skills/jupen/SKILL.md`，改了这里要一起改。

use std::io::{IsTerminal, Read};
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::habits::{Habits, kept};
use crate::pen::{Pen, Trouble};
use crate::samples::{opening, whose};
use crate::service;
use crate::setup::{self, Setup};
use crate::slip::{Guess, Step, Task};
use crate::wording::{self, Wording};
use crate::{brand, status, vault};

const HELP: &str = "\
Write what you mean in Chinese; get English that says it.

Usage:
  jupen write [--to WHO] [--re TEXT] [--note TEXT] [--json] [--] [CHINESE]
  jupen read [--json] [--] [MESSAGE]
  jupen habits [--json]
  jupen status [--json]
  jupen guard                a Claude Code hook, reads its JSON on stdin
  jupen                      start the app (tray icon, global hotkey)

Text comes from the argument, or from stdin when it is missing or `-`.

  write    Chinese in, English out. Marks what it had to guess.
             --to WHO     coworker, agent, client, opensource, public, or any name (王总).
                          Left out: guessed from the text, else your usual reader.
             --re TEXT    the message you are replying to
             --note TEXT  a wish for this one, e.g. 语气软一点
  read     A message in another language, explained in Chinese, with what is
           only implied.
  habits   Your fixed terms, ways of saying things, and people. Offline.
  status   Whether the app is open and ready, and what is left to set up. Offline.
  guard    Before an agent posts in your name (a PR, issue, comment, release, or
           a push to the main branch), shows it to you in Chinese and marks what
           it promises for you. You post it, ask for a change, or stop it.

Options:
  --json           one JSON object on stdout, nothing else
  --key-from-env   use OPENAI_API_KEY for this run instead of the saved key
  --version        print the version
  -h, --help       print this

Exit codes: 0 done, 1 failed, 2 bad usage, 3 no key yet.
`write` and `read` send the text to the service picked in settings and spend
your credit. Nothing is typed, pasted, or sent anywhere else.
";

#[derive(Debug, Default, PartialEq)]
struct Asked {
    word: String,
    text: Option<String>,
    to: Option<String>,
    re: Option<String>,
    note: Option<String>,
    json: bool,
    env_key: bool,
}

/// 是命令行的活就做完，返回退出码；不是就返回 `None`，照常打开朱批。
pub fn run_if_asked() -> Option<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first()?;
    if ["help", "--help", "-h"].contains(&first.as_str()) {
        print!("{HELP}");
        return Some(ExitCode::SUCCESS);
    }
    // 别的 `--` 开头的都是朱批自己用的：安装、换新版、截图、自动测试。
    if first.starts_with('-') {
        return None;
    }
    if first == "guard" {
        let has = |name: &str| args.iter().any(|arg| arg == name);
        return Some(crate::outgoing::guard(has("--demo"), has("--key-from-env")));
    }
    let asked = match parse(&args) {
        Ok(asked) => asked,
        Err(why) => return Some(fail(args.iter().any(|arg| arg == "--json"), 2, "usage", &why)),
    };
    let json = asked.json;
    Some(run(asked).unwrap_or_else(|(code, kind, why)| fail(json, code, kind, &why)))
}

fn parse(args: &[String]) -> Result<Asked, String> {
    let mut asked = Asked { word: args[0].clone(), ..Asked::default() };
    if !["write", "read", "habits", status::WORD].contains(&asked.word.as_str()) {
        return Err(format!("unknown command `{}`; try `jupen --help`", asked.word));
    }
    let (mut words, mut rest) = (Vec::new(), args[1..].iter());
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().filter(|next| !next.starts_with("--")).cloned().ok_or(format!("`{arg}` needs a value"));
        match arg.as_str() {
            "--json" => asked.json = true,
            "--key-from-env" => asked.env_key = true,
            "--to" if asked.word == "write" => asked.to = Some(value()?),
            "--re" if asked.word == "write" => asked.re = Some(value()?),
            "--note" if asked.word == "write" => asked.note = Some(value()?),
            "--" => words.extend(rest.by_ref().cloned()),
            other if other.starts_with("--") => {
                return Err(format!("unknown option `{other}`; put `--` before text that starts with dashes"));
            }
            _ => words.push(arg.clone()),
        }
    }
    if ["habits", status::WORD].contains(&asked.word.as_str()) && !words.is_empty() {
        return Err(format!("`{}` takes no text", asked.word));
    }
    asked.text = Some(words.join(" ")).filter(|text| !text.is_empty() && text != "-");
    Ok(asked)
}

type Failure = (u8, &'static str, String);

const GARBLED: &str = "the text arrived as question marks, so the shell is not sending UTF-8. \
    In Windows PowerShell 5.1, run `$OutputEncoding = [Text.Encoding]::UTF8` first, or pass the text as an argument";

fn run(asked: Asked) -> Result<ExitCode, Failure> {
    if asked.word == status::WORD {
        let now = status::ask();
        if asked.json {
            println!("{now:#}")
        } else {
            print!("{}", status::spoken(&now))
        }
        return Ok(ExitCode::SUCCESS);
    }
    let habits = Habits::load(true);
    if asked.word == "habits" {
        let found = ours(&habits);
        if asked.json {
            println!("{found:#}")
        } else {
            print!("{}", listed(&found))
        }
        return Ok(ExitCode::SUCCESS);
    }
    let usage = |why: &str| (2, "usage", why.to_owned());
    let source = match asked.text {
        Some(text) => text,
        None if std::io::stdin().is_terminal() => return Err(usage("no text; pass it as an argument or on stdin")),
        None => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).map_err(|_| usage("stdin is not UTF-8 text"))?;
            text
        }
    };
    let source = source.trim().to_owned();
    if source.is_empty() {
        return Err(usage("the text is empty"));
    }
    let most = if asked.word == "read" { platform::MAX_CHARS } else { crate::desk::MOST };
    if source.chars().count() > most {
        return Err(usage(&format!("the text is too long; {most} characters at most")));
    }
    // 旧版 PowerShell 的管道会把中文全变成问号，照着译只会编出一句话来。
    let (odd, all) = source.chars().filter(|c| !c.is_whitespace()).fold((0, 0), |(odd, all), c| (odd + usize::from(c == '?'), all + 1));
    if odd > 2 && odd * 2 > all {
        return Err((2, "garbled", GARBLED.into()));
    }

    let (setup, _) = Setup::load();
    setup::set_now(setup);
    wording::set_now(Wording::load());
    let pen = pen(setup, asked.env_key).ok_or((
        3,
        "no_key",
        "no key yet; run `jupen`, paste one in the window that opens, then try again".to_owned(),
    ))?;
    let (setup, reading) = (if asked.env_key { Setup { service: service::OPENAI, ..setup } } else { setup }, asked.word == "read");
    let reader =
        asked.to.as_deref().map(|who| habits.reader_called(who).ok_or_else(|| usage("`--to` should be a short name"))).transpose()?;
    let task = Task {
        source,
        reading,
        settled: reader.is_some(),
        reader,
        notes: asked.note.into_iter().collect(),
        replying_to: asked.re.filter(|re| !re.trim().is_empty()),
        ..Task::default()
    };
    let done = write(&pen, task.fitted(&habits, setup.audience.into()), setup)?;
    if asked.json {
        println!("{:#}", done.json())
    } else {
        done.print()
    }
    Ok(ExitCode::SUCCESS)
}

/// 用哪把密钥。没有存过、也没说用环境变量里的，就没有。
pub fn pen(setup: Setup, env_key: bool) -> Option<Pen> {
    if env_key {
        return std::env::var("OPENAI_API_KEY").ok().filter(|key| !key.is_empty()).map(|key| Pen::new(key, service::OPENAI));
    }
    let service = setup.service;
    vault::read(service).or_else(|| service.is_local().then(String::new)).map(|key| Pen::new(key, service))
}

#[derive(Default)]
struct Done {
    reading: bool,
    text: String,
    to: Option<(String, bool)>,
    guesses: Vec<Guess>,
    /// 标过了。没标成时 `guesses` 也是空的，不能当成没有歧义。
    checked: bool,
    question: Option<crate::slip::Question>,
    back: Option<String>,
    /// 对方会读成的，和用户想说的。
    drift: Option<(String, String)>,
}

fn write(pen: &Pen, task: Task, setup: Setup) -> Result<Done, Failure> {
    let mut done = Done {
        reading: task.reading,
        to: task.reader.as_ref().filter(|_| !task.reading).map(|who| (who.name.clone(), false)),
        ..Done::default()
    };
    let mut failed: Option<Trouble> = None;
    pen.write(&task, setup, &mut |step| {
        match step {
            Step::Draft(text) | Step::Final(text) => done.text = text,
            Step::Guesses(guesses) => (done.guesses, done.checked) = (guesses, true),
            Step::Unmarked => {}
            Step::Ask(question) => (done.question, done.checked) = (Some(question), true),
            Step::Back { chinese, .. } => done.back = Some(chinese),
            Step::Drift { heard, meant, .. } => done.drift = Some((heard, meant)),
            Step::Reader(who) => done.to = Some((who.name, true)),
            Step::Failed(why) => failed = Some(why),
            Step::DraftDone | Step::Fine | Step::Terms(_) | Step::Looked => {}
        }
        true
    });
    match failed {
        Some(why) => Err((if matches!(why, Trouble::BadKey | Trouble::SignedOut) { 3 } else { 1 }, why.code(), why.say().to_owned())),
        None if done.text.is_empty() => Err((1, "empty", "the model returned nothing; try again".into())),
        None => Ok(done),
    }
}

impl Done {
    fn json(&self) -> Value {
        let both = |(meaning, english): &(String, String)| json!({ "meaning": meaning, "english": english });
        if self.reading {
            let implied: Vec<Value> =
                self.guesses.iter().map(|g| json!({ "quote": g.source, "implies": g.readings.first().map(|r| &r.0) })).collect();
            return json!({ "chinese": self.text, "implied": implied, "checked": self.checked });
        }
        let guesses: Vec<Value> = self
            .guesses
            .iter()
            .map(|g| {
                let used = g.readings.get(g.picked).map(|r| r.0.as_str());
                let others: Vec<Value> = g.readings.iter().enumerate().filter(|(at, _)| *at != g.picked).map(|(_, r)| both(r)).collect();
                json!({ "chinese": g.source, "english": self.text.get(g.range.clone()), "read_as": used, "or": others })
            })
            .collect();
        json!({
            "english": self.text,
            "to": self.to.as_ref().map(|(name, guessed)| json!({ "name": name, "guessed": guessed })),
            "guesses": guesses,
            "checked": self.checked,
            "question": self.question.as_ref().map(|q| json!({ "ask": q.ask, "answers": q.answers.iter().map(both).collect::<Vec<_>>() })),
            "back": self.back,
            "drift": self.drift.as_ref().map(|(heard, meant)| json!({ "heard": heard, "meant": meant })),
        })
    }

    /// 正文走标准输出，方便接着用；说明走标准错误，不会混进去。
    fn print(&self) {
        println!("{}", self.text);
        if !self.checked {
            eprintln!("  {}", t!("cli.unmarked"));
        }
        if self.reading {
            for g in &self.guesses {
                eprintln!("  {}", t!("cli.implied", said = g.source, means = g.readings.first().map_or("", |r| &r.0)));
            }
            return;
        }
        for g in &self.guesses {
            let or: Vec<String> = g
                .readings
                .iter()
                .enumerate()
                .filter(|(at, _)| *at != g.picked)
                .map(|(_, (means, english))| format!("{means} → {english}"))
                .collect();
            let means = g.readings.get(g.picked).map_or("", |r| &r.0);
            eprintln!("  {}", t!("cli.guess", said = g.source, means = means, others = or.join(t!("stop"))));
        }
        if let Some(q) = &self.question {
            let answers: Vec<String> = q.answers.iter().map(|(means, english)| format!("{means} → {english}")).collect();
            eprintln!("  {}", t!("cli.asked", ask = q.ask, answers = answers.join(t!("stop"))));
        }
        if let Some(back) = &self.back {
            eprintln!("  {}", t!("cli.back", back = back));
        }
        if let Some((heard, meant)) = &self.drift {
            eprintln!("  {}", t!("cli.drift", heard = heard, meant = meant));
        }
    }
}

fn ours(habits: &Habits) -> Value {
    let terms: Vec<Value> = habits.terms().iter().map(|(chinese, english)| json!({ "chinese": chinese, "english": english })).collect();
    let manners: Vec<String> = habits.kept_manners().iter().map(|(key, _)| kept(key)).collect();
    let people: Vec<Value> = habits.people().iter().map(|who| json!({ "name": who.name, "about": who.about })).collect();
    let samples: Vec<Value> = habits.samples().iter().map(|(who, text)| json!({ "reader": who, "text": text })).collect();
    json!({ "terms": terms, "manners": manners, "people": people, "samples": samples })
}

fn listed(found: &Value) -> String {
    let each = |name: &str, title: &str, line: &dyn Fn(&Value) -> String| {
        let all = found[name].as_array().into_iter().flatten().map(|one| format!("  {}\n", line(one))).collect::<String>();
        if all.is_empty() { String::new() } else { format!("{title}\n{all}") }
    };
    let word = |one: &Value, name: &str| one[name].as_str().unwrap_or_default().to_owned();
    let all = [
        each("terms", t!("cli.terms"), &|one| format!("{} = {}", word(one, "chinese"), word(one, "english"))),
        each("manners", t!("cli.manners"), &|one| one.as_str().unwrap_or_default().to_owned()),
        each("people", t!("cli.people"), &|one| [word(one, "name"), word(one, "about")].join("  ").trim_end().to_owned()),
        each("samples", t!("cli.samples"), &|one| format!("{}  {}", whose(&word(one, "reader")), opening(&word(one, "text")))),
    ]
    .concat();
    if all.is_empty() { t!("cli.none").into() } else { all }
}

fn fail(json: bool, code: u8, kind: &str, why: &str) -> ExitCode {
    if json {
        println!("{:#}", json!({ "error": { "code": kind, "message": why } }));
    } else {
        eprintln!("jupen {}: {why}", brand::VERSION);
    }
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &[&str]) -> Result<Asked, String> {
        parse(&line.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn words_and_options_in_any_order() {
        let got = asked(&["write", "这个需求先别急着做", "--to", "王总", "--json"]).unwrap();
        assert_eq!((got.text.as_deref(), got.to.as_deref(), got.json), (Some("这个需求先别急着做"), Some("王总"), true));
        assert_eq!(asked(&["read", "-"]).unwrap().text, None, "一个横杠是从标准输入读");
        assert_eq!(asked(&["write", "--", "--to 是什么意思"]).unwrap().text.as_deref(), Some("--to 是什么意思"));
        for bad in [
            &["translate", "x"][..],
            &["write", "--to"],
            &["write", "--to", "--json", "x"],
            &["read", "--to", "王总", "hi"],
            &["write", "--fast", "x"],
            &["habits", "x"],
        ] {
            assert!(asked(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn what_an_agent_gets() {
        let habits = Habits::default();
        let setup = Setup::default();
        let task =
            |source: &str, reading| Task { source: source.into(), reading, ..Task::default() }.fitted(&habits, setup.audience.into());
        let done = write(&Pen::Demo, task(crate::pen::DEMO_SOURCE, false), setup).unwrap().json();
        assert_eq!(done["english"], crate::pen::DEMO_FINAL);
        let guess = &done["guesses"][0];
        let english = guess["english"].as_str().unwrap();
        assert!(
            crate::pen::DEMO_FINAL.contains(english)
                && !guess["read_as"].as_str().unwrap().is_empty()
                && !guess["or"].as_array().unwrap().is_empty(),
            "{guess}"
        );
        let read = write(&Pen::Demo, task(crate::pen::DEMO_THEIRS, true), setup).unwrap().json();
        assert_eq!(read["chinese"], crate::pen::DEMO_READ);
        assert!(read["implied"][0]["implies"].is_string(), "{read}");
        let asked = write(&Pen::Demo, task(crate::pen::DEMO_UNCLEAR, false), setup).unwrap().json();
        assert_eq!(asked["question"]["answers"].as_array().unwrap().len(), 2, "{asked}");
    }

    #[test]
    fn nothing_remembered_yet() {
        let none = ours(&Habits::default());
        assert_eq!(none, json!({ "terms": [], "manners": [], "people": [], "samples": [] }));
        assert_eq!(listed(&none), "还没记住什么。\n");
    }
}
