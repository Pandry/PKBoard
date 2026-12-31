//! System tray icon (StatusNotifierItem).

use std::sync::{Arc, Mutex, PoisonError};

use ksni::blocking::{Handle, TrayMethods};
use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::Msg;
use crate::opening::{Opening, Tap};
use crate::tray_icon::TrayIcon;

/// What the icon and its menu show.
#[derive(Clone, Copy, PartialEq)]
pub struct State {
    pub visible: bool,
    pub opening: Opening,
    /// Opened on purpose: it stays until somebody closes it.
    pub kept: bool,
}

struct Tray {
    state: State,
    icon: TrayIcon,
    tx: Sender<Msg>,
}

/// The icon, as the app holds it.
pub struct Icon {
    handle: Handle<Tray>,
    latest: Arc<Mutex<State>>,
}

impl Icon {
    pub fn update(&self, state: State) {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = state;
        // ksni's blocking update() waits for the D-Bus round-trip; don't
        // stall the Wayland event loop on it. Two of these can overtake each
        // other, so each shows what is latest when its turn comes.
        let (handle, latest) = (self.handle.clone(), self.latest.clone());
        std::thread::spawn(move || {
            handle.update(move |tray| tray.state = *latest.lock().unwrap_or_else(PoisonError::into_inner));
        });
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "pkboard".into()
    }
    fn title(&self) -> String {
        if self.state.opening.is_off() { "PKBoard (off)" } else { "PKBoard" }.into()
    }
    fn icon_name(&self) -> String {
        self.icon.name(self.state.opening.is_off())
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.pixmaps(self.state.opening.is_off())
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let opening = self.state.opening;
        let description = match (opening.tap(), opening.is_off()) {
            (Tap::Switch, false) => "Opens when you touch a text field. Tap to turn that off.",
            (Tap::Switch, true) => "Doesn't open by itself. Tap to turn that on again.",
            (Tap::ShowOrHide, false) => "Tap to show or hide the keyboard.",
            (Tap::ShowOrHide, true) => "Doesn't open by itself. Tap to show or hide it.",
        };
        ksni::ToolTip { title: self.title(), description: description.into(), ..Default::default() }
    }
    /// The keyboard sits on the overlay layer, above Kickoff and fullscreen
    /// windows, which also puts it over this menu: the app drops it below
    /// the menu (see `Msg::TrayMenuOpened`).
    fn menu_about_to_show(&mut self) {
        let _ = self.tx.send(Msg::TrayMenuOpened);
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(Msg::TrayTap);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            // In words, as a finger never sees the tooltip.
            StandardItem {
                label: if self.state.opening.is_off() { "Off: doesn't open by itself" } else { "On: opens at text fields" }.into(),
                enabled: false,
                visible: self.state.opening.has_switch(),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: if self.state.visible { "Hide" } else { "Show" }.into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::Toggle);
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Open by itself at text fields".into(),
                checked: !self.state.opening.is_off(),
                visible: self.state.opening.has_switch(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::SwitchOpening);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Settings…".into(),
                icon_name: "configure".into(),
                activate: Box::new(|_| crate::kde::open_settings(None)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "About".into(),
                icon_name: "help-about".into(),
                activate: Box::new(|tray: &mut Self| show_about(&tray.tx, tray.state)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn(tx: Sender<Msg>, state: State) -> Option<Icon> {
    // KWin starts us before kded6 owns the StatusNotifierWatcher at login;
    // wait for it to appear instead of giving up on the icon.
    let tray = Tray { state, icon: TrayIcon::new(), tx };
    match tray.assume_sni_available(true).spawn() {
        Ok(handle) => Some(Icon { handle, latest: Arc::new(Mutex::new(state)) }),
        Err(err) => {
            eprintln!("pkboard: no tray icon ({err})");
            None
        }
    }
}

const ABOUT_HTML: &str = concat!(
    "<h3>PKBoard ",
    env!("CARGO_PKG_VERSION"),
    "</h3><p>",
    env!("CARGO_PKG_DESCRIPTION"),
    ".</p><p>A fork of NebulaKeys, itself a fork of PointKeys.<br>Copyright © 2026 GraphicHealer and dlnkd. MIT License.</p>",
    "<p><small>Word list: FrequencyWords by Hermit Dave, CC BY-SA 4.0.<br>",
    "Next words: Tatoeba, CC BY 2.0 FR; OpenAssistant Conversations, Apache 2.0; Common Voice, CC0.<br>",
    "Inspired by vboard by mdev588 and Archisman Panigrahi.</small></p>",
);

const ABOUT_TEXT: &str = concat!(
    env!("CARGO_PKG_DESCRIPTION"),
    ".\n",
    env!("CARGO_PKG_REPOSITORY"),
    "\nA fork of NebulaKeys, itself a fork of PointKeys.\nCopyright © 2026 GraphicHealer and dlnkd. MIT License.",
    "\nWord list: FrequencyWords by Hermit Dave, CC BY-SA 4.0.",
    "\nNext words: Tatoeba, CC BY 2.0 FR; OpenAssistant Conversations, Apache 2.0; Common Voice, CC0.",
    "\nInspired by vboard by mdev588 and Archisman Panigrahi.",
);

/// KDE's kdialog draws the About box, so PKBoard needs no window code of
/// its own; it ships with Plasma. Without it, fall back to a notification.
/// Its message box doesn't open links, so the project page gets its own button.
/// The keyboard sits on the overlay layer, above every window, so it steps
/// aside while the dialog is open.
fn show_about(tx: &Sender<Msg>, state: State) {
    let child = std::process::Command::new("kdialog")
        .args(["--title", "About PKBoard", "--icon", "input-keyboard-virtual"])
        .args(["--yes-label", "Project page", "--no-label", "Close", "--yesno", ABOUT_HTML])
        .spawn();
    match child {
        Ok(mut child) => {
            if state.visible {
                let _ = tx.send(Msg::Hide);
            }
            let tx = tx.clone();
            std::thread::spawn(move || {
                let open_page = child.wait().is_ok_and(|status| status.success());
                if state.visible {
                    let _ = tx.send(Msg::ShowAgain(state));
                }
                // xdg-open can stay until the browser it started exits.
                if open_page {
                    let _ = std::process::Command::new("xdg-open").arg(env!("CARGO_PKG_REPOSITORY")).status();
                }
            });
        }
        Err(_) => crate::kde::notify(concat!("PKBoard ", env!("CARGO_PKG_VERSION")), ABOUT_TEXT),
    }
}
