//! The text of a theme file: `key = value` lines, turned into a palette.
//!
//! What a file leaves out comes from its base, one of the built-in themes. A
//! base is never another file, so files can't lead to each other in circles.
//! Finding the files is up to `themes`.

use crate::render::Rgba;
use crate::theme::{self, Palette, Ring};

/// A title longer than this doesn't fit the settings page's list.
const TITLE_CHARS: usize = 60;

pub struct ThemeFile {
    /// The name for people, if the file gives one.
    pub title: Option<String>,
    pub palette: Palette,
}

/// One colour a theme file can set.
struct Key {
    name: &'static str,
    about: &'static str,
    field: fn(&mut Palette) -> &mut Rgba,
}

const fn key(name: &'static str, about: &'static str, field: fn(&mut Palette) -> &mut Rgba) -> Key {
    Key { name, about, field }
}

/// Every colour, in the order the example file lists them. The README has the
/// same table (a test here checks for it).
const KEYS: [Key; 15] = [
    key("panel", "The panel behind the keys", |p| &mut p.bg),
    key("key", "Letters, digits and Space", |p| &mut p.key),
    key("special_key", "Tab, Enter, arrows and the modifiers", |p| &mut p.key_special),
    key("hovered_key", "A key under the mouse", |p| &mut p.key_hover),
    key("pressed_key", "A key held down", |p| &mut p.key_pressed),
    key("strip", "The suggestions and buttons on top, and the menus", |p| &mut p.suggestion),
    key("text", "Text and icons", |p| &mut p.text),
    key("dim_text", "Hints, headings and quieter icons", |p| &mut p.text_dim),
    key("accent", "Active Shift, the chosen item, outlines and the swipe trail", |p| &mut p.accent),
    key("accent_text", "Text on the accent", |p| &mut p.on_accent),
    key("ctrl", "Active Ctrl, and its shortcut hints", |p| &mut p.command),
    key("super", "Active Super, and its shortcut hints", |p| &mut p.positive),
    key("alt", "Active Alt", |p| &mut p.notice),
    key("fn", "Active Fn", |p| &mut p.layer),
    key("modifier_text", "Text on active Ctrl, Super, Alt and Fn", |p| &mut p.on_modifier),
];

/// The one key with more than one colour.
const WAVES: &str = "waves";
const ABOUT_WAVES: &str = "The waves behind the keys while the microphone listens: 1 to 8 colors";

/// Read a theme. `base` is what it builds on unless it names another built-in.
/// `complain` gets the number of each line that can't be used, and why; the
/// other lines still count.
pub fn parse(text: &str, base: Palette, mut complain: impl FnMut(usize, &str)) -> ThemeFile {
    let mut title = None;
    let mut base = base;
    let mut colours: Vec<(&Key, Rgba)> = Vec::new();
    let mut waves = None;
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            complain(i + 1, "expected `key = value`");
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        if name == "name" {
            title = clean_title(value);
        } else if name == "base" {
            match word(value).and_then(theme::built_in) {
                Some(theme) => base = theme.palette,
                None => complain(i + 1, "the base has to be a built-in theme"),
            }
        } else if let Some(key) = KEYS.iter().find(|key| key.name == name) {
            match word(value).and_then(theme::parse_hex) {
                Some(colour) => colours.push((key, colour)),
                None => complain(i + 1, "expected a colour like #3d7bd9"),
            }
        } else if name == WAVES {
            match ring(value) {
                Some(ring) => waves = Some(ring),
                None => complain(i + 1, "expected 1 to 8 colours like #ff4d5e, #4cd980"),
            }
        } else {
            complain(i + 1, "there is no such key");
        }
    }
    let mut palette = base;
    for (key, colour) in &colours {
        *(key.field)(&mut palette) = *colour;
    }
    palette.waves = waves.unwrap_or(palette.waves);
    let given = |name: &str| colours.iter().any(|(key, _)| key.name == name);
    ThemeFile { title, palette: fit_text(palette, &base, given) }
}

/// The value without a comment after it: `#112233  # like this`.
fn word(value: &str) -> Option<&str> {
    let (word, rest) = value.split_once(char::is_whitespace).unwrap_or((value, ""));
    let rest = rest.trim_start();
    (rest.is_empty() || rest.starts_with('#')).then_some(word)
}

/// Colours with commas or spaces between them, and maybe a comment after, as
/// `word` has it: `#112233, #445566 #like this`.
fn ring(value: &str) -> Option<Ring> {
    let between = |c: char| c == ',' || c.is_whitespace();
    let (mut colours, mut rest) = (Vec::new(), value);
    while let Some(start) = rest.find(|c| !between(c)) {
        let (gap, there) = rest.split_at(start);
        let (word, after) = there.split_at(there.find(between).unwrap_or(there.len()));
        // After a comma it is a colour with a mistake.
        let comment = word == "#" || (word.starts_with('#') && !gap.contains(','));
        match theme::parse_hex(word) {
            Some(colour) => colours.push(colour),
            None if comment && !colours.is_empty() => break,
            None => return None,
        }
        rest = after;
    }
    Ring::new(&colours)
}

