//! 授权时，跟在“系统设置”旁边的一张小纸条，说现在点哪里。允许了自己收走。只有 Mac 用得到。
//!
//! 这一步只能由用户亲手点，macOS 27.3 起还多了几下，也不再让拖拽。替不了他，至少不用他记着步骤来回翻窗口。
//! 纸条不接鼠标，也只在“系统设置”在最前面时出现，挡不住什么。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use rune::*;

use crate::setup;
use crate::view::{Ink, NIB, SMALL, ink_of};

/// 窗口的大小，四周留着影子的地方。
pub const SIZE: (f32, f32) = (380.0, 320.0);
const EDGE: f32 = 24.0;
/// 等这么久还没允许，就不跟着了。
const PATIENCE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// 名单里有我们，打开开关就行。
    Switch,
    /// macOS 27.3 起，要自己把我们加进名单，再挑软件。
    Add,
    /// 名单里有我们，但没挑这个软件。
    More(String),
}

impl Ask {
    /// 还什么都没允许过。
    pub fn first() -> Self {
        if platform::by_app() { Self::Add } else { Self::Switch }
    }

    fn steps(&self) -> Vec<String> {
        match self {
            Self::Switch => vec![t!("guide.switch").into(), t!("guide.confirm").into()],
            Self::Add => [t!("guide.plus"), t!("guide.pick"), t!("guide.choose"), t!("guide.always")].map(Into::into).into(),
            Self::More(app) => vec![t!("guide.info").into(), t!("guide.add", app = app), t!("guide.done").into()],
        }
    }
}

pub struct Guide {
    pub ask: Ask,
    pub allowed: bool,
}

impl Guide {
    pub fn new() -> Self {
        Self { ask: Ask::first(), allowed: false }
    }
}

static PAPER: OnceLock<OverlayHandle<Guide>> = OnceLock::new();
/// 第几次带路。又点了一次“去允许”，前一次就不用跟了。
static LATEST: AtomicU64 = AtomicU64::new(0);
/// 正在带路的是第几次，没有就是零。
static LEADING: AtomicU64 = AtomicU64::new(0);

/// 纸条建好了，存着等用。
pub fn ready(paper: OverlayHandle<Guide>) {
    let _ = PAPER.set(paper);
}

pub fn leading() -> bool {
    LEADING.load(Ordering::Relaxed) != 0
}

/// 跟着“系统设置”，直到 `allowed`。返回 `true` 就是允许了，而且用户在纸条上看见了。
pub fn lead(ask: Ask, allowed: impl Fn() -> bool) -> bool {
    let mine = LATEST.fetch_add(1, Ordering::Relaxed) + 1;
    LEADING.store(mine, Ordering::Relaxed);
    let seen = follow(mine, ask, allowed);
    let _ = LEADING.compare_exchange(mine, 0, Ordering::Relaxed, Ordering::Relaxed);
    seen
}

fn follow(mine: u64, ask: Ask, allowed: impl Fn() -> bool) -> bool {
    let Some(paper) = PAPER.get() else { return false };
    let begun = ask.clone();
    paper.update(move |guide, _| *guide = Guide { ask: begun, allowed: false });
    let (began, mut at) = (Instant::now(), None);
    while began.elapsed() < PATIENCE && LATEST.load(Ordering::Relaxed) == mine {
        if allowed() {
            let seen = at.is_some();
            if seen {
                paper.update(|guide, _| guide.allowed = true);
                thread::sleep(Duration::from_millis(2600));
            }
            if LATEST.load(Ordering::Relaxed) == mine {
                paper.hide();
            }
            return seen;
        }
        let now = system_settings();
        if now != at {
            match now {
                Some(window) => show(paper, window),
                None => paper.hide(),
            }
            at = now;
        }
        // 拖动窗口时要跟得上，平时看一眼也不费什么。
        thread::sleep(Duration::from_millis(if at.is_some() { 60 } else { 300 }));
    }
    if LATEST.load(Ordering::Relaxed) == mine {
        paper.hide();
    }
    false
}

#[cfg(target_os = "macos")]
fn system_settings() -> Option<[f64; 4]> {
    platform::system_settings()
}

#[cfg(not(target_os = "macos"))]
fn system_settings() -> Option<[f64; 4]> {
    None
}

fn show(paper: &OverlayHandle<Guide>, window: [f64; 4]) {
    let handle = paper.clone();
    paper.update(move |_, _| {
        let displays = displays();
        let screens: Vec<[f64; 4]> = displays.iter().map(|display| display.native_bounds()).collect();
        let Some((at, x, y)) = beside(window, &screens) else { return };
        handle.set_display(displays[at].id.clone().map_or(DisplayTarget::Primary, DisplayTarget::Id));
        handle.set_placement(Some(OverlayPlacement::Rect { x, y, width: SIZE.0, height: SIZE.1 }));
        handle.show();
    });
}

