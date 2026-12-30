//! 把原型从头走一遍：按 Alt E 多快看得见，英文写没写对，中文输入法打不打得出字。
//!
//! 默认用演示译文，不联网；`real` 那一段用真的译文。只往自己的测试窗口和原型里按键；真人一碰键盘鼠标就停。

use std::cell::RefCell;
use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use platform::clipboard::Snapshot;
use platform::keys;
use platform::target::Target;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_DOWN, VK_E, VK_ESCAPE, VK_LEFT, VK_MENU, VK_RETURN, VK_SHIFT, VK_SPACE,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{SWP_NOZORDER, SetWindowPos};

use super::own::{CHAT, Lab};
use super::{spot, stage};

/// 和原型里的演示内容一致。
const SOURCE: &str = "这个需求先别急着做，等我跟老板对一下再说";
const DRAFT: &str = "Let's not rush this request. I need to align with my boss first.";
/// 精修以后的，和一句说不清的话。
const REFINED: &str = "Let's not start on this request just yet. I need to check with my manager first.";
const UNCLEAR: &str = "把服务器重启了";
const FINAL: &str = "Let's hold off on this request for now. I need to check with my manager first.";
/// 口头要求改过以后，演示用的那句。
const REVISED: &str = "Could we hold off on this request for now? I'd like to check with the client's boss first.";
/// 垫几行空行，纸条向上长时还在测试窗口范围内，截图不会拍到别的东西。
const ABOVE: &str = "\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n";
const WORDS: [&str; 10] = ["mingtian", "women", "xiexie", "haode", "qingwen", "shijian", "gongzuo", "wenti", "keyi", "zhege"];

const SPOKEN: [&str; 3] = [SOURCE, "你那边要是方便的话，帮我看下这个接口为什么老超时", "不好意思，今天临时有事，评审能不能挪到明天上午"];

struct Prototype {
    process: RefCell<Child>,
    lines: Receiver<String>,
    /// 测试程序不管怎么结束，系统都会顺手关掉原型，免得它一直占着 Alt E。
    job: HANDLE,
    /// 和 Alt 一起按的那个键。用户自己开着朱批时，原型会让到别的键上。
    summon: VIRTUAL_KEY,
    /// 原型说过、没人要的话，出错时拿出来看。
    seen: RefCell<Vec<String>>,
    since: Instant,
}

impl Prototype {
    fn start(path: &str, pen: &str, more: &[&str]) -> Result<Self, String> {
        let mut process = Command::new(path)
            .arg(pen)
            .args(more)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("原型启动不了：{e}"))?;
        let job = unsafe {
            let job = CreateJobObjectW(None, None).map_err(|e| e.to_string())?;
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)
                .and_then(|()| AssignProcessToJobObject(job, HANDLE(process.as_raw_handle())))
                .map_err(|e| e.to_string())?;
            job
        };
        let (tell, lines) = mpsc::channel();
        let output = BufReader::new(process.stdout.take().unwrap());
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if tell.send(line).is_err() {
                    return;
                }
            }
        });
        let mut own = Self { process: RefCell::new(process), lines, job, summon: VK_E, seen: RefCell::default(), since: Instant::now() };
        let key = own.hear("快捷键 ", Duration::from_secs(20))?;
        own.summon = VIRTUAL_KEY(key.trim().parse().map_err(|_| "看不懂原型报的快捷键")?);
        let ready = own.hear("准备好了，", Duration::from_secs(20))?;
        println!("原型{ready}");
        Ok(own)
    }

    /// 它自己没了。退出码说得清是崩了、没内存了，还是正常退出。
    fn gone(&self) -> String {
        let code = self.process.borrow_mut().wait().ok().and_then(|status| status.code());
        code.map_or_else(|| "原型自己退出了".into(), |code| format!("原型自己退出了，退出码 {code:#x}"))
    }

    /// 只归它自己用的内存，按 MB 算。
    fn memory(&self) -> usize {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of_val(&counters) as u32;
        let asked = unsafe { GetProcessMemoryInfo(HANDLE(self.process.borrow().as_raw_handle()), (&raw mut counters).cast(), size) };
        if asked.is_ok() { counters.PrivateUsage / (1 << 20) } else { usize::MAX }
    }

    /// 和 [`Self::hear`] 一样，但这次打开以来已经说过的也算：“露面”报得晚，有的话说在它前面。
    fn heard(&self, start: &str, limit: Duration) -> Result<String, String> {
        let before = self.seen.borrow().iter().rev().take_while(|line| !line.contains("Summon")).find_map(|line| {
            // 前面有七格是时间。
            line.get(7..)?.strip_prefix(start).map(str::to_owned)
        });
        before.map_or_else(|| self.hear(start, limit), Ok)
    }

    /// 上一次写回以后带上了什么，没带就是空的。
    fn along(&self) -> String {
        let seen = self.seen.borrow();
        let now = seen.iter().rev().take_while(|line| !line.contains("Report {"));
        now.filter_map(|line| line.get(7..)?.strip_prefix("带上：").map(str::to_owned)).next().unwrap_or_default()
    }

    /// 等原型打印出这样开头的一行，返回后面的部分。
    fn hear(&self, start: &str, limit: Duration) -> Result<String, String> {
        let began = Instant::now();
        while began.elapsed() < limit {
            stage::progress();
            match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => {
                    if let Some(rest) = line.strip_prefix(start) {
                        return Ok(rest.to_owned());
                    }
                    if let Ok(mut seen) = self.seen.try_borrow_mut() {
                        seen.push(format!("{:>6} {line}", self.since.elapsed().as_millis()));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(self.gone()),
            }
        }
        let seen = self.seen.borrow();
        let tail = seen[seen.len().saturating_sub(14)..].join("\n");
        Err(format!("等了 {} 秒，没等到“{start}”。原型最后说了这些：\n{tail}", limit.as_secs()))
    }
}

impl Drop for Prototype {
    fn drop(&mut self) {
        let process = self.process.get_mut();
        let _ = process.kill();
        let _ = process.wait();
        let _ = unsafe { CloseHandle(self.job) };
    }
}

struct Walk {
    lab: Lab,
    prototype: Prototype,
    good: bool,
    /// 这种窗口看不出贴上没有，英文会在剪贴板上多留一会儿再还。
    late: bool,
}

impl Walk {
    fn say(&mut self, good: bool, what: &str) {
        self.good &= good;
        println!("{}  {what}", if good { "通过" } else { "失败" });
    }

