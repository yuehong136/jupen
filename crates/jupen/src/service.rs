//! 谁来写：接口地址和模型。默认是 OpenAI，也能换成兼容它的别家，或本机的 Ollama。

/// 一共就换那么几次，所以字符串存下就不释放，到处都能直接拿着用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    pub address: &'static str,
    pub model: &'static str,
    /// 用 ChatGPT 账号登录，花的是套餐里的用量，没有密钥。
    pub plan: bool,
}

pub const OPENAI: Service = Service { address: "https://api.openai.com/v1", model: "gpt-6.2-sol", plan: false };
pub const PLAN: Service = Service { plan: true, ..OPENAI };

/// 点一下就填好的一家。模型不写死，接上以后从它的清单里挑，总是最新的。
pub struct Maker {
    pub name: &'static str,
    pub address: &'static str,
    /// 在哪里创建密钥。
    pub keys: &'static str,
}

const fn maker(name: &'static str, address: &'static str, keys: &'static str) -> Maker {
    Maker { name, address, keys }
}

impl Maker {
    /// 界面上的叫法。`name` 是代码里认它用的，不随语言变。
    pub fn label(&self) -> &'static str {
        match self.name {
            "通义千问" => t!("maker.qwen"),
            "智谱" => t!("maker.zhipu"),
            "豆包" => t!("maker.doubao"),
            "本机 Ollama" => t!("maker.ollama"),
            name => name,
        }
    }
}

pub static MAKERS: [Maker; 8] = [
    maker("OpenAI", OPENAI.address, "https://platform.openai.com/api-keys"),
    maker("DeepSeek", "https://api.deepseek.com", "https://platform.deepseek.com/api_keys"),
    maker("通义千问", "https://dashscope.aliyuncs.com/compatible-mode/v1", "https://bailian.console.aliyun.com/?tab=model#/api-key"),
    maker("Kimi", "https://api.moonshot.cn/v1", "https://platform.kimi.com/console/api-keys"),
    maker("智谱", "https://open.bigmodel.cn/api/paas/v4", "https://open.bigmodel.cn/usercenter/apikeys"),
    maker("豆包", "https://ark.cn-beijing.volces.com/api/v3", "https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey"),
    maker("OpenRouter", "https://openrouter.ai/api/v1", "https://openrouter.ai/settings/keys"),
    maker("本机 Ollama", "http://localhost:11434/v1", ""),
];

/// 名字对应哪一家。
pub fn named(name: &str) -> Option<Service> {
    let maker = MAKERS.iter().find(|maker| maker.name == name)?;
    Service::new(maker.address, "").ok()
}

