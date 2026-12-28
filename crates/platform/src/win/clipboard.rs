//! 剪贴板：完整保存、先承诺后给内容、确认目标读走了再还原。
//!
//! “承诺”用的是 Windows 的延迟提供：放上剪贴板的只是一个格式名，
//! 有程序来取时系统发 `WM_RENDERFORMAT`，我们这时才给文字。这条消息就是读取回执。
//!
//! 做法移植自 Handy 的 `paste_tx`（MIT，见 THIRD_PARTY_NOTICES.md），改了三处：
//! - 看是谁来取。不是目标软件就不给，承诺继续有效，回执不会被剪贴板管理器提前用掉。
//! - 没等到回执就不还原旧内容，把英文留在剪贴板上，晚到的粘贴也不会贴出旧内容。
//! - 图元文件和 OLE 私有格式里存的是句柄，按字节复制会坏，单独处理或跳过。

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_SUCCESS, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, SetLastError, WPARAM};
use windows::Win32::Graphics::Gdi::{CopyEnhMetaFileW, DeleteEnhMetaFile, DeleteObject, HBITMAP, HENHMETAFILE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW, GetClipboardOwner,
    GetClipboardSequenceNumber, GetOpenClipboardWindow, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{
    CopyImage, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowThreadProcessId, HWND_MESSAGE, IMAGE_BITMAP,
    LR_CREATEDIBSECTION, MSG, MsgWaitForMultipleObjects, PM_NOREMOVE, PM_QS_SENDMESSAGE, PM_REMOVE, PeekMessageW, PostMessageW,
    QS_ALLINPUT, RegisterClassW, WM_DESTROYCLIPBOARD, WM_NULL, WM_RENDERALLFORMATS, WM_RENDERFORMAT, WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR, w};

const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_DIB: u32 = 8;
const CF_PALETTE: u32 = 9;
const CF_UNICODETEXT: u32 = 13;
const CF_ENHMETAFILE: u32 = 14;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

/// 单个格式超过这个大小就不保存。一亿像素的图片约 400 MB，也放得下。
const MAX_FORMAT_BYTES: usize = 512 * 1024 * 1024;
/// 别的程序正占着剪贴板时，最多等这么久。
const OPEN_TIMEOUT: Duration = Duration::from_millis(500);
/// 写回之后放回原内容时多等一会儿：放不回去，用户就丢了东西。
const RESTORE_TIMEOUT: Duration = Duration::from_secs(3);
/// 目标读走之后再等这么久才还原：有的软件一次粘贴会读好几遍。
pub const QUIET: Duration = Duration::from_millis(300);
/// 文字已经交给别的程序时，目标再来读我们不会知道，只能按下粘贴键后等这么久。
const UNSEEN: Duration = Duration::from_millis(1500);
/// 收尾时打不开剪贴板，就在后台接着试这么久。
const KEEP_TRYING: Duration = Duration::from_secs(60);

/// 拒绝外人这么多次以后，就不再拒绝。
const MAX_REFUSALS: usize = 50;

/// 剪贴板变化计数，任何程序写入都会让它变大。
pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

// ---------------------------------------------------------------- 打开与读写

struct Open;

impl Open {
    fn new(owner: Option<HWND>) -> Result<Self, String> {
        Self::within(owner, OPEN_TIMEOUT)
    }

    fn within(owner: Option<HWND>, limit: Duration) -> Result<Self, String> {
        let deadline = Instant::now() + limit;
        loop {
            match unsafe { OpenClipboard(owner) } {
                Ok(()) => return Ok(Self),
                Err(e) if Instant::now() >= deadline => {
                    let holder = match reader() {
                        0 => "查不出是谁".into(),
                        pid => format!("{} #{pid}", crate::target::app_name(pid)),
                    };
                    return Err(format!("剪贴板一直被占用（{holder}）：{e}"));
                }
                Err(_) => {
                    // 占着剪贴板的程序可能正在等我们兑现承诺。不接它的消息，两边会互相等。
                    // 这样取只处理别的程序直接发来的消息，不动排队的消息。
                    let mut message = MSG::default();
                    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE) };
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// 把字节放进剪贴板。剪贴板必须已经打开。
unsafe fn put_bytes(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else {
            return false;
        };
        let at = GlobalLock(memory) as *mut u8;
        if at.is_null() {
            let _ = GlobalFree(Some(memory));
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
        let _ = GlobalUnlock(memory);
        // 成功后内存归系统所有。
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_err() {
            let _ = GlobalFree(Some(memory));
            return false;
        }
        true
    }
}

unsafe fn put_text(text: &str) -> bool {
    let wide: Vec<u16> = to_crlf(text).encode_utf16().chain([0]).collect();
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
    unsafe { put_bytes(CF_UNICODETEXT, bytes) }
}

unsafe fn get_bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(memory);
        if size == 0 || size > MAX_FORMAT_BYTES {
            return None;
        }
        let at = GlobalLock(memory) as *const u8;
        if at.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(at, size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// 登记了格式，主人却说没有内容：取到空句柄，但没有出错。剪贴板必须已经打开。
/// 拖了很久才给空的不算，那多半是主人卡住了，内容其实是有的。
unsafe fn has_no_value(format: u32) -> bool {
    let began = Instant::now();
    unsafe {
        SetLastError(ERROR_SUCCESS);
        GetClipboardData(format).is_err() && GetLastError() == ERROR_SUCCESS && began.elapsed() < OPEN_TIMEOUT
    }
}

/// Windows 软件约定换行是 CRLF。
fn to_crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n")
}

fn registered(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

fn format_name(format: u32) -> String {
    let mut buffer = [0u16; 128];
    let length = unsafe { GetClipboardFormatNameW(format, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// 让剪贴板历史、云同步和管理器别记录这次内容。Chrome 无痕窗口用的也是这几个标记。
const PRIVATE_MARKS: [(&str, u32); 3] =
    [("ExcludeClipboardContentFromMonitorProcessing", 1), ("CanIncludeInClipboardHistory", 0), ("CanUploadToCloudClipboard", 0)];

/// 已经有的标记不动，那是原程序自己的意思。
unsafe fn put_private_marks() {
    for (name, value) in PRIVATE_MARKS {
        let format = registered(name);
        unsafe {
            if IsClipboardFormatAvailable(format).is_err() {
                put_bytes(format, &value.to_ne_bytes());
            }
        }
    }
}

/// 读出剪贴板里的文字。
pub fn text() -> Option<String> {
    let _open = Open::new(None).ok()?;
    let bytes = unsafe { get_bytes(CF_UNICODETEXT) }?;
    let wide: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_ne_bytes(*pair)).take_while(|unit| *unit != 0).collect();
    Some(String::from_utf16_lossy(&wide))
}

/// 有的编辑器在没有选中文字时，复制会给出整行，并在自己的格式里注明。
/// VS Code 一类写在网页格式里；Visual Studio 和 Notepad++ 一类放一个空的标记。
pub fn copied_without_selection() -> bool {
    // 先打开再看：对方写到一半时，标记可能还没放上来。
    let Ok(_open) = Open::new(None) else {
        return false;
    };
    let has = |name: &str| unsafe { IsClipboardFormatAvailable(registered(name)) }.is_ok();
    if has("VisualStudioEditorOperationsLineCutCopyClipboardTag") || has("MSDEVLineSelect") {
        return true;
    }
    let format = registered("Chromium Web Custom MIME Data Format");
    let needle: Vec<u8> = "\"isFromEmptySelection\":true".encode_utf16().flat_map(u16::to_ne_bytes).collect();
    unsafe { get_bytes(format) }.is_some_and(|bytes| bytes.windows(needle.len()).any(|part| part == needle))
}

/// 放一段普通文字，用作“已复制，请粘贴”的兜底。
pub fn copy(text: &str) -> Result<(), String> {
    on_own_window(|window| {
        let _open = Open::new(Some(window))?;
        unsafe { replace_with_text(text) }
    })
}

/// 现在的内容是哪个进程放的。查不出时是 0。
pub fn owner() -> u32 {
    let mut pid = 0;
    if let Ok(window) = unsafe { GetClipboardOwner() } {
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    }
    pid
}

/// 这一刻有没有别的程序占着剪贴板。
pub fn is_held() -> bool {
    match unsafe { OpenClipboard(None) } {
        Ok(()) => {
            drop(Open);
            false
        }
        Err(_) => true,
    }
}

/// 等到剪贴板连续 `quiet` 这么久没人占着，返回一共等了多久。等不到时是 `None`。
///
/// 剪贴板一变，远程控制、数据防泄漏、剪贴板工具都会赶来读，有的一占就是一秒。
/// 这时让目标去读或写，它会悄悄失败：什么也没贴上，或者什么也没复制到。
pub fn wait_until_calm(quiet: Duration, limit: Duration) -> Option<Duration> {
    let began = Instant::now();
    let mut calm_since = None;
    loop {
        if is_held() {
            calm_since = None;
        } else if calm_since.get_or_insert_with(Instant::now).elapsed() >= quiet {
            return Some(began.elapsed());
        }
        if began.elapsed() >= limit {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

// ---------------------------------------------------------------- 保存与还原

enum Saved {
    Bytes(Vec<u8>),
    Bitmap(HBITMAP),
    EnhancedMetafile(HENHMETAFILE),
}

/// 剪贴板里原来的全部内容。
pub struct Snapshot {
    formats: Vec<(u32, Saved)>,
    /// 没能保存的格式，还原后会缺。
    pub lost: Vec<String>,
    /// 缺的是要紧的内容：文字、图片，或者附件这类只有原程序才给得出的文件。
    /// 这时不能清空剪贴板，清了就找不回来。
    pub irreplaceable: bool,
    /// 保存那一刻的变化计数。
    at: u32,
}

/// 少了这些格式，用户能不能察觉到丢了东西。
fn matters(all: &[u32], lost: &[u32], saved: usize, virtual_files: bool) -> bool {
    const ESSENTIAL: [u32; 5] = [CF_BITMAP, CF_DIB, CF_DIBV5, CF_UNICODETEXT, CF_HDROP];
    // 附件、压缩包里的文件：剪贴板上只有清单，内容要向原程序要。普通文件另有 CF_HDROP，不受影响。
    (virtual_files && !all.contains(&CF_HDROP)) || lost.iter().any(|format| ESSENTIAL.contains(format)) || (saved == 0 && !lost.is_empty())
}

// SAFETY: 里面的 GDI 句柄只归这个快照所有，GDI 对象可以跨线程使用。
unsafe impl Send for Snapshot {}

impl Snapshot {
    /// 用现成的字节拼一份内容，给测试用。
    pub fn of(formats: Vec<(u32, Vec<u8>)>) -> Self {
        Self {
            formats: formats.into_iter().map(|(format, bytes)| (format, Saved::Bytes(bytes))).collect(),
            lost: Vec::new(),
            irreplaceable: false,
            at: sequence(),
        }
    }

    pub fn take() -> Result<Self, String> {
        on_own_window(|window| Self::take_with(window, OPEN_TIMEOUT))
    }

    /// 同 `take`，但别人占着剪贴板时多等一会儿。
    pub fn take_patiently() -> Result<Self, String> {
        on_own_window(|window| Self::take_with(window, RESTORE_TIMEOUT))
    }

    fn take_with(window: HWND, limit: Duration) -> Result<Self, String> {
        let _open = Open::within(Some(window), limit)?;
        let mut all = Vec::new();
        let mut format = 0;
        loop {
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            all.push(format);
        }
        let has_dib = all.contains(&CF_DIB) || all.contains(&CF_DIBV5);
        let has_enhanced = all.contains(&CF_ENHMETAFILE);
        let mut formats = Vec::new();
        let mut lost = Vec::new();
        for &format in &all {
            let saved = match format {
                // 系统能从 DIB、增强图元文件自动转出来，不用存。
                CF_BITMAP if has_dib => continue,
                CF_METAFILEPICT if has_enhanced => continue,
                CF_BITMAP => unsafe { GetClipboardData(format) }
                    .and_then(|h| unsafe { CopyImage(h, IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION) })
                    .ok()
                    .map(|h| Saved::Bitmap(HBITMAP(h.0))),
                CF_ENHMETAFILE => unsafe { GetClipboardData(format) }
                    .ok()
                    .map(|h| unsafe { CopyEnhMetaFileW(HENHMETAFILE(h.0), PCWSTR::null()) })
                    .filter(|h| !h.is_invalid())
                    .map(Saved::EnhancedMetafile),
                // 句柄或只对原程序有意义的格式：0x80 起是显示专用和自绘，0x200 起是私有和 GDI 对象。
                CF_METAFILEPICT | CF_PALETTE | 0x80..=0x8E | 0x200..=0x3FF => None,
                _ => {
                    // OLE 用这两个格式指向原程序里的对象，换了主人就失效；其余格式照常可用。
                    let name = format_name(format);
                    if matches!(name.as_str(), "DataObject" | "Ole Private Data") {
                        continue;
                    }
                    let bytes = unsafe { get_bytes(format) };
                    // 有的格式只登记了名字，没有内容：资源管理器的 EnterpriseDataProtectionId、
                    // WPS 的 Native 和 ObjectLink。没有东西可存，也就不算丢。
                    if bytes.is_none() && unsafe { has_no_value(format) } {
                        continue;
                    }
                    bytes.map(Saved::Bytes)
                }
            };
            match saved {
                Some(saved) => formats.push((format, saved)),
                None => lost.push(format),
            }
        }
        let listed = ["FileGroupDescriptorW", "FileGroupDescriptor"].map(registered);
        let virtual_files = all.iter().any(|format| listed.contains(format));
        Ok(Self {
            irreplaceable: matters(&all, &lost, formats.len(), virtual_files),
            lost: lost
                .into_iter()
                .map(|format| match format_name(format) {
                    name if name.is_empty() => format!("#{format}"),
                    name => name,
                })
                .collect(),
            formats,
            // 有的内容是现取的，取完计数才变，所以最后再记。
            at: sequence(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.formats.is_empty() && self.lost.is_empty()
    }

    /// 每个格式的编号和字节，按编号排好，用来核对还原得对不对。
    /// 位图和图元文件只给编号，还原时加的标记不算。
    pub fn contents(&self) -> Vec<(u32, Option<&[u8]>)> {
        let marks = PRIVATE_MARKS.map(|(name, _)| registered(name));
        let mut contents: Vec<_> = self
            .formats
            .iter()
            .filter(|(format, _)| !marks.contains(format))
            .map(|(format, saved)| match saved {
                Saved::Bytes(bytes) => (*format, Some(bytes.as_slice())),
                _ => (*format, None),
            })
            .collect();
        contents.sort();
        contents
    }

    pub fn restore(self) -> Result<(), String> {
        on_own_window(move |window| self.restore_with(window))
    }

    fn restore_with(self, window: HWND) -> Result<(), String> {
        let _open = Open::within(Some(window), RESTORE_TIMEOUT)?;
        self.fill()
    }

    /// 放回去，并说明结果。剪贴板必须已经打开。
    fn put_back(self) -> Fate {
        let missing = self.lost.clone();
        match self.fill() {
            Ok(()) if missing.is_empty() => Fate::Restored,
            Ok(()) => Fate::RestoredWithout(missing),
            Err(e) => Fate::Failed(e),
        }
    }

    /// 清空剪贴板，放回保存的内容。剪贴板必须已经打开。
    fn fill(mut self) -> Result<(), String> {
        unsafe { EmptyClipboard() }.map_err(|e| format!("清不空剪贴板：{e}"))?;
        let mut failed = 0;
        let had_content = !self.formats.is_empty();
        for (format, saved) in self.formats.drain(..) {
            let done = unsafe {
                match saved {
                    Saved::Bytes(bytes) => put_bytes(format, &bytes),
                    Saved::Bitmap(bitmap) => {
                        let done = SetClipboardData(format, Some(HANDLE(bitmap.0))).is_ok();
                        if !done {
                            let _ = DeleteObject(bitmap.into());
                        }
                        done
                    }
                    Saved::EnhancedMetafile(file) => {
                        let done = SetClipboardData(format, Some(HANDLE(file.0))).is_ok();
                        if !done {
                            let _ = DeleteEnhMetaFile(Some(file));
                        }
                        done
                    }
                }
            };
            failed += usize::from(!done);
        }
        if had_content {
            // 用户第一次复制时已经记过历史了，放回去不用再记一次。
            unsafe { put_private_marks() };
        }
        if failed == 0 { Ok(()) } else { Err(format!("有 {failed} 种格式没能放回剪贴板")) }
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        for (_, saved) in self.formats.drain(..) {
            unsafe {
                match saved {
                    Saved::Bytes(_) => {}
                    Saved::Bitmap(bitmap) => drop(DeleteObject(bitmap.into())),
                    Saved::EnhancedMetafile(file) => drop(DeleteEnhMetaFile(Some(file))),
                }
            }
        }
    }
}

// ---------------------------------------------------------------- 承诺与回执

pub use crate::common::{Ending, Fate, Readers, Receipt, Settled};

/// 按下粘贴键的时刻。目标可能在按键后一毫秒内就来读，所以两个线程直接共享，不能靠消息传。
type Press = OnceLock<Instant>;

/// 怎么收尾；第二项是核对时替我们复制过的进程，剪贴板上是它们的内容也算我们的。
type Order = (Ending, Vec<u32>);

/// 已经放上剪贴板的英文。不调用 `finish` 就丢掉时，按有没有回执决定还原还是留着英文。
pub struct Promise {
    window: isize,
    press: Arc<Press>,
    receipt: Receiver<Receipt>,
    order: Sender<Order>,
    settled: Receiver<Settled>,
}

struct Pending {
    text: String,
    readers: Readers,
    press: Arc<Press>,
    first_read: Option<Instant>,
    /// 第一个来读的认得出是目标。
    sure: bool,
    /// 文字已经实实在在地放上去了，以后谁来读都不会再通知我们。
    spent: bool,
    refused: Vec<u32>,
    refusals: usize,
    served: Vec<u32>,
    lost_ownership: bool,
}

/// 对来取的程序怎么办。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Admission {
    /// 是目标，给。
    Welcome,
    /// 是外人，但拒绝太多次了，只好给。
    LastResort,
    Refuse,
}

impl Pending {
    fn admit(&self, pid: u32) -> Admission {
        let welcome = match &self.readers {
            Readers::Anyone => true,
            // 还没按粘贴键就来取的，一定不是目标在粘贴。
            Readers::Only(pids) => self.press.get().is_some() && (pid == 0 || pids.contains(&pid)),
        };
        if welcome {
            Admission::Welcome
        } else if self.refusals >= MAX_REFUSALS {
            // 有的管理器一有变化就读，重新承诺又算变化，会没完没了。
            // 拒绝太多次就给它，从此收不到回执，但目标一定拿得到英文。
            Admission::LastResort
        } else {
            Admission::Refuse
        }
    }

    /// 记下这次来取的结果。只有文字真的放上去了，才算目标读到。
    fn record(&mut self, pid: u32, admission: Admission, given: bool) {
        self.spent |= given;
        if admission != Admission::Welcome {
            self.refusals += 1;
            if !self.refused.contains(&pid) {
                self.refused.push(pid);
            }
        } else if given {
            if self.press.get().is_some() && self.first_read.is_none() {
                self.first_read = Some(Instant::now());
                self.sure = matches!(&self.readers, Readers::Only(pids) if pids.contains(&pid));
            }
            self.served.push(pid);
        }
    }
}

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

/// 过一会儿才还原的那一份。再次用到剪贴板之前要先让它还原，不然会把英文当成用户的内容存下来。
static OWED: Mutex<Option<(Sender<()>, Receiver<()>)>> = Mutex::new(None);

/// 上一次还欠着用户的内容，现在就放回去。
pub fn settle_up() {
    let owed = OWED.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((now, done)) = owed {
        let _ = now.send(());
        let _ = done.recv_timeout(RESTORE_TIMEOUT);
    }
}

impl Promise {
    /// 换上承诺，用户原来的内容 `original` 由它保管。
    ///
    /// 保存之后别人又写了新内容就不清空，重新保存再来。`copiers` 是刚替我们复制过的进程：
    /// 剪贴板上是它们放的内容，本来就要换掉，不算新内容。
    pub fn publish(text: &str, readers: Readers, original: Snapshot, copiers: Vec<u32>, patience: Duration) -> Result<Self, String> {
        let press = Arc::new(Press::default());
        let shared = press.clone();
        let (tell, receipt) = channel();
        let (order, orders) = channel();
        let (settle, settled) = channel();
        let (ready, is_ready) = channel();
        let text = text.to_owned();
        thread::Builder::new()
            .name("clipboard-promise".into())
            .spawn(move || {
                let wires = Wires { tell, orders, settle };
                serve(text, readers, original, copiers, patience, shared, &ready, &wires);
            })
            .map_err(|e| format!("开不了剪贴板线程：{e}"))?;
        let window = is_ready.recv().map_err(|_| "剪贴板线程意外退出")??;
        Ok(Self { window, press, receipt, order, settled })
    }

    /// 剪贴板上还是我们放的英文，没有被别人换掉。
    pub fn is_up(&self) -> bool {
        unsafe { GetClipboardOwner() }.is_ok_and(|owner| owner.0 as isize == self.window)
    }

    /// 在按下粘贴键之前调用：只有这之后的读取才算数。
    pub fn pressing(&self) {
        let _ = self.press.set(Instant::now());
    }

    /// 等目标来读，或者等到不耐烦为止。剪贴板先不动，核对完再 `finish`。
    pub fn wait(&self) -> Receipt {
        self.receipt.recv().unwrap_or_default()
    }

    /// 收尾。`copiers`：核对时又让这些进程复制过，剪贴板上是它们放的内容也照样收尾。
    pub fn finish(self, ending: Ending, copiers: Vec<u32>) -> Settled {
        let _ = self.order.send((ending, copiers));
        // 叫醒正在等消息的线程。
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_NULL, WPARAM(0), LPARAM(0)) };
        self.settled
            .recv()
            .unwrap_or(Settled { refused: Vec::new(), served: Vec::new(), fate: Fate::Failed("剪贴板线程意外退出".into()) })
    }
}

struct Wires {
    tell: Sender<Receipt>,
    orders: Receiver<Order>,
    settle: Sender<Settled>,
}

#[allow(clippy::too_many_arguments)]
fn serve(
    text: String,
    readers: Readers,
    mut original: Snapshot,
    copiers: Vec<u32>,
    patience: Duration,
    press: Arc<Press>,
    ready: &Sender<Result<isize, String>>,
    wires: &Wires,
) {
    let result = with_window(|window| {
        PENDING.set(Some(Pending {
            text: text.clone(),
            readers,
            press: press.clone(),
            first_read: None,
            sure: false,
            spent: false,
            refused: Vec::new(),
            refusals: 0,
            served: Vec::new(),
            lost_ownership: false,
        }));
        let mut tries = 0;
        let failed = loop {
            match promise(window, original.at, &copiers) {
                Ok(true) => break None,
                // 保存之后又有了新内容。核对时刚复制过的不能重存，那会把原文当成用户的内容。
                Ok(false) if copiers.is_empty() && tries < 3 => {
                    tries += 1;
                    match Snapshot::take_with(window, OPEN_TIMEOUT) {
                        Ok(newer) if newer.irreplaceable => break Some(CHANGED.into()),
                        Ok(newer) => original = newer,
                        Err(e) => break Some(e),
                    }
                }
                Ok(false) => break Some(CHANGED.into()),
                Err(e) => {
                    // 已经清空了剪贴板的话，先把原来的放回去。
                    if is_ours(window, &[]) {
                        let _ = original.restore_with(window);
                    }
                    PENDING.set(None);
                    return drop(ready.send(Err(e)));
                }
            }
        };
        if let Some(e) = failed {
            PENDING.set(None);
            return drop(ready.send(Err(e)));
        }
        let _ = ready.send(Ok(window.0 as isize));
        watch(window, &text, original, patience, &press, wires);
        PENDING.set(None);
    });
    if let Err(e) = result {
        let _ = ready.send(Err(e));
    }
}

/// 剪贴板上有了用户的新内容，不能盖掉。
pub const CHANGED: &str = "剪贴板刚有了新内容，没有盖掉它";

/// 清空剪贴板，换上承诺。从保存到现在又有了新内容时，什么也不动，返回 `false`。
fn promise(window: HWND, saved_at: u32, copiers: &[u32]) -> Result<bool, String> {
    let open = Open::new(Some(window))?;
    let unchanged = if copiers.is_empty() {
        sequence() == saved_at
    } else {
        // 刚复制过，计数一定变了，改看是谁放的。
        matches!(owner(), pid if pid == 0 || copiers.contains(&pid)) || sequence() == saved_at
    };
    if !unchanged {
        return Ok(false);
    }
    unsafe {
        EmptyClipboard().map_err(|e| format!("清不空剪贴板：{e}"))?;
        put_private_marks();
        // 句柄给空就是承诺。成功时返回的也是空句柄，会被当成错误，所以要看错误码。
        SetLastError(ERROR_SUCCESS);
        if SetClipboardData(CF_UNICODETEXT, None).is_err() && GetLastError() != ERROR_SUCCESS {
            return Err(format!("放不上承诺：{:?}", GetLastError()));
        }
    }
    drop(open);
    // EmptyClipboard 会给上一个主人发 WM_DESTROYCLIPBOARD；如果上一个主人就是这个窗口，要清掉标记。
    PENDING.with_borrow_mut(|pending| {
        if let Some(pending) = pending {
            pending.lost_ownership = false;
        }
    });
    Ok(true)
}

/// 等消息，最多等这么久。
fn nap(limit: u32) {
    unsafe { MsgWaitForMultipleObjects(None, false, limit, QS_ALLINPUT) };
    pump();
}

fn pending<T>(look: impl FnOnce(&mut Pending) -> T) -> T {
    PENDING.with_borrow_mut(|pending| look(pending.as_mut().expect("承诺还在")))
}

fn watch(window: HWND, text: &str, original: Snapshot, patience: Duration, press: &Press, wires: &Wires) {
    // 第一步：等目标来读。没按粘贴键之前一直等，由调用者决定按不按。
    let mut order = None;
    loop {
        pump();
        match wires.orders.try_recv() {
            Ok(given) => order = Some(given),
            Err(TryRecvError::Disconnected) => order = Some((Ending::LeaveText, Vec::new())),
            Err(TryRecvError::Empty) => {}
        }
        let (read, sure, spent, lost) = pending(|p| (p.first_read, p.sure, p.spent, p.lost_ownership));
        let pressed = press.get().copied();
        let limit = if spent { UNSEEN } else { patience };
        let tired = pressed.is_some_and(|at| at.elapsed() >= limit);
        if order.is_some() || read.is_some() || lost || tired {
            let read_after = pressed.zip(read).map(|(from, to)| to - from);
            let _ = wires.tell.send(Receipt { read_after, sure, spent });
            break;
        }
        nap(10);
    }

    // 第二步：调用者去核对。这期间照样有问必答。
    let (ending, copiers) = order.unwrap_or_else(|| {
        loop {
            match wires.orders.try_recv() {
                Ok(given) => return given,
                Err(TryRecvError::Disconnected) if pending(|p| p.first_read.is_some()) => {
                    return (Ending::GiveBack, Vec::new());
                }
                Err(TryRecvError::Disconnected) => return (Ending::LeaveText, Vec::new()),
                Err(TryRecvError::Empty) => nap(10),
            }
        }
    });
    if ending == Ending::GiveBack {
        // 有的软件一次粘贴会读好几遍，读完再换。
        while pending(|p| !p.lost_ownership && p.first_read.is_some_and(|at| at.elapsed() < QUIET)) {
            nap(10);
        }
    }

    // 第三步：收尾。
    let (refused, served) = pending(|p| (std::mem::take(&mut p.refused), std::mem::take(&mut p.served)));
    let settle = |fate| wires.settle.send(Settled { refused, served, fate });
    if pending(|p| p.lost_ownership) && copiers.is_empty() {
        // 别人的内容，不用打开也知道不该动。
        let _ = settle(Fate::LeftAlone);
        return;
    }
    let mut original = Some(original);
    let mut close = |limit| {
        let open = Open::within(Some(window), limit)?;
        if !is_ours(window, &copiers) {
            return Ok(Fate::LeftAlone);
        }
        let fate = if ending == Ending::GiveBack {
            original.take().map_or(Fate::LeftAlone, Snapshot::put_back)
        } else {
            match unsafe { replace_with_text(text) } {
                Ok(()) => Fate::HoldsText,
                Err(e) => Fate::Failed(e),
            }
        };
        drop(open);
        Ok::<_, String>(fate)
    };
    match close(RESTORE_TIMEOUT) {
        Ok(fate) => {
            let later = match ending {
                Ending::GiveBackLater(after) if fate == Fate::HoldsText => Some(after),
                _ => None,
            };
            let debt = later.map(|after| (after, owe()));
            let _ = settle(fate);
            if let (Some((after, (now, _done))), Some(original)) = (debt, original.take()) {
                give_back_later(window, original, after, &now);
            }
        }
        Err(e) => {
            // 剪贴板一直打不开。先回话，再接着试：这一份没了，用户就丢了东西。
            let _ = settle(Fate::Failed(e));
            let began = Instant::now();
            while began.elapsed() < KEEP_TRYING && close(RESTORE_TIMEOUT).is_err() {
                pump();
            }
        }
    }
}

/// 剪贴板上的内容是我们放的，或者是核对时让 `copiers` 复制的。剪贴板必须已经打开，
/// 这时别人写不进来，看主人是谁才作数。不能看变化计数：拒绝外人、兑现承诺都可能让它变大。
fn is_ours(window: HWND, copiers: &[u32]) -> bool {
    unsafe { GetClipboardOwner() }.ok() == Some(window)
        || (!copiers.is_empty() && matches!(owner(), pid if pid == 0 || copiers.contains(&pid)))
}

/// 登记一笔欠账，返回“现在就还”的信号，和还完后丢掉就算通知的另一头。
fn owe() -> (Receiver<()>, Sender<()>) {
    let (hurry, now) = channel();
    let (done, is_done) = channel();
    *OWED.lock().unwrap_or_else(|e| e.into_inner()) = Some((hurry, is_done));
    (now, done)
}

/// 英文先留着给用户补贴，时候到了再换回原来的内容。期间有人写了新内容就不动。
fn give_back_later(window: HWND, original: Snapshot, after: Duration, now: &Receiver<()>) {
    // 刚才自己清空剪贴板时，也会收到“内容被换掉”的消息。
    pump();
    pending(|p| p.lost_ownership = false);
    let began = Instant::now();
    while began.elapsed() < after && now.try_recv() == Err(TryRecvError::Empty) {
        nap(50);
        if pending(|p| p.lost_ownership) {
            return;
        }
    }
    let Ok(_open) = Open::within(Some(window), RESTORE_TIMEOUT) else { return };
    if is_ours(window, &[]) {
        original.put_back();
    }
}

/// 清空剪贴板，换成普通文字。剪贴板必须已经打开。
unsafe fn replace_with_text(text: &str) -> Result<(), String> {
    unsafe { EmptyClipboard() }.map_err(|e| format!("清不空剪贴板：{e}"))?;
    if unsafe { put_text(text) } { Ok(()) } else { Err("写不进剪贴板".into()) }
}

/// 现在打开着剪贴板的是哪个进程。查不出时是 0。
fn reader() -> u32 {
    let mut pid = 0;
    if let Ok(window) = unsafe { GetOpenClipboardWindow() } {
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    }
    pid
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_RENDERFORMAT if w.0 as u32 == CF_UNICODETEXT => {
            let pid = reader();
            let Some((text, admission)) = PENDING.with_borrow(|pending| {
                let pending = pending.as_ref()?;
                Some((pending.text.clone(), pending.admit(pid)))
            }) else {
                return LRESULT(0);
            };
            // 来取的一方已经打开了剪贴板，这里直接放。
            let given = admission != Admission::Refuse && unsafe { put_text(&text) };
            if !given {
                // 当场重新承诺：没给成也会用掉原来那份，目标再来就没有了。
                let _ = unsafe { SetClipboardData(CF_UNICODETEXT, None) };
            }
            PENDING.with_borrow_mut(|pending| {
                if let Some(pending) = pending {
                    pending.record(pid, admission, given);
                }
            });
            LRESULT(0)
        }
        // 收尾时总会先换掉承诺，窗口销毁时不会再欠内容。
        WM_RENDERALLFORMATS => LRESULT(0),
        WM_DESTROYCLIPBOARD => {
            // 自己清空时也会收到。`watch` 在动手清空前就读过这个标记了。
            PENDING.with(|pending| {
                if let Ok(mut pending) = pending.try_borrow_mut()
                    && let Some(pending) = pending.as_mut()
                {
                    pending.lost_ownership = true;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

fn pump() {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&message) };
    }
}

/// 在一个临时的隐藏窗口上干活。剪贴板的主人必须是窗口。
fn with_window<T>(work: impl FnOnce(HWND) -> T) -> Result<T, String> {
    const CLASS: PCWSTR = w!("JupenClipboard");
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        // 重复注册会失败，不要紧。
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() });
        let window = CreateWindowExW(
            Default::default(),
            CLASS,
            CLASS,
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        )
        .map_err(|e| format!("建不了剪贴板窗口：{e}"))?;
        let result = work(window);
        let _ = DestroyWindow(window);
        Ok(result)
    }
}

fn on_own_window<T>(work: impl FnOnce(HWND) -> Result<T, String>) -> Result<T, String> {
    with_window(work)?
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: u32 = 10;
    const STRANGER: u32 = 20;

    #[test]
    fn only_losses_the_user_would_notice_stop_us() {
        const OTHER: u32 = 0xC123;
        // 附件只有清单，没有真文件。
        assert!(matters(&[OTHER], &[], 1, true));
        // 资源管理器复制的普通文件也带清单，但另有路径，能放回去。
        assert!(!matters(&[OTHER, CF_HDROP], &[], 2, true));
        // 图片存不下来；只有一种格式，还没存下来。
        assert!(matters(&[CF_DIB, OTHER], &[CF_DIB], 1, false));
        assert!(matters(&[OTHER], &[OTHER], 0, false));
        // 文字在，只少了调色板或软件自己的格式；剪贴板本来就是空的。
        assert!(!matters(&[CF_UNICODETEXT, CF_PALETTE], &[CF_PALETTE], 1, false));
        assert!(!matters(&[], &[], 0, false));
    }

    fn pending(readers: Readers, pressed: bool) -> Pending {
        let press = Arc::new(Press::default());
        if pressed {
            let _ = press.set(Instant::now());
        }
        Pending {
            text: "hi".into(),
            readers,
            press,
            first_read: None,
            sure: false,
            spent: false,
            refused: Vec::new(),
            refusals: 0,
            served: Vec::new(),
            lost_ownership: false,
        }
    }

    #[test]
    fn only_the_target_is_served_and_only_after_the_paste_key() {
        let before = pending(Readers::Only(vec![TARGET]), false);
        for pid in [TARGET, STRANGER, 0] {
            assert_eq!(before.admit(pid), Admission::Refuse);
        }
        let after = pending(Readers::Only(vec![TARGET]), true);
        assert_eq!(after.admit(TARGET), Admission::Welcome);
        assert_eq!(after.admit(0), Admission::Welcome);
        assert_eq!(after.admit(STRANGER), Admission::Refuse);
    }

    #[test]
    fn text_that_never_reached_the_clipboard_is_not_a_receipt() {
        let mut pending = pending(Readers::Only(vec![TARGET]), true);
        pending.record(TARGET, Admission::Welcome, false);
        assert!(pending.first_read.is_none() && pending.served.is_empty());
        pending.record(TARGET, Admission::Welcome, true);
        assert!(pending.first_read.is_some() && pending.sure);
        assert_eq!(pending.served, [TARGET]);
    }

    #[test]
    fn an_unknown_reader_counts_but_is_not_sure() {
        let mut pending = pending(Readers::Only(vec![TARGET]), true);
        pending.record(0, Admission::Welcome, true);
        assert!(pending.first_read.is_some() && !pending.sure);
    }

    #[test]
    fn text_handed_over_before_the_paste_key_leaves_no_receipt() {
        let mut pending = pending(Readers::Anyone, false);
        pending.record(STRANGER, Admission::Welcome, true);
        assert!(pending.first_read.is_none() && pending.spent);
    }

    #[test]
    fn a_pushy_stranger_gets_the_text_in_the_end_but_never_counts_as_the_target() {
        let mut pending = pending(Readers::Only(vec![TARGET]), true);
        for _ in 0..MAX_REFUSALS {
            assert_eq!(pending.admit(STRANGER), Admission::Refuse);
            pending.record(STRANGER, Admission::Refuse, false);
        }
        assert_eq!(pending.admit(STRANGER), Admission::LastResort);
        pending.record(STRANGER, Admission::LastResort, true);
        assert_eq!(pending.refused, [STRANGER]);
        assert!(pending.first_read.is_none() && pending.served.is_empty() && pending.spent);
    }
}
