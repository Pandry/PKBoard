//! Colour palettes: the built-in themes, one made from the desktop's KDE
//! colour scheme (the "Match system theme" option), and the user's accent
//! colour on top of any of them.

use std::collections::HashMap;

use crate::render::Rgba;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Rgba,
    pub key: Rgba,
    pub key_special: Rgba,
    pub key_hover: Rgba,
    pub key_pressed: Rgba,
    pub accent: Rgba,
    pub command: Rgba,
    /// Positive (green): the Super shortcut hints.
    pub positive: Rgba,
    /// Neutral (amber): the Alt modifier's colour.
    pub notice: Rgba,
    /// Layer (purple): the Fn modifier's colour.
    pub layer: Rgba,
    pub text: Rgba,
    pub text_dim: Rgba,
    pub suggestion: Rgba,
    /// Text on accent-coloured keys (active Shift, the open pane).
    pub on_accent: Rgba,
    /// Text on the other modifiers' colours. Apart from `on_accent`, so an
    /// accent that needs black text doesn't put it on Ctrl's red too.
    pub on_modifier: Rgba,
    /// The waves behind the keys while the microphone listens.
    pub waves: Ring,
}

/// A few colours that run into each other, the last into the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    colours: [Rgba; Ring::MOST],
    count: usize,
}

impl Ring {
    /// More would be too narrow to tell apart.
    pub const MOST: usize = 8;

    /// None if there are too many, or none.
    pub const fn new(given: &[Rgba]) -> Option<Ring> {
        if given.is_empty() || given.len() > Ring::MOST {
            return None;
        }
        let mut ring = Ring { colours: [given[0]; Ring::MOST], count: given.len() };
        let mut i = 0;
        while i < given.len() {
            ring.colours[i] = given[i];
            i += 1;
        }
        Some(ring)
    }

    pub fn colours(&self) -> &[Rgba] {
        &self.colours[..self.count]
    }
}

pub const RAINBOW: Ring = Ring::new(&[
    Rgba(255, 77, 94, 255),
    Rgba(255, 159, 56, 255),
    Rgba(250, 220, 70, 255),
    Rgba(76, 217, 128, 255),
    Rgba(56, 196, 250, 255),
    Rgba(96, 120, 255, 255),
    Rgba(200, 92, 246, 255),
])
.unwrap();

pub const DARK: Palette = Palette {
    bg: Rgba(18, 22, 29, 255),
    key: Rgba(46, 54, 68, 255),
    key_special: Rgba(36, 43, 55, 255),
    key_hover: Rgba(62, 72, 90, 255),
    key_pressed: Rgba(88, 101, 126, 255),
    accent: Rgba(61, 123, 217, 255),
    command: Rgba(194, 40, 40, 255),
    positive: Rgba(90, 200, 125, 255),
    notice: Rgba(200, 110, 30, 255),
    layer: Rgba(158, 96, 214, 255),
    text: Rgba(236, 240, 246, 255),
    text_dim: Rgba(150, 160, 176, 255),
    suggestion: Rgba(30, 36, 47, 255),
    on_accent: Rgba(255, 255, 255, 255),
    on_modifier: Rgba(255, 255, 255, 255),
    waves: RAINBOW,
};

pub const LIGHT: Palette = Palette {
    bg: Rgba(218, 223, 231, 255),
    key: Rgba(252, 253, 255, 255),
    key_special: Rgba(236, 240, 245, 255),
    key_hover: Rgba(228, 236, 248, 255),
    key_pressed: Rgba(196, 211, 235, 255),
    accent: Rgba(46, 108, 204, 255),
    command: Rgba(194, 40, 40, 255),
    positive: Rgba(25, 145, 75, 255),
    notice: Rgba(185, 95, 15, 255),
    layer: Rgba(130, 80, 190, 255),
    text: Rgba(28, 33, 41, 255),
    text_dim: Rgba(98, 108, 124, 255),
    suggestion: Rgba(232, 236, 242, 255),
    on_accent: Rgba(255, 255, 255, 255),
    on_modifier: Rgba(255, 255, 255, 255),
    waves: RAINBOW,
};

