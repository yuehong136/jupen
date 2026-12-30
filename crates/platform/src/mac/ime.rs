//! 和输入法打交道：候选窗放在哪一层，空白纸条露面时换到中文。

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, ffi, msg_send, sel};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CFType};

type Source = CFRetained<CFType>;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyInputSourceLanguages: &'static CFString;
    static kTISPropertyInputSourceIsSelectCapable: &'static CFString;
    static kTISPropertyBundleID: &'static CFString;
    fn TISCopyCurrentKeyboardInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, property: &CFString) -> *const c_void;
    /// 能写这种语言的几个输入法里，用户最近用过的那个。
    fn TISCopyInputSourceForLanguage(language: &CFString) -> *const c_void;
    /// 用户启用了的，按系统设置里的顺序。
    fn TISCreateInputSourceList(properties: *const c_void, even_disabled: u8) -> *const c_void;
    fn TISSelectInputSource(source: *const c_void) -> i32;
}

thread_local! {
    /// 原来用的，和换成的那个。
    static SWAPPED: RefCell<Option<(Source, Source)>> = const { RefCell::new(None) };
}

fn owned(source: *const c_void) -> Option<Source> {
    // SAFETY: 名字里带 Copy 的函数给的都归我们，由 `CFRetained` 负责松手。
    NonNull::new(source.cast_mut().cast::<CFType>()).map(|source| unsafe { CFRetained::from_raw(source) })
}

fn current() -> Option<Source> {
    owned(unsafe { TISCopyCurrentKeyboardInputSource() })
}

fn writes_chinese(source: &CFType) -> bool {
    // SAFETY: 这一项是输入法自己拿着的一串语言代号，这里只看不留。
    let languages = unsafe {
        TISGetInputSourceProperty(ptr::from_ref(source).cast(), kTISPropertyInputSourceLanguages).cast::<CFArray<CFString>>().as_ref()
    };
    // 第一个才是它用来写的语言，英文键盘后面也会列一长串。
    languages.and_then(|all| all.get(0)).is_some_and(|first| {
        let first = first.to_string();
        first.starts_with("zh") || first.starts_with("yue")
    })
}

fn selectable(source: &CFType) -> bool {
    // SAFETY: 这一项是个布尔值，也只看不留。
    let can = unsafe {
        TISGetInputSourceProperty(ptr::from_ref(source).cast(), kTISPropertyInputSourceIsSelectCapable).cast::<CFBoolean>().as_ref()
    };
    can.is_some_and(CFBoolean::as_bool)
}

fn maker(source: &CFType) -> Option<String> {
    // SAFETY: 同上，是一段文字。
    let maker = unsafe { TISGetInputSourceProperty(ptr::from_ref(source).cast(), kTISPropertyBundleID).cast::<CFString>().as_ref() };
    maker.map(ToString::to_string)
}

/// 用户平时用来写中文的那个。按语言问，系统给的常是外面那层，比如“简体拼音”的那一组：它自己选不了，要换成里面能选的。
fn chinese() -> Option<Source> {
    let usual = ["zh-Hans", "zh-Hant", "yue-Hant"].into_iter().find_map(|language| {
        owned(unsafe { TISCopyInputSourceForLanguage(&CFString::from_static_str(language)) }).filter(|source| writes_chinese(source))
    })?;
    if selectable(&usual) {
        return Some(usual);
    }
    let all = NonNull::new(unsafe { TISCreateInputSourceList(ptr::null(), 0) }.cast_mut().cast::<CFArray<CFType>>())?;
    // SAFETY: 名字里带 Create 的函数给的也归我们。
    let all = unsafe { CFRetained::from_raw(all) };
    let usable = || all.iter().filter(|source| selectable(source) && writes_chinese(source));
    let whose = maker(&usual);
    usable().find(|source| maker(source) == whose).or_else(|| usable().next())
}

/// 空白纸条是用来写中文的。输入法整个系统共用一个，原来停在英文键盘的话，换到用户平时用的中文输入法。
///
/// 要在纸条拿到键盘之前换：已经在收字的窗口，系统只换菜单栏上的图标，打出来的还是字母。
pub fn write_chinese() {
    let (Some(_), Some(before)) = (MainThreadMarker::new(), current()) else { return };
    if writes_chinese(&before) {
        return;
    }
    let Some(chinese) = chinese() else { return };
    if unsafe { TISSelectInputSource(CFRetained::as_ptr(&chinese).as_ptr().cast()) } == 0 {
        SWAPPED.set(Some((before, chinese)));
    }
}

/// 纸条要收起了，换回原来的。用户在纸条里自己换过，就听用户的。
pub fn switch_back() {
    if MainThreadMarker::new().is_none() {
        return;
    }
    if let Some((before, chinese)) = SWAPPED.take()
        && current().is_some_and(|now| now == chinese)
    {
        unsafe { TISSelectInputSource(CFRetained::as_ptr(&before).as_ptr().cast()) };
    }
}

/// 输入法会问“你的窗口在哪一层”，好把候选窗放在上面。没人回答，它就按普通窗口算，候选窗被纸条盖住。
/// 界面框架漏了这一问，在这里补上，等它自己答了就能删。第一张窗口建好以后叫一次。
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