    /// 按键之前先看清楚：前面是不是我们自己的窗口，有没有真人在用。
    fn tap(&self, key: VIRTUAL_KEY) -> Result<(), String> {
        self.check()?;
        keys::send(&[keys::event(key, false), keys::event(key, true)]);
        Ok(())
    }

    fn refine(&self) -> Result<(), String> {
        self.check()?;
        keys::send(&[
            keys::event(VK_SHIFT, false),
            keys::event(VK_RETURN, false),
            keys::event(VK_RETURN, true),
            keys::event(VK_SHIFT, true),
        ]);
        Ok(())
    }

    fn check(&self) -> Result<(), String> {
        stage::progress();
        // 别的程序模拟的也算：用户可能正在远程控制这台电脑。
        if stage::touches() != (0, 0) {
            return Err("有人在用键盘或鼠标，先停下".into());
        }
        let front = Target::foreground().map(|front| front.pid);
        if [Some(self.lab.pid()), Some(self.prototype.process.borrow().id())].contains(&front) {
            Ok(())
        } else {
            Err("别的窗口跑到前面来了，先停下".into())
        }
    }

    /// 按一次 Alt E，返回从按下到纸条看得见的时间。
    fn summon(&self) -> Result<Duration, String> {
        self.check()?;
        let (key, pid) = (self.prototype.summon, self.prototype.process.borrow().id());
        // 从按下的那一刻起，在外面盯着窗口什么时候露面。原型自己的回报可能晚一轮才到。
        let began = Instant::now();
        let watch = thread::spawn(move || {
            while began.elapsed() < Duration::from_secs(3) {
                if stage::showing(pid) {
                    return Some(began.elapsed());
                }
                thread::sleep(Duration::from_millis(1));
            }
            None
        });
        keys::send(&[keys::event(VK_MENU, false), keys::event(key, false)]);
        thread::sleep(Duration::from_millis(60));
        keys::send(&[keys::event(key, true), keys::event(VK_MENU, true)]);
        let line = self.prototype.hear("露面 ", Duration::from_secs(10))?;
        let took = began.elapsed().max(Duration::from_millis(1));
        if line.contains("没显示出来") {
            return Err(format!("纸条没显示出来：{line}"));
        }
        let seen = watch.join().ok().flatten();
        if std::env::var_os("LAB_TIMES").is_some() {
            println!(
                "  外面看到 {} 毫秒，回报到这里 {} 毫秒，原型自己记 {}",
                seen.map_or(-1, |seen| seen.as_millis() as i64),
                took.as_millis(),
                line.trim()
            );
        }
        Ok(seen.unwrap_or(took))
    }

    /// 按住 Alt E 说这么久再松开。真键盘按住时会不停地重复按下，这里也照做。
    fn hold(&self, long: Duration, during: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        self.check()?;
        let (key, began) = (self.prototype.summon, Instant::now());
        let mut during = Some(during);
        keys::send(&[keys::event(VK_MENU, false), keys::event(key, false)]);
        while began.elapsed() < long {
            thread::sleep(Duration::from_millis(33));
            if began.elapsed() > Duration::from_millis(500) {
                keys::send(&[keys::event(key, false)]);
            }
            if began.elapsed() > long / 2
                && let Some(during) = during.take()
            {
                during()?;
            }
        }
        // 先松 Alt 再松字母，最容易漏字的一种。
        keys::send(&[keys::event(VK_MENU, true), keys::event(key, true)]);
        Ok(())
    }

    /// 选中对方的英文：只读不写；说怎么回，回复不能盖掉对方的话。
    fn read(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        const THEIRS: &str =
            "Thanks for putting this together! I wonder if we might want to think a bit more about the error handling before merging.";
        stage::seed("text")?.restore()?;
        let before = Snapshot::take()?;
        self.receive(THEIRS)?;
        self.summon()?;
        self.prototype.hear("读完：", Duration::from_secs(6))?;
        shot(self, "reading")?;
        // 这时 Enter 不归我们管：落在选中的字上，输入框会把它换成一个换行。这里只核对数字键和剪贴板。
        let same = Snapshot::take()?.contents() == before.contents();
        let kept = self.expect(THEIRS);
        self.say(same && kept.is_ok(), &format!("读对方的话，什么也没动（剪贴板没变 {same}）{}", kept.err().unwrap_or_default()));

        // 选中的还是对方的话：回复放剪贴板。
        self.hold(Duration::from_millis(3600), || shot(self, "answering"))?;
        self.prototype.hear("原文：", Duration::from_secs(4))?;
        thread::sleep(Duration::from_millis(300));
        self.tap(VK_RETURN)?;
        let report = self.prototype.hear("写回 ", Duration::from_secs(10))?;
        thread::sleep(Duration::from_millis(300));
        shot(self, "answered")?;
        let kept = self.expect(THEIRS);
        let held = platform::clipboard::text().as_deref() == Some(FINAL);
        self.say(
            kept.is_ok() && held,
            &format!("说怎么回，回复在剪贴板里，没盖掉对方的话（{report}；在剪贴板里 {held}）{}", kept.err().unwrap_or_default()),
        );

        // 看完点进回复框（这里用取消选中代替）再说：直接写到光标处。
        stage::seed("text")?.restore()?;
        let before = Snapshot::take()?;
        self.receive(THEIRS)?;
        self.summon()?;
        self.prototype.hear("读完：", Duration::from_secs(6))?;
        self.lab.caret(0);
        self.hold(Duration::from_millis(3600), || Ok(()))?;
        self.prototype.hear("原文：", Duration::from_secs(4))?;
        thread::sleep(Duration::from_millis(300));
        self.tap(VK_RETURN)?;
        let report = self.prototype.hear("写回 ", Duration::from_secs(10))?;
        thread::sleep(Duration::from_millis(500));
        let (got, want) = (self.lab.text(), format!("{FINAL}{ABOVE}你好，{THEIRS}。谢谢！").replace("\r\n", "\n"));
        let same = self.returned(&before, FINAL)?;
        let detail = if got == want { String::new() } else { format!("实际 {got:?}") };
        self.say(got == want && same, &format!("点进回复框再说，直接写到光标处（{report}；剪贴板复原 {same}）{detail}"));
        Ok(())
    }

