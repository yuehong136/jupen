//! 录音。只在按住快捷键时打开麦克风，声音只交给调用的人，不存盘。
//!
//! 走 PulseAudio 的接口，PipeWire 也认。直接要 24 kHz 单声道 16 位，正好是转写接口要的格式，重采样由系统做。
//! 用到时才去找系统里的库：没装的电脑照样能打开朱批，只是不能说话。

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub use crate::common::{RATE, Trouble, loudness};

/// 松手时往往还有半个字没说完，多录一会儿。
const TAIL: Duration = Duration::from_millis(150);
/// 每次交出这么多，约 0.05 秒。
const CHUNK: usize = RATE as usize / 20;

const RECORD: c_int = 2;
const S16LE: c_int = 3;
/// 没有这样的设备。
const NO_ENTITY: c_int = 5;

#[repr(C)]
struct Spec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct Buffering {
    longest: u32,
    target: u32,
    before_playing: u32,
    least: u32,
    piece: u32,
}

type Stream = *mut c_void;
type Open = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    c_int,
    *const c_char,
    *const c_char,
    *const Spec,
    *const c_void,
    *const Buffering,
    *mut c_int,
) -> Stream;
type Read = unsafe extern "C" fn(Stream, *mut c_void, usize, *mut c_int) -> c_int;
type Close = unsafe extern "C" fn(Stream);

struct Pulse {
    open: Open,
    read: Read,
    close: Close,
}

fn pulse() -> Option<&'static Pulse> {
    static PULSE: OnceLock<Option<Pulse>> = OnceLock::new();
    PULSE
        .get_or_init(|| {
            // SAFETY: 三个函数的写法照 PulseAudio 的 `simple.h`，多年没有变过。库一直开着，不关。
            unsafe {
                let library = libc::dlopen(c"libpulse-simple.so.0".as_ptr(), libc::RTLD_NOW);
                let find = |name: &CStr| Some(libc::dlsym(library, name.as_ptr())).filter(|found| !library.is_null() && !found.is_null());
                Some(Pulse {
                    open: std::mem::transmute::<*mut c_void, Open>(find(c"pa_simple_new")?),
                    read: std::mem::transmute::<*mut c_void, Read>(find(c"pa_simple_read")?),
                    close: std::mem::transmute::<*mut c_void, Close>(find(c"pa_simple_free")?),
                })
            }
        })
        .as_ref()
}

pub struct Mic {
    done: Arc<AtomicBool>,
    recording: Option<JoinHandle<()>>,
}

/// 交给录音线程。只有它在用。
struct Handle(Stream);
// SAFETY: 开好以后只有录音线程碰它。
unsafe impl Send for Handle {}

impl Mic {
    /// 打开默认的麦克风。返回时已经在录了。`hear` 收到的是连续的声音。
    pub fn open(mut hear: impl FnMut(&[i16]) + Send + 'static) -> Result<Self, Trouble> {
        let pulse = pulse().ok_or(Trouble::Broken)?;
        let spec = Spec { format: S16LE, rate: RATE, channels: 1 };
        // 不说的话，系统会攒两秒才给一次。
        let pieces = Buffering { longest: u32::MAX, target: u32::MAX, before_playing: u32::MAX, least: u32::MAX, piece: CHUNK as u32 * 2 };
        let mut error = 0;
        // SAFETY: 指针在调用期间都有效；空的几个表示用默认的服务器、设备和声道。
        let stream = unsafe {
            (pulse.open)(ptr::null(), c"Jupen".as_ptr(), RECORD, ptr::null(), c"speech".as_ptr(), &spec, ptr::null(), &pieces, &mut error)
        };
        if stream.is_null() {
            return Err(if error == NO_ENTITY { Trouble::Missing } else { Trouble::Broken });
        }
        let done = Arc::new(AtomicBool::new(false));
        let (stream, stop) = (Handle(stream), done.clone());
        let recording = thread::spawn(move || {
            let stream = stream;
            let mut sound = [0i16; CHUNK];
            while !stop.load(Ordering::Acquire) {
                // SAFETY: 缓冲正好这么大。
                if unsafe { (pulse.read)(stream.0, sound.as_mut_ptr().cast(), CHUNK * 2, ptr::null_mut()) } < 0 {
                    break;
                }
                hear(&sound);
            }
            unsafe { (pulse.close)(stream.0) };
        });
        Ok(Self { done, recording: Some(recording) })
    }

    /// 停下，等最后一点声音交完。
    pub fn finish(self) {
        thread::sleep(TAIL);
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(recording) = self.recording.take() {
            let _ = recording.join();
        }
    }
}