fn clean_title(value: &str) -> Option<String> {
    let title: String = value.chars().filter(|c| !c.is_control()).take(TITLE_CHARS).collect();
    Some(title.trim().to_string()).filter(|title| !title.is_empty())
}

/// A text colour the file leaves out was made for the base's fills. Where the
/// file changes those, make sure it can still be read. What the file does set
/// stays as it is, readable or not.
fn fit_text(mut p: Palette, base: &Palette, given: impl Fn(&str) -> bool) -> Palette {
    // Only what differs from the base is judged: the base's own pairs are right
    // as they are, and one it leaves close must not count against a good text.
    type Fill = fn(&Palette) -> Rgba;
    let changed = |fills: &[Fill]| -> Vec<Rgba> { fills.iter().filter(|fill| fill(&p) != fill(base)).map(|fill| fill(&p)).collect() };
    let keys: [Fill; 3] = [|p| p.key, |p| p.key_special, |p| p.suggestion];
    let states: [Fill; 2] = [|p| p.key_hover, |p| p.key_pressed];
    let states_and_panel: [Fill; 3] = [states[0], states[1], |p| p.bg];
    let accent = changed(&[|p| p.accent]);
    let modifiers = changed(&[|p| p.command, |p| p.positive, |p| p.notice, |p| p.layer]);

    let text = fit(p.text, &changed(&keys), &changed(&states), 4.5);
    let text_dim = fit(p.text_dim, &changed(&keys), &changed(&states_and_panel), 3.0);
    let on_accent = theme::legible(p.on_accent, &accent, 4.5);
    // One text for four fills: the lower bar, as for the desktop's colours.
    let on_modifier = theme::legible(p.on_modifier, &modifiers, 3.0);
    for (name, field, fitted) in [
        ("text", &mut p.text, text),
        ("dim_text", &mut p.text_dim, text_dim),
        ("accent_text", &mut p.on_accent, on_accent),
        ("modifier_text", &mut p.on_modifier, on_modifier),
    ] {
        if !given(name) {
            *field = fitted;
        }
    }
    p
}

/// `text` for all these fills if one colour can do it, or else for `main`, what
/// it is on most. The `other` ones alone are no reason to change it: black text
/// for a white pressed key would be lost on every key at rest.
fn fit(text: Rgba, main: &[Rgba], other: &[Rgba], min: f32) -> Rgba {
    if main.is_empty() {
        return text;
    }
    let all = [main, other].concat();
    let fitted = theme::legible(text, &all, min);
    if theme::reads_on(fitted, &all, min) { fitted } else { theme::legible(text, main, min) }
}

/// A file to start from: every key, with the colours of dark.
pub fn example() -> String {
    let mut text = String::from(
        "# A PKBoard theme. Copy this file, change the copy, and choose it under\n\
         # Theme in the settings. Its file name, without .theme, is what the config\n\
         # file calls it. Lines that start with # are comments.\n\
         \n\
         # What the settings call it.\n\
         name = Example\n\
         \n\
         # The built-in theme that gives the colours left out below.\n\
         base = dark\n",
    );
    let mut palette = theme::DARK;
    for key in &KEYS {
        text += &format!("\n# {}.\n{} = {}\n", key.about, key.name, theme::hex(*(key.field)(&mut palette)));
    }
    text += &format!("\n# {ABOUT_WAVES}.\n{WAVES} = {}\n", list(&theme::DARK.waves));
    text
}

