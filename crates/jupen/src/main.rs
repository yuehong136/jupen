//! 朱批：选中中文，按 Alt E，英文盖在原文上，按 Enter 写回去。

#[macro_use]
mod words;
#[macro_use]
mod journal;
#[cfg(windows)]
mod jumplist;

#[cfg(target_os = "macos")]
mod allowed;
mod brand;
mod cli;
mod combo;
mod desk;
mod ear;
mod edits;
#[cfg(windows)]
mod former;
mod frame;
mod guide;
mod habits;
mod hotkeys;
#[cfg(windows)]
mod install;
#[cfg(not(windows))]
#[path = "install/other.rs"]
mod install;
#[cfg(windows)]
mod leave;
mod live;
mod logo;
mod outgoing;
mod pasted;
#[cfg(windows)]
mod path;
mod pen;
mod reader;
mod recent;
mod samples;
mod service;
mod settings;
mod setup;
mod sight;
mod signin;
mod slip;
mod status;
#[cfg(windows)]
mod taskbar;
mod tray;
mod update;
mod vault;
mod venue;
mod view;
mod wording;

fn main() -> std::process::ExitCode {
    words::follow_system();
    install::run_if_asked();
    cli::run_if_asked().unwrap_or_else(|| {
        #[cfg(windows)]
        hide_own_console();
        app();
        std::process::ExitCode::SUCCESS
    })
}

/// 24H2 以前的 Windows 11 不认清单里那句，从桌面打开时会给一个黑窗口。只有自己在用它，就收掉；从终端打开的不动。
#[cfg(windows)]
fn hide_own_console() {
    use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    // SAFETY: 数组的长度由切片带着，两个调用都没有别的要求。
    unsafe {
        if GetConsoleProcessList(&mut [0; 2]) == 1 {
            let _ = FreeConsole();
        }
    }
}

