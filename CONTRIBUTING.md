# Contributing

Issues and pull requests are welcome in English or Chinese. 中文、英文都可以。

## The most useful thing you can send

A Chinese sentence Jupen got wrong. [Open an issue](https://github.com/yuehong136/jupen/issues/new/choose) with the Chinese, the English you got, and what you meant. Change names and anything private first.

Next most useful: an app where the text did not go back in. Say which app and version, and what the bar at the bottom said.

## Changing the code

1. For anything larger than a fix, open an issue first so we can agree on the shape.
2. You need Rust stable, a C and C++ compiler (the MSVC build tools, Xcode’s command line tools, or gcc and g++), CMake on Windows and Linux, and Node 24 for the scripts.
3. Follow [AGENTS.md](AGENTS.md). It holds the commands and rules, and they apply to people too.
4. Before you open the pull request, run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
5. Say what you tested on a real computer and what you did not.

Pull requests written with an AI agent are fine. You are responsible for the result, so read it before you send it.

## Changing a prompt

Prompts live in [prompts/](prompts/README.md). Every change needs numbers from the matching eval, on cases that were not used to tune it. A prompt that sounds better often tests worse; [findings.md](evals/findings.md) lists the ones we tried.

## Adding a language

Copy `crates/jupen/i18n/app/en.json`, translate it, and list it in `crates/jupen/i18n/locales.json`. The build tells you about anything missing. Run with `JUPEN_LANG=<tag>` to look at it. Please send only a language you speak well: the interface has few words, so each one counts.

## Licenses

Contributions are under [Apache-2.0](LICENSE). Don’t paste code from GPL, AGPL, non-commercial or unlicensed projects, including through an AI agent. Add anything you borrow to [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
