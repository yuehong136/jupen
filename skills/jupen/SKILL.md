---
name: jupen
description: Turn what the user means in Chinese into natural English in their own wording, and flag what had to be guessed. Use when the user gives Chinese text and wants an English message, email, reply, PR description, issue, commit message or post; asks how to say something in English to a specific person; or wants to know what an English message really implies. Also use it to look up the user's fixed Chinese-to-English terms before writing English for them. Needs the Jupen app.
license: Apache-2.0
compatibility: Jupen installed, on Windows 11 x64, macOS 15 (Apple silicon) or Linux x86_64. `write` and `read` need network access and the user's own API key.
---

# Jupen

Jupen knows things about this user that you don't: their fixed terms, the wording they like, the people they write to. It also reports what it had to guess, so the user can catch a wrong guess before anyone else does.

## Find it

Run `jupen --version`. If the command is not found, try the full path; a shell that was open during installation doesn't have the new PATH yet.

```powershell
& "$env:LOCALAPPDATA\Programs\Jupen\jupen.exe" --version   # Windows
```

```sh
~/.local/bin/jupen --version   # macOS, Linux
```

If that is missing too, Jupen is not installed. Offer to set it up with https://raw.githubusercontent.com/yuehong136/jupen/main/docs/agent-setup.md. Don't install it without asking.

## Look up the user's wording

```sh
jupen habits --json
```

Offline and free. `terms` are fixed translations, `manners` are standing requests about tone, `people` are the readers they have written to, and `samples` are messages the user wrote themselves, so you can hear their voice. Copy how a sample sounds, never what it says. Do this before you write English for the user yourself, and follow the terms.

## Chinese to English

```sh
jupen write --json "这个需求先别急着做，等我跟老板对一下再说"
jupen write --json --to 王总 --re "When can you send the quote?" "下周三给"
```

- `--to` is who will read it: `coworker`, `agent` (a coding agent such as Claude Code), `client`, `opensource`, `public`, or any name. Leave it out and Jupen works it out from the text.
- Some open source projects ask people who translate with AI to post their own words too. If the project has an AI policy, follow it. Most that ask want the Chinese first, then the English under it as a quote (`> `).
- `--re` is the message being answered. Pass it whenever you have it.
- `--note` is a wish for this one message, such as `语气软一点`.
- For long or multi-line text, pipe it in on stdin instead of quoting it. One message can be up to 6,000 characters.
- In Windows PowerShell 5.1, run `$OutputEncoding = [Text.UTF8Encoding]::new()` first, or piped Chinese arrives as question marks. Jupen refuses such text with `garbled`.

You get:

| Field | What it is |
| --- | --- |
| `english` | The text to use, as is |
| `guesses` | Phrases that could mean something else. `read_as` is the meaning chosen, `or` lists the others with their English |
| `question` | Set when the whole message could mean two things. `answers` has a full English version for each |
| `back` | What a reader would take from the English, in Chinese |
| `drift` | Set when one part of that is not what the user said. `heard` is the part in `back`, `meant` is what the user meant |
| `to` | Who it was written for, and whether that was guessed |
| `checked` | `false` means the check for guesses did not finish. An empty `guesses` then says nothing |

Then:

1. Give the user `english` unchanged. If you need to change it, say what you changed.
2. If `question` is set, ask it before the text is used.
3. If `checked` is `false`, say the text was not checked for ambiguity.
4. If `guesses` is not empty, show each one in a line: the phrase, how it was read, and the alternative. Skip it only when the conversation already settles it.
5. If `drift` is set, tell the user before the text is used, and offer to fix that part. Compare `back` with what the user said yourself too: the check can miss things.

## What a message implies

```sh
jupen read --json "I wonder if we might want to think a bit more about error handling before merging."
```

`chinese` is the message in Chinese. `implied` pairs a quote with what is meant but not said.

## Rules

- `write` and `read` send the text to the AI provider the user chose and spend the user's credit. Send only the message itself, never secrets, keys or whole files.
- Jupen only returns text. Posting, sending or committing it is a separate step that needs the user's go-ahead.
- Never ask for the API key or read it from the system. The user enters it in the app.
- If something doesn't work, run `jupen status --json`. It is offline, and `missing` names what is left to set up: `running` (open the app), `key` (connect a model), `allowed` (the user allows Jupen in System Settings on a Mac).
- Exit code 3 means there is no usable key yet. Run `jupen` to open the app and let the user paste one. With 1, read `error.code` and tell the user. With 2, fix the command.
