//! 不开朱批，单独试平台层的每一步。移植到新系统、或者哪个软件里不好使时，先用它看是哪一步的事。
//!
//! `cargo run -p platform --example try -- <做什么> [等几秒] [再留几秒]`，等的时候切到要试的软件里。
//!
//! - `read`：读出选中的字。
//! - `write <英文>`：把选中的字换成这句。
//! - `place`：选中的字在屏幕哪里。
//! - `passage`：光标所在的一段。
//! - `hear`：录一秒，只说有多响，不存。

use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use platform::{Reading, around, capture, mic, passage, place, write_back};

fn main() {
    let mut words = std::env::args().skip(1);
    let task = words.next().unwrap_or_default();
    let english = if task == "write" { words.next().unwrap_or_else(|| "Hello from Jupen.".into()) } else { String::new() };
    platform::prepare();
    let wait = words.next().and_then(|wait| wait.parse().ok()).unwrap_or(2.0);
    thread::sleep(Duration::from_secs_f64(wait));
    let began = Instant::now();
    match task.as_str() {
        "read" => println!("{:#?}", capture(Reading::Auto, Duration::from_secs(2))),
        "write" => match capture(Reading::Auto, Duration::from_secs(2)) {
            Some(capture) => println!("{capture:#?}\n{:#?}", write_back(&capture, &english)),
            None => println!("不知道最前面是什么软件"),
        },
        "place" => match capture(Reading::AskOnly, Duration::ZERO) {
            Some(capture) => println!("{:?}", place::find(&capture.target, capture.selected.is_some())),
            None => println!("不知道最前面是什么软件"),
        },
        "passage" => println!("{:#?}", passage::look()),
        "around" => {
            let looking = around::look();
            looking.hold();
            println!("认准用了 {:?}\n{:#?}", began.elapsed(), looking.wait(Duration::from_secs(3)));
        }
        "hear" => {
            static LOUDEST: AtomicU32 = AtomicU32::new(0);
            let hear = |sound: &[i16]| {
                LOUDEST.fetch_max((mic::loudness(sound) * 100.0) as u32, Ordering::Relaxed);
            };
            match mic::Mic::open(hear) {
                Ok(mic) => {
                    thread::sleep(Duration::from_secs(1));
                    mic.finish();
                    println!("最响 {}%", LOUDEST.load(Ordering::Relaxed));
                }
                Err(why) => println!("开不了麦克风：{why:?}"),
            }
        }
        _ => println!("要写做什么：read、write、place、passage、around 或 hear"),
    }
    println!("用了 {:?}", began.elapsed());
    // Linux 上剪贴板的内容要靠我们一直答应着，走早了就没了。
    if let Some(stay) = words.next().and_then(|stay| stay.parse().ok()) {
        thread::sleep(Duration::from_secs_f64(stay));
        platform::leave();
    }
}