    fn talk(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        // 没选中文字：说完换成英文，写到光标处。
        stage::seed("text")?.restore()?;
        let before = Snapshot::take()?;
        self.reset("")?;
        self.hold(Duration::from_millis(3600), || shot(self, "listening"))?;
        let heard = self.prototype.hear("原文：", Duration::from_secs(4))?;
        let early = self.prototype.hear("提前写的用上了", Duration::from_millis(300)).is_ok();
        self.say(early, "松手后没等听完，就先写上了");
        self.tap(VK_RETURN)?;
        let report = self.prototype.hear("写回 ", Duration::from_secs(10))?;
        thread::sleep(Duration::from_millis(500));
        let (got, want) = (self.lab.text(), format!("{FINAL}{ABOVE}你好，{SOURCE}。谢谢！").replace("\r\n", "\n"));
        let same = self.returned(&before, FINAL)?;
        let detail = if got == want { String::new() } else { format!("实际 {got:?}") };
        self.say(
            got == want && same && heard == format!("{SOURCE}。"),
            &format!("按住说一句，写到光标处（{report}；剪贴板复原 {same}）{detail}"),
        );

        // 已经有英文：说怎么改。
        self.write("按住说怎么改，改完写入", REVISED, |walk| {
            thread::sleep(Duration::from_millis(4200));
            walk.hold(Duration::from_millis(1500), || shot(walk, "revising"))?;
            walk.prototype.hear("要求：", Duration::from_secs(4))?;
            thread::sleep(Duration::from_millis(200));
            walk.tap(VK_RETURN)
        })?;
        if self.late {
            // 留着的英文，过了十秒要还成用户原来的内容。
            let began = Instant::now();
            while Snapshot::take()?.contents() != before.contents() && began.elapsed() < Duration::from_secs(12) {
                self.check()?;
                thread::sleep(Duration::from_millis(200));
            }
            let same = Snapshot::take()?.contents() == before.contents();
            self.say(same, &format!("{} 秒后还了原来的剪贴板", began.elapsed().as_secs()));
        }

        // 按住了却没说话：什么都不写。
        self.reset("")?;
        self.hold(Duration::from_millis(420), || Ok(()))?;
        let heard = self.prototype.hear("原文：", Duration::from_secs(2));
        shot(self, "silence")?;
        self.tap(VK_ESCAPE)?;
        thread::sleep(Duration::from_millis(300));
        let kept = self.expect(SOURCE).and_then(|()| if heard.is_err() { Ok(()) } else { Err("没说话也去译了".into()) });
        self.say(kept.is_ok(), &format!("按住没说话，什么也没动 {}", kept.err().unwrap_or_default()));
        Ok(())
    }

    /// 文字重新摆好，选中要翻译的那句。
    fn reset(&self, chosen: &str) -> Result<(), String> {
        self.lab.set(&format!("{ABOVE}你好，{SOURCE}。谢谢！"), chosen);
        stage::bring_to_front(self.lab.top)
    }

    /// 窗口里是对方的话，选中它。
    fn receive(&self, theirs: &str) -> Result<(), String> {
        self.lab.set(&format!("{ABOVE}你好，{theirs}。谢谢！"), theirs);
        stage::bring_to_front(self.lab.top)
    }

    fn expect(&self, english: &str) -> Result<(), String> {
        let want = format!("{ABOVE}你好，{english}。谢谢！").replace("\r\n", "\n");
        let got = self.lab.text();
        if got == want { Ok(()) } else { Err(format!("应为 {:?}，实际 {:?}", want.trim(), got.trim())) }
    }

    fn photograph(&self, path: &str) -> Result<(), String> {
        let mut area = spot::bounds(self.lab.top);
        area.left += 24;
        area.top += 24;
        area.right -= 24;
        area.bottom -= 24;
        spot::photograph(&[area], path)
    }

    fn speed(&mut self, rounds: usize) -> Result<(), String> {
        self.reset(SOURCE)?;
        let first = self.summon()?;
        let mut times = Vec::new();
        for _ in 0..rounds {
            thread::sleep(Duration::from_millis(120));
            self.tap(VK_ESCAPE)?;
            thread::sleep(Duration::from_millis(120));
            times.push(self.summon()?);
        }
        self.tap(VK_ESCAPE)?;
        thread::sleep(Duration::from_millis(150));
        times.sort();
        let at = |part: f32| times[((times.len() as f32 * part).ceil() as usize).clamp(1, times.len()) - 1].as_millis();
        let what = format!(
            "弹出速度：第一次 {} 毫秒；之后 {rounds} 次，中位 {}，95% 在 {} 内，最慢 {}",
            first.as_millis(),
            at(0.5),
            at(0.95),
            at(1.0),
        );
        self.say(at(0.95) <= 200, &what);
        thread::sleep(Duration::from_secs(1));
        let held = self.prototype.memory();
        self.say(held <= 60, &format!("用过以后待命，占内存 {held} MB"));
        let kept = self.expect(SOURCE);
        self.say(kept.is_ok(), &format!("按 Esc 关掉，原文没动 {}", kept.err().unwrap_or_default()));

        // 关掉之后 Enter 要还给原来的软件。
        self.tap(VK_RETURN)?;
        thread::sleep(Duration::from_millis(100));
        let given_back = self.expect("\n");
        self.say(given_back.is_ok(), &format!("关掉后 Enter 照常换行 {}", given_back.err().unwrap_or_default()));
        Ok(())
    }

    /// 剪贴板该是什么样：马上还了原来的，或者先留着英文。
    fn returned(&self, before: &Snapshot, english: &str) -> Result<bool, String> {
        if self.late {
            return Ok(platform::clipboard::text().as_deref() == Some(english));
        }
        Ok(Snapshot::take()?.contents() == before.contents())
    }

    /// 写一次。`act` 在纸条露面以后按键。
    fn write(&mut self, name: &str, english: &str, act: impl Fn(&Self) -> Result<(), String>) -> Result<(), String> {
        self.write_from(SOURCE, name, english, act)
    }

    fn write_from(&mut self, source: &str, name: &str, english: &str, act: impl Fn(&Self) -> Result<(), String>) -> Result<(), String> {
        stage::seed("text")?.restore()?;
        let before = Snapshot::take()?;
        self.lab.set(&format!("{ABOVE}你好，{source}。谢谢！"), source);
        stage::bring_to_front(self.lab.top)?;
        self.summon()?;
        act(self)?;
        let report = self.prototype.hear("写回 ", Duration::from_secs(10))?;
        // 手快多按了一次 Enter，不能多出一行，更不能把话发出去。
        thread::sleep(Duration::from_millis(120));
        self.tap(VK_RETURN)?;
        thread::sleep(Duration::from_millis(500));
        let same = self.returned(&before, english)?;
        let result = self.expect(english).and_then(|()| {
            same.then_some(()).ok_or("剪贴板没复原".to_owned())?;
            Target::of(self.lab.top).is_current().then_some(()).ok_or("焦点没留在原处".to_owned())
        });
        if result.is_err() {
            // 把细节也收进来，好查原因。
            let _ = self.prototype.hear("（没有这一行）", Duration::from_millis(200)).map_err(|e| println!("{e}"));
        }
        self.say(result.is_ok(), &format!("{name}（{report}）{}", result.err().unwrap_or_default()));
        Ok(())
    }

