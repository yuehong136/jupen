# Changelog

What changed in each version, in English and then in Chinese. Both go on the release page.

先写英文，再在“### 中文”下面写中文，写用户看得懂的话。“- ”开头的几条会显示在装好的朱批的更新提示里，跟着界面的语言。

## Unreleased

- For trying out: when Claude Code is about to post in your name, Jupen can show it to you in Chinese first, with what it promises or claims for you in red. Let it go, say what to change, or stop it. You add the hook yourself: see “Before it goes out” in [docs/architecture.md](docs/architecture.md)

### 中文

- 试用：Claude Code 要用你的名义发 PR、issue、评论、发布说明，或者往主分支推提交时，朱批可以先用中文给你看，替你答应的、替你说的标红。可以发，可以说要改什么，也可以不发。要自己接上，办法见 [docs/architecture.md](docs/architecture.md) 的 “Before it goes out”

## 0.1.6

- Settings is one page you can talk to. Type “以后给客户都软一点”, or hold `Alt E` and say it. What would change is marked in red, and your sentence on the page is rewritten the new way to show you. `Enter` keeps it, `Esc` drops it, and it can be undone. A short word such as “开机” finds the row
- Change the language, the reader or the prompts, and your own sentence in settings is rewritten at once
- `Alt E` with nothing selected opens an empty slip. What you wrote last time no longer comes back by itself; press `↑` to get it
- The gray hint in an empty text box is no longer taken for something you wrote. When it is a suggestion in Chinese, as Claude and Codex show, the slip offers it and `↑` uses it
- The taskbar on Windows shows Jupen’s own icon while settings is open
- The settings window can be resized
- The empty slip is ready for Chinese the moment it opens on a Mac, and on Linux with fcitx5, even if you were typing English. When it closes, your keyboard is back the way it was. Windows already did this
- On a Mac, the input method connects the moment the slip opens, and what you are still composing is kept when it finishes early
- On Windows and Linux, holding the keys to talk now works with any AI service. This computer does the listening: one 850 MB download, then it’s free, works offline, and the sound never leaves the computer. Hold `Alt E` and the slip offers the download, or look for Dictation in settings. If you use OpenAI you can switch to it too
- While you talk, the slip says who is listening: OpenAI, this computer or your Mac. Settings has it in a line of its own
- The microphone also opens on sound cards that insist on their own buffer size
- On Windows, Jupen opens on computers that never had the Visual C++ runtime installed
- On Linux without a graphics driver, the slip could not be drawn but still took `Enter` and `Esc`. Now it lets go of the keys and says what to install
- On Linux with X11, the empty slip closed itself about a second after it opened, so what you typed went nowhere. It now stays open
- On Linux, a quick press of `Alt E` right after starting is no longer taken for holding it to talk

### 中文

- 设置变成了一页，说一句就改。打“以后给客户都软一点”，或者按住 `Alt E` 说出来，要改的地方先用红笔标出来，页面上你的那句话也当场照新的重写给你看。按 `Enter` 照改，按 `Esc` 不要，改完还能改回去。打“开机”这样的短词，就带你到那一行
- 换语言、换对象、改写法，设置里你自己的那句话会马上重写
- 没选中字时按 `Alt E`，纸条是空的。上次写的不再自己冒出来，要用就按 `↑`
- 输入框里的灰色提示字，不再当成你写的。如果是 Claude、Codex 给的中文建议，纸条会问你用不用，按 `↑` 就用
- Windows 上打开设置时，任务栏显示朱批自己的图标
- 设置窗口可以调大小
- Windows 和 Linux 上，接哪家 AI 都能按住说话了：在这台电脑上听，下载一次 850 MB，以后不花钱、不联网也行，声音不会发出去。按住 `Alt E`，纸条会问你要不要下载，也可以在设置的“听写”里点。用 OpenAI 的也能换成它
- 说话时，纸条会写明是谁在听：OpenAI、本机还是 Mac 自带的。设置里也单有“听写”一行
- Mac 和用 fcitx5 的 Linux 上，空白纸条一打开就能直接打中文，原来停在英文也一样，不用先切换。收起以后，键盘还是原来的样子。Windows 上本来就是这样
- Mac 上纸条一打开就接上输入法；输入法提前收尾时，正在拼的字会留下，不再丢掉
- 有的声卡只认自己的缓冲大小，现在也能录音
- Windows 上，从没装过 VC 运行库的电脑也能打开朱批
- Linux 上没有显卡驱动时，纸条画不出来，却还占着 `Enter` 和 `Esc`。现在会马上还回去，并告诉你要装什么
- Linux 的 X11 上，空白纸条打开约一秒就自己收走，打的字也没了。现在会一直开着
- Linux 上刚启动就点一下 `Alt E`，不再被当成按住说话

## 0.1.5

