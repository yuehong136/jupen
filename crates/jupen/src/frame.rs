//! 纸条放在屏幕哪里。输入是真实像素，输出是所在屏幕上的逻辑坐标。

/// 真实像素里的一块地方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// 原文在这里，纸条盖上去。
    Over(Spot),
    /// 只知道光标或鼠标在这里，纸条贴在旁边。
    Beside(Spot),
    /// 对方的原文在这里，别盖住，中文贴在旁边对着看。
    Near(Spot),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    /// 最上面被系统占着的高度，逻辑坐标。Mac 的菜单栏在那里，不能压住。
    pub taken: f32,
}

/// 透明窗口在这块屏幕上的位置和大小。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// 内容靠下边还是靠上边。靠下时纸条向上长，下面的墨条不动。
    pub grow_up: bool,
}

/// 留给阴影的边。
pub const EDGE: f32 = 28.0;
pub const BAR: f32 = 52.0;
pub const GAP: f32 = 10.0;
/// 纸条四周的留白，盖住原文时要比原文大一圈。
pub const PAD_X: f32 = 20.0;
pub const PAD_BOTTOM: f32 = 10.0;

const NARROWEST: f32 = 520.0;
const WIDEST: f32 = 960.0;
const TALLEST: f32 = 460.0;
const SHORTEST: f32 = 200.0;
const BESIDE: f32 = 8.0;
/// 离屏幕边至少这么远。
const KEEP: f32 = 8.0;

impl Anchor {
    pub fn spot(self) -> Spot {
        let (Anchor::Over(spot) | Anchor::Beside(spot) | Anchor::Near(spot)) = self;
        spot
    }
}

impl Screen {
    pub fn holds(&self, x: i32, y: i32) -> bool {
        (self.left..self.left + self.width).contains(&x) && (self.top..self.top + self.height).contains(&y)
    }
}

