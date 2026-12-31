//! PKBoard: a small on-screen keyboard for KDE Plasma (Wayland), for mouse and touch.

mod altcodes;
mod app;
mod config;
mod corrections;
mod discretion;
mod feedback;
mod handwriting;
mod hunspell;
mod icons;
mod ipc;
mod kde;
mod keymap;
mod keys;
mod language;
mod language_choice;
mod language_menu;
mod layout;
mod login;
mod modifiers;
mod next_lists;
mod opening;
mod pen;
mod personal;
mod phrases;
mod plasma_keyboard;
mod predict;
mod render;
mod sentences;
mod sink;
mod split;
mod swipe;
mod theme;
mod theme_file;
mod themes;
mod tray;
mod tray_icon;
mod typing;
mod uinput;
mod upgrade;
mod vocabulary;
mod voice;
mod waves;
mod wide_drag;
mod word_files;
mod word_menu;

pub enum Msg {
    Toggle,
    Show,
    /// The About box closed: back to how it was before, unless the keyboard
    /// was switched off meanwhile.
    ShowAgain(tray::State),
    /// A tap on the tray icon.
    TrayTap,
    /// The tray's switch: whether the keyboard opens by itself.
    SwitchOpening,
    Hide,
    Quit,
    /// Clear learned words and pairs, in memory and on disk.
    ForgetLearned,
    /// Open the practice that teaches PKBoard the user's handwriting.
    Practise,
    /// Delete that practice, and what was learned from it.
    DeletePractice,
    /// How unlikely it is that a line of it says what was asked for.
    PracticeChecked {
        check: u32,
        unlikely: f32,
    },
    /// Learning from it has ended. `None`: there was nothing to learn.
    HandwritingLearned {
        id: u32,
        outcome: Option<handwriting::learning::Outcome>,
    },
    /// The screen was locked (true) or unlocked (false).
    ScreenLocked(bool),
    /// The desktop switched between dark (true) and light (false).
    SystemDark(bool),
    /// The desktop's KDE colour scheme changed (None: not available).
    SystemColors(Option<theme::Palette>),
    Group(u32),
    /// The words of some languages, loaded.
    Dictionaries(Vec<(language::Language, predict::Predictor)>),
    /// What was written by hand, read in the background (see `Queue`).
    Written {
        id: u32,
        phrase: Option<handwriting::phrase::Phrase>,
        capital: bool,
    },
    /// From the worker that listens, or the download of its files.
    Voice(voice::News),
    /// The microphone key, by command (--voice).
    TapVoice,
    /// The computer is about to sleep.
    Sleep,
    /// KDE's choice of languages for on-screen keyboards changed.
    LanguagesChanged,
    /// The tray menu is opening: drop the keyboard below it.
    TrayMenuOpened,
    /// KDE's tablet mode changed (KWin TabletModeManager).
    TabletMode(bool),
    /// KWin's answer to willShowOnActive() for one field focus; `serial`
    /// matches the Activate it was asked for. `None`: it couldn't be asked.
    /// `supports_text` is KWin's activeClientSupportsTextInput: an Activate
    /// arriving while it's false is an explicit request — the tray's Input
    /// Method toggle or forceActivate — not a field focus. `kwin_search`:
    /// unless one of KWin's own search fields is open, such as Overview's.
    WillShowOnActive {
        serial: u64,
        show: Option<bool>,
        supports_text: Option<bool>,
        kwin_search: bool,
    },
    /// Klipper's clipboard contents changed (empty: nothing pasteable).
    Clipboard(String),
    /// The recent clipboard items, for the strip button's picker.
    ClipboardMenu(Vec<String>),
    /// Re-read the config file and apply it (--reload, the settings page).
    Reload,
    /// Run the first-run tour on demand (--tutorial, the settings
    /// page's Replay button).
    Tutorial,
    /// kglobalacceld's answer for `mask`+each key: the global shortcuts an
    /// armed modifier's corner hints name, as (key code, friendly name).
    Shortcuts {
        mask: i32,
        hints: Vec<(u16, String)>,
    },
}