- Jupen now writes for coding agents. In a terminal, Cursor, Claude, Codex or ChatGPT it takes the reader to be an agent, underlined in red because it is a guess; press `Tab` to change it, and it remembers. A limit such as “别的不要动” stays a limit, a question stays a question, several requests are numbered, and file names, logs and Chinese that belongs on screen are left as they are. It adds nothing you didn’t say. On 60 real requests from public projects, the ones that would have sent an agent the wrong way went from about 12 to between 3 and 5, depending on which model judged
- Writing to an agent takes about 1.5 seconds, half of what it did
- The voice Jupen copies can also be writing you like, not only your own
- With English-as-you-type on, each finished paragraph left a thread running until you quit. Fixed

### 中文

- 朱批会跟 agent 说话了。在终端、Cursor、Claude、Codex 和 ChatGPT 里，就当是写给 agent 的；这是猜的，所以画红线，按 `Tab` 换，换过就记住。“别的不要动”还是一条限制，问句还是问句，几件事就编上号，文件名、日志和要显示在界面上的中文一个字不动，你没说的一句不加。拿公开项目里的 60 句真实吩咐来试，会让 agent 做错的从约 12 句降到 3 到 5 句，看由哪个模型来评
- 写给 agent 约 1.5 秒写好，只要原来的一半时间
- 照着写的口气，除了你自己写过的，也可以是你喜欢的写法
- 修好了：开着边打边译时，每写完一段，后台就多留一个线程，直到退出才收走

## 0.1.4

- Jupen knows what you just said. “寄出去了” becomes “I mailed them out” when the last message was about three contracts. It only looks at the last three messages you wrote with Jupen in the same window, to the same reader, keeps them in memory, and forgets them after half an hour. Settings shows how many there are and can clear them
- Jupen can write in your voice. Select some English you wrote yourself, hold `Alt E` and say “以后照这个写”, or paste it in settings. It is kept for that kind of reader, on your computer, and you can remove it any time. Only the voice is copied, never the content, and never your grammar slips
- Jupen can read the chat around the text box, so “他” comes out as “she” when the chat is about Li Jie, and “那个” as the thing they asked for. Off until you turn it on in settings. It reads once, when you press the shortcut, and forgets it when the slip closes
- Jupen can learn from your edits. Change “customer” to “client” after it’s written, and the next time that word comes up it asks whether to always write it that way. Also off until you turn it on
- Words written the way you fixed them now have a black line under them
- English now uses the straight quotes people type. Curly ones were the clearest sign that an AI wrote it

### 中文

- 朱批记得你刚才说过什么。上一句说的是三份合同，这句“寄出去了”就会写成 I mailed them out。只看你在同一个窗口、对同一个人用朱批写的最近三句，只放在内存里，半小时就忘；设置里看得到有几句，也能马上清掉
- 朱批能照你的口气写了。选中一段你自己写过的英文，按住 `Alt E` 说“以后照这个写”，或者在设置里贴进去。同事、客户、开源社区各记各的，只存在你的电脑上，随时能删。只学口气，不学内容，也不学语病
- 朱批可以先看一眼输入框周围的对话，再动笔。聊的是李姐，“他”就写成 she；“那个”是哪个，也说得清。默认不看，在设置里打开。只在按快捷键时看一次，纸条收起就忘
- 朱批可以从你的改动里学。写好以后你把 customer 改成了 client，下次用到这个词，它就问一句以后是不是都这样写。也是默认关着，在设置里打开
- 照你定的译法写的词，下面画一道黑线
- 英文里的引号换成了人平时打的直引号。弯引号是最显眼的“AI 味”

## 0.1.3

