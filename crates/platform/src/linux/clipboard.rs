//! 剪贴板。英文贴完就把用户原来的内容放回去。
//!
//! X 的剪贴板里不存东西：谁复制的，谁一直答应着，有人来贴才当场给。所以谁来读过我们都知道，
//! 用户原来的内容放回去以后，也要由我们一直答应到有人复制新的为止。

use std::collections::HashSet;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::ReplyError;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, SelectionRequestEvent, Timestamp, Window, WindowClass,
};

use crate::system::x::{X, next_event, on_wayland};

pub use crate::common::{Ending, Fate, Readers, Receipt, Settled};
pub use crate::later::{CHANGED, copied_for_us, settle_up};
use crate::later::{give_back_later, still};

/// 目标读走以后，再等它把剪贴板用完。
pub const QUIET: Duration = Duration::from_millis(100);
/// 别的程序迟迟不把内容交出来时，一种格式最多等这么久。
const ONE_FORMAT: Duration = Duration::from_millis(600);
/// 保存用户的内容，一共最多花这么久。表格软件一次给出二十来种格式，图片那几种很慢。
const ALL_FORMATS: Duration = Duration::from_millis(1500);

/// 一种格式的内容。数据原样保存，不管它是什么。
#[derive(Clone, Debug, PartialEq, Eq)]
struct Format {
    target: Atom,
    kind: Atom,
    /// 一项几位：8、16 或 32。
    bits: u8,
    data: Vec<u8>,
}

/// 贴的时候，谁来读过。
#[derive(Debug, Default)]
struct Reads {
    pressed: Option<Instant>,
    /// 按下粘贴键以后，过了多久目标来读。
    after: Option<Duration>,
    sure: bool,
    served: Vec<u32>,
    refused: Vec<u32>,
}

struct Watch {
    readers: Readers,
    reads: Mutex<Reads>,
    changed: Condvar,
}

impl Watch {
    fn reads(&self) -> MutexGuard<'_, Reads> {
        self.reads.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    /// 能不能给这个进程，顺便记下来。查不出是谁的也给。
    fn allow(&self, pid: Option<u32>) -> bool {
        let known = match (&self.readers, pid) {
            // Wayland 程序来读，是桌面替它传的话，看不出是谁。
            (Readers::Only(pids), Some(pid)) if !on_wayland() || pids.contains(&pid) => Some(pids.contains(&pid)),
            _ => None,
        };
        let mut reads = self.reads();
        if known == Some(false) {
            reads.refused.extend(pid);
            return false;
        }
        reads.served.push(pid.unwrap_or(0));
        if let Some(pressed) = reads.pressed {
            reads.after.get_or_insert(pressed.elapsed());
            reads.sure |= known == Some(true);
            self.changed.notify_all();
        }
        true
    }
}

/// 交给剪贴板线程的事。只能由它来占：谁占的，要内容的消息就发给谁。
enum Task {
    /// 把这些内容放上去。回答是第几次内容。
    Offer(Vec<Format>, Option<Arc<Watch>>, Sender<Option<isize>>),
    /// 把放着的内容也当成“选中的文字”，或者不再当。
    Picked(bool, Sender<bool>),
}

/// 剪贴板的内容换了几次。
static TURN: AtomicIsize = AtomicIsize::new(0);

/// 剪贴板线程，和叫醒它的办法。
struct Keeper {
    tasks: Mutex<Sender<Task>>,
    window: Window,
}

fn keeper() -> Option<&'static Keeper> {
    static KEEPER: OnceLock<Option<Keeper>> = OnceLock::new();
    KEEPER
        .get_or_init(|| {
            let x = X::connect()?;
            let window = x.box_window().ok()?;
            x.conn.xfixes_query_version(5, 0).ok()?.reply().ok()?;
            x.conn.xfixes_select_selection_input(window, x.atoms.CLIPBOARD, SelectionEventMask::SET_SELECTION_OWNER).ok()?.check().ok()?;
            let (tasks, inbox) = mpsc::channel();
            thread::spawn(move || keep(&x, window, &inbox));
            Some(Keeper { tasks: Mutex::new(tasks), window })
        })
        .as_ref()
}

