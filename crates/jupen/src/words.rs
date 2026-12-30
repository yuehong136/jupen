//! 界面文字。每种语言一个文件，放在 `i18n/app/`；第一种是中文，别的照着它的键名写。
//!
//! 编译时就查键名，写错了编不过；取的时候不解析也不分配。跟着系统的语言走，不另设开关。
//! 给模型看的提示词、存进文件的标记不在这里，它们不能随界面语言变。

use rune_i18n::I18n;

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub static NOW: I18n = I18n::new(&CATALOG);

/// `t!("tray.quit")` 得到 `&'static str`；`t!("tray.pause", key = combo)` 填好空，得到 `String`。
macro_rules! t {
    ($key:literal) => {{
        const KEY: rune_i18n::Key = rune_i18n::Key::named($crate::words::KEYS, $key);
        $crate::words::NOW.text(KEY)
    }};
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        const KEY: rune_i18n::Key = rune_i18n::Key::named($crate::words::KEYS, $key);
        $crate::words::NOW.format(KEY, &[$((stringify!($name), &$value as &dyn std::fmt::Display)),+])
    }};
}

/// 有数目的话：`tn!("slip.changed", n)`。文件里写 `slip.changed.one` 和 `.other`，数目写成 `{{count}}`。
macro_rules! tn {
    ($key:literal, $count:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        const KEY: rune_i18n::PluralKey = rune_i18n::PluralKey::named($crate::words::PLURALS, $key);
        $crate::words::NOW.plural_format(KEY, $count as u64, &[$((stringify!($name), &$value as &dyn std::fmt::Display)),*])
    }};
}

/// 跟着系统走。没有对应的语言时：系统里有中文就用中文，否则用英文。
/// `JUPEN_LANG=en` 可以临时换一种，截图和翻译的人核对时用。
pub fn follow_system() {
    let wanted = std::env::var("JUPEN_LANG").map_or_else(|_| rune_i18n::system_languages(), |tag| vec![tag]);
    NOW.set_locale(pick(&wanted));
}

fn pick(wanted: &[String]) -> usize {
    let tags: Vec<&str> = NOW.locales().iter().map(|locale| locale.tag()).collect();
    // 繁体的还没有，先看简体的，比英文好懂。
    let one = |tag: &String| {
        let known = rune_i18n::negotiate([tag.as_str()], &tags);
        known.or_else(|| tag.to_ascii_lowercase().starts_with("zh").then_some(0))
    };
    wanted.iter().find_map(one).or_else(|| NOW.find_locale("en")).unwrap_or(0)
}

/// 网页和读屏要用的语言标记。
pub fn tag() -> &'static str {
    NOW.info().tag()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_languages_of_the_system() {
        let picks = |tags: &[&str]| NOW.locales()[pick(&tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>())].tag();
        assert_eq!(picks(&["zh-CN", "en-US"]), "zh-Hans");
        assert_eq!(picks(&["en-GB", "zh-CN"]), "en");
        assert_eq!(picks(&["zh-TW"]), "zh-Hans", "还没有繁体，简体比英文好懂");
        assert_eq!(picks(&["fr-FR", "zh-CN"]), "zh-Hans", "第一种没有，就看第二种");
        assert_eq!(picks(&["fr-FR"]), "en");
        assert_eq!(picks(&[]), "en");
    }

    /// 每种语言都要译全，要填的空也要一样多，不然界面上会露出 `{{key}}` 或少了要紧的东西。
    #[test]
    fn every_language_says_everything() {
        let blanks = |words: &str| {
            let mut names: Vec<String> = rune_i18n::parts(words)
                .filter_map(|part| if let rune_i18n::Part::Arg(name) = part { Some(name.to_owned()) } else { None })
                .collect();
            names.sort();
            names
        };
        for (locale, info) in NOW.locales().iter().enumerate().skip(1) {
            let mut wrong = Vec::new();
            for name in CATALOG.keys() {
                let key = CATALOG.find_key(name).unwrap();
                let (source, words) = (NOW.text_in(0, key), NOW.text_in(locale, key));
                // 单数里可以不写数目：“1 change”。
                let same = blanks(source) == blanks(words) || name.ends_with(".one");
                let left = words.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) && info.tag() == "en" && !QUOTES.contains(name);
                if words.is_empty() || !same || left {
                    wrong.push(*name);
                }
            }
            assert!(wrong.is_empty(), "{} 里要补的：{wrong:?}", info.id());
        }
    }

    /// 英文界面里，这几句要照着举中文的例子。
    const QUOTES: &[&str] = &["habits.file.terms", "habits.file.people", "settings.fine.habit", "say.hint"];
}