    /// 同样的改法来了第二次才问，按 0 记住。
    fn habit(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        let swapped = FINAL.replace("hold off on", "deprioritize");
        let swap = |walk: &Self| {
            thread::sleep(Duration::from_millis(4200));
            walk.tap(VIRTUAL_KEY(u16::from(b'1')))?;
            thread::sleep(Duration::from_millis(300));
            Ok::<(), String>(())
        };
        self.write("头一次换词，不问", &swapped, |walk| {
            swap(walk)?;
            walk.tap(VK_RETURN)
        })?;
        let told = RefCell::new(String::new());
        self.write("第二次换成一样的，问一句，按 0 记住", &swapped, |walk| {
            swap(walk)?;
            shot(walk, "offer")?;
            walk.tap(VIRTUAL_KEY(u16::from(b'0')))?;
            *told.borrow_mut() = walk.prototype.hear("记住：", Duration::from_secs(2))?;
            thread::sleep(Duration::from_millis(200));
            shot(walk, "kept")?;
            walk.tap(VK_RETURN)
        })?;
        let told = told.into_inner();
        self.say(told == "先别急着做 → deprioritize", &format!("记住的是：{told}"));
        let softer = |walk: &Self| {
            thread::sleep(Duration::from_millis(4200));
            walk.hold(Duration::from_millis(1200), || Ok(()))?;
            walk.prototype.hear("要求：", Duration::from_secs(4)).map(drop)
        };
        self.write("头一次说怎么改，不问", REVISED, |walk| {
            softer(walk)?;
            walk.tap(VK_RETURN)
        })?;
        let told = RefCell::new(String::new());
        self.write("第二次提一样的要求，问一句，按 0 记住", REVISED, |walk| {
            softer(walk)?;
            thread::sleep(Duration::from_millis(900));
            shot(walk, "offer-manner")?;
            walk.tap(VIRTUAL_KEY(u16::from(b'0')))?;
            *told.borrow_mut() = walk.prototype.hear("记住：", Duration::from_secs(2))?;
            walk.tap(VK_RETURN)
        })?;
        let told = told.into_inner();
        self.say(told == "给同事都语气软一点", &format!("记住的是：{told}"));
        Ok(())
    }

    /// 打开了“看周围的对话”：看得见的才读，密码不读；弹出不能因此变慢。
    fn around(&mut self, rounds: usize, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        let seen = RefCell::new(String::new());
        self.write("看过周围的对话再写", FINAL, |walk| {
            *seen.borrow_mut() = walk.prototype.heard("看到：", Duration::from_secs(2))?;
            shot(walk, "looked")?;
            thread::sleep(Duration::from_millis(3600));
            walk.tap(VK_RETURN)
        })?;
        let seen = seen.into_inner();
        let whole = seen == format!("{} / {} / 你好， / [here] / 。谢谢！", CHAT[0], CHAT[1]);
        self.say(whole, &format!("看到的是：{seen}"));
        self.speed(rounds)
    }

    /// 打开了“学你的改法”：写好以后改了一个词，下次用到就问，按 0 才记住。
    fn edits(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        let enter = |walk: &Self| {
            thread::sleep(Duration::from_millis(4200));
            walk.tap(VK_RETURN)
        };
        let settle = Duration::from_millis(900);
        self.write("写一句，等会儿改它", FINAL, enter)?;
        thread::sleep(settle);
        self.lab.amend("my manager", "my boss");
        self.tap(VK_LEFT)?;
        thread::sleep(settle);
        // 发出去以后，输入框就空了。
        self.lab.set("", "");
        self.tap(VK_LEFT)?;
        let edited = self.prototype.hear("改成了：", Duration::from_secs(3)).unwrap_or_default();
        self.say(edited == FINAL.replace("my manager", "my boss"), &format!("看出改成了：{edited}"));
        self.prototype.hear("改动：记下了", Duration::from_secs(2))?;

        let told = RefCell::new(String::new());
        self.write("下次用到这个词，问一句，按 0 记住", REVISED, |walk| {
            thread::sleep(Duration::from_millis(4200));
            shot(walk, "offer-fixed")?;
            walk.tap(VIRTUAL_KEY(u16::from(b'0')))?;
            *told.borrow_mut() = walk.prototype.hear("记住：", Duration::from_secs(2))?;
            thread::sleep(Duration::from_millis(1800));
            walk.tap(VK_RETURN)
        })?;
        let told = told.into_inner();
        self.say(told == "老板 → boss", &format!("记住的是：{told}"));

        // 只在后面接着写，不是改；这时再按快捷键，也不该冒出什么来。
        self.write("再写一句，后面接着写", FINAL, enter)?;
        thread::sleep(settle);
        self.lab.amend("谢谢！", "谢谢！明天见");
        self.tap(VK_LEFT)?;
        thread::sleep(settle);
        self.lab.set("", "");
        self.tap(VK_LEFT)?;
        let quiet = self.prototype.hear("改成了：", Duration::from_millis(1500)).is_err();
        self.say(quiet, "只是接着写，不当成改");
        Ok(())
    }

