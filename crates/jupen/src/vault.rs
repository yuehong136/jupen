//! 密钥只放在系统管密码的地方（Windows 凭据管理器、macOS 钥匙串、Linux 密钥环）：能写、能删，界面上看不到原文。每家服务各存各的，不会拿错。
//!
//! 都要等系统，别在界面线程上调用。

use rune::credentials::{CredentialError, Credentials};
#[cfg(windows)]
use windows::Win32::Security::Credentials::{CREDENTIALW, CredEnumerateW, CredFree};
#[cfg(windows)]
use windows::core::HSTRING;

use crate::brand;
#[cfg(windows)]
use crate::service::PLAN;
use crate::service::Service;
use crate::signin;

fn name(service: Service) -> String {
    format!(
        "{}.{}",
        brand::ID,
        if service.plan {
            "chatgpt"
        } else if service.is_openai() {
            "openai"
        } else {
            service.host()
        }
    )
}

/// 能拿来用的那份：密钥，或者还登录着的 ChatGPT 账号。
pub fn read(service: Service) -> Option<String> {
    look(service).ok().flatten()
}

/// 和 [`read`] 一样，但分得清“没存过”和“没让读”。没让读时密钥多半还在，不能叫用户重新去建一把。
pub fn look(service: Service) -> Result<Option<String>, CredentialError> {
    Ok(found(service)?.filter(|kept| !service.plan || signin::is_signed_in(kept)))
}

pub fn raw(service: Service) -> Option<String> {
    found(service).ok().flatten()
}

fn found(service: Service) -> Result<Option<String>, CredentialError> {
    let kept = Credentials::system().read(&name(service))?;
    Ok(kept.and_then(|kept| String::from_utf8(kept.secret().to_vec()).ok()).filter(|key| !key.is_empty()))
}

pub fn save(service: Service, key: &str) -> Result<(), CredentialError> {
    Credentials::system().write(&name(service), service.name(), key.as_bytes())
}

/// 删掉密钥，或者退出 ChatGPT。退出只留下登记的编号，下次登录接着用。
pub fn forget(service: Service) -> Result<bool, CredentialError> {
    if service.plan {
        let (left, confirmed) = signin::leave(&raw(service).unwrap_or_default());
        if !confirmed {
            log!("本机退出了，但 OpenAI 那边没有确认");
        }
        return save(service, &left).map(|()| true);
    }
    Credentials::system().delete(&name(service))
}

/// 卸载时，每一家的都删掉。ChatGPT 先在 OpenAI 那边退出。
#[cfg(windows)]
pub fn forget_all() {
    if let Some(kept) = raw(PLAN) {
        signin::leave(&kept);
    }
    let ours = format!("{}.", brand::ID);
    for name in names(&ours) {
        let other = !brand::TRIAL && is_for_tests(&name[ours.len()..]);
        if !other && let Err(e) = Credentials::system().delete(&name) {
            log!("有一把密钥没删掉：{e}");
        }
    }
}

/// 把改名前存的密钥接过来。新的这边已经有的不动。都接过来了才返回 `true`。
#[cfg(windows)]
pub fn adopt(former: &str) -> bool {
    let (start, vault) = (format!("{former}."), Credentials::system());
    let moved = |old: &str| {
        let new = format!("{}.{}", brand::ID, &old[start.len()..]);
        if vault.read(&new)?.is_none()
            && let Some(kept) = vault.read(old)?
        {
            vault.write(&new, kept.account(), kept.secret())?;
        }
        vault.delete(old)
    };
    let mine = names(&start).into_iter().filter(|name| brand::TRIAL || !is_for_tests(&name[start.len()..]));
    mine.fold(true, |all, name| {
        let result = moved(&name);
        if let Err(e) = &result {
            log!("有一把密钥没接过来：{e}");
        }
        all && result.is_ok()
    })
}

/// 试验版和自动测试的名字也是这样开头的，不是正式版的。
#[cfg(not(target_os = "linux"))]
fn is_for_tests(rest: &str) -> bool {
    ["trial.", "test."].iter().any(|other| rest.starts_with(other))
}

/// 钥匙串里我们存的那些叫什么。只看名字，不读内容，系统不会问用户。
#[cfg(target_os = "macos")]
pub fn names() -> Vec<String> {
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit};

    let start = format!("{}.", brand::ID);
    let mut search = ItemSearchOptions::new();
    let all = search.class(ItemClass::generic_password()).load_attributes(true).limit(Limit::All).search().unwrap_or_default();
    let name = |found: &security_framework::item::SearchResult| found.simplify_dict()?.remove("svce");
    let ours = |name: &String| name.strip_prefix(&start).is_some_and(|rest| brand::TRIAL || !is_for_tests(rest));
    all.iter().filter_map(name).filter(ours).collect()
}

/// 凭据管理器里以 `start` 开头的名字。只看名字。
#[cfg(windows)]
fn names(start: &str) -> Vec<String> {
    let (mut count, mut all) = (0, std::ptr::null_mut::<*mut CREDENTIALW>());
    // SAFETY: 成功时 `all` 指向 `count` 个指针，用完整块还给系统；名字都是以零结尾的。
    unsafe {
        if CredEnumerateW(&HSTRING::from(format!("{start}*")), None, &mut count, &mut all).is_err() || all.is_null() {
            return Vec::new();
        }
        let names = std::slice::from_raw_parts(all, count as usize).iter().filter_map(|one| (**one).TargetName.to_string().ok());
        let names = names.filter(|name| name.starts_with(start)).collect();
        CredFree(all.cast());
        names
    }
}
