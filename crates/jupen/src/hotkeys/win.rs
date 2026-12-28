//! Windows 上的全局快捷键。用的是系统公开的 `RegisterHotKey`，不装键盘钩子：别的按键我们看不到，也不想看到。

use std::cell::RefCell;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Instant;

use rune::AppHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
    VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GetMessageW, KillTimer, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, WINEVENT_OUTOFCONTEXT,
    WM_APP, WM_HOTKEY, WM_TIMER,
};

use super::{HOLD, Heard, Hold};
use crate::combo::Combo;
use crate::settings::Settings;
use crate::slip::Press;

pub struct Hotkeys(u32);

const SUMMON: i32 = 1;
const ENTER: i32 = 2;
const ESCAPE: i32 = 3;
const TAB: i32 = 4;
const REFINE: i32 = 5;
const KEEP: i32 = 6;
/// 数字键 1 的编号，后面依次加一。
const DIGIT: i32 = 10;
/// 和上面几样一起塞进一个数里传给快捷键线程。
const OFFER: usize = 16;
const LIVE: usize = 32;
/// 隔多久看一次松开了没有。只在快捷键按着时看，平时不看。
const GLANCE: u32 = 15;
const CHANGE: u32 = WM_APP + 1;
const PAUSE: u32 = WM_APP + 2;
const BIND: u32 = WM_APP + 3;

thread_local! {
    static LISTENER: RefCell<Option<Box<dyn Fn(Heard)>>> = const { RefCell::new(None) };
}

fn tell(heard: Heard) {
    LISTENER.with_borrow(|listener| {
        if let Some(listener) = listener {
            listener(heard);
        }
    });
}

impl Hotkeys {
    /// 登记快捷键，成没成都用 `Heard::Bound` 说。`spare` 时占不到就退到 Alt J，这样自动测试不用关掉正在用的朱批。
    pub fn start(_: &AppHandle<Settings>, combo: Combo, spare: bool, listener: impl Fn(Heard) + Send + 'static) -> Self {
        let (ready, started) = mpsc::channel();
        thread::spawn(move || {
            LISTENER.set(Some(Box::new(listener)));
            run(combo, spare, &ready);
        });
        Self(started.recv().unwrap_or_default())
    }

    /// 换一个快捷键。占不到就还用原来的。
    pub fn bind(&self, combo: Combo) {
        let _ = unsafe { PostThreadMessageW(self.0, BIND, WPARAM(combo.pack()), LPARAM(0)) };
    }

    /// 暂停时连打开纸条的快捷键也让出来。
    pub fn pause(&self, paused: bool) {
        let _ = unsafe { PostThreadMessageW(self.0, PAUSE, WPARAM(paused.into()), LPARAM(0)) };
    }

    pub fn hold(&self, hold: Hold) {
        let keys = match hold {
            Hold::Nothing => 0,
            Hold::Escape => 1,
            Hold::Live => LIVE,
            Hold::Slip { guesses, offer } => 2 + guesses.min(9) + if offer { OFFER } else { 0 },
        };
        let _ = unsafe { PostThreadMessageW(self.0, CHANGE, WPARAM(keys), LPARAM(0)) };
    }
}