    /// 记得刚才在这个窗口说过什么；给它看自己写的英文，以后照着写。
    fn recall(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        const MINE: &str = "hey, quick one - can you take a look at the PR when you get a sec? no rush, tomorrow is fine";
        let enter = |walk: &Self| {
            thread::sleep(Duration::from_millis(4200));
            walk.tap(VK_RETURN)
        };
        self.write("先写一句", FINAL, enter)?;
        let along = RefCell::new(String::new());
        self.write("接着写一句，带上刚才那句", FINAL, |walk| {
            thread::sleep(Duration::from_millis(4200));
            let _ = walk.prototype.hear("（把打印的都收下来）", Duration::from_millis(100));
            *along.borrow_mut() = walk.prototype.along();
            walk.tap(VK_RETURN)
        })?;
        let along = along.into_inner();
        self.say(along == "前文 1 句，样子 0 段", &format!("带上的是：{along}"));
        let spied = self.prototype.seen.borrow().iter().any(|line| line.contains("看到：") || line.contains("改成了："));
        self.say(!spied, "没打开，就不看周围的对话，也不看改了什么");

        stage::seed("text")?.restore()?;
        let before = Snapshot::take()?;
        self.receive(MINE)?;
        self.summon()?;
        self.prototype.hear("读完：", Duration::from_secs(6))?;
        self.hold(Duration::from_millis(1500), || Ok(()))?;
        let kept = self.prototype.hear("记住：", Duration::from_secs(4))?;
        thread::sleep(Duration::from_millis(400));
        shot(self, "taught")?;
        self.tap(VK_ESCAPE)?;
        thread::sleep(Duration::from_millis(300));
        let same = Snapshot::take()?.contents() == before.contents();
        let still = self.expect(MINE);
        self.say(
            same && still.is_ok(),
            &format!("说“以后照这个写”，记住：{kept}（原文没动，剪贴板没变 {same}）{}", still.err().unwrap_or_default()),
        );

        let along = RefCell::new(String::new());
        self.write("再写一句，照着自己的口气", FINAL, |walk| {
            thread::sleep(Duration::from_millis(4200));
            let _ = walk.prototype.hear("（把打印的都收下来）", Duration::from_millis(100));
            *along.borrow_mut() = walk.prototype.along();
            walk.tap(VK_RETURN)
        })?;
        let along = along.into_inner();
        self.say(along.ends_with("样子 1 段"), &format!("带上的是：{along}"));
        Ok(())
    }

    fn typing(&mut self, rounds: usize, lead: Duration, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        self.reset("")?;
        let mut typed = Vec::new();
        for word in WORDS.iter().cycle().take(rounds) {
            self.summon()?;
            thread::sleep(lead);
            for letter in word.to_uppercase().bytes() {
                self.tap(VIRTUAL_KEY(u16::from(letter)))?;
                thread::sleep(Duration::from_millis(12));
            }
            thread::sleep(Duration::from_millis(120));
            if typed.len() == 1 {
                // 选字的小窗应该贴着正在打的字。
                thread::sleep(Duration::from_millis(400));
                shot(self, "choosing")?;
            }
            self.tap(VK_SPACE)?;
            thread::sleep(Duration::from_millis(80));
            self.tap(VK_RETURN)?;
            let heard = self.prototype.hear("原文：", Duration::from_secs(2)).unwrap_or_else(|_| "（什么都没有）".into());
            typed.push((*word, heard));
            self.tap(VK_ESCAPE)?;
            thread::sleep(Duration::from_millis(180));
        }
        let chinese = |text: &str| !text.is_empty() && text.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let bad: Vec<_> = typed.iter().filter(|(_, text)| !chinese(text)).collect();
        let what =
            format!("中文输入法：{rounds} 次里 {} 次没打出中文 {bad:?}；头几次打出的是 {:?}", bad.len(), &typed[..typed.len().min(4)],);
        self.say(bad.is_empty(), &what);
        let kept = self.expect(SOURCE);
        self.say(kept.is_ok(), &format!("打字没漏到原来的窗口 {}", kept.err().unwrap_or_default()));

        // 电脑太忙时，走查自己也会被卡住，多余的 Enter 按下去已经过了保护的时间，漏过去是应该的。这样的一遍不算，重来。
        for _ in 0..4 {
            if self.write_from_blank()? {
                return Ok(());
            }
        }
        self.say(false, "电脑太忙，四遍都没能在写完后马上按下多余的 Enter");
        Ok(())
    }

    /// 从空白纸条写一次：光标在最前面，英文应该出现在那里，多按的 Enter 不能漏过去。Enter 按晚了就说这一遍不算。
    fn write_from_blank(&mut self) -> Result<bool, String> {
        self.reset("")?;
        self.summon()?;
        thread::sleep(Duration::from_millis(60));
        for letter in WORDS[0].to_uppercase().bytes() {
            self.tap(VIRTUAL_KEY(u16::from(letter)))?;
        }
        thread::sleep(Duration::from_millis(150));
        self.tap(VK_SPACE)?;
        thread::sleep(Duration::from_millis(100));
        self.tap(VK_RETURN)?;
        self.prototype.hear("原文：", Duration::from_secs(2))?;
        thread::sleep(Duration::from_millis(300));
        self.tap(VK_RETURN)?;
        let report = self.prototype.hear("写回 ", Duration::from_secs(10))?;
        let written = Instant::now();
        thread::sleep(Duration::from_millis(120));
        self.tap(VK_RETURN)?;
        let late = written.elapsed().as_millis();
        thread::sleep(Duration::from_millis(500));
        // 保护的时间是 400 毫秒，留一点余量。
        if late > 350 {
            return Ok(false);
        }
        let (got, want) = (self.lab.text(), format!("{FINAL}{ABOVE}你好，{SOURCE}。谢谢！").replace("\r\n", "\n"));
        let detail = if got == want { String::new() } else { format!("实际 {got:?}") };
        self.say(got == want, &format!("从空白纸条写到光标处（{report}）{detail}"));
        if got != want {
            // 偶尔才有一次，当场把经过留下来：多按的 Enter 拦没拦住，隔了多久。
            let _ = self.prototype.hear("（没有这一行，只为把后面的都收进来）", Duration::from_millis(300));
            let seen = self.prototype.seen.borrow();
            println!("写完后 {late} 毫秒按下多余的 Enter。经过：\n{}", seen[seen.len().saturating_sub(16)..].join("\n"));
        }
        Ok(true)
    }

    /// 纸总是空的：上次没写进去的话不会自己冒出来，按 ↑ 才拿回来。
    fn blank(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        let write = |walk: &Self| {
            walk.tap(VK_RETURN)?;
            Ok::<_, String>(walk.prototype.hear("原文：", Duration::from_secs(2)).unwrap_or_else(|_| "（什么都没有）".into()))
        };
        self.reset("")?;
        self.summon()?;
        thread::sleep(Duration::from_millis(100));
        self.pinyin(&["nihao"])?;
        // 点到别处去了。
        stage::bring_to_front(self.lab.top)?;
        thread::sleep(Duration::from_millis(300));
        self.summon()?;
        thread::sleep(Duration::from_millis(300));
        shot(self, "blank-again")?;
        self.pinyin(&["mingtian"])?;
        let heard = write(self)?;
        self.say(heard == "明天", &format!("上次没写进去的不冒出来，直接打新的：{heard}"));
        self.tap(VK_ESCAPE)?;
        thread::sleep(Duration::from_millis(300));
        self.summon()?;
        thread::sleep(Duration::from_millis(100));
        self.tap(VK_UP)?;
        thread::sleep(Duration::from_millis(200));
        shot(self, "blank-back")?;
        let heard = write(self)?;
        self.say(heard == "你好", &format!("按 ↑ 拿回上次那句：{heard}"));
        self.tap(VK_ESCAPE)
    }

