//! ~/.config/pkboard/config: simple `key = value` lines.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

use crate::render::Rgba;
use crate::theme;

/// The accent colour setting: `#rrggbb`, or None for the theme's own (written
/// as `theme`, and what anything unreadable means).
fn parse_accent(value: &str) -> Option<Rgba> {
    theme::parse_hex(value)
}

fn accent_name(accent: Option<Rgba>) -> String {
    accent.map_or_else(|| "theme".to_string(), theme::hex)
}

/// What a tap on a modifier does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModifierTap {
    /// Samsung-style: tap cycles off → one-shot → locked (Shift: caps) → off;
    /// long-press/right-click sends the modifier alone.
    #[default]
    Toggle,
    /// A tap sends the modifier alone (or turns a live one off);
    /// long-press/right-click cycles one-shot → locked → off.
    Classic,
}

impl ModifierTap {
    pub fn name(self) -> &'static str {
        match self {
            ModifierTap::Toggle => "toggle",
            ModifierTap::Classic => "classic",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [ModifierTap::Toggle, ModifierTap::Classic].into_iter().find(|t| t.name() == value)
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    /// The key area's width on an unsplit docked panel — `full` ignores it.
    pub dock_width: u32,
    /// The centred key area's horizontal nudge on the dock (from the move
    /// grip's sideways drag), remembered.
    pub dock_x: i32,
    /// `centered` keeps the key area `dock_width` wide inside the dock;
    /// `full` stretches it across the whole output.
    pub dock_layout: String,
    pub height: u32,
    pub opacity: f32,
    pub suggestions: bool,
    /// Learn from typing to rank suggestions (only while suggestions are on).
    pub learning: bool,
    /// The languages to suggest and swipe words in, such as `it,en`. `auto`
    /// goes by the desktop's settings (see `language_choice`).
    pub languages: String,
    /// Don't show which key is pressed while a password is typed.
    pub hide_password_keys: bool,
    pub function_row: bool,
    /// Show when a text field gets focus, and hide again when it loses it.
    pub auto_show: bool,
    /// With auto_show: only while KDE is in tablet mode.
    pub auto_show_tablet_only: bool,
    /// The switch on the tray icon: false keeps the keyboard from opening by
    /// itself. Like `kept` it is the keyboard's, not a setting.
    pub switched_on: bool,
    /// A theme's name, as `themes` knows it. Kept as written even while there
    /// is no such theme: its file may come back.
    pub theme: String,
    /// Replaces the theme's accent colour. None: the theme's own.
    pub accent: Option<Rgba>,
    /// The keyboard was opened on purpose or pinned, and stays until somebody
    /// closes it (see `opening`). `start_visible` in the file: it shows again at
    /// the next start.
    pub kept: bool,
    /// What a tap on a modifier does (see `ModifierTap`).
    pub modifier_tap: ModifierTap,
    /// Touch & hold alternates: keys get a corner hint naming the first
    /// long-press alternate not already on the board.
    pub hold_alternates: bool,
    /// `hold_alternates` also hints at glyphs the board already shows
    /// (the number row's digits and symbols), leading the popup with
    /// them. Off, hints only point at what a tap can't reach.
    pub symbol_hints: bool,
    /// The ?123 key and its symbols pane.
    pub symbols_enabled: bool,
    /// A bubble that shows the pressed key's glyph floating above it, except
    /// in passwords.
    pub key_preview: bool,
    /// An arrow's hold opens its nav-key popup (Home/End/PgUp/PgDn).
    /// Off: a held arrow keeps moving the cursor — Fn+arrow reaches nav
    /// either way. Was `arrow_nav`, on by default and written to every
    /// config, so the old name no longer counts as a choice.
    pub arrow_hold_nav: bool,
    /// Which symbols preset the ?123 pane shows (default/programming/cmd),
    /// or a `layouts/<name>.txt` of the user's own.
    pub symbols_preset: String,
    /// `fn` shows F1–F12; `media` shows the `function_row_keys` list.
    pub function_row_mode: String,
    /// Evdev key names (comma or space separated, `KEY_` prefix optional)
    /// that fill the `media` function row.
    pub function_row_keys: String,
    /// Numpad/email/URL panes come up on matching input fields.
    pub adaptive_layouts: bool,
    /// Rows split into left and right thumb clusters (a docked layout).
    pub split: bool,
    /// The thumb clusters' gap in split mode, in key units.
    pub split_gap: f32,
    /// Where the floating split's halves were dragged to (see
    /// `split::Place`): 0 is at the side edges, and at the bottom. Kept as
    /// asked for; a screen with less room only shows them closer.
    pub split_inset: i32,
    pub split_lift: i32,
    /// `floating` is a movable overlay; `docked` is a bottom panel KWin
    /// manages, like the lock-screen keyboard.
    pub mode: String,
    /// Shift one-shots at a field's start and after a sentence's ". ".
    pub auto_caps: bool,
    /// A second space right after a word types ". " instead.
    pub double_space_period: bool,
    /// Alt + digits stacks a Windows-style altcode (ANSI page with a
    /// leading zero, OEM page without, the Unicode point past 255).
    pub altcodes: bool,
    /// A long press on "." opens a punctuation cluster.
    pub punct_hold: bool,
    /// Holding the spacebar and sliding moves the text cursor.
    pub spacebar_cursor: bool,
    /// Milliseconds a key is held before it repeats.
    pub key_repeat_delay: u64,
    /// Milliseconds between repeats of a held key.
    pub key_repeat_interval: u64,
    /// Sliding left on Backspace deletes a word (Ctrl+Backspace).
    pub backspace_swipe: bool,
    /// Sliding from letter to letter types a word.
    pub swipe_typing: bool,
    /// A pen presses the normal keys, not only the strip, grips and menus.
    pub pen_typing: bool,
    /// The pen key in the strip opens a pane to write words on by hand.
    pub handwriting: bool,
    /// How long the pen is up before what was written is typed: long enough to
    /// go back and dot an "i", or to think of the next word.
    pub handwriting_pause_ms: u64,
    /// Read it with what the practice taught, if that is better.
    pub handwriting_learned: bool,
    /// The strip has a key to speak what to type. Downloads what that needs.
    pub voice: bool,
    /// What recognises the speech (see `voice::engines`).
    pub voice_engine: String,
    /// So long without a new word turns the microphone off, in seconds.
    pub voice_silence_s: u64,
    /// A click plays on each key press.
    pub key_sound: bool,
    /// The click's volume, 0-100.
    pub key_sound_volume: u32,
    /// A rumble plays on each key press.
    pub key_vibrate: bool,
    /// The rumble's length in milliseconds.
    pub key_vibrate_ms: u32,
    /// The modifiers a tap cycles (names, space or comma separated); a tap
    /// on the rest sends the modifier alone.
    pub tap_modifiers: String,
    /// Milliseconds Shift's second tap has to engage caps, before it turns off.
    pub caps_double_tap_ms: u64,
    /// Pixels a finger must slide before a swipe gesture registers.
    pub swipe_deadzone: u32,
    /// Pixels of left-slide on Backspace per deleted word.
    pub backspace_swipe_distance: u32,
    /// Sliding on the spacebar moves the cursor faster the farther it goes.
    pub spacebar_accel: bool,
    /// How much the spacebar slide accelerates, 0-10.
    pub spacebar_accel_level: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            x: 45,
            y: 45,
            width: 936,
            dock_width: 936,
            dock_x: 0,
            dock_layout: "centered".to_string(),
            height: 343,
            opacity: 0.88,
            suggestions: true,
            learning: true,
            languages: crate::language_choice::AUTOMATIC.to_string(),
            hide_password_keys: true,
            function_row: false,
            auto_show: true,
            auto_show_tablet_only: false,
            switched_on: true,
            theme: "dark".to_string(),
            accent: None,
            // Shown on first run; after that, it starts as it was left.
            kept: true,
            modifier_tap: ModifierTap::Toggle,
            hold_alternates: false,
            symbol_hints: false,
            symbols_enabled: true,
            key_preview: true,
            arrow_hold_nav: false,
            symbols_preset: "default".to_string(),
            function_row_mode: "media".to_string(),
            function_row_keys: crate::layout::MEDIA_ROW_DEFAULT.to_string(),
            adaptive_layouts: true,
            split: false,
            split_gap: crate::layout::SPLIT_GAP,
            split_inset: 0,
            split_lift: 0,
            mode: "floating".to_string(),
            auto_caps: true,
            double_space_period: true,
            altcodes: true,
            punct_hold: true,
            spacebar_cursor: true,
            key_repeat_delay: 400,
            key_repeat_interval: 100,
            backspace_swipe: true,
            swipe_typing: false,
            pen_typing: true,
            handwriting: false,
            handwriting_pause_ms: 900,
            handwriting_learned: true,
            voice: false,
            voice_engine: "tinyasr".into(),
            voice_silence_s: 10,
            key_sound: false,
            key_sound_volume: 50,
            key_vibrate: false,
            key_vibrate_ms: 20,
            tap_modifiers: "shift ctrl alt".to_string(),
            caps_double_tap_ms: 300,
            swipe_deadzone: 12,
            backspace_swipe_distance: 48,
            spacebar_accel: true,
            spacebar_accel_level: 3,
        }
    }
}

