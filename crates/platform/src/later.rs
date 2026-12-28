//! 过一会儿才把用户原来的剪贴板内容放回去。macOS 和 Linux 共用；Windows 要等收回剪贴板，是另一套。

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::common::Fate;
use crate::system::clipboard::{Snapshot, sequence};

/// 用户在这期间复制了新东西。
pub const CHANGED: &str = "剪贴板刚有了新内容，没有盖掉它";

/// 我们自己让软件复制出来的那一次，不算用户的新内容。
static COPIED_FOR_US: AtomicIsize = AtomicIsize::new(-1);
/// 等着放回去的内容，和那时剪贴板是第几次内容。
static LATER: Mutex<Option<(isize, Snapshot)>> = Mutex::new(None);

/// 记下：剪贴板现在的内容，是软件替我们复制的。
pub fn copied_for_us() {
    COPIED_FOR_US.store(sequence(), Ordering::Release);
}

/// 还是第 `seen` 次内容，或者后来只有软件替我们复制过。
pub fn still(seen: isize) -> bool {
    let now = sequence();
    now == seen || now == COPIED_FOR_US.load(Ordering::Acquire)
}

/// 上一次答应“过一会儿放回去”的，现在就放回去。
pub fn settle_up() {
    let later = LATER.lock().unwrap_or_else(|broken| broken.into_inner()).take();
    if let Some((ours, original)) = later
        && sequence() == ours
    {
        let _ = original.restore();
    }
}

pub fn give_back_later(ours: isize, original: Snapshot, wait: Duration) -> Fate {
    *LATER.lock().unwrap_or_else(|broken| broken.into_inner()) = Some((ours, original));
    thread::spawn(move || {
        thread::sleep(wait);
        // 这期间又写了一次的话，等着放回去的已经不是这一份了。
        if LATER.lock().unwrap_or_else(|broken| broken.into_inner()).as_ref().is_some_and(|(at, _)| *at == ours) {
            settle_up();
        }
    });
    Fate::HoldsText
}
