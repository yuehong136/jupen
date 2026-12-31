//! 从 agent 要跑的一行命令里，看出它要往外发什么字。
//!
//! 只认常见的写法。看得出要发、却看不出发什么的，宁可拦下来让它换个写法，也不当没看见。
//! 这是给用户过目用的，不是防贼的：存心绕，总绕得过去。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 往外发的一件事。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending {
    pub kind: Kind,
    /// 写在命令里的仓库，没写就是当前文件夹的那个。
    pub repo: Option<String>,
    /// 在哪个文件夹里跑。
    pub folder: PathBuf,
    /// 要发的字。看不出来就是 `Err`，里面说为什么。
    pub words: Result<String, Hidden>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    PullRequest,
    Issue,
    Comment,
    Release,
    /// 推上去的提交说明。`what` 是要推的那一头，`to` 是推到哪个分支；`fresh` 是同一行命令里刚写的说明。
    Push {
        remote: Option<String>,
        what: Option<String>,
        to: Option<String>,
        /// 同一行里先换到了哪个分支，`made` 是新建的；又合并了谁。
        on: Option<String>,
        made: bool,
        with: Vec<String>,
        fresh: Vec<String>,
        amended: bool,
    },
}

/// 为什么看不出要发什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hidden {
    /// 字是临时算出来的：变量、管道、别的命令的输出。
    Computed,
    /// 要读的文件没有，或者就在这行命令里才写。
    File,
    /// 会打开编辑器或网页，或者让 GitHub 自己写。
    Elsewhere,
}

#[derive(Clone, Debug, Default)]
struct Word {
    text: String,
    /// 有没有算不出来的部分。
    vague: bool,
    /// 带过引号的，不会是运算符。
    quoted: bool,
}

/// 一条简单命令。
#[derive(Clone, Debug, Default)]
struct Step {
    words: Vec<Word>,
    /// `<<EOF` 送进来的字。
    fed: Option<Word>,
    /// `> 文件`。
    into: Option<Word>,
}

pub fn read(command: &str, folder: &Path) -> Vec<Sending> {
    let mut reader = Reader { folder: folder.to_owned(), ..Reader::default() };
    reader.run(command, 0);
    reader.found
}

#[derive(Default)]
struct Reader {
    folder: PathBuf,
    known: HashMap<String, String>,
    /// 这行命令自己写的文件。写了什么看不出来的，记成 `None`。
    files: HashMap<PathBuf, Option<String>>,
    /// 前面跑过说不清会不会改文件的命令。
    murky: bool,
    commits: Vec<Result<String, Hidden>>,
    amended: bool,
    on: Option<(String, bool)>,
    with: Vec<String>,
    found: Vec<Sending>,
}

impl Reader {
    fn run(&mut self, command: &str, depth: usize) {
        if depth > 3 {
            return;
        }
        let mut scan = Scan { text: command.replace("\r\n", "\n").chars().collect(), at: 0, waiting: Vec::new() };
        while scan.at < scan.text.len() {
            let mut inner = Vec::new();
            let step = scan.step(&self.known, &mut inner);
            // `$(…)` 里的先跑。
            for inside in inner {
                self.run(&inside, depth + 1);
            }
            self.take(step, depth);
        }
    }

    fn take(&mut self, step: Step, depth: usize) {
        let mut words = step.words.as_slice();
        // 前面可以垫着赋值、`do`、`timeout 30` 这些。
        loop {
            let Some(first) = words.first() else { return };
            if let Some((name, value)) = assignment(first) {
                if first.vague {
                    self.known.remove(name);
                } else {
                    self.known.insert(name.to_owned(), value.to_owned());
                }
                words = &words[1..];
            } else if !first.quoted && BEFORE.contains(&first.text.as_str()) {
                words = &words[1..];
                // 它们自己的选项和时长。
                while words.first().is_some_and(|w| w.text.starts_with('-') || w.text.starts_with(|c: char| c.is_ascii_digit())) {
                    words = &words[1..];
                }
            } else {
                break;
            }
        }
        let name = program(&words[0].text);
        let rest = &words[1..];
        match name.as_str() {
            "cd" | "pushd" | "set-location" => match rest.iter().find(|w| !w.text.starts_with('-') && w.text != "/d") {
                Some(to) if !to.vague => self.folder = self.place(&to.text),
                _ => {}
            },
            "bash" | "sh" | "zsh" | "pwsh" | "powershell" | "eval" => {
                let script = if name == "eval" { rest.first().cloned() } else { after(rest, &["-c", "-lc", "-Command", "-command"]) };
                match script {
                    Some(script) if !script.vague => self.run(&script.text, depth + 1),
                    _ => self.murky = true,
                }
            }
            "gh" => self.github(rest, step.fed.as_ref()),
            "git" => self.git(rest, step.fed.as_ref()),
            _ => {
                if let Some(into) = &step.into {
                    let wrote = step.fed.as_ref().filter(|fed| name == "cat" && !fed.vague).map(|fed| fed.text.clone());
                    if into.vague {
                        self.murky = true;
                    } else {
                        let at = self.place(&into.text);
                        self.files.insert(at, wrote);
                    }
                } else if !HARMLESS.contains(&name.as_str()) {
                    self.murky = true;
                }
            }
        }
    }

