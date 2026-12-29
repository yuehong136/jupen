//! 用户选的几件事：译成什么，说给谁听，按什么键，谁来写。存在 `%APPDATA%\Jupen\settings.json`，里面没有密钥。

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::{fs, io};

use serde_json::{Value, json};

use crate::brand;
use crate::combo::Combo;
use crate::service::{OPENAI, Service};

/// 可选的一项。`id` 写进文件，`prompt` 给模型看，`name` 是说给谁听时用的叫法；界面上显示 [`Choice::label`]。
#[derive(Debug)]
pub struct Choice {
    id: &'static str,
    pub name: &'static str,
    pub prompt: &'static str,
}

impl PartialEq for Choice {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Choice {
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// 界面上的叫法。
    pub fn label(&self) -> &'static str {
        match self.id {
            "en" => t!("lang.en"),
            "ja" => t!("lang.ja"),
            "ko" => t!("lang.ko"),
            "de" => t!("lang.de"),
            "fr" => t!("lang.fr"),
            "es" => t!("lang.es"),
            "coworker" => t!("reader.coworker"),
            "agent" => t!("reader.agent"),
            "client" => t!("reader.client"),
            "opensource" => t!("reader.opensource"),
            "public" => t!("reader.public"),
            _ => self.name,
        }
    }
}

const fn choice(id: &'static str, name: &'static str, prompt: &'static str) -> Choice {
    Choice { id, name, prompt }
}

/// 第一项是默认，也是唯一评测过质量的。
pub static LANGUAGES: [Choice; 6] = [
    choice("en", "英语", "English"),
    choice("ja", "日语", "Japanese"),
    choice("ko", "韩语", "Korean"),
    choice("de", "德语", "German"),
    choice("fr", "法语", "French"),
    choice("es", "西班牙语", "Spanish"),
];

/// 说明和 `prompts/audiences.json` 里的 v2 一致。
pub static AUDIENCES: [Choice; 5] = [
    choice("coworker", "同事", "A coworker, in a work chat or email."),
    choice("agent", "agent", "A coding agent such as Claude Code, Codex or Cursor, in its prompt box."),
    choice("client", "客户", "A client, in a message or email."),
    choice("opensource", "开源社区", "People on a GitHub project, in an issue, pull request or review."),
    choice("public", "所有人", "The public, in a social post, comment or product update."),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub language: &'static Choice,
    pub audience: &'static Choice,
    pub hotkey: Combo,
    pub service: Service,
    /// 写之前先看一眼输入框周围的对话。
    pub looks: bool,
    /// 写完后看用户又改了什么，好问要不要记住。
    pub learns: bool,
}

/// 会多读屏幕上的字的两样，都要用户自己打开。
const FIRST: Setup =
    Setup { language: &LANGUAGES[0], audience: &AUDIENCES[0], hotkey: Combo::ALT_E, service: OPENAI, looks: false, learns: false };

/// 纸条、托盘和设置窗口里都要写出快捷键，从这里取。
static NOW: RwLock<Setup> = RwLock::new(FIRST);

pub fn now() -> Setup {
    NOW.read().map_or(FIRST, |setup| *setup)
}

pub fn set_now(setup: Setup) {
    if let Ok(mut now) = NOW.write() {
        *now = setup;
    }
}

/// 能不能按住说话。
pub fn hears() -> bool {
    now().service.hears()
}

/// 能不能精修。
pub fn refines() -> bool {
    now().service.is_openai()
}

impl Default for Setup {
    fn default() -> Self {
        FIRST
    }
}

impl Setup {
    /// 以前存过设置没有。
    pub fn exists() -> bool {
        path().is_some_and(|path| path.exists())
    }

    /// 没存过就用默认值。读不懂时也先用默认值，原来那份另存一份，再告诉用户一声。
    pub fn load() -> (Self, Option<String>) {
        path().map_or_else(Default::default, |path| Self::load_from(&path))
    }

