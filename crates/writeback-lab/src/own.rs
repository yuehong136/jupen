//! 自带的几个窗口，专门制造意外：卡顿、只读、密码、窗口关掉、剪贴板被抢。

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use platform::clipboard::{self, Fate};
use platform::place::{self, Area, Place};
use platform::target::Target;
use platform::{How, Outcome, Reading, Why, keys, write_back};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VIRTUAL_KEY, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateMenu, CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, ES_PASSWORD,
    ES_READONLY, GW_CHILD, GWLP_USERDATA, GetMessageW, GetWindow, GetWindowLongPtrW, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, SW_SHOWNA, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, WINDOW_STYLE, WM_APP, WM_CHAR, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_DESTROY, WM_GETTEXT, WM_GETTEXTLENGTH, WM_KEYDOWN,
    WM_SETFOCUS, WM_SETTEXT, WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, w};

use super::{Trial, Tried, spot, stage};

const EM_GETSEL: u32 = 0xB0;
const EM_SETSEL: u32 = 0xB1;
const EM_POSFROMCHAR: u32 = 0xD6;
const EM_REPLACESEL: u32 = 0xC2;
/// 让 `hog` 窗口占住剪贴板，wParam 是毫秒数。
const HOLD_CLIPBOARD: u32 = WM_APP + 1;

// ---------------------------------------------------------------- 被测窗口（子进程）

