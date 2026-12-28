//! 写回测试。做什么、怎么用，见 `lab.rs`。它要控制真实的窗口和按键，目前只有 Windows 版。

#[cfg(windows)]
#[path = "lab.rs"]
mod lab;

#[cfg(windows)]
use lab::main;

#[cfg(not(windows))]
fn main() {
    eprintln!("只有 Windows 版");
}