/// 放在那扇窗的外面，先右边，再左边；两边都不够宽，就靠着屏幕宽的那一边。返回哪块屏幕，和在那块屏幕上的位置。
fn beside(window: [f64; 4], screens: &[[f64; 4]]) -> Option<(usize, f32, f32)> {
    let [left, top, width, height] = window;
    // 窗口可能跨着两块屏幕，也可能大半拖到了外面，看它在哪块上露得多。
    let shared = |s: &[f64; 4]| {
        let long = |from: f64, size: f64, start: f64, room: f64| ((from + size).min(start + room) - from.max(start)).max(0.0);
        long(left, width, s[0], s[2]) * long(top, height, s[1], s[3])
    };
    let (at, most) = screens.iter().map(shared).enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
    if most <= 0.0 {
        return None;
    }
    let [x, y, wide, high] = screens[at];
    let (w, h) = (f64::from(SIZE.0), f64::from(SIZE.1));
    // 影子的边可以叠在窗口上，看着就挨得近一点。
    let near = f64::from(EDGE) - 14.0;
    let (right, before) = (left + width - near, left - w + near);
    let on = if right + w <= x + wide {
        right
    } else if before >= x {
        before
    } else if x + wide - (left + width) >= left - x {
        x + wide - w
    } else {
        x
    };
    // 名单在窗口的上半截，纸条和它平着放。
    let down = (top + 60.0).clamp(y, (y + high - h).max(y));
    Some((at, (on - x) as f32, (down - y) as f32))
}

pub fn view(s: &Guide, cx: &mut Cx<Guide>) -> El {
    let ink = ink_of(cx);
    let body = if s.allowed { allowed(&ink) } else { steps(&s.ask, &ink) };
    col().w_full().h_full().px(EDGE).py(EDGE).child(
        col()
            .key("paper")
            .role("status")
            .w_full()
            .px(20.0)
            .py(18.0)
            .gap(14.0)
            .radius(14.0)
            .fill(ink.paper)
            .border(1.0, ink.line)
            .shadow(8.0, 20.0, Color::BLACK.alpha(0.24))
            .children(body),
    )
}

const TITLE: TextStyle = TextStyle { line_height: 24.0, ..TextStyle::new(16.0, 600.0) };

fn title(words: &'static str, ink: &Ink) -> El {
    row()
        .w_full()
        .gap(10.0)
        .items_center()
        .child(icon(&NIB, 18.0).color(ink.text))
        .child(text(words).font(TITLE).color(ink.text).grow(1.0).min_w(0.0).wrap())
}

fn steps(ask: &Ask, ink: &Ink) -> Vec<El> {
    let number = |at: usize| {
        let number = row().w(22.0).h(22.0).justify_center().items_center().radius(11.0).fill(ink.text);
        number.child(text((at + 1).to_string()).font(TextStyle::new(12.0, 600.0)).color(ink.paper))
    };
    let one = |(at, words): (usize, String)| {
        let words = text(words).font(SMALL).color(ink.text).grow(1.0).min_w(0.0).wrap();
        row().key(format!("step-{at}")).w_full().gap(12.0).child(number(at).mt(1.0)).child(words)
    };
    let list = col().w_full().gap(10.0).children(ask.steps().into_iter().enumerate().map(one));
    let after =
        text(t!("guide.after")).font(TextStyle { line_height: 20.0, ..TextStyle::new(13.0, 400.0) }).color(ink.mute).w_full().wrap();
    vec![title(t!("guide.title"), ink), list, after]
}

fn allowed(ink: &Ink) -> Vec<El> {
    let more = text(t!("guide.back", key = setup::now().hotkey)).font(SMALL).color(ink.text).w_full().wrap();
    vec![title(t!("main.allowed"), ink), more]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: [f64; 4] = [0.0, 0.0, 1440.0, 900.0];

    #[test]
    fn the_guide_stays_off_the_buttons_it_talks_about() {
        let covers = |window: [f64; 4]| {
            let (_, x, _) = beside(window, &[SCREEN]).unwrap();
            let (paper, over) = (f64::from(x + EDGE), f64::from(x + SIZE.0 - EDGE));
            paper < window[0] + window[2] && over > window[0]
        };
        assert!(!covers([100.0, 80.0, 720.0, 600.0]), "右边放得下");
        assert!(!covers([700.0, 80.0, 720.0, 600.0]), "右边放不下就放左边");
    }

    #[test]
    fn it_never_leaves_the_screen() {
        let second = [1440.0, -200.0, 1920.0, 1080.0];
        for window in [[360.0, 40.0, 720.0, 850.0], [0.0, 700.0, 1440.0, 900.0], [2000.0, 500.0, 720.0, 600.0]] {
            let (at, x, y) = beside(window, &[SCREEN, second]).unwrap();
            let screen = [SCREEN, second][at];
            assert!(x >= 0.0 && f64::from(x + SIZE.0) <= screen[2], "{window:?} 横着出去了：{x}");
            assert!(y >= 0.0 && f64::from(y + SIZE.1) <= screen[3], "{window:?} 竖着出去了：{y}");
        }
        assert_eq!(beside([5000.0, 0.0, 10.0, 10.0], &[SCREEN]), None, "不在任何一块屏幕上");
    }
}
