//! M0 写回测试。每次只对指定的窗口动手，窗口不在最前面就停下。
//!
//! ```text
//! writeback-lab ready                     能不能开始测，不动任何东西
//! writeback-lab own                       用自带的几个窗口测各种意外
//! writeback-lab run --pid 123 --english … 对真实软件写一次，输出一行 JSON
//! writeback-lab press --pid 123 --key Z   在那个窗口里按一次 Ctrl Z
//! writeback-lab read --pid 123            全选、复制，输出那个窗口里的全文
//! writeback-lab place --pid 123           选中的文字在屏幕哪里，不按键、不碰剪贴板
//! writeback-lab own-places                自带的输入框报告的位置准不准
//! writeback-lab live                      手动模式：选中文字按 Alt E
//! ```

mod own;
mod prototype;
mod spot;
mod stage;

use std::collections::HashMap;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use platform::clipboard::{self, Fate, Snapshot};
use platform::target::{Target, app_name};
use platform::{How, Outcome, Reading, Report, Why, capture, selection, write_back};
use serde_json::{Value, json};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE};

pub fn main() -> ExitCode {
    stage::use_real_pixels();
    let mut words = std::env::args().skip(1);
    let command = words.next().unwrap_or_default();
    let options = Options::parse(words);
    let result = match command.as_str() {
        // 先等用户停手，再存剪贴板。反过来的话，等待时新复制的内容会被旧的盖掉。
        "own" => stage::wait_until_idle(Duration::from_secs(8), Duration::from_secs(30))
            .and_then(|()| stage::guarded(|| own::all(options.get("only"), options.get("part")))),
        "keep" => stage::keep(),
        "window" => own::window(options.get("kind").unwrap_or("edit")),
        "run" => stage::guarded(|| run(&options)).map(|result| {
            println!("{result}");
            true
        }),
        // 开窗口之前先问一声：剪贴板存得下来吗，用户停手了吗。不改任何东西。
        "ready" => Snapshot::take().and_then(|now| {
            if now.irreplaceable || !now.lost.is_empty() {
                return Err(format!("剪贴板里有没法保存的内容 {:?}，先不测", now.lost));
            }
            stage::wait_until_idle(Duration::from_secs(8), Duration::from_secs(30))?;
            Ok(true)
        }),
        "press" => press(&options),
        "suggested" => options.window().and_then(|window| {
            prototype::suggested(options.get("app").ok_or("缺少 --app")?, window).map(|heard| {
                println!("{}", json!({ "source": heard }));
                true
            })
        }),
        "hints" => options.window().and_then(|window| {
            let get = |name| options.get(name).ok_or(format!("缺少 --{name}"));
            prototype::hints(get("app")?, window, get("live")?, get("text")?).map(|seen| {
                println!("{}", json!({ "seen": seen }));
                true
            })
        }),
        "pick" => options.window().and_then(|window| {
            stage::bring_to_front(window)?;
            let text = options.get("text").ok_or("缺少 --text")?;
            selection::pick(text).then_some(true).ok_or_else(|| "没能选中这段文字".into())
        }),
        "read" => options.window().and_then(|window| {
            stage::bring_to_front(window)?;
            stage::control('A', false);
            std::thread::sleep(Duration::from_millis(100));
            let target = Target::foreground().ok_or("前面没有窗口")?;
            let text = selection::by_copying_quietly(&target).map_err(|e| format!("{e:?}"))?;
            println!("{}", text.unwrap_or_default());
            Ok(true)
        }),
        "kind" => options.window().map(|window| {
            println!("{:?}", Target::of(window));
            true
        }),
        "field" => options.window().and_then(|window| {
            stage::bring_to_front(window)?;
            println!("{:?}", selection::field());
            Ok(true)
        }),
        "place" => options.window().and_then(|window| {
            stage::bring_to_front(window)?;
            if let Some(text) = options.get("text") {
                selection::pick(text).then_some(()).ok_or("没能选中这段文字")?;
                std::thread::sleep(Duration::from_millis(100));
            }
            println!("{}", spot::ask(window, !options.has("unselected"), options.get("shot"))?);
            Ok(true)
        }),
        "photo" => options.window().and_then(|window| {
            stage::bring_to_front(window)?;
            std::thread::sleep(Duration::from_millis(300));
            spot::photograph(&[spot::bounds(window)], options.get("shot").ok_or("缺少 --shot")?)?;
            Ok(true)
        }),
        "own-places" => own::places(options.get("shots")),
        "prototype" => stage::guarded(|| {
            let path = options.get("app").unwrap_or("target/release/jupen.exe");
            let rounds = options.get("rounds").and_then(|n| n.parse().ok()).unwrap_or(20);
            let lead = options.get("lead").and_then(|n| n.parse().ok()).unwrap_or(60);
            prototype::walk(
                path,
                options.get("lab").unwrap_or("edit"),
                options.get("part"),
                rounds,
                Duration::from_millis(lead),
                options.get("shots"),
            )
        }),
        "passage" => passage(&options).map(|v| {
            println!("{v}");
            true
        }),
        "around" => around(&options).map(|v| {
            println!("{v}");
            true
        }),
        "live" => live(options.get("english").unwrap_or("This is a write-back test.")),
        _ => Err("用法：writeback-lab own | own-places | prototype | run | place | passage | around | press | read | kind | live".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

pub struct Options(HashMap<String, String>);

impl Options {
    /// `--名字 值`；后面没有值的当作开关。
    fn parse(words: impl Iterator<Item = String>) -> Self {
        let mut found = HashMap::new();
        let mut name = None;
        for word in words {
            if let Some(next) = word.strip_prefix("--") {
                name = Some(next.to_owned());
                found.insert(next.to_owned(), String::new());
            } else if let Some(name) = name.take() {
                found.insert(name, word);
            }
        }
        Self(found)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    fn window(&self) -> Result<HWND, String> {
        if let Some(window) = self.get("window").and_then(|n| n.parse::<isize>().ok()) {
            return Ok(HWND(window as *mut _));
        }
        let pid = self.get("pid").and_then(|n| n.parse().ok());
        let title = self.get("title");
        if pid.is_none() && title.is_none() {
            return Err("要用 --pid、--title 或 --window 指明窗口".into());
        }
        stage::find_window(pid, title).ok_or_else(|| "没找到这个窗口".into())
    }
}

fn press(options: &Options) -> Result<bool, String> {
    let key = options.get("key").and_then(|key| key.chars().next());
    // 只放行这几个键：全选、存盘、关掉标签页、撤销。
    let key = key.filter(|key| "ASWZ".contains(*key)).ok_or("--key 只能是 A、S、W、Z")?;
    stage::bring_to_front(options.window()?)?;
    stage::control(key, options.has("shift"));
    Ok(true)
}

/// 光标所在的这一段写着什么。`--select 原文`：核对过还是这些字，就选中它；再加 `--english` 就换掉。
/// 看一眼输入框周围有什么字，用了多久。
fn around(options: &Options) -> Result<Value, String> {
    stage::bring_to_front(options.window()?)?;
    let began = Instant::now();
    let looking = platform::around::look();
    looking.hold();
    let held = began.elapsed().as_millis() as u64;
    let seen = looking.wait(Duration::from_secs(3)).unwrap_or_default();
    let took = began.elapsed().as_millis() as u64;
    Ok(json!({ "held_ms": held, "took_ms": took, "above": seen.above, "before": seen.before, "after": seen.after }))
}

fn passage(options: &Options) -> Result<Value, String> {
    use platform::passage::{self, Look};
    stage::bring_to_front(options.window()?)?;
    if options.has("panel") {
        passage::look();
        stage::show_panel(Duration::from_millis(200))?;
        stage::bring_to_front(options.window()?)?;
    }
    // 真的用输入法打几个字母，停下来看它认不认得出，再取消。
    let typing = options.get("typing").unwrap_or_default();
    for letter in typing.to_uppercase().bytes() {
        stage::tap(VIRTUAL_KEY(u16::from(letter)));
        std::thread::sleep(Duration::from_millis(40));
    }
    if !typing.is_empty() {
        std::thread::sleep(Duration::from_millis(800));
    }
    let began = Instant::now();
    let look = passage::look();
    let took = began.elapsed().as_micros() as u64;
    if !typing.is_empty() {
        stage::tap(VK_ESCAPE);
    }
    let mut found = match look {
        Look::Nothing => json!({ "look": "Nothing" }),
        Look::At(p) => json!({
            "look": "At", "field": p.field, "text": p.text, "whole": p.all.is_some_and(|all| all.trim() == p.text.trim()), "composing": p.composing, "caret_first": p.caret_first,
            "lines": p.lines.iter().map(|a| [a.left, a.top, a.right, a.bottom]).collect::<Vec<_>>(),
        }),
    };
    found["us"] = json!(took);
    if let Some(text) = options.get("select") {
        let selected = passage::select(text);
        found["selected"] = json!(selected);
        if let Some(english) = options.get("english").filter(|_| selected) {
            let captured = capture(Reading::AskOnly, Duration::ZERO).ok_or("前面没有窗口")?;
            found["captured"] = json!(captured.selected.as_ref().map(|(text, _)| text));
            let report = write_back(&captured, english);
            found["outcome"] = json!(format!("{:?}", report.outcome));
            found["took_ms"] = json!(report.took.as_millis() as u64);
            clipboard::settle_up();
        }
    }
    Ok(found)
}

fn run(options: &Options) -> Result<Value, String> {
    let window = options.window()?;
    let english = options.get("english").ok_or("缺少 --english")?;
    let trial = Trial {
        window,
        english,
        reading: match options.get("reading") {
            Some("ask") => Reading::AskOnly,
            Some("copy") => Reading::CopyOnly,
            _ => Reading::Auto,
        },
        seed: options.get("seed").unwrap_or("text"),
        panel: options.has("panel"),
        hotkey: options.has("hotkey"),
        cancel: options.has("cancel"),
        between: None,
    };
    let result = trial.run()?;
    let mut result_json = result.json();
    // 没写成时再看 3 秒：对方后来说的和刚才说的一不一样。
    if options.has("trace") && !matches!(&result.report, Some(report) if report.outcome == Outcome::Replaced) {
        let began = Instant::now();
        let mut seen: Vec<String> = Vec::new();
        while began.elapsed() < Duration::from_secs(3) {
            let line =
                format!("英文 {:?} 处，选中 {:?}", selection::count(english), selection::field().selected.map(|s| s.chars().count()));
            if seen.last().is_none_or(|last| !last.ends_with(&line)) {
                seen.push(format!("{} 毫秒：{line}", began.elapsed().as_millis()));
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        result_json["trace"] = json!(seen);
    }
    if matches!(&result.report, Some(report) if report.outcome == Outcome::Copied(Why::NotRead)) {
        // 粘贴可能晚到。等它贴完再放回用户的剪贴板，免得贴出用户的内容。
        std::thread::sleep(Duration::from_secs(3));
    }
    Ok(result_json)
}

pub struct Trial<'a> {
    pub window: HWND,
    pub english: &'a str,
    pub reading: Reading,
    /// 测试前先往剪贴板放什么。
    pub seed: &'a str,
    /// 中间弹出一个会抢键盘的小窗口，模拟我们的面板。
    pub panel: bool,
    /// 真的按一次 Alt E 来触发。
    pub hotkey: bool,
    /// 打开面板又关掉，什么也不写。
    pub cancel: bool,
    /// 取词之后、写回之前发生的事。
    pub between: Option<&'a dyn Fn()>,
}

pub struct Tried {
    pub target: Target,
    pub selected: Option<(String, How)>,
    pub password: bool,
    pub read_only: bool,
    pub unclear: bool,
    pub capture_time: Duration,
    pub report: Option<Report>,
    /// 测试后剪贴板和测试前完全一样。英文要多留一会儿的，催它还原后再比。
    pub same_clipboard: bool,
    pub clipboard_text: Option<String>,
    /// 测试后焦点还在原处。
    pub back: bool,
    /// 测试后还选中着什么，只在取消时读。
    pub still_selected: Option<String>,
    pub contains: Option<bool>,
}

impl Trial<'_> {
    pub fn run(&self) -> Result<Tried, String> {
        stage::seed(self.seed)?.restore()?;
        let before = Snapshot::take()?;
        stage::bring_to_front(self.window)?;

        // `_held` 留到最后才丢：写回时 Alt 可能还按着，这正是要测的。
        let (hotkey, _held) =
            if self.hotkey { stage::press_alt_e().map(|(hotkey, held)| (Some(hotkey), Some(held)))? } else { (None, None) };
        let began = Instant::now();
        let captured = capture(self.reading, Duration::from_secs(2)).ok_or("前面没有窗口")?;
        let capture_time = began.elapsed();
        drop(hotkey);
        if captured.target.window() != self.window {
            return Err("窗口被切走了".into());
        }

        if self.panel || self.cancel {
            stage::show_panel(Duration::from_millis(400))?;
        }
        if let Some(event) = self.between {
            event();
        }
        let report = if self.cancel {
            captured.target.bring_back();
            None
        } else {
            Some(write_back(&captured, self.english))
        };
        let clipboard_text = clipboard::text();
        clipboard::settle_up();
        let after = Snapshot::take()?;
        Ok(Tried {
            same_clipboard: before.contents() == after.contents(),
            clipboard_text,
            back: captured.target.is_current(),
            still_selected: self.cancel.then(|| selection::field().selected).flatten(),
            contains: selection::count(self.english).map(|n| n > 0),
            target: captured.target,
            selected: captured.selected,
            password: captured.password,
            read_only: captured.read_only,
            unclear: captured.unclear,
            capture_time,
            report,
        })
    }
}

impl Tried {
    fn json(&self) -> Value {
        let report = self.report.as_ref();
        json!({
            "app": self.target.app,
            "class": self.target.class,
            "focus": self.target.focus_class,
            "kind": format!("{:?}", self.target.kind),
            "selected": self.selected.as_ref().map(|(text, _)| text),
            "how": self.selected.as_ref().map(|(_, how)| format!("{how:?}")),
            "password": self.password,
            "read_only": self.read_only,
            "unclear": self.unclear,
            "capture_ms": self.capture_time.as_millis() as u64,
            "outcome": report.map(|r| format!("{:?}", r.outcome)),
            "read_ms": report.and_then(|r| r.read_after).map(|d| d.as_millis() as u64),
            "seen_ms": report.and_then(|r| r.seen_after).map(|d| d.as_millis() as u64),
            "again": report.is_some_and(|r| r.again),
            "calm_ms": report.and_then(|r| r.calm_after).map(|d| d.as_millis() as u64),
            "served": report.map(|r| names(&r.served)),
            "refused": report.map(|r| names(&r.refused)),
            "clipboard": report.and_then(|r| r.clipboard.as_ref()).map(|c| format!("{c:?}")),
            "same_clipboard": self.same_clipboard,
            "back": self.back,
            "still_selected": self.still_selected,
            "contains": self.contains,
            "took_ms": report.map(|r| r.took.as_millis() as u64),
            "touched": stage::touches(),
        })
    }
}

fn names(pids: &[u32]) -> Vec<String> {
    pids.iter()
        .map(|pid| match app_name(*pid) {
            name if name.is_empty() => format!("#{pid}"),
            name => name,
        })
        .collect()
}

/// 手动模式：在任何软件里选中文字，按 Alt E。
fn live(english: &str) -> Result<bool, String> {
    println!("选中一段文字，按 Alt E，它会被换成：{english}");
    println!("只替换文字，不会按回车发送。按 Ctrl C 结束。\n");
    let hotkey = stage::Hotkey::alt_e()?;
    loop {
        hotkey.wait();
        let began = Instant::now();
        let Some(captured) = capture(Reading::Auto, Duration::from_secs(2)) else {
            continue;
        };
        let read = began.elapsed();
        let report = write_back(&captured, english);
        let how = match &captured.selected {
            Some((text, How::Asked)) => format!("直接读到 {} 字", text.chars().count()),
            Some((text, How::Copied)) => format!("模拟复制读到 {} 字", text.chars().count()),
            None => "没读到选中的文字".into(),
        };
        println!(
            "{} [{}] {how}，{} 毫秒 | {:?}，{} 毫秒 | 剪贴板：{}",
            captured.target.app,
            captured.target.focus_class,
            read.as_millis(),
            report.outcome,
            report.took.as_millis(),
            match &report.clipboard {
                Some(Fate::Restored) => "已还原".into(),
                Some(other) => format!("{other:?}"),
                None => "没动".into(),
            },
        );
    }
}