impl Service {
    /// 用户填的。两格都可以空着，空着就是默认的。
    pub fn new(address: &str, model: &str) -> Result<Self, &'static str> {
        let (address, model) = (address.trim(), model.trim());
        if address.is_empty() {
            return Ok(Self { model: if model.is_empty() { OPENAI.model } else { keep(model) }, ..OPENAI });
        }
        let (scheme, rest) = address.split_once("://").unwrap_or(("", address));
        let rest = rest.trim_end_matches('/');
        let rest = ["/responses", "/chat/completions", "/models"].iter().find_map(|end| rest.strip_suffix(end)).unwrap_or(rest);
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let host = host.to_ascii_lowercase();
        // 带 @ 的地址，真正连的是 @ 后面那家，看着却像前面那家。
        if host.is_empty() || rest.contains(['@', '?', '#', '\\', ' ']) {
            return Err(t!("service.bad_address"));
        }
        let scheme = match (scheme.to_ascii_lowercase().as_str(), local(&host)) {
            ("" | "http", true) => "http",
            ("" | "https", _) => "https",
            ("http", false) => return Err(t!("service.http")),
            _ => return Err(t!("service.bad_address")),
        };
        let service = Self { address: keep(&format!("{scheme}://{host}{path}")), model: keep(model), plan: false };
        // 别家的模型可以先空着，接上以后再从它的清单里选。
        if model.is_empty() && service.is_openai() { Ok(Self { model: OPENAI.model, ..service }) } else { Ok(service) }
    }

    /// 连的是哪一家，带端口。
    pub fn host(self) -> &'static str {
        let rest = self.address.split_once("://").map_or(self.address, |(_, rest)| rest);
        rest.split('/').next().unwrap_or(rest)
    }

    /// 回读和精修用的模型只有 OpenAI 有。
    pub fn is_openai(self) -> bool {
        self.host() == "api.openai.com"
    }

    /// 听写也只有 OpenAI 有，而且 ChatGPT 套餐里不含。
    pub fn transcribes(self) -> bool {
        self.is_openai() && !self.plan
    }

    /// 按住说话时由谁来听。声音交给了谁，用户要看得见。前一个是名字，后一个是正在听时说的话。`None` 就是还不能说。
    pub fn listener(self) -> Option<(&'static str, &'static str)> {
        if crate::ear::here::ready() {
            Some((t!("ears.by_here"), t!("ears.on_here")))
        } else if self.transcribes() {
            Some(("OpenAI", t!("ears.on_openai")))
        } else {
            platform::hear::able().then(|| (t!("ears.by_mac"), t!("ears.on_mac")))
        }
    }

    pub fn hears(self) -> bool {
        self.listener().is_some()
    }

    pub fn is_openrouter(self) -> bool {
        self.host() == "openrouter.ai"
    }

    fn maker(self) -> Option<&'static Maker> {
        MAKERS.iter().find(|maker| maker.address.split('/').nth(2) == Some(self.host()))
    }

    /// 给用户看的名字。不认识的就写地址。
    pub fn label(self) -> &'static str {
        self.maker().map_or_else(|| self.name(), Maker::label)
    }

    /// 代码里认它用的名字，不随语言变。
    pub fn name(self) -> &'static str {
        if self.plan { "ChatGPT" } else { self.maker().map_or(self.host(), |maker| maker.name) }
    }

    /// 在哪里创建密钥。
    pub fn keys_page(self) -> Option<&'static str> {
        self.maker().map(|maker| maker.keys).filter(|page| !page.is_empty())
    }

    /// 本机的服务不用密钥，文字也不出这台电脑。
    pub fn is_local(self) -> bool {
        local(self.host())
    }
}

fn local(host: &str) -> bool {
    let name = if host.starts_with('[') { host.split_inclusive(']').next() } else { host.split(':').next() };
    matches!(name, Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn keep(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_tidied_up() {
        let address = |typed| Service::new(typed, "m").map(|service| service.address);
        assert_eq!(address("api.deepseek.com/"), Ok("https://api.deepseek.com"));
        assert_eq!(address(" https://API.deepseek.com/v1/responses "), Ok("https://api.deepseek.com/v1"));
        assert_eq!(address("localhost:11434/v1"), Ok("http://localhost:11434/v1"));
        assert_eq!(address("http://[::1]:11434/v1"), Ok("http://[::1]:11434/v1"));
        assert_eq!(Service::new("", ""), Ok(OPENAI));
        assert_eq!(Service::new("https://api.openai.com/v1", ""), Ok(OPENAI));
        assert_eq!(Service::new("", "gpt-6.1-terra").unwrap().address, OPENAI.address);
        assert_eq!(address("https://api.deepseek.com/chat/completions"), Ok("https://api.deepseek.com"));
        assert_eq!(Service::new("https://api.deepseek.com", "").unwrap().model, "", "先空着，接上再选");
    }

    #[test]
    fn every_maker_is_reachable_by_name() {
        for maker in &MAKERS {
            let service = named(maker.name).unwrap();
            assert_eq!((service.address, service.name()), (maker.address, maker.name));
            assert!(service.keys_page().is_some() || service.is_local());
        }
        assert_eq!(Service::new("https://gateway.example/v1", "").unwrap().name(), "gateway.example");
        assert!(OPENAI.transcribes() && PLAN.is_openai() && !PLAN.transcribes());
    }

    #[test]
    fn a_key_never_goes_to_a_lookalike_or_in_the_clear() {
        for bad in [
            "http://api.deepseek.com",
            "https://api.openai.com@evil.example",
            "ftp://x",
            "https://",
            "https:///v1",
            "http://localhost.evil.example",
        ] {
            assert!(Service::new(bad, "m").is_err(), "{bad} 不该收");
        }
        assert!(!Service::new("https://api.openai.com.evil.example", "m").unwrap().is_openai());
        assert!(!Service::new("https://localhost.evil.example", "m").unwrap().is_local());
    }
}
