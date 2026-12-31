//! agent 要用你的名义往外发字以前，先用中文给你看一眼。
//!
//! Claude Code 每次跑命令以前会叫一声 `jupen guard`（它的 PreToolUse 钩子），要跑的命令从标准输入送进来。绝大多数命令和发字无关，
//! 看一眼就放过去，所以这一步要快，也不碰设置和密钥。
//!
//! 只拦，不放行：你点了“发”，也只是不拦了，该问权限的照样由 Claude Code 问。看过什么、改过什么都不记，只记数目。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Value, json};

use crate::brand;
use crate::pen::Pen;
use crate::setup::{self, Setup};
use command::{Hidden, Kind, Sending};
use sheet::{Choice, Sheet};

mod command;
pub mod sheet;

/// 纸放上来以后，这么久没人碰键盘鼠标，就当人不在。
const PATIENCE: Duration = Duration::from_secs(3 * 60);
/// 早就没人了，就不放了。
const GONE: Duration = Duration::from_secs(10 * 60);
/// 人在，但一直没理。Claude Code 最多等我们十分钟，要赶在它前面回话。
const MOST: Duration = Duration::from_secs(9 * 60);
/// 记住多少段看过的字。
const REMEMBERED: usize = 400;

/// 要给用户看的一段。
#[derive(Clone, Debug, PartialEq)]
struct Letter {
    /// 发到哪，给人看的。
    place: String,
    words: String,
}

/// 从标准输入读要跑的命令。不用管的返回成功，什么都不印；要管的开一张纸，选完就结束整个程序。
pub fn guard(demo: bool, env_key: bool) -> ExitCode {
    let began = Instant::now();
    let mut asked = String::new();
    let _ = std::io::stdin().read_to_string(&mut asked);
    let asked: Value = serde_json::from_str(&asked).unwrap_or_default();
    let Some(command) = asked["tool_input"]["command"].as_str() else { return ExitCode::SUCCESS };
    let folder = asked["cwd"].as_str().map_or_else(|| std::env::current_dir().unwrap_or_default(), PathBuf::from);

    let book = Book { live: !demo };
    let (mut letters, mut kind) = (Vec::new(), "");
    for sending in command::read(command, &folder) {
        let name = sending.kind.name();
        match letters_in(sending) {
            Ok(more) => {
                let new = more.into_iter().filter(|letter| is_foreign(&letter.words) && !book.has(&letter.words));
                letters.extend(new);
            }
            Err(why) => {
                book.note(name, &letters, 0, "unreadable", began.elapsed());
                return hold(&unreadable(why));
            }
        }
        kind = if kind.is_empty() { name } else { kind };
    }
    if letters.is_empty() {
        return ExitCode::SUCCESS;
    }
    if !demo && (platform::passage::locked() || platform::passage::idle() > GONE) {
        book.note(kind, &letters, 0, "away", began.elapsed());
        return hold(AWAY);
    }
    // 几个 agent 同时要发，一张一张来。
    let Some(mut turn) = Turn::wait(began) else {
        book.note(kind, &letters, 0, "away", began.elapsed());
        return hold(AWAY);
    };
    // 同一条命令中了两条规则，会同时叫起两个我们。前一个问过了，照着答。
    let me = asked["tool_use_id"].as_str().unwrap_or_default().to_owned();
    if let Some(answer) = turn.answered(&me) {
        return if answer.is_empty() { ExitCode::SUCCESS } else { hold(&answer) };
    }

    // 开窗口时出错退出，agent 会当成放行，所以先把“不发”说了。
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        if std::thread::current().name() == Some("main") {
            hold(UNSHOWN);
            std::process::exit(0);
        }
    }));
    let (setup, _) = Setup::load();
    setup::set_now(setup);
    let pen = if demo { Some(Pen::Demo) } else { crate::cli::pen(setup, env_key) };
    let words = letters.iter().map(|letter| plain(&letter.words)).collect::<Vec<_>>().join("\n\n---\n\n");
    let (choose, chosen) = mpsc::channel();
    let state = Sheet::new(place(&letters), words.clone(), demo, move |choice| drop(choose.send(choice)));
    sheet::open(state, move |paper| {
        let looking = paper.clone();
        let (count, marks) = mpsc::channel();
        thread::spawn(move || {
            let found = sheet::look(&looking, pen.as_ref(), &words);
            let _ = count.send(found);
        });
        thread::spawn(move || {
            let choice = wait(&chosen, began);
            let marks = marks.try_recv().unwrap_or(0);
            let (name, answer) = match &choice {
                Some(Choice::Send) => ("sent", None),
                Some(Choice::Change(wish)) => ("changed", Some(change(wish))),
                Some(Choice::Stop) => ("stopped", Some(STOP.to_owned())),
                None => ("away", Some(AWAY.to_owned())),
            };
            if choice == Some(Choice::Send) {
                letters.iter().for_each(|letter| book.keep(&letter.words));
            }
            book.note(kind, &letters, marks, name, began.elapsed());
            turn.answer(&me, answer.as_deref().unwrap_or_default());
            if let Some(why) = answer {
                hold(&why);
            }
            std::process::exit(0);
        });
    });
    // 选过就在上面结束了。走到这里是窗口没开成，不能当成放行。
    hold(UNSHOWN)
}