/// An XDG base directory: `value` if it is an absolute path, else
/// `default` under `home`. The spec says to ignore an empty or relative
/// value, as the installer does; an empty one used to mean the working
/// directory, where there is no word list.
fn xdg_dir(value: Option<std::ffi::OsString>, home: Option<std::ffi::OsString>, default: &str) -> PathBuf {
    value.map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(default))
}

fn xdg_config_home() -> PathBuf {
    xdg_dir(std::env::var_os("XDG_CONFIG_HOME"), std::env::var_os("HOME"), ".config")
}

/// The user's configuration folder, then the system's, most important first.
pub fn xdg_config_dirs() -> Vec<PathBuf> {
    let system = std::env::var_os("XDG_CONFIG_DIRS").filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    std::iter::once(xdg_config_home()).chain(std::env::split_paths(&system).filter(|dir| dir.is_absolute())).collect()
}

fn xdg_data_home() -> PathBuf {
    xdg_dir(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"), ".local/share")
}

pub fn config_dir() -> PathBuf {
    xdg_config_home().join("pkboard")
}

pub fn data_dir() -> PathBuf {
    xdg_data_home().join("pkboard")
}

/// True when running as the login screen's keyboard: `--greeter` or
/// `PKBOARD_GREETER=1` (the systemd drop-in sets it). Greeter mode reads
/// `/etc/pkboard/config`, ignores the user config, and writes
/// nothing — typing on a login screen is never recorded.
pub fn greeter() -> bool {
    static GREETER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *GREETER.get_or_init(|| std::env::var_os("PKBOARD_GREETER").is_some() || std::env::args().any(|arg| arg == "--greeter"))
}

/// Where system installs put shared files (words, layouts): install.sh
/// uses the /usr/local prefix, distribution packages /usr.
pub fn system_data_dirs() -> [PathBuf; 2] {
    [PathBuf::from("/usr/local/share/pkboard"), PathBuf::from("/usr/share/pkboard")]
}

/// Write via a temporary file and rename, so a crash or kill mid-write never
/// leaves a truncated file behind. Only the user can read it: learned words
/// say something about what was typed.
pub fn write_atomic(path: &std::path::Path, text: impl AsRef<[u8]>) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    // A leftover one could have wider permissions.
    let _ = fs::remove_file(&tmp);
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    file.write_all(text.as_ref())?;
    drop(file);
    fs::rename(&tmp, path)
}

