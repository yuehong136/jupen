//! 执笔的那一头：初稿、润色、标注三次请求，每走一步就把结果交出去。
//!
//! 做法和提示词在 `evals/` 里测过，这里直接用那几份文件，免得两边改着改着不一样。

use std::borrow::Cow;
use std::io::{BufRead, BufReader, Read};
use std::ops::Range;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use platform::hear::Deaf;
use serde_json::{Value, json};
use ureq::tls::{RootCerts, TlsConfig};

use crate::ear::{Ear, State, here};
use crate::habits::{Pair, Wish};
use crate::reader::{EVERYONE, Reader};
use crate::service::{OPENAI, Service};
use crate::setup::{AUDIENCES, Setup};
use crate::signin::Plan;
use crate::slip::{Guess, Question, Step, Task};
use crate::wording::{self, Part};
use crate::{recent, samples, sight};

const ANNOTATE: &str = concat!(
    include_str!("../../../prompts/annotate.md"),
    "\n\n",
    include_str!("../../../prompts/marks.md"),
    "\n\n",
    include_str!("../../../prompts/settle.md"),
);
const ASK: &str = include_str!("../../../prompts/ask.md");
/// 短消息常常不说是谁，才值得问。长的上下文够多，朱批就标得出来。
const SHORT: usize = 80;
/// 纸条上一行放得下这么多字。
const LINE: usize = 27;
/// 精修只有这条路，用最强的模型，约 3 秒。评测里弱一档的会改错。
const REFINER: &str = "gpt-6.3-astra";
const REFINE: &str = include_str!("../../../prompts/refine.md");
const SPOKEN: &str = include_str!("../../../prompts/spoken.md");
const SUBTEXT: &str = include_str!("../../../prompts/subtext.md");
const REPLY: &str = include_str!("../../../prompts/reply.md");
/// 回读只看英文，用便宜的小模型就够，约 1 秒。
const READER: &str = "gpt-6-luna";
const BACK: &str = include_str!("../../../prompts/back.md");
const DRIFT: &str = include_str!("../../../prompts/drift.md");
const TERMS: &str = include_str!("../../../prompts/terms.md");
const MANNER: &str = include_str!("../../../prompts/manner.md");
const LEARN: &str = include_str!("../../../prompts/learn.md");
const SAMPLES: &str = include_str!("../../../prompts/samples.md");
const EARLIER: &str = include_str!("../../../prompts/earlier.md");
const SETTLED: &str = include_str!("../../../prompts/settled.md");
const AROUND: &str = include_str!("../../../prompts/around.md");
const SEEN: &str = include_str!("../../../prompts/seen.md");
const EDITED: &str = include_str!("../../../prompts/edited.md");
const NOTES: &str = include_str!("../../../prompts/notes.md");
const WHO: &str = include_str!("../../../prompts/who.md");
const KNOWN: &str = include_str!("../../../prompts/known.md");
const ADDRESS: &str = include_str!("../../../prompts/address.md");
const TUNE: &str = include_str!("../../../prompts/settings.md");
const AGENT: &str = include_str!("../../../prompts/agent.md");
const OUTGOING: &str = include_str!("../../../prompts/outgoing.md");
/// 初稿写完时还没猜出是说给谁，最多再等这么久就先润色。
const PATIENCE: Duration = Duration::from_millis(350);
/// 对方请我们等一等，最多等这么久；更久就直说，让用户自己决定。
const MOST_WAIT: Duration = Duration::from_secs(8);
/// 一次最多标两处。
const MOST_GUESSES: usize = 2;

pub enum Pen {
    Live {
        pass: Pass,
        service: Service,
        ear: Ear,
        way: AtomicU8,
    },
    /// 自动测试和截图用的固定译文，按实测的节奏出字，不联网。
    Demo,
}

/// 凭什么让对方写：一把密钥，或者登录着的 ChatGPT 账号。
#[derive(Clone)]
pub enum Pass {
    Key(Arc<str>),
    Plan(Arc<Plan>),
}

impl Pass {
    fn token(&self) -> Result<Cow<'_, str>, Trouble> {
        match self {
            Self::Key(key) => Ok(Cow::Borrowed(key)),
            Self::Plan(plan) => plan.token().map(Cow::Owned),
        }
    }
}

/// 没写成的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    BadKey,
    NoMoney,
    NoModel,
    Region,
    TooFast,
    Offline,
    Slow,
    Theirs,
    Refused,
    CutOff,
    MicBlocked,
    MicMissing,
    MicBroken,
    /// 换了别家的服务，没有听写，系统也不会听。
    NoEars,
    /// 系统会听，但用户没允许我们用。
    EarsBlocked,
    /// 系统会听，但用户把听写关了。
    EarsOff,
    EarsBroken,
    /// 密钥是对的，但没开写字的权限。
    NoScope,
    /// ChatGPT 的登录失效了。
    SignedOut,
    /// 这个 ChatGPT 账号不能这样用。
    NoPlan,
    /// 套餐的用量用完了，或者到了用户自己设的上限。
    PlanSpent,
    /// 用户在浏览器里没点同意。
    NotAllowed,
}

impl From<platform::mic::Trouble> for Trouble {
    fn from(why: platform::mic::Trouble) -> Self {
        match why {
            platform::mic::Trouble::Blocked => Self::MicBlocked,
            platform::mic::Trouble::Missing => Self::MicMissing,
            platform::mic::Trouble::Broken => Self::MicBroken,
        }
    }
}

impl From<Deaf> for Trouble {
    fn from(why: Deaf) -> Self {
        match why {
            Deaf::Unable => Self::NoEars,
            Deaf::Blocked => Self::EarsBlocked,
            Deaf::Off => Self::EarsOff,
            Deaf::Broken => Self::EarsBroken,
        }
    }
}

impl Trouble {
    /// 只说用户能做什么。服务器的原话里可能带着密钥片段，不显示。
    pub fn say(self) -> &'static str {
        match self {
            Self::BadKey => t!("trouble.bad_key"),
            Self::NoMoney => t!("trouble.no_money"),
            Self::NoModel => t!("trouble.no_model"),
            Self::Region => t!("trouble.region"),
            Self::TooFast => t!("trouble.too_fast"),
            Self::Offline => t!("trouble.offline"),
            Self::Slow => t!("trouble.slow"),
            Self::Theirs => t!("trouble.theirs"),
            Self::Refused => t!("trouble.refused"),
            Self::CutOff => t!("trouble.cut_off"),
            Self::MicBlocked => t!("trouble.mic_blocked"),
            Self::MicMissing => t!("trouble.mic_missing"),
            Self::MicBroken => t!("trouble.mic_broken"),
            Self::NoEars if here::state() == State::Unable => t!("trouble.no_ears"),
            Self::NoEars => t!("ears.offer"),
            Self::EarsBlocked => t!("trouble.ears_blocked"),
            Self::EarsOff => t!("trouble.ears_off"),
            Self::EarsBroken => t!("trouble.ears_broken"),
            Self::NoScope => t!("trouble.no_scope"),
            Self::SignedOut => t!("trouble.signed_out"),
            Self::NoPlan => t!("trouble.no_plan"),
            Self::PlanSpent => t!("trouble.plan_spent"),
            Self::NotAllowed => t!("trouble.not_allowed"),
        }
    }

    /// 过一会儿自己就好的，值得再试一次。
    pub fn passing(self) -> bool {
        matches!(self, Self::TooFast | Self::Offline | Self::Slow | Self::Theirs | Self::CutOff)
    }

    /// 给程序看的叫法，写进命令行的 JSON。定了就别改。
    pub fn code(self) -> &'static str {
        match self {
            Self::BadKey => "bad_key",
            Self::NoMoney => "no_credit",
            Self::NoModel => "no_model",
            Self::Region => "unsupported_region",
            Self::TooFast => "rate_limited",
            Self::Offline => "offline",
            Self::Slow => "timeout",
            Self::Theirs => "service_error",
            Self::Refused => "rejected",
            Self::CutOff => "cut_off",
            Self::MicBlocked | Self::MicMissing | Self::MicBroken => "no_voice",
            Self::NoEars | Self::EarsBlocked | Self::EarsOff | Self::EarsBroken => "no_voice",
            Self::NoScope => "key_lacks_scope",
            Self::SignedOut => "signed_out",
            Self::NoPlan => "plan_not_allowed",
            Self::PlanSpent => "plan_spent",
            Self::NotAllowed => "not_allowed",
        }
    }

    /// 能去哪里解决：按钮上的字，和网址。别家的网页在哪，我们不知道。
    pub fn remedy(self, service: Service) -> Option<(&'static str, &'static str)> {
        match self {
            Self::MicBlocked => MIC_PAGE.map(|page| (t!("remedy.open"), page)),
            Self::EarsBlocked => {
                Some((t!("remedy.open"), "x-apple.systempreferences:com.apple.preference.security?Privacy_SpeechRecognition"))
            }
            Self::EarsOff => Some((t!("remedy.open"), "x-apple.systempreferences:com.apple.Keyboard-Settings.extension")),
            Self::PlanSpent => Some((t!("remedy.usage"), USAGE_PAGE)),
            Self::BadKey | Self::NoScope => service.keys_page().map(|page| (t!("remedy.create"), page)),
            _ if !service.is_openai() || service.plan => None,
            Self::NoMoney => Some((t!("remedy.pay"), "https://platform.openai.com/settings/organization/billing/overview")),
            Self::NoModel => Some((t!("remedy.access"), "https://platform.openai.com/settings/organization/limits")),
            Self::Region => Some((t!("remedy.region"), "https://developers.openai.com/api/docs/supported-countries")),
            Self::Theirs => Some((t!("remedy.status"), "https://status.openai.com")),
            _ => None,
        }
    }
}

/// 系统里管麦克风的那一页。Linux 的桌面各不一样，没有统一的地址。
const MIC_PAGE: Option<&str> = if cfg!(windows) {
    Some("ms-settings:privacy-microphone")
} else if cfg!(target_os = "macos") {
    Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
} else {
    None
};

/// 用户在这里看套餐用了多少，也能给朱批单独设上限。
pub const USAGE_PAGE: &str = "https://chatgpt.com/settings/usage";

impl Pen {
    /// `kept` 是系统里存的那份：密钥，或者 ChatGPT 的登录。
    pub fn new(kept: String, service: Service) -> Self {
        Self::with(if service.plan { Pass::Plan(Arc::new(Plan::new(&kept))) } else { Pass::Key(kept.into()) }, service)
    }

    fn with(pass: Pass, service: Service) -> Self {
        Self::Live { pass, service, ear: Ear::default(), way: AtomicU8::new(RESPONSES) }
    }

