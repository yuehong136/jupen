#!/usr/bin/python3
"""在虚拟屏幕里打开真的窗口，走一遍 Linux 上的读字、写回和整套流程，每步截图。

只给 .github/workflows/linux.yml 用：它会占用键盘和剪贴板，别在自己的桌面上跑。
用法：xvfb-run dbus-run-session /usr/bin/python3 look-linux.py <jupen> <platform 的 try 示例> <放截图的文件夹> [只走哪几段…]
"""

import json
import os
import subprocess as sp
import sys
import time

LINES = "第一行别动\n老板，这个需求今天先这样\n第三行也别动"
PICKED = "这个需求今天先这样"
A = LINES.index(PICKED)
B = A + len(PICKED)
MINE = "用户原来复制的"


def window(kind):
    """一个 GTK 输入框，听标准输入的命令。`chat` 像聊天窗口：对话在上，中间藏着一个密码框。"""
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import GLib, Gtk

    top = Gtk.Window(title="look")
    top.set_default_size(700, 300)
    top.move(200, 150)
    if kind in ("entry", "password"):
        field = Gtk.Entry()
        if kind == "password":
            field.set_visibility(False)
            field.set_input_purpose(Gtk.InputPurpose.PASSWORD)
        top.add(field)
    else:
        field = Gtk.TextView()
        field.set_wrap_mode(Gtk.WrapMode.CHAR)
        field.set_editable(kind != "readonly")
        box = Gtk.VBox()
        top.add(box)
        if kind == "chat":
            hidden = Gtk.Label(label="藏起来的一行")
            hidden.set_no_show_all(True)
            secret = Gtk.Entry()
            secret.set_visibility(False)
            secret.set_text("hunter2")
            for one in (Gtk.Label(label="Tom 10:32"), Gtk.Label(label="Did the three signed contracts go out?"), hidden, secret):
                box.pack_start(one, False, False, 4)
        box.pack_start(field, True, True, 0)

    def say(what):
        print(json.dumps(what, ensure_ascii=False), flush=True)

    def told(_source, _condition):
        line = sys.stdin.readline()
        if not line:
            Gtk.main_quit()
            return False
        ask = json.loads(line)
        plain = isinstance(field, Gtk.Entry)
        text = None if plain else field.get_buffer()
        if "set" in ask:
            end = len(ask["set"])
            start, stop = ask.get("select", [end, end])
            if plain:
                field.set_text(ask["set"])
                field.select_region(start, stop)
            else:
                text.set_text(ask["set"])
                text.select_range(text.get_iter_at_offset(stop), text.get_iter_at_offset(start))
            say("ok")
        else:
            say(field.get_text() if plain else text.get_text(*text.get_bounds(), True))
        return True

    GLib.io_add_watch(sys.stdin.fileno(), GLib.IO_IN, told)
    top.connect("destroy", Gtk.main_quit)
    top.show_all()
    field.grab_focus()
    GLib.timeout_add(600, lambda: say("ready") and False)
    Gtk.main()


def shoot(path):
    import gi

    gi.require_version("Gdk", "3.0")
    from gi.repository import Gdk

    Gdk.init([])
    root = Gdk.get_default_root_window()
    Gdk.pixbuf_get_from_window(root, 0, 0, root.get_width(), root.get_height()).savev(path, "png", [], [])


if sys.argv[1] == "--window":
    sys.exit(window(sys.argv[2]))
if sys.argv[1] == "--shoot":
    sys.exit(shoot(sys.argv[2]))
if not os.environ.get("CI"):
    sys.exit("只在用完就扔的机器上跑")

JUPEN, TRY, OUT = (os.path.abspath(one) for one in sys.argv[1:4])
os.makedirs(OUT, exist_ok=True)
os.environ["RUNE_CREDENTIALS"] = "memory"
failed = []


def check(name, good, more=""):
    print("对：" + name if good else f"不对：{name}\n{more}", flush=True)
    if not good:
        failed.append(name)