    fn github(&mut self, words: &[Word], fed: Option<&Word>) {
        let plain: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        let repo = after(words, &["-R", "--repo"]).map(|w| w.text.clone());
        let mut verbs = plain.iter().copied().filter(|w| !w.starts_with('-'));
        let (area, verb) = (verbs.next().unwrap_or_default(), verbs.next().unwrap_or_default());
        if plain.iter().any(|w| ["--help", "-h", "--dry-run"].contains(w)) {
            return;
        }
        let kind = match (area, verb) {
            ("pr", "create" | "new" | "edit" | "merge") => Kind::PullRequest,
            ("issue", "create" | "new" | "edit") => Kind::Issue,
            ("pr", "comment" | "review" | "close" | "reopen") | ("issue", "comment" | "close" | "reopen") => Kind::Comment,
            ("release", "create" | "new" | "edit") => Kind::Release,
            ("api", _) => return self.api(words, fed),
            _ => return,
        };
        // `-c` 在 `pr review` 里是“只评论”，在 `close` 里才带着字。
        let short = if verb == "review" { ["--comment-text", "--comment-text"] } else { ["--comment", "-c"] };
        let said = [
            after(words, &["--title", "-t"]),
            after(words, &["--subject"]),
            after(words, &["--body", "-b", "--notes", "-n"]),
            after(words, &short),
        ];
        let mut words_out: Vec<Result<String, Hidden>> =
            said.into_iter().flatten().map(|w| if w.vague { Err(Hidden::Computed) } else { Ok(w.text.clone()) }).collect();
        let titled = words_out.len();
        if let Some(file) = after(words, &["--body-file", "-F", "--notes-file"]) {
            words_out.push(self.file(&file, fed));
        }
        let elsewhere =
            ["--fill", "-f", "--fill-first", "--fill-verbose", "--web", "-w", "--editor", "-e", "--generate-notes", "--template", "-T"];
        let lends = plain.iter().any(|w| elsewhere.contains(w));
        // 要写字的几个，一个字都没给就会打开编辑器；别的（改标签、合并、关掉）没有字可看。
        let must = matches!(verb, "create" | "new" | "comment");
        if words_out.is_empty() && !must && !(lends && kind == Kind::PullRequest && verb != "merge") {
            return;
        }
        let untold = titled == words_out.len() && lends && !plain.iter().any(|w| ["--body", "-b", "--notes", "-n"].contains(w));
        let words = if words_out.is_empty() || untold { Err(Hidden::Elsewhere) } else { joined(words_out) };
        self.found.push(Sending { kind, repo, folder: self.folder.clone(), words });
    }

    /// `gh api`：带着正文的才算。
    fn api(&mut self, words: &[Word], fed: Option<&Word>) {
        let path = words.iter().skip(1).find(|w| w.text.contains('/')).map_or("", |w| w.text.trim_start_matches('/'));
        let kind = if path.contains("/comments") || path.contains("/reviews") || path.contains("/replies") {
            Kind::Comment
        } else if path.contains("/pulls") {
            Kind::PullRequest
        } else if path.contains("/releases") {
            Kind::Release
        } else if path.contains("/issues") {
            Kind::Issue
        } else {
            return;
        };
        if after(words, &["-X", "--method"]).is_some_and(|way| ["GET", "DELETE"].contains(&way.text.to_uppercase().as_str())) {
            return;
        }
        let mut out = Vec::new();
        for (at, flag) in words.iter().enumerate() {
            let Some(value) = words.get(at + 1) else { break };
            match flag.text.as_str() {
                "-f" | "--raw-field" | "-F" | "--field" => {
                    let Some((name, said)) = value.text.split_once('=') else { continue };
                    if !["title", "body", "name"].contains(&name) {
                        continue;
                    }
                    let from = said.strip_prefix('@').filter(|_| flag.text == "-F" || flag.text == "--field");
                    out.push(match from {
                        Some(file) => self.file(&Word { text: file.into(), ..value.clone() }, fed),
                        None if value.vague => Err(Hidden::Computed),
                        None => Ok(said.to_owned()),
                    });
                }
                "--input" => out.push(self.file(value, fed).and_then(|all| {
                    let all: serde_json::Value = serde_json::from_str(&all).map_err(|_| Hidden::Computed)?;
                    let of = |name: &str| all[name].as_str().map(str::to_owned);
                    Ok(["title", "name", "body"].into_iter().filter_map(of).collect::<Vec<_>>().join("\n\n"))
                })),
                _ => {}
            }
        }
        if !out.is_empty() {
            let repo = path.strip_prefix("repos/").map(|rest| rest.splitn(3, '/').take(2).collect::<Vec<_>>().join("/"));
            let repo = repo.filter(|repo| !repo.contains('{'));
            self.found.push(Sending { kind, repo, folder: self.folder.clone(), words: joined(out) });
        }
    }

