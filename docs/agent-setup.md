# Set up Jupen for your user

You are an AI agent, and your user asked you to install Jupen on this computer. Work through the steps in order. Do each check before you go on, and stop at the first one that fails.

Jupen is a small desktop app. The user selects Chinese anywhere, presses Alt E (⌥E on a Mac), and gets English in the same place, with the AI’s guesses marked in red. Tell them that in one sentence before you start.

## Rules for you

- **Ask before you install.** Say what will be downloaded, from where, and where it goes. Wait for a yes.
- **Never handle the API key.** The user pastes it into the app’s own window. Don’t ask for it in chat, and don’t read it from a file, an environment variable or the system’s key store.
- **Don’t work around system or company security.** If SmartScreen, Gatekeeper, antivirus or a policy stops something, tell the user what it said and leave the decision to them.
- **Change nothing else.** No other software, no settings outside these steps.

## 1. Check the computer

| System | Needs | State |
| --- | --- | --- |
| Windows | Windows 11, x64 | Used daily. Go on with this step |
| Linux | x86_64, glibc 2.39 or newer, an X11 session or GNOME 48+ on Wayland | Preview. Go to [macOS and Linux](#macos-and-linux) |
| macOS | macOS 15, Apple silicon | Preview, tested only by script. Go to [macOS and Linux](#macos-and-linux) |

On Windows:

```powershell
[Environment]::OSVersion.Version.Build; $env:PROCESSOR_ARCHITECTURE
```

**Check:** the build is 22000 or higher, and the architecture is `AMD64`. If not, tell the user and stop.

## 2. Download

Get the installer and its checksum from the latest release:

```powershell
$from = 'https://github.com/yuehong136/jupen/releases/latest/download'
$to = Join-Path $env:TEMP 'jupen-setup'; New-Item -ItemType Directory -Force $to | Out-Null
'Jupen-Setup.exe', 'SHA256SUMS' | ForEach-Object { Invoke-WebRequest "$from/$_" -OutFile (Join-Path $to $_) }
$want = ((Get-Content "$to\SHA256SUMS") -match 'Jupen-Setup.exe').Split(' ')[0]
(Get-FileHash "$to\Jupen-Setup.exe").Hash -eq $want
```

**Check:** the last line prints `True`. If it prints `False`, delete the file and stop.

## 3. Install

The installer is not code-signed yet. Tell the user that before you run it. It installs for this user only, needs no admin rights, and goes to `%LOCALAPPDATA%\Programs\Jupen`. It adds a Start menu entry and puts that folder on the user’s PATH.

```powershell
Start-Process "$to\Jupen-Setup.exe" -ArgumentList '--quiet' -Wait
$jupen = "$env:LOCALAPPDATA\Programs\Jupen\jupen.exe"; & $jupen --version
```

**Check:** it prints a version number. Then delete the `$to` folder.

If the user already has Jupen in another folder, the installer updates it there. Find it with:

```powershell
(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\app.jupen').InstallLocation
```

## 4. Let the user connect a model

Open the app:

```powershell
Start-Process $jupen
```

Tell the user: “A window has opened. Paste an API key there, or sign in with ChatGPT. OpenAI, DeepSeek, Qwen, Kimi, Zhipu, Doubao, OpenRouter and a local Ollama all work.” Wait until they say it’s done.

**Check:** this returns English and exit code 0. It sends one short sentence to their provider, which costs a fraction of a cent.

```powershell
& $jupen write --json "明天下午三点开会，别忘了带报告"; $LASTEXITCODE
```

Exit code 3 means there is no key yet. Go back to the window with the user.

Then ask the app itself whether anything is left. This is offline and free:

```powershell
& $jupen status --json
```

**Check:** `ready` is `true`. If not, `missing` says what to do next: `running` means open the app, `key` means connect a model, and `allowed` means the user still has to allow Jupen in System Settings on a Mac.

## 5. Offer the skill

This step is optional. The skill teaches you when to use `jupen write`, `jupen read` and `jupen habits`. Ask whether they want it, then use whichever the user has:

```sh
npx skills add yuehong136/jupen
gh skill install yuehong136/jupen jupen --scope user --agent claude-code   # or codex, cursor, gemini-cli…
```

**Check:** the installer lists `jupen`, or `SKILL.md` is in your skills folder.

## 6. Show them the first one

Tell the user to select a line of Chinese in any app and press Alt E, then Enter to replace it. Red underlines are guesses, and the number keys switch them. Holding Alt E records speech.

To remove Jupen later, they can open Settings → Apps → Jupen 朱批 → Uninstall. It asks whether to keep the key and saved wording.

## macOS and Linux

These replace steps 1 to 3. Tell the user it is a preview before you start.

```sh
uname -sm; sw_vers -productVersion 2>/dev/null || { ldd --version | head -1; echo "$XDG_SESSION_TYPE $XDG_CURRENT_DESKTOP"; gnome-shell --version 2>/dev/null; }
```

**Check:** `Darwin arm64` with 15 or higher, or `Linux x86_64` with glibc 2.39 or higher and either `x11`, or `wayland` with GNOME Shell 48 or higher. Other Wayland desktops are untested; say so and let the user decide. If another check fails, tell the user and stop.

Download the install script, read it, and tell the user what it does: it puts one program in `~/.local/bin` (on a Mac, `Jupen.app` in `~/Applications` and a link), checks it against `SHA256SUMS`, and opens it. It never uses `sudo`.

```sh
curl -fsSL https://raw.githubusercontent.com/yuehong136/jupen/main/install.sh -o /tmp/jupen-install.sh
sh /tmp/jupen-install.sh
~/.local/bin/jupen --version
```

**Check:** it prints a version number.

- **Linux:** if the script says a library is missing, show the user the `apt` command it printed. They run it themselves.
- **GNOME on Wayland:** the first time, GNOME asks twice, once to add the shortcut and once to let Jupen paste. Only the user can answer.
- **macOS:** the user has to allow Jupen once in System Settings, and only they can do that. At the end of setup, or from the button in its window, Jupen opens the right page and puts a note next to it that says what to click: a switch under Accessibility, or on macOS 27.3 and newer, the + button under System & App Protection Override. There they can choose just the apps they write in, set to At Any Time. Wait until `~/.local/bin/jupen status --json` no longer lists `allowed` under `missing`. Until then the slip still opens, and the translation goes on the clipboard. Later updates keep this permission and the key.

Then go on with step 4. The window is already open, and the command is `~/.local/bin/jupen` instead of `& $jupen`. To remove it, run the same script with `--uninstall`; settings and keys stay.

End of setup file.