/// 等用户选。没人理就是 `None`。
fn wait(chosen: &mpsc::Receiver<Choice>, began: Instant) -> Option<Choice> {
    let shown = Instant::now();
    loop {
        match chosen.recv_timeout(Duration::from_secs(1)) {
            Ok(choice) => return Some(choice),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if nobody(platform::passage::idle(), shown.elapsed()) || began.elapsed() > MOST || platform::passage::locked() {
            return None;
        }
    }
}

/// 纸放上来以后一下都没碰过，才算人不在。放上来以前闲了多久不算：盯着 agent 干活，也可能好几分钟不动。
fn nobody(still: Duration, shown: Duration) -> bool {
    shown >= PATIENCE && still + Duration::from_secs(2) >= shown
}

/// 拦下来，告诉 agent 为什么。格式见 <https://code.claude.com/docs/en/hooks>。
fn hold(why: &str) -> ExitCode {
    let answer = json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": why,
    } });
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{answer}").and_then(|()| out.flush());
    ExitCode::SUCCESS
}

// 下面几句是给 agent 看的，不随界面语言变。

const AWAY: &str = "Jupen held this back: the person whose name it goes out under has not read it yet, and seems to be away from the \
    computer. Nothing was posted. Do not keep retrying and do not post it another way. Carry on with work that does not depend on it, \
    and say at the end that this is waiting for them.";
const UNSHOWN: &str = "Jupen held this back: it could not open the window that shows this to the person whose name it goes out under. Nothing \
    was posted. Tell them, and do not post it another way.";
const STOP: &str = "Jupen held this back: the person whose name it goes out under read it and does not want it posted. Nothing was \
    posted. Do not post it again, reworded or another way, unless they ask for it.";

fn change(wish: &str) -> String {
    format!(
        "Jupen held this back: the person whose name it goes out under read it in Chinese and wants a change first. Nothing was posted. \
         What they said:\n\n{wish}\n\nMake that change, leave the rest as it was, and run the command again. They will see it once more."
    )
}

fn unreadable(why: Hidden) -> String {
    let how = match why {
        Hidden::Computed => "write the text out in the command itself, for example --body \"$(cat <<'EOF' ... EOF)\"",
        Hidden::File => "write the file in an earlier, separate step, then post it with --body-file in a command of its own",
        Hidden::Elsewhere => "give the title and body in the command instead of --fill, a template, an editor or generated notes",
    };
    format!(
        "Jupen held this back: someone has to read what goes out under their name, and the words cannot be seen from this command. \
         Nothing was posted. Please {how}, and run it again."
    )
}

/// 发到哪。几段都去同一个地方，只说一次。
fn place(letters: &[Letter]) -> String {
    let first = &letters[0].place;
    match letters.len() - 1 {
        0 => first.clone(),
        more if letters.iter().all(|letter| letter.place == *first) => t!("outgoing.several", place = first, count = more + 1),
        more => t!("outgoing.and_more", place = first, count = more),
    }
}

impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Self::PullRequest => "pr",
            Self::Issue => "issue",
            Self::Comment => "comment",
            Self::Release => "release",
            Self::Push { .. } => "push",
        }
    }
}