    fn git(&mut self, words: &[Word], fed: Option<&Word>) {
        let mut words = words;
        let mut folder = self.folder.clone();
        while let Some(first) = words.first().filter(|w| w.text.starts_with('-')) {
            let pair = ["-C", "-c", "--git-dir", "--work-tree"].contains(&first.text.as_str());
            if let Some(to) = words.get(1).filter(|to| first.text == "-C" && !to.vague) {
                folder = self.place(&to.text);
            }
            words = words.get(if pair { 2 } else { 1 }..).unwrap_or_default();
        }
        let Some((verb, rest)) = words.split_first() else { return };
        let has = |names: &[&str]| rest.iter().any(|w| names.contains(&w.text.as_str()));
        match verb.text.as_str() {
            "commit" => {
                let mut said: Vec<Result<String, Hidden>> = Vec::new();
                for (at, flag) in rest.iter().enumerate() {
                    let glued = flag.text.strip_prefix("--message=").map(|text| Word { text: text.into(), ..flag.clone() });
                    // `-m`、`-qm`、`-am`。
                    let short = flag.text.len() > 1 && !flag.quoted && !flag.text.starts_with("--") && flag.text.starts_with('-');
                    let value =
                        if short && flag.text.ends_with('m') || flag.text == "--message" { rest.get(at + 1).cloned() } else { glued };
                    if let Some(value) = value {
                        said.push(if value.vague { Err(Hidden::Computed) } else { Ok(value.text) });
                    }
                }
                if let Some(file) = after(rest, &["-F", "--file"]) {
                    said.push(self.file(&file, fed));
                }
                self.amended |= has(&["--amend"]) && !said.is_empty();
                if !said.is_empty() {
                    self.commits.push(joined(said));
                } else if !has(&["--amend", "--no-edit", "-C", "--fixup"]) {
                    self.commits.push(Err(Hidden::Elsewhere));
                }
            }
            // 是分支还是文件，要看仓库才知道，留到那时候再认。
            "checkout" | "switch" => {
                let made = has(&["-b", "-B", "-c", "-C", "--create", "--orphan"]);
                if let Some(name) = rest.iter().find(|w| !w.text.starts_with('-') && !w.vague) {
                    self.on = Some((name.text.clone(), made));
                }
            }
            "merge" => self.with.extend(rest.iter().filter(|w| !w.text.starts_with('-') && !w.vague).map(|w| w.text.clone())),
            "push" => {
                if has(&["--dry-run", "-n", "--delete", "-d", "--help"]) {
                    return;
                }
                let mut plain = rest.iter().filter(|w| !w.text.starts_with('-'));
                let (remote, what) = (plain.next(), plain.next());
                // `:分支` 是删掉它。
                if what.is_some_and(|what| what.text.starts_with(':')) {
                    return;
                }
                let sides = what.map(|what| what.text.trim_start_matches('+').split_once(':').unwrap_or((&what.text, &what.text)));
                let commits = std::mem::take(&mut self.commits);
                let hidden = commits.iter().find_map(|said| said.as_ref().err().copied());
                let vague = remote.is_some_and(|w| w.vague) || what.is_some_and(|w| w.vague);
                let (on, made) = self.on.clone().unzip();
                let kind = Kind::Push {
                    on,
                    made: made.unwrap_or_default(),
                    with: std::mem::take(&mut self.with),
                    remote: remote.map(|w| w.text.clone()),
                    what: sides.map(|(from, _)| from.trim_start_matches('+').to_owned()),
                    to: sides.map(|(_, to)| to.trim_start_matches("refs/heads/").to_owned()),
                    fresh: commits.into_iter().filter_map(Result::ok).collect(),
                    amended: std::mem::take(&mut self.amended),
                };
                let words = if let Some(why) = hidden {
                    Err(why)
                } else if vague {
                    Err(Hidden::Computed)
                } else {
                    Ok(String::new())
                };
                self.found.push(Sending { kind, repo: None, folder, words });
            }
            _ => {}
        }
    }