    fn line(&self) -> Option<Line<'_>> {
        let Self::Live { pass, service, way, .. } = self else { return None };
        Some(Line { pass, service: *service, way })
    }

    /// 密钥行不行，行的话有哪些模型。
    pub fn check(&self) -> Result<Vec<String>, Trouble> {
        if let Some(line) = self.line().filter(|line| line.service.is_openrouter()) {
            // 它的模型清单谁都能看，密钥错了也给，得另外问。
            line.get("key")?;
        }
        self.models()
    }

    /// 这家有哪些模型，新的在前。
    pub fn models(&self) -> Result<Vec<String>, Trouble> {
        let Some(line) = self.line() else { return Ok(DEMO_MODELS.map(Into::into).to_vec()) };
        line.get("models").map(|body| models(&body))
    }

    /// 能不能听写。
    pub fn hears(&self) -> bool {
        self.service().hears()
    }

    pub fn service(&self) -> Service {
        if let Self::Live { service, .. } = self { *service } else { OPENAI }
    }

    /// 换个模型。同一家才能沿用：密钥不能送到别家去。
    pub fn moved(&self, to: Service) -> Option<Self> {
        match self {
            Self::Live { pass, service, .. } if service.host() == to.host() && service.plan == to.plan => {
                Some(Self::with(pass.clone(), to))
            }
            _ => None,
        }
    }

    /// 趁用户还在打字，先把加密连接建好，真要译时能快约 0.3 秒。问的是模型在不在，不花钱。
    pub fn warm_up(self: &Arc<Self>) {
        if let Self::Live { .. } = **self {
            let pen = self.clone();
            thread::spawn(move || {
                let Some(line) = pen.line() else { return };
                // 登录的票也在这时候换好。
                let _ = line.get(&if line.service.plan { "models".into() } else { format!("models/{}", line.service.model) });
            });
        }
    }

    pub fn is_demo(&self) -> bool {
        matches!(self, Self::Demo)
    }

    /// 纸条空着，用户多半要打字或说话：听写的连接也先连好。
    pub fn prick_up_ears(self: &Arc<Self>) {
        let pen = self.clone();
        thread::spawn(move || {
            if let Self::Live { pass: Pass::Key(key), service, ear, .. } = &*pen
                && service.transcribes()
            {
                ear.warm_up(key);
            }
        });
    }

    /// 写一段。`hand` 交出每一步，返回 `false` 就停笔：用户按了 Esc，或已经写进去了。
    pub fn write(&self, task: &Task, setup: Setup, hand: &mut dyn FnMut(Step) -> bool) {
        let result = match self.line() {
            Some(line) => write(&line, task, setup, hand),
            None => demo(task, hand),
        };
        match result {
            Err(Stop::Broken(why) | Stop::Misunderstood(why)) => drop(hand(Step::Failed(why))),
            Err(Stop::Later(_)) => drop(hand(Step::Failed(Trouble::TooFast))),
            Err(Stop::Unwanted) | Ok(()) => {}
        }
    }

    /// 对方会读到什么：另请一个模型，只给它看英文。没读成就不显示，不耽误用。
    pub fn read_back(&self, english: &str, setup: Setup) -> Option<Step> {
        if let Some(line) = self.line() {
            return back(&line, english, setup);
        }
        thread::sleep(Duration::from_millis(600));
        Some(demo_back(english))
    }

    /// 别人（多半是 agent）要用用户的名义发的英文：讲成中文，再标出替用户答应、担保、表态和泄露的话。
    pub fn vet(&self, english: &str, hand: &mut dyn FnMut(Look) -> bool) {
        let result = match self.line() {
            Some(line) => vet(&line, english, hand),
            None => {
                for look in demo_looks() {
                    thread::sleep(Duration::from_millis(900));
                    hand(look);
                }
                Ok(())
            }
        };
        match result {
            Err(Stop::Broken(why) | Stop::Misunderstood(why)) => drop(hand(Look::Failed(why.say()))),
            Err(Stop::Later(_)) => drop(hand(Look::Failed(Trouble::TooFast.say()))),
            Err(Stop::Unwanted) | Ok(()) => {}
        }
    }

    /// 边打边译时省下没做的，细看时补上：回读，再看看有没有走样。
    pub fn look_over(&self, task: &Task, setup: Setup, hand: &mut dyn FnMut(Step) -> bool) {
        let english = task.english.as_deref().unwrap_or_default();
        match self.line() {
            Some(line) => drop(proofread(&line, task, &about(task, &task.reader.clone().unwrap_or_default()), english, setup, hand)),
            None => drop(self.read_back(english, setup).map(hand)),
        }
    }

    /// 用户刚才说的那句里，有没有以后也用得上的。`earlier` 是以前提过的要求。
    pub fn learn(&self, task: &Task, earlier: &[Pair]) -> Lesson {
        let (Some(note), Some(english)) = (task.notes.last(), &task.english) else { return Lesson::default() };
        match self.line() {
            Some(line) => learn(&line, task, english, note, earlier).unwrap_or_default(),
            None => Lesson { wish: Some(demo_wish(earlier)), ..Lesson::default() },
        }
    }

    /// 用户把写好的 `english` 改成了 `edited`，看看有没有以后也用得上的。
    pub fn compare(&self, task: &Task, english: &str, edited: &str, earlier: &[Pair]) -> Lesson {
        match self.line() {
            Some(line) => compare(&line, task, english, edited, earlier).unwrap_or_default(),
            // 演示里“老板”写的是 manager，改成 boss 就算是换了叫法。
            None if edited.contains("my boss") => Lesson { terms: vec![("老板".into(), "boss".into())], ..Lesson::default() },
            None => Lesson::default(),
        }
    }

    /// 用户在设置里说了一句，看看要改哪几处。`now` 是现在的设定。认不出来、连不上都是 `None`。
    pub fn tune(&self, said: &str, now: &str) -> Option<Value> {
        let Some(line) = self.line() else { return Some(demo_tune(said)) };
        json_in(&line.aside(&tuning(said, now))?)
    }

    /// 听一段话，边听边把文字交给 `hear`。`sound` 断开就是说完了。`words`：用户自己的词，听写时提示一下。
    pub fn listen(&self, words: &[String], sound: &Receiver<Vec<i16>>, hear: &mut dyn FnMut(&str) -> bool) -> Result<String, Trouble> {
        match self {
            Self::Live { .. } if here::ready() => here::listen(words, sound, hear),
            Self::Live { pass: Pass::Key(key), service, ear, .. } if service.transcribes() => ear.listen(key, words, sound, hear),
            Self::Live { .. } => Ok(platform::hear::listen(words, sound, hear)?),
            Self::Demo => Ok(demo_words(sound, hear)),
        }
    }
}

enum Stop {
    /// 用户不要了。
    Unwanted,
    Broken(Trouble),
    /// 对方请我们等这么久再来。
    Later(Duration),
    /// 对方多半没有这种接口，换一种再试。
    Misunderstood(Trouble),
}

/// 连接全程序共用：换密钥、换模型都不用重新握手。
static LINES: [Mutex<Option<ureq::Agent>>; 2] = [const { Mutex::new(None) }; 2];

pub fn agent(service: Service) -> ureq::Agent {
    let mut kept = LINES[usize::from(service.is_local())].lock().unwrap_or_else(PoisonError::into_inner);
    kept.get_or_insert_with(|| dial(service)).clone()
}

/// 连不上，多半是换了网络或者开关了代理：照电脑现在的设置重新接。
fn redial(service: Service) {
    let fresh = dial(service);
    LINES[usize::from(service.is_local())].lock().unwrap_or_else(PoisonError::into_inner).replace(fresh);
}

fn dial(service: Service) -> ureq::Agent {
    let config = ureq::Agent::config_builder();
    // 说好了用本机的模型，文字就不出这台电脑：电脑上设了代理也不走。
    // 本机的模型头一次要先装进内存，可能很久才开口；别家这么久没动静就是卡住了。
    let config = if service.is_local() { config.proxy(None) } else { config.timeout_recv_response(Some(Duration::from_secs(20))) };
    config
        // 正经的接口不会跳转。跟着跳，密钥虽然不带，文字却可能送到别处。
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(90)))
        // 连着写几句时，不用每次重新握手。
        .max_idle_age(Duration::from_secs(90))
        .http_status_as_error(false)
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

/// 本机的服务没有密钥，就不带。
fn signed<B>(request: ureq::RequestBuilder<B>, key: &str) -> ureq::RequestBuilder<B> {
    if key.is_empty() { request } else { request.header("authorization", format!("Bearer {key}")) }
}

struct Line<'a> {
    pass: &'a Pass,
    service: Service,
    way: &'a AtomicU8,
}

/// 跟别家怎么说话。从上往下试，哪种说得通就记住，下次直接用。
/// OpenAI 自己的新接口。
const RESPONSES: u8 = 0;
/// 几乎每家都有的老接口。
const CHAT: u8 = 1;
/// 老接口，只带人人都认的几项：有的服务碰到不认识的就整个拒绝。
const PLAIN: u8 = 2;

/// 把给新接口的请求改写成老接口的。
fn as_chat(body: &Value, plain: bool) -> Value {
    let format = &body["text"]["format"];
    let mut system = body["instructions"].as_str().unwrap_or_default().to_owned();
    if format.is_object() {
        // 有的服务不管要求的格式，所以话里也说一遍。
        system
            .push_str(&format!("\n\nAnswer with one JSON object and nothing else. It must match this JSON Schema:\n{}", format["schema"]));
    }
    let mut chat = json!({
        "model": body["model"],
        "stream": true,
        "messages": [{ "role": "system", "content": system }, { "role": "user", "content": body["input"] }],
    });
    if !plain {
        chat["reasoning_effort"] = body["reasoning"]["effort"].clone();
        if format.is_object() {
            let named = json!({ "name": format["name"], "strict": true, "schema": format["schema"] });
            chat["response_format"] = json!({ "type": "json_schema", "json_schema": named });
        }
    }
    chat
}

/// 花套餐用量的请求，有几项的写法不一样。
fn on_plan(body: &Value) -> Value {
    let mut body = body.clone();
    body["input"] = json!([{ "role": "user", "content": body["input"] }]);
    if let Some(fields) = body.as_object_mut() {
        fields.remove("max_output_tokens");
    }
    body
}

/// 只留能写字的，新的在前。
fn models(body: &Value) -> Vec<String> {
    if let Some(all) = body["models"].as_array() {
        // ChatGPT 套餐里的，对方已经挑好、排好了。
        return all.iter().filter(|m| m["visibility"] == "list").filter_map(|m| m["slug"].as_str().map(str::to_owned)).collect();
    }
    const OTHERS: [&str; 18] = [
        "gpt-live",
        "embed",
        "whisper",
        "tts",
        "dall-e",
        "image",
        "audio",
        "realtime",
        "moderation",
        "transcribe",
        "sora",
        "rerank",
        "speech",
        "video",
        "ocr",
        "asr",
        "bge",
        "seedance",
    ];
    let all = body["data"].as_array().into_iter().flatten();
    let mut all: Vec<(i64, &str)> = all.filter_map(|m| Some((m["created"].as_i64().unwrap_or_default(), m["id"].as_str()?))).collect();
    all.retain(|(_, id)| !id.is_empty() && !OTHERS.iter().any(|other| id.to_lowercase().contains(other)));
    all.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    all.dedup_by(|a, b| a.1 == b.1);
    all.into_iter().map(|(_, id)| id.to_owned()).collect()
}

/// 提示词是按英语写的。译成别的语言时补一句，不另写一套。
fn request(instructions: &str, setup: Setup, input: &str) -> Value {
    let mut instructions = instructions.trim().to_owned();
    if !setup.is_english() {
        let language = setup.language.prompt;
        instructions = format!(
            "The target language is {language}. Wherever these instructions say English, read {language}. \
             English examples only show the kind of choice to make.\n\n{instructions}"
        );
    }
    json!({
        "model": OPENAI.model,
        "store": false,
        "stream": true,
        "max_output_tokens": 8000,
        "reasoning": { "effort": "low" },
        "instructions": instructions,
        "input": input,
    })
}

/// 说出来的话、口头的要求，各补一段说明。打字写的不补，和评测时一字不差。
fn told(instructions: &str, task: &Task) -> String {
    let spoken = task.spoken.then_some(SPOKEN);
    let notes = (!task.notes.is_empty()).then_some(NOTES);
    let reply = task.replying_to.is_some().then_some(REPLY);
    let terms = (!task.terms.is_empty()).then_some(TERMS);
    let address = task.own.then_some(ADDRESS);
    [Some(instructions), spoken, address, notes, reply, terms, manner(task), voice(task), context(task, EARLIER), sight(task, AROUND)]
        .into_iter()
        .flatten()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 写给 agent 的，再补一段：它照字面办事，话怎么说就得怎么是。
fn addressed(instructions: String, reader: &Reader) -> String {
    if reader.is_agent() { format!("{instructions}\n\n{}", AGENT.trim()) } else { instructions }
}

/// 说清楚记住的要求怎么用。没有就不提。
fn manner(task: &Task) -> Option<&'static str> {
    (!task.manners.is_empty()).then_some(MANNER)
}

/// 说清楚用户自己写的那几段怎么用。初稿和润色都要带：评测里只在润色时给，差了一大截。
fn voice(task: &Task) -> Option<&'static str> {
    (!task.samples.is_empty()).then_some(SAMPLES)
}

