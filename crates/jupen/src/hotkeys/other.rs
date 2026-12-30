//! macOS 和 Linux 上的全局快捷键，用 Rune 登记。
//!
//! 单开一个线程管着：登记要等界面线程答应，所以不能在界面线程上做。

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use rune::{AppHandle, Shortcut, ShortcutError, ShortcutId, ShortcutPhase};

use super::{HOLD, Heard, Hold};
use crate::combo::Combo;
use crate::settings::Settings;
use crate::slip::Press;

/// 隔多久看一次用户有没有切到别的软件。纸条开着时要马上知道，平时只是给托盘记着刚才在用哪个。
const GLANCE: Duration = Duration::from_millis(200);
const STROLL: Duration = Duration::from_secs(1);
/// 启动时，最多等界面这么久。
const STARTING: Duration = Duration::from_secs(20);

enum Nudge {
    Bind(Combo),
    Pause(bool),
    Hold(Hold),
    /// 打开纸条的快捷键按下（`true`）或松开了。
    Summon(bool),
}

pub struct Hotkeys(Sender<Nudge>);

impl Hotkeys {
    /// 登记快捷键，成没成都用 `Heard::Bound` 说。
    pub fn start(window: &AppHandle<Settings>, combo: Combo, _: bool, listener: impl Fn(Heard) + Send + Sync + Clone + 'static) -> Self {
        let (nudges, inbox) = mpsc::channel();
        let mut keys = Keys {
            window: window.clone(),
            nudges: nudges.clone(),
            tell: Box::new(listener.clone()),
            press: Box::new(move |press| {
                let listener = listener.clone();
                Box::new(move || listener(Heard::Press(press)))
            }),
            bound: None,
            summon: None,
            paused: false,
            held: Vec::new(),
        };
        thread::spawn(move || {
            keys.bind(combo);
            keys.run(&inbox);
        });
        Self(nudges)
    }

    /// 换一个快捷键。占不到就还用原来的。
    pub fn bind(&self, combo: Combo) {
        let _ = self.0.send(Nudge::Bind(combo));
    }

    /// 暂停时连打开纸条的快捷键也让出来。
    pub fn pause(&self, paused: bool) {
        let _ = self.0.send(Nudge::Pause(paused));
    }

    pub fn hold(&self, hold: Hold) {
        let _ = self.0.send(Nudge::Hold(hold));
    }
}

type Tap = Box<dyn Fn() + Send + Sync>;

struct Keys {
    window: AppHandle<Settings>,
    nudges: Sender<Nudge>,
    tell: Box<dyn Fn(Heard) + Send>,
    press: Box<dyn Fn(Press) -> Tap + Send>,
    bound: Option<Combo>,
    summon: Option<ShortcutId>,
    paused: bool,
    held: Vec<(Press, ShortcutId)>,
}

