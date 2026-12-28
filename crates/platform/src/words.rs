//! 比较文字。各家软件读回来的空白、引号和换行都不一样，比之前先统一。

/// 去掉所有空白，统一引号和破折号。富文本编辑器会把换行变成段落，也会自动改引号，
/// 读回来的不一定一样。
pub(crate) fn squashed(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\u{200b}' | '\u{feff}'))
        .map(|c| match c {
            '‘' | '’' => '\'',
            '“' | '”' => '"',
            '–' | '—' => '-',
            other => other,
        })
        .collect()
}

/// 各软件的换行和空格写法不同，比较前统一。
pub fn same_form(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace(['\r', '\u{b}', '\u{2028}', '\u{2029}'], "\n")
        .replace('\u{a0}', " ")
        .replace(['\u{200b}', '\u{feff}'], "")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned()
}

/// `now` 正好是 `before` 少了一处 `gone`，别的一个字没变。前两个都来自 [`whole`]。
pub fn only_lost(before: &str, now: &str, gone: &str) -> bool {
    let gone = squashed(gone);
    !gone.is_empty()
        && now.len() + gone.len() == before.len()
        && before.match_indices(&gone).any(|(at, _)| now.starts_with(&before[..at]) && now.ends_with(&before[at + gone.len()..]))
}

/// 一段文字里含有几次另一段，不计较空白和引号的写法。
pub fn occurrences(text: &str, wanted: &str) -> usize {
    match squashed(wanted) {
        wanted if wanted.is_empty() => 0,
        wanted => squashed(text).matches(&wanted).count(),
    }
}

/// 复制到的是带着换行的一整行。
pub(crate) fn is_whole_line(text: &str) -> bool {
    text.strip_suffix('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).is_some_and(|line| !line.contains(['\r', '\n']))
}

#[cfg(test)]
mod lost {
    use super::only_lost;

    #[test]
    fn only_the_original_may_be_missing() {
        assert!(only_lost("你好，下周上线。谢谢", "你好，。谢谢", "下周 上线"));
        // 同一句有两处，少了哪一处都算。
        assert!(only_lost("好的啊好的", "啊好的", "好的") && only_lost("好的啊好的", "好的啊", "好的"));
        assert!(only_lost("好的", "", "好的"));
        // 别处也变了、没变，或者输入框换成了提示文字，都不算。
        assert!(!only_lost("你好，下周上线。谢谢", "你好，。多谢", "下周上线"));
        assert!(!only_lost("好的", "好的", "好的"));
        assert!(!only_lost("好的吗", "请输入", "好的吗"));
    }
}

#[cfg(test)]
mod tests {
    use super::{is_whole_line, occurrences, same_form, squashed};

    #[test]
    fn paragraphs_do_not_hide_the_text() {
        assert!(squashed("Hi\r\n\r\nBob, ok?").contains(&squashed("Hi\nBob,\u{a0}ok?")));
        assert!(!squashed("Hi Bob").contains(&squashed("Hi Rob")));
    }

    #[test]
    fn quotes_changed_by_the_editor_do_not_hide_the_text() {
        assert_eq!(occurrences("甲“Don’t” 乙 \"Don't\"", "\"Don't\""), 2);
        assert_eq!(occurrences("甲", " "), 0);
    }

    #[test]
    fn a_whole_line_is_one_line_with_its_ending() {
        assert!(is_whole_line("let x = 1;\r\n") && is_whole_line("甲\n") && is_whole_line("\n"));
        assert!(!is_whole_line("甲") && !is_whole_line("甲\n乙\n"));
    }

    #[test]
    fn line_endings_and_spaces_do_not_matter() {
        assert_eq!(same_form("甲\r\n乙\u{a0}丙 \r"), same_form("甲\n乙 丙"));
        assert_eq!(same_form("甲\u{200b}乙"), "甲乙");
        assert_ne!(same_form("甲\n乙"), same_form("甲乙"));
    }
}