extern "system" fn frame(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_SETFOCUS => {
                if let Ok(child) = GetWindow(window, GW_CHILD) {
                    let _ = SetFocus(Some(child));
                }
                LRESULT(0)
            }
            // 剪贴板管理器：一变化就去读。
            WM_CLIPBOARDUPDATE => {
                if OpenClipboard(Some(window)).is_ok() {
                    let _ = GetClipboardData(13);
                    let _ = CloseClipboard();
                }
                LRESULT(0)
            }
            HOLD_CLIPBOARD => {
                if OpenClipboard(Some(window)).is_ok() {
                    thread::sleep(Duration::from_millis(w.0 as u64));
                    let _ = CloseClipboard();
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

/// 自己画字的软件：焦点在这个窗口上，界面自动化看不到里面的字。真正干活的是藏在里面的输入框。
extern "system" fn mute(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    const EDIT_MESSAGES: std::ops::RangeInclusive<u32> = 0xB0..=0xD9;
    let pass = matches!(message, WM_KEYDOWN | WM_CHAR | WM_GETTEXT | WM_GETTEXTLENGTH | WM_SETTEXT) || EDIT_MESSAGES.contains(&message);
    unsafe {
        match GetWindow(window, GW_CHILD) {
            Ok(edit) if pass => SendMessageW(edit, message, Some(w), Some(l)),
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

pub fn window(kind: &str) -> Result<bool, String> {
    let (kind, number) = kind.split_once(':').unwrap_or((kind, "0"));
    let hang: u64 = number.parse().unwrap_or(0);
    let class = match kind {
        "rich" => {
            unsafe { LoadLibraryW(w!("Msftedit.dll")) }.map_err(|e| e.to_string())?;
            w!("RICHEDIT50W")
        }
        "mute" => w!("JupenMute"),
        _ => w!("EDIT"),
    };
    let style = match kind {
        "password" => ES_PASSWORD,
        "readonly" => ES_MULTILINE | ES_READONLY,
        // 不自动滚动的多行输入框，粘贴以后 Windows 自己就撤不回原文。真软件都开着它。
        _ => ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL,
    };
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(frame),
            hInstance: module.into(),
            lpszClassName: w!("JupenLab"),
            ..Default::default()
        });
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(mute),
            hInstance: module.into(),
            lpszClassName: w!("JupenMute"),
            ..Default::default()
        });
        let menu = CreateMenu().map_err(|e| e.to_string())?;
        for name in ["文件(&F)", "编辑(&E)"] {
            let _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(name));
        }
        let make = |class, title: &str, style, parent: Option<HWND>, menu, w, h| {
            CreateWindowExW(
                Default::default(),
                class,
                &HSTRING::from(title),
                style,
                if parent.is_none() { 200 } else { 0 },
                if parent.is_none() { 200 } else { 0 },
                w,
                h,
                parent,
                menu,
                Some(module.into()),
                None,
            )
            .map_err(|e| e.to_string())
        };
        let title = format!("朱批写回测试：{kind}");
        let top = make(w!("JupenLab"), &title, WS_OVERLAPPEDWINDOW, None, Some(menu), 640, 300)?;
        let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32);
        let edit = make(class, "", style, Some(top), None, 620, 220)?;
        if kind == "chat" {
            // 像聊天窗口：对话在上，输入框在下。还有一个密码框和一行藏起来的，都不该被看见。
            let _ = SetWindowPos(edit, None, 0, 150, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
            let seen = WS_CHILD | WS_VISIBLE;
            let password = WINDOW_STYLE(ES_PASSWORD as u32);
            for (at, (class, text, style)) in [
                (w!("STATIC"), CHAT[0], seen),
                (w!("STATIC"), CHAT[1], seen),
                (w!("EDIT"), "hunter2", seen | password),
                (w!("STATIC"), "藏起来的一行", WS_CHILD),
            ]
            .into_iter()
            .enumerate()
            {
                let line = make(class, text, style, Some(top), None, 600, 24)?;
                let _ = SetWindowPos(line, None, 10, 10 + 32 * at as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
            }
        }
        if kind == "mute" {
            make(w!("EDIT"), "", style, Some(edit), None, 620, 220)?;
        }
        if kind == "greedy" {
            AddClipboardFormatListener(top).map_err(|e| e.to_string())?;
        }
        // 测试程序没了，这个窗口也跟着关。
        thread::spawn(|| {
            let _ = std::io::stdin().read_line(&mut String::new());
            std::process::exit(0);
        });
        // 别一出来就抢键盘。
        let _ = ShowWindow(top, SW_SHOWNA);
        println!("{}", top.0 as isize);
        let _ = std::io::stdout().flush();

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if hang > 0
                && message.message == WM_KEYDOWN
                && message.wParam.0 == usize::from(VK_CONTROL.0)
                && GetWindowLongPtrW(top, GWLP_USERDATA) == 0
            {
                // 收到第一个按键就卡住一会儿，像正忙着的大软件。
                SetWindowLongPtrW(top, GWLP_USERDATA, 1);
                thread::sleep(Duration::from_millis(hang));
            }
            // Ctrl V 到输入框里是这个字符。只读剪贴板，不贴；`swallow` 还把选中的删掉，
            // `swallow-once` 只有第一次这样，`late` 过一会儿才把读到的填进去。
            let odd = matches!(kind, "ignore" | "swallow" | "late") || kind == "swallow-once" && GetWindowLongPtrW(top, GWLP_USERDATA) == 0;
            if odd && message.message == WM_CHAR && message.wParam.0 == 0x16 {
                SetWindowLongPtrW(top, GWLP_USERDATA, 1);
                let read = clipboard::text().unwrap_or_default();
                if kind != "ignore" {
                    SendMessageW(message.hwnd, EM_REPLACESEL, None, Some(LPARAM(w!("").0 as isize)));
                }
                if kind == "late" {
                    let edit = message.hwnd.0 as isize;
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(800));
                        let read = HSTRING::from(read);
                        SendMessageW(HWND(edit as *mut _), EM_REPLACESEL, None, Some(LPARAM(read.as_ptr() as isize)));
                    });
                }
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(true)
}

// ---------------------------------------------------------------- 控制被测窗口

/// `chat` 窗口里别人说的话。
pub const CHAT: [&str; 2] = ["Tom 10:32", "Did the three signed contracts go out?"];

pub struct Lab {
    process: Child,
    pub top: HWND,
    edit: HWND,
}

impl Lab {
    pub fn open(kind: &str) -> Result<Self, String> {
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut process = Command::new(own)
            .args(["window", "--kind", kind])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut line = String::new();
        BufReader::new(process.stdout.take().unwrap()).read_line(&mut line).map_err(|e| e.to_string())?;
        let top = HWND(line.trim().parse::<isize>().map_err(|e| e.to_string())? as *mut _);
        let edit = unsafe { GetWindow(top, GW_CHILD) }.map_err(|e| e.to_string())?;
        Ok(Self { process, top, edit })
    }

    /// 写入文字并选中其中一段。
    pub fn set(&self, text: &str, chosen: &str) {
        let before = text.find(chosen).unwrap_or(0);
        let from = text[..before].encode_utf16().count();
        let to = from + chosen.encode_utf16().count();
        let text = HSTRING::from(text);
        unsafe {
            SendMessageW(self.edit, WM_SETTEXT, None, Some(LPARAM(text.as_ptr() as isize)));
        }
        self.select(from, to);
    }

