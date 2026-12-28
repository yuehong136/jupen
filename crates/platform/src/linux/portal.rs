//! Wayland 上的模拟按键：向桌面要“控制键盘”的授权，用户点一次“允许”，以后凭收据直接用。
//!
//! 接口见 <https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html>。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use std::{env, fs, thread};

use rune_dbus::{Connection, EncodeBody, MatchRule, ObjectPath, Value};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PLACE: &str = "/org/freedesktop/portal/desktop";
const REMOTE: &str = "org.freedesktop.portal.RemoteDesktop";
const KEYBOARD: u32 = 1;
/// 授权一直有效，直到用户在系统设置里收回。
const UNTIL_REVOKED: u32 = 2;
/// 等桌面回话。
const PATIENCE: Duration = Duration::from_secs(3);
/// 等用户在弹出的窗口里点“允许”。
const ANSWER: Duration = Duration::from_secs(60);
const GAP: Duration = Duration::from_millis(8);

type Options = BTreeMap<String, Value>;

struct Session {
    bus: Connection,
    handle: ObjectPath,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// 向用户要授权。有上次的收据就不用再问。
pub fn ask() -> bool {
    let mut session = SESSION.lock().unwrap_or_else(|broken| broken.into_inner());
    if session.is_none() {
        *session = Session::open();
    }
    session.is_some()
}

/// 按住前面几个，按一下最后一个，再倒着松开。
pub fn chord(keys: &[u32]) -> bool {
    let mut session = SESSION.lock().unwrap_or_else(|broken| broken.into_inner());
    // 桌面可能把上次的收走了（锁屏、用户点了停止），凭收据再要一次。
    // 没有收据就不要：这时弹窗问用户，会把焦点从要写的地方抢走。
    for _ in 0..2 {
        if session.is_none() && receipt().is_some_and(|path| path.exists()) {
            *session = Session::open();
        }
        match &*session {
            Some(open) if open.press(keys) => return true,
            Some(_) => *session = None,
            None => return false,
        }
    }
    false
}

impl Session {
    fn open() -> Option<Self> {
        let bus = Connection::session().ok()?;
        let made = request(
            &bus,
            "CreateSession",
            |mut options| {
                options.insert("session_handle_token".into(), Value::Str(token()));
                (options,)
            },
            PATIENCE,
        )?;
        let Some(Value::Str(handle)) = made.get("session_handle").cloned() else { return None };
        let handle = ObjectPath::try_from(handle).ok()?;
        let kept = receipt().and_then(|path| fs::read_to_string(path).ok());
        request(
            &bus,
            "SelectDevices",
            |mut options| {
                options.insert("types".into(), Value::U32(KEYBOARD));
                options.insert("persist_mode".into(), Value::U32(UNTIL_REVOKED));
                if let Some(kept) = kept {
                    options.insert("restore_token".into(), Value::Str(kept));
                }
                (handle.clone(), options)
            },
            PATIENCE,
        )?;
        let started = request(&bus, "Start", |options| (handle.clone(), String::new(), options), ANSWER)?;
        // 每张收据只能用一次，每次都换新的。
        if let (Some(Value::Str(fresh)), Some(path)) = (started.get("restore_token"), receipt()) {
            let _ = path.parent().map(fs::create_dir_all);
            let _ = fs::write(path, fresh);
        }
        Some(Self { bus, handle })
    }

    fn press(&self, keys: &[u32]) -> bool {
        let down = keys.iter().map(|key| (*key, 1u32));
        let up = keys.iter().rev().map(|key| (*key, 0u32));
        for (index, (key, state)) in down.chain(up).enumerate() {
            if index > 0 {
                thread::sleep(GAP);
            }
            let with = &(self.handle.clone(), Options::new(), key as i32, state);
            let sent: Result<(), _> = self.bus.call(Some(PORTAL), PLACE, Some(REMOTE), "NotifyKeyboardKeysym", with, PATIENCE);
            if sent.is_err() {
                return false;
            }
        }
        true
    }
}

/// 门户先收下请求，过一会儿用信号回答。要先听着再问，免得答得太快没听到。
fn request<A: EncodeBody>(bus: &Connection, member: &str, with: impl FnOnce(Options) -> A, patience: Duration) -> Option<Options> {
    let token = token();
    let me = bus.unique_name()?.trim_start_matches(':').replace('.', "_");
    let place = format!("{PLACE}/request/{me}/{token}");
    let rule = MatchRule::signal().interface("org.freedesktop.portal.Request").member("Response").path(place);
    let answers = bus.subscribe(rule, PATIENCE).ok()?;
    let with = with(Options::from([("handle_token".to_owned(), Value::Str(token))]));
    let asked: Result<ObjectPath, _> = bus.call(Some(PORTAL), PLACE, Some(REMOTE), member, &with, PATIENCE);
    let answer = asked.ok().and_then(|_| bus.wait_signal(answers, Some(patience), None).ok());
    bus.unsubscribe(answers);
    // 0 是成了，1 是用户没同意。
    let (code, found): (u32, Options) = answer?.decode_body().ok()?;
    (code == 0).then_some(found)
}

fn token() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("jupen{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// 授权收据放在哪。里面没有用户的内容，丢了就再问用户一次。
fn receipt() -> Option<PathBuf> {
    let known = |name: &str| env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let state = known("XDG_STATE_HOME").or_else(|| Some(known("HOME")?.join(".local/state")))?;
    Some(state.join("jupen/keyboard-token"))
}