/// A built-in theme. Adding one takes an entry in `BUILT_IN`: the settings page
/// asks the program for the list.
#[derive(Debug, PartialEq)]
pub struct Theme {
    /// As the config file and `--render-png` spell it.
    pub name: &'static str,
    /// The name for people.
    pub title: &'static str,
    pub palette: Palette,
}

pub static BUILT_IN: &[Theme] = &[
    Theme { name: "dark", title: "Dark", palette: DARK },
    Theme { name: "light", title: "Light", palette: LIGHT },
    // Pure black, so an OLED screen's pixels stay off between the keys.
    Theme {
        name: "black",
        title: "Black (OLED)",
        palette: Palette {
            bg: Rgba(0, 0, 0, 255),
            key: Rgba(30, 30, 32, 255),
            key_special: Rgba(20, 20, 22, 255),
            key_hover: Rgba(46, 46, 50, 255),
            key_pressed: Rgba(70, 70, 76, 255),
            accent: Rgba(94, 196, 204, 255),
            command: Rgba(240, 112, 112, 255),
            positive: Rgba(104, 204, 134, 255),
            notice: Rgba(232, 160, 76, 255),
            layer: Rgba(188, 144, 240, 255),
            text: Rgba(232, 232, 234, 255),
            text_dim: Rgba(156, 156, 162, 255),
            suggestion: Rgba(12, 12, 14, 255),
            on_accent: Rgba(0, 0, 0, 255),
            on_modifier: Rgba(0, 0, 0, 255),
            waves: RAINBOW,
        },
    },
    // Every text at 7:1 or more, hints and dim text included.
    Theme {
        name: "high-contrast",
        title: "High contrast",
        palette: Palette {
            bg: Rgba(0, 0, 0, 255),
            key: Rgba(52, 52, 52, 255),
            key_special: Rgba(40, 40, 40, 255),
            key_hover: Rgba(66, 66, 66, 255),
            key_pressed: Rgba(0, 64, 132, 255),
            accent: Rgba(255, 221, 0, 255),
            command: Rgba(255, 206, 206, 255),
            positive: Rgba(130, 244, 160, 255),
            notice: Rgba(255, 184, 92, 255),
            layer: Rgba(224, 190, 255, 255),
            text: Rgba(255, 255, 255, 255),
            text_dim: Rgba(222, 222, 222, 255),
            suggestion: Rgba(24, 24, 24, 255),
            on_accent: Rgba(0, 0, 0, 255),
            on_modifier: Rgba(0, 0, 0, 255),
            waves: RAINBOW,
        },
    },
    // Warm and light.
    Theme {
        name: "sand",
        title: "Sand",
        palette: Palette {
            bg: Rgba(222, 205, 178, 255),
            key: Rgba(253, 247, 235, 255),
            key_special: Rgba(242, 231, 211, 255),
            key_hover: Rgba(247, 233, 206, 255),
            key_pressed: Rgba(236, 208, 164, 255),
            accent: Rgba(168, 72, 30, 255),
            command: Rgba(172, 34, 44, 255),
            positive: Rgba(38, 112, 58, 255),
            notice: Rgba(138, 84, 0, 255),
            layer: Rgba(118, 68, 150, 255),
            text: Rgba(56, 40, 26, 255),
            text_dim: Rgba(116, 94, 70, 255),
            suggestion: Rgba(235, 222, 199, 255),
            on_accent: Rgba(255, 255, 255, 255),
            on_modifier: Rgba(255, 255, 255, 255),
            waves: RAINBOW,
        },
    },
    // Pink and light.
    Theme {
        name: "rose",
        title: "Rose",
        palette: Palette {
            bg: Rgba(240, 204, 214, 255),
            key: Rgba(255, 248, 250, 255),
            key_special: Rgba(250, 232, 237, 255),
            key_hover: Rgba(253, 228, 236, 255),
            key_pressed: Rgba(246, 196, 212, 255),
            accent: Rgba(184, 40, 98, 255),
            command: Rgba(166, 42, 20, 255),
            positive: Rgba(20, 114, 84, 255),
            notice: Rgba(140, 80, 10, 255),
            layer: Rgba(108, 72, 176, 255),
            text: Rgba(66, 24, 40, 255),
            text_dim: Rgba(130, 82, 100, 255),
            suggestion: Rgba(247, 222, 229, 255),
            on_accent: Rgba(255, 255, 255, 255),
            on_modifier: Rgba(255, 255, 255, 255),
            waves: RAINBOW,
        },
    },
    // Dark green.
    Theme {
        name: "forest",
        title: "Forest",
        palette: Palette {
            bg: Rgba(14, 28, 21, 255),
            key: Rgba(36, 62, 48, 255),
            key_special: Rgba(27, 48, 37, 255),
            key_hover: Rgba(48, 80, 62, 255),
            key_pressed: Rgba(66, 104, 82, 255),
            accent: Rgba(232, 190, 84, 255),
            command: Rgba(248, 140, 118, 255),
            positive: Rgba(126, 220, 140, 255),
            notice: Rgba(240, 166, 90, 255),
            layer: Rgba(200, 166, 240, 255),
            text: Rgba(234, 244, 234, 255),
            text_dim: Rgba(162, 186, 168, 255),
            suggestion: Rgba(20, 38, 29, 255),
            on_accent: Rgba(20, 24, 12, 255),
            on_modifier: Rgba(14, 24, 18, 255),
            waves: RAINBOW,
        },
    },
    // Dark purple.
    Theme {
        name: "dusk",
        title: "Dusk",
        palette: Palette {
            bg: Rgba(28, 18, 44, 255),
            key: Rgba(62, 44, 90, 255),
            key_special: Rgba(48, 34, 72, 255),
            key_hover: Rgba(80, 58, 114, 255),
            key_pressed: Rgba(106, 78, 146, 255),
            accent: Rgba(255, 142, 178, 255),
            command: Rgba(255, 136, 124, 255),
            positive: Rgba(122, 218, 170, 255),
            notice: Rgba(250, 176, 96, 255),
            layer: Rgba(196, 170, 255, 255),
            text: Rgba(244, 236, 252, 255),
            text_dim: Rgba(184, 168, 206, 255),
            suggestion: Rgba(38, 25, 58, 255),
            on_accent: Rgba(36, 14, 34, 255),
            on_modifier: Rgba(30, 16, 42, 255),
            waves: RAINBOW,
        },
    },
];

