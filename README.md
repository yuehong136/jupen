<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/hero-dark.png">
  <img alt="Chinese typed in a chat box, English laid over it. Two phrases are underlined in red, each with a short note saying what the AI assumed." src="assets/hero-light.png" width="860">
</picture>

# Jupen 朱批

**Write in Chinese. Send English that says what you meant.**

[中文](README.zh-CN.md) · [Download](https://github.com/yuehong136/jupen/releases/latest) · [Set it up with your agent](docs/agent-setup.md) · [How it works](docs/architecture.md)

</div>

Your coding agent acts on exactly what it reads. A translator puts the button label you asked for into English, turns a question into a statement, and never says which words it guessed. When you write “等我跟老板对一下”, something has to decide whether 老板 is your manager or the owner, and you never hear about it.

Jupen shows its guesses. It works in the app you are already typing in, lays the English over your own line, and marks in red what it had to assume. One key swaps a wrong guess for the right one.

The name comes from 朱批 (*zhūpī*), the red-ink notes emperors wrote between the lines of a report. Say it *JOO-pen*.

## What it does

Select Chinese in any app and press **Alt E** (**⌥E** on a Mac).

| | |
| --- | --- |
| **Marks its guesses** | Red underlines are the AI’s judgment, with the assumption written above. Press `1`, `2` or `3` to switch. |
| **Talks to your agent** | In a terminal, Cursor, Claude Code, Codex or ChatGPT it writes for an agent: a limit stays a limit, a question stays a question, and file names, logs and on-screen Chinese are left alone. It adds nothing you didn’t say, and takes about 1.5 seconds. |
| **Asks when it matters** | “把服务器重启了”: did you restart it, or should they? It writes the likelier one and asks. |
| **Tells you how it reads** | A second model sees only the English and says, in Chinese, what the other person will take from it. If that isn’t what you meant, the part that drifted is underlined and one key fixes it. |
| **Knows who it’s for** | Mention 王总, or open a chat with 王总, and it writes to 王总. On GitHub it writes for open source, and can attach your Chinese as many projects ask. Press `Tab` to change. Each person keeps their own tone. |
| **Listens** | Hold **Alt E** and speak Chinese. Hold it again and say “softer” to revise. |
| **Reads between their lines** | Select English to get it in Chinese, with what was only implied marked in red. Then answer in Chinese. |
| **Keeps up as you type** | Off by default; turn it on per app in the tray menu. Pause, and English for that paragraph appears. `Tab` takes it, or just keep typing. |
| **Learns your wording** | Say “以后灰度发布都译成 staged rollout” once. It is kept in a plain text file you can edit. |

`Enter` replaces your text. Jupen never presses send.

## Install

**Windows 11, x64.** Download [`Jupen-Setup.exe`](https://github.com/yuehong136/jupen/releases/latest/download/Jupen-Setup.exe) and open it. No admin rights needed. Then paste an API key, or sign in with ChatGPT.

The installer is not code-signed yet, so Windows will warn you. Check it against `SHA256SUMS` on the [release page](https://github.com/yuehong136/jupen/releases/latest) first.

**macOS 15 or newer, Apple silicon. Linux, x86_64** (Ubuntu 24.04, Debian 13 or newer, on X11 or GNOME 48+ Wayland). Both are previews:

```sh
curl -fsSL https://raw.githubusercontent.com/yuehong136/jupen/main/install.sh | sh
```

It installs for your user only, and checks the download against `SHA256SUMS`. On a Mac, you then allow Jupen once in System Settings; a note next to that window shows where to click. See [where each system stands](#where-it-stands) first.

### Or let your agent do it

Paste this into Claude Code, Codex, Cursor, or whatever you use:

```text
Read https://raw.githubusercontent.com/yuehong136/jupen/main/docs/agent-setup.md and follow it to set up Jupen on this computer. Ask me before you install anything.
```

## Give it to your agent

Your agent can write English for you. It does not know that 埋点 is “event tracking” on your team, or how you talk to 王总. Jupen does, and it has a command line:

```console
$ jupen write --to 王总 --json "报价下周三给您"
{
  "back": "我下周三把报价发给你。",
  "english": "I'll send you the quote next Wednesday.",
  "guesses": [],
  "question": null,
  "to": {
    "guessed": false,
    "name": "王总"
  }
}
```

- `jupen write` turns Chinese into English, and returns the guesses and the question along with it.
- `jupen read` explains a message in Chinese, with what is only implied.
- `jupen habits` lists your fixed terms, wording, and people. It is offline and free.

Install the skill so your agent knows when to use them:

```sh
npx skills add yuehong136/jupen
```

## At home on each system

White paper, black ink and red marks are the same everywhere. The rest follows the system.

- **Windows 11:** the slip lies on your own line. Settings use Mica, and the taskbar menu has “Write something”.
- **GNOME:** a Wayland desktop decides where a window goes, so the slip is a sheet in the middle, with your Chinese above the English and the buttons in the header bar.
- **macOS:** the bar under the slip is Liquid Glass on macOS 26, and Jupen is in the Services menu.

The interface is in Chinese or English and follows your system. On Windows the slip is drawn by the CPU, so waiting in the tray takes about 12 MB of memory and no GPU. It appears in about 30 ms.

## Bring your own model

OpenAI is the default. DeepSeek, Qwen, Kimi, Zhipu, Doubao, OpenRouter, Ollama on your own machine, and any OpenAI-compatible address work too. Read-back and refine need OpenAI. Voice doesn’t: a Mac can use its own dictation, and Windows and Linux can download a model that listens on the computer itself. The writing prompts can be edited in settings.

## What leaves your computer

The text you select or say goes to the provider you picked, straight from your computer. Jupen has no server, no account, and no analytics. It reads the chat around your text, or learns from how you edit its English, only after you turn that on in Settings. Your key stays in Windows Credential Manager, the macOS Keychain, or your Linux keyring. Details are in [PRIVACY.md](PRIVACY.md).

## How good is it

We test against a plain “translate this” prompt on the same model, with 120 messages the prompts were never tuned on.

- **58 wins, 32 ties, 30 losses.** That is 66% of the decided ones. Most of the gain is in email, GitHub, and social posts. Chat is about even.
- **About 7 in 10 real ambiguities get marked.** About 1 in 10 clear sentences gets a mark it did not need.
- **English starts in 0.7 seconds** and settles in about 2.5.

The judges were two Claude reviewers, not bilingual people, so read these as a direction and not proof. Data, scripts, and what failed are in [evals/](evals/README.md).

## Where it stands

Version 0.1.4, and early.

| | |
| --- | --- |
| **Windows** | Used daily. Replacing text is tested in Chrome, Edge, Notepad, Cursor, Windows Terminal, the classic console, and mintty. WeChat, Feishu, and WPS are untested. |
| **Linux** | Preview. Tested on virtual desktops, not on a real one: X11 with Chrome, GTK and Qt apps, LXTerminal and xterm, and GNOME 50 on Wayland. On Wayland, GNOME asks you twice the first time: once for the shortcut and once for pasting. Live translation works on X11 only. KDE and other Wayland desktops are untested. |
| **macOS** | Preview. A script opens it on GitHub’s Macs (macOS 15 and 26), types Pinyin into the slip, and rewrites a line in TextEdit. People use it on macOS 27.3, but we have no Mac to test that on. Other apps and input methods from other makers are untested by us. If you try it, [tell us what happened](https://github.com/yuehong136/jupen/issues/new/choose). |

When Jupen cannot confirm the text went in, it says so and leaves the English on your clipboard.

## Contributing

Start with [CONTRIBUTING.md](CONTRIBUTING.md). Agents should read [AGENTS.md](AGENTS.md). A Chinese sentence it got wrong is the most useful thing you can send: [open an issue](https://github.com/yuehong136/jupen/issues/new/choose).

Built with [Rune](https://github.com/anomalyco/rune). Thanks to [Handy](https://github.com/cjpais/Handy) and [Hex](https://github.com/anomalyco/hex), whose work on putting text back into other apps taught us a lot.

[Apache-2.0](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)
