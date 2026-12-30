# AGENTS.md

Jupen turns Chinese into English in whatever app the user is typing in, and marks what the AI had to guess. Rust workspace. Windows 11 is the main platform; Linux and macOS are previews.

Installing Jupen for a user, not changing it? Read [docs/agent-setup.md](docs/agent-setup.md) instead.

## Commands

```sh
cargo test --workspace                                      # unit tests, no windows, no network
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
cargo run -p jupen -- --demo                                # canned English, no key needed
cargo run -p jupen --features snap -- --window jupen --scene marks --theme light --settle --snap out.png --scale 1
node --check <file>                                         # scripts are plain Node 24, no dependencies
```

The first build compiles the UI framework from source and takes several minutes. You need Rust stable, a C and C++ compiler (the MSVC build tools, Xcode’s command line tools, or gcc and g++), and CMake on Windows and Linux.

Every scene in `WINDOW_SCENES` and `SLIP_SCENES` (`crates/jupen/src/main.rs`) can be rendered to a PNG without opening a window. After a visual change, render the scenes you touched in both themes and look at them.

## Layout

| Path | What is there |
| --- | --- |
| `crates/platform` | What differs between systems: selection, position on screen, clipboard, writing back, microphone. One folder each: `win/`, `mac/`, `linux/`. No UI, no network |
| `crates/jupen` | The app. `slip.rs` is the state of the slip, `view.rs` draws it, `desk.rs` ties capture, model and write-back together, `pen.rs` talks to the models, `cli.rs` is the command line |
| `crates/writeback-lab` | Drives real apps to test write-back. Windows only |
| `prompts/` | Every prompt, compiled into the app and shared with the evals |
| `evals/` | Test cases, runners, results, and [what did not work](evals/findings.md) |
| `skills/jupen/` | The skill other agents install |
| `scripts/` | Release build, licenses, icon. `install.sh` in the root installs the macOS and Linux builds |

[docs/architecture.md](docs/architecture.md) explains how these fit together. Read “Putting it back” before touching write-back.

## Rules

- **Never lose the user’s text or clipboard.** If it is unclear whether a write worked, say so and leave the English on the clipboard. Never report success on a guess.
- **Never send, submit or press Enter in another app.**
- **Red means the AI decided.** Black underlines are the user’s choice. Don’t use red for errors or decoration.
- **Nothing the user wrote goes into logs.** Neither do keys, not even partly.
- **Keys go only to the address they were entered for.** Don’t try a key against several providers.
- **`crates/writeback-lab` takes over the keyboard, mouse focus and clipboard.** Ask before you run it, and don’t run two at once. `writeback-lab ready` exits 0 when nobody is typing.
- **Tests must not touch the real installation.** Set `RUNE_CREDENTIALS=memory` for anything that stores keys. Build with `JUPEN_TRIAL=1` to get a separate identity for install and update tests.
- **Prompt changes need evidence.** Run the matching eval on cases that were not used for tuning, and put the numbers in the pull request.
- **The JSON from `cli.rs` is a contract.** Adding fields is fine. If you rename one, change `skills/jupen/SKILL.md` in the same commit.
- **Don’t copy code from GPL, AGPL, non-commercial or unlicensed projects.** Anything else you borrow goes into `THIRD_PARTY_NOTICES.md`.
- **Only support current systems.** No fallbacks for old Windows versions or old settings formats.

## Style

- Comments, UI text and test messages are in Chinese. Say why, not what. Issues and pull requests can be in either language.
- Prefer less: fewer settings, fewer words, fewer lines. A new option needs a reason that a better default would not solve.
- Test names say what the user can rely on, like `escape_means_not_this_one`.
