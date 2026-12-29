//! 输入法会问“你的窗口在哪一层”，好把候选窗放在上面。没人回答，它就按普通窗口算，候选窗被纸条盖住。
//! 界面框架漏了这一问，在这里补上，等它自己答了就能删。

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{ffi, msg_send, sel};

/// 第一张窗口建好以后叫一次。
pub fn help() {
    // 界面框架里收键盘的那个视图。
    let Some(class) = AnyClass::get(c"RuneView") else { return };
    // SAFETY: 函数的样子和 `-[NSTextInputClient windowLevel]` 一致。框架哪天自己有了，系统不会覆盖它的。
    unsafe {
        let answer = std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel) -> isize, Imp>(level);
        ffi::class_addMethod(std::ptr::from_ref(class).cast_mut(), sel!(windowLevel), answer, c"q@:".as_ptr());
    }
}

extern "C-unwind" fn level(view: *mut AnyObject, _: Sel) -> isize {
    // SAFETY: 系统在主线程上问，`view` 是正在收键盘的那个视图。
    unsafe {
        let window: *mut AnyObject = msg_send![view, window];
        if window.is_null() { 0 } else { msg_send![window, level] }
    }
}
