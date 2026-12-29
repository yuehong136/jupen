//! 换新版时，把密钥亲手交给新版。只有 Mac 要这样。
//!
//! 钥匙串记着每把密钥是哪个程序存的。没有苹果发的证书，它认的就是那一版程序本身：换了新版就当成陌生人，每一把都要用户输一次密码。
//! 所以趁旧版还读得到，读出来从管道里递给新版，由新版重新存一遍。不写进文件，也不出现在启动参数里。

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{ChildStdin, Stdio};

use rune::credentials::Credentials;
use serde_json::{Value, json};

use super::{hex, quietly, unhex};

/// 新版带着这个参数启动，就是来接密钥的，接完就退出。
pub const TAKE_OVER: &str = "--take-over";

struct Kept {
    name: String,
    account: String,
    secret: Vec<u8>,
}

/// 旧版手里的密钥。新版站稳以前一直留着，要换回来时还得靠它。
#[derive(Default)]
pub struct Keys(Vec<Kept>);

impl Keys {
    /// 读出来，交给新版。
    pub fn hand_over(to: &Path) -> Self {
        let keys = Self(ours());
        keys.give(to);
        keys
    }

    /// 每一把现在都读得到。锁屏时钥匙串可能也锁着，读不到的交不过去，换完又要用户输密码。
    #[cfg(target_os = "macos")]
    pub fn in_hand() -> bool {
        let _quiet = security_framework::os::macos::keychain::SecKeychain::disable_user_interaction();
        let vault = Credentials::system();
        crate::vault::names().iter().all(|name| vault.read(name).is_ok())
    }

    #[cfg(not(target_os = "macos"))]
    pub fn in_hand() -> bool {
        true
    }

    /// 请另一版接过去。它没接稳就自己存回来。
    pub fn give(&self, to: &Path) {
        if self.0.is_empty() {
            return;
        }
        let taken = quietly(to).arg(TAKE_OVER).stdin(Stdio::piped()).spawn().and_then(|mut new| {
            self.send(new.stdin.take())?;
            new.wait()
        });
        if !taken.is_ok_and(|status| status.success()) {
            log!("那一版没接住密钥，先放回来");
            self.keep();
        }
    }

    pub fn send(&self, to: Option<ChildStdin>) -> io::Result<()> {
        let one = |kept: &Kept| json!([kept.name, kept.account, hex(&kept.secret)]);
        to.map_or(Ok(()), |mut to| to.write_all(Value::from_iter(self.0.iter().map(one)).to_string().as_bytes()))
    }

    pub fn received() -> Self {
        let mut text = String::new();
        if cfg!(not(target_os = "macos")) || io::stdin().read_to_string(&mut text).is_err() {
            return Self::default();
        }
        Self::read(&text)
    }

    fn read(text: &str) -> Self {
        let list: Value = serde_json::from_str(text).unwrap_or_default();
        let one = |kept: &Value| {
            let word = |at: usize| kept[at].as_str().map(str::to_owned);
            Some(Kept { name: word(0)?, account: word(1)?, secret: unhex(&word(2)?)? })
        };
        Self(list.as_array().into_iter().flatten().filter_map(one).collect())
    }

    /// 以自己的名义重新存一遍，之后钥匙串就认得我。只改内容不行，它记的还是原来那个程序，要删了再存。
    pub fn keep(&self) -> bool {
        #[cfg(target_os = "macos")]
        let _quiet = security_framework::os::macos::keychain::SecKeychain::disable_user_interaction();
        let vault = Credentials::system();
        let again = |kept: &Kept| {
            clear(&kept.name);
            vault.write(&kept.name, &kept.account, &kept.secret).map_err(|e| e.to_string())?;
            // 存上了不算，不用问用户就读得回来才算。
            let back = vault.read(&kept.name).map_err(|e| e.to_string())?;
            back.filter(|back| back.secret() == kept.secret).map(drop).ok_or_else(|| "读回来的不一样".to_owned())
        };
        // 一把没存好，别的也要接着存。
        let lost = self.0.iter().filter_map(|kept| again(kept).err()).inspect(|e| log!("有一把密钥没存好：{e}")).count();
        lost == 0
    }
}

/// 删掉原来那个程序存的。`SecItemDelete` 只许原主删，这一个不问是谁。
#[cfg(target_os = "macos")]
fn clear(name: &str) {
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult};

    let mut search = ItemSearchOptions::new();
    let found = search.class(ItemClass::generic_password()).service(name).load_refs(true).limit(Limit::All).search();
    for one in found.unwrap_or_default() {
        if let SearchResult::Ref(Reference::KeychainItem(item)) = one {
            item.delete();
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn clear(_: &str) {}

/// 我们存的每一把。读不到的就跳过，绝不在这时弹窗问用户要密码。
#[cfg(target_os = "macos")]
fn ours() -> Vec<Kept> {
    use security_framework::os::macos::keychain::SecKeychain;

    let _quiet = SecKeychain::disable_user_interaction();
    let vault = Credentials::system();
    let read = |name: String| {
        let kept = vault.read(&name).ok()??;
        Some(Kept { account: kept.account().to_owned(), secret: kept.secret().to_vec(), name })
    };
    crate::vault::names().into_iter().filter_map(read).collect()
}

/// Windows 和 Linux 存密钥的地方不分是哪个程序，换了新版照样读得到。
#[cfg(not(target_os = "macos"))]
fn ours() -> Vec<Kept> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_arrive_exactly_as_they_were_sent() {
        let text = json!([["app.jupen.test.a", "OpenAI", hex("密钥\n\"{}".as_bytes())], ["少一样", "x"], 7]).to_string();
        let keys = Keys::read(&text);
        assert_eq!(keys.0.len(), 1, "不完整的不要");
        assert_eq!((keys.0[0].name.as_str(), keys.0[0].secret.as_slice()), ("app.jupen.test.a", "密钥\n\"{}".as_bytes()));
        assert!(Keys::read("").0.is_empty() && Keys::read("{}").0.is_empty());
    }
}