impl Spot {
    pub fn around(spots: &[Spot]) -> Option<Spot> {
        spots.iter().copied().reduce(|a, b| Spot {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
    }

    pub fn middle(&self) -> (i32, i32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }
}

/// 在哪块屏幕上。都不在时用第一块。
pub fn screen_at(screens: &[Screen], (x, y): (i32, i32)) -> usize {
    screens.iter().position(|s| s.holds(x, y)).unwrap_or(0)
}

/// 桌面自己决定放哪时，只说要多大。它会放在正中间。
pub fn center(screen: &Screen) -> Frame {
    let (wide, tall) = (screen.width as f32 / screen.scale, screen.height as f32 / screen.scale);
    let (width, height) = (720.0_f32.min(wide - 2.0 * KEEP), 460.0_f32.min(tall - 2.0 * KEEP));
    Frame { x: (wide - width) / 2.0, y: (tall - height) / 2.0, width, height, grow_up: false }
}

pub fn place(anchor: Anchor, screen: &Screen) -> Frame {
    let spot = anchor.spot();
    let point = |x: i32, y: i32| ((x - screen.left) as f32 / screen.scale, (y - screen.top) as f32 / screen.scale);
    let (left, top) = point(spot.left, spot.top);
    let (right, bottom) = point(spot.right, spot.bottom);
    let (wide, tall) = (screen.width as f32 / screen.scale, screen.height as f32 / screen.scale);

    let ceiling = screen.taken + KEEP;
    let below = GAP + BAR;
    let tallest = TALLEST + below;
    let shortest = SHORTEST + below;
    let above_fits = top - BESIDE - ceiling >= shortest;
    let anchor = match anchor {
        // 原文太长，上下都放不下，只好盖上去。
        Anchor::Near(spot) if !above_fits && tall - KEEP - (bottom + BESIDE) < shortest => Anchor::Over(spot),
        other => other,
    };

    let paper = match anchor {
        Anchor::Over(_) | Anchor::Near(_) => (right - left + 2.0 * PAD_X).clamp(NARROWEST, WIDEST),
        Anchor::Beside(_) => NARROWEST,
    }
    .min(wide - 2.0 * KEEP);
    let paper_left = (left - PAD_X).clamp(KEEP, wide - KEEP - paper);

    // 内容的底边：纸条盖住原文，墨条在它下面；贴光标时整个都在光标上方，别挡着正在打的那行。
    let end = match anchor {
        Anchor::Over(_) => (bottom + PAD_BOTTOM + below).min(tall - KEEP),
        Anchor::Beside(_) | Anchor::Near(_) => top - BESIDE,
    };
    let (start, end, grow_up) = if end - ceiling >= shortest {
        ((end - tallest).max(ceiling), end, true)
    } else {
        // 上面放不下，从这里往下长。
        let start = match anchor {
            Anchor::Over(_) => top - PAD_BOTTOM,
            Anchor::Beside(_) | Anchor::Near(_) => bottom + BESIDE,
        }
        .max(ceiling);
        (start, (start + tallest).min(tall - KEEP), false)
    };
    Frame { x: paper_left - EDGE, y: start - EDGE, width: paper + 2.0 * EDGE, height: end - start + 2.0 * EDGE, grow_up }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIG: Screen = Screen { left: 0, top: 0, width: 3840, height: 2160, scale: 2.0, taken: 0.0 };

    fn spot(left: i32, top: i32, right: i32, bottom: i32) -> Spot {
        Spot { left, top, right, bottom }
    }

    /// 纸条底边在哪，墨条底边在哪。
    fn ends(f: Frame) -> (f32, f32) {
        let bar = f.y + f.height - EDGE;
        (bar - BAR - GAP, bar)
    }

    #[test]
    fn covers_the_original_with_the_bar_under_it() {
        let f = place(Anchor::Over(spot(400, 1000, 2000, 1040)), &BIG);
        assert!(f.grow_up);
        assert_eq!(ends(f).0, 520.0 + PAD_BOTTOM);
        assert_eq!(f.x + EDGE, 200.0 - PAD_X);
        assert_eq!(f.width - 2.0 * EDGE, 800.0 + 2.0 * PAD_X);
    }

    #[test]
    fn stays_on_the_screen_near_every_edge() {
        for over in [true, false] {
            for (x, y) in [(0, 0), (3800, 0), (0, 2130), (3800, 2130), (1900, 60)] {
                let at = spot(x, y, x + 40, y + 30);
                let f = place(if over { Anchor::Over(at) } else { Anchor::Beside(at) }, &BIG);
                assert!(f.x + EDGE >= KEEP && f.x + f.width - EDGE <= 1920.0 - KEEP, "{x},{y} {f:?}");
                assert!(f.y + EDGE >= KEEP && f.y + f.height - EDGE <= 1080.0 - KEEP + 0.01, "{x},{y} {f:?}");
                assert!(f.height - 2.0 * EDGE >= SHORTEST + GAP + BAR, "{x},{y} {f:?}");
            }
        }
    }

    #[test]
    fn leaves_the_menu_bar_alone() {
        let mac = Screen { taken: 33.0, ..BIG };
        for at in [spot(0, 0, 0, 0), spot(100, 70, 400, 110), spot(100, 600, 400, 640)] {
            for anchor in [Anchor::Over(at), Anchor::Beside(at), Anchor::Near(at)] {
                assert!(place(anchor, &mac).y + EDGE >= 33.0 + KEEP, "{anchor:?}");
            }
        }
    }

    #[test]
    fn their_words_stay_visible_unless_they_fill_the_screen() {
        let f = place(Anchor::Near(spot(400, 1000, 2000, 1240)), &BIG);
        assert!(f.grow_up && ends(f).1 <= 500.0 - BESIDE);
        assert_eq!(f.width - 2.0 * EDGE, 800.0 + 2.0 * PAD_X);
        let f = place(Anchor::Near(spot(400, 100, 2000, 500)), &BIG);
        assert!(!f.grow_up && f.y + EDGE >= 250.0 + BESIDE);
        let f = place(Anchor::Near(spot(400, 100, 2000, 2100)), &BIG);
        assert!(f.y + EDGE >= KEEP && f.y + f.height - EDGE <= 1080.0 - KEEP + 0.01);
    }

    #[test]
    fn beside_the_caret_leaves_the_line_visible() {
        let f = place(Anchor::Beside(spot(800, 1000, 802, 1040)), &BIG);
        assert!(ends(f).1 <= 500.0 - BESIDE);
        let f = place(Anchor::Beside(spot(800, 100, 802, 140)), &BIG);
        assert!(!f.grow_up && f.y + EDGE >= 70.0 + BESIDE);
    }

    #[test]
    fn a_second_screen_with_another_scale_uses_its_own_coordinates() {
        let side = Screen { left: -1920, top: 200, width: 1920, height: 1080, scale: 1.0, taken: 0.0 };
        assert_eq!(screen_at(&[BIG, side], (-900, 700)), 1);
        assert_eq!(screen_at(&[BIG, side], (99_999, 0)), 0);
        let f = place(Anchor::Over(spot(-1000, 700, -400, 720)), &side);
        assert_eq!(f.x + EDGE, 920.0 - PAD_X);
        assert_eq!(ends(f).0, 520.0 + PAD_BOTTOM);
    }
}