    /// 要发的字在文件里。这行命令自己写的、前面的命令可能会改的，现在读到的不算数。
    fn file(&self, name: &Word, fed: Option<&Word>) -> Result<String, Hidden> {
        if name.vague {
            return Err(Hidden::Computed);
        }
        if name.text == "-" {
            return fed.filter(|fed| !fed.vague).map(|fed| fed.text.clone()).ok_or(Hidden::Computed);
        }
        let at = self.place(&name.text);
        match self.files.get(&at) {
            Some(Some(wrote)) => Ok(wrote.clone()),
            Some(None) => Err(Hidden::File),
            None if self.murky => Err(Hidden::File),
            None => std::fs::read_to_string(at).map_err(|_| Hidden::File),
        }
    }

    fn place(&self, name: &str) -> PathBuf {
        let mut name = name.to_owned();
        if let Some(rest) = name.strip_prefix('~')
            && let Some(home) = std::env::home_dir()
        {
            name = format!("{}{rest}", home.display());
        }
        // Git Bash 里的 `/c/Users` 就是 `C:/Users`。
        if cfg!(windows)
            && let Some((drive, rest)) = name.strip_prefix('/').and_then(|rest| rest.split_at_checked(1))
            && drive.starts_with(|c: char| c.is_ascii_alphabetic())
            && (rest.is_empty() || rest.starts_with('/'))
        {
            name = format!("{drive}:{}", if rest.is_empty() { "/" } else { rest });
        }
        self.folder.join(name)
    }
}

/// 垫在真正的命令前面的。
const BEFORE: [&str; 18] = [
    "do", "then", "else", "if", "while", "until", "!", "{", "(", "time", "timeout", "env", "nohup", "command", "exec", "sudo", "export",
    "&",
];
/// 不会偷偷改掉要发的那个文件。
const HARMLESS: [&str; 27] = [
    "echo", "printf", "cat", "grep", "rg", "head", "tail", "sed", "wc", "ls", "pwd", "sleep", "true", "false", "set", "export", "test",
    "[", "[[", "date", "sort", "for", "done", "fi", "break", "exit", "}",
];

fn program(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word).to_ascii_lowercase();
    name.strip_suffix(".exe").map_or(name.clone(), str::to_owned)
}

fn assignment(word: &Word) -> Option<(&str, &str)> {
    let (name, value) = word.text.split_once('=')?;
    // PowerShell 的 `$x = …` 不认，用到时就算看不出来。
    let fits =
        !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    fits.then_some((name, value))
}

/// 选项后面跟着的值，`--body X` 和 `--body=X` 都认。
fn after(words: &[Word], names: &[&str]) -> Option<Word> {
    words.iter().enumerate().find_map(|(at, word)| {
        if names.contains(&word.text.as_str()) {
            return words.get(at + 1).cloned();
        }
        let (name, value) = word.text.split_once('=')?;
        (name.starts_with("--") && names.contains(&name)).then(|| Word { text: value.into(), ..word.clone() })
    })
}

fn joined(all: Vec<Result<String, Hidden>>) -> Result<String, Hidden> {
    let all: Vec<String> = all.into_iter().collect::<Result<_, _>>()?;
    Ok(all.iter().map(|one| one.trim()).filter(|one| !one.is_empty()).collect::<Vec<_>>().join("\n\n"))
}

struct Scan {
    text: Vec<char>,
    at: usize,
    /// 这一行里等着读的 `<<EOF`：结束的那个词，里面的变量要不要算。
    waiting: Vec<(String, bool)>,
}