pub fn built_in(name: &str) -> Option<&'static Theme> {
    BUILT_IN.iter().find(|theme| theme.name == name)
}

/// How far an accent must stand out from the keys (contrast ratio): enough to
/// see that Shift is on, without changing a colour that already shows.
const ACCENT_MIN: f32 = 1.5;

/// How much of what is behind them keys may hide, the least first.
const THINNEST: [f32; 7] = [0.66, 0.71, 0.76, 0.81, 0.86, 0.91, 0.96];

impl Palette {
    /// This palette with the user's accent colour. One too close to the keys
    /// to be seen on them moves towards the text colour until it shows.
    pub fn with_accent(self, accent: Rgba) -> Palette {
        let shows = |c: Rgba| [self.key, self.key_special, self.suggestion].iter().all(|&under| contrast(c, under) >= ACCENT_MIN);
        let accent = (0..=20).map(|step| mix(accent, self.text, step as f32 / 20.0)).find(|&c| shows(c)).unwrap_or(self.text);
        Palette { accent, on_accent: readable(self.on_accent, accent), ..self }
    }

    /// This palette with keys, and a strip's colour, that let the waves behind
    /// them through, as far as the text on them can bear it. `panel` is what the
    /// waves are on: the desktop may show through that.
    pub fn over_waves(self, panel: Rgba) -> OverWaves {
        // Any desktop is between these two.
        let bare = [Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255)].map(|desktop| mix(desktop, panel, f32::from(panel.3) / 255.0));
        let behind = [self.waves.colours(), &bare].concat();
        let looks = |fill: Rgba, alpha: f32| -> Vec<Rgba> { behind.iter().map(|&under| mix(under, fill, alpha)).collect() };
        // A theme made for contrast keeps more of it.
        let clear = reads_on(self.text_dim, &[self.key, self.key_special, self.suggestion], 7.0);
        let enough = if clear { 7.0 } else { 4.5 };
        let thin = |fill: Rgba| {
            let least = contrast(self.text, fill).min(enough);
            let alpha = THINNEST.into_iter().find(|&alpha| reads_on(self.text, &looks(fill, alpha), least)).unwrap_or(1.0);
            (Rgba(fill.0, fill.1, fill.2, (alpha * 255.0) as u8), Look { solid: fill, looks: looks(fill, alpha) })
        };
        let ((key, on_key), (key_special, on_special), (suggestion, on_strip)) =
            (thin(self.key), thin(self.key_special), thin(self.suggestion));
        let mut over =
            OverWaves { palette: Palette { key, key_special, suggestion, ..self }, fills: [on_key, on_special, on_strip], enough };
        over.palette.text_dim = over.readable(self.text_dim);
        over
    }
}

