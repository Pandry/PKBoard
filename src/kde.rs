//! Desktop state over D-Bus: the active keyboard layout (KDE's org.kde.keyboard;
//! an unfocused client never receives the layout group on wl_keyboard), the
//! light/dark preference and the KDE colour scheme (xdg-desktop-portal),
//! KDE's tablet mode and KWin's virtual keyboard state (org.kde.KWin).

use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::Msg;
use crate::theme::{self, Scheme};

/// A value the user set in kdeglobals. `group` has its brackets.
pub fn global(group: &str, key: &str) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let text = std::fs::read_to_string(format!("{home}/.config/kdeglobals")).ok()?;
    value_in(&text, group, key)
}

fn value_in(text: &str, group: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == group;
        } else if inside
            && let Some((name, value)) = line.split_once('=')
            && name.trim_end() == key
        {
            return Some(value.trim().to_string());
        }
    }
    None
}

/// Whether things may move on their own: not with KDE's animations on Instant.
pub fn animates() -> bool {
    let factor = global("[KDE]", "AnimationDurationFactor").and_then(|value| value.parse::<f64>().ok());
    factor.is_none_or(|factor| factor > 0.0)
}

/// The portal exposes kdeglobals' colour groups as these namespaces.
const COLORS_PREFIX: &str = "org.kde.kdeglobals.Colors:";