fn letters_in(sending: Sending) -> Result<Vec<Letter>, Hidden> {
    let repo = |remote: &str| {
        let found = sending.repo.clone().or_else(|| repo_in(&git(&sending.folder, &["remote", "get-url", remote])?));
        found.unwrap_or_else(|| "GitHub".into())
    };
    if let Kind::Push { .. } = sending.kind {
        let Some((remote, messages)) = pushed(&sending) else { return Ok(Vec::new()) };
        // 看不出来的说明，只有真要推到主分支时才拦。
        sending.words?;
        let place = t!("outgoing.push", repo = repo(&remote));
        return Ok(messages.into_iter().map(|words| Letter { place: place.clone(), words }).collect());
    }
    let repo = repo("origin");
    let place = match sending.kind {
        Kind::PullRequest => t!("outgoing.pr", repo = repo),
        Kind::Issue => t!("outgoing.issue", repo = repo),
        Kind::Comment => t!("outgoing.comment", repo = repo),
        _ => t!("outgoing.release", repo = repo),
    };
    Ok(vec![Letter { place, words: sending.words? }])
}

/// 这次推送会给主分支添上哪些提交说明，和推到哪个远端。推到别的分支不算发出去：说明还能改，要合并时再看。
fn pushed(sending: &Sending) -> Option<(String, Vec<String>)> {
    let Kind::Push { remote, what, to, on, made, with, fresh, amended } = &sending.kind else { return None };
    let folder = sending.folder.as_path();
    let refs = Refs::of(folder);
    let on = on.as_ref().filter(|name| *made || refs.has(name));
    let branch = on.cloned().or_else(|| refs.now.clone()).unwrap_or_default();
    let remote = remote.clone().or_else(|| refs.remote_of(&branch)).unwrap_or_else(|| "origin".into());
    let target = to.clone().filter(|to| to != "HEAD").unwrap_or_else(|| branch.clone());
    if !refs.main_of(&remote).map_or_else(|| ["main", "master"].contains(&target.as_str()), |main| main == target) {
        return None;
    }
    let from = what.clone().filter(|what| what != "HEAD").or(on.cloned()).filter(|name| refs.has(name)).unwrap_or_else(|| "HEAD".into());
    let base = Some(format!("{remote}/{target}")).filter(|base| refs.has(base));
    let mut args = vec!["log", "--format=%B%x00", &from];
    args.extend(with.iter().filter(|name| refs.has(name)).map(String::as_str));
    match &base {
        Some(base) => args.extend(["--not", base]),
        None => args.extend(["--not", "--remotes"]),
    }
    let log = git(folder, &args).unwrap_or_default();
    let old = log.split('\0').map(str::trim).filter(|one| !one.is_empty()).skip(usize::from(*amended)).map(str::to_owned);
    Some((remote, fresh.iter().rev().cloned().chain(old).collect()))
}

/// 仓库里的分支，一次问全：每开一次 git 都要一百多毫秒。
#[derive(Default)]
struct Refs {
    /// 分支名，它要推去的远端。远端的分支写成 `origin/main`。
    all: Vec<(String, String)>,
    /// 各个远端的主分支：`origin/main`。
    mains: Vec<String>,
    now: Option<String>,
}

impl Refs {
    fn of(folder: &Path) -> Self {
        let mut refs = Self::default();
        let format = "--format=%(refname)%09%(symref)%09%(push:remotename)%09%(HEAD)";
        for line in git(folder, &["for-each-ref", format, "refs/heads", "refs/remotes"]).unwrap_or_default().lines() {
            let mut parts = line.split('\t');
            let mut next = || parts.next().unwrap_or_default();
            let (name, main, remote, now) = (next(), next(), next(), next());
            let Some(name) = name.strip_prefix("refs/heads/").or_else(|| name.strip_prefix("refs/remotes/")) else { continue };
            refs.mains.extend(main.strip_prefix("refs/remotes/").map(str::to_owned));
            if now.trim() == "*" {
                refs.now = Some(name.to_owned());
            }
            refs.all.push((name.to_owned(), remote.to_owned()));
        }
        refs
    }

    fn has(&self, name: &str) -> bool {
        self.all.iter().any(|(one, _)| one == name)
    }

    fn remote_of(&self, branch: &str) -> Option<String> {
        self.all.iter().find(|(name, remote)| name == branch && !remote.is_empty()).map(|(_, remote)| remote.clone())
    }