/// The colours to use where the waves are behind the keys.
pub struct OverWaves {
    pub palette: Palette,
    fills: [Look; 3],
    /// A contrast that everybody can read. Text that has less without the
    /// waves keeps what it has.
    enough: f32,
}

/// How a key looks without the waves, and with whatever may be behind it.
struct Look {
    solid: Rgba,
    looks: Vec<Rgba>,
}

impl OverWaves {
    /// `colour`, for something small on a key: nearer to the text's if it would
    /// be harder to read than without the waves.
    pub fn readable(&self, colour: Rgba) -> Rgba {
        let reads = |c: Rgba| self.fills.iter().all(|fill| reads_on(c, &fill.looks, contrast(colour, fill.solid).min(self.enough)));
        (0..=20).map(|step| mix(colour, self.palette.text, step as f32 / 20.0)).find(|&c| reads(c)).unwrap_or(self.palette.text)
    }
}

/// KDE colour scheme values as the desktop portal gives them: the key is
/// "Group/Key" (for example "Button/BackgroundNormal"), the value "r,g,b".
pub type Scheme = HashMap<String, String>;

/// Build a palette from a KDE colour scheme. None if the scheme lacks the
/// colours it needs (not KDE, or the portal doesn't expose kdeglobals).
pub fn from_kde(scheme: &Scheme) -> Option<Palette> {
    let get = |name: &str| scheme.get(name).and_then(|value| parse_rgb(value));
    let bg = get("Window/BackgroundNormal")?;
    let key = get("Button/BackgroundNormal")?;
    let text = get("Button/ForegroundNormal")?;
    let text_dim = get("Button/ForegroundInactive").unwrap_or_else(|| mix(text, key, 0.4));
    let hover = get("Button/DecorationHover").unwrap_or(text);
    let accent = get("Selection/BackgroundNormal").unwrap_or(hover);
    let on_accent = get("Selection/ForegroundNormal").unwrap_or_else(|| best_text(accent));
    let negative = get("Button/ForegroundNegative").unwrap_or(DARK.command);

    // Keys must stand out from the panel. If the scheme puts them too close,
    // change the panel, not the keys, so buttons keep the scheme's colour.
    let (bg, key) = separate(bg, key, 1.25);
    let text = readable(text, key);
    let text_dim = readable_at(text_dim, key, 2.5, text);
    let on_accent = readable(on_accent, accent);
    // The armed-Ctrl/Alt/Super colour; keep the built-in red if the scheme's
    // negative colour can't carry the accent text.
    // (The built-in red is at least 3:1 against both black and white.)
    let command = if contrast(on_accent, negative) >= 3.0 { negative } else { DARK.command };
    let positive = readable_at(get("Button/ForegroundPositive").unwrap_or(DARK.positive), key, 2.5, DARK.positive);
    // Alt's colour: the scheme's neutral is a foreground colour — often a
    // bright amber — so darken it until it can carry the accent text.
    let notice = fill_for(on_accent, get("Button/ForegroundNeutral").unwrap_or(DARK.notice), DARK.notice);
    // Fn's colour: no KDE role maps to it — the built-in purple, darkened
    // until it can carry the accent text.
    let layer = fill_for(on_accent, DARK.layer, DARK.layer);

    Some(Palette {
        bg,
        key,
        key_special: mix(key, bg, 0.4),
        key_hover: mix(key, hover, 0.2),
        key_pressed: mix(key, accent, 0.45),
        accent,
        command,
        positive,
        notice,
        layer,
        text,
        text_dim,
        suggestion: mix(bg, key, 0.35),
        on_accent,
        on_modifier: on_accent,
        waves: RAINBOW,
    })
}

