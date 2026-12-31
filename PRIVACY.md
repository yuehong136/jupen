# Privacy

Jupen has no server, no account of its own, and no analytics. This page lists everything that leaves your computer.

| What | Where it goes | When |
| --- | --- | --- |
| The text you selected or typed, the message you are answering, and who it is for. With it go up to 40 saved terms found in the text, up to 6 of your standing requests, the names and notes of up to 6 people you write to, so it can tell who this is for, up to 5 pieces of your own English if you gave it any, and the last 3 messages you wrote with Jupen in the same window to the same reader, Chinese and English, if they are less than half an hour old | The AI provider you chose | When you press Alt E, or run `jupen write` or `jupen read` |
| Your voice, with up to 50 saved terms and names so they are heard right | OpenAI, if you use an OpenAI key. Otherwise a Mac does the listening itself, or sends the sound to Apple if it can’t, and on Windows and Linux a model you downloaded listens on this computer | While you hold Alt E to speak |
| The paragraph you are writing | The AI provider you chose | After you pause, only in apps where you turned on live translation. It is off by default |
| Up to 1,200 characters around the text box you are writing in: what you can see above it, and what is before and after the cursor. This is mostly what other people wrote to you | The AI provider you chose | When you press Alt E to write, only if you turned on “reads the chat around it”. It is off by default |
| A piece of English Jupen wrote for you, your Chinese, and what you changed the English to | The AI provider you chose | After you change it, only if you turned on “learns from edits”. It is off by default |
| What your agent is about to post in your name | The AI provider you chose | Before it goes out, only if you added `jupen guard` to your agent’s hooks |
| Your API key | The provider it belongs to | With each request |
| A request for the update list, and the new version | GitHub | At startup and every four hours |

If the provider is Ollama on your own computer, the text does not leave it.

## What providers keep

Jupen asks OpenAI not to store responses. OpenAI may still [keep content for up to 30 days](https://developers.openai.com/api/docs/guides/your-data.md) to watch for abuse. Other providers have their own rules.

## What stays on your computer

- **Keys and sign-ins:** Windows Credential Manager, the macOS Keychain, or the keyring on Linux. The app can replace or delete a key, but never shows it again.
- **Settings, fixed terms, tone, people and English you wrote:** plain text files in `%APPDATA%\Jupen` (`~/Library/Application Support/Jupen` on a Mac, `~/.config/Jupen` on Linux). You can read, edit or delete them.
- **Recordings and past messages:** not saved to disk. The last English and anything that could not be put back stay in memory so you can copy them again. So do the last messages you wrote, up to 24 for half an hour, so that “he” and “that one” come out right; settings can clear them at once. The last 30 pieces of English Jupen wrote are kept in memory too, so that it never takes its own writing for yours. All of it is gone when Jupen quits.
- **What your agent was going to post, if you use `jupen guard`:** `outgoing.jsonl` counts what you let go, changed or stopped. `outgoing-seen.txt` in `%LOCALAPPDATA%\Jupen` holds fingerprints of the last 400 you let go, so you are not asked twice. The words themselves are in neither.
- **A log:** `jupen.log` in `%LOCALAPPDATA%\Jupen`, at most two files of about 200 KB. It says which step ran, how long it took and what failed. What you write, the English and your keys are never in it. It stays on your computer unless you press “Copy diagnostics” and paste it somewhere yourself.

Uninstalling asks whether to keep these or delete them all.

## What Jupen reads

It reads the text you selected when you press the shortcut. It does not take screenshots, and it does not read password fields. With live translation on, it reads the paragraph at the cursor in the apps you picked, and nothing anywhere else.

Two settings let it read more. Both are off until you turn them on:

- **Reads the chat around it.** Each time you press the shortcut to write, it reads the words around the text box once, so that “he” and “that one” come out right. It leaves out password fields, hidden text, the browser’s address bar, terminals, and lists beside the conversation. The words go to your provider with your message, and are dropped when the slip closes. They are never saved, logged or remembered.
- **Learns from edits.** After it puts English back, it looks at that text box now and then to see how you change that piece. It stops when you send it, switch windows or write the next one, and after three minutes at most. If you swapped a word, the word waits in `noticed.txt`. Jupen asks the next time it comes up, and only keeps it if you agree.

It has no keyboard hook, so it does not see which keys you press.

To guess who you are writing to, it looks at the title of the window you are in, such as a GitHub page or a chat with someone you told it about. The title is compared on your computer. It is not sent to the model or written to the log.
