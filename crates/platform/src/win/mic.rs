//! 录音。只在按住快捷键时打开麦克风，声音只交给调用的人，不存盘。
//!
//! 直接向系统要 24 kHz 单声道 16 位，正好是转写接口要的格式，重采样由系统做。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM,
    WAVEFORMATEX, eCapture, eConsole,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::HRESULT;

pub use crate::common::{RATE, Trouble, loudness};

/// 松手时往往还有半个字没说完，多录一会儿。
const TAIL: Duration = Duration::from_millis(150);
/// 每次交出这么多，约 0.05 秒。
const CHUNK: usize = RATE as usize / 20;

pub struct Mic {
    stop: Arc<AtomicBool>,
    recording: Option<JoinHandle<()>>,
}

impl Mic {
    /// 打开默认的麦克风。返回时已经在录了。`hear` 收到的是连续的声音，最后不足一段的也会交出来。
    pub fn open(hear: impl FnMut(&[i16]) + Send + 'static) -> Result<Self, Trouble> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let recording = thread::spawn({
            let stop = stop.clone();
            move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                if let Err(e) = record(&stop, &ready, hear) {
                    let _ = ready.send(Err(why(&e)));
                }
                unsafe { CoUninitialize() };
            }
        });
        started.recv().map_err(|_| Trouble::Broken)??;
        Ok(Self { stop, recording: Some(recording) })
    }

    /// 停下，等最后一点声音交完。
    pub fn finish(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(recording) = self.recording.take() {
            let _ = recording.join();
        }
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn why(error: &windows::core::Error) -> Trouble {
    /// `ERROR_NOT_FOUND`：没有这样的设备。
    const NOT_FOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);
    match error.code() {
        E_ACCESSDENIED => Trouble::Blocked,
        NOT_FOUND => Trouble::Missing,
        _ => Trouble::Broken,
    }
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn record(stop: &AtomicBool, ready: &Sender<Result<(), Trouble>>, mut hear: impl FnMut(&[i16])) -> windows::core::Result<()> {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eCapture, eConsole)?;
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let open = |buffer| -> windows::core::Result<IAudioClient> {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, buffer, 0, &format, None)?;
            Ok(client)
        };
        // 单位是 100 纳秒：留 0.2 秒的缓冲，电脑忙时也不丢声音。有的声卡不接受，就用它自己的默认值。
        let client = open(2_000_000).or_else(|_| open(0))?;
        let filled = Event(CreateEventW(None, false, false, None)?);
        client.SetEventHandle(filled.0)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let _ = ready.send(Ok(()));

        let mut pending: Vec<i16> = Vec::with_capacity(CHUNK * 4);
        let mut ending: Option<Instant> = None;
        loop {
            if ending.is_none() && stop.load(Ordering::SeqCst) {
                ending = Some(Instant::now());
            }
            let done = ending.is_some_and(|since| since.elapsed() >= TAIL);
            // 设备被拔掉时不会再有通知，下面的读取会报错，循环就结束了。
            let _ = WaitForSingleObject(filled.0, 40) == WAIT_OBJECT_0;
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    pending.resize(pending.len() + frames as usize, 0);
                } else {
                    pending.extend_from_slice(std::slice::from_raw_parts(data.cast::<i16>(), frames as usize));
                }
                capture.ReleaseBuffer(frames)?;
            }
            while pending.len() >= CHUNK {
                hear(&pending[..CHUNK]);
                pending.drain(..CHUNK);
            }
            if done {
                if !pending.is_empty() {
                    hear(&pending);
                }
                return client.Stop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 真的开一秒麦克风，只数收到多少声音，听到什么马上扔掉。
    #[test]
    #[ignore = "会打开麦克风"]
    fn the_microphone_gives_24_khz() {
        let began = Instant::now();
        let (tell, told) = mpsc::channel();
        let mic = Mic::open(move |sound| tell.send((sound.len(), loudness(sound))).unwrap()).unwrap();
        println!("打开用了 {:?}", began.elapsed());
        thread::sleep(Duration::from_secs(1));
        mic.finish();
        let pieces: Vec<(usize, f32)> = told.iter().collect();
        let total: usize = pieces.iter().map(|(len, _)| len).sum();
        println!("一共 {total} 个采样，最响 {:.2}", pieces.iter().map(|(_, l)| *l).fold(0.0, f32::max));
        assert!((22_000..=32_000).contains(&total), "{total}");
    }
}