class Window:
    def __init__(self, kind):
        self.it = sp.Popen([sys.executable, __file__, "--window", kind], stdin=sp.PIPE, stdout=sp.PIPE, text=True)
        self.it.stdout.readline()

    def ask(self, **what):
        self.it.stdin.write(json.dumps(what) + "\n")
        self.it.stdin.flush()
        return json.loads(self.it.stdout.readline())

    def set(self, text, *select):
        self.ask(set=text, **({"select": select} if select else {}))
        time.sleep(0.4)

    def text(self):
        return self.ask(get=1)

    def close(self):
        self.it.kill()
        self.it.wait()


class Jupen:
    """开着演示译文的朱批。它说过的话都在日志里。"""

    def __init__(self, name, *more, ready="准备好了", env=None):
        self.path = f"{OUT}/{name}.log"
        self.it = sp.Popen([JUPEN, "--demo", *more], stdout=open(self.path, "w"), stderr=sp.STDOUT, env={**os.environ, **(env or {})})
        check(f"{name}：启动了", self.heard(ready, limit=30), self.said())

    def said(self):
        return open(self.path, encoding="utf-8", errors="replace").read()

    def heard(self, what, times=1, limit=15):
        began = time.time()
        while self.said().count(what) < times and time.time() - began < limit and self.it.poll() is None:
            time.sleep(0.05)
        return self.said().count(what) >= times

    def line(self, start):
        return next((line for line in self.said().splitlines() if line.startswith(start)), "")

    def close(self):
        self.it.terminate()
        self.it.wait()


def run(*what, wait="0.6"):
    done = sp.run([TRY, *what, wait], capture_output=True, text=True, timeout=30)
    return done.stdout + done.stderr


def copy(data, kind="UTF8_STRING"):
    sp.run(["xclip", "-selection", "clipboard", "-t", kind], input=data, stdout=sp.DEVNULL, stderr=sp.DEVNULL)


def copied(kind="UTF8_STRING"):
    return sp.run(["xclip", "-selection", "clipboard", "-o", "-t", kind], capture_output=True, timeout=10).stdout


