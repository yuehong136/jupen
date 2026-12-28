//! 录音。只在按住快捷键时打开麦克风，声音只交给调用的人，不存盘。
//!
//! 直接向系统要 24 kHz 单声道 16 位，正好是转写接口要的格式，重采样由系统做。

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_audio_toolbox::{
    AudioQueueAllocateBuffer, AudioQueueBufferRef, AudioQueueDispose, AudioQueueEnqueueBuffer, AudioQueueNewInput, AudioQueueRef,
    AudioQueueStart, AudioQueueStop,
};
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
use objc2_core_audio_types::{
    AudioStreamBasicDescription, AudioStreamPacketDescription, AudioTimeStamp, kAudioFormatLinearPCM, kLinearPCMFormatFlagIsPacked,
    kLinearPCMFormatFlagIsSignedInteger,
};

pub use crate::common::{RATE, Trouble, loudness};

/// 松手时往往还有半个字没说完，多录一会儿。
const TAIL: Duration = Duration::from_millis(150);
/// 每次交出这么多，约 0.05 秒。
const CHUNK: usize = RATE as usize / 20;
/// 轮着用的缓冲。电脑忙时也不丢声音。
const BUFFERS: usize = 4;
/// 第一次用时系统会问用户，等他答。
const ANSWER: Duration = Duration::from_secs(60);

type Hear = Box<dyn FnMut(&[i16]) + Send>;

pub struct Mic {
    queue: AudioQueueRef,
    /// 系统的录音线程拿着它的地址，关掉录音以后才能收回。
    hear: *mut Hear,
}

// SAFETY: 音频队列可以在任何线程上停和关；`hear` 只在停下以后才由我们收回。
unsafe impl Send for Mic {}

impl Mic {
    /// 打开默认的麦克风。返回时已经在录了。`hear` 收到的是连续的声音，最后不足一段的也会交出来。
    pub fn open(hear: impl FnMut(&[i16]) + Send + 'static) -> Result<Self, Trouble> {
        allowed()?;
        let format = AudioStreamBasicDescription {
            mSampleRate: f64::from(RATE),
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked,
            mBytesPerPacket: 2,
            mFramesPerPacket: 1,
            mBytesPerFrame: 2,
            mChannelsPerFrame: 1,
            mBitsPerChannel: 16,
            mReserved: 0,
        };
        let hear: *mut Hear = Box::into_raw(Box::new(Box::new(hear)));
        let mut mic = Self { queue: ptr::null_mut(), hear };
        let good = |status: i32| if status == 0 { Ok(()) } else { Err(Trouble::Broken) };
        // 中途出错时，`mic` 被丢掉，下面的 Drop 会关好。
        unsafe {
            good(AudioQueueNewInput(NonNull::from(&format), Some(heard), hear.cast(), None, None, 0, NonNull::from(&mut mic.queue)))?;
            for _ in 0..BUFFERS {
                let mut buffer: AudioQueueBufferRef = ptr::null_mut();
                good(AudioQueueAllocateBuffer(mic.queue, (CHUNK * 2) as u32, NonNull::from(&mut buffer)))?;
                good(AudioQueueEnqueueBuffer(mic.queue, buffer, 0, ptr::null()))?;
            }
            good(AudioQueueStart(mic.queue, ptr::null()))?;
        }
        Ok(mic)
    }

    /// 停下，等最后一点声音交完。
    pub fn finish(self) {
        thread::sleep(TAIL);
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        unsafe {
            if !self.queue.is_null() {
                // 立刻停。没录满的那一段会在返回之前交出来，之后不会再叫 `heard`。
                AudioQueueStop(self.queue, true);
                AudioQueueDispose(self.queue, true);
            }
            drop(Box::from_raw(self.hear));
        }
    }
}

/// 系统的录音线程录满一段就叫它一次。
unsafe extern "C-unwind" fn heard(
    hear: *mut c_void,
    queue: AudioQueueRef,
    buffer: AudioQueueBufferRef,
    _: NonNull<AudioTimeStamp>,
    _: u32,
    _: *const AudioStreamPacketDescription,
) {
    // SAFETY: `hear` 在队列关掉之前一直有效，队列一次只叫一个；缓冲由系统给，里面是我们要的 16 位采样。
    unsafe {
        let sound = slice::from_raw_parts((*buffer).mAudioData.as_ptr().cast::<i16>(), (*buffer).mAudioDataByteSize as usize / 2);
        if !sound.is_empty() {
            (*hear.cast::<Hear>())(sound);
        }
        AudioQueueEnqueueBuffer(queue, buffer, 0, ptr::null());
    }
}

fn allowed() -> Result<(), Trouble> {
    let audio = unsafe { AVMediaTypeAudio }.ok_or(Trouble::Broken)?;
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => {}
        AVAuthorizationStatus::NotDetermined => {
            let (tell, told) = mpsc::channel();
            let answer = RcBlock::new(move |yes: Bool| {
                let _ = tell.send(yes.as_bool());
            });
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &answer) };
            if told.recv_timeout(ANSWER) != Ok(true) {
                return Err(Trouble::Blocked);
            }
        }
        _ => return Err(Trouble::Blocked),
    }
    unsafe { AVCaptureDevice::defaultDeviceWithMediaType(audio) }.map(|_| ()).ok_or(Trouble::Missing)
}
