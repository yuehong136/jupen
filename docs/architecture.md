# How Jupen works

Three things have to go right: the English has to say what you meant, you have to be able to see what was guessed, and the text has to land in the other app without losing anything.

```mermaid
flowchart LR
  A["Alt E"] --> B["Read the selection<br>and where it is"]
  B --> C["Draft"]
  C --> D["Polish"]
  D --> E["Mark guesses<br>or ask one question"]
  D --> F["Read back<br>by a second model"]
  F --> K["Compare with<br>what you said"]
  E --> G["Slip over your line"]
  K --> G
  G -->|Enter| H["Write back<br>and check"]
```

## Writing the English

Each message takes several short requests instead of one long one.

| Step | What it sees | Median, from the start |
| --- | --- | --- |
| Draft | Chinese, reader, fixed terms, the message being answered | starts at 0.7 s |
| Polish, skipped when an agent is reading | Chinese and the draft | done at 2.6 s, or 1.5 s without it |
| Guesses | Chinese and the final English | done at 3.6 s |
| Question | Short messages only, in parallel with the guesses | 1.5 s after the final English |
| Read back | The final English and nothing else | about 0.5 s after the final English |
| Compare | Chinese, the final English and the read-back | about 1.3 s after the read-back |

Splitting it up won 66% of decided comparisons against a plain prompt. Doing everything in one request won 49%, and writing the marks in the same request made the English worse every time we tried. The numbers and sources are in [findings.md](../evals/findings.md) (Chinese).

The prompts are in [`prompts/`](../prompts/README.md). They are compiled into the app, and the evals read the same files.

**Guesses.** The model goes through seven kinds of ambiguity: which day, how many, who does it, what it refers to, whether it is finished, how far it reaches, and which sense of a word. It has to name evidence that settles each one. The app then drops anything that has evidence.

**Read back.** A different model gets only the English, so it cannot fill gaps from the Chinese. If the English is off, its Chinese is off too, and you can see it.

**Compare.** The writing model then checks the read-back against your Chinese. When a fact, a promise or the tone drifted, that part gets a red line and a number that puts it right. It points out one part at most, and stays quiet about differences that don’t matter: in our tests it found all 24 drifted messages, and one key press fixed all 24. In 120 real translations it spoke up 7 times.

## Putting it back