/// Follow KDE's active layout group. At login KWin starts the input method
/// before kded provides org.kde.keyboard, and kded can restart: so, like the
/// screen lock watcher, connect again until it works.
pub fn watch_layout(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut logged = false;
        loop {
            match run_layout(&tx) {
                Ok(true) => break, // the keyboard has quit
                Ok(false) => {}    // the signal stream ended
                Err(err) if !logged => {
                    eprintln!("pkboard: not tracking KDE layout switches yet ({err}); trying again");
                    logged = true;
                }
                Err(_) => {}
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

/// Returns Ok(true) once nobody is listening any more.
fn run_layout(tx: &Sender<Msg>) -> zbus::Result<bool> {
    let conn = zbus::blocking::Connection::session()?;
    let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.keyboard", "/Layouts", "org.kde.KeyboardLayouts")?;
    // Subscribe first, so a switch between the two calls isn't missed.
    let signals = proxy.receive_all_signals()?;
    let group: u32 = proxy.call("getLayout", &())?;
    if tx.send(Msg::Group(group)).is_err() {
        return Ok(true);
    }
    // layoutChanged, or layoutListChanged: a new list starts at its first
    // layout, and no layoutChanged says so.
    for _ in signals {
        let group: u32 = proxy.call("getLayout", &())?;
        if tx.send(Msg::Group(group)).is_err() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Switch to KDE's next keyboard layout. KWin tells the tray icon and, by
/// `watch_layout`, us.
pub fn next_layout() {
    std::thread::spawn(|| {
        let result = (|| -> zbus::Result<()> {
            let conn = zbus::blocking::Connection::session()?;
            let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.keyboard", "/Layouts", "org.kde.KeyboardLayouts")?;
            proxy.call("switchToNextLayout", &())
        })();
        if let Err(err) = result {
            eprintln!("pkboard: could not switch the keyboard layout ({err})");
        }
    });
}

/// Watch for changes to KDE's On-Screen Keyboard page. It sends them the way
/// KConfigWatcher expects, from no fixed sender. Without a bus, showing the
/// keyboard reads the file again anyway.
pub fn watch_on_screen_languages(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let _ = (|| -> zbus::Result<()> {
            let conn = zbus::blocking::Connection::session()?;
            let rule = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .path("/plasmakeyboardrc")?
                .interface("org.kde.kconfig.notify")?
                .member("ConfigChanged")?
                .build();
            for _ in zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None)?.flatten() {
                if tx.send(Msg::LanguagesChanged).is_err() {
                    break;
                }
            }
            Ok(())
        })();
    });
}

/// Watch the screen locker (org.freedesktop.ScreenSaver: Active means locked),
/// so the keyboard can move to the lock screen. KWin starts the input method
/// early at login, possibly before the locker's service exists, and the
/// locker can restart: so connect again until it works, and report the lock
/// state each time.
pub fn watch_screen_lock(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut logged = false;
        loop {
            match run_screen_lock(&tx) {
                Ok(true) => break, // the keyboard has quit
                Ok(false) => {}    // the signal stream ended
                Err(err) if !logged => {
                    eprintln!("pkboard: not following the screen lock yet ({err}); trying again");
                    logged = true;
                }
                Err(_) => {}
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

/// Returns Ok(true) once nobody is listening any more.
fn run_screen_lock(tx: &Sender<Msg>) -> zbus::Result<bool> {
    let conn = zbus::blocking::Connection::session()?;
    let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.ScreenSaver", "/ScreenSaver", "org.freedesktop.ScreenSaver")?;
    // Subscribe first, so a lock between the two calls isn't missed.
    let signals = proxy.receive_signal("ActiveChanged")?;
    let active: bool = proxy.call("GetActive", &())?;
    if tx.send(Msg::ScreenLocked(active)).is_err() {
        return Ok(true);
    }
    for signal in signals {
        if let Ok(active) = signal.body().deserialize::<bool>()
            && tx.send(Msg::ScreenLocked(active)).is_err()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Say when the computer is about to sleep. Without logind nobody does.
pub fn watch_sleep(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let signals = || -> zbus::Result<_> {
            let conn = zbus::blocking::Connection::system()?;
            let proxy =
                zbus::blocking::Proxy::new(&conn, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager")?;
            proxy.receive_signal("PrepareForSleep")
        }();
        for signal in signals.into_iter().flatten() {
            if signal.body().deserialize::<bool>().is_ok_and(|asleep| asleep) && tx.send(Msg::Sleep).is_err() {
                break;
            }
        }
    });
}

/// KWin's VirtualKeyboard object, when it runs us as the input method.
const VKB_IFACE: &str = "org.kde.kwin.VirtualKeyboard";

/// KDE's tablet mode (KWin's TabletModeManager). KWin starts the input
/// method before the interface is there sometimes, and KWin can restart:
/// so, like the screen lock watcher, connect again until it works.
pub fn watch_tablet_mode(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut logged = false;
        loop {
            match run_tablet_mode(&tx) {
                Ok(true) => break, // the keyboard has quit
                Ok(false) => {}    // the signal stream ended
                Err(err) if !logged => {
                    eprintln!("pkboard: not tracking tablet mode yet ({err}); trying again");
                    logged = true;
                }
                Err(_) => {}
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

/// Returns Ok(true) once nobody is listening any more.
fn run_tablet_mode(tx: &Sender<Msg>) -> zbus::Result<bool> {
    let conn = zbus::blocking::Connection::session()?;
    let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.KWin", "/org/kde/KWin", "org.kde.KWin.TabletModeManager")?;
    // Subscribe first, so a switch between the two calls isn't missed.
    let signals = proxy.receive_signal("tabletModeChanged")?;
    let mode: bool = proxy.get_property("tabletMode")?;
    if tx.send(Msg::TabletMode(mode)).is_err() {
        return Ok(true);
    }
    for signal in signals {
        if let Ok(mode) = signal.body().deserialize::<bool>()
            && tx.send(Msg::TabletMode(mode)).is_err()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Watch Klipper's clipboard: the strip shows a paste chip for whatever
/// was just copied, so a signal re-reads the contents. Klipper (or its
/// service name) may not exist yet — keep connecting like the rest.
pub fn watch_clipboard(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut logged = false;
        loop {
            match run_clipboard(&tx) {
                Ok(true) => break, // the keyboard has quit
                Ok(false) => {}    // the signal stream ended
                Err(err) if !logged => {
                    eprintln!("pkboard: not watching the clipboard yet ({err}); trying again");
                    logged = true;
                }
                Err(_) => {}
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

/// Returns Ok(true) once nobody is listening any more.
fn run_clipboard(tx: &Sender<Msg>) -> zbus::Result<bool> {
    let conn = zbus::blocking::Connection::session()?;
    let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.klipper", "/klipper", "org.kde.klipper.klipper")?;
    // Subscribe first, so a copy between the calls isn't missed.
    let signals = proxy.receive_signal("clipboardHistoryUpdated")?;
    if !send_clipboard(&proxy, tx) {
        return Ok(true);
    }
    for _ in signals {
        if !send_clipboard(&proxy, tx) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Read Klipper's clipboard contents and send them. False means the
/// channel is gone, i.e. the keyboard has quit.
fn send_clipboard(proxy: &zbus::blocking::Proxy, tx: &Sender<Msg>) -> bool {
    let text: String = proxy.call("getClipboardContents", &()).unwrap_or_default();
    tx.send(Msg::Clipboard(text)).is_ok()
}

/// How many clipboard items the picker lists at once.
const CLIPBOARD_ITEMS: usize = 8;

/// The clipboard's recent items for the strip picker: the menu gives
/// the count, each item's full text is what a tap pastes (the menu's
/// own labels are elided). One D-Bus pass, off the Wayland thread.
pub fn fetch_clipboard_items(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let result = (|| -> zbus::Result<Vec<String>> {
            let conn = zbus::blocking::Connection::session()?;
            let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.klipper", "/klipper", "org.kde.klipper.klipper")?;
            let menu: Vec<String> = proxy.call("getClipboardHistoryMenu", &())?;
            let mut items = Vec::new();
            for i in 0..menu.len().min(CLIPBOARD_ITEMS) {
                let text: String = proxy.call("getClipboardHistoryItem", &(i as i32))?;
                if !text.trim().is_empty() {
                    items.push(text);
                }
            }
            Ok(items)
        })();
        match result {
            Ok(items) => {
                let _ = tx.send(Msg::ClipboardMenu(items));
            }
            Err(err) => eprintln!("pkboard: couldn't read the clipboard history ({err})"),
        }
    });
}

/// Open Klipper's clipboard popup — the history with its edit and
/// delete actions, the KDE clipboard UI.
pub fn open_clipboard_menu() {
    std::thread::spawn(|| {
        let conn = match zbus::blocking::Connection::session() {
            Ok(conn) => conn,
            Err(err) => return eprintln!("pkboard: no session bus for the clipboard menu ({err})"),
        };
        match zbus::blocking::Proxy::new(&conn, "org.kde.klipper", "/klipper", "org.kde.klipper.klipper") {
            Ok(proxy) => {
                let result: zbus::Result<()> = proxy.call("showKlipperPopupMenu", &());
                if let Err(err) = result {
                    eprintln!("pkboard: the clipboard menu didn't open ({err})");
                }
            }
            Err(err) => eprintln!("pkboard: Klipper didn't answer ({err})"),
        }
    });
}

/// A global shortcut, as kglobalacceld's `getGlobalShortcutsByKey` reports it:
/// (unique name, friendly name, component, component name, context, context
/// name, keys, default keys).
type ShortcutInfo = (String, String, String, String, String, String, Vec<i32>, Vec<i32>);

/// The global shortcuts bound to `mask`+each Qt `key` (e.g. Meta+W): the
/// corner hint an armed modifier shows then names the user's real binding,
/// not a guess. Only global shortcuts are here — Ctrl+C & co. live in each
/// app — so the lookup favours Meta and Alt. Off the Wayland thread: one
/// D-Bus round-trip per key.
pub fn fetch_shortcuts(tx: Sender<Msg>, mask: i32, keys: Vec<(u16, i32)>) {
    std::thread::spawn(move || {
        let mut hints = Vec::new();
        let result = (|| -> zbus::Result<()> {
            let conn = zbus::blocking::Connection::session()?;
            let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel")?;
            for (code, key) in keys {
                let found: Vec<ShortcutInfo> = proxy.call("getGlobalShortcutsByKey", &(mask | key))?;
                // Two hits can bind the same key (e.g. Shift+Print/Impr): the
                // first, the one KDE answers on, is the hint's name.
                if let Some(info) = found.into_iter().next() {
                    hints.push((code, short_name(&info.1, &info.0)));
                }
            }
            Ok(())
        })();
        // A dead bus or an old kglobalacceld: keep the built-in guesses.
        if result.is_ok() {
            let _ = tx.send(Msg::Shortcuts { mask, hints });
        }
    });
}

/// A shortcut's friendly name, short enough for a key's corner: drop the
/// leading verb KDE prepends, and collapse the known long ones.
fn short_name(friendly: &str, unique: &str) -> String {
    let name = if friendly.is_empty() { unique } else { friendly };
    let mut rest = name.trim();
    for verb in ["Toggle the ", "Toggle ", "Show the ", "Show ", "Activate ", "Launch ", "Peek at ", "Walk through ", "Switch ", "Open "] {
        if let Some(short) = rest.strip_prefix(verb) {
            rest = short;
            break;
        }
    }
    if let Some(entry) = rest.strip_prefix("Task Manager Entry ") {
        return format!("app {entry}");
    }
    // Past a corner's width: the first word alone ("Activity Switcher" ->
    // "Activity"), or a hard cut for one very long word.
    if rest.chars().count() > 12 {
        let first = rest.split_whitespace().next().unwrap_or(rest);
        return if first.chars().count() >= 4 { first.to_string() } else { rest.chars().take(12).collect() };
    }
    rest.to_string()
}

/// Ask KWin whether it would show the virtual keyboard for the field that
/// just took focus (true when the focus came from touch or a stylus).
/// `serial` matches the answer to its Activate. Off the Wayland thread:
/// a D-Bus round-trip.
pub fn ask_will_show_on_active(tx: Sender<Msg>, serial: u64) {
    std::thread::spawn(move || {
        let result = (|| -> zbus::Result<(Option<bool>, Option<bool>, bool)> {
            let conn = zbus::blocking::Connection::session()?;
            let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.KWin", "/VirtualKeyboard", VKB_IFACE)?;
            let show = proxy.call("willShowOnActive", &()).ok();
            let supports_text = proxy.get_property("activeClientSupportsTextInput").ok();
            Ok((show, supports_text, supports_text == Some(false) && kwin_search_open(&conn)))
        })();
        // No KWin or a failed call: Nones, which the app treats like a normal focus.
        let (show, supports_text, kwin_search) = result.unwrap_or((None, None, false));
        let _ = tx.send(Msg::WillShowOnActive { serial, show, supports_text, kwin_search });
    });
}

/// Whether KWin shows an effect with a search field: Overview or Present
/// Windows. KWin goes by the window behind it when it says whether the
/// focused program takes text.
fn kwin_search_open(conn: &zbus::blocking::Connection) -> bool {
    zbus::blocking::Proxy::new(conn, "org.kde.KWin", "/Effects", "org.kde.kwin.Effects")
        .and_then(|effects| effects.get_property::<Vec<String>>("activeEffects"))
        .is_ok_and(|active| active.iter().any(|name| name == "overview" || name == "windowview"))
}

/// Watch the desktop's light/dark preference (org.freedesktop.appearance
/// color-scheme) and its KDE colour scheme.
pub fn watch_color_scheme(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        if let Err(err) = run_color_scheme(&tx) {
            eprintln!("pkboard: not following the system color scheme ({err})");
        }
    });
}

/// color-scheme: 1 = prefer dark, 2 = prefer light, 0 = no preference.
fn is_dark(value: zbus::zvariant::OwnedValue) -> Option<bool> {
    u32::try_from(value).ok().map(|scheme| scheme == 1)
}

fn settings_proxy(conn: &zbus::blocking::Connection) -> zbus::Result<zbus::blocking::Proxy<'static>> {
    zbus::blocking::Proxy::new(conn, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings")
}

/// The KDE colour scheme as the portal reports it (empty outside KDE).
fn read_scheme(proxy: &zbus::blocking::Proxy) -> Scheme {
    type All = std::collections::HashMap<String, std::collections::HashMap<String, zbus::zvariant::OwnedValue>>;
    let mut scheme = Scheme::new();
    let all: All = proxy.call("ReadAll", &(vec![format!("{COLORS_PREFIX}*")],)).unwrap_or_default();
    for (namespace, values) in all {
        let Some(group) = namespace.strip_prefix(COLORS_PREFIX) else { continue };
        for (key, value) in values {
            if let Ok(value) = String::try_from(value) {
                scheme.insert(format!("{group}/{key}"), value);
            }
        }
    }
    scheme
}

/// Settings whose change can mean new colours: switching schemes, the accent
/// colour, or (with some portal versions) a single colour.
fn is_scheme_change(namespace: &str, key: &str) -> bool {
    namespace.starts_with(COLORS_PREFIX)
        || (namespace == "org.kde.kdeglobals.General" && matches!(key, "ColorScheme" | "AccentColor"))
        || (namespace == "org.freedesktop.appearance" && key == "accent-color")
}

/// Read the KDE colour scheme once (for --render-png).
pub fn system_colors_now() -> Option<theme::Palette> {
    let conn = zbus::blocking::Connection::session().ok()?;
    let proxy = settings_proxy(&conn).ok()?;
    theme::from_kde(&read_scheme(&proxy))
}

fn run_color_scheme(tx: &Sender<Msg>) -> zbus::Result<()> {
    let conn = zbus::blocking::Connection::session()?;
    let proxy = settings_proxy(&conn)?;
    let value: zbus::zvariant::OwnedValue = proxy.call("ReadOne", &("org.freedesktop.appearance", "color-scheme"))?;
    if let Some(dark) = is_dark(value) {
        let _ = tx.send(Msg::SystemDark(dark));
    }
    let mut palette = theme::from_kde(&read_scheme(&proxy));
    let _ = tx.send(Msg::SystemColors(palette));
    for signal in proxy.receive_signal("SettingChanged")? {
        let Ok((namespace, key, value)) = signal.body().deserialize::<(String, String, zbus::zvariant::OwnedValue)>() else {
            continue;
        };
        let sent = if namespace == "org.freedesktop.appearance" && key == "color-scheme" {
            is_dark(value).map(|dark| tx.send(Msg::SystemDark(dark)))
        } else if is_scheme_change(&namespace, &key) {
            // The portal reports a scheme switch as one change (ColorScheme),
            // not one per colour, so read the whole scheme again.
            let new = theme::from_kde(&read_scheme(&proxy));
            (new != palette).then(|| {
                palette = new;
                tx.send(Msg::SystemColors(new))
            })
        } else {
            None
        };
        if matches!(sent, Some(Err(_))) {
            break;
        }
    }
    Ok(())
}

/// The Qt plugin folder that holds our settings page. Distributions differ on
/// `lib` (Arch, Debian) or `lib64` (Fedora, openSUSE).
fn settings_plugin_root(home: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    let user = home.map(|home| home.join(".local"));
    let own = user.into_iter().chain([std::path::PathBuf::from("/usr/local")]);
    own.flat_map(|prefix| [prefix.join("lib64/plugins"), prefix.join("lib/plugins")])
        .chain(["/usr/lib64/qt6/plugins".into(), "/usr/lib/qt6/plugins".into()])
        .find(|dir| dir.join("plasma/kcms/systemsettings/kcm_pkboard.so").exists())
}

/// Open System Settings on our page (the gear on the panel, the tray item).
/// `systemsettings kcm_pkboard` is the usual path; kcmshell6 is the fallback.
/// `token` is an xdg_activation token minted from the press that asked for
/// this: KWin then brings the window forward, even one that is already open
/// (KDBusService forwards the token to the running instance).
pub fn open_settings(token: Option<String>) {
    // Nobody has logged in yet on the login screen: open nothing there.
    if crate::config::greeter() {
        return;
    }
    // A per-user KCM lives outside Qt's own plugin dirs: systemsettings only
    // sees it with QT_PLUGIN_PATH set, which the session env script needs a
    // re-login for. Hand it to the spawned process so the gear works now.
    let plugin_root = settings_plugin_root(std::env::var_os("HOME").map(Into::into));
    let command = |program: &str| {
        let mut cmd = std::process::Command::new(program);
        cmd.arg("kcm_pkboard");
        if let Some(root) = &plugin_root {
            let mut path = root.clone().into_os_string();
            if let Some(existing) = std::env::var_os("QT_PLUGIN_PATH") {
                path.push(":");
                path.push(existing);
            }
            cmd.env("QT_PLUGIN_PATH", path);
        }
        if let Some(token) = &token {
            cmd.env("XDG_ACTIVATION_TOKEN", token);
        }
        cmd.spawn()
    };
    for program in ["systemsettings", "kcmshell6"] {
        if let Ok(mut child) = command(program) {
            std::thread::spawn(move || child.wait());
            return;
        }
    }
    alert("Could not open settings", "System Settings and kcmshell6 were not found.");
}

/// Show a desktop notification (org.freedesktop.Notifications), off the main thread.
pub fn notify(summary: impl Into<String>, body: impl Into<String>) {
    send_notification(summary.into(), body.into(), -1);
}

/// A notification that stays until it's closed: the keyboard can cover the
/// corner where it appears, so one that disappears after a few seconds could
/// go unseen.
pub fn alert(summary: impl Into<String>, body: impl Into<String>) {
    send_notification(summary.into(), body.into(), 0);
}

fn send_notification(summary: String, body: String, timeout_ms: i32) {
    std::thread::spawn(move || {
        let result = (|| -> zbus::Result<u32> {
            let conn = zbus::blocking::Connection::session()?;
            let proxy = zbus::blocking::Proxy::new(
                &conn,
                "org.freedesktop.Notifications",
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
            )?;
            // Naming the desktop file lets Plasma keep the notification in its
            // history; without it, a missed one is gone.
            let hints = std::collections::HashMap::from([("desktop-entry", zbus::zvariant::Value::from("pkboard"))]);
            proxy.call("Notify", &("PKBoard", 0u32, "input-keyboard-virtual", &summary, &body, Vec::<&str>::new(), hints, timeout_ms))
        })();
        if let Err(err) = result {
            eprintln!("pkboard: could not show a notification ({err})");
        }
    });
}

/// Run `program` with `args` without waiting — the child's reap runs on a
/// thread so no zombie is left. Returns whether it spawned (a missing
/// program fails here, not later).
fn spawn_detached(program: &str, args: &[&str]) -> bool {
    match std::process::Command::new(program).args(args).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(err) => {
            eprintln!("pkboard: could not run {program}: {err}");
            false
        }
    }
}

/// A media row `cmd:` entry, through the shell.
pub fn spawn_command(command: &str) {
    spawn_detached("sh", &["-c", command]);
}

/// KWin grants the input-method protocol only to the process it launches
/// (`WAYLAND_SOCKET`); a manual start can never see a text field's focus,
/// which kills auto-show, adaptive panes and the lock-screen keyboard.
/// When kwinrc's `InputMethod` names our own desktop file, rewriting the
/// key — empty, then back — makes KWin kill and respawn the configured
/// input method (install.sh's reload trick), so the real instance shows
/// up on its own. False when the setting isn't ours or the virtual
/// keyboard isn't on: there's nothing to hand off to.
pub fn relaunch_input_method() -> bool {
    let kwinrc = |key: &str| -> String {
        std::process::Command::new("kreadconfig6")
            .args(["--file", "kwinrc", "--group", "Wayland", "--key", key])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let im = kwinrc("InputMethod");
    // "ibft"/false: KWin spawns nothing for the handoff to arrive.
    if kwinrc("VirtualKeyboardEnabled") != "true" {
        return false;
    }
    // The `ours()` test install.sh makes: the file's name, and an Exec
    // that runs this binary (matching inside a env-prefixed line too).
    let Some(exe) = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) else {
        return false;
    };
    let owned = std::path::Path::new(&im).file_name().is_some_and(|name| name == "pkboard.desktop")
        && std::fs::read_to_string(&im).is_ok_and(|text| {
            text.contains("X-KDE-Wayland-VirtualKeyboard=true") && text.lines().any(|line| line.starts_with("Exec=") && line.contains(&exe))
        });
    if !owned {
        return false;
    }
    for value in ["", im.as_str()] {
        let ok = std::process::Command::new("kwriteconfig6")
            .args(["--notify", "--file", "kwinrc", "--group", "Wayland", "--key", "InputMethod", value])
            .status()
            .is_ok_and(|status| status.success());
        if !ok {
            return false;
        }
        // KWin needs to see the key empty before the restore arrives.
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    true
}

/// A media row `url:` entry, through the desktop's open handler.
pub fn spawn_open(target: &str) {
    spawn_detached("xdg-open", &[target]);
}

/// A media row `app:` entry — a desktop-file id launched by the first
/// launcher on PATH that takes it.
pub fn spawn_app(id: &str) {
    let desktop = format!("{id}.desktop");
    for (program, args) in [
        ("gio", vec!["launch", desktop.as_str()]),
        ("gtk-launch", vec![id]),
        ("kioclient", vec!["exec", id]),
        ("kioclient5", vec!["exec", id]),
    ] {
        if spawn_detached(program, &args) {
            return;
        }
    }
    eprintln!("pkboard: no launcher found for app {id}");
}

#[cfg(test)]
mod tests {
    use super::settings_plugin_root;

    #[test]
    fn values_count_in_their_group_only() {
        let text = "[KDE]\nAnimationDurationFactor=0\n[Icons]\nTheme = breeze \n[KDE][x]\nOther=1\n";
        assert_eq!(super::value_in(text, "[KDE]", "AnimationDurationFactor").as_deref(), Some("0"));
        assert_eq!(super::value_in(text, "[Icons]", "Theme").as_deref(), Some("breeze"));
        assert_eq!((super::value_in(text, "[KDE]", "Theme"), super::value_in(text, "[KDE]", "Other")), (None, None));
    }

    #[test]
    fn the_settings_page_is_found_in_lib_and_lib64() {
        for lib in ["lib", "lib64"] {
            let home = std::env::temp_dir().join(format!("pkboard-kcm-{}-{lib}", std::process::id()));
            let root = home.join(".local").join(lib).join("plugins");
            let page = root.join("plasma/kcms/systemsettings");
            std::fs::create_dir_all(&page).unwrap();
            std::fs::write(page.join("kcm_pkboard.so"), "").unwrap();
            let found = settings_plugin_root(Some(home.clone()));
            std::fs::remove_dir_all(&home).unwrap();
            assert_eq!(found, Some(root));
        }
    }
}
