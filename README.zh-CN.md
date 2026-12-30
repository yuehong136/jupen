<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/hero-zh-dark.png">
  <img alt="聊天框里写着中文，英文盖在上面。两处画了红线，行间写着 AI 是怎么理解的。" src="assets/hero-zh-light.png" width="860">
</picture>

# Jupen 朱批

**用中文写，发出去的英文就是你的意思。**

[English](README.md) · [下载](https://github.com/yuehong136/jupen/releases/latest) · [让 agent 帮你装](docs/agent-setup.md) · [怎么做到的](docs/architecture.md)

</div>

agent 照着读到的字办事。翻译工具却会把你指定的中文按钮译成英文，把问句写成断言，猜了哪个词也不说。你写“等我跟老板对一下”，老板是直属上级还是公司老板，总得有人定，而你从来不知道它定了什么。

朱批把猜的地方标出来。你在哪个软件里写字，它就把英文盖在那一行上，猜的词画上红线，行间写明是怎么理解的。猜错了，按一个数字就换。

英文名 Jupen 读作 *JOO-pen*，Ju 是朱，pen 是批注的笔。

## 能做什么

在任何软件里选中中文，按 **Alt E**。

| | |
| --- | --- |
| **猜的词标出来** | 红线是 AI 的判断，上面写着它怎么理解。按 `1`、`2`、`3` 换。 |
| **跟 agent 说得清** | 在终端、Cursor、Claude Code、Codex 和 ChatGPT 里，就当写给 agent：限制还是限制，问句还是问句，文件名、日志和要显示的中文一个字不动，你没说的一句不加。约 1.5 秒写好。 |
| **拿不准就问** | “把服务器重启了”，是你重启过了，还是请对方重启？先照更可能的写好，再问一句。 |
| **告诉你对方会读到什么** | 另一个模型只看英文，用中文说出对方的理解。和你的意思对不上，就画出走样的那一处，按一下改回来。 |
| **知道说给谁** | 写到王总，或者正开着和王总的聊天，就当写给王总；在 GitHub 上，就当写给开源社区，还能像不少项目要求的那样附上中文原文。按 `Tab` 换人，每个人各记一份口气。 |
| **能说** | 按住 **Alt E** 说中文。写好后再按住说“软一点”，当场就改。 |
| **读懂对方** | 选中英文，中文贴在旁边，话里有话的地方标红。接着用中文回。 |
| **边打边译** | 默认关着，在托盘菜单里逐个软件打开。停一下，这一段的英文就出来。按 `Tab` 换上，不要就接着打字。 |
| **记住你的说法** | 说一次“以后灰度发布都译成 staged rollout”就记住，存在你能直接改的文本文件里。 |

按 `Enter` 替换原文。朱批从不替你点发送。

## 安装

**Windows 11，x64。** 下载 [`Jupen-Setup.exe`](https://github.com/yuehong136/jupen/releases/latest/download/Jupen-Setup.exe)，双击打开，不用管理员权限。接着贴上密钥，或者用 ChatGPT 登录。

安装包还没有代码签名，Windows 会提醒你。先拿它和[发布页](https://github.com/yuehong136/jupen/releases/latest)上的 `SHA256SUMS` 对一下。

**macOS 15 以上，Apple 芯片；Linux，x86_64**（Ubuntu 24.04、Debian 13 或更新，X11 或 GNOME 48 以上的 Wayland）。这两个还是预览版：

```sh
curl -fsSL https://raw.githubusercontent.com/yuehong136/jupen/main/install.sh | sh
```

只装给当前用户，下载后会和 `SHA256SUMS` 核对。Mac 上装好后，要在系统设置里允许朱批一次，旁边会有一张纸条告诉你点哪里。装之前先看[各系统做到哪了](#现在做到哪了)。

### 或者让 agent 帮你装

把这句话贴给 Claude Code、Codex、Cursor，或者你在用的那个：

```text
读一下 https://raw.githubusercontent.com/yuehong136/jupen/main/docs/agent-setup.md ，照着在这台电脑上装好 Jupen。安装任何东西之前先问我。
```

## 给你的 agent 用

agent 会写英文，但它不知道你们团队把“埋点”叫 event tracking，也不知道你平时怎么跟王总说话。朱批知道，而且有命令行：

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

- `jupen write`：中文变英文，连同猜了什么、要问什么一起给出来。
- `jupen read`：把对方的话讲成中文，指出话里有话的地方。
- `jupen habits`：列出你的固定译法、说法和认识的人。不联网，不花钱。

装上技能，agent 就知道什么时候该用：

```sh
npx skills add yuehong136/jupen
```

## 在哪个系统，就像哪个系统

白纸、墨字、红批，三个系统都一样，其余随系统走。

- **Windows 11**：纸条直接盖在你写的那一行上。设置窗口用云母，任务栏右键能“写一句”。
- **GNOME**：Wayland 桌面不让软件自己定位置，所以做成居中的一张纸，原文在上、英文在下，按钮在标题栏里。
- **macOS**：纸条下面的操作栏在 macOS 26 上是 Liquid Glass，“服务”菜单里也有朱批。

界面有中文和英文，跟着系统走。Windows 上的纸条由处理器画，在托盘里待命只占约 12 MB 内存，不占显卡，约 30 毫秒就弹出来。

## 模型自己选

默认用 OpenAI。也能换成 DeepSeek、通义千问、Kimi、智谱、豆包、OpenRouter、本机的 Ollama，或者任何兼容 OpenAI 的地址。回读和精修只有 OpenAI 能用。听写不靠它也行：Mac 上用系统自带的，Windows 和 Linux 上可以下载一个模型，在这台电脑上听。写作的提示词可以在设置里改。

## 哪些内容会离开你的电脑

你选中或说出的话，从你的电脑直接发给你选的那家服务。朱批没有服务器，没有账号，不做统计。看周围的对话、学你改过的词，这两样都默认关闭，要你在设置里打开。密钥存在 Windows 凭据管理器、macOS 钥匙串或 Linux 的密钥环里。详见 [PRIVACY.md](PRIVACY.md)。

## 写得怎么样

拿没用来调过提示词的 120 条新消息，和同一个模型加一句普通的“翻译这段话”比：

- **58 胜 32 平 30 负**，不算平局是 66%。优势主要在邮件、GitHub 和社交媒体，聊天基本打平。
- **真有歧义的地方约七成能标出来**，没有歧义的句子约一成会被多标。
- **0.7 秒开始出英文**，约 2.5 秒定稿。

评审是两组 Claude，不是双语的真人，只能看个方向。数据、脚本和试过没用的做法都在 [evals/](evals/README.md)。

## 现在做到哪了

0.1.4，刚起步。

| | |
| --- | --- |
| **Windows** | 每天在用。写回测过 Chrome、Edge、记事本、Cursor、Windows Terminal、传统控制台和 mintty，微信、飞书和 WPS 还没测。 |
| **Linux** | 预览版。只在虚拟桌面里测过，还没上过真机：X11 上测了 Chrome、GTK 和 Qt 程序、LXTerminal 和 xterm，Wayland 上测了 GNOME 50。在 Wayland 上第一次用，GNOME 会问你两次：一次是快捷键，一次是粘贴。边打边译只在 X11 上能用。KDE 和别的 Wayland 桌面没测过。 |
| **macOS** | 预览版。用脚本在 GitHub 的 Mac（macOS 15 和 26）上跑过，能打开，能用系统拼音往纸条里打字，也能改写“文本编辑”里的一句话。有人在 macOS 27.3 上用着，但我们自己没有这样的 Mac 可测。别的软件和第三方输入法，我们也还没测过。你要是试了，[告诉我们结果](https://github.com/yuehong136/jupen/issues/new/choose)。 |

确认不了写没写进去时，它会直说，并把英文留在剪贴板上。

## 参与

先看 [CONTRIBUTING.md](CONTRIBUTING.md)，agent 请看 [AGENTS.md](AGENTS.md)。最有用的反馈是一句它译错的中文，[发个 issue](https://github.com/yuehong136/jupen/issues/new/choose) 就行。

界面用 [Rune](https://github.com/anomalyco/rune) 写成。感谢 [Handy](https://github.com/cjpais/Handy) 和 [Hex](https://github.com/anomalyco/hex)，怎么把字可靠地写回别的软件，从它们那里学到很多。

[Apache-2.0](LICENSE) · [第三方许可](THIRD_PARTY_NOTICES.md)