This lives in `crates/platform`, with one folder for each system. The steps are the same everywhere; what follows describes Windows, and [the table below](#on-each-system) has the rest. The rule is that a replacement counts only when the English is seen in the text field.

1. **Save the clipboard first.** If something on it cannot be saved, such as a mail attachment, Jupen leaves the clipboard alone and does not write.
2. **Wait for quiet.** After 40 ms without clipboard activity, it checks that the same window is in front and the same text is still selected. Then it pastes.
3. **Get a receipt.** The clipboard uses delayed rendering, so Windows tells us when the target app reads the English. Clipboard managers reading it do not count.
4. **Count.** It looks for one more copy of the English in the field, for up to two seconds. If the original is gone, the rest is unchanged and the English is missing, it pastes once more, and only once.
5. **Restore, or say so.** If the text is there, the old clipboard comes back. If not, the English stays on the clipboard and the bar says so.

Apps that hide their text, such as terminals and some editors, can only confirm that the English was read. Then Jupen says “pasted”, not “replaced”.

Password fields are never read. Windows running as administrator cannot be read or written, so Jupen says that and does nothing.

### On each system

| | Windows | Linux, X11 | Linux, Wayland | macOS |
| --- | --- | --- | --- | --- |
| Read the text | UI Automation | AT-SPI, or the PRIMARY selection | The same | Accessibility API, which the user has to allow |
| Where it is | UI Automation | AT-SPI | No app can know. The slip opens in the middle | Accessibility API |
| Clipboard | Delayed rendering, which says who read it | X11 selections, which say who read it | Wayland data offers | Pasteboard. It does not say who read it, so only the text field counts |
| Paste | Simulated keys | XTest | RemoteDesktop portal. The user allows it once | Simulated keys |
| Old terminals | Ctrl Shift V or Shift Insert | Shift Insert with the English in PRIMARY as well | Ctrl Shift V | ⌘V |
| Dictation without OpenAI | Qwen3-ASR on this computer, `ear/here.rs` | The same | The same | The system’s own dictation |
| Shortcut | `RegisterHotKey` | X11 grab | GlobalShortcuts portal, GNOME 48 or newer. The user allows it once | Carbon hot key |
| Tested | On real desktops, and by script on GitHub’s Windows (`look-windows.sh`) | By script on a virtual desktop (`look-linux.py`) | On a virtual GNOME 50 desktop | By script on GitHub’s Macs: TextEdit (`look-mac.sh`), Pinyin in the slip (`type-mac.sh`), dictation (`hear-mac.sh`), and updating (`update-mac.mjs`) |

On Wayland an app can’t take single keys, so the slip takes the keyboard focus itself, and gives it back before it pastes. It can’t see where the cursor is either, so live translation is off there.

## Showing it

The slip is drawn with [Rune](https://github.com/anomalyco/rune), a Rust UI framework from the opencode team. Rune has no releases yet, so it is pinned to a commit.

- The window is created once at startup and stays hidden. That is why it appears in about 30 ms.
- On Windows the slip is drawn by the CPU. That took waiting memory from over 100 MB to about 12, with the GPU untouched. Only the settings window uses the GPU, and lets go of it when it closes.
- UI Automation says where the selected text is, and the slip goes over it. If an app does not say, the slip goes next to the cursor.
- Red is only for what the AI decided. A name with a red underline was guessed, and a black one was chosen by you.

### One slip, three shells

The paper, the ink and the red marks never change. The shell does:

- **Windows and X11:** the slip covers your line, with a dark bar below it (`view.rs`). Settings are on Mica, and `jumplist.rs` fills the taskbar menu.
- **Wayland:** `view/sheet.rs` draws a sheet in the middle, with a header bar, your Chinese on top and the English below.
- **macOS:** the same slip as Windows, but the bar is system glass and the paper stays opaque. A Services entry and the menu bar icon open it. Never name a system Kaiti font there: macOS offers to download it, and the app waits for the answer. Never ask about the keyboard layout or input source before the first window exists: macOS then treats the app as one without input methods until it quits, and Pinyin comes out as plain letters. The slip you type in sits at window level 19, just under the candidate window.

The notes in the margin are in Kaiti. Where the system has none, Jupen brings its own, a cut-down LXGW WenKai in `assets/kai/`.

### Languages

The interface follows the system language and falls back to English. Every sentence is in `crates/jupen/i18n/app/<language>.json`, and the build fails if one is missing. To add a language, copy `en.json`, translate it, and list it in `i18n/locales.json`. `JUPEN_LANG=en` picks one for a single run.

## What it remembers

There is no server, no database and no vector search. Memory comes in two kinds:

| | What | Where | Until |
| --- | --- | --- | --- |
| Just said | The last three messages from the same window to the same reader, Chinese and English | Memory only (`recent.rs`) | Half an hour, or until Jupen quits |
| Kept | Fixed terms, tone, people, who each app is for, English you wrote | Text files in the settings folder (`habits.rs`, `samples.rs`) | You remove it |

- **Only you can add to it.** Something is kept when you say so, or when you agree after Jupen asks. It asks when you make the same change twice on the slip, or fix a word after it was put back (`edits.rs`, off by default). Text from other apps never becomes a memory, so a message you read can’t plant one.
- **Code picks what applies**, by reader, app and the words in your Chinese. No model decides, and no request is added. With 300 entries of each kind, reading and matching take about 2 ms.
- **You can see it work.** English that follows one of your fixed terms has a black line under it. Settings lists everything, with a × to remove it at once.
- **“Just said” is for understanding, not for content.** It settles who “he” is and whether it is one contract or three. It must not bring up anything else, because the next message may be for someone else. If the window or the reader changed, it is not sent at all.

What applies is sent to your AI provider with the message. That is the only place it goes.

### The chat on screen

Off by default. With it on, pressing the shortcut also reads the words around the text box, once, through the same accessibility interfaces as the selection (`platform/around.rs`, `sight.rs`). It starts in parallel and does not hold up the slip. The slip only waits, for 120 ms at most, when it is about to take the focus, because after that nobody can tell which box it was.

Everything found there was written by someone else, so it is treated as hostile: it goes in a tag of its own that it cannot close, the prompt says that nothing in it is an instruction, and it never reaches the memory, the log or the next message. On the web, reading stops at the page, because the address bar can hold tokens.

## Settings by asking

The bar at the bottom of the settings window takes a sentence, typed or spoken (`settings/say.rs`). A language, a reader or a shortcut on its own is recognized here, and a short word finds its row. Anything else goes to the model with the present settings: the Chinese side of your fixed terms, your wishes, the names of people it knows and the apps it has seen, but not the English you wrote or what was just said. It answers with a list of changes, and each is checked against what exists before it is shown.

Nothing changes until you press `Enter`. Until then the changes are red, because the AI chose them, and the sentence on the page is written the new way so that you can judge by the result.

## Live translation

Off by default, and turned on per app from the tray menu. There is no keyboard hook. Jupen checks how long the keyboard and mouse have been idle. After 0.8 seconds it reads the paragraph at the cursor. If you wrote it just now, it is Chinese, and the input method is not in the middle of a word, the English appears next to it. `Tab` takes it, and typing on puts it away.

## Updates

The app reads a signed list (`latest.json`) from the latest GitHub release. `scripts/release.mjs` writes and signs it, and `crates/jupen/src/update.rs` checks it. Every build then replaces itself: `update/file.rs` swaps the program on Windows and Linux, `update/bundle.rs` the whole `Jupen.app`. Two builds with the same version number are ordered by build time.

On a Mac, two things are tied to the signature, and both would be lost with every update if each build had its own. The permission to read other apps belongs to whatever matches the signature’s requirement, so `scripts/sign.mjs` signs each release with the same certificate. Keychain items belong to one exact build unless Apple issued the certificate, so the old version passes the keys to the new one through a pipe, and the new one saves them again as its own (`update/keys.rs`). `scripts/update-mac.mjs` checks both on a real Mac.

Nobody is asked to restart. The new version is downloaded and tried in the background, and goes in once the screen is locked, or the keyboard and mouse have been still for five minutes, and nothing would be lost: no slip or settings window open, nothing left to put back, no key being checked, and half an hour since the last English, which only lives in memory. On a Mac it also waits while the keychain is locked, because the keys could not be passed on. The log says what it is waiting for. The new copy opens no window, takes no focus and stays paused if the old one was. Otherwise it goes in at the next start, or when you click it in the tray menu. The next time you put English back, the slip adds one line about what changed. Settings lists the rest, next to a button that goes back to the version before.

After an update the old program stays for a moment and watches. If the new one does not get as far as being ready within 90 seconds, the old one takes its place again and that build is skipped from then on.

## The command line

`jupen write`, `jupen read` and `jupen habits` run inside the same program, with the same settings, key and habits. The program is a console program, so a terminal waits for it. Its manifest asks Windows not to open a console window when it starts from the desktop. JSON goes to stdout and nothing else does.

### Before it goes out

`jupen guard` is a hook. An agent runs it before each command and hands it the command as JSON. `outgoing/command.rs` works out, without running anything, whether the command would post words as the user: a pull request, an issue, a comment, a release, or commit messages pushed to the main branch. If not, it leaves without a word. If so, `outgoing.rs` opens a sheet in the corner with the words in Chinese, red where the agent promised or claimed something for the user.

- **It only ever says no.** Letting something go means printing nothing, so the agent’s own permission rules still apply.
- **It never takes the keyboard.** The sheet gets it when the user clicks. AppKit would hand it over as soon as the panel appears, so on a Mac the panel says it cannot take keys until then (`mac/click.rs`). A click in the first 0.7 seconds after “发” appears does not count.
- **Nobody there means no.** After three minutes without a touch, or with the screen locked, the agent is told to go on with other work.
- **What it cannot read, it does not guess.** If the text comes from a program or an editor, the agent is asked to write it out in the command.

It catches an agent that forgot to ask, not one that wants to get around it. For Claude Code, put this in `.claude/settings.local.json`:

```json
{ "hooks": { "PreToolUse": [{ "matcher": "Bash|PowerShell", "hooks": [{ "type": "command", "command": "jupen", "args": ["guard"], "timeout": 600 }] }] } }
```

## When something goes wrong

`journal.rs` keeps a small log of steps, times and failures in `jupen.log`. Never pass it anything the user wrote. Settings has a button that copies the version, the system and the last lines, for bug reports. A settings file that can’t be read is set aside as `settings.bak.json`, not overwritten.

## Testing against real apps

`crates/writeback-lab` opens its own windows and real apps, types, and checks the result:

- 31 awkward cases in its own windows: the app freezes, the selection changes while waiting, something else grabs the clipboard, and so on
- 33 checks each in Chrome and Edge, across plain fields and CodeMirror, Quill, ProseMirror and Lexical
- Notepad, Cursor, Windows Terminal, the classic console and mintty

It takes over the keyboard and clipboard, so it stops as soon as it notices someone typing.