impl Scan {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.text.get(self.at + ahead).copied()
    }

    fn starts(&self, with: &str) -> bool {
        with.chars().enumerate().all(|(i, c)| self.peek(i) == Some(c))
    }

    /// 读一条简单命令，停在 `;`、`&&`、`|` 或换行后面。
    fn step(&mut self, known: &HashMap<String, String>, inner: &mut Vec<String>) -> Step {
        let mut step = Step::default();
        let mut into = false;
        while let Some(c) = self.peek(0) {
            match c {
                ' ' | '\t' => self.at += 1,
                '\\' if self.peek(1) == Some('\n') => self.at += 2,
                '#' => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '\n' => {
                    self.at += 1;
                    for (end, plain) in std::mem::take(&mut self.waiting) {
                        step.fed = Some(self.fed(&end, plain, known));
                    }
                    return step;
                }
                ';' | '|' | ')' => {
                    self.at += 1;
                    if self.waiting.is_empty() {
                        return step;
                    }
                    self.rest_of_line(&mut step, known);
                    return step;
                }
                '&' if self.peek(1) == Some('>') => self.at += 1,
                '&' => {
                    self.at += if self.peek(1) == Some('&') { 2 } else { 1 };
                    if self.waiting.is_empty() {
                        return step;
                    }
                    self.rest_of_line(&mut step, known);
                    return step;
                }
                '<' if self.starts("<<<") => {
                    self.at += 3;
                    while self.peek(0) == Some(' ') {
                        self.at += 1;
                    }
                    step.fed = Some(self.word(known, inner));
                }
                '<' if self.starts("<<") => {
                    self.at += if self.peek(2) == Some('-') { 3 } else { 2 };
                    while self.peek(0) == Some(' ') {
                        self.at += 1;
                    }
                    let end = self.word(&HashMap::new(), &mut Vec::new());
                    self.waiting.push((end.text, end.quoted));
                }
                '<' => {
                    self.at += 1;
                    // `< 文件`，读到什么现在说不准。
                    step.fed = Some(Word { vague: true, ..Word::default() });
                }
                '>' => {
                    self.at += if self.peek(1) == Some('>') { 2 } else { 1 };
                    if self.peek(0) == Some('&') {
                        // `2>&1`。
                        self.at += 1;
                        while self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == '-') {
                            self.at += 1;
                        }
                    } else {
                        into = true;
                    }
                }
                _ => {
                    let word = self.word(known, inner);
                    if std::mem::take(&mut into) {
                        if word.text != "/dev/null" {
                            step.into = Some(word);
                        }
                    } else if !word.quoted && word.text.chars().all(|c| c.is_ascii_digit()) && self.peek(0) == Some('>') {
                        // `2>` 的 2。
                    } else {
                        step.words.push(word);
                    }
                }
            }
        }
        step
    }

    /// `cat <<EOF | gh …`、`gh … <<EOF && …`：要送的字在下一行，先把它读出来，这一行剩下的留着接着读。
    fn rest_of_line(&mut self, step: &mut Step, known: &HashMap<String, String>) {
        let from = self.at;
        while self.peek(0).is_some_and(|c| c != '\n') {
            self.at += 1;
        }
        let line: Vec<char> = self.text[from..self.at].to_vec();
        self.at += 1;
        for (end, plain) in std::mem::take(&mut self.waiting) {
            step.fed = Some(self.fed(&end, plain, known));
        }
        let mut left = line;
        // 管道的另一头也拿得到这些字：`cat <<EOF | gh pr create -F -`。
        if self.text.get(from - 1) == Some(&'|')
            && self.text.get(from) != Some(&'|')
            && let Some(fed) = step.fed.as_ref().filter(|fed| !fed.vague && step.words.len() == 1 && program(&step.words[0].text) == "cat")
        {
            left.extend(format!(" <<'{PIPED}'\n{}\n{PIPED}", fed.text).chars());
        }
        left.push('\n');
        left.extend(self.text.get(self.at..).unwrap_or_default());
        (self.text, self.at) = (left, 0);
    }

    fn fed(&mut self, end: &str, plain: bool, known: &HashMap<String, String>) -> Word {
        let mut lines = Vec::new();
        while self.at < self.text.len() {
            let from = self.at;
            while self.peek(0).is_some_and(|c| c != '\n') {
                self.at += 1;
            }
            let line: String = self.text[from..self.at].iter().collect();
            self.at += 1;
            if line.trim_start_matches('\t') == end {
                break;
            }
            lines.push(line);
        }
        let text = lines.join("\n");
        if plain { Word { text, ..Word::default() } } else { filled(&text, known) }
    }

    fn word(&mut self, known: &HashMap<String, String>, inner: &mut Vec<String>) -> Word {
        let mut word = Word::default();
        // PowerShell 的多行字：`@'` 换行开头，`'@` 顶格收尾。
        if let (Some('@'), Some(quote @ ('\'' | '"')), Some('\n')) = (self.peek(0), self.peek(1), self.peek(2)) {
            self.at += 3;
            let text: String = self.text[self.at..].iter().collect();
            let end = format!("\n{quote}@");
            let body = text.split_once(&end).map_or(text.as_str(), |(body, _)| body);
            self.at += body.chars().count() + end.chars().count();
            return Word { vague: quote == '"' && body.contains('$'), text: body.into(), quoted: true };
        }
        while let Some(c) = self.peek(0) {
            match c {
                ' ' | '\t' | '\n' | ';' | '|' | '&' | '<' | '>' | ')' => break,
                '(' if word.text.is_empty() && !word.quoted => {
                    self.at += 1;
                    word.text.push('(');
                    break;
                }
                '\'' => {
                    word.quoted = true;
                    self.at += 1;
                    while let Some(c) = self.peek(0).filter(|c| *c != '\'') {
                        word.text.push(c);
                        self.at += 1;
                    }
                    self.at += 1;
                }
                '"' => {
                    word.quoted = true;
                    self.at += 1;
                    while let Some(c) = self.peek(0).filter(|c| *c != '"') {
                        match c {
                            '\\' if matches!(self.peek(1), Some('"' | '\\' | '$' | '`')) => {
                                word.text.extend(self.peek(1));
                                self.at += 2;
                            }
                            '\\' if self.peek(1) == Some('\n') => self.at += 2,
                            '$' | '`' => self.dollar(&mut word, known, inner),
                            _ => {
                                word.text.push(c);
                                self.at += 1;
                            }
                        }
                    }
                    self.at += 1;
                }
                '\\' => {
                    // 没加引号的 Windows 路径，反斜杠留着。
                    let next = self.peek(1);
                    if next.is_some_and(|c| c.is_ascii_alphanumeric()) && cfg!(windows) {
                        word.text.push('\\');
                        self.at += 1;
                    } else {
                        word.text.extend(next.filter(|c| *c != '\n'));
                        self.at += 2;
                    }
                }
                '$' if self.peek(1) == Some('\'') => self.at += 1,
                '$' | '`' => self.dollar(&mut word, known, inner),
                _ => {
                    word.text.push(c);
                    self.at += 1;
                }
            }
        }
        word
    }

    /// `$名字`、`${名字}`、`$(命令)`、`` `命令` ``。`$(cat <<'EOF' …)` 是写长文最常见的办法，读得出来。
    fn dollar(&mut self, word: &mut Word, known: &HashMap<String, String>, inner: &mut Vec<String>) {
        if self.peek(0) == Some('`') || self.starts("$(") {
            let inside = self.inside();
            let mut scan = Scan { text: inside.trim().chars().collect(), at: 0, waiting: Vec::new() };
            let step = scan.step(known, &mut Vec::new());
            let only = scan.text[scan.at.min(scan.text.len())..].iter().all(|c| c.is_whitespace());
            let cat = step.words.len() == 1 && step.words[0].text == "cat" && step.into.is_none();
            match step.fed {
                Some(fed) if cat && only => {
                    word.vague |= fed.vague;
                    word.text.push_str(fed.text.trim_end_matches('\n'));
                }
                _ => {
                    word.vague = true;
                    inner.push(inside);
                }
            }
            return;
        }
        let from = self.at;
        self.at += 1;
        let braced = self.peek(0) == Some('{');
        self.at += usize::from(braced);
        let mut name = String::new();
        while let Some(c) = self.peek(0).filter(|c| c.is_ascii_alphanumeric() || *c == '_') {
            name.push(c);
            self.at += 1;
        }
        if braced {
            let whole = self.peek(0) == Some('}');
            while self.peek(0).is_some_and(|c| c != '}') {
                self.at += 1;
            }
            self.at += 1;
            if !whole {
                word.vague = true;
                return;
            }
        } else if name.is_empty() {
            // `$5`、`$ ` 这类。前一种在双引号里会变成空的，算看不出来。
            word.vague |= self.peek(0).is_some_and(|c| "?#@*!$".contains(c));
            word.text.extend(&self.text[from..self.at]);
            return;
        }
        match look(&name, known) {
            Some(value) => word.text.push_str(&value),
            None => word.vague = true,
        }
    }

    /// 括号里的整段，引号和 `<<EOF` 里的括号不算。
    fn inside(&mut self) -> String {
        if self.peek(0) == Some('`') {
            self.at += 1;
            let from = self.at;
            while self.peek(0).is_some_and(|c| c != '`') {
                self.at += 1;
            }
            self.at += 1;
            return self.text[from..self.at - 1].iter().collect();
        }
        self.at += 2;
        let from = self.at;
        let mut deep = 1;
        while let Some(c) = self.peek(0) {
            match c {
                '\'' | '"' => {
                    self.at += 1;
                    while let Some(inner) = self.peek(0).filter(|inner| *inner != c) {
                        self.at += if inner == '\\' && c == '"' { 2 } else { 1 };
                    }
                }
                '<' if self.starts("<<") && !self.starts("<<<") => {
                    self.at += 2;
                    while self.peek(0).is_some_and(|c| c == '-' || c == ' ') {
                        self.at += 1;
                    }
                    let end = self.word(&HashMap::new(), &mut Vec::new()).text;
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                    self.at += 1;
                    self.fed(&end, true, &HashMap::new());
                    continue;
                }
                '(' => deep += 1,
                ')' => {
                    deep -= 1;
                    if deep == 0 {
                        break;
                    }
                }
                _ => {}
            }
            self.at += 1;
        }
        let end = self.at.min(self.text.len());
        self.at = end + 1;
        self.text[from.min(end)..end].iter().collect()
    }
}