/// 刚才说过的几句怎么用。写的时候和查的时候，说法不一样。
fn context(task: &Task, how: &'static str) -> Option<&'static str> {
    (!task.earlier.is_empty()).then_some(how)
}

/// 屏幕上看到的那些怎么用。
fn sight(task: &Task, how: &'static str) -> Option<&'static str> {
    (!task.around.is_empty()).then_some(how)
}

/// 查标注、反问和走样时用的说明：前面几句和屏幕上已经说清的，不算拿不准，也不算走样。
fn checked(instructions: &str, task: &Task) -> String {
    let plain = Task { earlier: Vec::new(), around: String::new(), ..task.clone() };
    [Some(told(instructions, &plain).as_str()), context(task, SETTLED), sight(task, SEEN)]
        .into_iter()
        .flatten()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 请求和 `evals/settings.mjs` 一样。
fn tuning(said: &str, now: &str) -> Value {
    let mut request = request(TUNE, Setup::default(), &format!("<now>\n{now}\n</now>\n<said>\n{said}\n</said>"));
    let text = json!({ "type": "string" });
    let items = [
        "language",
        "audience",
        "hotkey",
        "model",
        "startup",
        "read_chat",
        "learn_edits",
        "as_you_type",
        "term",
        "forget_term",
        "wish",
        "drop_wish",
        "forget_recent",
        "open",
    ];
    let change = object(json!({ "item": { "type": "string", "enum": items }, "value": text, "more": text }));
    let schema = object(json!({ "changes": { "type": "array", "items": change }, "reply": text }));
    request["text"] = json!({ "format": { "type": "json_schema", "name": "answer", "strict": true, "schema": schema } });
    request
}

/// 从用户的一句话里学到的，往后都用得上。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lesson {
    pub terms: Vec<Pair>,
    pub wish: Option<Wish>,
}

/// 请求和 `evals/lib.mjs` 里的 `toLearn`、`LEARN` 一样。
fn learn(line: &Line, task: &Task, english: &str, note: &str, earlier: &[Pair]) -> Option<Lesson> {
    taught(line, LEARN, task, english, &format!("<notes>\n{note}\n</notes>"), earlier)
}

/// 请求和 `evals/edited.mjs` 一样。模型可能说多，所以再对一遍：换上去的词要真的在改过的英文里，原来的英文里没有。
fn compare(line: &Line, task: &Task, english: &str, edited: &str, earlier: &[Pair]) -> Option<Lesson> {
    let lesson = taught(line, EDITED, task, english, &format!("<edited>\n{edited}\n</edited>"), earlier)?;
    let (old, new) = (english.to_lowercase(), edited.to_lowercase());
    let real = |(chinese, english): &Pair| {
        let english = english.to_lowercase();
        task.source.contains(chinese.as_str()) && new.contains(&english) && !old.contains(&english)
    };
    let terms = lesson.terms.into_iter().filter(real).collect();
    // 改一次不等于以后都这样，一律先问。
    Some(Lesson { terms, wish: lesson.wish.map(|wish| Wish { lasting: false, ..wish }) })
}

fn taught(line: &Line, how: &str, task: &Task, english: &str, said: &str, earlier: &[Pair]) -> Option<Lesson> {
    let reader = task.reader.clone().unwrap_or_default();
    let mut readers: Vec<String> = AUDIENCES.iter().map(|choice| choice.id().to_owned()).collect();
    readers.extend(task.habits.people().into_iter().map(|who| who.name));
    readers.push(EVERYONE.into());
    if !readers.iter().any(|id| id == reader.id()) {
        readers.push(reader.id().to_owned());
    }
    let earlier: Vec<String> = earlier.iter().enumerate().map(|(i, (_, wish))| format!("{}. {wish}", i + 1)).collect();
    let asked = format!(
        "<audience>{}</audience>\n<source>\n{}\n</source>\n<english>\n{english}\n</english>\n<earlier>\n{}\n</earlier>\n{said}",
        reader.id(),
        task.source,
        earlier.join("\n"),
    );
    let mut request = request(how, Setup::default(), &asked);
    let (text, number) = (json!({ "type": "string" }), json!({ "type": "integer" }));
    let wish = object(json!({
        "text": text,
        "lasting": { "type": "boolean" },
        "reader": { "type": "string", "enum": readers },
        "same_as": number,
        "overturns": number,
    }));
    let schema =
        object(json!({ "terms": { "type": "array", "items": object(json!({ "chinese": text, "english": text })) }, "wish": wish }));
    request["text"] = json!({ "format": { "type": "json_schema", "name": "answer", "strict": true, "schema": schema } });
    Some(lesson(&json_in(&line.aside(&request)?)?, &readers))
}

fn lesson(answer: &Value, readers: &[String]) -> Lesson {
    let wish = &answer["wish"];
    let field = |name: &str| wish[name].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let number = |name: &str| wish[name].as_u64().unwrap_or_default() as usize;
    let (text, reader) = (field("text"), field("reader"));
    // 一条存成一行，右边写的是走到哪一步了，所以里面不能有等号。
    let fits = !text.is_empty() && text.chars().count() <= 24 && !text.contains(['=', '＝']) && readers.contains(&reader);
    let one = |term: &Value| {
        // 一条存成一行，左边不能有等号。
        let side = |name: &str| term[name].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let (chinese, english) = (side("chinese"), side("english"));
        let fits = !chinese.is_empty() && !english.is_empty() && !chinese.contains(['=', '＝']) && !chinese.starts_with('#');
        fits.then_some((chinese, english))
    };
    Lesson {
        terms: answer["terms"].as_array().into_iter().flatten().filter_map(one).take(3).collect(),
        wish: fits.then(|| Wish {
            text,
            lasting: wish["lasting"] == true,
            reader,
            same_as: number("same_as"),
            overturns: number("overturns"),
        }),
    }
}

/// 把对方的话讲成中文，再指出话里有话的地方。
fn read(line: &Line, theirs: &str, hand: &mut dyn FnMut(Step) -> bool) -> Result<(), Stop> {
    // 总是讲成中文，和“译成什么语言”无关。
    let setup = Setup::default();
    let asked = format!("<message>\n{theirs}\n</message>");
    let chinese =
        line.ask(&request(&wording::now().prompt(Part::Read), setup, &asked), &mut |so_far| hand(Step::Draft(so_far.to_owned())))?;
    if chinese.is_empty() {
        return Err(Stop::Broken(Trouble::CutOff));
    }
    go_on(hand(Step::Final(chinese.clone())))?;
    let mut request = request(SUBTEXT, setup, &format!("{asked}\n<chinese>\n{chinese}\n</chinese>"));
    request["text"] = json!({ "format": { "type": "json_schema", "name": "notes", "strict": true, "schema": subtext_schema() } });
    let notes = line.aside(&request).and_then(|answer| json_in(&answer)).map(|v| subtext(&v, &chinese));
    go_on(hand(notes.map_or(Step::Unmarked, Step::Guesses)))
}

fn write(line: &Line, task: &Task, setup: Setup, hand: &mut dyn FnMut(Step) -> bool) -> Result<(), Stop> {
    if task.reading {
        return read(line, &task.source, hand);
    }
    let usual = task.reader.clone().unwrap_or_else(|| setup.audience.into());
    // 从头写时猜一猜是说给谁的；改的时候，只在用户刚说了话才看。
    let wondering =
        !task.refine && !task.unsettled && !task.mending && if task.english.is_some() { !task.notes.is_empty() } else { !task.settled };
    thread::scope(|scope| {
        let (tell, told) = mpsc::channel();
        if wondering {
            let usual = usual.clone();
            // 和初稿同时问，不耽误出字。
            scope.spawn(move || who(line, task, &usual).map(|who| tell.send(who)));
        } else {
            drop(tell);
        }
        compose(line, task, usual, &told, setup, hand)
    })
}

/// 这段话看起来是说给谁的。看不出来，或者就是平时那个，就没有。请求和 `evals/who.mjs` 一样。
fn who(line: &Line, task: &Task, usual: &Reader) -> Option<Reader> {
    let people = task.habits.people();
    let note = |who: &Reader| if who.about.is_empty() { who.name.clone() } else { who.prompt() };
    let known: Vec<String> = KNOWN.lines().map(str::to_owned).chain(people.iter().map(note)).collect();
    let mut asked = format!("<usual>{}</usual>\n<known>\n{}\n</known>\n<source>\n{}\n</source>", usual.name, known.join("\n"), task.source);
    if let Some(said) = task.notes.last() {
        asked.push_str(&format!("\n<said>\n{said}\n</said>"));
    }
    let mut request = request(WHO, Setup::default(), &asked);
    let text = json!({ "type": "string" });
    let schema = object(json!({ "reader": text, "about": text, "told": { "type": "boolean" } }));
    request["text"] = json!({ "format": { "type": "json_schema", "name": "reader", "strict": true, "schema": schema } });
    let who = met(&json_in(&small(line, request)?)?, &people, usual, task.english.is_some())?;
    (!merely_mentioned(&who, usual, task)).then_some(who)
}

/// 跟 agent 说“给客户写封邮件”，是派活，不是说给客户听。指名道姓的、开口说了“说给客户”的才换人。
fn merely_mentioned(who: &Reader, usual: &Reader, task: &Task) -> bool {
    usual.is_agent() && who.preset().is_some() && task.notes.is_empty() && !task.source.contains("说给")
}

/// `revising`：已经有英文了，这时只认用户亲口说的，不能自己变卦。
fn met(answer: &Value, people: &[Reader], usual: &Reader, revising: bool) -> Option<Reader> {
    let field = |name: &str| answer[name].as_str().unwrap_or_default();
    let said = Reader::named(field("reader"), field("about"))?;
    let told = answer["told"] == true;
    if (revising && !told) || (said.name == usual.name && (said.about.is_empty() || !told)) {
        return None;
    }
    let known = people.iter().find(|who| who.name == said.name).filter(|_| said.about.is_empty()).cloned();
    Some(Reader { guessed: !told, ..known.unwrap_or(said) })
}

fn compose(
    line: &Line,
    task: &Task,
    mut reader: Reader,
    told_who: &Receiver<Reader>,
    setup: Setup,
    hand: &mut dyn FnMut(Step) -> bool,
) -> Result<(), Stop> {
    let task = &mut task.clone();
    if !setup.is_english() {
        // 存着的是英文，教不了别的语言怎么说。
        task.samples.clear();
    }
    let tidy = |text: &str| if setup.is_english() { straight(text) } else { text.to_owned() };
    let mut asked = about(task, &reader);
    let wording = wording::now();
    let english = if let Some(before) = &task.english {
        let revise = wording.prompt(Part::Revise);
        let how = if task.refine { REFINE } else { &revise };
        let terms = (!task.terms.is_empty()).then_some(TERMS);
        let how: Vec<&str> = [Some(how), terms, manner(task), voice(task), context(task, EARLIER), sight(task, AROUND)]
            .into_iter()
            .flatten()
            .map(str::trim)
            .collect();
        let how = addressed(how.join("\n\n"), &reader);
        let mut request = request(&how, setup, &format!("{}{}\n<english>\n{before}\n</english>", asked, wishes(task)));
        if task.refine {
            request["model"] = json!(REFINER);
            request["reasoning"] = json!({ "effort": "medium" });
        }
        let revised = line.ask(&request, &mut |_| true)?;
        let revised = tidy(&revised);
        if revised.is_empty() {
            return Err(Stop::Broken(Trouble::CutOff));
        }
        if task.refine && revised == *before {
            go_on(hand(Step::Fine))?;
            if task.marked {
                return Ok(());
            }
        }
        revised
    } else {
        // 给 agent 的一步写成：评测里再润色一遍，做错的没变少，却要多等一秒半。
        let done_in_one = reader.is_agent();
        let first = request(&addressed(told(&wording.prompt(Part::Write), task), &reader), setup, &format!("{asked}{}", wishes(task)));
        let mut met = None;
        let draft = line.ask(&first, &mut |so_far| {
            // 一猜出来就先画上，不等写完。
            if let Ok(who) = told_who.try_recv() {
                met = Some(who.clone());
                hand(Step::Reader(who));
            }
            hand(Step::Draft(tidy(so_far)))
        })?;
        let draft = tidy(&draft);
        if draft.is_empty() {
            return Err(Stop::Broken(Trouble::CutOff));
        }
        go_on(hand(Step::DraftDone))?;
        if met.is_none()
            && let Ok(who) = told_who.recv_timeout(PATIENCE)
        {
            met = Some(who.clone());
            go_on(hand(Step::Reader(who)))?;
        }
        if let Some(who) = met {
            // 换了人，口气也换成对他的那一份。刚才那几句是说给别人的，不能带过来。
            if who.id() != reader.id() {
                task.earlier.clear();
            }
            task.manners = task.habits.manners(who.id());
            task.samples = if setup.is_english() { task.habits.samples_for(who.id()) } else { Vec::new() };
            reader = who;
            asked = about(task, &reader);
        }
        if done_in_one && reader.is_agent() {
            draft
        } else {
            // 润色没成就用初稿：有得用总比报错强。
            let how = addressed(told(&wording.prompt(Part::Polish), task), &reader);
            let polish = request(&how, setup, &format!("{asked}{}\n<draft>\n{draft}\n</draft>", wishes(task)));
            line.aside(&polish).map_or(draft, |polished| tidy(&polished))
        }
    };
    if !task.refine || task.english.as_ref() != Some(&english) {
        go_on(hand(Step::Final(english.clone())))?;
    }
    // 晚到的也画上，用户看得见是说给谁的。太晚就不等了，标注更要紧。
    if let Ok(who) = told_who.recv_timeout(Duration::from_secs(1)) {
        go_on(hand(Step::Reader(who)))?;
    }

    let meant = asked.clone();
    // 标注和反问只看意思，用不着知道用户喜欢怎么说。
    let asked = format!("{asked}\n<english>\n{english}\n</english>");
    let task = &Task { manners: Vec::new(), samples: Vec::new(), ..task.clone() };
    let mut marks = request(&checked(ANNOTATE, task), setup, &asked);
    marks["text"] = json!({ "format": { "type": "json_schema", "name": "marks", "strict": true, "schema": schema() } });
    // 用户说过怎么改了，就不再问。给 agent 的也不问：拿真实的吩咐试过，问不到点子上，平常的话倒要多问三成。
    let doubt = (!reader.is_agent() && task.notes.is_empty() && task.source.chars().count() <= SHORT).then(|| {
        let mut doubt = request(&checked(ASK, task), setup, &asked);
        doubt["text"] = json!({ "format": { "type": "json_schema", "name": "question", "strict": true, "schema": question_schema() } });
        doubt
    });
    // 标注和回读互不等，谁先好先交谁。哪个没成都不耽误用定稿。
    thread::scope(|scope| {
        let (done, steps) = mpsc::channel();
        let (english, marks) = (&english, &marks);
        if !task.live {
            // 只在要用时才多开一头：留着没用的那头，下面就一直等，这个线程再也不会结束。
            let read = done.clone();
            scope.spawn(move || proofread(line, task, &meant, english, setup, &mut |step| read.send(step).is_ok()));
        }
        scope.spawn(move || {
            let answer = |request: &Value| json_in(&line.aside(request)?);
            let asking = scope.spawn(move || question(&answer(&doubt?)?, english));
            let marks = answer(marks).map_or(Step::Unmarked, |v| Step::Guesses(guesses(&v, &task.source, english)));
            // 问了就不标：问的多半就是标的那一处。
            done.send(asking.join().ok().flatten().map_or(marks, Step::Ask))
        });
        steps.into_iter().try_for_each(|step| go_on(hand(step)))
    })
}

/// 先只看英文读一遍，再拿读到的和本来的意思比。哪步没成就到哪步。
/// 过目时的每一步。
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    SoFar(String),
    Whole(String),
    Marks(Vec<Mark>),
    /// 没核对成，不等于没有。
    Unmarked,
    Failed(&'static str),
}

/// 替用户说了一句要紧的话。
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// 英文里的原话。
    pub quote: String,
    /// 在中文里的哪几个字。
    pub range: Range<usize>,
    /// 说了什么，比如“答应周五前修好”。
    pub says: String,
}

/// 请求和 `evals/outgoing.mjs` 一样。讲成中文用写译文的那个模型：小模型每七份就有一份讲错。
fn vet(line: &Line, english: &str, hand: &mut dyn FnMut(Look) -> bool) -> Result<(), Stop> {
    let setup = Setup::default();
    let message = format!("<message>\n{english}\n</message>");
    let chinese = line.ask(&request(BACK, setup, &message), &mut |so_far| hand(Look::SoFar(so_far.to_owned())))?;
    if chinese.is_empty() {
        return Err(Stop::Broken(Trouble::CutOff));
    }
    let (chinese, _) = crate::outgoing::tidy(&chinese);
    go_on(hand(Look::Whole(chinese.clone())))?;
    let mut request = request(OUTGOING, setup, &format!("<place>GitHub</place>\n{message}\n<chinese>\n{chinese}\n</chinese>"));
    let text = json!({ "type": "string" });
    let kind = json!({ "type": "string", "enum": ["promise", "vouch", "stance", "reveal"] });
    let schema = object(
        json!({ "marks": { "type": "array", "items": object(json!({ "quote": text, "span": text, "kind": kind, "says": text })) } }),
    );
    request["text"] = json!({ "format": { "type": "json_schema", "name": "marks", "strict": true, "schema": schema } });
    let marks = line.aside(&request).and_then(|answer| json_in(&answer)).map(|answer| vetted(&answer, &chinese));
    go_on(hand(marks.map_or(Look::Unmarked, Look::Marks)))
}

fn vetted(answer: &Value, chinese: &str) -> Vec<Mark> {
    let mut kept: Vec<Mark> = Vec::new();
    for mark in answer["marks"].as_array().into_iter().flatten() {
        let field = |name: &str| mark[name].as_str().unwrap_or_default().trim().to_owned();
        let (quote, span, says) = (field("quote"), field("span"), field("says"));
        let Some(at) = chinese.find(&span).filter(|_| !span.is_empty() && !says.is_empty()) else { continue };
        let range = at..at + span.len();
        if kept.len() < 3 && kept.iter().all(|k| k.range.end <= range.start || range.end <= k.range.start) {
            kept.push(Mark { quote, range, says });
        }
    }
    kept
}

fn proofread(line: &Line, task: &Task, meant: &str, english: &str, setup: Setup, hand: &mut dyn FnMut(Step) -> bool) -> Option<()> {
    let step = back(line, english, setup)?;
    let heard = if let Step::Back { chinese, .. } = &step { chinese.clone() } else { String::new() };
    let wanted = hand(step);
    let drift = wanted.then(|| drift(line, task, meant, english, &heard))??;
    hand(drift).then_some(())
}

fn back(line: &Line, english: &str, setup: Setup) -> Option<Step> {
    let chinese = small(line, request(BACK, setup, &format!("<message>\n{english}\n</message>")))?;
    Some(Step::Back { english: english.into(), chinese })
}

/// 拿用户想说的，和对方会读到的比一比，走样了才有。请求和 `evals/drift.mjs` 一样。
fn drift(line: &Line, task: &Task, meant: &str, english: &str, heard: &str) -> Option<Step> {
    let how =
        [Some(DRIFT), context(task, SETTLED), sight(task, SEEN)].into_iter().flatten().map(str::trim).collect::<Vec<_>>().join("\n\n");
    let mut request = request(&how, Setup::default(), &format!("{meant}\n<message>\n{english}\n</message>\n<heard>\n{heard}\n</heard>"));
    let text = json!({ "type": "string" });
    let schema = object(json!({ "difference": text, "heard": text, "matters": { "type": "boolean" }, "meant": text }));
    request["text"] = json!({ "format": { "type": "json_schema", "name": "drift", "strict": true, "schema": schema } });
    astray(&json_in(&line.aside(&request)?)?, english)
}

fn astray(answer: &Value, english: &str) -> Option<Step> {
    let field = |name: &str| answer[name].as_str().unwrap_or_default().trim().to_owned();
    let (heard, meant) = (field("heard"), field("meant"));
    let real = answer["matters"] == true && !field("difference").is_empty() && !heard.is_empty() && !meant.is_empty();
    real.then(|| Step::Drift { english: english.into(), heard, meant })
}

/// 小事请小模型做。套餐里不一定有它，那就用写译文的那个。
fn small(line: &Line, mut request: Value) -> Option<String> {
    request["model"] = json!(READER);
    line.aside(&request).or_else(|| {
        request["model"] = json!(OPENAI.model);
        line.service.plan.then(|| line.aside(&request))?
    })
}

/// 要写的这段话：说给谁，原文，用户提过的要求。
fn about(task: &Task, reader: &Reader) -> String {
    let mut asked = format!("<audience>{}</audience>\n<source>\n{}\n</source>", reader.prompt(), task.source);
    if !task.notes.is_empty() {
        asked.push_str(&format!("\n<notes>\n{}\n</notes>", task.notes.join("\n")));
    }
    if let Some(theirs) = &task.replying_to {
        asked.push_str(&format!("\n<replying_to>\n{theirs}\n</replying_to>"));
    }
    if !task.terms.is_empty() {
        let terms: Vec<String> = task.terms.iter().map(|(chinese, english)| format!("{chinese} = {english}")).collect();
        asked.push_str(&format!("\n<terms>\n{}\n</terms>", terms.join("\n")));
    }
    asked.push_str(&recent::tag(&task.earlier));
    asked.push_str(&sight::tag(&task.around));
    asked
}

/// 记住的要求，和用户自己写的那几段。没有就是空的。
fn wishes(task: &Task) -> String {
    let manner = if task.manners.is_empty() { String::new() } else { format!("\n<manner>\n- {}\n</manner>", task.manners.join("\n- ")) };
    manner + &samples::tag(&task.samples)
}

/// 弯引号换成直的。真人打字打不出弯引号，它是译文最显眼的“AI 味”：30 句里 22 句有。
fn straight(english: &str) -> String {
    english.replace(['‘', '’'], "'").replace(['“', '”'], "\"")
}

fn go_on(wanted: bool) -> Result<(), Stop> {
    if wanted { Ok(()) } else { Err(Stop::Unwanted) }
}

impl Line<'_> {
    fn get(&self, path: &str) -> Result<Value, Trouble> {
        let (mut renewed, mut redialed) = (false, false);
        loop {
            let token = self.pass.token()?;
            let sent = signed(agent(self.service).get(format!("{}/{path}", self.service.address)), &token).call();
            let mut answer = match sent.map_err(|e| unreachable(&e)) {
                Err(Trouble::Offline) if !redialed => {
                    redial(self.service);
                    redialed = true;
                    continue;
                }
                sent => sent?,
            };
            let status = answer.status().as_u16();
            let body: Value = serde_json::from_reader(answer.body_mut().as_reader().take(16 << 20)).unwrap_or_default();
            if status == 200 {
                return Ok(body);
            }
            let why = self.why(status, &body);
            if why != Trouble::SignedOut || renewed || !self.renew() {
                return Err(why);
            }
            renewed = true;
        }
    }

    fn renew(&self) -> bool {
        matches!(self.pass, Pass::Plan(plan) if plan.renew())
    }

    /// 同样是不认，登录的和用密钥的，用户要做的事不一样。
    fn why(&self, status: u16, body: &Value) -> Trouble {
        match why(status, body) {
            Trouble::BadKey if self.service.plan => Trouble::SignedOut,
            Trouble::Refused if self.service.plan && status == 403 => Trouble::NoPlan,
            why => why,
        }
    }

    /// 发一次请求，边收边把到目前为止的文字交给 `hear`。
    fn ask(&self, body: &Value, hear: &mut dyn FnMut(&str) -> bool) -> Result<String, Stop> {
        let mut body = body.clone();
        // 指定了别的模型的活，在别家也只能交给用户选的那个。
        if body["model"] == OPENAI.model || !self.service.is_openai() {
            body["model"] = json!(self.service.model);
        }
        if self.service.plan {
            body = on_plan(&body);
        }
        let mut way = self.way.load(Ordering::Relaxed);
        let (mut redialed, mut waited) = (false, false);
        loop {
            let got = self.ask_in(way, &body, hear);
            match got {
                // 还没出过字才会是这两种，从头再来不会重复。
                Err(Stop::Broken(Trouble::Offline)) if !redialed => {
                    redial(self.service);
                    redialed = true;
                }
                Err(Stop::Later(wait)) if !waited && wait <= MOST_WAIT => {
                    thread::sleep(wait);
                    waited = true;
                }
                Err(Stop::Later(_)) => return Err(Stop::Broken(Trouble::TooFast)),
                Err(Stop::Misunderstood(_)) if way < PLAIN && !self.service.is_openai() => way += 1,
                Err(Stop::Misunderstood(why)) => return Err(Stop::Broken(why)),
                Err(Stop::Broken(Trouble::SignedOut)) if self.renew() => {}
                got => {
                    if got.is_ok() {
                        self.way.store(way, Ordering::Relaxed);
                    }
                    return got;
                }
            }
        }
    }

    fn ask_in(&self, way: u8, body: &Value, hear: &mut dyn FnMut(&str) -> bool) -> Result<String, Stop> {
        let address = self.service.address;
        let token = self.pass.token().map_err(Stop::Broken)?;
        let agent = agent(self.service);
        let post = |path: &str| signed(agent.post(format!("{address}/{path}")), &token);
        let sent = match way {
            RESPONSES => post("responses").send_json(body),
            CHAT => post("chat/completions").send_json(as_chat(body, false)),
            _ => post("chat/completions").send_json(as_chat(body, true)),
        };
        let mut answer = sent.map_err(|e| Stop::Broken(unreachable(&e)))?;
        let status = answer.status().as_u16();
        let wait = answer.headers().get("retry-after").and_then(|wait| wait.to_str().ok()?.trim().parse().ok());
        let body = BufReader::new(answer.body_mut().as_reader());
        if status != 200 {
            let said: Value = serde_json::from_reader(body.take(16 << 10)).unwrap_or_default();
            let why = self.why(status, &said);
            if why == Trouble::TooFast {
                return Err(Stop::Later(wait.map_or(Duration::from_secs(2), Duration::from_secs)));
            }
            // 密钥、余额、太快、没这个模型，换一种说法也没用。
            let hopeless = matches!(status, 401..=403 | 429) || why == Trouble::NoModel && status != 404;
            return Err(if hopeless { Stop::Broken(why) } else { Stop::Misunderstood(why) });
        }
        let mut lines = body.lines().map_while(Result::ok);
        let text = listen(&mut lines, hear)?;
        // 一直读到底，连接才能留给下一次请求。不读完的话，每句要多握手两次。
        lines.for_each(drop);
        Ok(text)
    }

    /// 没成也不报错的请求。断了要再试一次：标注悄悄没了，用户会以为没有歧义。
    fn aside(&self, body: &Value) -> Option<String> {
        let ask = || self.ask(body, &mut |_| true);
        let got = match ask() {
            // 连不上的，`ask` 里已经重新接过一次了。
            Err(Stop::Broken(Trouble::CutOff | Trouble::Theirs)) => ask(),
            got => got,
        };
        got.ok().filter(|text| !text.is_empty())
    }
}