impl Keys {
    fn run(&mut self, inbox: &Receiver<Nudge>) {
        // 快捷键从什么时候按到现在，算不算说话了。
        let mut pressing: Option<(Instant, bool)> = None;
        let mut front = 0;
        loop {
            let wait = match pressing {
                Some((since, false)) => HOLD.saturating_sub(since.elapsed()),
                _ if self.held.is_empty() => STROLL,
                _ => GLANCE,
            };
            match inbox.recv_timeout(wait) {
                Ok(Nudge::Bind(wanted)) => self.bind(wanted),
                Ok(Nudge::Pause(paused)) => self.pause(paused),
                Ok(Nudge::Hold(hold)) => {
                    self.hold(hold);
                    if !platform::keys::only_to_focus() {
                        front = platform::passage::front();
                    }
                }
                Ok(Nudge::Summon(true)) if pressing.is_none() => {
                    (self.tell)(Heard::Summon);
                    pressing = Some((Instant::now(), false));
                }
                Ok(Nudge::Summon(true)) => {}
                Ok(Nudge::Summon(false)) => {
                    if let Some((_, talking)) = pressing.take() {
                        (self.tell)(if talking { Heard::Released } else { Heard::Tapped });
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Some((since, talking @ false)) = &mut pressing
                        && since.elapsed() >= HOLD
                    {
                        if self.already_up() {
                            pressing = None;
                            (self.tell)(Heard::Tapped);
                        } else {
                            *talking = true;
                            (self.tell)(Heard::Held);
                        }
                    }
                    let now = if platform::keys::only_to_focus() { front } else { platform::passage::front() };
                    if now != front {
                        front = now;
                        (self.tell)(Heard::Moved);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// 其实已经松开了，只是消息还没到。第一次画纸条很慢时，松开的消息会排在后面，不能当成按住说话。
    /// Wayland 上问不到；快捷键里没有 Ctrl、Alt、Shift 时也看不出来。Mac 上远程按的键可能不算数，不问。
    fn already_up(&self) -> bool {
        let telling = self.bound.is_some_and(|combo| combo.ctrl || combo.alt || combo.shift);
        cfg!(target_os = "linux") && telling && !platform::keys::only_to_focus() && platform::keys::wait_released(Duration::ZERO)
    }

    fn bind(&mut self, wanted: Combo) {
        self.let_go();
        self.bound = if self.summon_with(wanted) { Some(wanted) } else { self.bound.filter(|old| self.summon_with(*old)) };
        if self.paused {
            self.let_go();
        }
        (self.tell)(Heard::Bound { wanted, got: self.bound });
    }

    fn pause(&mut self, paused: bool) {
        if paused == self.paused {
            return;
        }
        self.paused = paused;
        if paused {
            self.let_go();
        } else if let Some(combo) = self.bound
            && !self.summon_with(combo)
        {
            // 让出来的时候被别的软件拿走了。
            self.bound = None;
            (self.tell)(Heard::Bound { wanted: combo, got: None });
        }
    }

    fn summon_with(&mut self, combo: Combo) -> bool {
        let began = Instant::now();
        let registered = combo.shortcut().and_then(|shortcut| {
            loop {
                let nudges = self.nudges.clone();
                // 名字和说明给 Wayland 桌面的授权窗口看。
                let told = move |_: &mut Settings, event: rune::GlobalShortcutEvent, _: &mut rune::Tx| {
                    let _ = nudges.send(Nudge::Summon(event.phase == ShortcutPhase::Pressed));
                };
                match self.window.register_hold_shortcut_named(shortcut.clone(), "summon", t!("combo.hold"), told) {
                    Ok(id) => return Some(id),
                    // 刚启动，界面还没转起来，等一下就好。
                    Err(ShortcutError::NotRunning) if began.elapsed() < STARTING => thread::sleep(Duration::from_millis(20)),
                    Err(why) => {
                        log!("{combo} 登记不上：{why}");
                        return None;
                    }
                }
            }
        });
        self.summon = registered;
        registered.is_some()
    }

    fn let_go(&mut self) {
        if let Some(id) = self.summon.take() {
            let _ = self.window.unregister_shortcut(id);
        }
    }

    fn hold(&mut self, hold: Hold) {
        // 桌面不让占的话，纸条自己拿着焦点接键盘。
        if platform::keys::only_to_focus() {
            return;
        }
        let mut wanted = match hold {
            Hold::Nothing => Vec::new(),
            Hold::Escape => vec![(Press::Escape, "escape".into())],
            Hold::Live => vec![(Press::Escape, "escape".into()), (Press::Reader, "tab".into())],
            Hold::Slip { guesses, offer } => {
                let plain = [
                    (Press::Escape, "escape"),
                    (Press::Enter, "enter"),
                    (Press::Refine, "shift+enter"),
                    (Press::Reader, "tab"),
                    (Press::Keep, "0"),
                ];
                let mut wanted: Vec<(Press, String)> =
                    plain.into_iter().filter(|(press, _)| offer || *press != Press::Keep).map(|(press, key)| (press, key.into())).collect();
                wanted.extend((0..guesses.min(9)).map(|n| (Press::Guess(n), (n + 1).to_string())));
                wanted
            }
        };
        let window = &self.window;
        self.held.retain(|(press, id)| {
            let keep = wanted.iter().any(|(other, _)| other == press);
            if !keep {
                let _ = window.unregister_shortcut(*id);
            }
            keep
        });
        wanted.retain(|(press, _)| !self.held.iter().any(|(other, _)| other == press));
        for (press, key) in wanted {
            let tap = (self.press)(press);
            // 占不到就算了，墨条上还有按钮可以点。
            let Ok(shortcut) = key.parse::<Shortcut>() else { continue };
            match window.register_shortcut(shortcut, move |_, _| tap()) {
                Ok(id) => self.held.push((press, id)),
                Err(why) => log!("{key} 登记不上：{why}"),
            }
        }
    }
}
