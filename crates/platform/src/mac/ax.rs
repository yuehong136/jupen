//! 辅助功能接口的薄包装。每个元素都是另一个程序里的东西，问一次就是一次跨进程调用，对方卡住时按超时算没回答。

use std::ffi::c_void;
use std::fmt;
use std::mem::MaybeUninit;
use std::ptr::{self, NonNull};
use std::sync::{Mutex, Once};

use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFEqual, CFNumber, CFRange, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize, ConcreteType,
};

use crate::common::Area;

/// 对方软件卡住时，每问一次最多等这么久。
const TIMEOUT_SECS: f32 = 0.4;

#[derive(Clone)]
pub struct Element(CFRetained<AXUIElement>);

// SAFETY: AXUIElement 只是一个不可变的标识，苹果允许在任何线程上用它提问。
unsafe impl Send for Element {}
// SAFETY: 同上。
unsafe impl Sync for Element {}

impl fmt::Debug for Element {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Element({})", self.string("AXRole").unwrap_or_default())
    }
}

impl PartialEq for Element {
    fn eq(&self, other: &Self) -> bool {
        CFEqual(Some(self.0.as_ref()), Some(other.0.as_ref()))
    }
}

impl Element {
    /// 一个程序。
    pub fn app(pid: u32) -> Self {
        static LIMIT: Once = Once::new();
        // 对着“整个系统”设的超时，管本进程以后所有的提问。
        LIMIT.call_once(|| {
            let _ = unsafe { AXUIElement::new_system_wide().set_messaging_timeout(TIMEOUT_SECS) };
        });
        Self(unsafe { AXUIElement::new_application(pid as libc::pid_t) })
    }

    pub fn get(&self, name: &str) -> Result<CFRetained<CFType>, AXError> {
        let mut value: *const CFType = ptr::null();
        let error = unsafe { self.0.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value)) };
        owned(error, value)
    }

    /// 带着参数问，比如“这一段文字在屏幕哪里”。
    pub fn ask(&self, name: &str, about: &CFType) -> Option<CFRetained<CFType>> {
        let mut value: *const CFType = ptr::null();
        let error = unsafe { self.0.copy_parameterized_attribute_value(&CFString::from_str(name), about, NonNull::from(&mut value)) };
        owned(error, value).ok()
    }

    pub fn set(&self, name: &str, value: &CFType) -> bool {
        unsafe { self.0.set_attribute_value(&CFString::from_str(name), value) == AXError::Success }
    }

    pub fn settable(&self, name: &str) -> bool {
        let mut yes = 0;
        let error = unsafe { self.0.is_attribute_settable(&CFString::from_str(name), NonNull::from(&mut yes)) };
        error == AXError::Success && yes != 0
    }

    pub fn act(&self, name: &str) -> bool {
        unsafe { self.0.perform_action(&CFString::from_str(name)) == AXError::Success }
    }

    pub fn string(&self, name: &str) -> Option<String> {
        as_type::<CFString>(self.get(name).ok()?).map(|text| text.to_string())
    }

    pub fn number(&self, name: &str) -> Option<i64> {
        as_type::<CFNumber>(self.get(name).ok()?)?.as_i64()
    }

    pub fn boolean(&self, name: &str) -> Option<bool> {
        Some(as_type::<CFBoolean>(self.get(name).ok()?)?.as_bool())
    }

    pub fn element(&self, name: &str) -> Option<Self> {
        as_type::<AXUIElement>(self.get(name).ok()?).map(Self)
    }

    /// 一串控件，比如装在它里面的那些。
    pub fn elements(&self, name: &str) -> Vec<Self> {
        let Some(list) = self.get(name).ok().and_then(as_type::<CFArray>) else { return Vec::new() };
        // SAFETY: 数组里都是系统对象，取出来再认是不是控件。
        let list = unsafe { list.cast_unchecked::<CFType>() };
        list.iter().filter_map(as_type::<AXUIElement>).map(Self).collect()
    }

    /// 一串字，比如网页元素的类名。
    pub fn strings(&self, name: &str) -> Vec<String> {
        let Some(list) = self.get(name).ok().and_then(as_type::<CFArray>) else { return Vec::new() };
        // SAFETY: 数组里都是系统对象，取出来再认是不是文字。
        let list = unsafe { list.cast_unchecked::<CFType>() };
        list.iter().filter_map(as_type::<CFString>).map(|text| text.to_string()).collect()
    }

    pub fn range(&self, name: &str) -> Option<CFRange> {
        unpack(self.get(name).ok()?, AXValueType::CFRange)
    }

    /// 这一段文字在屏幕哪里，所有行并成一块。
    pub fn bounds(&self, range: CFRange) -> Option<Area> {
        area(self.ask("AXBoundsForRange", pack(&range, AXValueType::CFRange)?.as_ref())?)
    }

    /// 焦点处是密码框。
    pub fn is_password(&self) -> bool {
        ["AXSubrole", "AXRole"].into_iter().any(|name| self.string(name).as_deref() == Some("AXSecureTextField"))
    }

    pub fn frame(&self) -> Option<Area> {
        let at: CGPoint = unpack(self.get("AXPosition").ok()?, AXValueType::CGPoint)?;
        let size: CGSize = unpack(self.get("AXSize").ok()?, AXValueType::CGSize)?;
        to_area(CGRect::new(at, size))
    }
}