    fn main_of(&self, remote: &str) -> Option<&str> {
        self.mains.iter().find_map(|main| main.strip_prefix(remote)?.strip_prefix('/'))
    }
}

fn git(folder: &Path, args: &[&str]) -> Option<String> {
    let mut git = Command::new("git");
    git.arg("-C").arg(folder).args(args).stdin(Stdio::null()).stderr(Stdio::null());
    // 我们没有控制台，不说的话 Windows 会给它开一个，闪一下黑框。
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut git, windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
    let done = git.output().ok()?;
    let said = String::from_utf8_lossy(&done.stdout).trim().to_owned();
    (done.status.success() && !said.is_empty()).then_some(said)
}

/// `https://github.com/a/b.git`、`git@github.com:a/b` 里的 `a/b`。
fn repo_in(address: &str) -> Option<String> {
    let path = address.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = path.rsplit(['/', ':']);
    let (name, owner) = (parts.next()?, parts.next()?);
    (!name.is_empty() && !owner.is_empty()).then(|| format!("{owner}/{name}"))
}

/// 去掉工具自己加的落款，那不是谁说的话。
fn plain(words: &str) -> String {
    const SIGNED: [&str; 5] =
        ["co-authored-by:", "claude-session:", "signed-off-by:", "🤖 generated with", "https://claude.ai/code/session"];
    let ours = |line: &&str| {
        let line = line.trim().to_lowercase();
        !SIGNED.iter().any(|start| line.starts_with(start))
    };
    words.lines().filter(ours).collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// 值不值得看：是中文的用户自己看得懂，一两个词的也不用讲。
fn is_foreign(words: &str) -> bool {
    let (mut han, mut other) = (0, 0);
    for c in plain(words).chars().filter(|c| c.is_alphabetic()) {
        if ('\u{3400}'..='\u{9fff}').contains(&c) { han += 1 } else { other += 1 }
    }
    other >= 12 && other > han * 2
}

/// 轮到谁了。拿着锁的才能开纸，里面写着上一次问的是哪条命令、答了什么。
struct Turn(File);

impl Turn {
    fn wait(began: Instant) -> Option<Self> {
        let folder = brand::spare_folder()?;
        let _ = fs::create_dir_all(&folder);
        let path = folder.join("outgoing.lock");
        let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path).ok()?;
        while file.try_lock().is_err() {
            if began.elapsed() > MOST {
                return None;
            }
            thread::sleep(Duration::from_millis(100));
        }
        Some(Self(file))
    }

    /// 这条命令刚问过的话，答的是什么。空的就是可以发。
    fn answered(&mut self, me: &str) -> Option<String> {
        let mut last = String::new();
        self.0.read_to_string(&mut last).ok()?;
        let (id, answer) = last.split_once('\n')?;
        (id == me && !me.is_empty()).then(|| answer.to_owned())
    }

    fn answer(&mut self, me: &str, answer: &str) {
        let _ = self.0.set_len(0).and_then(|()| self.0.rewind()).and_then(|()| write!(self.0, "{me}\n{answer}"));
    }
}

/// 记着哪些看过了，和一共看过多少。看过的只存摘要，倒推不出原文。
struct Book {
    live: bool,
}

impl Book {
    fn seen(&self) -> Option<PathBuf> {
        if self.live { Some(brand::spare_folder()?.join("outgoing-seen.txt")) } else { None }
    }

    /// 点过“发”的，网络断了重发、换个办法再发，都不用再看一遍。
    fn has(&self, words: &str) -> bool {
        let print = print_of(words);
        self.seen().and_then(|path| fs::read_to_string(path).ok()).is_some_and(|all| all.lines().any(|line| line == print))
    }

    fn keep(&self, words: &str) {
        let Some(path) = self.seen() else { return };
        let old = fs::read_to_string(&path).unwrap_or_default();
        let mut all: Vec<&str> = old.lines().collect();
        let print = print_of(words);
        all.push(&print);
        let _ = fs::write(path, all[all.len().saturating_sub(REMEMBERED)..].join("\n"));
    }