/// `#rrggbb`, as the config and theme files write colours.
pub fn parse_hex(value: &str) -> Option<Rgba> {
    let hex = value.strip_prefix('#').filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some(Rgba(r, g, b, 255))
}

pub fn hex(Rgba(r, g, b, _): Rgba) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// "r,g,b" (KDE's format; a fourth alpha value is ignored).
fn parse_rgb(value: &str) -> Option<Rgba> {
    let mut parts = value.split(',').map(|p| p.trim().parse::<u8>());
    let (r, g, b) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    Some(Rgba(r, g, b, 255))
}

/// `a` moved towards `b` by `t` (0 = a, 1 = b).
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), 255)
}

/// WCAG relative luminance.
fn luminance(c: Rgba) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// WCAG contrast ratio, 1 to 21.
fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn is_dark(c: Rgba) -> bool {
    luminance(c) < 0.18
}

/// Black or white, whichever reads better on `bg`.
fn best_text(bg: Rgba) -> Rgba {
    if is_dark(bg) { Rgba(255, 255, 255, 255) } else { Rgba(0, 0, 0, 255) }
}

/// Panel and key colours with a contrast of at least `min`: the panel moves
/// away from the key (darker if the key is the lighter one, else lighter);
/// only if the panel runs out of room does the key move too.
fn separate(bg: Rgba, key: Rgba, min: f32) -> (Rgba, Rgba) {
    const BLACK: Rgba = Rgba(0, 0, 0, 255);
    const WHITE: Rgba = Rgba(255, 255, 255, 255);
    let key_lighter = luminance(key) >= luminance(bg);
    let (bg_end, key_end) = if key_lighter { (BLACK, WHITE) } else { (WHITE, BLACK) };
    let push = |c: Rgba, end: Rgba, other: Rgba| {
        let mut t = 0.0;
        let mut out = c;
        while contrast(out, other) < min && t < 1.0 {
            t += 0.05;
            out = mix(c, end, t);
        }
        out
    };
    let bg = push(bg, bg_end, key);
    let key = push(key, key_end, bg);
    (bg, key)
}

/// Text colour `c` on `bg`, or black/white if `c` is hard to read (below 4.5:1).
fn readable(c: Rgba, bg: Rgba) -> Rgba {
    if contrast(c, bg) >= 4.5 { c } else { best_text(bg) }
}

/// Whether text in `c` can be read (at least `min`) on every one of `fills`.
pub fn reads_on(c: Rgba, fills: &[Rgba], min: f32) -> bool {
    fills.iter().all(|&fill| contrast(c, fill) >= min)
}

/// Text colour `c` for all of `fills`, or black or white if it is hard to read
/// (below `min`) on one: whichever does best on its worst.
pub fn legible(c: Rgba, fills: &[Rgba], min: f32) -> Rgba {
    if reads_on(c, fills, min) {
        return c;
    }
    let worst = |text: Rgba| fills.iter().map(|&fill| contrast(text, fill)).fold(f32::INFINITY, f32::min);
    let (black, white) = (Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255));
    [c, black, white].into_iter().max_by(|&a, &b| worst(a).total_cmp(&worst(b))).unwrap_or(c)
}

/// Like `readable` with a lower bar, falling back to `fallback`.
fn readable_at(c: Rgba, bg: Rgba, min: f32, fallback: Rgba) -> Rgba {
    if contrast(c, bg) >= min { c } else { fallback }
}