/// 这个程序里正在接收键盘输入的地方。第一次问浏览器和 Electron 软件时，顺便请它们把网页内容说出来。
pub fn focused(pid: u32) -> Result<Element, AXError> {
    let app = Element::app(pid);
    wake(pid, &app);
    as_type::<AXUIElement>(app.get("AXFocusedUIElement")?).map(Element).ok_or(AXError::NoValue)
}

/// Chrome、Edge、VS Code 这些平时不说网页里有什么，有辅助软件开口要才说。每个进程只用要一次，别的软件会当没听见。
fn wake(pid: u32, app: &Element) {
    static ASKED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    let mut asked = ASKED.lock().unwrap_or_else(|broken| broken.into_inner());
    if !asked.contains(&pid) {
        asked.push(pid);
        app.set("AXManualAccessibility", CFBoolean::new(true).as_ref());
    }
}

pub fn text(value: CFRetained<CFType>) -> Option<String> {
    as_type::<CFString>(value).map(|text| text.to_string())
}

pub fn area(value: CFRetained<CFType>) -> Option<Area> {
    to_area(unpack(value, AXValueType::CGRect)?)
}

/// 左上角是原点，单位是点。
fn to_area(rect: CGRect) -> Option<Area> {
    let (left, top) = (rect.origin.x.floor() as i32, rect.origin.y.floor() as i32);
    let (right, bottom) = ((rect.origin.x + rect.size.width).ceil() as i32, (rect.origin.y + rect.size.height).ceil() as i32);
    (rect.size.height > 0.0).then_some(Area { left, top, right, bottom })
}

fn owned(error: AXError, value: *const CFType) -> Result<CFRetained<CFType>, AXError> {
    match NonNull::new(value.cast_mut()) {
        // SAFETY: 名字里带 Copy 的函数，成功时把所有权交给我们。
        Some(value) if error == AXError::Success => Ok(unsafe { CFRetained::from_raw(value) }),
        _ if error == AXError::Success => Err(AXError::NoValue),
        _ => Err(error),
    }
}

fn as_type<T: ConcreteType>(value: CFRetained<CFType>) -> Option<CFRetained<T>> {
    value.downcast::<T>().ok()
}

/// `T` 和 `kind` 说的必须是同一种东西。
pub fn unpack<T: Copy>(value: CFRetained<CFType>, kind: AXValueType) -> Option<T> {
    let value = as_type::<AXValue>(value)?;
    let mut out = MaybeUninit::<T>::uninit();
    // SAFETY: 说取到了，就是整个写好了。
    unsafe { value.value(kind, NonNull::from(&mut out).cast::<c_void>()).then(|| out.assume_init()) }
}

pub fn pack<T>(value: &T, kind: AXValueType) -> Option<CFRetained<AXValue>> {
    unsafe { AXValue::new(kind, NonNull::from(value).cast::<c_void>()) }
}