fn app() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;
    use std::time::Instant;

    use rune::{
        AnyWindowSpec, AppSpec, KeyPolicy, OverlayInput, OverlayLevel, OverlayOptions, OverlaySpec, RunOptions, Titlebar, WindowBackdrop,
        WindowOptions, WindowSpec, login_item,
    };

    use desk::{Desk, Event};
    use habits::Habits;
    use hotkeys::{Heard, Hotkeys};
    use live::Watcher;
    use pen::Pen;
    use settings::{Change, Settings};
    use setup::Setup;
    use slip::Slip;
    use tray::Pick;
    use update::News;
    use update::keys::Keys;
    use wording::Wording;

    let began = Instant::now();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // 换上新版之前，先让它报个版本号，报得出来才换。
    if args == ["--version"] {
        println!("{}", brand::VERSION);
        return;
    }
    // 发版脚本要知道编译的时刻，写进更新清单。
    if args == ["--build"] {
        println!("{}", brand::BUILD);
        return;
    }
    // 旧版要退下了，来把密钥接过去。
    if args == [update::keys::TAKE_OVER] {
        journal::start();
        std::process::exit(if Keys::received().keep() { 0 } else { 1 });
    }
    // 旧版退到一边看着：新版起不来就把自己换回去。
    if let [stand_by, pid, me] = args.as_slice()
        && stand_by == update::STAND_BY
    {
        journal::start();
        return update::stand_by(pid, me.as_ref());
    }
    // 试验版能装作起不来，好测换回旧版。
    if brand::TRIAL && std::env::var("JUPEN_CRASH").is_ok_and(|build| build == brand::BUILD.to_string()) {
        std::process::exit(9);
    }
    // 自动测试点不了选文件夹的窗口，直接告诉它搬去哪。只有试验版认。
    #[cfg(windows)]
    if let [move_to, folder] = args.as_slice()
        && brand::TRIAL
        && move_to == "--move-to"
    {
        std::process::exit(match install::move_to(folder.as_ref()) {
            Ok(()) => 0,
            Err(why) => {
                log!("没搬成：{why}");
                1
            }
        });
    }
    // 接上一个朱批的班：刚装好、刚换上新版，或刚搬了地方。
    let (mut handed_over, mut open, mut fell_back) = (false, false, false);
    // 旧版那时暂停着；是趁用户不在换的。
    let (mut paused, mut unseen, mut went_back) = (false, false, false);
    #[cfg(windows)]
    let mut moved_from = None;
    if let [after, pid, rest @ ..] = args.as_slice()
        && after == "--after"
    {
        install::wait_for(pid);
        let said = |what: &str| rest.iter().any(|arg| arg == what);
        (handed_over, open, fell_back) = (true, said("--open"), said(update::ROLLED_BACK));
        (paused, unseen, went_back) = (said(update::PAUSED), said(update::UNSEEN), said(update::WENT_BACK));
        #[cfg(windows)]
        {
            moved_from = rest.iter().skip_while(|arg| *arg != "--from").nth(1).map(std::path::PathBuf::from);
        }
        args.clear();
    }
    #[cfg(all(target_os = "macos", debug_assertions))]
    if let [hear, file] = args.as_slice()
        && hear == "--hear"
    {
        return hear_a_file(file);
    }
    // 任务栏和应用图标的右键列表。已经开着的话，参数会交给开着的那个，见 `on_open_args`。
    let mut write = false;
    if let [only] = args.as_slice()
        && [WRITE, SETTINGS].contains(&only.as_str())
    {
        (write, open) = (only == WRITE, only == SETTINGS);
        args.clear();
    }
    // 两种自动测试，都不碰用户存的设置和密钥。
    // `--demo`：固定译文，不联网。`--key-from-env`：用环境变量 OPENAI_API_KEY 真的译，不保存它。
    let test_pen = match args.first().map(String::as_str) {
        Some("--demo") => Some(Pen::Demo),
        Some("--key-from-env") => std::env::var("OPENAI_API_KEY").ok().map(|key| Pen::new(key, service::OPENAI)),
        _ => None,
    };
    // 其余参数都是截图用的：不开窗口，不占快捷键，也不放托盘图标。
    let still = test_pen.is_none() && !args.is_empty();
    let live = test_pen.is_none() && !still;
    // `--demo --tray`：连托盘和开机启动一起测，用另一套名字，和正在用的互不相干。
    let tray = live || args.get(1).is_some_and(|arg| arg == "--tray");
    // `--demo --settings`：一启动就打开设置，看窗口和任务栏。
    open |= test_pen.is_some() && args.get(1).is_some_and(|arg| arg == SETTINGS);
    let (id, name) = if live { (brand::ID, brand::NAME) } else { ("app.jupen.test", "Jupen 测试") };
    let demo = still || matches!(test_pen, Some(Pen::Demo));
    // 已经开着一个，就把那边的设置窗口叫出来，这边直接结束。
    if live && !rune::single_instance(brand::ID) {
        // 不是起不来，是上一个还没退出。
        update::landed();
        return;
    }
    if live {
        journal::start();
    }
    // 上次备好的新版还没换的话，现在换上，由它接着启动。
    if live && update::settle(handed_over) {
        return;
    }

    #[cfg(windows)]
    if live && install::home().is_some() {
        former::take_over(brand::ID);
    }
    let (mut setup, mut wrong) = if live { Setup::load() } else { (Setup::default(), None) };
    // 自动测试看对话、学改动：`--demo --looks`、`--demo --learns`。
    if test_pen.is_some() {
        let asked = |name: &str| args.iter().any(|arg| arg == name);
        (setup.looks, setup.learns) = (asked("--looks"), asked("--learns"));
    }
    setup::set_now(setup);
    if live {
        wording::set_now(Wording::load());
    }
    let mut habits = Habits::load(live);
    // 自动测试边打边译：`--demo --live 程序名`，只在那个程序里管用。
    if test_pen.is_some()
        && let Some(app) = args.iter().skip_while(|arg| *arg != "--live").nth(1)
    {
        let _ = habits.set_live(&(app.clone(), app.clone()), true);
    }
    let service = setup.service;
    let mut kept = || {
        let found = vault::look(service).unwrap_or_else(|e| {
            log!("密钥没读出来：{e}");
            wrong = Some(t!("key.locked", vault = brand::vault()));
            None
        });
        // 本机的服务多半不用密钥。
        found.or_else(|| service.is_local().then(String::new))
    };
    let pen = if live { kept().map(|key| Pen::new(key, service)) } else { test_pen }.map(Arc::new);
    // 从没存过设置，就是第一次打开。
    let new = live && pen.is_none() && wrong.is_none() && !Setup::exists();

    // 窗口和任务栏上的图标，用程序文件里自带的那个（`build.rs` 放进去的，编号是 1）。不说的话，Windows 就画它的默认图标。
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    // Linux 的任务栏凭这个名字找到菜单里的那一项，图标也从那里来。
    #[cfg(target_os = "linux")]
    rune::set_app_id(brand::ID);
    // Mac 上还不到时候，见 `platform::prepare`。
    if !still && cfg!(not(target_os = "macos")) {
        platform::prepare();
    }
    rune::run_windows_with(RunOptions { accessory: true }, move |_| -> Vec<AnyWindowSpec> {
        let (events, inbox) = mpsc::channel();

        let changes = events.clone();
        // 存盘在窗口建好以前就接上了，没存成时再找它说。
        let window_later: Arc<std::sync::OnceLock<rune::AppHandle<Settings>>> = Arc::default();
        let known = window_later.clone();
        let mut state = Settings::new(setup, move |change| {
            // 存盘和删密钥都要等系统，不占着界面。
            match change {
                Change::Setup(setup) if live => {
                    let window = window_later.clone();
                    thread::spawn(move || {
                        if let Err(e) = setup.save() {
                            log!("设置没存下来：{e}");
                            tell_window(&window, t!("settings.unsaved"));
                        }
                    });
                }
                Change::Wording(ref wording) => {
                    wording::set_now(wording.clone());
                    if live {
                        let wording = wording.clone();
                        let window = window_later.clone();
                        thread::spawn(move || {
                            if let Err(e) = wording.save() {
                                log!("提示词没存下来：{e}");
                                tell_window(&window, t!("settings.unsaved"));
                            }
                        });
                    }
                }
                Change::DropKey(service) if live => {
                    let window = window_later.clone();
                    thread::spawn(move || {
                        if let Err(e) = vault::forget(service) {
                            log!("密钥没删掉：{e}");
                            tell_window(&window, t!("key.not_removed", vault = brand::vault()));
                        }
                    });
                }
                _ => {}
            }
            let _ = changes.send(Event::Change(change));
        });
        state.found(pen.clone());
        state.wording = wording::now();
        state.terms = habits.terms().to_vec();
        state.manners = habits.kept_manners();
        state.people = habits.people();
        state.samples = habits.samples().to_vec();
        state.terms_file = habits.terms_file();
        state.id = id;
        let kept = state.kept.clone();
        state.arrived = if live { update::arrived() } else { None };
        let news = state.arrived.as_ref().filter(|_| unseen).and_then(|arrived| {
            let note = arrived.notes.first()?;
            Some(t!("update.told", version = arrived.name, note = note))
        });
        if went_back {
            state.notice = Some(t!("update.went_back").into());
        }
        let mut app = AppSpec {
            scenes: WINDOW_SCENES,
            on_key: Some(settings::key),
            ..AppSpec::without_init(brand::name(), settings::SIZE, settings::view)
        }
        .with_state(state)
        // 透明是为了让云母透上来。没有云母的系统上，窗口自己铺满底色。
        .window_options(WindowOptions::default().min_size(settings::LEAST).transparent(cfg!(windows)))
        .window_backdrop(WindowBackdrop::Mica)
        .titlebar(Titlebar::new(settings::TITLEBAR))
        .centered()
        .keep_running()
        // 纸条开着时要接住 Enter、Esc 和数字键，一收起就放开。
        .allow_unmodified_shortcuts()
        .release_gpu_when_closed();
        let asked = events.clone();
        app = app.on_open_args(move |settings, launch, _| {
            if launch.args.iter().any(|arg| arg == status::WORD) {
                status::answer(settings);
            } else if launch.args.iter().any(|arg| arg == WRITE) {
                let _ = asked.send(Event::Write);
            } else if let Some(me) = &settings.me {
                me.open();
            }
        });
        // Mac 上开着时再点图标，不会另起一个，系统只来说一声。
        if cfg!(target_os = "macos") {
            app = app.on_reopen(|settings, _, _| {
                if let Some(me) = &settings.me {
                    me.open();
                }
                true
            });
        }
        // 苹果的右键“服务”菜单。选中的字还选着，和按快捷键走同一条路。
        let served = events.clone();
        app = app.on_service("improve", move |_, _, _| {
            let _ = served.send(Event::Summon);
        });
        if live && pen.is_none() && !unseen {
            // 没有密钥就带着窗口启动：第一帧用处理器画，不等显卡准备好。一出来就能直接粘贴。
            app.handle().update(move |settings, tx| {
                settings.first = new.then_some(settings::first::Stage::Stroke);
                if !new {
                    tx.focus_when_shown("key", false);
                }
            });
        } else if !open {
            app = app.windowless();
        }
        if !still {
            let me = app.handle();
            app = app.on_ready(move |window| {
                // 只待在菜单栏里的程序，启动时系统不给它焦点，按什么键都没反应。自己要一次。
                if cfg!(target_os = "macos") {
                    window.focus();
                }
                #[cfg(windows)]
                taskbar::show_icon();
                me.update(settings::shown);
            });
        }
        let window = app.handle();
        let me = window.clone();
        let _ = known.set(window.clone());
        window.update(move |settings, _| {
            settings.me = Some(me);
            settings.notice = wrong.or(settings.notice.take());
        });

        let overlay = |name, keys| {
            let spec = OverlaySpec::new(name, (560.0, 320.0), view::view);
            // 纸条整天候着，不为它建显卡设备：待命的内存从一百多兆降到十几兆，弹出一样快。
            #[cfg(windows)]
            let spec = spec.renderer(rune::RendererKind::Cpu);
            // GNOME 上普通窗口等着和屏幕同步时，桌面没别的要画就一直不回话，纸条会停在半路。
            let spec = if platform::keys::only_to_focus() { spec.present_mode(rune::gpu::PresentMode::Mailbox) } else { spec };
            spec.options(OverlayOptions {
                input: OverlayInput::Regions,
                level: OverlayLevel::AboveOverlays,
                keys,
                prewarm: true,
                ..OverlayOptions::default()
            })
            .scenes(SLIP_SCENES)
        };
        let slip = |types| {
            let events = events.clone();
            Slip::new(demo, types, kept.clone(), move |press| {
                let _ = events.send(Event::Heard(Heard::Press(press)));
            })
        };
        let over = app.overlay(overlay("jupen", KeyPolicy::None), slip(false));
        // 两张纸条按顺序准备，后一张好了就是都好了。在这之前按 Alt E 也行，只是要等。
        let first_write = write.then(|| events.clone());
        let ready = move |_| {
            if let Some(events) = &first_write {
                let _ = events.send(Event::Write);
            }
            #[cfg(target_os = "macos")]
            {
                platform::prepare();
                // 要靠系统听写的话，先让它把中文的识别包备好。
                if !service.transcribes() {
                    std::thread::spawn(platform::hear::able);
                }
            }
            // 走查程序在标准输出上等这一句。
            println!("准备好了，启动用了 {} 毫秒", began.elapsed().as_millis());
            log!("准备好了，{} 毫秒", began.elapsed().as_millis());
            update::landed();
        };
        let blank = app.overlay(
            overlay("jupen-blank", KeyPolicy::OnDemand).macos_level(UNDER_CANDIDATES).on_key(view::key).on_created(ready),
            slip(true),
        );
        // Mac 上授权时带路的那张，用到才建。别的系统上只为了截图。
        if still || cfg!(target_os = "macos") {
            let spec = OverlaySpec::new("guide", guide::SIZE, guide::view).options(OverlayOptions {
                input: OverlayInput::None,
                level: OverlayLevel::AboveOverlays,
                keys: KeyPolicy::None,
                ..OverlayOptions::default()
            });
            guide::ready(app.overlay(spec.scenes(GUIDE_SCENES), guide::Guide::new()));
        }
        if still {
            app.overlay(outgoing::sheet::spec().scenes(outgoing::sheet::SCENES), outgoing::sheet::still());
            return vec![
                WindowSpec::from_app("main", app).into(),
                #[cfg(windows)]
                leave::window("leave").into(),
            ];
        }

        let heard = events.clone();
        let keys = Hotkeys::start(&window, setup.hotkey, !live, move |what| {
            let _ = heard.send(Event::Heard(what));
        });
        let acts = events.clone();
        let watcher = Watcher::start(move |act| {
            let _ = acts.send(Event::Live(act));
        });
        let desk = Desk {
            over,
            blank,
            settings: window.clone(),
            pen,
            setup,
            habits,
            keys,
            events: events.clone(),
            paused: false,
            unseen,
            turn: Arc::default(),
            jobs: Arc::default(),
            ahead: None,
            open: None,
            owed: None,
            talk: None,
            again: false,
            watcher,
            nearby: Vec::new(),
            bound: false,
            asked: false,
            last: String::new(),
            written: Default::default(),
            recent: Default::default(),
            grays: Default::default(),
            to_settings: None,
            source: Default::default(),
            watching: Default::default(),
            used: None,
            news,
        };
        desk.warm_up();
        if paused {
            let _ = events.send(Event::Pause);
        }
        thread::spawn(move || desk.run(&inbox));
        window.update(|settings, tx| view::bring_brush(tx, settings));
        if tray {
            let (menu, picks) = (window.clone(), events.clone());
            // 从托盘问的，窗口多半没开着，查完用系统通知说一声。
            let asked = Arc::new(AtomicBool::new(false));
            let ask = asked.clone();
            let tray = tray::start(id, name, move |pick| match pick {
                Pick::Settings => menu.open(),
                Pick::Pause => {
                    let _ = picks.send(Event::Pause);
                }
                Pick::Live => {
                    let _ = picks.send(Event::ToggleLive);
                }
                Pick::Last => {
                    let _ = picks.send(Event::Last);
                }
                Pick::Update => menu.update(|settings, _| settings.switch_over()),
                Pick::Look => {
                    ask.store(true, Ordering::Relaxed);
                    update::look_now();
                }
                Pick::Quit => menu.quit(),
            });
            if let Err(why) = tray {
                log!("托盘图标放不上：{why}");
            }
            #[cfg(target_os = "macos")]
            if live {
                let window = window.clone();
                status::listen(move || window.update(|settings, _| status::answer(settings)));
            }
            if live {
                let (window, told, away) = (window.clone(), Mutex::new(None), events.clone());
                let waiting = AtomicBool::new(false);
                update::watch(move |news| {
                    let answer = |title: String, more: &str| {
                        if asked.swap(false, Ordering::Relaxed) && !install::notify(&title, more) {
                            window.open();
                        }
                    };
                    match &news {
                        News::Ready(release) => {
                            if !waiting.swap(true, Ordering::Relaxed) {
                                let away = away.clone();
                                update::when_away(move || away.send(Event::Away).is_ok());
                            }
                            let title = format!("{} {} {}", brand::name(), release.name(), update::state());
                            let more = format!("{}\n{}", release.notes.first().map_or("", String::as_str), update::hint());
                            // 自己会换上的，不打扰人，托盘里多一行就够。要用户去下载的，每一版说一次。
                            let first = told.lock().is_ok_and(|mut told| told.replace(release.clone()).as_ref() != Some(release));
                            if first {
                                tray::offer(&release.name());
                            }
                            if first && update::by_hand() {
                                asked.store(false, Ordering::Relaxed);
                                install::notify(&title, &more);
                            } else {
                                answer(title, &more);
                            }
                        }
                        News::Latest => answer(t!("main.latest", version = brand::VERSION), ""),
                        News::Failed(why) => answer(t!("main.unknown").into(), why),
                        _ => {}
                    }
                    window.update(move |settings, _| settings.news = news);
                });
            }
            // Wayland 上等密钥和快捷键都好了再问，见 `Desk::ask_for_keys`。第一次打开时走到最后一步再问。
            if live && !new && !unseen && !platform::keys::only_to_focus() {
                let window = window.clone();
                thread::spawn(move || ask_to_be_allowed(&window));
            }
            // 问系统是不是开机启动，可能要等，放到一边去做。
            thread::spawn(move || {
                if live {
                    let opened = window.clone();
                    install::settle_in(move || opened.open());
                    if fell_back {
                        install::notify(t!("update.fell_back"), t!("update.fell_back_more"));
                    }
                    let home = install::home();
                    #[cfg(windows)]
                    if let Err(e) = jumplist::offer(id, &[(t!("tray.write"), WRITE), (t!("tray.settings"), SETTINGS)]) {
                        log!("任务栏的右键列表没放上：{e}");
                    }
                    window.update(move |settings, _| settings.home = home);
                    #[cfg(windows)]
                    if let Some(old) = moved_from {
                        install::settle_from(&old);
                    }
                }
                let login = settings::login(id);
                let at_login = login_item::status_with(&login).is_enabled();
                if at_login {
                    // 程序换过位置的话，让系统下次从这里启动。
                    let _ = login_item::set_enabled_with(true, &login);
                }
                window.update(move |settings, _| settings.at_login = at_login);
            });
        }
        vec![WindowSpec::from_app("main", app).into()]
    });
    platform::leave();
}