- Writing for open source, press `Tab` once more to paste your Chinese too, with the English quoted under it. Projects such as [uv](https://github.com/astral-sh/.github/blob/main/AI_POLICY.md) ask for this when you translate with AI. Jupen remembers it for GitHub
- When the English says something you didn’t, Jupen now tells you. The part a reader would get wrong is underlined in red under your text, and one key puts it right
- Talking is faster. When you let go after a whole sentence, Jupen starts writing before the transcript is final, so the English comes about half a second sooner

### 中文

- 写给开源社区时，再按一下 `Tab`，中文原文也一起贴上，英文引用在下面。[uv](https://github.com/astral-sh/.github/blob/main/AI_POLICY.md) 这样的项目要求用 AI 翻译的人这么写。选过一次，在 GitHub 上就一直这样
- 英文走了样，朱批会自己说出来。对方会读错的地方画上红线，按一个数字就改回你的意思
- 按住说话更快了。说完一整句松手，不等听写收尾就开始写，英文早出来半秒左右

## 0.1.2

Updates stay out of your way, and setting up on a Mac takes fewer clicks.

If you use Jupen on a Mac, install this version by hand once more, the same way as before. macOS will ask you to allow it again, because Jupen is now signed in a way that lasts. After that, it updates itself and keeps your permission and keys.

- Updates install themselves while you’re away, with nothing to click. Jupen then tells you once what changed, and you can go back to the version before
- On macOS, Jupen now updates itself too. It keeps the permission to read other apps, and no longer asks for your password to get at your keys
- On macOS, when you allow Jupen in System Settings, a note next to that window shows where to click, and goes away when you’re done
- On macOS, opening Jupen while it is already running shows its window. Before, nothing happened
- Jupen looks at the window title to tell who you’re writing to: open source on GitHub, or someone it knows when their chat is open. The title stays on your computer
- New command: `jupen status` tells you, or your agent, what is left to set up

### 中文

更新不再打扰你，Mac 上装的时候也少点几下。

在 Mac 上用的话，这一版还要照老办法手动装一次。朱批换了一种能一直用下去的签名，所以系统会请你重新允许一次。从这以后，它自己更新，授权和密钥都会留着。

- 新版趁你不在时自己换上，什么都不用点。换完告诉你一次改了什么，不喜欢可以换回上一版
- Mac 上也会自己更新了。不用重新允许，读密钥也不用再输密码
- Mac 上去系统设置里允许朱批时，旁边有一张纸条告诉你点哪里，允许了自己收走
- Mac 上朱批已经开着时，再点它的图标会打开窗口。以前点了没反应
- 说给谁，也看窗口标题：在 GitHub 上当成写给开源社区，开着和熟人的聊天就当成写给他。标题不会离开你的电脑
- 新命令 `jupen status`：告诉你或你的 agent，还差哪一步没弄好

## 0.1.1

Mostly fixes for macOS, from the first people who tried it. We have no Mac with macOS 27.3 to test on, so if you do, [tell us how it goes](https://github.com/yuehong136/jupen/issues/new/choose).

- On macOS, the shortcut now always opens the slip. If macOS hasn’t allowed Jupen to read other apps yet, you can still write there, and a button takes you to the right page in System Settings
- On macOS 27.3 and newer, Jupen works when you allow it in only some apps
- On macOS, the slip no longer covers the input method’s candidate window
- On macOS, you can type Chinese in the slip. Pinyin came out as plain letters before, because Jupen asked about the keyboard too early when it started
- On macOS, holding the shortcut to speak works with every provider. If yours has no dictation, your Mac’s own takes over, with no key and no cost
- On other systems, if your provider can’t take dictation, the slip says what you need instead of offering to try again
- After you allow Jupen in System Settings, go back to your app and it picks up where you left off
- Update notes follow the language of the interface

### 中文

主要是修好第一批用 Mac 的人遇到的问题。我们手上没有 macOS 27.3 的 Mac，你要是在用，[告诉我们结果](https://github.com/yuehong136/jupen/issues/new/choose)。

- Mac 上按快捷键，一定会打开纸条。系统还没允许朱批读别的软件时，也能先在上面写，旁边的按钮带你去系统设置里允许
- macOS 27.3 起，只允许几个软件也能用
- Mac 上纸条不再盖住输入法的候选窗
- Mac 上能在纸条里打中文了。以前朱批启动时问键盘问得太早，拼音只打得出字母
- Mac 上接哪家服务都能按住说话。它不会听写的话，就用系统自带的，不要密钥，也不花钱
- 别的系统上，接的服务不能听写时，说清楚要什么，不再让你白试一次
- 在系统设置里允许以后，切回原来的软件，朱批自动接着写
- 更新说明跟着界面的语言

## 0.1.0

The first public release. Windows 11 is the main platform. macOS and Linux are previews: on macOS, only a script has run it, on GitHub’s Macs; on Linux, it has only been tested on virtual desktops. Linux needs X11, or GNOME 48 or newer on Wayland.

- Select Chinese and press Alt E (⌥E on a Mac) to see it in English, with the AI’s guesses marked in red. Press a number to switch one, and Enter to replace your text
- When it can’t tell what you meant, it asks. It also tells you what the other person will take from the English
- Hold Alt E and speak Chinese. Hold it again to say what to change
- Select English to have it explained in Chinese, including what was only implied
- Jupen works out who you’re writing to from what you wrote, and keeps a separate tone for each person
- Bring your own model: OpenAI, any OpenAI-compatible service, or Ollama on your own computer
- Try your first line before you enter a key
- It looks at home on each system, and the interface is in English and Chinese
- On Windows it waits in about 12 MB of memory
- It updates itself on Windows and Linux, and goes back to the old version if the new one won’t start. On macOS you update by hand
- A command line and a skill, so your agent can use your wording too

### 中文

第一个公开版本。Windows 11 是正式版；macOS 和 Linux 是预览版：macOS 只用脚本在 GitHub 的 Mac 上走过一遍，Linux 只在虚拟桌面里测过。Linux 支持 X11 和 GNOME 48 以上的 Wayland。

- 选中中文按 Alt E，英文写回原处，猜的词标成红色，按数字就换
- 拿不准会先问一句，还会告诉你对方会读到什么
- 按住 Alt E 说中文，写好后再按住说怎么改
- 选中英文，讲成中文，指出话里有话的地方
- 从话里认出说给谁，每个人各记一份口气
- 模型自己选：OpenAI、兼容 OpenAI 的服务，或者本机的 Ollama
- 第一次打开先落一笔看看，不用密钥
- 三个系统各有各的样子，界面有中文和英文
- 在 Windows 上待命只占约 12 MB 内存
- Windows 和 Linux 会自动更新，新版打不开就换回旧版；macOS 要手动更新
- 命令行和技能，让你的 agent 也用得上你的说法
