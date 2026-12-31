//! 浮窗要点了才收键盘。
//!
//! 能收键盘的浮窗一露面，程序又没有别的窗口，系统就直接把键盘给它，框架里说了“点了才要”也没用。
//! 用户这时可能正在别的软件里打字，一个回车就替他点了主按钮。所以没点过以前，都回答系统“我收不了键盘”。

use std::sync::atomic::{AtomicBool, Ordering};

use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{MainThreadMarker, ffi, sel};
use objc2_app_kit::{NSApplication, NSEventType};

static CLICKED: AtomicBool = AtomicBool::new(false);

pub fn only() {
    // 界面框架里的浮窗。
    let Some(class) = AnyClass::get(c"RuneOverlayPanel") else { return };
    // SAFETY: 函数的样子和 `-[NSWindow canBecomeKeyWindow]` 一致。
    unsafe {
        let answer = std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool, Imp>(can);
        ffi::class_replaceMethod(std::ptr::from_ref(class).cast_mut(), sel!(canBecomeKeyWindow), answer, c"B@:".as_ptr());
    }
}

extern "C-unwind" fn can(_: *mut AnyObject, _: Sel) -> Bool {
    // 系统收到点击，先问能不能收键盘，再把点击交给界面，所以要在这里认出这一下。
    let clicking = || {
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        Some(app.currentEvent()?.r#type() == NSEventType::LeftMouseDown)
    };
    if clicking() == Some(true) {
        CLICKED.store(true, Ordering::Relaxed);
    }
    Bool::new(CLICKED.load(Ordering::Relaxed))
}