    /// 用微软拼音打几个词，每个词按空格选第一个。
    /// 原来的软件停在英文状态，空白纸条里也该直接打得出中文；收起以后，原来的软件还是英文。
    fn english(&mut self, lead: Duration) -> Result<(), String> {
        let types_letters = |walk: &Self| {
            walk.reset("")?;
            stage::bring_to_front(walk.lab.top)?;
            let before = walk.lab.text();
            walk.pinyin(&["nihao"])?;
            thread::sleep(Duration::from_millis(300));
            Ok::<_, String>(walk.lab.text() != before && walk.lab.text().contains("nihao"))
        };
        // Shift 在中文和英文之间来回切。
        let mut english = types_letters(self)?;
        if !english {
            self.tap(VK_SHIFT)?;
            thread::sleep(Duration::from_millis(200));
            english = types_letters(self)?;
        }
        self.say(english, "先把原来的软件切成英文状态");
        if english {
            self.typing(4, lead, |_, _| Ok(()))?;
            let still = types_letters(self)?;
            self.say(still, "收起纸条以后，原来的软件还是英文状态");
            self.tap(VK_SHIFT)?;
        }
        Ok(())
    }

    fn pinyin(&self, words: &[&str]) -> Result<(), String> {
        for word in words {
            for letter in word.to_uppercase().bytes() {
                self.tap(VIRTUAL_KEY(u16::from(letter)))?;
                thread::sleep(Duration::from_millis(25));
            }
            thread::sleep(Duration::from_millis(150));
            self.tap(VK_SPACE)?;
            thread::sleep(Duration::from_millis(120));
        }
        Ok(())
    }

    /// 等它译完露面，返回它看到的那一段，和停手后过了多久露面。
    fn follows(&self) -> Result<(String, u128), String> {
        let began = Instant::now();
        let seen = self.prototype.hear("原文：", Duration::from_secs(5))?;
        self.prototype.hear("边打边译：露面", Duration::from_secs(3))?;
        Ok((seen, began.elapsed().as_millis()))
    }

    /// 边打边译：写中文停一下，英文自己出现；按 Tab 换上，按 Esc 收起，接着打就让开。
    fn live(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        let quiet = |walk: &Self| match walk.prototype.hear("原文：", Duration::from_millis(2600)) {
            Ok(seen) => {
                println!("      它去译了 {seen:?}");
                false
            }
            Err(_) => true,
        };
        let line = |walk: &Self, n: usize| walk.lab.text().lines().nth(n).unwrap_or_default().to_owned();
        self.lab.set(ABOVE, "");
        stage::bring_to_front(self.lab.top)?;
        for _ in 0..10 {
            self.tap(VK_DOWN)?;
        }
        // 拼音打到一半停下来，不能拿去译。
        self.pinyin(&["mingtian", "women"])?;
        for letter in "KAIHUI".bytes() {
            self.tap(VIRTUAL_KEY(u16::from(letter)))?;
            thread::sleep(Duration::from_millis(25));
        }
        let halfway = quiet(self);
        if !halfway {
            println!("      当时浮在上面的窗口：{}", stage::floating().join("；"));
        }
        self.say(halfway, "拼音还没选字时停下来，不译");
        self.tap(VK_SPACE)?;
        let (seen, took) = self.follows()?;
        self.say(seen == "明天我们开会", &format!("写完停下来，{took} 毫秒后英文出现，看到的是 {seen:?}"));
        thread::sleep(Duration::from_millis(2400));
        shot(self, "live")?;
        self.tap(VK_TAB)?;
        let report = self.prototype.hear("写回 ", Duration::from_secs(5))?;
        thread::sleep(Duration::from_millis(500));
        let got = line(self, 10);
        self.say(got == FINAL, &format!("按 Tab 换上（{report}）{got:?}"));
        stage::control('Z', false);
        thread::sleep(Duration::from_millis(200));
        let whole = self.lab.text();
        let again = quiet(self);
        let back = line(self, 10);
        if back != "明天我们开会" {
            println!("      撤销后全文 {whole:?}，过一会儿 {:?}", self.lab.text());
        }
        self.say(again && back == "明天我们开会", &format!("撤销回到中文，不再冒出来 {back:?}"));

        // 换一行：露面以后接着打，先收起来，停下来再译整段。
        self.tap(VK_DOWN)?;
        self.pinyin(&["zhege", "wenti", "shijian"])?;
        self.follows()?;
        self.pinyin(&["keyi"])?;
        let away = self.prototype.hear("边打边译：收起", Duration::from_secs(2));
        let (seen, _) = self.follows()?;
        self.say(away.is_ok() && seen.ends_with("可以"), &format!("接着打字就让开，停下来译整段 {seen:?}"));
        // Enter 是原来软件的。
        self.tap(VK_RETURN)?;
        let away = self.prototype.hear("边打边译：收起", Duration::from_secs(2));
        self.say(away.is_ok() && line(self, 11).ends_with("可以") && line(self, 12).is_empty(), "按 Enter 是原来软件的换行，英文收起");

        self.pinyin(&["women", "gongzuo", "shijian"])?;
        self.follows()?;
        self.tap(VK_ESCAPE)?;
        thread::sleep(Duration::from_millis(200));
        self.pinyin(&["wenti"])?;
        let silent = quiet(self);
        self.say(silent, "按 Esc 收起，这一段不再打扰");

        // 看着英文时按 Alt E：变成平常的纸条，按 1 换一种理解，按 Enter 写入。
        self.tap(VK_RETURN)?;
        self.pinyin(&["mingtian", "gongzuo", "wenti"])?;
        self.follows()?;
        thread::sleep(Duration::from_millis(2600));
        let key = self.prototype.summon;
        self.check()?;
        keys::send(&[keys::event(VK_MENU, false), keys::event(key, false)]);
        thread::sleep(Duration::from_millis(60));
        keys::send(&[keys::event(key, true), keys::event(VK_MENU, true)]);
        thread::sleep(Duration::from_millis(1200));
        shot(self, "live-closer")?;
        self.tap(VIRTUAL_KEY(u16::from(b'1')))?;
        thread::sleep(Duration::from_millis(250));
        self.tap(VK_RETURN)?;
        let report = self.prototype.hear("写回 ", Duration::from_secs(5))?;
        thread::sleep(Duration::from_millis(500));
        let got = line(self, 13);
        self.say(got == FINAL.replace("hold off on", "deprioritize"), &format!("按 Alt E 细看，换个词再写入（{report}）{got:?}"));
        Ok(())
    }