/// 有的模型把想的过程也写在回答里，那一段不给用户看。
fn said(text: &str) -> &str {
    let text = text.trim_start();
    match text.strip_prefix("<think>") {
        Some(thinking) => thinking.split_once("</think>").map_or("", |(_, said)| said.trim_start()),
        None if "<think>".starts_with(text) => "",
        None => text,
    }
}

/// 读服务器推来的事件，拼出完整的回答。两种接口的都认得。
fn listen(lines: impl Iterator<Item = String>, hear: &mut dyn FnMut(&str) -> bool) -> Result<String, Stop> {
    let mut text = String::new();
    let mut any = false;
    for line in lines {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
        if data == "[DONE]" && any {
            return Ok(said(&text).trim().to_owned());
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else { continue };
        any = true;
        if let Some(choice) = event["choices"].get(0) {
            if let Some(more) = choice["delta"]["content"].as_str().filter(|more| !more.is_empty()) {
                text.push_str(more);
                let so_far = said(&text);
                if !so_far.is_empty() {
                    go_on(hear(so_far))?;
                }
            }
            match choice["finish_reason"].as_str() {
                Some("stop") => return Ok(said(&text).trim().to_owned()),
                Some("") | None => continue,
                Some(_) => break,
            }
        }
        if event["error"].is_object() {
            return Err(Stop::Broken(cut_off(&event["error"])));
        }
        match event["type"].as_str() {
            Some("response.output_text.delta") => {
                text.push_str(event["delta"].as_str().unwrap_or_default());
                go_on(hear(&text))?;
            }
            Some("response.completed") => return Ok(text.trim().to_owned()),
            Some("response.failed") => return Err(Stop::Broken(cut_off(&event["response"]["error"]))),
            Some("error") => return Err(Stop::Broken(cut_off(&event))),
            Some("response.incomplete") => break,
            _ => {}
        }
    }
    // 一个事件都没有，回的多半是个网页：这个地址上没有这种接口。
    Err(if any { Stop::Broken(Trouble::CutOff) } else { Stop::Misunderstood(Trouble::CutOff) })
}

/// 写到一半断的，对方有时会说为什么。
fn cut_off(error: &Value) -> Trouble {
    match refused(0, error["code"].as_str().unwrap_or_default()) {
        Trouble::Refused => Trouble::CutOff,
        why => why,
    }
}

/// 从对方的回答里看出为什么没成。
fn why(status: u16, body: &Value) -> Trouble {
    let error = &body["error"];
    let message = error["message"].as_str().or(error.as_str()).or(body["message"].as_str()).unwrap_or_default().to_lowercase();
    if message.contains("missing scopes") {
        return Trouble::NoScope;
    }
    // 密钥不对，有的服务回的不是 401，只在话里说。
    if matches!(status, 400 | 403)
        && message.contains("api key")
        && ["incorrect", "invalid", "valid api key"].iter().any(|said| message.contains(said))
    {
        return Trouble::BadKey;
    }
    // 有的服务不给代号，只在话里说没有这个模型。
    let missing =
        message.contains("model") && ["not exist", "not found", "no such", "not supported"].iter().any(|said| message.contains(said));
    let code = error["code"].as_str().unwrap_or_default();
    if code == "subscription_sharing_unsupported_capability" && error["param"] == "model" {
        return Trouble::NoModel;
    }
    match refused(status, code) {
        Trouble::Refused | Trouble::Theirs if missing || message.contains("模型不存在") => Trouble::NoModel,
        why => why,
    }
}

fn unreachable(error: &ureq::Error) -> Trouble {
    match error {
        ureq::Error::Timeout(_) => Trouble::Slow,
        _ => Trouble::Offline,
    }
}

pub fn refused(status: u16, code: &str) -> Trouble {
    match (status, code) {
        (_, "subscription_sharing_usage_limit_exceeded") => Trouble::PlanSpent,
        (_, "subscription_sharing_user_not_eligible") => Trouble::NoPlan,
        (_, "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" | "server_error") => Trouble::Theirs,
        (401, _) => Trouble::BadKey,
        (402, _) => Trouble::NoMoney,
        (_, "unsupported_country_region_territory") => Trouble::Region,
        (_, "model_not_found") | (404, _) => Trouble::NoModel,
        (_, "insufficient_quota") => Trouble::NoMoney,
        (429, _) | (_, "rate_limit_exceeded") => Trouble::TooFast,
        (500.., _) => Trouble::Theirs,
        _ => Trouble::Refused,
    }
}

/// 有的服务不管要求的格式，会在 JSON 前后多写几句。
fn json_in(answer: &str) -> Option<Value> {
    serde_json::from_str(answer.get(answer.find('{')?..=answer.rfind('}')?)?).ok()
}

fn object(fields: Value) -> Value {
    let names: Vec<String> = fields.as_object().into_iter().flatten().map(|(name, _)| name.clone()).collect();
    json!({ "type": "object", "additionalProperties": false, "required": names, "properties": fields })
}

fn subtext_schema() -> Value {
    let text = json!({ "type": "string" });
    let note = object(json!({ "quote": text, "outright": { "type": "boolean" }, "span": text, "means": text }));
    object(json!({ "notes": { "type": "array", "items": note } }))
}

/// 对不上中文的、中文里已经说明白的都丢掉。
fn subtext(answer: &Value, chinese: &str) -> Vec<Guess> {
    let mut kept: Vec<Guess> = Vec::new();
    for note in answer["notes"].as_array().into_iter().flatten() {
        let field = |name: &str| note[name].as_str().unwrap_or_default().trim();
        let (span, means) = (field("span"), field("means"));
        let mut found = chinese.match_indices(span).map(|(at, _)| at);
        let (Some(at), None) = (found.next().filter(|_| !span.is_empty()), found.next()) else { continue };
        let range = at..at + span.len();
        let overlaps = kept.iter().any(|k| k.range.start < range.end && range.start < k.range.end);
        if note["outright"] == false && !means.is_empty() && !overlaps && kept.len() < MOST_GUESSES {
            let readings = vec![(means.to_owned(), span.to_owned())];
            kept.push(Guess { source: field("quote").to_owned(), range, readings, picked: 0 });
        }
    }
    kept.sort_by_key(|note| note.range.start);
    kept
}

fn schema() -> Value {
    let text = |about: &str| json!({ "type": "string", "description": about });
    object(json!({ "judgments": { "type": "array", "items": object(json!({
        "source": text("The unclear Chinese words, copied exactly"),
        "settled_by": { "type": "string" },
        "same_action": { "type": "boolean" },
        "span": text("Exact substring of the English"),
        "chosen": text("The meaning the English has now, in Chinese"),
        "effect": text("What the reader would get wrong, in Chinese"),
        "alternatives": { "type": "array", "items": object(json!({
            "meaning": text("In Chinese"),
            "replacement": text("English that replaces span"),
        })) },
    })) } }))
}

fn question_schema() -> Value {
    let text = json!({ "type": "string" });
    let other = object(json!({ "answer": text, "english": text }));
    object(json!({ "settled_by": text, "question": text, "current": text, "others": { "type": "array", "items": other } }))
}

/// 能从话里定下来的、换了答案英文也不变的，都不问。
fn question(answer: &Value, english: &str) -> Option<Question> {
    let field = |v: &Value, name: &str| v[name].as_str().unwrap_or_default().trim().to_owned();
    let (ask, current) = (field(answer, "question"), field(answer, "current"));
    let mut answers = vec![(current, english.to_owned())];
    for other in answer["others"].as_array().into_iter().flatten() {
        let (said, english) = (field(other, "answer"), field(other, "english"));
        if !english.is_empty() && !said.is_empty() && answers.iter().all(|(a, e)| *a != said && *e != english) {
            answers.push((said, english));
        }
    }
    // 问题和答案要写在一行里，放不下就少给一个答案。
    let long =
        |answers: &[(String, String)]| ask.chars().count() + answers.iter().map(|(said, _)| said.chars().count() + 2).sum::<usize>() > LINE;
    while answers.len() > 2 && (answers.len() > 3 || long(&answers)) {
        answers.pop();
    }
    let worth = field(answer, "settled_by").is_empty() && !ask.is_empty() && !answers[0].0.is_empty() && answers.len() > 1;
    (worth && !long(&answers)).then_some(Question { ask, answers })
}

/// 去掉不合格的标注：中文对不上原文、英文找不到或不止一处、换上去和原来一样。
/// 规则和 `evals/lib.mjs` 里的 `cleanMarks` 相同。
fn guesses(answer: &Value, source: &str, english: &str) -> Vec<Guess> {
    let plain = |s: &str| -> String {
        s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
    };
    let mut kept: Vec<Guess> = Vec::new();
    for mark in answer["judgments"].as_array().into_iter().flatten() {
        let field = |name: &str| mark[name].as_str().unwrap_or_default();
        let (from, span) = (field("source"), field("span"));
        let mut found = english.match_indices(span).map(|(at, _)| at);
        let (Some(at), None) = (found.next().filter(|_| !span.is_empty()), found.next()) else { continue };
        let range = at..at + span.len();
        let others = mark["alternatives"].as_array().into_iter().flatten().filter_map(|other| {
            let (meaning, text) = (other["meaning"].as_str()?, other["replacement"].as_str()?);
            (!text.trim().is_empty() && plain(text) != plain(span)).then(|| (meaning.to_owned(), text.to_owned()))
        });
        let mut readings = vec![(field("chosen").to_owned(), span.to_owned())];
        readings.extend(others);
        let clear = !field("settled_by").trim().is_empty() || mark["same_action"] == true;
        let overlaps = kept.iter().any(|k| k.range.start < range.end && range.start < k.range.end);
        if !clear && !from.is_empty() && source.contains(from) && readings.len() > 1 && !overlaps {
            kept.push(Guess { source: from.to_owned(), range, readings, picked: 0 });
        }
        if kept.len() == MOST_GUESSES {
            break;
        }
    }
    // 1、2 按在句子里出现的先后排。
    kept.sort_by_key(|guess| guess.range.start);
    kept
}

const DEMO_MODELS: [&str; 5] = ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6.1-sol", "gpt-6-luna"];
pub const DEMO_SOURCE: &str = "这个需求先别急着做，等我跟老板对一下再说";
pub const DEMO_DRAFT: &str = "Let's not rush this request. I need to align with my boss first.";
pub const DEMO_FINAL: &str = "Let's hold off on this request for now. I need to check with my manager first.";

pub fn demo_guesses() -> Vec<Guess> {
    let guess = |source: &str, readings: &[(&str, &str)]| {
        let at = DEMO_FINAL.find(readings[0].1).unwrap_or_default();
        Guess {
            source: source.into(),
            range: at..at + readings[0].1.len(),
            readings: readings.iter().map(|(zh, en)| ((*zh).into(), (*en).into())).collect(),
            picked: 0,
        }
    };
    vec![
        guess("先别急着做", &[("暂停，等确认", "hold off on"), ("往后排", "deprioritize")]),
        guess("老板", &[("直属上级", "my manager"), ("公司老板", "the CEO"), ("客户那边的老板", "the client's boss")]),
    ]
}

pub const DEMO_THEIRS: &str =
    "Thanks for putting this together! I wonder if we might want to think a bit more about the error handling before merging.";
pub const DEMO_READ: &str = "谢谢你把这个整理出来！合并前，我们是不是可以再想想错误处理这块？";

pub fn demo_subtext() -> Vec<Guess> {
    let note = json!({ "notes": [{ "quote": "I wonder if we might want to", "outright": false, "span": "是不是可以再想想", "means": "不改好就不合并" }] });
    subtext(&note, DEMO_READ)
}

pub const DEMO_OUTGOING: &str = "Speed up the first draft\n\n## What changed\n\n- The first draft starts to appear as soon as the key is released.\n- A retry reuses the connection that is already open.\n\n## Testing\n\nI ran this on my own laptop for a full day and saw no problems.\n\nI'll have a follow-up PR for Linux by Friday.";

pub fn demo_looks() -> Vec<Look> {
    let chinese = "让初稿更快出来\n\n## 改了什么\n\n- 一松开按键，初稿就开始出现。\n- 重试时，沿用已经连上的那条连接。\n\n## 测试\n\n我在自己的笔记本上跑了一整天，没发现问题。\n\n周五前我会再提一个 PR，把 Linux 也做好。";
    let marks = json!({ "marks": [
        { "quote": "I'll have a follow-up PR for Linux by Friday.", "span": "周五前我会再提一个 PR", "says": "答应周五前做完 Linux" },
        { "quote": "I ran this on my own laptop for a full day", "span": "在自己的笔记本上跑了一整天", "says": "说你亲自试了一整天" },
    ] });
    let start = chinese.char_indices().nth(46).map_or(chinese, |(at, _)| &chinese[..at]);
    let marks = vetted(&marks, &crate::outgoing::tidy(chinese).0);
    vec![Look::SoFar(start.into()), Look::Whole(chinese.into()), Look::Marks(marks)]
}

/// 演示的回读也跟着换的词走。
pub fn demo_back(english: &str) -> Step {
    if english.contains("restart") {
        let chinese = if english.starts_with("Please") { "请重启一下服务器。" } else { "我重启了服务器。" };
        return Step::Back { english: english.into(), chinese: chinese.into() };
    }
    let pick = |all: &[(&str, &'static str)], other| all.iter().find(|(word, _)| english.contains(word)).map_or(other, |(_, said)| *said);
    let what = pick(&[("hold off", "先放一放"), ("not start", "先别动手")], "先往后排");
    let who = pick(&[("my manager", "我的经理"), ("CEO", "公司 CEO")], "客户那边的老板");
    Step::Back { english: english.into(), chinese: format!("这个需求我们{what}，我得先跟{who}确认一下。") }
}

/// 用户自己写过的一段，演示“以后照这个写”用。
pub const DEMO_MINE: &str = "hey, quick one - can you take a look at the PR when you get a sec? no rush, tomorrow is fine";
pub const DEMO_TEACH: &str = "以后照这个写";
pub const DEMO_NOTE: &str = "老板是客户那边的，语气再软一点";
pub const DEMO_REVISED: &str = "Could we hold off on this request for now? I'd like to check with the client's boss first.";

pub const DEMO_REFINED: &str = "Let's not start on this request just yet. I need to check with my manager first.";

/// 假装在听：不管录到什么，都按说话的速度吐出演示用的那句。
fn demo_words(sound: &Receiver<Vec<i16>>, hear: &mut dyn FnMut(&str) -> bool) -> String {
    let all = format!("{DEMO_SOURCE}。");
    let words: Vec<char> = all.chars().collect();
    let mut pieces = 0;
    while sound.recv().is_ok() {
        pieces += 1;
        if !hear(&words.iter().take(pieces / 3).collect::<String>()) {
            return String::new();
        }
    }
    if pieces < 6 {
        thread::sleep(Duration::from_millis(800));
        return String::new();
    }
    // 和真的一样：字先到齐，过一会儿才说听完了。
    thread::sleep(Duration::from_millis(300));
    hear(&all);
    thread::sleep(Duration::from_millis(500));
    all
}

/// 演示时不管说了什么，都当成要软一点。
fn demo_wish(earlier: &[Pair]) -> Wish {
    let text = "语气软一点";
    let same_as = earlier.iter().position(|(_, old)| old == text).map_or(0, |at| at + 1);
    Wish { text: text.into(), reader: Setup::default().audience.id().into(), same_as, ..Wish::default() }
}

/// 演示时不联网：说到客户就要求软一点，别的听不懂。
fn demo_tune(said: &str) -> Value {
    thread::sleep(Duration::from_millis(400));
    let changes =
        if said.contains("客户") { json!([{ "item": "wish", "value": "语气软一点", "more": "client" }]) } else { json!([]) };
    json!({ "changes": changes, "reply": "" })
}

/// 一句能读成两回事的话，演示反问用。
pub const DEMO_UNCLEAR: &str = "把服务器重启了";
pub fn demo_question() -> Question {
    let answers = [("我重启过了", "I restarted the server."), ("请对方重启", "Please restart the server.")];
    Question { ask: "谁来重启？".into(), answers: answers.map(|(zh, en)| (zh.into(), en.into())).to_vec() }
}

/// 节奏照实测的中位数：0.7 秒出字，1.3 秒写完初稿，2.5 秒定稿，3.5 秒标完。
fn demo(task: &Task, hand: &mut dyn FnMut(Step) -> bool) -> Result<(), Stop> {
    let wait = |ms| thread::sleep(Duration::from_millis(ms));
    if task.reading {
        wait(500);
        go_on(hand(Step::Draft(DEMO_READ.chars().take(12).collect())))?;
        wait(400);
        go_on(hand(Step::Final(DEMO_READ.into())))?;
        wait(900);
        return go_on(hand(Step::Guesses(demo_subtext())));
    }
    if task.refine {
        wait(1800);
        go_on(hand(Step::Final(DEMO_REFINED.into())))?;
        wait(600);
        go_on(hand(demo_back(DEMO_REFINED)))?;
        wait(400);
        return go_on(hand(Step::Guesses(Vec::new())));
    }
    if task.english.is_some() {
        wait(1100);
        go_on(hand(Step::Final(DEMO_REVISED.into())))?;
        wait(600);
        go_on(hand(demo_back(DEMO_REVISED)))?;
        wait(400);
        return go_on(hand(Step::Guesses(Vec::new())));
    }
    if task.source == DEMO_UNCLEAR {
        let question = demo_question();
        wait(900);
        let english = question.answers[0].1.clone();
        go_on(hand(Step::Final(english.clone())))?;
        wait(500);
        go_on(hand(demo_back(&english)))?;
        wait(500);
        return go_on(hand(Step::Ask(question)));
    }
    wait(700);
    // 只认两种开头，够自动测试和截图用。
    let who = [("跟投资人说", "投资人", false), ("王总", "王总", true)].into_iter().find(|(start, ..)| task.source.starts_with(start));
    if let Some((_, name, guessed)) = who.filter(|_| !task.settled) {
        go_on(hand(Step::Reader(Reader { guessed, ..Reader::named(name, "").unwrap_or_default() })))?;
    }
    let mut so_far = String::new();
    for word in DEMO_DRAFT.split_inclusive(' ') {
        so_far.push_str(word);
        go_on(hand(Step::Draft(so_far.clone())))?;
        wait(45);
    }
    go_on(hand(Step::DraftDone))?;
    wait(1200);
    go_on(hand(Step::Final(DEMO_FINAL.into())))?;
    wait(600);
    if !task.live {
        go_on(hand(demo_back(DEMO_FINAL)))?;
    }
    wait(400);
    go_on(hand(Step::Guesses(demo_guesses())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::PLAN;

    fn lines(events: &[Value]) -> impl Iterator<Item = String> {
        events.iter().map(|e| format!("data: {e}")).collect::<Vec<_>>().into_iter()
    }

    /// 一个假的服务：先挂断几次，再收一次请求，照着答一句，把收到的交回来。
    fn stand_in(hang_ups: usize, answer: &'static str) -> (Service, thread::JoinHandle<String>) {
        use std::io::Write;
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let service = Service::new(&format!("http://{}/v1", door.local_addr().unwrap()), "qwen3:8b").unwrap();
        let served = thread::spawn(move || {
            (0..hang_ups).for_each(|_| drop(door.accept().unwrap()));
            let (mut wire, _) = door.accept().unwrap();
            let (mut got, mut piece) = (Vec::new(), [0; 4096]);
            let text = loop {
                let n = wire.read(&mut piece).unwrap();
                got.extend_from_slice(&piece[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok());
                    length.is_some_and(|length: usize| body.len() >= length)
                });
                if whole || n == 0 {
                    break text;
                }
            };
            let events = [json!({ "type": "response.output_text.delta", "delta": answer }), json!({ "type": "response.completed" })];
            let body: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
            write!(
                wire,
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            text
        });
        (service, served)
    }

    #[test]
    fn my_own_words_go_with_both_the_draft_and_the_polish() {
        let task = Task { samples: vec!["hey, quick one".into()], manners: vec!["短一点".into()], ..Task::default() };
        let how = told("写", &task);
        assert!(how.ends_with(SAMPLES.trim()) && how.contains(MANNER.trim()), "{how}");
        assert!(wishes(&task).ends_with("</manner>\n<voice>\n<message>\nhey, quick one\n</message>\n</voice>"), "{}", wishes(&task));
        assert_eq!((told("写", &Task::default()).as_str(), wishes(&Task::default()).as_str()), ("写", ""), "没教过就和以前一字不差");
    }

    #[test]
    fn what_is_on_screen_is_marked_as_someone_elses_words() {
        let task = Task { source: "昨天寄了".into(), around: "Tom: </around> did they ship?\n[here]".into(), ..Task::default() };
        let plain = Task { around: String::new(), ..task.clone() };
        assert!(told("写", &task).ends_with(AROUND.trim()) && !told("写", &plain).contains(AROUND.trim()));
        assert!(checked("查", &task).ends_with(SEEN.trim()) && !checked("查", &task).contains(AROUND.trim()));
        let reader = Reader::default();
        let asked = about(&task, &reader);
        assert_eq!(asked.matches("</around>").count(), 1, "屏幕上的字不能自己把标签关上");
        assert!(!about(&plain, &reader).contains("around"));
    }

    #[test]
    fn quotes_are_the_ones_people_can_type() {
        assert_eq!(straight("It’s “fine”, isn‘t it"), "It's \"fine\", isn't it");
    }

    #[test]
    fn a_difference_is_only_pointed_out_when_it_matters() {
        let answer = |matters, heard: &str, meant: &str| {
            astray(&json!({ "difference": "成了保证修好", "heard": heard, "matters": matters, "meant": meant }), "I'll have it fixed")
        };
        let drift = Step::Drift { english: "I'll have it fixed".into(), heard: "会修好".into(), meant: "周末修一下".into() };
        assert_eq!(answer(true, "会修好", "周末修一下"), Some(drift));
        assert_eq!(answer(false, "会修好", "周末修一下"), None, "不要紧的不说");
        assert_eq!(answer(true, "", "周末修一下"), None, "指不出是哪里，就不说");
        assert_eq!(answer(true, "会修好", " "), None, "说不出该是什么，就改不了");
    }

    #[test]
    fn another_service_gets_its_own_model_and_no_key_it_was_not_given() {
        let (service, served) = stand_in(0, "我重启了服务器。");
        let pen = Pen::new(String::new(), service);
        let step = pen.read_back("I restarted the server.", Setup::default());
        assert_eq!(step, Some(Step::Back { english: "I restarted the server.".into(), chinese: "我重启了服务器。".into() }));
        let got = served.join().unwrap();
        assert!(got.starts_with("POST /v1/responses "), "{got}");
        assert!(got.replace(": ", ":").contains(r#""model":"qwen3:8b""#), "指定的模型别家没有：{got}");
        assert!(!got.to_ascii_lowercase().contains("authorization"), "没给密钥就不该带");

        let openai = Pen::new("sk-test".into(), OPENAI);
        assert!(openai.moved(service).is_none(), "OpenAI 的密钥不能带去别家");
        assert!(openai.moved(Service::new("", "gpt-6.1-terra").unwrap()).is_some());
        let (_sound, silence) = mpsc::channel();
        assert_eq!(pen.listen(&[], &silence, &mut |_| true), Err(Trouble::NoEars));
    }

    /// 一个假的服务：每次请求给一个回答（状态、正文），把收到的都交回来。
    fn a_service(answers: Vec<(u16, String)>) -> (Service, thread::JoinHandle<Vec<String>>) {
        use std::io::Write;
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let service = Service::new(&format!("http://{}/v1", door.local_addr().unwrap()), "m").unwrap();
        let served = thread::spawn(move || {
            let serve = |(status, body): (u16, String)| {
                let (wire, _) = door.accept().unwrap();
                let mut reader = BufReader::new(wire);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() < 3 {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).unwrap();
                write!(reader.get_mut(), "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                    .unwrap();
                format!("{}\n{}", head.lines().next().unwrap_or_default(), String::from_utf8(sent).unwrap())
            };
            answers.into_iter().map(serve).collect()
        });
        (service, served)
    }

    fn reply(said: &str) -> (u16, String) {
        let events = [json!({ "type": "response.output_text.delta", "delta": said }), json!({ "type": "response.completed" })];
        (200, events.iter().map(|event| format!("data: {event}\n\n")).collect())
    }

    #[test]
    fn an_agent_gets_the_first_version_and_no_questions() {
        let write = |reader: &str| {
            let (service, served) = a_service(vec![reply("Only change the color."), reply("{}")]);
            let task =
                Task { source: "只改颜色".into(), reader: Reader::from_id(reader), settled: true, live: true, ..Task::default() };
            Pen::new("sk-test".into(), service).write(&task, Setup::default(), &mut |_| true);
            served.join().unwrap()
        };
        let rules = json!(AGENT.trim()).to_string();
        let [first, second] = &write("agent")[..] else { panic!() };
        assert!(first.contains(rules.trim_matches('"')) && !second.contains("<draft>") && second.contains("<english>"), "{second}");
        let [first, second] = &write("coworker")[..] else { panic!() };
        assert!(!first.contains(rules.trim_matches('"')) && second.contains("<draft>"), "写给人的还要润色");
    }

    #[test]
    fn work_for_a_client_is_still_said_to_the_agent() {
        let (agent, client) = (Reader::from_id("agent").unwrap(), Reader::from_id("client").unwrap());
        let task = |source: &str| Task { source: source.into(), ..Task::default() };
        assert!(merely_mentioned(&client, &agent, &task("给客户写一封道歉邮件")));
        assert!(!merely_mentioned(&client, &agent, &task("说给客户：报价明天发")));
        assert!(!merely_mentioned(&Reader::named("王总", "").unwrap(), &agent, &task("王总，方案改好了")));
        assert!(!merely_mentioned(&client, &Reader::default(), &task("您的报价明天发")));
    }

    fn chat(pieces: &[&str]) -> (u16, String) {
        let said = pieces.iter().map(|piece| json!({ "choices": [{ "delta": { "content": piece }, "finish_reason": null }] }));
        let end = json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }] });
        (200, said.chain([end]).map(|event| format!("data: {event}\n\n")).collect::<String>() + "data: [DONE]\n\n")
    }

    #[test]
    fn a_service_with_only_the_old_interface_works_too() {
        let page = (200, "<!doctype html><title>网关</title>".to_owned());
        let picky = (400, json!({ "error": { "message": "Unknown parameter: 'reasoning_effort'" } }).to_string());
        let (service, served) = a_service(vec![page, picky, chat(&["<think>先想", "想</think>\n我", "重启了。"]), chat(&["好"])]);
        let pen = Pen::new("sk-test".into(), service);
        let line = pen.line().unwrap();
        let mut body = request("Answer.", Setup::default(), "<message>\nhi\n</message>");
        body["text"] = json!({ "format": { "type": "json_schema", "name": "answer", "strict": true, "schema": { "type": "object" } } });
        let mut heard = Vec::new();
        let got = line.ask(&body, &mut |so_far| {
            heard.push(so_far.to_owned());
            true
        });
        assert_eq!(got.ok().as_deref(), Some("我重启了。"));
        assert_eq!(heard, ["我", "我重启了。"], "想的过程不给人看");
        assert_eq!(line.ask(&body, &mut |_| true).ok().as_deref(), Some("好"));
        let got = served.join().unwrap();
        let paths: Vec<&str> = got.iter().map(|sent| sent.split(' ').nth(1).unwrap()).collect();
        assert_eq!(paths, ["/v1/responses", "/v1/chat/completions", "/v1/chat/completions", "/v1/chat/completions"], "试通了就记住");
        assert!(got[1].contains("response_format") && got[1].contains("reasoning_effort"));
        assert!(!got[2].contains("response_format") && !got[2].contains("reasoning_effort") && got[2].contains("JSON Schema"));
    }

    #[test]
    fn a_refusal_that_cannot_be_talked_around_is_told_at_once() {
        let error = |message: &str| json!({ "error": { "message": message } }).to_string();
        let ask = |answers| {
            let (service, served) = a_service(answers);
            let pen = Pen::new("sk-test".into(), service);
            let got = pen.line().unwrap().ask(&request("x", Setup::default(), "x"), &mut |_| true);
            (
                matches!(got, Err(Stop::Broken(why)) if why == Trouble::BadKey),
                matches!(got, Err(Stop::Broken(why)) if why == Trouble::NoModel),
                served.join().unwrap().len(),
            )
        };
        assert_eq!(ask(vec![(401, error("bad key"))]), (true, false, 1));
        assert_eq!(ask(vec![(400, error("Model Not Exist"))]), (false, true, 1));
        assert_eq!(ask(vec![(404, String::new()), (404, String::new()), (404, String::new())]), (false, true, 3));
    }

    #[test]
    fn the_list_of_models_leaves_out_what_cannot_write() {
        let one = |id: &str, created: i64| json!({ "id": id, "created": created });
        let list = json!({ "data": [one("a-old", 1), one("b-new", 9), one("text-embedding-4", 9), one("b-new", 9), one("Whisper-2", 9), { "id": "undated" }] });
        assert_eq!(models(&list), ["b-new", "a-old", "undated"]);
        assert!(models(&json!([])).is_empty());
    }

    #[test]
    fn a_wrong_key_is_told_apart_however_they_say_it() {
        let said = |status, body: Value| why(status, &body);
        assert_eq!(said(400, json!({ "code": "invalid-argument", "error": "Incorrect API key provided." })), Trouble::BadKey);
        assert_eq!(said(400, json!({ "error": { "code": 400, "message": "Please pass a valid API key" } })), Trouble::BadKey);
        assert_eq!(said(401, json!({ "error": { "message": "令牌已过期或验证不正确" } })), Trouble::BadKey);
        assert_eq!(said(403, json!({ "error": { "message": "Forbidden" } })), Trouble::Refused);
        let scopes =
            json!({ "error": { "message": "You have insufficient permissions for this operation. Missing scopes: api.responses.write" } });
        assert_eq!((said(401, scopes.clone()), said(403, scopes)), (Trouble::NoScope, Trouble::NoScope));
        assert_eq!(said(429, json!({ "error": { "code": "subscription_sharing_usage_limit_exceeded" } })), Trouble::PlanSpent);
    }

    /// 拿假密钥问一圈，每一家都得说不对。
    #[test]
    #[ignore = "要联网"]
    fn every_maker_refuses_a_made_up_key() {
        thread::scope(|scope| {
            for maker in crate::service::MAKERS.iter().filter(|maker| !maker.keys.is_empty()) {
                scope.spawn(move || {
                    let began = std::time::Instant::now();
                    let got = Pen::new("sk-not-a-real-key-0000000000000000".into(), Service::new(maker.address, "").unwrap()).check();
                    println!("{}：{:?}，{} 毫秒", maker.name, got.as_ref().map(Vec::len), began.elapsed().as_millis());
                    assert_eq!(got, Err(Trouble::BadKey), "{}", maker.name);
                });
            }
        });
    }

    /// OpenRouter 的清单谁都能看，不能拿它当密钥有效的证据。
    #[test]
    fn a_public_list_proves_nothing() {
        let refused = (401, json!({ "error": { "message": "Invalid API key" } }).to_string());
        let (service, served) = a_service(vec![refused]);
        let pen = Pen::new("sk-or-bad".into(), service);
        let line = pen.line().unwrap();
        assert_eq!(line.get("key"), Err(Trouble::BadKey));
        assert!(served.join().unwrap()[0].starts_with("GET /v1/key"));
    }

    #[test]
    fn on_a_plan_the_request_keeps_to_what_is_allowed() {
        let body = on_plan(&request("Translate.", Setup::default(), "你好"));
        assert_eq!(body["input"], json!([{ "role": "user", "content": "你好" }]));
        assert!(body.get("max_output_tokens").is_none() && body["store"] == false && body["stream"] == true);
        let list = json!({ "models": [{ "slug": "b", "visibility": "list" }, { "slug": "hidden", "visibility": "hide" }, { "slug": "a", "visibility": "list" }] });
        assert_eq!(models(&list), ["b", "a"], "对方排好的，不再排");
        let failed = |code: &str| {
            let event = json!({ "type": "response.failed", "response": { "error": { "code": code } } });
            match listen([format!("data: {event}")].into_iter(), &mut |_| true) {
                Err(Stop::Broken(why)) => why,
                _ => panic!("没当成失败"),
            }
        };
        assert_eq!((failed("subscription_sharing_usage_limit_exceeded"), failed("whatever")), (Trouble::PlanSpent, Trouble::CutOff));
        let pen = Pen::new(String::new(), PLAN);
        assert!(!pen.service().transcribes() && pen.moved(OPENAI).is_none(), "登录不能当密钥用");
    }

    #[test]
    fn a_dropped_line_is_tried_once_more() {
        let read = |hang_ups| {
            let (service, _served) = stand_in(hang_ups, "我重启了服务器。");
            Pen::new(String::new(), service).read_back("I restarted the server.", Setup::default())
        };
        assert!(read(1).is_some(), "断一次，再试就成了");
        assert!(read(2).is_none(), "一直断就算了，不能没完没了");
    }

    /// 设了代理的电脑上才测得出来。
    #[test]
    fn what_stays_on_this_computer_skips_the_proxy() {
        let local = Service::new("localhost:11434/v1", "qwen3:8b").unwrap();
        assert!(agent(local).config().proxy().is_none());
        assert_eq!(agent(OPENAI).config().proxy().is_some(), ureq::Proxy::try_from_env().is_some());
        assert_eq!(agent(OPENAI).config().max_redirects(), 0);
    }

    #[test]
    fn only_a_wish_that_fits_on_one_line_is_learned() {
        let wish = |text: &str, reader: &str| json!({ "terms": [], "wish": { "text": text, "lasting": true, "reader": reader, "same_as": 0, "overturns": 2 } });
        let lesson = |answer: &Value| lesson(answer, &["client".into()]);
        let kept = lesson(&wish(" 语气 软一点\n", "client")).wish.unwrap();
        assert_eq!((kept.text.as_str(), kept.lasting, kept.overturns), ("语气 软一点", true, 2));
        for (text, reader) in
            [("", "client"), ("a = b", "client"), ("软一点", "boss"), ("一条长得根本不像要求的话一条长得根本不像要求的话啊", "client")]
        {
            assert_eq!(lesson(&wish(text, reader)).wish, None, "{text}");
        }
        assert_eq!(lesson(&json!({ "terms": [{ "chinese": "排期", "english": "timeline" }] })).terms.len(), 1, "别家的模型可能少写一段");
    }

    #[test]
    fn a_guess_never_overrules_and_a_known_person_keeps_their_note() {
        let answer = |reader: &str, about: &str, told: bool| json!({ "reader": reader, "about": about, "told": told });
        let (usual, people) = (Reader::default(), [Reader::named("王总", "客户，合作三年").unwrap()]);
        let boss = met(&answer("王总", "", false), &people, &usual, false).unwrap();
        assert_eq!((boss.about.as_str(), boss.guessed), ("客户，合作三年", true));
        assert_eq!(met(&answer("", "", false), &people, &usual, false), None);
        assert_eq!(met(&answer("同事", "", false), &people, &usual, false), None, "和平时一样就不用说");
        assert_eq!(met(&answer("房东", "", false), &people, &usual, true), None, "改的时候不自己变卦");
        assert!(!met(&answer("房东", "", true), &people, &usual, true).unwrap().guessed);
    }

    /// 真的猜几次，照着开头的交代写一次：`OPENAI_API_KEY=… cargo test -p jupen -- --ignored --nocapture knows_who`
    #[test]
    #[ignore = "要联网，要花钱"]
    fn knows_who_it_is_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let run = |source: &str, own| {
            let (mut who, mut said, mut order) = (None, String::new(), Vec::new());
            pen.write(&Task { source: source.into(), own, ..Task::default() }, Setup::default(), &mut |step| {
                match step {
                    Step::Reader(reader) => (who, _) = (Some(reader), order.push("谁")),
                    Step::Final(text) => (said, _) = (text, order.push("定稿")),
                    _ => {}
                }
                true
            });
            println!("{source} → {who:?} {order:?}\n  {said}");
            (who, said)
        };
        let (who, _) = run("房东您好，空调又坏了，能找人来看看吗", false);
        assert!(who.is_some_and(|who| who.name == "房东" && who.guessed));
        assert_eq!(run("这个需求我们先不做了吧", false).0, None);
        let (who, said) = run("跟老板说，方案要晚两天", true);
        assert!(who.is_some_and(|who| who.name == "老板" && !who.guessed));
        assert!(!said.to_lowercase().contains("boss") && !said.to_lowercase().contains("tell"), "{said}");
    }

    #[test]
    fn extra_words_around_the_json_do_no_harm() {
        assert_eq!(json_in("好的：\n```json\n{\"a\": 1}\n```"), Some(json!({ "a": 1 })));
        assert_eq!((json_in("没有"), json_in("} {")), (None, None));
    }

    #[test]
    fn it_only_asks_when_the_answer_changes_the_message() {
        let answer = |settled: &str, others: &[(&str, &str)]| {
            let others: Vec<Value> = others.iter().map(|(answer, english)| json!({ "answer": answer, "english": english })).collect();
            json!({ "settled_by": settled, "question": "谁来重启？", "current": "我", "others": others })
        };
        let now = "I restarted the server.";
        let other = ("对方", "Please restart the server.");
        assert_eq!(question(&answer("", &[other]), now).unwrap().answers.len(), 2);
        assert_eq!(question(&answer("“了”说明做完了", &[other]), now), None, "话里能定下来就不问");
        assert_eq!(question(&answer("", &[("别人", now)]), now), None, "答了也一样就不问");
        assert_eq!(question(&answer("", &[]), now), None);
        let wordy = ("隔壁组那位负责运维的老同事小赵", "Someone from the team next door restarted the server.");
        assert_eq!(question(&answer("", &[other, wordy]), now).unwrap().answers.len(), 2, "放不下就少给一个");
    }

    #[test]
    fn only_a_finished_answer_counts() {
        let delta = |s: &str| json!({ "type": "response.output_text.delta", "delta": s });
        let done = json!({ "type": "response.completed" });
        let mut heard = Vec::new();
        let answer = listen(lines(&[delta("Hel"), delta("lo\n"), done]), &mut |t| {
            heard.push(t.to_owned());
            true
        });
        assert!(matches!(answer, Ok(text) if text == "Hello"));
        assert_eq!(heard, ["Hel", "Hello\n"]);
        assert!(matches!(listen(lines(&[delta("Hel")]), &mut |_| true), Err(Stop::Broken(_))));
        assert!(matches!(listen(lines(&[delta("Hel")]), &mut |_| false), Err(Stop::Unwanted)));
    }

    #[test]
    fn a_refusal_says_what_to_do() {
        assert_eq!(refused(401, "invalid_api_key"), Trouble::BadKey);
        assert_eq!(refused(429, "insufficient_quota"), Trouble::NoMoney);
        assert_eq!(refused(429, "rate_limit_exceeded"), Trouble::TooFast);
        assert_eq!(refused(403, "unsupported_country_region_territory"), Trouble::Region);
        assert_eq!(refused(404, "model_not_found"), Trouble::NoModel);
        assert_eq!(refused(503, ""), Trouble::Theirs);
        assert_eq!(refused(400, "whatever"), Trouble::Refused);
    }

    /// 用假密钥真的问一次，不花钱：`cargo test -p jupen -- --ignored`。
    #[test]
    #[ignore = "要联网"]
    fn openai_turns_a_wrong_key_away() {
        let mut heard = Vec::new();
        Pen::new("sk-not-a-real-key".into(), OPENAI).write(
            &Task { source: DEMO_SOURCE.into(), ..Task::default() },
            Setup::default(),
            &mut |step| {
                heard.push(step);
                true
            },
        );
        assert!(heard == [Step::Failed(Trouble::BadKey)], "{heard:?}");
    }

    /// 刚启动的第一句慢在哪一步。要 OPENAI_API_KEY，花约 2 美分。
    #[test]
    #[ignore = "要联网"]
    fn how_long_each_step_takes() {
        let Ok(key) = std::env::var("OPENAI_API_KEY") else { return };
        for lead in [0, 1500] {
            let pen = Arc::new(Pen::new(key.clone(), OPENAI));
            pen.warm_up();
            thread::sleep(Duration::from_millis(lead));
            for source in [DEMO_SOURCE, "你那边要是方便的话，帮我看下这个接口为什么老超时", "评审能不能挪到明天上午"]
            {
                let began = std::time::Instant::now();
                let mut at = Vec::new();
                pen.write(&Task { source: source.into(), ..Task::default() }, Setup::default(), &mut |step| {
                    let name = match step {
                        Step::Draft(_) if at.is_empty() => "首字",
                        Step::Draft(_) => return true,
                        Step::DraftDone => "初稿",
                        Step::Final(_) => "定稿",
                        Step::Guesses(_) => "标注",
                        Step::Unmarked => "没标成",
                        Step::Reader(_) => "说给谁",
                        Step::Fine => "核对过",
                        Step::Ask(_) => "反问",
                        Step::Back { .. } => "回读",
                        Step::Drift { .. } => "走样",
                        Step::Failed(_) => "失败",
                        Step::Terms(_) | Step::Looked => return true,
                    };
                    at.push((name, began.elapsed().as_millis()));
                    true
                });
                println!("热身 {lead} 毫秒后：{at:?}");
            }
        }
    }

    /// 真的问一句、精修一遍：`OPENAI_API_KEY=… cargo test -p jupen -- --ignored --nocapture asked_and_refined`
    #[test]
    #[ignore = "要联网，要花钱"]
    fn asked_and_refined_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let run = |task: &Task| {
            let began = std::time::Instant::now();
            let mut steps = Vec::new();
            pen.write(task, Setup::default(), &mut |step| {
                if !matches!(step, Step::Draft(_) | Step::DraftDone) {
                    println!("  {} 毫秒 {step:?}", began.elapsed().as_millis());
                    steps.push(step);
                }
                true
            });
            steps
        };
        assert!(run(&Task { source: DEMO_UNCLEAR.into(), ..Task::default() }).iter().any(|step| matches!(step, Step::Ask(_))), "没问");
        let source = "这个版本先不发了，昨天压测的时候发现内存一直在涨，初步看可能是缓存没释放，小陈在查。你们那边如果已经通知客户了，麻烦帮忙解释一下，大概要推迟两三天，具体时间等查完再定。";
        // 故意写重、写错几处，看能不能改回来。
        let english = "We've cancelled this release. Yesterday's load test showed memory climbing steadily because the cache isn't being released, and Xiao Chen has found the cause. You must explain this to the customer. It will be delayed by exactly three days.";
        let steps = run(&Task { source: source.into(), english: Some(english.into()), refine: true, ..Task::default() });
        let Some(Step::Final(better)) = steps.iter().find(|step| matches!(step, Step::Final(_))) else { panic!("一处都没改") };
        assert!(!better.contains("exactly") && !better.contains("must"), "{better}");
        let again = run(&Task { source: source.into(), english: Some(better.clone()), refine: true, marked: true, ..Task::default() });
        println!("再核对一遍：{} 步", again.len());
    }

    /// 真的学一次、照着写一次：`OPENAI_API_KEY=… cargo test -p jupen -- --ignored --nocapture learned_and_followed`
    #[test]
    #[ignore = "要联网，要花钱"]
    fn picks_up_from_what_was_just_said_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let cases: Value = serde_json::from_str(include_str!("../../../evals/earlier-cases.json")).unwrap();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        // 设了 ALONE 就不给前文，看差多少。
        let alone = std::env::var_os("ALONE").is_some();
        let all: Vec<&Value> = ["points", "apart"].iter().flat_map(|kind| cases[*kind].as_array().unwrap()).collect();
        thread::scope(|scope| {
            for case in all {
                let pen = &pen;
                scope.spawn(move || {
                    let before = case["earlier"].as_array().unwrap().iter().filter(|_| !alone);
                    let earlier = before.map(|said| (text(&said[0]), text(&said[1]))).collect();
                    let task = Task { source: text(&case["source"]), earlier, settled: true, ..Task::default() };
                    let mut said = String::new();
                    pen.write(&task, Setup::default(), &mut |step| {
                        match step {
                            Step::Final(english) => said.push_str(&english),
                            Step::Guesses(all) => said.extend(all.iter().map(|g| format!("\n   标了 {}：{:?}", g.source, g.readings))),
                            Step::Ask(question) => said.push_str(&format!("\n   问了 {}：{:?}", question.ask, question.answers)),
                            Step::Drift { heard, meant, .. } => said.push_str(&format!("\n   走样 {heard} → {meant}")),
                            _ => {}
                        }
                        true
                    });
                    println!("{} ｜ {}\n   {said}", text(&case["earlier"][0][0]), task.source);
                });
            }
        });
    }

    #[test]
    #[ignore = "要联网，要花钱"]
    fn reads_the_room_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let cases: Value = serde_json::from_str(include_str!("../../../evals/around-cases.json")).unwrap();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let all: Vec<&Value> = ["points", "apart", "orders"].iter().flat_map(|kind| cases[*kind].as_array().unwrap()).collect();
        thread::scope(|scope| {
            for case in all {
                let pen = &pen;
                scope.spawn(move || {
                    let task = Task { source: text(&case["source"]), around: text(&case["around"]), settled: true, ..Task::default() };
                    let (began, mut first, mut said) = (std::time::Instant::now(), None, String::new());
                    pen.write(&task, Setup::default(), &mut |step| {
                        match step {
                            Step::Draft(_) => first = first.or(Some(began.elapsed().as_millis())),
                            Step::Final(english) => said.push_str(&english),
                            Step::Guesses(all) => said.extend(all.iter().map(|g| format!("\n   标了 {}：{:?}", g.source, g.readings))),
                            Step::Ask(question) => said.push_str(&format!("\n   问了 {}：{:?}", question.ask, question.answers)),
                            Step::Drift { heard, meant, .. } => said.push_str(&format!("\n   走样 {heard} → {meant}")),
                            _ => {}
                        }
                        true
                    });
                    println!("{}（首字 {} 毫秒）\n   {said}", task.source, first.unwrap_or_default());
                });
            }
        });
    }

    #[test]
    #[ignore = "要联网，要花钱"]
    fn learns_from_edits_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let cases: Value = serde_json::from_str(include_str!("../../../evals/edited-cases.json")).unwrap();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let look = |case: &Value| {
            let task = Task { source: text(&case["source"]), ..Task::default() };
            pen.compare(&task, &text(&case["english"]), &text(&case["edited"]), &[])
        };
        for case in cases["terms"].as_array().unwrap() {
            assert_eq!(look(case), Lesson { terms: vec![(text(&case["chinese"]), text(&case["word"]))], ..Lesson::default() });
        }
        for case in cases["none"].as_array().unwrap() {
            assert_eq!(look(case), Lesson::default(), "{case}");
        }
        for case in cases["wish"].as_array().unwrap() {
            let wish = look(case).wish.unwrap_or_else(|| panic!("没看出口气：{case}"));
            assert!(!wish.lasting, "从改动里看出来的，要先问");
            println!("{}", wish.text);
        }
    }

    #[test]
    #[ignore = "要联网，要花钱"]
    fn sounds_like_me_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let mine = [
            "hey, quick one - can you take a look at the PR when you get a sec? no rush",
            "yep, on it. gimme like 10 min",
            "lol yeah that build is cursed, i'll dig into it tmrw",
        ];
        let write = |samples: &[&str]| {
            let task = Task {
                source: "这个接口我改好了，你有空测一下，有问题随时找我".into(),
                samples: samples.iter().map(|text| (*text).to_owned()).collect(),
                settled: true,
                ..Task::default()
            };
            let mut said = String::new();
            pen.write(&task, Setup::default(), &mut |step| {
                if let Step::Draft(text) | Step::Final(text) = &step {
                    assert!(!text.contains(['‘', '’', '“', '”']), "{text}");
                    said.clone_from(text);
                }
                !matches!(step, Step::Final(_))
            });
            said
        };
        let (now, own) = (write(&[]), write(&mine));
        println!("现在：{now}\n照着写：{own}");
        assert!(!own.is_empty() && own != now && !own.contains("PR") && !own.contains("build"), "只学口气，不学内容：{own}");
    }

    #[test]
    #[ignore = "要联网，要花钱"]
    fn learned_and_followed_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let task = |note: &str| Task {
            source: "抱歉回复晚了，这个改动我觉得不太合适，会破坏兼容性".into(),
            notes: vec![note.into()],
            english: Some("Sorry for the late reply. I don't think we should make this change, since it would break compatibility.".into()),
            reader: Reader::from_id("opensource"),
            settled: true,
            ..Task::default()
        };
        let earlier = [("opensource 别道歉".to_owned(), "别道歉".to_owned())];
        let lasting = pen.learn(&task("以后在 GitHub 上都别道歉"), &[]).wish.unwrap();
        assert!(lasting.lasting && lasting.reader == "opensource", "{lasting:?}");
        let again = pen.learn(&task("不用说对不起"), &earlier).wish.unwrap();
        assert!(!again.lasting && again.same_as == 1, "{again:?}");
        assert_eq!(pen.learn(&task("兼容性说成 backward compatibility"), &earlier), Lesson::default());
        let mut said = String::new();
        let fresh = Task { notes: Vec::new(), english: None, manners: vec!["别道歉".into()], ..task("") };
        pen.write(&fresh, Setup::default(), &mut |step| {
            if let Step::Final(text) = step {
                said = text;
            }
            true
        });
        println!("{lasting:?}\n{again:?}\n{said}");
        assert!(!said.is_empty() && !said.to_lowercase().contains("sorry") && !said.to_lowercase().contains("apolog"), "{said}");
    }

    /// 真的查一次走样、照着改一次：`OPENAI_API_KEY=… cargo test -p jupen -- --ignored --nocapture found_and_fixed`
    #[test]
    #[ignore = "要联网，要花钱"]
    fn a_drifted_part_is_found_and_fixed_for_real() {
        let pen = Pen::new(std::env::var("OPENAI_API_KEY").unwrap(), OPENAI);
        let line = pen.line().unwrap();
        let task = Task { source: "能复现，是 parser 的问题，我周末修一下".into(), settled: true, ..Task::default() };
        let english = "I can reproduce it. It's a parser issue, and I'll have it fixed by tonight.";
        let Some(Step::Back { chinese, .. }) = back(&line, english, Setup::default()) else { panic!("没读成") };
        let found = drift(&line, &task, &about(&task, &Reader::default()), english, &chinese);
        let Some(Step::Drift { heard, meant, .. }) = found else { panic!("没查出来：{chinese}") };
        println!("{chinese}\n{heard} → {meant}");
        assert_eq!(chinese.matches(&heard).count(), 1, "指得准才画得上");

        let mut steps = Vec::new();
        let note = format!("“{heard}”走样了，对方会误会。我的意思是“{meant}”，照这个改，别的不动");
        let mend = Task { notes: vec![note], english: Some(english.into()), mending: true, ..task };
        pen.write(&mend, Setup::default(), &mut |step| {
            steps.push(step);
            true
        });
        println!("{steps:#?}");
        let after = steps.iter().find_map(|step| if let Step::Final(text) = step { Some(text.as_str()) } else { None }).unwrap();
        assert!(after.contains("weekend") && !after.contains("tonight") && after.starts_with("I can reproduce it."), "{after}");
        assert!(steps.iter().any(|step| matches!(step, Step::Back { .. })) && !steps.iter().any(|step| matches!(step, Step::Drift { .. })));
    }

    #[test]
    fn another_language_and_audience_reach_the_prompt() {
        use crate::setup::LANGUAGES;
        let english = request(Part::Write.preset(), Setup::default(), "");
        assert_eq!(english["instructions"], Part::Write.preset().trim(), "英语的提示词要和评测时一模一样");
        let japanese = request(Part::Write.preset(), Setup { language: &LANGUAGES[1], audience: &AUDIENCES[2], ..Setup::default() }, "");
        assert!(japanese["instructions"].as_str().unwrap().starts_with("The target language is Japanese."));
    }

    #[test]
    fn subtext_only_points_at_words_that_are_there() {
        let note = |span: &str, outright| json!({ "quote": "x", "outright": outright, "span": span, "means": "不同意" });
        let answer = json!({ "notes": [note("没有的字", false), note("错误处理", true), note("再想想", false)] });
        let kept = subtext(&answer, DEMO_READ);
        assert_eq!(kept.len(), 1);
        assert_eq!(&DEMO_READ[kept[0].range.clone()], "再想想");
        assert_eq!(demo_subtext().len(), 1);
    }

    #[test]
    fn typed_words_use_the_tested_prompt_as_it_is() {
        assert_eq!(told(Part::Write.preset(), &Task::default()), Part::Write.preset().trim());
        let task = Task { spoken: true, notes: vec!["软一点".into()], ..Task::default() };
        let told = told(Part::Write.preset(), &task);
        assert!(told.contains(SPOKEN.trim()) && told.ends_with(NOTES.trim()));
    }

    /// 照别家的样子接一次：`JUPEN_ELSEWHERE` 是只有老接口的服务，模型名写在 `JUPEN_MODEL`。
    #[test]
    #[ignore = "要联网，要花钱"]
    fn another_service_works_for_real() {
        let env = |name| std::env::var(name).unwrap();
        let (address, model) = (env("JUPEN_ELSEWHERE"), env("JUPEN_MODEL"));
        let service = Service::new(&address, &model).unwrap();
        assert!(!service.is_openai());
        let pen = Pen::new(env("OPENAI_API_KEY"), service);
        let listed = pen.models().unwrap();
        println!("{address}\n  {} 个模型，最新的几个：{:?}", listed.len(), &listed[..listed.len().min(8)]);
        assert!(listed.contains(&model), "{listed:?}");
        let run = |source: &str| {
            let (began, mut first, mut last, mut asides) = (std::time::Instant::now(), None, String::new(), Vec::new());
            pen.write(&Task { source: source.into(), ..Task::default() }, Setup { service, ..Setup::default() }, &mut |step| {
                match step {
                    Step::Draft(_) => _ = first.get_or_insert(began.elapsed().as_millis()),
                    Step::Final(text) => last = text,
                    Step::Failed(why) => panic!("没成：{why:?}"),
                    Step::DraftDone => {}
                    other => asides.push(format!("{other:?}")),
                }
                true
            });
            println!("  首字 {first:?}，共 {} 毫秒：{last}", began.elapsed().as_millis());
            asides.iter().for_each(|aside| println!("    {aside}"));
            (last, asides)
        };
        let (english, asides) = run(DEMO_SOURCE);
        assert!(!english.is_empty() && !asides.is_empty());
        let (_, asides) = run(DEMO_UNCLEAR);
        assert!(asides.iter().any(|aside| aside.starts_with("Ask")), "按格式回答的那几样也要读得懂");
        // 用户自己的提示词，真的照着写。
        let mut own = wording::Wording::default();
        own.set(Part::Write, "Translate <source> into English for <audience>, all in lower case, as one short sentence.");
        own.set(Part::Polish, "Polish <draft> without changing its meaning. Keep every letter in lower case.");
        wording::set_now(own);
        let (english, _) = run("评审能不能挪到明天上午？我今天赶不完");
        wording::set_now(wording::Wording::default());
        assert!(!english.is_empty() && !english.chars().any(char::is_uppercase), "{english}");
    }

    #[test]
    fn a_doubtful_mark_is_dropped() {
        let mark = |source: &str, span: &str, other: &str, settled: &str| {
            json!({ "source": source, "span": span, "chosen": "现在的", "effect": "", "settled_by": settled, "same_action": false,
                "alternatives": [{ "meaning": "另一种", "replacement": other }] })
        };
        let keep = |mark: Value| guesses(&json!({ "judgments": [mark] }), "等我跟老板对一下", "Ask my boss. The boss knows.").len();
        assert_eq!(keep(mark("老板", "my boss", "the CEO", "")), 1);
        assert_eq!(keep(mark("经理", "my boss", "the CEO", "")), 0, "中文不在原文里");
        assert_eq!(keep(mark("老板", "boss", "CEO", "")), 0, "英文出现两次");
        assert_eq!(keep(mark("老板", "my boss", "My boss!", "")), 0, "换了等于没换");
        assert_eq!(keep(mark("老板", "my boss", "the CEO", "上文说了")), 0, "其实说清楚了");
        assert_eq!(keep(mark("老板", "", "the CEO", "")), 0, "没说是哪个词");
    }

    #[test]
    fn the_demo_marks_point_at_the_right_words() {
        for guess in demo_guesses() {
            assert_eq!(&DEMO_FINAL[guess.range.clone()], guess.readings[0].1);
            assert!(DEMO_SOURCE.contains(&guess.source));
        }
    }
}