/// 不会和真的内容撞上的结束词。
const PIPED: &str = "JUPEN_PIPED_IN";

fn look(name: &str, known: &HashMap<String, String>) -> Option<String> {
    known.get(name).cloned().or_else(|| std::env::var(name).ok())
}

/// 没加引号的 `<<EOF`：里面的变量会被换掉，反斜杠会吃掉一个字。
fn filled(text: &str, known: &HashMap<String, String>) -> Word {
    let mut scan = Scan { text: text.chars().collect(), at: 0, waiting: Vec::new() };
    let mut word = Word::default();
    while let Some(c) = scan.peek(0) {
        match c {
            '\\' if matches!(scan.peek(1), Some('\\' | '$' | '`')) => {
                word.text.extend(scan.peek(1));
                scan.at += 2;
            }
            '$' | '`' => scan.dollar(&mut word, known, &mut Vec::new()),
            _ => {
                word.text.push(c);
                scan.at += 1;
            }
        }
    }
    word
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(command: &str) -> Sending {
        let mut all = read(command, Path::new("/work"));
        assert_eq!(all.len(), 1, "{command}\n{all:?}");
        all.remove(0)
    }

    fn words(command: &str) -> String {
        one(command).words.unwrap_or_else(|why| panic!("{command}\n{why:?}"))
    }

    fn hidden(command: &str) -> Hidden {
        one(command).words.expect_err(command)
    }

    #[test]
    fn it_reads_what_an_agent_is_about_to_post() {
        assert_eq!(words(r#"gh pr create --title "Fix login" --body "It's done.""#), "Fix login\n\nIt's done.");
        assert_eq!(words("gh pr comment 12 -b 'Looks \"good\" to me'"), "Looks \"good\" to me");
        assert_eq!(words("gh issue comment 3 --body=Thanks"), "Thanks");
        assert_eq!(words("gh pr review 4 --approve --body 'Nice'"), "Nice");
        assert_eq!(words("gh pr review 4 -c -b 'Two questions'"), "Two questions");
        assert_eq!(words("gh issue close 4 -c 'Fixed in 1.2'"), "Fixed in 1.2");
        assert_eq!(words("gh release create v1 --title v1 --notes 'First one'"), "v1\n\nFirst one");
        assert_eq!(words("gh api repos/a/b/issues/3/comments -f body='Hello there'"), "Hello there");
        assert_eq!(words("cd /x && FOO=1 timeout 30 gh pr edit 5 --title 'New title' 2>&1 | tail -1"), "New title");
        assert_eq!(words("for i in 1 2 3; do gh pr comment 1 --body hi && break; sleep 3; done"), "hi");
        assert_eq!(words("bash -c \"gh pr comment 1 --body 'from inside'\""), "from inside");
        assert_eq!(words("url=$(gh pr create --title A --body B)"), "A\n\nB");
    }

    /// Claude Code 自己提 PR 就是这么写的。
    #[test]
    fn long_text_written_inline_is_read_whole() {
        let command = "gh pr create --title \"Keep (all) of it\" --body \"$(cat <<'EOF'\n## What\n- it's \"quoted\", costs $5 (or `less`)\n\n\
                       ## Why)\nBecause.\nEOF\n)\" --base main";
        assert_eq!(words(command), "Keep (all) of it\n\n## What\n- it's \"quoted\", costs $5 (or `less`)\n\n## Why)\nBecause.");
        assert_eq!(words("gh pr create -t A -F - <<'EOF'\nline one\nline two\nEOF"), "A\n\nline one\nline two");
        assert_eq!(words("gh pr create -t A -F - <<'EOF' && echo ok\nbody\nEOF\necho after"), "A\n\nbody");
        assert_eq!(words("cat <<'EOF' | gh pr comment 3 -F -\npiped in\nEOF"), "piped in");
        assert_eq!(words("cat > /tmp/b.md <<'EOF'\nfrom a file\nEOF\ngh pr comment 3 --body-file /tmp/b.md"), "from a file");
        assert_eq!(words("N=7; W=there\ngh pr comment $N --body \"hello ${W}\""), "hello there");
        assert_eq!(words("$body = 1; gh pr comment 3 --body @'\nfrom PowerShell\n'@"), "from PowerShell");
    }

    #[test]
    fn what_cannot_be_read_is_never_waved_through() {
        assert_eq!(hidden("gh pr create --title A --body \"$(node notes.mjs)\""), Hidden::Computed);
        assert_eq!(hidden("gh pr comment 1 --body \"$JUPEN_NOT_SET\""), Hidden::Computed);
        assert_eq!(hidden("git log | gh pr comment 1 -F -"), Hidden::Computed);
        assert_eq!(hidden("gh pr comment 1 --body-file /not/there.md"), Hidden::File);
        assert_eq!(hidden("gh pr create --fill"), Hidden::Elsewhere);
        assert_eq!(hidden("gh pr create"), Hidden::Elsewhere);
        assert_eq!(hidden("gh pr create -t A --fill"), Hidden::Elsewhere);
        assert_eq!(hidden("git commit -m \"$(node notes.mjs)\" && git push"), Hidden::Computed);
    }

    /// 文件是同一行命令里才写的：现在读到的是旧内容，给用户看了旧的，发出去的却是新的。
    #[test]
    fn a_file_that_may_still_change_is_not_trusted() {
        let file = std::env::temp_dir().join(format!("jupen-outgoing-{}.md", std::process::id()));
        std::fs::write(&file, "old words").unwrap();
        let name = file.display().to_string().replace('\\', "/");
        assert_eq!(words(&format!("cd /x; gh pr comment 1 -F '{name}'")), "old words");
        assert_eq!(hidden(&format!("node write.mjs; gh pr comment 1 -F '{name}'")), Hidden::File);
        assert_eq!(hidden(&format!("node write.mjs > '{name}'; gh pr comment 1 -F '{name}'")), Hidden::File);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_push_carries_the_messages_written_on_the_same_line() {
        let Kind::Push { remote, what, to, fresh, amended, .. } = one(
            "git add -A && git commit -q -m \"$(cat <<'EOF'\nKeep it quick\n\nWhy: it was slow\nEOF\n)\" && git push -u origin HEAD:main",
        )
        .kind
        else {
            panic!("不是推送")
        };
        assert_eq!((remote.as_deref(), what.as_deref(), to.as_deref()), (Some("origin"), Some("HEAD"), Some("main")));
        assert_eq!((fresh, amended), (vec!["Keep it quick\n\nWhy: it was slow".to_owned()], false));
        let Kind::Push { fresh, amended, .. } = one("git commit --amend -qm 'Better words' -m 'More'; git -C /other push").kind else {
            panic!("不是推送")
        };
        assert_eq!((fresh, amended), (vec!["Better words\n\nMore".to_owned()], true));
        assert_eq!(one("git -C /other push").folder, Path::new("/other"));
        assert_eq!(one("cd /there && git push").folder, Path::new("/there"));
    }

    #[test]
    fn everything_else_goes_by_untouched() {
        for command in [
            "gh pr view 3 --json body",
            "gh pr list | head",
            "gh pr edit 3 --add-label bug",
            "gh pr merge 3 --squash --delete-branch",
            "gh api repos/a/b/pulls/3/comments",
            "gh api -X DELETE repos/a/b/issues/comments/3",
            "gh api repos/a/b/issues -X GET -f title=x",
            "gh run view 5 --log",
            "gh pr create --help",
            "git commit -m 'Not pushed yet'",
            "git push origin --delete old",
            "git push origin :old",
            "git push --dry-run",
            "git status && git log -3",
            "echo \"gh pr create --body hi\"",
            "grep -rn 'git push' docs # git push",
            "cat > notes.md <<'EOF'\ngit push\ngh pr create --body x\nEOF",
            "",
        ] {
            assert_eq!(read(command, Path::new("/work")), [], "{command}");
        }
    }

    /// 拿真跑过的命令看认得怎么样：`JUPEN_COMMANDS=命令.json cargo test -p jupen -- --ignored --nocapture real_commands`
    #[test]
    #[ignore = "要一份真实的命令"]
    fn real_commands() {
        let all: Vec<String> = serde_json::from_slice(&std::fs::read(std::env::var("JUPEN_COMMANDS").unwrap()).unwrap()).unwrap();
        let began = std::time::Instant::now();
        for command in &all {
            for sending in read(command, Path::new("/work")) {
                let start: String = command.chars().take(90).collect();
                println!("{:?} | {:?} | {:?}", sending.kind, sending.words.map(|w| w.chars().take(70).collect::<String>()), start);
            }
        }
        println!("{} 条，共 {} 毫秒", all.len(), began.elapsed().as_millis());
    }

    /// 写错的、写了一半的也不能让它停在那里或崩掉。
    #[test]
    fn broken_commands_do_not_break_it() {
        for command in [
            "gh pr create --body \"",
            "gh pr create --body '",
            "$(",
            "`",
            "${",
            "<<",
            "cat <<EOF",
            "a <<'",
            "@'\n",
            "gh api",
            "git",
            "gh",
            "((",
            "|&;",
            "\\",
        ] {
            let _ = read(command, Path::new("/work"));
            let _ = read(&format!("echo hi && {command}"), Path::new("/work"));
        }
    }
}