    /// 取消选中，光标放到第几个字前面。
    pub fn caret(&self, at: usize) {
        self.select(at, at);
    }

    /// 像用户那样，把写好的 `old` 改成 `new`。
    pub fn amend(&self, old: &str, new: &str) {
        let text = self.text().replace('\n', "\r\n");
        if let Some(at) = text.find(old) {
            let from = text[..at].encode_utf16().count();
            self.select(from, from + old.encode_utf16().count());
            let new = HSTRING::from(new);
            unsafe { SendMessageW(self.edit, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(new.as_ptr() as isize))) };
        }
    }

    fn select(&self, from: usize, to: usize) {
        unsafe { SendMessageW(self.edit, EM_SETSEL, Some(WPARAM(from)), Some(LPARAM(to as isize))) };
    }

    fn selection(&self) -> (usize, usize) {
        let packed = unsafe { SendMessageW(self.edit, EM_GETSEL, None, None) }.0 as usize;
        (packed & 0xFFFF, packed >> 16 & 0xFFFF)
    }

    /// 第几个字的左上角在屏幕哪里，由输入框自己算。只能用于传统输入框。
    fn spot(&self, index: usize) -> POINT {
        let packed = unsafe { SendMessageW(self.edit, EM_POSFROMCHAR, Some(WPARAM(index)), None) }.0;
        let mut point = POINT { x: i32::from(packed as i16), y: i32::from((packed >> 16) as i16) };
        let _ = unsafe { ClientToScreen(self.edit, &mut point) };
        point
    }

    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// 输入框跟着窗口变大。
    pub fn fill(&self) {
        // `mute` 里面还套着一层。系统的输入框装不下时会拒收，还把选中的删掉，所以都要放大。
        for edit in [Ok(self.edit), unsafe { GetWindow(self.edit, GW_CHILD) }].into_iter().flatten() {
            let _ = unsafe { SetWindowPos(edit, None, 0, 0, 1660, 1000, SWP_NOZORDER | SWP_NOMOVE) };
        }
    }

    pub fn text(&self) -> String {
        unsafe {
            let length = SendMessageW(self.edit, WM_GETTEXTLENGTH, None, None).0 as usize;
            let mut buffer = vec![0u16; length + 1];
            let read = SendMessageW(self.edit, WM_GETTEXT, Some(WPARAM(buffer.len())), Some(LPARAM(buffer.as_mut_ptr() as isize)));
            String::from_utf16_lossy(&buffer[..read.0 as usize]).replace("\r\n", "\n").replace('\r', "\n")
        }
    }

    fn close(&self) {
        let _ = unsafe { PostMessageW(Some(self.top), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }

    fn trial<'a>(&self, english: &'a str) -> Trial<'a> {
        Trial { window: self.top, english, reading: Reading::Auto, seed: "text", panel: false, hotkey: false, cancel: false, between: None }
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.close();
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(1) {
            if matches!(self.process.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // 这是我们自己开的子进程。
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

// ---------------------------------------------------------------- 各种情况

const CHINESE: &str = "你好，这个需求下周上线，麻烦你看一下。谢谢！";
const CHOSEN: &str = "这个需求下周上线，麻烦你看一下";
const ENGLISH: &str = "This ships next week. Could you take a look?";
const EXPECTED: &str = "你好，This ships next week. Could you take a look?。谢谢！";

type Check = Result<(), String>;

fn same<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Check {
    if got == want { Ok(()) } else { Err(format!("{what}：应为 {want:?}，实际 {got:?}")) }
}

fn outcome(tried: &Tried) -> &Outcome {
    &tried.report.as_ref().expect("这次应该写回").outcome
}

fn replaced(lab: &Lab, tried: &Tried) -> Check {
    same("选中的原文", tried.selected.as_ref().map(|(t, _)| t.as_str()), Some(CHOSEN))?;
    same("结果", outcome(tried), &Outcome::Replaced)?;
    same("输入框", lab.text().as_str(), EXPECTED)?;
    same("剪贴板复原", tried.same_clipboard, true)?;
    same("焦点在原处", tried.back, true)
}

fn only_copied(lab: &Lab, tried: &Tried, why: Why) -> Check {
    same("结果", outcome(tried), &Outcome::Copied(why))?;
    same("原文没动", lab.text().as_str(), CHINESE)?;
    same("英文在剪贴板上", tried.clipboard_text.as_deref(), Some(ENGLISH))
}

/// `part` 形如 `1/3`：只跑三份里的第一份。
pub fn all(only: Option<&str>, part: Option<&str>) -> Result<bool, String> {
    type Case = (&'static str, fn() -> Check);
    let cases: &[Case] = &[
        ("普通输入框，直接读选中文字", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let tried = lab.trial(ENGLISH).run()?;
            same("取词方式", tried.selected.as_ref().map(|s| s.1), Some(How::Asked))?;
            replaced(&lab, &tried)
        }),
        ("富文本框", || {
            let lab = Lab::open("rich")?;
            lab.set(CHINESE, CHOSEN);
            replaced(&lab, &lab.trial(ENGLISH).run()?)
        }),
        ("只能靠模拟复制取词", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let tried = Trial { reading: Reading::CopyOnly, ..lab.trial(ENGLISH) }.run()?;
            same("取词方式", tried.selected.as_ref().map(|s| s.1), Some(How::Copied))?;
            replaced(&lab, &tried)
        }),
        ("真按 Alt E，中间弹出面板抢走键盘", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            replaced(&lab, &Trial { hotkey: true, panel: true, ..lab.trial(ENGLISH) }.run()?)
        }),
        ("真按 Alt E，模拟复制取词", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            replaced(&lab, &Trial { hotkey: true, panel: true, reading: Reading::CopyOnly, ..lab.trial(ENGLISH) }.run()?)
        }),
        ("打开面板又关掉，焦点和选区不变", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let before = lab.selection();
            let tried = Trial { cancel: true, hotkey: true, ..lab.trial(ENGLISH) }.run()?;
            same("选区", lab.selection(), before)?;
            same("焦点在原处", tried.back, true)?;
            same("剪贴板复原", tried.same_clipboard, true)?;
            same("原文没动", lab.text().as_str(), CHINESE)
        }),
        ("多行英文", || {
            let lab = Lab::open("edit")?;
            let chinese = "第一行\r\n第二行";
            lab.set(chinese, chinese);
            let tried = lab.trial("Line one\n\nLine two\n- item").run()?;
            same("结果", outcome(&tried), &Outcome::Replaced)?;
            same("输入框", lab.text().as_str(), "Line one\n\nLine two\n- item")
        }),
        ("原文只有一行，英文也写成一行", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            replaced(&lab, &lab.trial("This ships next week.\nCould you take a look?").run()?)
        }),
        ("软件不让看输入框里的字", || {
            let lab = Lab::open("mute")?;
            lab.set(CHINESE, CHOSEN);
            let tried = lab.trial(ENGLISH).run()?;
            same("取词方式", tried.selected.as_ref().map(|s| s.1), Some(How::Copied))?;
            same("没有冒充成功", outcome(&tried), &Outcome::Pasted)?;
            same("输入框", lab.text().as_str(), EXPECTED)?;
            same("英文先留着", tried.clipboard_text.as_deref(), Some(ENGLISH))?;
            same("之后剪贴板复原", tried.same_clipboard, true)
        }),
        ("软件读了却什么都没贴", || {
            let lab = Lab::open("ignore")?;
            lab.set(CHINESE, CHOSEN);
            only_copied(&lab, &lab.trial(ENGLISH).run()?, Why::NotWritten)
        }),
        ("软件删了原文却没贴上，全文里还本来就有同一句", || {
            let lab = Lab::open("swallow")?;
            lab.set(&format!("{CHINESE}{ENGLISH}"), CHOSEN);
            let tried = lab.trial(ENGLISH).run()?;
            same("结果", outcome(&tried), &Outcome::Copied(Why::NotWritten))?;
            same("自动补过一次", tried.report.as_ref().unwrap().again, true)?;
            same("英文在剪贴板上", tried.clipboard_text.as_deref(), Some(ENGLISH))
        }),
        ("第一次只删了原文，自动补贴", || {
            let lab = Lab::open("swallow-once")?;
            lab.set(&format!("{CHINESE}{ENGLISH}"), CHOSEN);
            let tried = lab.trial(ENGLISH).run()?;
            same("结果", outcome(&tried), &Outcome::Replaced)?;
            same("自动补过一次", tried.report.as_ref().unwrap().again, true)?;
            same("输入框", lab.text(), format!("{EXPECTED}{ENGLISH}"))?;
            same("剪贴板复原", tried.same_clipboard, true)
        }),
        ("先删原文，过 0.8 秒才填英文，不能贴重", || {
            let lab = Lab::open("late")?;
            lab.set(CHINESE, CHOSEN);
            let tried = lab.trial(ENGLISH).run()?;
            replaced(&lab, &tried)?;
            same("没有多贴", tried.report.as_ref().unwrap().again, false)?;
            thread::sleep(Duration::from_millis(500));
            same("之后也没有多贴", lab.text().as_str(), EXPECTED)
        }),
        ("软件卡住，复制晚到", || {
            let lab = Lab::open("slow:900")?;
            lab.set(CHINESE, CHOSEN);
            stage::seed("text")?.restore()?;
            stage::bring_to_front(lab.top)?;
            let captured = platform::capture(Reading::CopyOnly, Duration::from_secs(2)).ok_or("前面没有窗口")?;
            same("没读到，也没当成没选中", (captured.selected.is_none(), captured.unclear), (true, true))?;
            thread::sleep(Duration::from_millis(1200));
            same("晚到的复制没冲掉剪贴板", clipboard::text().as_deref(), Some(stage::OLD))?;
            let report = write_back(&captured, ENGLISH);
            same("结果", &report.outcome, &Outcome::Copied(Why::Unclear))?;
            same("原文没动", lab.text().as_str(), CHINESE)
        }),
        ("剪贴板里有存不下来的附件", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let tried = Trial { seed: "attachment", ..lab.trial(ENGLISH) }.run()?;
            same("没有写", matches!(outcome(&tried), Outcome::Failed(_)), true)?;
            same("原文没动", lab.text().as_str(), CHINESE)?;
            same("附件还在", tried.same_clipboard, true)
        }),
        ("没选中文字，插到光标处", || {
            let lab = Lab::open("edit")?;
            lab.set("甲乙", "甲乙");
            lab.select(1, 1);
            let tried = lab.trial("X").run()?;
            same("选中", tried.selected.is_none(), true)?;
            same("结果", outcome(&tried), &Outcome::Inserted)?;
            same("输入框", lab.text().as_str(), "甲X乙")
        }),
        ("撤销一次能找回原文", || {
            let lab = Lab::open("rich")?;
            lab.set(CHINESE, CHOSEN);
            replaced(&lab, &lab.trial(ENGLISH).run()?)?;
            stage::bring_to_front(lab.top)?;
            stage::control('Z', false);
            thread::sleep(Duration::from_millis(200));
            same("输入框", lab.text().as_str(), CHINESE)
        }),
        ("老式输入框里用输入法写的字，撤销一次能找回", || {
            let lab = Lab::open("edit")?;
            lab.set("\r\n\r\n\r\n\r\n", "");
            stage::bring_to_front(lab.top)?;
            for key in "\u{28}\u{28}MINGTIAN WOMEN KAIHUI ".encode_utf16() {
                keys::send(&[keys::event(VIRTUAL_KEY(key), false), keys::event(VIRTUAL_KEY(key), true)]);
                thread::sleep(Duration::from_millis(if key == 0x20 { 200 } else { 40 }));
            }
            thread::sleep(Duration::from_millis(400));
            let written = lab.text();
            lab.select(4, 4 + written.trim().encode_utf16().count());
            same("结果", outcome(&lab.trial(ENGLISH).run()?), &Outcome::Replaced)?;
            same("换掉了", lab.text(), written.replace(written.trim(), ENGLISH))?;
            stage::bring_to_front(lab.top)?;
            stage::control('Z', false);
            thread::sleep(Duration::from_millis(300));
            same("撤销", lab.text(), written)
        }),
        ("剪贴板原来有带格式的文字", || seeded("html")),
        ("剪贴板原来有图片", || seeded("image")),
        ("剪贴板原来有文件", || seeded("files")),
        ("剪贴板原来是空的", || seeded("empty")),
        ("软件卡住 1.2 秒才处理粘贴", || {
            let lab = Lab::open("slow:1200")?;
            lab.set(CHINESE, CHOSEN);
            let tried = lab.trial(ENGLISH).run()?;
            replaced(&lab, &tried)?;
            let read = tried.report.unwrap().read_after.unwrap();
            same("确实等了", read > Duration::from_secs(1), true)
        }),
        ("对照：固定等 0.5 秒就还原，会贴出旧内容", || {
            let lab = Lab::open("slow:1200")?;
            lab.set(CHINESE, CHOSEN);
            stage::seed("text")?.restore()?;
            stage::bring_to_front(lab.top)?;
            clipboard::copy(ENGLISH)?;
            keys::paste();
            thread::sleep(Duration::from_millis(500));
            stage::seed("text")?.restore()?;
            thread::sleep(Duration::from_millis(1200));
            let text = lab.text();
            same("贴出了旧内容", text.contains(stage::OLD), true)
        }),
        ("软件卡住 3.5 秒，超过我们的耐心", || {
            let lab = Lab::open("slow:3500")?;
            lab.set(CHINESE, CHOSEN);
            // 软件醒来时才会真的粘贴，所以要自己看着剪贴板，等它粘贴完再恢复。
            stage::seed("text")?.restore()?;
            stage::bring_to_front(lab.top)?;
            let captured = platform::capture(Reading::Auto, Duration::from_secs(2)).ok_or("前面没有窗口")?;
            let report = write_back(&captured, ENGLISH);
            thread::sleep(Duration::from_millis(2200));
            let text = lab.text();
            same("结果", &report.outcome, &Outcome::Copied(Why::NotRead))?;
            same("晚到的粘贴也是英文", text.as_str(), EXPECTED)
        }),
        ("只读的文字", || {
            let lab = Lab::open("readonly")?;
            lab.set(CHINESE, CHOSEN);
            only_copied(&lab, &lab.trial(ENGLISH).run()?, Why::NotRead)
        }),
        ("密码框，不读也不写", || {
            let lab = Lab::open("password")?;
            lab.set("secret", "secret");
            let tried = lab.trial(ENGLISH).run()?;
            same("没读内容", tried.selected.is_none(), true)?;
            same("结果", outcome(&tried), &Outcome::Copied(Why::Password))?;
            // Windows 不让别的程序读密码框，只能全选后数长度。
            lab.select(0, usize::MAX);
            same("密码长度没变", lab.selection(), (0, 6))
        }),
        ("等待时用户换了选区", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let tried = Trial { between: Some(&|| lab.select(0, 2)), ..lab.trial(ENGLISH) }.run()?;
            only_copied(&lab, &tried, Why::SelectionChanged)
        }),
        ("等待时原窗口关掉了", || {
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let close = || {
                lab.close();
                thread::sleep(Duration::from_millis(300));
            };
            let tried = Trial { between: Some(&close), ..lab.trial(ENGLISH) }.run()?;
            same("结果", outcome(&tried), &Outcome::Copied(Why::TargetGone))?;
            same("英文在剪贴板上", tried.clipboard_text.as_deref(), Some(ENGLISH))
        }),
        ("有剪贴板管理器抢着读", || {
            let greedy = Lab::open("greedy")?;
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let tried = lab.trial(ENGLISH).run()?;
            replaced(&lab, &tried)?;
            let report = tried.report.unwrap();
            println!("      拒绝了 {:?}，给了 {:?}", report.refused, report.served);
            same("管理器拿到了", report.served.contains(&greedy.pid()), false)
        }),
        ("剪贴板一直被别的程序占着", || {
            let hog = Lab::open("hog")?;
            let lab = Lab::open("edit")?;
            lab.set(CHINESE, CHOSEN);
            let hold = || {
                let _ = unsafe { PostMessageW(Some(hog.top), HOLD_CLIPBOARD, WPARAM(2500), LPARAM(0)) };
                thread::sleep(Duration::from_millis(100));
            };
            let captured_text = {
                stage::bring_to_front(lab.top)?;
                let captured = platform::capture(Reading::Auto, Duration::from_secs(2)).ok_or("前面没有窗口")?;
                hold();
                let report = write_back(&captured, ENGLISH);
                thread::sleep(Duration::from_millis(2500));
                same("如实报告失败", matches!(report.outcome, Outcome::Failed(_)), true)?;
                lab.text()
            };
            same("原文没动", captured_text.as_str(), CHINESE)
        }),
        ("等待时用户又复制了新内容", || {
            let lab = Lab::open("slow:1500")?;
            lab.set(CHINESE, CHOSEN);
            stage::bring_to_front(lab.top)?;
            let captured = platform::capture(Reading::Auto, Duration::from_secs(2)).ok_or("前面没有窗口")?;
            let user = thread::spawn(|| {
                thread::sleep(Duration::from_millis(700));
                clipboard::copy("用户刚复制的")
            });
            let report = write_back(&captured, ENGLISH);
            let _ = user.join();
            let now = clipboard::text();
            thread::sleep(Duration::from_millis(1000));
            same("剪贴板", report.clipboard, Some(Fate::LeftAlone))?;
            same("用户的内容还在", now.as_deref(), Some("用户刚复制的"))
        }),
    ];

    let mut failed = 0;
    let mut ran = 0;
    let (part, parts) = part
        .and_then(|part| part.split_once('/'))
        .and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)))
        .unwrap_or((1, 1));
    for (index, (name, case)) in cases.iter().enumerate() {
        if only.is_some_and(|only| !name.contains(only)) || index * parts / cases.len() + 1 != part {
            continue;
        }
        ran += 1;
        stage::progress();
        let before = stage::touches();
        let result = case();
        // 有人动了键盘鼠标，马上让开，后面的都不测了。别的程序模拟的也算：用户可能正在远程控制这台电脑。
        if stage::touches() != before {
            return Err(format!("有人在用电脑，停在“{name}”"));
        }
        match result {
            Ok(()) => println!("通过  {name}"),
            Err(e) => {
                failed += 1;
                println!("失败  {name}\n      {e}");
            }
        }
    }
    println!("\n{ran} 项，失败 {failed} 项");
    Ok(failed == 0 && ran > 0)
}

