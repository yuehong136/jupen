//! 贴进来的多半不止一把密钥：前后的空格、引号、`export OPENAI_API_KEY=`，或者说明里的一整段命令。
//! 从里面找出密钥和地址，再看这把是哪家的。
//!
//! 只看长相，不联网。认不准就问用户，不能拿着密钥挨家去试：试一次，就等于把它给了别人一次。

use crate::service::OPENAI;

#[derive(Debug, PartialEq)]
pub struct Pasted {
    pub key: String,
    /// 一起贴进来的地址。
    pub address: Option<String>,
}

/// 比这短的不像密钥。
const SHORTEST: usize = 16;

pub fn read(text: &str) -> Option<Pasted> {
    let quote = |c: char| c.is_whitespace() || "\"'`,;=<>()[]{}\\，；：、“”".contains(c) || c == '\u{feff}' || c == '\u{200b}';
    let words: Vec<&str> = text.split(quote).filter(|word| !word.is_empty()).collect();
    let address = words.iter().find(|word| word.starts_with("https://") || word.starts_with("http://"));
    let like_a_key = |word: &&str| {
        word.len() >= SHORTEST
            && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && word.bytes().any(|b| b.is_ascii_digit())
            && word.bytes().any(|b| b.is_ascii_alphabetic())
    };
    let after_bearer = words.windows(2).find(|pair| pair[0].eq_ignore_ascii_case("bearer")).map(|pair| pair[1]).filter(like_a_key);
    let key = after_bearer
        .or_else(|| words.iter().copied().filter(like_a_key).find(|word| word.starts_with("sk-") || !matches!(owner(word), Owner::Unknown)))
        .or_else(|| words.iter().copied().filter(like_a_key).max_by_key(|word| word.len()))?;
    Some(Pasted { key: key.to_owned(), address: address.map(|word| (*word).to_owned()) })
}

#[derive(Debug, PartialEq)]
pub enum Owner {
    /// 就是这一家的，给的是地址。
    Of(&'static str),
    /// 这几家的长得一样。
    OneOf(&'static [&'static str]),
    /// 认得，但是用不了。
    Cannot(&'static str),
    Unknown,
}

pub fn owner(key: &str) -> Owner {
    let rest = |start: &str| key.strip_prefix(start).unwrap_or_default();
    let made_of = |text: &str, len: usize, fits: fn(&u8) -> bool| text.len() == len && text.as_bytes().iter().all(fits);
    let hex: fn(&u8) -> bool = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if key.starts_with("sk-admin-") {
        Owner::Cannot(t!("paste.admin"))
    } else if key.contains("T3BlbkFJ") || key.starts_with("sk-proj-") || key.starts_with("sk-svcacct-") {
        // OpenAI 的每把密钥中间都有这几个字母，专门让人认的。
        Owner::Of(OPENAI.address)
    } else if key.starts_with("sk-or-") {
        Owner::Of("https://openrouter.ai/api/v1")
    } else if key.starts_with("gsk_") {
        Owner::Of("https://api.groq.com/openai/v1")
    } else if key.starts_with("xai-") {
        Owner::Of("https://api.x.ai/v1")
    } else if key.starts_with("AIza") {
        Owner::Of("https://generativelanguage.googleapis.com/v1beta/openai")
    } else if key.starts_with("sk-ant-") {
        Owner::Cannot(t!("paste.claude"))
    } else if key.split_once('.').is_some_and(|(id, secret)| made_of(id, 32, hex) && made_of(secret, 16, u8::is_ascii_alphanumeric)) {
        Owner::Of("https://open.bigmodel.cn/api/paas/v4")
    } else if made_of(rest("sk-"), 32, hex) {
        Owner::OneOf(&["DeepSeek", "通义千问"])
    } else if made_of(rest("sk-"), 48, u8::is_ascii_alphanumeric) {
        Owner::OneOf(&["Kimi"])
    } else {
        Owner::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "0123456789abcdef0123456789abcdef";

    fn key(text: &str) -> Option<String> {
        read(text).map(|pasted| pasted.key)
    }

    #[test]
    fn a_key_is_found_in_whatever_was_copied() {
        // 拆开写，免得仓库的密钥扫描把编的当成真的。
        let openai = concat!("sk-proj-abc_DEF-123", "T3BlbkFJxyz");
        for text in [
            openai.to_owned(),
            format!("  {openai}\r\n"),
            format!("\u{feff}“{openai}”"),
            format!("export OPENAI_API_KEY=\"{openai}\""),
            format!("{{\"model\": \"a-very-long-model-name-20261224-preview-edition\", \"api_key\": \"{openai}\"}}"),
            format!("密钥：{openai}，别外传"),
        ] {
            assert_eq!(key(&text).as_deref(), Some(openai), "{text}");
        }
        assert_eq!(
            key("Authorization: Bearer 7f3c2a10-1111-4222-8333-944445555666").as_deref(),
            Some("7f3c2a10-1111-4222-8333-944445555666")
        );
        for text in ["", "你好", "OPENAI_API_KEY", "https://platform.openai.com/api-keys", "gpt-6.2-sol", "$OPENAI_API_KEY"] {
            assert_eq!(key(text), None, "{text}");
        }
    }

    #[test]
    fn an_address_copied_along_belongs_to_the_key() {
        let env = format!("OPENAI_BASE_URL=https://gateway.example/v1\nOPENAI_API_KEY=sk-{HEX}");
        assert_eq!(read(&env), Some(Pasted { key: format!("sk-{HEX}"), address: Some("https://gateway.example/v1".into()) }));
        let curl = format!(
            "curl https://api.deepseek.com/chat/completions \\\n  -H \"Authorization: Bearer sk-{HEX}\" \\\n  -d '{{\"model\":\"deepseek-v4\"}}'"
        );
        assert_eq!(
            read(&curl),
            Some(Pasted { key: format!("sk-{HEX}"), address: Some("https://api.deepseek.com/chat/completions".into()) })
        );
    }

    #[test]
    fn a_look_alike_is_never_guessed() {
        assert_eq!(
            owner(concat!("sk-aaaaaaaaaaaaaaaaaaaa", "T3BlbkFJaaaaaaaaaaaaaaaaaaaa")),
            Owner::Of(OPENAI.address),
            "老式的 OpenAI 密钥"
        );
        assert_eq!(owner("sk-or-v1-0123"), Owner::Of("https://openrouter.ai/api/v1"));
        assert_eq!(owner(&format!("{HEX}.AbCdEfGh12345678")), Owner::Of("https://open.bigmodel.cn/api/paas/v4"));
        assert_eq!(owner(&format!("sk-{HEX}")), Owner::OneOf(&["DeepSeek", "通义千问"]));
        assert_eq!(owner(&format!("sk-{}", "aB3".repeat(16))), Owner::OneOf(&["Kimi"]), "很多中转站的也长这样");
        assert!(matches!(owner(concat!("sk-admin-", "T3BlbkFJ")), Owner::Cannot(_)) && matches!(owner("sk-ant-api03-x"), Owner::Cannot(_)));
        assert_eq!(owner("7f3c2a10-1111-4222-8333-944445555666"), Owner::Unknown);
    }
}