def write(english, then):
    """写回去，趁它还没退出时看结果：Linux 上谁复制的，谁就得一直在。"""
    it = sp.Popen([TRY, "write", english, "0.6", "2"], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
    time.sleep(1.8)
    seen = then()
    return seen, it.communicate(timeout=30)[0]


def keys(*what):
    sp.run(["xdotool", "key", "--clearmodifiers", *what])


def shot(name):
    sp.run([sys.executable, __file__, "--shoot", f"{OUT}/{name}.png"])


def fields():
    """各种输入框：读得出、写得回，剪贴板放得回去；不该读的不读，不该写的不写。"""
    app = Window("text")
    copy(MINE.encode())
    app.set(LINES, A, B)
    out = run("read")
    check("读出选中的字", PICKED in out and "第三行" not in out, out)
    check("读的时候没动剪贴板", copied().decode() == MINE)
    (now, left), out = write("Let us leave it here for today.", lambda: (app.text(), copied()))
    check("写回去只换选中的字", now == LINES.replace(PICKED, "Let us leave it here for today."), now + out)
    check("剪贴板放回去了", left.decode() == MINE, repr(left))

    faces = "😀前面有表情，然后才是要改的这一句。\n下一行"
    start, stop = faces.index("然后"), faces.index("。")
    app.set(faces, start, stop)
    now, out = write("then this one", app.text)
    check("表情后面的字也换得准", now == faces[:start] + "then this one" + faces[stop:], now + out)
    picture = bytes(range(256)) * 400
    copy(picture, "image/png")
    app.set(LINES, A, B)
    left, out = write("x", lambda: copied("image/png"))
    check("复制着的图片放回去了", left == picture, f"{len(left)} {out}")
    app.close()

    app = Window("entry")
    app.set("这句话写在单行框里", 0, 9)
    now, out = write("One line.", app.text)
    check("单行框写得回去", now == "One line.", now + out)
    app.close()
    app = Window("password")
    app.set("secret123", 0, 9)
    out = run("read")
    check("密码框不读", "secret123" not in out and "password: true" in out, out)
    app.close()
    app = Window("readonly")
    app.set("只能看的字", 0, 5)
    now, out = write("No.", app.text)
    check("不能编辑的不写", now == "只能看的字", now + out)
    app.close()


def slip():
    """整套流程：选中、出纸条、写回、收起、换说法、空白纸条。"""
    it = Jupen("整套流程")
    app = Window("text")
    copy(MINE.encode())

    def summon(times):
        keys("alt+e")
        check(f"第 {times} 次按 Alt E，纸条出来了", it.heard("\n露面 ", times), it.said()[-1500:])
        time.sleep(4.5)

    def replaced(now):
        return now.startswith("第一行别动\n老板，") and now.endswith("\n第三行也别动") and PICKED not in now and "manager" in now

    app.set(LINES, A, B)
    summon(1)
    shot("1-朱批")
    keys("Return")
    time.sleep(1.5)
    first = app.text()
    check("按 Enter 写回去了", replaced(first), first + it.said()[-1500:])
    check("剪贴板放回去了", copied().decode() == MINE)
    app.set(LINES, A, B)
    summon(2)
    keys("Escape")
    time.sleep(0.6)
    check("按 Esc 就收起，原文不动", app.text() == LINES, app.text())
    summon(3)
    keys("1")
    time.sleep(0.5)
    shot("2-换了说法")
    keys("Return")
    time.sleep(1.5)
    check("按 1 换个说法再写回去", app.text() != first and app.text() != LINES, app.text() + it.said()[-1500:])
    app.set(LINES)
    summon(4)
    sp.run(["xdotool", "type", "--delay", "40", "jintian xian zheyang"])
    time.sleep(0.8)
    shot("3-空白纸条")
    check("打的字进了空白纸条，没漏出去", app.text() == LINES, app.text())
    keys("Return")
    time.sleep(5)
    keys("Return")
    time.sleep(1.5)
    check("从空白纸条写到光标处", app.text().startswith(LINES) and len(app.text()) > len(LINES) + 10, app.text())
    app.set(LINES)
    keys("Return")
    time.sleep(0.5)
    check("收起以后，Enter 还给原来的软件", app.text() == LINES + "\n", repr(app.text()))
    app.close()
    it.close()


def blank(rounds=12):
    """空白纸条要自己拿到键盘。拿不到是偶发的，所以连着开很多次，每次都核对打的字进了纸条。"""
    it = Jupen("空白纸条")
    app = Window("text")
    wrong = []

    def who():
        ask = lambda *what: sp.run(["xdotool", *what], capture_output=True, text=True).stdout.strip()
        return f"键盘在 {ask('getwindowfocus', '-f')}，当前窗口 {ask('getactivewindow')}"

    for times in range(1, rounds + 1):
        app.set(LINES)
        keys("alt+e")
        if not it.heard("\n露面 ", times - sum("没出来" in one for one in wrong), limit=5):
            wrong.append(f"第 {times} 次没出来，{who()}")
            keys("Escape")
            time.sleep(1.5)
            continue
        time.sleep(0.4)
        before = who()
        typed = "abc" + "abcdefghijkl"[times % 12]
        sp.run(["xdotool", "type", "--delay", "30", typed])
        time.sleep(1.2)
        keys("Return")
        if not it.heard(f"原文：{typed}\n", limit=3):
            wrong.append(f"第 {times} 次打的字没进纸条，{before}；后来{who()}")
        if not app.text().startswith(LINES) or typed in app.text():
            wrong.append(f"第 {times} 次漏进了原来的窗口：{app.text()[len(LINES):]!r}")
        keys("Escape")
        time.sleep(0.7)
    check(f"连开 {rounds} 次空白纸条，字都进了纸条，{len(wrong)} 处不对", not wrong, "\n".join(wrong) + "\n" + it.said())
    app.close()
    it.close()


PROFILE = """[Groups/0]
Name=Default
Default Layout=us
DefaultIM=pinyin

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=pinyin
Layout=

[GroupOrder]
0=Default
"""


def chinese():
    """用真的拼音输入法往空白纸条里打中文，原来的窗口停在英文和中文各来一次。"""
    home = os.path.expanduser("~/.config/fcitx5")
    os.makedirs(home, exist_ok=True)
    with open(f"{home}/profile", "w") as profile:
        profile.write(PROFILE)
    os.environ.update(XMODIFIERS="@im=fcitx", GTK_IM_MODULE="fcitx", LC_CTYPE="zh_CN.UTF-8")
    ime = sp.Popen(["fcitx5", "--disable=wayland,notifications"], stdout=open(f"{OUT}/fcitx5.log", "w"), stderr=sp.STDOUT)
    time.sleep(3)
    # 1 是英文，2 是中文。
    state = lambda: sp.run(["fcitx5-remote"], capture_output=True, text=True).stdout.strip()
    app = Window("text")

    def types():
        app.set("")
        sp.run(["xdotool", "type", "--delay", "60", "nihao"])
        time.sleep(0.5)
        keys("space")
        time.sleep(0.4)
        return app.text()

    before = types()
    keys("ctrl+space")
    time.sleep(0.3)
    check("输入法装好了，GTK 的输入框里打得出中文", types() == "你好", f"先是 {before!r}，切换以后 {app.text()!r}，状态 {state()}")
    for start in ("中文", "英文"):
        # 不许留着色器：每次的第一张都像刚开机那样慢，才量得出等得够不够久。
        it, shown = Jupen("中文输入法", env={"MESA_SHADER_CACHE_DISABLE": "true"}), 0
        if start == "英文":
            keys("ctrl+space")
            time.sleep(0.3)
        outside = types()
        for times in (1, 2):
            app.set("")
            shown += 1
            # 上次收起以后还是这样，纸条才算没动过它。
            mine = state()
            keys("alt+e")
            it.heard("\n露面 ", shown)
            time.sleep(0.6)
            inside = state()
            asked = it.said().count("原文：")
            sp.run(["xdotool", "type", "--delay", "60", "nihao"])
            time.sleep(0.8)
            shot(f"输入法停在{start}-{times}")
            keys("space")
            time.sleep(0.5)
            keys("Return")
            it.heard("原文：", asked + 1, limit=4)
            got = it.said().split("原文：")[-1].splitlines()[0] if it.said().count("原文：") > asked else "（什么也没有）"
            time.sleep(0.5)
            keys("Escape")
            time.sleep(0.8)
            check(f"原来停在{start}，第 {times} 次打开纸条就能打中文", got == "你好", f"打出来的是 {got!r}，原来的状态 {mine}，纸条里的状态 {inside}")
            left = app.text()
            check("字没漏到原来的窗口", left == "", repr(left))
        check(f"收起以后，原来的窗口还是{start}", types() == outside, f"原来打出 {outside!r}，现在 {app.text()!r}")
        it.close()
    app.close()
    ime.kill()


def around():
    """打开“看对话”和“学改动”：只看看得见的，点了头才记住。"""
    app = Window("chat")
    app.set("昨天就寄出去了", 0, 7)
    out = run("around")
    check("读到了看得见的对话", "three signed contracts" in out, out)
    check("密码和藏起来的没读", "hunter2" not in out and "藏起来" not in out, out)
    it = Jupen("看和学", "--looks", "--learns")
    app.set(LINES, A, B)
    keys("alt+e")
    it.heard("\n露面 ")
    time.sleep(4.5)
    shot("4-看过对话")
    keys("Return")
    time.sleep(2)
    now = app.text()
    looked = it.line("看到：")
    check("写之前看过对话", "three signed contracts" in looked and "hunter2" not in looked, it.said()[-1500:])
    check("写回去了", "my manager first." in now, now)
    app.set(now.replace("my manager", "my boss"))
    keys("Left")
    time.sleep(1)
    app.set("")
    keys("Left")
    it.heard("改成了：", limit=5)
    check("看出改了什么", it.line("改成了：").endswith("my boss first."), it.said()[-1500:])
    # 连“老板”一起选进去，才有词可记。
    app.set(LINES, A - 3, B)
    keys("alt+e")
    it.heard("\n露面 ", 2)
    time.sleep(4.5)
    shot("5-问要不要记住")
    check("没点头就不记", "记住：" not in it.said())
    keys("0")
    check("按 0 才记住", it.heard("记住：老板 → boss", limit=4), it.said()[-1500:])
    keys("Escape")
    app.close()
    it.close()


def guard():
    """agent 要发字：弹出来不抢键盘，点得动，三种选择各回各的话。"""
    app = Window("text")
    app.set(LINES)
    focus = lambda: sp.run(["xdotool", "getwindowfocus"], capture_output=True, text=True).stdout.strip()
    asked = {"tool_name": "Bash", "cwd": "/", "tool_input": {"command": "gh pr create --title 'Speed up the first draft' --body 'I will finish Linux by Friday, promise.'"}}

    def choose(name, act):
        keys("shift")
        before = focus()
        it = sp.Popen([JUPEN, "guard", "--demo"], stdin=sp.PIPE, stdout=sp.PIPE, stderr=open(f"{OUT}/过目-{name}.log", "w"), text=True)
        it.stdin.write(json.dumps({**asked, "tool_use_id": name}))
        it.stdin.close()
        time.sleep(6)
        shot(f"过目-{name}")
        check(f"过目-{name}：弹出来没抢键盘", focus() == before, f"{before} → {focus()}")
        act()
        try:
            it.wait(8)
        except sp.TimeoutExpired:
            it.kill()
            check(f"过目-{name}：选完就收起", False)
        return it.stdout.read()

    # 纸贴着右下角，按钮在墨条上。
    def click(right, up):
        run_ = lambda *what: sp.run(["xdotool", *what])
        run_("mousemove", str(1600 - right), str(1000 - up))
        time.sleep(0.3)
        run_("click", "1")
        time.sleep(0.3)

    def wish():
        click(400, 54)
        sp.run(["xdotool", "type", "--delay", "40", "drop Friday"])
        time.sleep(0.5)
        shot("过目-打了一句")
        keys("Return")

    out = choose("发", lambda: click(76, 54))
    check("点“发”就放行，什么也不说", out == "", out)
    out = choose("不发", lambda: click(114, 54))
    check("点“不发”就拦下", '"deny"' in out and "does not want it posted" in out, out)
    out = choose("要改", wish)
    check("打一句就让它改，原话带到", '"deny"' in out and "drop Friday" in out, out)
    check("字没漏进原来的窗口", app.text() == LINES + "\n" or app.text() == LINES, repr(app.text()))
    app.close()


def unseen():
    """没有显卡驱动，纸条画不出来：不能悄悄把按键拿走。"""
    none = {"VK_DRIVER_FILES": "/none", "VK_ICD_FILENAMES": "/none", "__EGL_VENDOR_LIBRARY_FILENAMES": "/none"}
    it = Jupen("没有显卡", ready="Bound", env=none)
    app = Window("text")
    app.set(LINES, A, B)
    keys("alt+e")
    check("说了纸条画不出来", it.heard("纸条画不出来", limit=8), it.said()[-1500:])
    app.set(LINES)
    keys("Return")
    time.sleep(0.5)
    check("Enter 还是归原来的软件", app.text() == LINES + "\n", repr(app.text()))
    app.close()
    it.close()


manager = sp.Popen(["openbox"], stderr=sp.DEVNULL)
time.sleep(1)
for part in (fields, slip, blank, chinese, around, guard, unseen):
    if part.__name__ in (sys.argv[4:] or [part.__name__]):
        part()
manager.kill()
print(f"没过的：{'、'.join(failed)}" if failed else "全过")
sys.exit(bool(failed))