/// Mac 和 Wayland 上要用户亲手允许，才能按键。没允许就说清楚去哪里点，点完马上能用。别的系统上直接过。
pub(crate) fn ask_to_be_allowed(window: &rune::AppHandle<settings::Settings>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    if platform::keys::only_to_focus() {
        // 桌面自己会弹窗问，回答之前一直等着。点了“不允许”就不再缠着问。
        if !platform::allowed() {
            window.update(|settings, _| settings.notice = Some(t!("main.left").into()));
            window.open();
        }
        return;
    }

    static WAITING: AtomicBool = AtomicBool::new(false);
    if platform::allowed() {
        #[cfg(target_os = "macos")]
        allowed::note();
        return;
    }
    window.update(|settings, _| settings.missing = Some(t!("main.ask")));
    window.open();
    let waiting = WAITING.swap(true, Ordering::Relaxed);
    #[cfg(target_os = "macos")]
    if !waiting {
        allowed::renew();
    }
    // 系统的弹窗出来一次就够了。27.3 起不弹窗，只是登记一下，点“+”时才找得到我们，所以每次都登记。
    if !waiting || platform::by_app() {
        platform::ask();
    }
    if waiting {
        return;
    }
    while !platform::allowed() {
        // 正给某个软件带路的话，不去抢。
        if guide::leading() || !guide::lead(guide::Ask::first(), platform::allowed) {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    #[cfg(target_os = "macos")]
    allowed::note();
    WAITING.store(false, Ordering::Relaxed);
    window.update(|settings, _| settings.missing = None);
}

/// 打开系统设置里允许朱批读字的那一页。只有 Mac 上会走到这里。
pub(crate) fn open_access_page() {
    let page = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
    if let Err(e) = std::process::Command::new("open").arg(page).spawn() {
        log!("打不开系统设置：{e}");
    }
}

/// 让系统自带的听写听一段录好的话，打出听到的字。只给 `scripts/hear-mac.sh` 用。
#[cfg(all(target_os = "macos", debug_assertions))]
fn hear_a_file(file: &str) {
    let Ok(wave) = std::fs::read(file) else { return println!("没有这个文件") };
    // 采样在 `data` 和它的长度后面。
    let from = wave.windows(4).position(|name| name == b"data").map_or(0, |at| at + 8);
    let sound: Vec<i16> = wave[from..].as_chunks::<2>().0.iter().map(|two| i16::from_le_bytes(*two)).collect();
    let (say, heard) = std::sync::mpsc::channel();
    // 和真的说话一样，一小段一小段地来。
    std::thread::spawn(move || {
        for piece in sound.chunks(1200) {
            let _ = say.send(piece.to_vec());
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
    println!("会听：{}", platform::hear::able());
    let began = std::time::Instant::now();
    let mut pieces = 0;
    let mut last = String::new();
    let text = platform::hear::listen(&["Jupen".to_owned()], &heard, &mut |now| {
        pieces += usize::from(now != last);
        now.clone_into(&mut last);
        true
    });
    println!("听到：{text:?}，中间变了 {pieces} 次，共 {} 毫秒", began.elapsed().as_millis());
}

/// Mac 上打字用的纸条放在这一层：比普通窗口高，比输入法的候选窗（第 20 层）低，不然选字时看不见候选。
const UNDER_CANDIDATES: isize = 19;

/// 右键列表里的两项，点了就是带着它再启动一次。
const WRITE: &str = "--write";
const SETTINGS: &str = "--settings";

/// 在设置窗口里说一声，没开着就打开。
fn tell_window(window: &std::sync::OnceLock<rune::AppHandle<settings::Settings>>, words: impl Into<String>) {
    let words = words.into();
    if let Some(window) = window.get() {
        window.update(move |settings, _| settings.notice = Some(words));
        window.open();
    }
}

/// 截图检查外观用的几个画面。
const WINDOW_SCENES: &[(&str, fn(&mut settings::Settings))] = &[
    ("first", |s| s.found(None)),
    ("first-stroke", |s| (s.link, s.first) = (settings::Link::Typing { refused: false }, Some(settings::first::Stage::Stroke))),
    ("first-connect", |s| {
        s.found(None);
        s.first = Some(settings::first::Stage::Connect);
    }),
    ("first-ready", |s| (s.link, s.first) = (settings::Link::Good, Some(settings::first::Stage::Ready))),
    ("good", |s| (s.link, s.terms_file) = (settings::Link::Good, Some("terms.txt".into()))),
    ("bottom", |s| {
        s.link = settings::Link::Good;
        s.home = Some(r"C:\Users\someone\AppData\Local\Programs\Jupen".into());
        s.news = update::News::Latest;
        s.terms_file = Some("terms.txt".into());
    }),
    ("audience", |s| s.scene_choosing()),
    ("writing", |s| s.scene_writing()),
    ("key-refused", |s| s.scene_key(service::named("DeepSeek"), settings::Link::Typing { refused: true })),
    ("key-openrouter", |s| s.scene_key(service::named("OpenRouter"), settings::Link::Typing { refused: false })),
    ("key-whose", |s| s.scene_key(None, settings::Link::Whose(&["DeepSeek", "通义千问"]))),
    ("key-browser", |s| s.scene_key(Some(service::PLAN), settings::Link::Browser)),
    ("key-checking", |s| s.scene_key(service::named("Kimi"), settings::Link::Checking)),
    ("plan", |s| s.scene_key(Some(service::PLAN), settings::Link::Good)),
    ("who", |s| s.scene_who(None)),
    ("arrived", |s| {
        s.found(None);
        s.arrived = Some(update::Arrived { name: "0.2.0".into(), notes: update::demo().notes });
    }),
    ("fresh", |s| {
        s.link = settings::Link::Good;
        s.news = update::News::Ready(update::demo());
    }),
    ("models", |s| s.scene_models()),
    ("teach", |s| s.scene_teaching()),
    ("taught", |s| {
        s.scene_teaching();
        s.keep_voice();
        s.recent = 3;
    }),
    ("not-allowed", |s| {
        s.link = settings::Link::Good;
        s.missing = Some(t!("main.ask"));
    }),
    ("prompts", |s| s.scene_prompts(false)),
    ("prompts-own", |s| s.scene_prompts(true)),
    ("local", |s| s.scene_who(service::Service::new("localhost:11434/v1", "qwen3:30b-a3b-instruct").ok())),
    ("recording", |s| s.scene_recording()),
    ("ask", |s| {
        s.found(None);
        s.missing = Some(t!("main.ask"));
    }),
    ("trouble", |s| s.link = settings::Link::Trouble(pen::Trouble::NoMoney)),
    ("keying", |s| s.scene_keying()),
    ("say-typed", |s| s.scene_saying(Some("开机"))),
    ("say-offer", |s| s.scene_saying(None)),
    ("say-done", |s| {
        s.scene_saying(None);
        s.agree();
    }),
    ("memory", |s| s.scene_memory()),
    ("ears", |s| s.scene_ears()),
    ("ears-getting", |s| {
        ear::here::pretend(ear::State::Getting(43));
        s.scene_ears();
    }),
    ("ears-ready", |s| {
        ear::here::pretend(ear::State::Ready);
        s.scene_ears();
    }),
    ("notes", |s| s.scene_notes()),
    ("forget", |s| s.link = settings::Link::Forgetting),
    ("crowded", |s| s.scene_crowded()),
    ("sees", |s| {
        s.link = settings::Link::Good;
        s.scene_seeing();
    }),
    ("live", |s| {
        s.scene_live();
        s.link = settings::Link::Good;
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        s.live = vec![pair("feishu", "飞书"), pair("chrome", "Google Chrome")];
        s.nearby = vec![pair("wps", "WPS Office"), pair("outlook", "Microsoft Outlook"), pair("notepad", "记事本")];
    }),
    ("live-off", |s| {
        s.scene_live();
        s.link = settings::Link::Good;
        s.nearby = vec![("chrome".into(), "Google Chrome".into()), ("notepad".into(), "记事本".into())];
    }),
    ("terms", |s| {
        s.link = settings::Link::Good;
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        s.terms = vec![pair("需求", "feature request"), pair("排期", "timeline"), pair("灰度发布", "staged rollout")];
        s.people =
            [("王总", "客户，合作三年"), ("投资人", "")].iter().filter_map(|(name, about)| reader::Reader::named(name, about)).collect();
        s.manners = vec![pair("client 语气软一点", "给客户：语气软一点"), pair("everyone 不要用感叹号", "总是：不要用感叹号")];
        s.terms_file = Some("terms.txt".into());
    }),
];

fn typed(s: &mut slip::Slip, words: &str) {
    s.frame.grow_up = true;
    s.frame.height = 420.0;
    s.compose();
    s.typing.text = words.into();
}

fn centered(s: &mut slip::Slip, then: impl FnOnce(&mut slip::Slip)) {
    s.centered = true;
    then(s);
    (s.frame.grow_up, s.frame.height) = (false, 460.0);
}

const GUIDE_SCENES: &[(&str, fn(&mut guide::Guide))] = &[
    ("switch", |s| s.ask = guide::Ask::Switch),
    ("add", |s| s.ask = guide::Ask::Add),
    ("more", |s| s.ask = guide::Ask::More("Google Chrome".into())),
    ("allowed", |s| s.allowed = true),
];

const SLIP_SCENES: &[(&str, fn(&mut slip::Slip))] = &[
    // 居中的那张纸，GNOME 上是这样。
    ("sheet-typed", |s| centered(s, |s| typed(s, "尾款麻烦这两天安排一下，我们这边好排发货，"))),
    ("sheet-marks", |s| {
        centered(s, |s| {
            s.begin(pen::DEMO_SOURCE.into());
            s.take(slip::Step::Final(pen::DEMO_FINAL.into()));
            s.take(slip::Step::Guesses(pen::demo_guesses()));
            s.back = "这个需求我们先放一放，我得先跟我的经理确认一下。".into();
        });
    }),
    ("blank", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.compose();
    }),
    ("typed", |s| typed(s, "尾款麻烦这两天安排一下，我们这边好排发货，")),
    ("typed-long", |s| typed(s, "尾款麻烦这两天安排一下，我们这边好排发货，顺便把上次说的合同扫描件也发我一份，周五前要归档")),
    ("source-long", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.begin("尾款麻烦这两天安排一下，我们这边好排发货，顺便把上次说的合同扫描件也发我一份，周五前要归档".into());
        s.take(slip::Step::Final(pen::DEMO_FINAL.into()));
    }),
    ("draft", |s| scene(s, 1)),
    ("polish", |s| scene(s, 2)),
    ("final", |s| scene(s, 3)),
    ("marks", |s| scene(s, 4)),
    ("remembered", |s| {
        s.frame.height = 420.0;
        s.begin("灰度发布先别急，等埋点补齐了再说".into());
        s.take(slip::Step::Terms(vec!["staged rollout".into(), "event tracking".into()]));
        let english = "Let's hold off on the staged rollout until the event tracking is in place.";
        s.take(slip::Step::Final(english.into()));
        s.take(slip::Step::Back { english: english.into(), chinese: "先别做灰度发布，等埋点到位再说。".into() });
        s.take(slip::Step::Guesses(Vec::new()));
    }),
    ("looked", |s| {
        s.begin("昨天就寄出去了".into());
        s.take(slip::Step::Looked);
        s.take(slip::Step::Draft("They were already".into()));
    }),
    ("fixed", |s| {
        scene(s, 4);
        s.offer(t!("habits.fixed", chinese = "老板", chosen = "boss"));
    }),
    ("drifted", |s| {
        s.frame.height = 420.0;
        s.begin("能复现，是 parser 的问题，我周末修一下".into());
        let english = "I can reproduce it. It’s a parser issue, and I’ll have it fixed this weekend.";
        s.take(slip::Step::Final(english.into()));
        s.take(slip::Step::Back {
            english: english.into(), chinese: "我能复现。是 parser 的问题，这个周末我会修好。".into()
        });
        s.take(slip::Step::Drift { english: english.into(), heard: "会修好".into(), meant: "周末动手修".into() });
        s.take(slip::Step::Guesses(Vec::new()));
    }),
    ("listening", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.compose();
        s.hear(slip::Voice::Start);
        s.hear(slip::Voice::Words("这个需求我们先不做了吧，".into()));
        // 演示时没有谁真的在听，不写名字；这里要看的正是名字。
        s.demo = false;
        talk(s);
    }),
    ("listening-here", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        ear::here::pretend(ear::State::Ready);
        s.compose();
        s.hear(slip::Voice::Start);
        s.hear(slip::Voice::Words("这个需求我们先不做了吧，".into()));
        // 演示时没有谁真的在听，不写名字；这里要看的正是名字。
        s.demo = false;
        talk(s);
    }),
    ("revising", |s| {
        scene(s, 4);
        s.hear(slip::Voice::Start);
        s.hear(slip::Voice::Words(pen::DEMO_NOTE.into()));
        talk(s);
    }),
    ("reading", |s| read(s, pen::DEMO_READ, 4)),
    ("read-draft", |s| read(s, "谢谢你把这个整理出来！合并前，我们", 1)),
    ("read-long", |s| read(s, &pen::DEMO_READ.repeat(24), 3)),
    ("replying", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.compose();
        s.replying_to = Some(pen::DEMO_THEIRS.into());
    }),
    ("locked", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.compose();
        s.aside = Some(slip::Aside::Locked { some: false });
    }),
    ("locked-app", |s| {
        typed(s, "尾款麻烦这两天安排一下");
        s.aside = Some(slip::Aside::Locked { some: true });
    }),
    ("no-ears", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.compose();
        s.aside = Some(slip::Aside::Trouble(pen::Trouble::NoEars));
    }),
    ("no-ears-getting", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        ear::here::pretend(ear::State::Getting(43));
        s.compose();
        s.aside = Some(slip::Aside::Trouble(pen::Trouble::NoEars));
    }),
    ("ears-off", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.compose();
        s.aside = Some(slip::Aside::Trouble(pen::Trouble::EarsOff));
    }),
    ("mic", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.compose();
        s.hear(slip::Voice::Start);
        s.hear(slip::Voice::Failed(pen::Trouble::MicBlocked));
    }),
    ("asked", |s| {
        use slip::Step;
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.begin(pen::DEMO_UNCLEAR.into());
        let question = pen::demo_question();
        let english = question.answers[0].1.clone();
        for step in [Step::Final(english.clone()), Step::Ask(question), pen::demo_back(&english)] {
            s.take(step);
        }
    }),
    ("refined", |s| {
        use slip::Step;
        scene(s, 4);
        s.press(slip::Press::Refine);
        for step in [Step::Final(pen::DEMO_REFINED.into()), pen::demo_back(pen::DEMO_REFINED), Step::Guesses(Vec::new())] {
            s.take(step);
        }
    }),
    ("learned", |s| {
        scene(s, 4);
        s.learned("灰度发布 → staged rollout");
    }),
    ("offer", |s| {
        scene(s, 4);
        s.press(slip::Press::Guess(0));
        s.offer("以后都写 deprioritize？".into());
    }),
    ("offer-long", |s| {
        scene(s, 4);
        s.offer(habits::question("opensource 直接点，别客气也别道歉"));
    }),
    ("reader", |s| {
        scene(s, 4);
        s.press(slip::Press::Reader);
    }),
    ("reader-sourced", |s| {
        scene(s, 4);
        s.reader = reader::Reader::from_id("opensource+source").unwrap_or_default();
    }),
    ("reader-guessed", |s| {
        scene(s, 4);
        s.reader = reader::Reader { guessed: true, ..reader::Reader::named("王总", "").unwrap_or_default() };
    }),
    ("agent", |s| {
        use slip::Step;
        let (source, english) = (
            "标题栏的阴影去掉，按钮文字改成“保存”，别的不要动",
            "1. Remove the shadow from the title bar.\n2. Change the button text to \"保存\".\nDon't change anything else.",
        );
        s.frame.height = 420.0;
        s.begin(source.into());
        s.reader = reader::Reader { guessed: true, ..reader::Reader::from_id(reader::AGENT).unwrap_or_default() };
        let heard = "1. 去掉标题栏的阴影。2. 把按钮文字改成“保存”。其他都不要改。";
        for step in [Step::Final(english.into()), Step::Back { english: english.into(), chinese: heard.into() }, Step::Guesses(Vec::new())]
        {
            s.take(step);
        }
    }),
    ("reader-said", |s| {
        typed(s, "跟投资人说，这个月现金流转正了");
        s.reader = reader::Reader::named("投资人", "头一次联系").unwrap_or_default();
    }),
    ("live-draft", |s| along(s, 1)),
    ("live-final", |s| along(s, 3)),
    ("live-marks", |s| along(s, 4)),
    ("live-asked", |s| {
        use slip::Step;
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.follow(pen::DEMO_UNCLEAR.into());
        let question = pen::demo_question();
        for step in [Step::Final(question.answers[0].1.clone()), Step::Ask(question)] {
            s.take(step);
        }
    }),
    ("queued", |s| {
        scene(s, 2);
        s.press(slip::Press::Enter);
    }),
    ("written", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.tell(t!("done.written", undo = brand::UNDO), true);
    }),
    ("failed", |s| {
        s.frame.grow_up = true;
        s.frame.height = 420.0;
        s.tell(t!("done.failed", paste = brand::PASTE), false);
    }),
];