    /// 用真的译文写回去。译文每次不一样，只查是不是写在原处、有没有剩下中文。
    fn real(&mut self, shot: impl Fn(&Self, &str) -> Result<(), String>) -> Result<(), String> {
        for (number, source) in SPOKEN.iter().enumerate() {
            stage::seed("text")?.restore()?;
            let before = Snapshot::take()?;
            self.lab.set(&format!("{ABOVE}你好，{source}。谢谢！"), source);
            stage::bring_to_front(self.lab.top)?;
            self.summon()?;
            let began = Instant::now();
            if number == 0 {
                // 第一句慢慢看：初稿、朱批各拍一张。
                thread::sleep(Duration::from_millis(1400));
                shot(self, "real-draft")?;
                thread::sleep(Duration::from_millis(4600));
                shot(self, "real-marks")?;
            } else {
                thread::sleep(Duration::from_millis(300));
            }
            self.tap(VK_RETURN)?;
            let report = self.prototype.hear("写回 ", Duration::from_secs(30))?;
            let took = began.elapsed().as_millis();
            thread::sleep(Duration::from_millis(500));
            let same = Snapshot::take()?.contents() == before.contents();
            let got = self.lab.text();
            let start = format!("{ABOVE}你好，").replace("\r\n", "\n");
            let english = got.strip_prefix(&start).and_then(|rest| rest.strip_suffix("。谢谢！")).unwrap_or_default();
            let good = same && !english.is_empty() && !english.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            let waited = if number == 0 { "，其中专门等了 6 秒拍图" } else { "" };
            self.say(good, &format!("{source}\n      → {english}\n      （{took} 毫秒后写好{waited}；写回 {report}；剪贴板复原 {same}）"));
        }
        Ok(())
    }

    fn place(&self, left: i32, top: i32) -> Result<(), String> {
        unsafe { SetWindowPos(self.lab.top, None, left, top, 1700, 1100, SWP_NOZORDER) }.map_err(|e| e.to_string())
    }
}

/// `part`：`speed`、`write`、`recall`、`type`、`talk`、`screens`，不写就全跑。`real` 要联网，只有点名才跑。
/// `kind`：测试窗口的种类。`edit` 什么都肯说；`mute` 像微信，不让看输入框里的字。
/// 在这个窗口里打开空白纸条，按 ↑ 拿来输入框里的灰字建议，写进去。返回纸条送去译的原文。
pub fn suggested(path: &str, window: windows::Win32::Foundation::HWND) -> Result<String, String> {
    let prototype = Prototype::start(path, "--demo", &[])?;
    stage::bring_to_front(window)?;
    keys::send(&[keys::event(VK_MENU, false), keys::event(prototype.summon, false)]);
    thread::sleep(Duration::from_millis(60));
    keys::send(&[keys::event(prototype.summon, true), keys::event(VK_MENU, true)]);
    prototype.hear("露面 ", Duration::from_secs(5))?;
    thread::sleep(Duration::from_millis(250));
    stage::tap(VK_UP);
    thread::sleep(Duration::from_millis(150));
    stage::tap(VK_RETURN);
    let source = prototype.hear("原文：", Duration::from_secs(3))?;
    thread::sleep(Duration::from_millis(3500));
    stage::tap(VK_RETURN);
    thread::sleep(Duration::from_millis(1500));
    Ok(source)
}

/// 开着边打边译，在这个窗口的空输入框里打一句、发出去。返回它前后一共去译了哪些字：该只有打的那句。
pub fn hints(path: &str, window: windows::Win32::Foundation::HWND, app: &str, text: &str) -> Result<Vec<String>, String> {
    let prototype = Prototype::start(path, "--demo", &["--live", app])?;
    let mut seen = Vec::new();
    let mut listen = |most: u64| seen.extend(prototype.hear("原文：", Duration::from_millis(most)));
    stage::bring_to_front(window)?;
    // 露着提示字，什么都没打。
    listen(3000);
    for unit in text.encode_utf16() {
        keys::send(&[unicode(unit, false), unicode(unit, true)]);
        thread::sleep(Duration::from_millis(30));
    }
    listen(4000);
    // 发出去以后，提示字又露出来。
    stage::tap(VK_RETURN);
    listen(3500);
    Ok(seen)
}

/// 直接打一个字，不经过输入法。
fn unicode(unit: u16, up: bool) -> INPUT {
    let mut input = keys::event(VIRTUAL_KEY(0), up);
    let key = unsafe { &mut input.Anonymous.ki };
    key.wScan = unit;
    key.dwFlags = if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE };
    input
}

/// 不指名就不走的几段，和平时都走的。
const PARTS: [&str; 16] = [
    "real", "live", "around", "edits", "speed", "write", "refine", "habit", "recall", "type", "english", "blank", "talk", "reader", "read",
    "screens",
];