/// `c` as a fill `text` can sit on: darkened in steps until the contrast
/// holds, keeping the scheme's hue; `fallback` if it never gets there.
fn fill_for(text: Rgba, c: Rgba, fallback: Rgba) -> Rgba {
    let mut c = c;
    for _ in 0..20 {
        if contrast(text, c) >= 3.0 {
            return c;
        }
        c = mix(c, Rgba(0, 0, 0, 255), 0.15);
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheme(pairs: &[(&str, &str)]) -> Scheme {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// Breeze Dark, as Plasma 6 writes it to kdeglobals.
    fn breeze_dark() -> Scheme {
        scheme(&[
            ("Window/BackgroundNormal", "32,35,38"),
            ("Button/BackgroundNormal", "41,44,48"),
            ("Button/ForegroundNormal", "252,252,252"),
            ("Button/ForegroundInactive", "161,169,177"),
            ("Button/DecorationHover", "61,174,233"),
            ("Button/ForegroundNegative", "218,68,83"),
            ("Selection/BackgroundNormal", "61,174,233"),
            ("Selection/ForegroundNormal", "252,252,252"),
        ])
    }

    #[test]
    fn needs_kde_colours() {
        assert_eq!(from_kde(&Scheme::new()), None);
        assert_eq!(from_kde(&scheme(&[("Window/BackgroundNormal", "1,2,3")])), None);
    }

    #[test]
    fn parses_kde_values() {
        assert_eq!(parse_rgb("61,174,233"), Some(Rgba(61, 174, 233, 255)));
        assert_eq!(parse_rgb(" 1, 2, 3, 128"), Some(Rgba(1, 2, 3, 255)));
        assert_eq!(parse_rgb("#3daee9"), None);
        assert_eq!(parse_rgb("1,2"), None);
    }

    #[test]
    fn uses_the_scheme_colours() {
        let p = from_kde(&breeze_dark()).unwrap();
        assert_eq!(p.key, Rgba(41, 44, 48, 255));
        assert_eq!(p.accent, Rgba(61, 174, 233, 255));
        assert_eq!(p.text, Rgba(252, 252, 252, 255));
        assert_eq!(p.text_dim, Rgba(161, 169, 177, 255));
    }

    #[test]
    fn keys_stand_out_from_the_panel() {
        // Breeze Dark's buttons are barely lighter than its windows: the panel
        // gets darker and the keys keep the scheme's colour.
        let p = from_kde(&breeze_dark()).unwrap();
        assert!(contrast(p.key, p.bg) >= 1.25);
        assert_eq!(p.key, Rgba(41, 44, 48, 255));
        assert!(luminance(p.bg) < luminance(Rgba(32, 35, 38, 255)));
        // Breeze Light: white buttons on a light gray window.
        let light = scheme(&[
            ("Window/BackgroundNormal", "239,240,241"),
            ("Button/BackgroundNormal", "252,252,252"),
            ("Button/ForegroundNormal", "35,38,41"),
        ]);
        let p = from_kde(&light).unwrap();
        assert!(contrast(p.key, p.bg) >= 1.25);
        assert_eq!(p.key, Rgba(252, 252, 252, 255));
        // A black-on-black scheme has no room to darken the panel: the keys move.
        let black = scheme(&[
            ("Window/BackgroundNormal", "0,0,0"),
            ("Button/BackgroundNormal", "0,0,0"),
            ("Button/ForegroundNormal", "255,255,255"),
        ]);
        let p = from_kde(&black).unwrap();
        assert!(contrast(p.key, p.bg) >= 1.25);
    }

    #[test]
    fn text_stays_readable() {
        // A broken scheme: text the same colour as the keys.
        let bad = scheme(&[
            ("Window/BackgroundNormal", "20,20,20"),
            ("Button/BackgroundNormal", "80,80,80"),
            ("Button/ForegroundNormal", "80,80,80"),
            ("Button/ForegroundInactive", "80,80,80"),
            ("Selection/BackgroundNormal", "200,200,200"),
            ("Selection/ForegroundNormal", "200,200,200"),
            ("Button/ForegroundNegative", "200,200,200"),
        ]);
        let p = from_kde(&bad).unwrap();
        assert!(contrast(p.text, p.key) >= 4.5);
        assert!(contrast(p.text_dim, p.key) >= 2.5);
        assert!(contrast(p.on_accent, p.accent) >= 4.5);
        assert!(contrast(p.on_accent, p.command) >= 3.0);
    }

    fn new_themes() -> impl Iterator<Item = &'static Theme> {
        BUILT_IN.iter().filter(|theme| !matches!(theme.name, "dark" | "light"))
    }

    fn check(name: &str, what: &str, text: Rgba, under: Rgba, min: f32) {
        let ratio = contrast(text, under);
        assert!(ratio >= min, "{name}: {what} is {ratio:.2}:1, needs {min}:1");
    }

    #[test]
    fn built_in_themes_are_readable() {
        for Theme { name, palette: p, .. } in BUILT_IN {
            for (what, under) in [
                ("text on a key", p.key),
                ("text on a special key", p.key_special),
                ("text on a hovered key", p.key_hover),
                ("text on a pressed key", p.key_pressed),
                ("text on the strip and menus", p.suggestion),
            ] {
                check(name, what, p.text, under, 4.5);
            }
            // Dim text is the layout's name, hints and headings, never the
            // only sign of what a key does: 3:1, as WCAG asks of large text.
            for (what, under) in [("dim text on a key", p.key), ("dim text on the strip", p.suggestion), ("dim text on the panel", p.bg)] {
                check(name, what, p.text_dim, under, 3.0);
            }
            check(name, "text on the accent", p.on_accent, p.accent, 3.0);
            assert!(contrast(p.key, p.bg) >= 1.2, "{name}: keys don't stand out from the panel");
        }
    }

    /// Dark and light keep their first colours, whose white on the green
    /// Super key is below this. Themes since then have no such exception.
    #[test]
    fn new_themes_are_readable_on_every_colour() {
        for Theme { name, palette: p, .. } in new_themes() {
            check(name, "text on the accent", p.on_accent, p.accent, 4.5);
            check(name, "dim text on a key", p.text_dim, p.key, 4.5);
            for (what, colour) in [("Ctrl", p.command), ("Super", p.positive), ("Alt", p.notice), ("Fn", p.layer)] {
                check(name, what, p.on_modifier, colour, 4.5);
                assert!(contrast(colour, p.key_special) >= ACCENT_MIN, "{name}: {what} doesn't show when on");
            }
            // Ctrl's and Super's colours also write the corner hints.
            check(name, "Ctrl's hints", p.command, p.key, 4.5);
            check(name, "Super's hints", p.positive, p.key, 4.5);
            assert_eq!(p.with_accent(p.accent), *p, "{name}: its own accent doesn't stand out");
        }
    }

    #[test]
    fn high_contrast_keeps_its_promise() {
        let Theme { name, palette: p, .. } = BUILT_IN.iter().find(|theme| theme.name == "high-contrast").unwrap();
        // Everything written on keys: labels, dim text, Ctrl's and Super's hints.
        for under in [p.key, p.key_special, p.key_hover, p.key_pressed] {
            for (what, text) in [("text", p.text), ("dim text", p.text_dim), ("Ctrl's hints", p.command), ("Super's hints", p.positive)] {
                check(name, what, text, under, 7.0);
            }
        }
        for under in [p.suggestion, p.bg] {
            check(name, "text off the keys", p.text, under, 7.0);
            check(name, "dim text off the keys", p.text_dim, under, 7.0);
        }
        check(name, "text on the accent", p.on_accent, p.accent, 7.0);
        for (what, colour) in [("Ctrl", p.command), ("Super", p.positive), ("Alt", p.notice), ("Fn", p.layer)] {
            check(name, what, p.on_modifier, colour, 7.0);
        }
    }

    #[test]
    fn any_accent_is_readable_and_shows() {
        let kde = from_kde(&breeze_dark()).unwrap();
        for p in BUILT_IN.iter().map(|theme| theme.palette).chain([kde]) {
            const STEPS: [u8; 5] = [0, 64, 128, 192, 255];
            // White, black, yellow and the rest of a coarse colour cube, and
            // the theme's own key colours, which would vanish.
            let cube = STEPS.iter().flat_map(|&r| STEPS.iter().flat_map(move |&g| STEPS.iter().map(move |&b| Rgba(r, g, b, 255))));
            for accent in cube.chain([p.key, p.key_special, p.suggestion]) {
                let with = p.with_accent(accent);
                assert!(contrast(with.on_accent, with.accent) >= 4.5, "{accent:?}");
                for under in [p.key, p.key_special, p.suggestion] {
                    assert!(contrast(with.accent, under) >= ACCENT_MIN, "{accent:?}");
                }
                // Nothing else changes.
                assert_eq!(Palette { accent: p.accent, on_accent: p.on_accent, ..with }, p);
            }
        }
    }

    #[test]
    fn a_clear_accent_is_used_as_it_is() {
        let yellow = Rgba(255, 255, 0, 255);
        let p = DARK.with_accent(yellow);
        assert_eq!((p.accent, p.on_accent), (yellow, Rgba(0, 0, 0, 255)));
        let navy = Rgba(0, 0, 128, 255);
        let p = LIGHT.with_accent(navy);
        assert_eq!((p.accent, p.on_accent), (navy, LIGHT.on_accent));
    }

    /// Everything on the keys over the waves reads as well as without them, or
    /// at 4.5:1, at every opacity and on every desktop.
    fn reads_over_waves(name: &str, p: &Palette) {
        for opacity in [77, 224, 255] {
            let panel = Rgba(p.bg.0, p.bg.1, p.bg.2, opacity);
            let over = p.over_waves(panel);
            let desktops = [Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255), Rgba(90, 110, 120, 255)];
            let bare = desktops.map(|desktop| mix(desktop, p.bg, f32::from(opacity) / 255.0));
            let behind = [p.waves.colours(), &bare].concat();
            let colours = [
                ("text", p.text, over.palette.text),
                ("text_dim", p.text_dim, over.palette.text_dim),
                ("command", p.command, over.readable(p.command)),
                ("positive", p.positive, over.readable(p.positive)),
            ];
            let fills = [(p.key, over.palette.key), (p.key_special, over.palette.key_special), (p.suggestion, over.palette.suggestion)];
            for (solid, fill) in fills {
                for &under in &behind {
                    let look = mix(under, solid, f32::from(fill.3) / 255.0);
                    for (what, before, colour) in colours {
                        let (reads, least) = (contrast(colour, look), contrast(before, solid).min(4.5));
                        // The fill's alpha is rounded to a whole number.
                        assert!(reads >= least - 0.05, "{name}, {what} at {opacity}: {reads}:1 on {under:?}, not {least}");
                    }
                }
            }
        }
    }

    #[test]
    fn text_over_the_waves_can_be_read() {
        for theme in BUILT_IN {
            reads_over_waves(theme.name, &theme.palette);
            let over = theme.palette.over_waves(theme.palette.bg).palette;
            for fill in [over.key, over.key_special, over.suggestion] {
                assert!(fill.3 < 255, "{}: nothing shows through", theme.name);
            }
        }
        let clearest = built_in("high-contrast").unwrap().palette;
        let over = clearest.over_waves(clearest.bg).palette;
        for &wave in clearest.waves.colours() {
            assert!(contrast(over.text, mix(wave, clearest.key, f32::from(over.key.3) / 255.0)) >= 6.95);
        }
        // Where nothing may show, the keys stay as they are.
        let grey = Rgba(119, 119, 119, 255);
        let hard = Palette { key: grey, waves: Ring::new(&[Rgba(255, 255, 255, 255)]).unwrap(), ..DARK };
        assert_eq!(hard.over_waves(hard.bg).palette.key, grey);
    }

    #[test]
    fn so_it_can_in_a_theme_from_elsewhere() {
        reads_over_waves("Breeze Dark", &from_kde(&breeze_dark()).unwrap());
        let file = "base = light\npanel = #fdf6e3\nkey = #eee8d5\ntext = #586e75\ndim_text = #93a1a1\nwaves = #000000, #ffffff, #268bd2\n";
        let mine = crate::theme_file::parse(file, DARK, |line, why| panic!("{line}: {why}"));
        reads_over_waves("a theme file", &mine.palette);
    }

    #[test]
    fn mix_and_contrast() {
        assert_eq!(mix(Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255), 0.5), Rgba(128, 128, 128, 255));
        assert!((contrast(Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255)) - 21.0).abs() < 0.01);
    }
}