fn talk(s: &mut slip::Slip) {
    for level in [0.25, 0.7, 0.45, 0.95, 0.5] {
        s.hear(slip::Voice::Level(level));
    }
}

fn along(s: &mut slip::Slip, steps: usize) {
    use slip::Step;
    s.frame.grow_up = true;
    s.frame.height = 420.0;
    s.follow(pen::DEMO_SOURCE.into());
    let all = [
        Step::Draft(pen::DEMO_DRAFT.chars().take(34).collect()),
        Step::DraftDone,
        Step::Final(pen::DEMO_FINAL.into()),
        Step::Guesses(pen::demo_guesses()),
    ];
    for step in all.into_iter().take(steps) {
        s.take(step);
    }
}

fn read(s: &mut slip::Slip, chinese: &str, steps: usize) {
    use slip::Step;
    s.frame.grow_up = true;
    s.frame.height = 420.0;
    s.read(pen::DEMO_THEIRS.into());
    let all = [Step::Draft(chinese.into()), Step::DraftDone, Step::Final(chinese.into()), Step::Guesses(pen::demo_subtext())];
    for step in all.into_iter().take(steps) {
        s.take(step);
    }
}

fn scene(s: &mut slip::Slip, steps: usize) {
    use slip::Step;
    s.frame.grow_up = true;
    s.frame.height = 420.0;
    s.begin(pen::DEMO_SOURCE.into());
    let all = [
        Step::Draft(pen::DEMO_DRAFT.into()),
        Step::DraftDone,
        Step::Final(pen::DEMO_FINAL.into()),
        Step::Guesses(pen::demo_guesses()),
        pen::demo_back(pen::DEMO_FINAL),
    ];
    // 标注和回读差不多一起到，画面里算一步。
    for step in all.into_iter().take(if steps == 4 { 5 } else { steps }) {
        s.take(step);
    }
}