/// Take away other users' access to a file, if it exists.
pub fn make_private(path: &std::path::Path) {
    if path.is_file() {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
}

impl Config {
    fn path() -> PathBuf {
        // The greeter has no per-user config: it reads admin defaults.
        // `PKBOARD_GREETER_CONFIG` names a file to use instead, for tests.
        if greeter() {
            return std::env::var_os("PKBOARD_GREETER_CONFIG").map_or_else(|| PathBuf::from("/etc/pkboard/config"), PathBuf::from);
        }
        config_dir().join("config")
    }

    pub fn load() -> Self {
        fs::read_to_string(Self::path()).map_or_else(|_| Config::default(), |text| Config::parse(&text))
    }

    fn parse(text: &str) -> Self {
        let mut config = Config::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "x" => config.x = value.parse().unwrap_or(config.x),
                "y" => config.y = value.parse().unwrap_or(config.y),
                "width" => config.width = value.parse().unwrap_or(config.width),
                "dock_width" => config.dock_width = value.parse().unwrap_or(config.dock_width),
                "dock_x" => config.dock_x = value.parse().unwrap_or(config.dock_x),
                "dock_layout" => config.dock_layout = value.to_string(),
                "height" => config.height = value.parse().unwrap_or(config.height),
                "opacity" => config.opacity = value.parse::<f32>().unwrap_or(config.opacity).clamp(0.3, 1.0),
                "suggestions" => config.suggestions = value == "true",
                "learning" => config.learning = value == "true",
                "languages" => config.languages = value.to_string(),
                "hide_password_keys" => config.hide_password_keys = value == "true",
                "function_row" => config.function_row = value == "true",
                "auto_show" => config.auto_show = value == "true",
                "auto_show_tablet_only" => config.auto_show_tablet_only = value == "true",
                // Damaged: on, or the keyboard would seem broken.
                "switched_on" => config.switched_on = value != "false",
                "theme" => config.theme = if value.is_empty() { "dark" } else { value }.to_string(),
                "accent" => config.accent = parse_accent(value),
                "start_visible" => config.kept = value == "true",
                "modifier_tap" => config.modifier_tap = ModifierTap::parse(value).unwrap_or(config.modifier_tap),
                "hold_alternates" | "hold_for_symbols" => config.hold_alternates = value == "true",
                "symbol_hints" => config.symbol_hints = value == "true",
                "symbols_enabled" => config.symbols_enabled = value == "true",
                "key_preview" => config.key_preview = value == "true",
                "arrow_hold_nav" => config.arrow_hold_nav = value == "true",
                "symbols_preset" => config.symbols_preset = value.to_string(),
                "function_row_mode" => config.function_row_mode = value.to_string(),
                "function_row_keys" => config.function_row_keys = value.to_string(),
                "adaptive_layouts" => config.adaptive_layouts = value == "true",
                "split" => config.split = value == "true",
                "split_gap" => config.split_gap = value.parse::<f32>().unwrap_or(config.split_gap).clamp(0.0, 8.0),
                "split_inset" => config.split_inset = value.parse().unwrap_or(config.split_inset),
                "split_lift" => config.split_lift = value.parse().unwrap_or(config.split_lift),
                "mode" => config.mode = value.to_string(),
                "auto_caps" => config.auto_caps = value == "true",
                "double_space_period" => config.double_space_period = value == "true",
                "altcodes" => config.altcodes = value == "true",
                "punct_hold" => config.punct_hold = value == "true",
                "spacebar_cursor" => config.spacebar_cursor = value == "true",
                "key_repeat_delay" => config.key_repeat_delay = value.parse().unwrap_or(config.key_repeat_delay),
                "key_repeat_interval" => config.key_repeat_interval = value.parse().unwrap_or(config.key_repeat_interval),
                "swipe_typing" => config.swipe_typing = value == "true",
                "pen_typing" => config.pen_typing = value == "true",
                "handwriting" => config.handwriting = value == "true",
                "handwriting_learned" => config.handwriting_learned = value == "true",
                "voice" => config.voice = value == "true",
                "voice_engine" => config.voice_engine = value.to_string(),
                "voice_silence_s" => config.voice_silence_s = value.parse().unwrap_or(config.voice_silence_s).clamp(3, 60),
                "handwriting_pause_ms" => {
                    config.handwriting_pause_ms = value.parse().unwrap_or(config.handwriting_pause_ms).clamp(500, 3000);
                }
                "backspace_swipe" => config.backspace_swipe = value == "true",
                "key_sound" => config.key_sound = value == "true",
                "key_sound_volume" => config.key_sound_volume = value.parse().unwrap_or(config.key_sound_volume),
                "key_vibrate" => config.key_vibrate = value == "true",
                "key_vibrate_ms" => config.key_vibrate_ms = value.parse().unwrap_or(config.key_vibrate_ms),
                "tap_modifiers" => config.tap_modifiers = value.to_string(),
                "caps_double_tap_ms" => config.caps_double_tap_ms = value.parse().unwrap_or(config.caps_double_tap_ms),
                "swipe_deadzone" => config.swipe_deadzone = value.parse().unwrap_or(config.swipe_deadzone),
                "backspace_swipe_distance" => config.backspace_swipe_distance = value.parse().unwrap_or(config.backspace_swipe_distance),
                "spacebar_accel" => config.spacebar_accel = value == "true",
                "spacebar_accel_level" => config.spacebar_accel_level = value.parse::<u32>().unwrap_or(config.spacebar_accel_level).min(10),
                _ => {}
            }
        }
        // A login screen never learns from what gets typed on it, and must
        // have a keyboard, also if its config is a copy of somebody's.
        if greeter() {
            config.learning = false;
            config.switched_on = true;
        }
        config
    }

    pub fn save(&self) {
        if greeter() || crate::upgrade::waits(&Self::path()) {
            return;
        }
        let _ = fs::create_dir_all(config_dir());
        let text = format!(
            "x = {}\ny = {}\nwidth = {}\ndock_width = {}\ndock_x = {}\nheight = {}\nopacity = {}\nsuggestions = {}\nlearning = {}\nlanguages = {}\nhide_password_keys = {}\nfunction_row = {}\nauto_show = {}\nauto_show_tablet_only = {}\nswitched_on = {}\ntheme = {}\naccent = {}\nstart_visible = {}\nmodifier_tap = {}\nhold_alternates = {}\nsymbol_hints = {}\nsymbols_enabled = {}\nkey_preview = {}\narrow_hold_nav = {}\nsymbols_preset = {}\nauto_caps = {}\ndouble_space_period = {}\npunct_hold = {}
altcodes = {}\nspacebar_cursor = {}\nkey_repeat_delay = {}\nkey_repeat_interval = {}\nbackspace_swipe = {}\nswipe_typing = {}\npen_typing = {}\nhandwriting = {}\nhandwriting_pause_ms = {}\nhandwriting_learned = {}\nvoice = {}\nvoice_engine = {}\nvoice_silence_s = {}\nkey_sound = {}\nkey_sound_volume = {}\nkey_vibrate = {}\nkey_vibrate_ms = {}\ntap_modifiers = {}\ncaps_double_tap_ms = {}\nswipe_deadzone = {}\nbackspace_swipe_distance = {}\nspacebar_accel = {}\nspacebar_accel_level = {}\nfunction_row_mode = {}\nfunction_row_keys = {}\nadaptive_layouts = {}\nsplit = {}\nsplit_gap = {}\nsplit_inset = {}\nsplit_lift = {}\nmode = {}\ndock_layout = {}\n",
            self.x,
            self.y,
            self.width,
            self.dock_width,
            self.dock_x,
            self.height,
            self.opacity,
            self.suggestions,
            self.learning,
            self.languages,
            self.hide_password_keys,
            self.function_row,
            self.auto_show,
            self.auto_show_tablet_only,
            self.switched_on,
            self.theme,
            accent_name(self.accent),
            self.kept,
            self.modifier_tap.name(),
            self.hold_alternates,
            self.symbol_hints,
            self.symbols_enabled,
            self.key_preview,
            self.arrow_hold_nav,
            self.symbols_preset,
            self.auto_caps,
            self.double_space_period,
            self.punct_hold,
            self.altcodes,
            self.spacebar_cursor,
            self.key_repeat_delay,
            self.key_repeat_interval,
            self.backspace_swipe,
            self.swipe_typing,
            self.pen_typing,
            self.handwriting,
            self.handwriting_pause_ms,
            self.handwriting_learned,
            self.voice,
            self.voice_engine,
            self.voice_silence_s,
            self.key_sound,
            self.key_sound_volume,
            self.key_vibrate,
            self.key_vibrate_ms,
            self.tap_modifiers,
            self.caps_double_tap_ms,
            self.swipe_deadzone,
            self.backspace_swipe_distance,
            self.spacebar_accel,
            self.spacebar_accel_level,
            self.function_row_mode,
            self.function_row_keys,
            self.adaptive_layouts,
            self.split,
            self.split_gap,
            self.split_inset,
            self.split_lift,
            self.mode,
            self.dock_layout,
        );
        if let Err(err) = write_atomic(&Self::path(), &text) {
            eprintln!("pkboard: could not save config: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_parse_back_and_bad_ones_mean_the_theme() {
        assert_eq!(parse_accent("#3dAEe9"), Some(Rgba(61, 174, 233, 255)));
        for name in ["#000000", "#ffcc00", "theme"] {
            assert_eq!(accent_name(parse_accent(name)), name);
        }
        for bad in ["", "#", "red", "3daee9", "#fff", "#+12345", "#12345g", "#11223344", "#ééé"] {
            assert_eq!(parse_accent(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_a_saved_false_switches_the_keyboard_off() {
        for (text, on) in [("", true), ("switched_on = false\n", false), ("switched_on = true\n", true), ("switched_on = \n", true)] {
            assert_eq!(Config::parse(text).switched_on, on, "{text:?}");
        }
    }

    #[test]
    fn the_handwriting_pause_has_limits() {
        for (value, ms) in [("0", 500), ("700", 700), ("99999", 3000), ("-1", 900), ("long", 900)] {
            assert_eq!(Config::parse(&format!("handwriting_pause_ms = {value}\n")).handwriting_pause_ms, ms, "{value}");
        }
    }

    #[test]
    fn an_empty_or_relative_xdg_dir_is_ignored() {
        let home = Some("/home/me".into());
        let dir = |value: Option<&str>| xdg_dir(value.map(Into::into), home.clone(), ".local/share");
        assert_eq!(dir(Some("/data")), PathBuf::from("/data"));
        for value in [None, Some(""), Some("data"), Some("./data")] {
            assert_eq!(dir(value), PathBuf::from("/home/me/.local/share"), "{value:?}");
        }
    }
}