fn list(ring: &Ring) -> String {
    ring.colours().iter().map(|&colour| theme::hex(colour)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{BUILT_IN, DARK, LIGHT};

    const WHITE: Rgba = Rgba(255, 255, 255, 255);
    const BLACK: Rgba = Rgba(0, 0, 0, 255);

    /// The theme, and the numbers of the lines it complained about.
    fn read(text: &str) -> (ThemeFile, Vec<usize>) {
        let mut bad = Vec::new();
        let file = parse(text, DARK, |line, _| bad.push(line));
        (file, bad)
    }

    #[test]
    fn the_example_is_exactly_dark() {
        let text = example();
        // On a base that shares none of its colours, so each has to be there.
        let mut bad = Vec::new();
        let nothing = DARK_WITHOUT_COLOURS;
        let file = parse(&text.replace("base = dark\n", ""), nothing, |line, _| bad.push(line));
        assert_eq!((file.palette, bad), (DARK, vec![]));
        let (file, bad) = read(&text);
        assert_eq!((file.palette, file.title.as_deref(), bad), (DARK, Some("Example"), vec![]));
    }

    const DARK_WITHOUT_COLOURS: Palette = Palette {
        bg: BLACK,
        key: BLACK,
        key_special: BLACK,
        key_hover: BLACK,
        key_pressed: BLACK,
        accent: BLACK,
        command: BLACK,
        positive: BLACK,
        notice: BLACK,
        layer: BLACK,
        text: BLACK,
        text_dim: BLACK,
        suggestion: BLACK,
        on_accent: BLACK,
        on_modifier: BLACK,
        waves: Ring::new(&[BLACK]).unwrap(),
    };

    #[test]
    fn waves_take_one_to_eight_colours() {
        let of = |text: &str| {
            let (file, bad) = read(&format!("waves = {text}"));
            (list(&file.palette.waves), bad.len())
        };
        assert_eq!(of("#102030"), ("#102030".into(), 0));
        assert_eq!(of("#102030,#405060   #708090  # blues"), ("#102030, #405060, #708090".into(), 0));
        for comment in ["#blues", "#blues, #reds", "# #405060", "#4050"] {
            assert_eq!(of(&format!("#102030 {comment}")), ("#102030".into(), 0), "{comment}");
        }
        let eight = ["#102030"; 8].join(", ");
        assert_eq!(of(&eight), (eight.clone(), 0));
        // A mistake costs the line: the rainbow stays.
        for wrong in ["", ",", "red", "#102030 red", "#102030, #4050", "# #102030", &format!("{eight}, #102030")] {
            assert_eq!(of(wrong), (list(&DARK.waves), 1), "{wrong}");
        }
    }

    #[test]
    fn what_is_left_out_comes_from_the_base() {
        let (file, bad) = read("name = Mine\nbase = light\naccent = #102030\n");
        assert_eq!(file.palette, Palette { accent: Rgba(16, 32, 48, 255), ..LIGHT });
        assert_eq!((file.title.as_deref(), bad), (Some("Mine"), vec![]));
        // The base may come last, and every built-in is one as it stands.
        for theme in BUILT_IN {
            assert_eq!(read(&format!("base = {}", theme.name)).0.palette, theme.palette);
        }
        assert_eq!(read("accent = #102030\nbase = light").0.palette, Palette { accent: Rgba(16, 32, 48, 255), ..LIGHT });
        assert_eq!(read("").0.palette, DARK);
    }

    #[test]
    fn bad_lines_are_skipped_and_counted() {
        let text = "panel = #010203\nnonsense\nkey = red\nkey = #12345\nwarp = #112233\n= #112233\nbase = mine\naccent = #112233 #445566 x\ntext = #aabbcc oops\ndim_text = #ddeeff\n";
        let (file, bad) = read(text);
        assert_eq!(bad, [2, 3, 4, 5, 6, 7, 9]);
        assert_eq!(file.palette.bg, Rgba(1, 2, 3, 255));
        assert_eq!(file.palette.text_dim, Rgba(221, 238, 255, 255));
        assert_eq!(file.palette.key, DARK.key);
        assert_eq!(file.palette.text, DARK.text);
    }

    #[test]
    fn a_base_is_only_ever_a_built_in() {
        for base in ["self", "../dark", "system-colors", "system", "Dark", ""] {
            let (file, bad) = read(&format!("base = {base}\npanel = #010203"));
            assert_eq!(bad, [1], "{base}");
            assert_eq!(file.palette, Palette { bg: Rgba(1, 2, 3, 255), ..DARK });
        }
    }

    #[test]
    fn comments_line_ends_and_a_byte_order_mark() {
        let (file, bad) = read(
            "\u{feff}# A comment\r\n\r\n  #accent = #000000\r\n  panel=#010203   # and one here\r\nbase = light # too\r\nname = Mine # 2\r\n",
        );
        assert_eq!((file.palette, bad), (Palette { bg: Rgba(1, 2, 3, 255), ..LIGHT }, vec![]));
        assert_eq!(file.title.as_deref(), Some("Mine # 2"));
    }

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(read("name =   ").0.title, None);
        assert_eq!(read("name = a\tb\u{1b}[1m").0.title.as_deref(), Some("ab[1m"));
        assert_eq!(read(&format!("name = {}", "ü".repeat(500))).0.title.unwrap().chars().count(), TITLE_CHARS);
    }

    #[test]
    fn text_left_out_stays_readable() {
        let p = read("accent = #ffff00\n").0.palette;
        assert_eq!((p.on_accent, p.on_modifier), (BLACK, DARK.on_modifier));
        let p = read("ctrl = #ff9999\nsuper = #99ff99\nalt = #ffcc66\nfn = #ddbbff\n").0.palette;
        assert_eq!((p.on_accent, p.on_modifier), (DARK.on_accent, BLACK));
        let light =
            "key = #ffffff\nspecial_key = #eeeeee\nhovered_key = #dddddd\npressed_key = #cccccc\nstrip = #ffffff\npanel = #bbbbbb\n";
        let p = read(light).0.palette;
        assert_eq!((p.text, p.text_dim), (BLACK, BLACK));
        // Dark's own white on its accent is just below 4.5:1. Left alone, it stays.
        assert_eq!(read("panel = #000000").0.palette.on_accent, WHITE);
    }

    #[test]
    fn a_built_ins_own_colour_changes_nothing() {
        for theme in BUILT_IN {
            for key in &KEYS {
                let mut own = theme.palette;
                let line = format!("base = {}\n{} = {}", theme.name, key.name, theme::hex(*(key.field)(&mut own)));
                assert_eq!(read(&line).0.palette, theme.palette, "{line}");
            }
        }
    }

    #[test]
    fn a_text_that_reads_well_stays() {
        // White is 8.3:1 on this, though only about 3:1 on Dark's other modifiers.
        assert_eq!(read("ctrl = #1040c0").0.palette.on_modifier, WHITE);
        // 3.4:1 will do for a modifier; 2.1:1 won't.
        assert_eq!(read("ctrl = #e04848").0.palette.on_modifier, WHITE);
        assert_eq!(read("ctrl = #ff9999").0.palette.on_modifier, BLACK);
        // Nothing suits both, so it is what does better on its worst.
        assert_eq!(read("ctrl = #000000\nsuper = #808080").0.palette.on_modifier, WHITE);
        assert_eq!(read("ctrl = #ffffff\nsuper = #606060").0.palette.on_modifier, BLACK);
        // No swap ever reads worse on what the file changed.
        for theme in BUILT_IN {
            for colour in ["#000000", "#1040c0", "#777777", "#ff9999", "#ffff00", "#ffffff"] {
                let fill = [theme::parse_hex(colour).unwrap()];
                let worst = |text| (1..=210).rev().map(|n| n as f32 / 10.0).find(|&min| theme::reads_on(text, &fill, min));
                let p = |key: &str| read(&format!("base = {}\n{key} = {colour}", theme.name)).0.palette;
                let old = theme.palette;
                for (new, old) in [
                    (p("key").text, old.text),
                    (p("strip").text_dim, old.text_dim),
                    (p("accent").on_accent, old.on_accent),
                    (p("alt").on_modifier, old.on_modifier),
                ] {
                    assert!(worst(new) >= worst(old), "{} {colour}: {old:?} became {new:?}", theme.name);
                }
            }
        }
    }

    #[test]
    fn text_suits_every_fill_it_can() {
        let keys = "base = dark\nkey = #202020\nspecial_key = #202020\nstrip = #202020\n";
        let dim = |more: &str| read(&format!("{keys}{more}")).0.palette.text_dim;
        assert_eq!(dim(""), DARK.text_dim);
        for fill in ["key", "special_key", "strip", "hovered_key", "pressed_key", "panel"] {
            // Dark's hint is 2.3:1 on this grey, white is 5.3:1.
            assert_eq!(dim(&format!("{fill} = #6b6b6b")), WHITE, "{fill}");
        }
        // Black would suit the white and nearly the grey, but the grey counts.
        let grey = "key = #6a6a6a\nspecial_key = #6a6a6a\nstrip = #6a6a6a\npressed_key = #ffffff";
        assert_eq!(read(grey).0.palette.text, DARK.text);
        // Neither black nor white does better than the base's own here.
        assert_eq!(read("key = #111111\nspecial_key = #ffffff").0.palette.text_dim, DARK.text_dim);
        // No colour reads on both: the keys at rest count.
        for fill in ["hovered_key", "pressed_key", "panel"] {
            assert_eq!(dim(&format!("{fill} = #ffffff")), DARK.text_dim, "{fill}");
            assert_eq!(read(&format!("{fill} = #ffffff")).0.palette.text_dim, DARK.text_dim, "{fill}");
            assert_eq!(read(&format!("{fill} = #ffffff")).0.palette.text, DARK.text, "{fill}");
        }
    }

    #[test]
    fn an_unreadable_pair_is_the_users_choice() {
        let p = read("accent = #ffff00\naccent_text = #ffffff\nkey = #ffffff\ntext = #ffffff\n").0.palette;
        assert_eq!((p.on_accent, p.text), (WHITE, WHITE));
    }

    #[test]
    fn the_readme_lists_every_key() {
        let readme = include_str!("../README.md");
        let mut dark = DARK;
        for key in &KEYS {
            let row = format!("| `{}` | {} | `{}` |", key.name, key.about, theme::hex(*(key.field)(&mut dark)));
            assert!(readme.contains(&row), "README.md lacks {row}");
        }
        assert!(readme.contains(&format!("| `{WAVES}` | {ABOUT_WAVES} | a rainbow |")));
    }
}