/// 报告的文字位置，和输入框自己算的比。只有传统输入框能跨进程问，富文本框截图给人看。
pub fn places(shots: Option<&str>) -> Result<bool, String> {
    // (输入框, 全文, 选中的字)；没选字时应该退到光标。
    let cases = [
        ("一行", "edit", CHINESE.to_owned(), CHOSEN),
        ("跨两行", "edit", format!("{CHINESE}\r\n{CHINESE}"), "谢谢！\r\n你好"),
        ("自动换行", "edit", CHINESE.repeat(4), &CHINESE.repeat(3)[..]),
        ("没选字", "edit", CHINESE.to_owned(), ""),
        ("富文本", "rich", CHINESE.to_owned(), CHOSEN),
    ]
    .map(|(name, kind, text, chosen)| (name, kind, text, chosen.to_owned()));
    let mut good = true;
    for (index, (name, kind, text, chosen)) in cases.into_iter().enumerate() {
        let lab = Lab::open(kind)?;
        lab.set(&text, &chosen);
        stage::bring_to_front(lab.top)?;
        let began = Instant::now();
        let place = place::find(&Target::of(lab.top), !chosen.is_empty());
        let took = began.elapsed().as_millis();
        if let Some(folder) = shots {
            spot::ask(lab.top, !chosen.is_empty(), Some(&format!("{folder}/own-{index}.bmp")))?;
        }
        let (from, to) = lab.selection();
        let verdict = match &place {
            Place::Text(lines) if kind == "edit" && from < to => {
                // 每行开头、最后一行结尾，都和输入框自己算的比。
                let (first, last) = (lab.spot(from), lab.spot(to - 1));
                let end = lab.spot(to);
                let Area { left, top, .. } = lines[0];
                let bottom = lines[lines.len() - 1];
                let mut off = vec![left - first.x, top - first.y, bottom.top - last.y];
                if end.y == last.y {
                    off.push(bottom.right - end.x);
                }
                (off.iter().all(|n| n.abs() <= 2), format!("误差 {off:?}"))
            }
            Place::Caret(caret) if from == to => {
                // 输入框不肯说末尾之后的位置，这里的光标在开头。
                let spot = lab.spot(from);
                let off = [caret.left - spot.x, caret.top - spot.y];
                (off.iter().all(|n| n.abs() <= 2), format!("误差 {off:?}"))
            }
            Place::Text(_) if kind == "rich" => (true, "看截图".into()),
            _ => (false, "没拿到该有的位置".into()),
        };
        good &= verdict.0;
        println!("{}  {name}：{}，{took} 毫秒，{place:?}", if verdict.0 { "通过" } else { "失败" }, verdict.1);
    }
    Ok(good)
}

fn seeded(kind: &str) -> Check {
    let lab = Lab::open("edit")?;
    lab.set(CHINESE, CHOSEN);
    for reading in [Reading::Auto, Reading::CopyOnly] {
        lab.set(CHINESE, CHOSEN);
        replaced(&lab, &Trial { seed: kind, reading, ..lab.trial(ENGLISH) }.run()?)?;
    }
    Ok(())
}