const USAGE: &str = "Usage: pkboard [--toggle | --show | --hide | --reload | --forget | --practise | --delete-practice | --tutorial | --voice | --quit | --login-screen-status | --themes | --themes-folder | --voice-engines | --voice-files | --delete-voice-files | --version]\n\
With no option, starts the keyboard (or shows it if already running).";

/// PKBoard only runs under KDE: a manual launch anywhere else is a
/// mistake worth stopping. KWin-spawned launches prove themselves
/// (WAYLAND_SOCKET), and PKBOARD_IGNORE_DESKTOP=1 is the escape hatch.
fn kde_session() -> bool {
    if std::env::var_os("PKBOARD_IGNORE_DESKTOP").is_some() {
        return true;
    }
    let kde = |var: &str| {
        std::env::var_os(var).is_some_and(|v| v.to_string_lossy().to_lowercase().split(':').any(|p| matches!(p.trim(), "kde" | "plasma")))
    };
    kde("XDG_CURRENT_DESKTOP") || std::env::var_os("KDE_FULL_SESSION").is_some() || kde("DESKTOP_SESSION")
}

fn main() {
    let arg = std::env::args().nth(1);
    let command = match arg.as_deref() {
        None => None,
        Some("--toggle") => Some("toggle"),
        Some("--show") => Some("show"),
        Some("--hide") => Some("hide"),
        Some("--quit") => Some("quit"),
        Some("--reload") => Some("reload"),
        Some("--forget") => Some("forget"),
        Some("--practise") => Some("practise"),
        Some("--delete-practice") => Some("delete-practice"),
        Some("--tutorial") => Some("tutorial"),
        Some("--voice") => Some("voice"),
        // Internal: KWin spawns us with this (or PKBOARD_GREETER=1) as the
        // login screen's keyboard.
        Some("--greeter") => None,
        Some("--login-screen-status") => {
            let status = login::status();
            println!("{}", status.as_str());
            std::process::exit(if status == login::Status::Enabled { 0 } else { 1 });
        }
        // For the settings page: each theme's name in the config, a tab, and
        // its name for people.
        Some("--themes") => {
            upgrade::take_over();
            for theme in themes::list() {
                println!("{}\t{}", theme.value, theme.title);
            }
            return;
        }
        // Internal: the keyboard starts this to listen.
        Some(voice::WORKER_OPTION) => return voice::run_worker(),
        // For the settings page: what can recognise speech, and how many bytes
        // of files there are for it.
        Some("--voice-engines") => {
            for engine in voice::engines() {
                println!("{}\t{}", engine.name(), engine.title());
            }
            return;
        }
        Some("--voice-files") => {
            println!("{}", voice::size());
            return;
        }
        Some("--delete-voice-files") => {
            // They would only be downloaded again.
            let mut config = config::Config::load();
            if config.voice {
                config.voice = false;
                config.save();
                let _ = ipc::send("reload");
            }
            if let Err(err) = voice::delete() {
                eprintln!("pkboard: could not delete the speech files: {err}");
                std::process::exit(1);
            }
            println!("Deleted the speech files. Voice typing is off.");
            return;
        }
        // Where the user's own themes go, made if need be.
        Some("--themes-folder") => {
            upgrade::take_over();
            match themes::prepare_folder() {
                Ok(folder) => println!("{}", folder.display()),
                Err(err) => {
                    eprintln!("pkboard: could not make the themes folder: {err}");
                    std::process::exit(1);
                }
            }
            return;
        }
        // For install.sh and the settings page: what the keyboard also does
        // when it starts. Tells what stayed behind.
        Some("--move-old-data") => {
            let report = upgrade::take_over();
            for line in report.kept.iter().chain(&report.failed) {
                eprintln!("{line}");
            }
            std::process::exit(if report.failed.is_empty() { 0 } else { 1 });
        }
        Some("--render-png") => {
            // Hidden: draw the keyboard (default settings) to a PNG, e.g. for the README.
            let mut args = std::env::args().skip(2);
            let Some(path) = args.next() else {
                let themes: Vec<String> = themes::list().into_iter().map(|theme| theme.value).collect();
                eprintln!("usage: pkboard --render-png FILE [{}] [typed-word]", themes.join("|"));
                std::process::exit(2);
            };
            let theme = args.next().unwrap_or_else(|| "dark".to_string());
            let word = args.next().unwrap_or_default();
            std::process::exit(if app::render_png(&path, &theme, &word) { 0 } else { 1 });
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return;
        }
        Some("-V" | "--version") => {
            println!("pkboard {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some(other) => {
            eprintln!("pkboard: unknown option {other}\n{USAGE}");
            std::process::exit(2);
        }
    };

    if std::env::var_os("WAYLAND_SOCKET").is_some() {
        // Launched by KWin as the input method: take over from any manual
        // instance, and follow the saved visibility rather than --show.
        ipc::quit_and_wait(std::time::Duration::from_secs(2));
        upgrade::take_over_at_start();
        match app::run(app::Mode::Keyboard { force_visible: false }) {
            app::End::Done => return,
            app::End::Failed => std::process::exit(1),
            // KWin starts us again only after a crash, whatever the exit
            // code, and gives up after five in a row less than 20 s apart.
            app::End::Rejected => std::process::abort(),
        }
    }

    if let Some(command) = command {
        match ipc::send(command) {
            Ok(true) => return,
            // Nobody to ask: clear what is on disk.
            _ if command == "forget" => {
                if let Err(err) = upgrade::in_data_dirs(predict::forget_files) {
                    eprintln!("pkboard: could not forget learned words: {err}");
                    std::process::exit(1);
                }
                return;
            }
            _ if command == "delete-practice" => {
                if let Err(err) = handwriting::learning::forget(&config::data_dir(), None) {
                    eprintln!("pkboard: could not delete the handwriting practice: {err}");
                    std::process::exit(1);
                }
                return;
            }
            _ if command == "toggle" || command == "show" => {} // not running: start it
            _ => {
                eprintln!("PKBoard is not running");
                std::process::exit(1);
            }
        }
    } else if matches!(ipc::send("show"), Ok(true)) {
        return;
    }

    // Not running yet. --show and --toggle both ask for the keyboard, so both
    // open it; with no option, it starts as it was left.
    if !config::greeter() && !kde_session() {
        eprintln!("pkboard: PKBoard only runs on KDE Plasma on Wayland.");
        eprintln!("Set PKBOARD_IGNORE_DESKTOP=1 to try anyway.");
        std::process::exit(2);
    }
    upgrade::take_over_at_start();
    let force_visible = matches!(command, Some("show" | "toggle"));
    if app::run(app::Mode::Keyboard { force_visible }) != app::End::Done {
        std::process::exit(1);
    }
}

// glibc 2.35 re-versioned the libm `hypot` symbols: a binary built on a newer
// glibc asks for `hypot@GLIBC_2.35`, which glibc 2.34 systems (AlmaLinux 9)
// can't run. Defining them here binds every caller — ours and our crates'
// (kurbo, tiny-skia) — to this copy, so the release tarball keeps working
// on glibc 2.34. install/package.sh checks this.
#[unsafe(no_mangle)]
pub extern "C" fn hypot(x: f64, y: f64) -> f64 {
    hypot_impl(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn hypotf(x: f32, y: f32) -> f32 {
    hypot_impl(x as f64, y as f64) as f32
}

/// Overflow-safe euclidean distance: `hi * sqrt(1 + (lo/hi)^2)`.
fn hypot_impl(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
    if hi == 0.0 {
        return 0.0;
    }
    let r = lo / hi;
    hi * (1.0 + r * r).sqrt()
}
