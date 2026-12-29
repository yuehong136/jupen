//! 没有自带听写可用的系统。

use std::sync::mpsc::Receiver;

pub use crate::common::Deaf;

pub fn able() -> bool {
    false
}

pub fn listen(_: &[String], _: &Receiver<Vec<i16>>, _: &mut dyn FnMut(&str) -> bool) -> Result<String, Deaf> {
    Err(Deaf::Unable)
}