fn run(mut combo: Combo, spare: bool, ready: &Sender<u32>) {
    let mut message = MSG::default();
    unsafe {
        // 先建好消息队列，别人才能给这个线程发消息。
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(moved), 0, 0, WINEVENT_OUTOFCONTEXT);
        let _ = ready.send(GetCurrentThreadId());
    }
    let mut free = summon_with(combo);
    if spare {
        if !free {
            combo.key = b'J'.into();
            free = summon_with(combo);
        }
        println!("快捷键 {}", combo.key);
    }
    let mut bound = free.then_some(combo);
    let mut paused = false;
    tell(Heard::Bound { wanted: combo, got: bound });
    let mut held = Vec::new();
    // 快捷键从什么时候按到现在，算不算说话了。
    let mut pressing: Option<(Instant, bool)> = None;
    let mut timer = 0;
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        match message.message {
            CHANGE => change(&mut held, message.wParam.0),
            PAUSE if paused != (message.wParam.0 != 0) => {
                paused = !paused;
                if paused {
                    let_go();
                } else if let Some(combo) = bound
                    && !summon_with(combo)
                {
                    // 让出来的时候被别的软件拿走了。
                    bound = None;
                    tell(Heard::Bound { wanted: combo, got: None });
                }
            }
            BIND => {
                let wanted = Combo::unpack(message.wParam.0);
                let_go();
                bound = if summon_with(wanted) { Some(wanted) } else { bound.filter(|old| summon_with(*old)) };
                if paused {
                    let_go();
                }
                tell(Heard::Bound { wanted, got: bound });
            }
            WM_HOTKEY => match message.wParam.0 as i32 {
                // 按住时键盘会不停地重复。下面那个占位键会让系统的“不重复”失效，所以自己挡掉。
                SUMMON if pressing.is_some() => {}
                SUMMON => {
                    // 趁 Alt 还按着，马上告诉前面的软件这不是要打开菜单。
                    platform::keys::keep_menu_closed();
                    tell(Heard::Summon);
                    pressing = Some((Instant::now(), false));
                    if timer == 0 {
                        timer = unsafe { SetTimer(None, 0, GLANCE, None) };
                    }
                }
                ENTER => tell(Heard::Press(Press::Enter)),
                ESCAPE => tell(Heard::Press(Press::Escape)),
                TAB => tell(Heard::Press(Press::Reader)),
                REFINE => tell(Heard::Press(Press::Refine)),
                KEEP => tell(Heard::Press(Press::Keep)),
                digit => tell(Heard::Press(Press::Guess((digit - DIGIT) as usize))),
            },
            WM_TIMER => {
                let still = bound.is_some_and(|combo| down(combo.key));
                if let Some((since, talking)) = &mut pressing {
                    if still && !*talking && since.elapsed() >= HOLD {
                        *talking = true;
                        tell(Heard::Held);
                    } else if !still {
                        tell(if *talking { Heard::Released } else { Heard::Tapped });
                    }
                }
                if !still {
                    pressing = None;
                    let _ = unsafe { KillTimer(None, timer) };
                    timer = 0;
                }
            }
            _ => {}
        }
    }
}

fn summon_with(combo: Combo) -> bool {
    let mut modifiers = HOT_KEY_MODIFIERS(0);
    for (on, modifier) in [(combo.ctrl, MOD_CONTROL), (combo.alt, MOD_ALT), (combo.shift, MOD_SHIFT)] {
        if on {
            modifiers |= modifier;
        }
    }
    register(SUMMON, modifiers, combo.key).is_ok()
}

fn let_go() {
    let _ = unsafe { UnregisterHotKey(None, SUMMON) };
}

/// 先松 Alt 也不算松手，字母键松开才算。
fn down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

fn change(held: &mut Vec<i32>, keys: usize) {
    let plain = HOT_KEY_MODIFIERS(0);
    let mut wanted = Vec::new();
    if keys & OFFER != 0 {
        wanted.push((KEEP, plain, b'0'.into()));
    }
    if keys == LIVE {
        wanted.push((TAB, plain, VK_TAB.0));
    }
    let keys = if keys == LIVE { 1 } else { keys % OFFER };
    if keys > 0 {
        wanted.push((ESCAPE, plain, VK_ESCAPE.0));
    }
    if keys > 1 {
        wanted.extend([(ENTER, plain, VK_RETURN.0), (REFINE, MOD_SHIFT, VK_RETURN.0), (TAB, plain, VK_TAB.0)]);
        wanted.extend((1..keys - 1).map(|n| (DIGIT + n as i32 - 1, plain, b'0' as u16 + n as u16)));
    }
    held.retain(|id| {
        let keep = wanted.iter().any(|(other, ..)| other == id);
        if !keep {
            let _ = unsafe { UnregisterHotKey(None, *id) };
        }
        keep
    });
    for (id, modifiers, key) in wanted {
        // 占不到就算了，墨条上还有按钮可以点。
        if !held.contains(&id) && register(id, modifiers, key).is_ok() {
            held.push(id);
        }
    }
}

fn register(id: i32, modifiers: HOT_KEY_MODIFIERS, key: u16) -> windows::core::Result<()> {
    unsafe { RegisterHotKey(None, id, modifiers | MOD_NOREPEAT, u32::from(key)) }
}

extern "system" fn moved(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    tell(Heard::Moved);
}