/// `lead`：空白纸条出现后，过多久开始打字。
pub fn walk(path: &str, kind: &str, part: Option<&str>, rounds: usize, lead: Duration, shots: Option<&str>) -> Result<bool, String> {
    // 写错了名字，一项都不会测，看着却像全过了。
    if let Some(part) = part.filter(|part| !PARTS.contains(part)) {
        return Err(format!("没有“{part}”这一段，只有：{}", PARTS.join("、")));
    }
    let wants = |name: &str| part.is_none_or(|part| part == name);
    let more: &[&str] = match part {
        Some("live") => &["--live", "writeback-lab"],
        Some("around") => &["--looks"],
        Some("edits") => &["--learns"],
        _ => &[],
    };
    let mut walk = Walk {
        prototype: Prototype::start(path, if part == Some("real") { "--key-from-env" } else { "--demo" }, more)?,
        lab: Lab::open(if part == Some("around") { "chat" } else { kind })?,
        good: true,
        late: kind == "mute",
    };
    walk.lab.fill();
    walk.place(200, 200)?;
    let shot = |walk: &Walk, name: &str| shots.map_or(Ok(()), |folder| walk.photograph(&format!("{folder}/{name}.bmp")));

    if part == Some("real") {
        walk.real(shot)?;
    }
    if part == Some("live") {
        walk.live(shot)?;
    }
    if part == Some("around") {
        walk.around(rounds, shot)?;
    }
    if part == Some("edits") {
        walk.edits(shot)?;
    }
    if wants("speed") {
        walk.speed(rounds)?;
    }
    if wants("write") {
        walk.write("等标注好，按 1 换一种理解，再写入", &FINAL.replace("hold off on", "deprioritize"), |walk| {
            thread::sleep(Duration::from_millis(1500));
            shot(walk, "draft")?;
            thread::sleep(Duration::from_millis(2600));
            shot(walk, "marks")?;
            walk.tap(VIRTUAL_KEY(u16::from(b'1')))?;
            // 等换词后的回读也到了再拍。
            thread::sleep(Duration::from_millis(1100));
            shot(walk, "swapped")?;
            walk.tap(VK_RETURN)
        })?;
        walk.write("一出来就按 Enter，等到定稿才写", FINAL, |walk| {
            thread::sleep(Duration::from_millis(300));
            walk.tap(VK_RETURN)
        })?;
        walk.write("等不及，再按一次，用初稿", DRAFT, |walk| {
            thread::sleep(Duration::from_millis(300));
            walk.tap(VK_RETURN)?;
            // 要在初稿写完以后、定稿之前：按下 Alt E 后的 1.3 到 2.5 秒。“露面”有时 0.06 秒就报，有时要 0.7 秒。
            thread::sleep(Duration::from_millis(1200));
            walk.tap(VK_RETURN)
        })?;
    }
    if wants("refine") {
        walk.write_from(UNCLEAR, "说不清是谁做的，问一句，按 2 选", "Please restart the server.", |walk| {
            thread::sleep(Duration::from_millis(2400));
            shot(walk, "asked")?;
            walk.tap(VIRTUAL_KEY(u16::from(b'2')))?;
            thread::sleep(Duration::from_millis(300));
            walk.tap(VK_RETURN)
        })?;
        walk.write("按 Shift Enter 精修一遍，再写入", REFINED, |walk| {
            thread::sleep(Duration::from_millis(4200));
            walk.refine()?;
            thread::sleep(Duration::from_millis(3200));
            shot(walk, "refined")?;
            walk.tap(VK_RETURN)
        })?;
        walk.write("精修完又换回原来的，朱批还能按", &FINAL.replace("hold off on", "deprioritize"), |walk| {
            thread::sleep(Duration::from_millis(4200));
            walk.refine()?;
            thread::sleep(Duration::from_millis(3000));
            walk.refine()?;
            thread::sleep(Duration::from_millis(250));
            walk.tap(VIRTUAL_KEY(u16::from(b'1')))?;
            thread::sleep(Duration::from_millis(250));
            walk.tap(VK_RETURN)
        })?;
    }
    if wants("habit") {
        walk.habit(shot)?;
    }
    if wants("recall") {
        walk.recall(shot)?;
    }
    if wants("type") {
        walk.typing(rounds, lead, shot)?;
    }
    if wants("english") {
        walk.english(lead)?;
    }
    if wants("blank") {
        walk.blank(shot)?;
    }
    if wants("talk") {
        walk.talk(shot)?;
    }
    if wants("reader") {
        walk.write("按三下 Tab 换说话对象，改完写入", REVISED, |walk| {
            thread::sleep(Duration::from_millis(4200));
            walk.tap(VK_TAB)?;
            walk.prototype.hear("说给：agent", Duration::from_secs(2))?;
            thread::sleep(Duration::from_millis(120));
            walk.tap(VK_TAB)?;
            walk.prototype.hear("说给：客户", Duration::from_secs(2))?;
            thread::sleep(Duration::from_millis(120));
            walk.tap(VK_TAB)?;
            walk.prototype.hear("说给：开源社区", Duration::from_secs(2))?;
            shot(walk, "reader")?;
            thread::sleep(Duration::from_millis(1800));
            walk.tap(VK_RETURN)
        })?;
        let sourced = format!("{SOURCE}\n\n> {FINAL}");
        walk.write("再按一下 Tab，中文原文也一起贴上", &sourced, |walk| {
            thread::sleep(Duration::from_millis(4200));
            walk.tap(VK_TAB)?;
            let next = walk.prototype.hear("说给：", Duration::from_secs(2))?;
            if next != "开源社区" {
                return Err(format!("该还是开源社区，只多贴一份原文，却是{next}"));
            }
            thread::sleep(Duration::from_millis(300));
            shot(walk, "sourced")?;
            walk.tap(VK_RETURN)
        })?;
        walk.write("在同一个软件里再写，记得上次说给谁", FINAL, |walk| {
            thread::sleep(Duration::from_millis(4200));
            walk.tap(VK_TAB)?;
            let next = walk.prototype.hear("说给：", Duration::from_secs(2))?;
            walk.tap(VK_TAB)?;
            walk.tap(VK_TAB)?;
            walk.tap(VK_TAB)?;
            if next != "所有人" {
                return Err(format!("上次说给开源社区，按 Tab 该换成所有人，却是{next}"));
            }
            thread::sleep(Duration::from_millis(300));
            walk.tap(VK_RETURN)?;
            thread::sleep(Duration::from_millis(300));
            // 不等改写了，用原来的。
            walk.tap(VK_RETURN)
        })?;
        walk.write_from(
            "跟投资人说，这个月现金流转正了",
            "开头交代了说给谁，就写给那个人，也记住了",
            FINAL,
            |walk| {
                let met = walk.prototype.heard("认得了：", Duration::from_secs(5))?;
                if met != "投资人" {
                    return Err(format!("该认出投资人，却是{met}"));
                }
                thread::sleep(Duration::from_millis(3200));
                shot(walk, "met")?;
                walk.tap(VK_RETURN)
            },
        )?;
    }
    if wants("read") {
        walk.read(shot)?;
    }
    if wants("screens") {
        // 挪到右边那块屏上再来一次。
        walk.place(3840 + 200, 200)?;
        walk.reset(SOURCE)?;
        let took = walk.summon()?;
        thread::sleep(Duration::from_millis(400));
        shot(&walk, "second-screen")?;
        walk.tap(VK_ESCAPE)?;
        walk.say(true, &format!("第二块屏上露面用了 {} 毫秒，位置看截图", took.as_millis()));
    }
    println!("期间真人按键 {} 次，别的程序模拟 {} 次", stage::touches().0, stage::touches().1);
    Ok(walk.good)
}