    fn load_from(path: &Path) -> (Self, Option<String>) {
        match fs::read(path) {
            Ok(bytes) if serde_json::from_slice::<Value>(&bytes).is_ok_and(|saved| saved.is_object()) => (Self::parse(&bytes), None),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Default::default(),
            bad => {
                let aside = path.with_extension("bak.json");
                log!(
                    "设置读不懂：{}，另存了：{}",
                    bad.err().map_or("不是说好的格式".into(), |e| e.to_string()),
                    fs::copy(path, &aside).is_ok()
                );
                (Self::default(), Some(t!("settings.unreadable", file = "settings.bak.json")))
            }
        }
    }

    fn parse(bytes: &[u8]) -> Self {
        let saved: Value = serde_json::from_slice(bytes).unwrap_or_default();
        let pick = |all: &'static [Choice], name: &str| all.iter().find(|c| saved[name] == c.id).unwrap_or(&all[0]);
        let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let service = Service::new(&word(&saved["service"]["address"]), &word(&saved["service"]["model"]));
        Self {
            language: pick(&LANGUAGES, "language"),
            audience: pick(&AUDIENCES, "audience"),
            hotkey: word(&saved["hotkey"]).parse().unwrap_or(Combo::ALT_E),
            service: service.map_or(OPENAI, |service| Service { plan: service.is_openai() && saved["service"]["plan"] == true, ..service }),
            looks: saved["looks"] == true,
            learns: saved["learns"] == true,
        }
    }

    fn json(self) -> Value {
        json!({
            "version": 1,
            "language": self.language.id,
            "audience": self.audience.id,
            "hotkey": self.hotkey.stored(),
            "service": { "address": self.service.address, "model": self.service.model, "plan": self.service.plan },
            "looks": self.looks,
            "learns": self.learns,
        })
    }

    /// 先写到旁边再改名，断电也不会留下半个文件。
    pub fn save(self) -> io::Result<()> {
        let path = path().ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        let draft = path.with_extension("tmp");
        fs::write(&draft, format!("{:#}\n", self.json()))?;
        fs::rename(draft, path)
    }

    pub fn is_english(self) -> bool {
        self.language == &LANGUAGES[0]
    }
}

fn path() -> Option<PathBuf> {
    folder().map(|folder| folder.join("settings.json"))
}

/// 存设置的文件夹。
pub fn folder() -> Option<PathBuf> {
    brand::settings_folder()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::PLAN;

    #[test]
    fn a_broken_file_is_set_aside_not_lost() {
        let folder = std::env::temp_dir().join(format!("jupen-setup-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        assert_eq!(Setup::load_from(&path), (Setup::default(), None), "没存过不算坏");
        fs::write(&path, "{ \"hotkey\": \"Alt Q\", ").unwrap();
        let (setup, told) = Setup::load_from(&path);
        assert_eq!((setup, told.is_some()), (Setup::default(), true));
        assert_eq!(fs::read_to_string(folder.join("settings.bak.json")).unwrap(), "{ \"hotkey\": \"Alt Q\", ");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_was_saved_comes_back() {
        let setup = Setup {
            language: &LANGUAGES[1],
            audience: &AUDIENCES[3],
            hotkey: "Ctrl Shift W".parse().unwrap(),
            service: Service::new("http://localhost:11434/v1", "qwen3:8b").unwrap(),
            looks: true,
            learns: true,
        };
        assert_eq!(Setup::parse(setup.json().to_string().as_bytes()), setup);
        let plan = Setup { service: PLAN, ..setup };
        assert_eq!(Setup::parse(plan.json().to_string().as_bytes()), plan);
    }

    #[test]
    fn it_reads_the_screen_and_learns_from_edits_only_when_asked_to() {
        for saved in ["{}", r#"{"looks":"yes","learns":1}"#] {
            let setup = Setup::parse(saved.as_bytes());
            assert!(!setup.looks && !setup.learns, "{saved}");
        }
    }

    #[test]
    fn a_broken_or_newer_file_falls_back_to_the_defaults() {
        assert_eq!(Setup::parse(b"{ half"), Setup::default());
        let newer = br#"{"version":9,"language":"klingon","audience":"client","hotkey":"Hyper Q","service":{"address":"gopher://x"}}"#;
        assert_eq!(Setup::parse(newer), Setup { audience: &AUDIENCES[2], ..FIRST });
    }
}