/// 放上新内容。返回时已经轮到我们答应了。
fn offer(formats: Vec<Format>, watch: Option<Arc<Watch>>) -> Option<isize> {
    hand(|done| Task::Offer(formats, watch, done))?
}

fn hand<T>(task: impl FnOnce(Sender<T>) -> Task) -> Option<T> {
    let (keeper, x) = (keeper()?, X::shared()?);
    let (done, answer) = mpsc::channel();
    keeper.tasks.lock().unwrap_or_else(|broken| broken.into_inner()).send(task(done)).ok()?;
    // 它在等 X 的消息，所以用一条 X 消息叫醒它。
    let wake = ClientMessageEvent::new(32, keeper.window, x.atoms.JUPEN_WAKE, [0u32; 5]);
    x.conn.send_event(false, keeper.window, EventMask::NO_EVENT, wake).ok()?;
    x.conn.flush().ok()?;
    answer.recv_timeout(Duration::from_secs(2)).ok()
}

fn keep(x: &X, window: Window, inbox: &Receiver<Task>) {
    let mut held: Option<(Vec<Format>, Option<Arc<Watch>>, Timestamp)> = None;
    while let Some(event) = next_event(&x.conn, None) {
        match event {
            Event::XfixesSelectionNotify(change) => {
                TURN.fetch_add(1, Ordering::AcqRel);
                if change.owner != window {
                    held = None;
                }
            }
            Event::SelectionRequest(request) => {
                let given = held.as_ref().is_some_and(|(formats, watch, since)| x.give(&request, formats, watch.as_deref(), *since));
                let property = if given { answer_at(&request) } else { AtomEnum::NONE.into() };
                let reply = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: request.time,
                    requestor: request.requestor,
                    selection: request.selection,
                    target: request.target,
                    property,
                };
                let _ = x.conn.send_event(false, request.requestor, EventMask::NO_EVENT, reply);
                let _ = x.conn.flush();
            }
            Event::ClientMessage(message) if message.type_ == x.atoms.JUPEN_WAKE => {
                for task in inbox.try_iter() {
                    match task {
                        Task::Offer(formats, watch, done) => {
                            let since = x.take_over(window);
                            if let Some(since) = since {
                                held = Some((formats, watch, since));
                            }
                            let _ = done.send(since.map(|_| TURN.load(Ordering::Acquire)));
                        }
                        Task::Picked(ours, done) => {
                            let _ = done.send(x.own_picked(window, ours).is_some());
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// 老程序不说把内容放哪，就放在和格式同名的地方。
fn answer_at(request: &SelectionRequestEvent) -> Atom {
    if request.property == u32::from(AtomEnum::NONE) { request.target } else { request.property }
}

impl X {
    /// 看不见的小窗口，收发剪贴板都要有一个。
    fn box_window(&self) -> Result<Window, ReplyError> {
        let window = self.conn.generate_id().map_err(|_| ReplyError::ConnectionError(x11rb::errors::ConnectionError::UnknownError))?;
        let wants = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.conn.create_window(0, window, self.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &wants)?.check()?;
        Ok(window)
    }

    /// 从现在起，剪贴板由我们答应。返回系统记下的时刻。
    fn take_over(&self, window: Window) -> Option<Timestamp> {
        self.conn.set_selection_owner(window, self.atoms.CLIPBOARD, x11rb::CURRENT_TIME).ok()?.check().ok()?;
        let until = Some(Instant::now() + Duration::from_secs(1));
        loop {
            match next_event(&self.conn, until)? {
                Event::XfixesSelectionNotify(change) => {
                    TURN.fetch_add(1, Ordering::AcqRel);
                    if change.owner == window {
                        return Some(change.selection_timestamp);
                    }
                }
                // 这一小会儿里来要旧内容的，让它再问一次。
                Event::SelectionRequest(request) => {
                    let mut refusal = SelectionNotifyEvent { property: AtomEnum::NONE.into(), ..SelectionNotifyEvent::default() };
                    refusal.response_type = SELECTION_NOTIFY_EVENT;
                    (refusal.time, refusal.requestor) = (request.time, request.requestor);
                    (refusal.selection, refusal.target) = (request.selection, request.target);
                    let _ = self.conn.send_event(false, request.requestor, EventMask::NO_EVENT, refusal);
                }
                _ => {}
            }
        }
    }

    /// 占住“选中的文字”，或者放开。别的程序占着时不用放。
    fn own_picked(&self, window: Window, ours: bool) -> Option<()> {
        let picked = AtomEnum::PRIMARY.into();
        if !ours && self.conn.get_selection_owner(picked).ok()?.reply().ok()?.owner != window {
            return Some(());
        }
        self.conn.set_selection_owner(if ours { window } else { x11rb::NONE }, picked, x11rb::CURRENT_TIME).ok()?.check().ok()
    }

    /// 有人来要一种格式。给了返回 `true`。
    fn give(&self, request: &SelectionRequestEvent, formats: &[Format], watch: Option<&Watch>, since: Timestamp) -> bool {
        let (to, at, a) = (request.requestor, answer_at(request), &self.atoms);
        let numbers = |kind: AtomEnum, numbers: &[u32]| {
            let data: Vec<u8> = numbers.iter().flat_map(|number| number.to_ne_bytes()).collect();
            self.conn
                .change_property(PropMode::REPLACE, to, at, kind, 32, numbers.len() as u32, &data)
                .is_ok_and(|sent| sent.check().is_ok())
        };
        if request.target == a.TARGETS {
            let mut all = vec![a.TARGETS, a.TIMESTAMP];
            all.extend(formats.iter().map(|format| format.target));
            return numbers(AtomEnum::ATOM, &all);
        }
        if request.target == a.TIMESTAMP {
            return numbers(AtomEnum::INTEGER, &[since]);
        }
        let Some(format) = formats.iter().find(|format| format.target == request.target) else { return false };
        if watch.is_some_and(|watch| !watch.allow(self.pid(to))) {
            return false;
        }
        let count = format.data.len() as u32 / u32::from(format.bits / 8);
        let sent = self.conn.change_property(PropMode::REPLACE, to, at, format.kind, format.bits, count, &format.data);
        sent.is_ok_and(|sent| sent.check().is_ok())
    }
}

/// 向现在答应着剪贴板的程序要内容。
struct Asker {
    x: X,
    window: Window,
}

impl Asker {
    fn new() -> Option<Self> {
        let x = X::connect()?;
        let window = x.box_window().ok()?;
        Some(Self { x, window })
    }

    fn owner(&self) -> Option<Window> {
        let owner = self.x.conn.get_selection_owner(self.x.atoms.CLIPBOARD).ok()?.reply().ok()?.owner;
        (owner != 0).then_some(owner)
    }

    fn get(&self, selection: Atom, target: Atom, until: Instant) -> Option<Format> {
        let (conn, place) = (&self.x.conn, self.x.atoms.JUPEN_BOX);
        conn.convert_selection(self.window, selection, target, place, x11rb::CURRENT_TIME).ok()?;
        conn.flush().ok()?;
        loop {
            match next_event(conn, Some(until))? {
                Event::SelectionNotify(answer) if answer.target == target => {
                    if answer.property == u32::from(AtomEnum::NONE) {
                        return None;
                    }
                    break;
                }
                _ => {}
            }
        }
        let first = self.collect()?;
        if first.0 != self.x.atoms.INCR {
            let (kind, bits, data) = first;
            return Some(Format { target, kind, bits, data });
        }
        // 太大的分几次给：每收走一份，对方再放下一份，最后放一份空的。
        let mut whole = Format { target, kind: 0, bits: 8, data: Vec::new() };
        loop {
            match next_event(conn, Some(until))? {
                Event::PropertyNotify(change) if change.atom == place && change.state == Property::NEW_VALUE => {
                    let (kind, bits, data) = self.collect()?;
                    if data.is_empty() {
                        return Some(whole);
                    }
                    (whole.kind, whole.bits) = (kind, bits);
                    whole.data.extend(data);
                }
                _ => {}
            }
        }
    }

    fn collect(&self) -> Option<(Atom, u8, Vec<u8>)> {
        let asked = self.x.conn.get_property(true, self.window, self.x.atoms.JUPEN_BOX, AtomEnum::ANY, 0, u32::MAX / 4);
        let got = asked.ok()?.reply().ok()?;
        Some((got.type_, got.format.max(8), got.value))
    }

    fn text(&self, selection: Atom) -> Option<String> {
        let a = &self.x.atoms;
        [a.UTF8_STRING, a.PLAIN_UTF8].into_iter().find_map(|target| {
            let got = self.get(selection, target, Instant::now() + ONE_FORMAT)?;
            Some(String::from_utf8_lossy(&got.data).trim_end_matches('\0').to_owned())
        })
    }
}

/// 内容每换一次，这个数就变一次。
pub fn sequence() -> isize {
    let _ = keeper();
    TURN.load(Ordering::Acquire)
}

pub fn text() -> Option<String> {
    let asker = Asker::new()?;
    asker.text(asker.x.atoms.CLIPBOARD)
}

/// 用鼠标选中的文字，不用复制就有。`pids`：只认这些程序里选中的。
pub fn picked(pids: &[u32]) -> Option<String> {
    let asker = Asker::new()?;
    let owner = asker.x.conn.get_selection_owner(AtomEnum::PRIMARY.into()).ok()?.reply().ok()?.owner;
    if owner == 0 || !asker.x.pid(owner).is_some_and(|pid| pids.contains(&pid)) {
        return None;
    }
    asker.text(AtomEnum::PRIMARY.into())
}

/// 像用户自己复制的那样放上去，一直留着。
pub fn copy(text: &str) -> Result<(), String> {
    settle_up();
    write(text, None).map(|_| ())
}

/// `watch`：贴完就收走的，看着谁来读，也请剪贴板工具别记进历史。
fn write(text: &str, watch: Option<Arc<Watch>>) -> Result<isize, String> {
    let x = X::shared().ok_or("连不上 X 服务器")?;
    let a = &x.atoms;
    let format = |target: Atom, data: &[u8]| Format { target, kind: target, bits: 8, data: data.to_vec() };
    let mut formats: Vec<Format> =
        [a.UTF8_STRING, a.PLAIN_UTF8, a.PLAIN, AtomEnum::STRING.into(), a.TEXT].map(|target| format(target, text.as_bytes())).into();
    if watch.is_some() {
        formats.push(format(a.SECRET_HINT, b"secret"));
    }
    offer(formats, watch).ok_or_else(|| "写不进剪贴板".into())
}

/// 把现在答应着的内容也当成“选中的文字”：老式终端只贴得了它。
pub fn also_as_picked() -> bool {
    hand(|done| Task::Picked(true, done)) == Some(true)
}

/// 要退出了：我们一走，放回去的内容也就没了。请剪贴板管理器存一份。没有管理器的桌面，只能这样了。
pub fn hand_over() {
    let ours = || keeper().filter(|keeper| Asker::new().and_then(|asker| asker.owner()) == Some(keeper.window));
    let Some(x) = ours().and_then(|_| X::connect()) else { return };
    let ask = || {
        let window = x.box_window().ok()?;
        x.conn.convert_selection(window, x.atoms.CLIPBOARD_MANAGER, x.atoms.SAVE_TARGETS, x.atoms.JUPEN_BOX, x11rb::CURRENT_TIME).ok()?;
        x.conn.flush().ok()?;
        let until = Some(Instant::now() + Duration::from_secs(1));
        while !matches!(next_event(&x.conn, until)?, Event::SelectionNotify(_)) {}
        Some(())
    };
    let _ = ask();
}

/// 剪贴板没人抢，不用等。
pub fn wait_until_calm(_quiet: Duration, _limit: Duration) -> Option<Duration> {
    Some(Duration::ZERO)
}

/// 用户原来的内容。
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    formats: Vec<Format>,
    /// 没来得及或者没能存下来的格式。
    lost: Vec<String>,
    /// 保存时是第几次内容。
    pub(crate) seen: isize,
    /// 有存不下来的东西，动了就找不回来。
    pub irreplaceable: bool,
}

impl Snapshot {
    pub fn take() -> Result<Self, String> {
        let asker = Asker::new().ok_or("连不上 X 服务器")?;
        let mut taken = Self { seen: sequence(), ..Self::default() };
        if asker.owner().is_none() {
            return Ok(taken);
        }
        let (a, clipboard) = (&asker.x.atoms, asker.x.atoms.CLIPBOARD);
        let list = asker.get(clipboard, a.TARGETS, Instant::now() + ONE_FORMAT).ok_or("剪贴板里的内容问不出来")?;
        // 这几个不是内容，是命令。
        let orders = [a.TARGETS, a.MULTIPLE, a.TIMESTAMP, a.SAVE_TARGETS, a.DELETE, a.INSERT_SELECTION, a.INSERT_PROPERTY];
        let (began, most, mut done) = (Instant::now(), asker.x.conn.maximum_request_bytes() - 64, HashSet::from(orders));
        for target in list.data.as_chunks().0.iter().copied().map(Atom::from_ne_bytes) {
            if !done.insert(target) {
                continue;
            }
            let got = (began.elapsed() < ALL_FORMATS).then(|| asker.get(clipboard, target, Instant::now() + ONE_FORMAT)).flatten();
            match got.filter(|got| got.data.len() <= most) {
                Some(got) => taken.formats.push(got),
                None => taken.lost.push(asker.name(target)),
            }
        }
        // 有内容，却一种都没存下来。
        taken.irreplaceable = taken.formats.is_empty() && !taken.lost.is_empty();
        // 读到一半内容换了，读出来的就不完整。
        if still(taken.seen) { Ok(taken) } else { Err(CHANGED.into()) }
    }

    pub fn restore(self) -> Result<Fate, String> {
        if self.formats.is_empty() {
            // 本来就是空的：放一份空的上去，英文就不在了。
            return offer(Vec::new(), None).map(|_| Fate::Restored).ok_or_else(|| "剪贴板清不掉".into());
        }
        offer(self.formats, None).ok_or("用户原来的剪贴板内容放不回去")?;
        Ok(if self.lost.is_empty() { Fate::Restored } else { Fate::RestoredWithout(self.lost) })
    }
}

impl Asker {
    fn name(&self, atom: Atom) -> String {
        let said = self.x.conn.get_atom_name(atom).ok().and_then(|asked| asked.reply().ok());
        said.map_or_else(|| atom.to_string(), |said| String::from_utf8_lossy(&said.name).into_owned())
    }
}

/// 已经放上剪贴板的英文。
pub struct Promise {
    text: String,
    original: Snapshot,
    ours: isize,
    watch: Arc<Watch>,
    patience: Duration,
}

impl Promise {
    /// 放上英文。用户刚复制了新东西时不放。
    pub fn publish(text: &str, readers: Readers, original: Snapshot, _: Vec<u32>, patience: Duration) -> Result<Self, String> {
        if !still(original.seen) {
            return Err(CHANGED.into());
        }
        let watch = Arc::new(Watch { readers, reads: Mutex::default(), changed: Condvar::new() });
        match write(text, Some(watch.clone())) {
            Ok(ours) => Ok(Self { text: text.to_owned(), original, ours, watch, patience }),
            Err(why) => {
                let _ = original.restore();
                Err(why)
            }
        }
    }

    pub fn is_up(&self) -> bool {
        sequence() == self.ours
    }

    /// 马上要按粘贴了，从现在起来读的才算数。
    pub fn pressing(&self) {
        self.watch.reads().pressed = Some(Instant::now());
    }

    /// 等目标来读。
    pub fn wait(&self) -> Receipt {
        let waiting = self.watch.changed.wait_timeout_while(self.watch.reads(), self.patience, |reads| reads.after.is_none());
        let reads = waiting.unwrap_or_else(|broken| broken.into_inner()).0;
        Receipt { read_after: reads.after, sure: reads.sure, spent: false }
    }

    pub fn finish(self, ending: Ending, _: Vec<u32>) -> Settled {
        let fate = if !still(self.ours) {
            Fate::LeftAlone
        } else {
            match ending {
                Ending::GiveBack => self.original.restore().unwrap_or_else(Fate::Failed),
                Ending::GiveBackLater(wait) => give_back_later(sequence(), self.original, wait),
                Ending::LeaveText => write(&self.text, None).map_or_else(Fate::Failed, |_| Fate::HoldsText),
            }
        };
        // 别的地方按鼠标中键，不该贴出用户剪贴板里的内容。
        hand(|done| Task::Picked(false, done));
        let reads = std::mem::take(&mut *self.watch.reads());
        Settled { refused: reads.refused, served: reads.served, fate }
    }
}