    /// 只记数目，不记内容：用来看这件事值不值得做。
    fn note(&self, kind: &str, letters: &[Letter], marks: usize, choice: &str, took: Duration) {
        let Some(folder) = brand::settings_folder() else { return };
        if !self.live {
            return;
        }
        let path = folder.join("outgoing.jsonl");
        let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let chars: usize = letters.iter().map(|letter| letter.words.chars().count()).sum();
        let line = json!({
            "at": at, "kind": kind, "letters": letters.len(), "chars": chars, "marks": marks, "choice": choice, "seconds": took.as_secs(),
        });
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn print_of(words: &str) -> String {
    digest(&SHA256, plain(words).as_bytes()).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 写 PR 用的那些记号去掉，留下好读的字，和哪几行是标题。模型标红时看的也是这一份，画线才对得上。和 `evals/outgoing.mjs` 里一样。
pub fn tidy(marked: &str) -> (String, Vec<bool>) {
    let (mut lines, mut heads): (Vec<String>, Vec<bool>) = (Vec::new(), Vec::new());
    for line in marked.lines().map(str::trim_end) {
        let inside = line.trim_start();
        if inside.starts_with("```") || inside.is_empty() && lines.last().is_none_or(String::is_empty) {
            continue;
        }
        let bare = inside.trim_start_matches('#');
        let head = bare.len() < inside.len() && bare.starts_with(' ');
        let said = if head {
            bare.trim_start().to_owned()
        } else {
            let swap = [("- [ ] ", "☐ "), ("- [x] ", "☑ "), ("- [X] ", "☑ "), ("- ", "· "), ("* ", "· ")];
            let found = swap.iter().find_map(|(from, to)| Some(format!("{to}{}", inside.strip_prefix(from)?)));
            let deep = "  ".repeat(((line.len() - inside.len()) / 2).min(3));
            deep + &found.unwrap_or_else(|| if inside == "---" { "———".into() } else { inside.to_owned() })
        };
        lines.push(unlinked(&said.replace("**", "").replace('`', "")));
        heads.push(head);
    }
    (lines.join("\n"), heads)
}

/// `[字](网址)` 只留字。
fn unlinked(line: &str) -> String {
    let (mut out, mut rest) = (String::new(), line);
    while let Some(middle) = rest.find("](") {
        let (Some(open), Some(close)) = (rest[..middle].rfind('['), rest[middle..].find(')')) else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..middle]);
        rest = &rest[middle + close + 1..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一个假的仓库：远端的主分支有一条，本机多两条，`side` 再多一条。直接写进去，不一条一条提交，免得开几十次 git。
    fn repo() -> PathBuf {
        let here = std::env::temp_dir().join(format!("jupen-outgoing-repo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        fs::create_dir_all(&here).unwrap();
        assert!(Command::new("git").args(["init", "-q", "-b", "main"]).arg(&here).status().unwrap().success());
        let commit = |branch: &str, mark: u32, words: &str| {
            let from = if mark > 1 { format!("from :{}\n", mark - 1) } else { String::new() };
            format!("commit refs/{branch}\nmark :{mark}\ncommitter t <t@example.com> {mark} +0000\ndata {}\n{words}\n{from}\n", words.len())
        };
        let all = [
            commit("remotes/origin/main", 1, "Already out there"),
            commit("heads/main", 2, "First new one"),
            commit("heads/main", 3, "Second new one"),
            commit("heads/side", 4, "On the side"),
        ];
        let mut git = Command::new("git").arg("-C").arg(&here).args(["fast-import", "--quiet"]).stdin(Stdio::piped()).spawn().unwrap();
        git.stdin.take().unwrap().write_all(all.concat().as_bytes()).unwrap();
        assert!(git.wait().unwrap().success());
        fs::write(here.join(".git/refs/remotes/origin/HEAD"), "ref: refs/remotes/origin/main\n").unwrap();
        let mut config = OpenOptions::new().append(true).open(here.join(".git/config")).unwrap();
        write!(config, "[remote \"origin\"]\n\turl = https://github.com/a/b.git\n[branch \"main\"]\n\tremote = origin\n").unwrap();
        here
    }

    fn check(here: &Path, all: &[(&str, &[&str])]) {
        thread::scope(|scope| {
            for (command, want) in all {
                scope.spawn(move || {
                    let got = pushed(&command::read(command, here)[0]).map(|(_, messages)| messages).unwrap_or_default();
                    assert_eq!(got, *want, "{command}");
                });
            }
        });
    }

    #[test]
    fn a_push_to_the_main_branch_shows_every_message_that_goes_out() {
        const VAGUE: &str = "git commit -m \"$(node notes.mjs)\" && git push";
        let here = repo();
        let (new, all) = (["Second new one", "First new one"], ["On the side", "Second new one", "First new one"]);
        check(
            &here,
            &[
                ("git push", &new),
                ("git push origin HEAD:main", &new),
                ("git commit -qm 'Third' && git push", &["Third", "Second new one", "First new one"]),
                ("git commit --amend -qm 'Better' && git push", &["Better", "First new one"]),
                // 别的分支还没合并，不用看；合并着推的，一条不少。
                ("git push -u origin side", &[]),
                ("git push origin side:main", &all),
                ("git merge --ff-only side && git push", &all),
                ("git switch -c other && git push -u origin other", &[]),
            ],
        );
        assert_eq!(letters_in(command::read(VAGUE, &here).remove(0)), Err(Hidden::Computed));
        let letters = letters_in(command::read("git push", &here).remove(0)).unwrap();
        assert!(letters[0].place.contains("a/b"), "{letters:?}");

        // 站在别的分支上。
        fs::write(here.join(".git/HEAD"), "ref: refs/heads/side\n").unwrap();
        check(&here, &[("git push", &[]), ("git switch main && git merge --ff-only side && git push", &all)]);
        // 看不出说明的提交，推到别的分支时也不拦。
        assert_eq!(letters_in(command::read(VAGUE, &here).remove(0)), Ok(Vec::new()));
        fs::remove_dir_all(here).unwrap();
    }

    #[test]
    fn it_says_where_the_words_are_going() {
        for address in ["https://github.com/a/b.git", "git@github.com:a/b.git", "https://github.com/a/b/", "ssh://git@host/a/b"] {
            assert_eq!(repo_in(address).as_deref(), Some("a/b"), "{address}");
        }
        let to = |place: &str| Letter { place: place.into(), words: String::new() };
        assert_eq!(place(&[to("甲")]), "甲");
        assert!(place(&[to("甲"), to("甲")]).contains('2'));
        assert!(place(&[to("甲"), to("乙"), to("乙")]).contains('2'));
    }

    #[test]
    fn words_the_user_can_already_read_do_not_interrupt() {
        assert!(is_foreign("Keep local dictation quick when the computer is busy"));
        assert!(is_foreign("これは日本語の文章です。よろしくお願いします。"));
        for fine in ["修好了登录，顺便升级了 Tailwind", "v0.1.6", "LGTM", "", "Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>"]
        {
            assert!(!is_foreign(fine), "{fine}");
        }
        assert_eq!(plain("Fix it\n\nBecause.\n\nCo-Authored-By: C <a@b>\nClaude-Session: https://x"), "Fix it\n\nBecause.");
    }

    #[test]
    fn markdown_reads_like_plain_words() {
        let (text, heads) =
            tidy("## 改了什么\n\n\n- **登录**更快，见 [说明](https://x.y/z)\n  - 小事\n- [x] 测过 `cargo test`\n\n---\n#12 不是标题");
        assert_eq!(text, "改了什么\n\n· 登录更快，见 说明\n  · 小事\n☑ 测过 cargo test\n\n———\n#12 不是标题");
        assert_eq!(heads.iter().position(|head| *head), Some(0));
        assert_eq!((heads.len(), heads.iter().filter(|head| **head).count()), (text.lines().count(), 1));
        assert_eq!(tidy("").0, "");
    }

    #[test]
    fn someone_just_watching_gets_time_to_read() {
        let minutes = |n: u64| Duration::from_secs(n * 60);
        assert!(!nobody(minutes(8), minutes(0)), "刚放上来就收走了");
        assert!(!nobody(minutes(10), minutes(2)));
        assert!(!nobody(minutes(1), minutes(5)), "碰过，人在");
        assert!(nobody(minutes(3), minutes(3)));
    }

    /// 只拦不放：回的话里从来没有“允许”，也不会让 agent 换个办法发。
    #[test]
    fn it_only_ever_holds_back() {
        for why in [AWAY.to_owned(), STOP.to_owned(), change("语气软一点"), unreadable(Hidden::File)] {
            assert!(why.starts_with("Jupen held this back") && why.contains("Nothing was posted"), "{why}");
        }
        assert!(change("语气软一点").contains("语气软一点"));
    }
}
