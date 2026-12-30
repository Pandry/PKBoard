//! The languages chosen in System Settings → Keyboard → On-Screen Keyboard.
//! That page belongs to KDE's own Plasma Keyboard, which keeps them in
//! `plasmakeyboardrc`. The file is optional: without it there is no choice.

use std::fs;

use crate::language::Language;

/// The layouts chosen, such as `org.kde.plasma.keyboard.it_IT/mobile-qwerty`.
const LAYOUT_IDS: &str = "enabledKeyboardLayoutIds";
/// The same from before layouts had names: `it_IT`. Only used without those.
const LOCALES: &str = "enabledLocales";

/// The chosen languages this keyboard knows, in the page's order.
pub fn languages() -> Vec<Language> {
    let files = crate::config::xdg_config_dirs().into_iter().map(|dir| dir.join("plasmakeyboardrc"));
    let texts: Vec<String> = files.filter_map(|path| fs::read(path).ok()).map(|text| String::from_utf8_lossy(&text).into_owned()).collect();
    chosen(&texts)
}

/// `files` are the user's first, then the system's defaults.
fn chosen(files: &[String]) -> Vec<Language> {
    let list = |key| files.iter().find_map(|text| value(text, key)).map(unescape).unwrap_or_default();
    let (ids, locales) = (list(LAYOUT_IDS), list(LOCALES));
    let list = if ids.trim().is_empty() { locales } else { ids };
    list.split(',').filter_map(|entry| Language::of_locale(locale(entry))).collect()
}

/// "org.kde.plasma.keyboard.it_IT/mobile-qwerty" -> "it_IT", which is also
/// what a plain "it_IT" gives.
fn locale(entry: &str) -> &str {
    let plugin = entry.split('/').next().unwrap_or_default();
    plugin.rsplit('.').next().unwrap_or_default().trim()
}

/// The last value of `key` in the group [General]. KConfig puts options after
/// either name: `[General][$i]`, `enabledLocales[$e]`.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut ours = false;
    let mut found = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            ours = line.strip_prefix("[General]").is_some_and(|rest| rest.is_empty() || rest.starts_with("[$"));
        } else if ours && let Some((name, value)) = line.split_once('=') {
            let (name, options) = name.trim().split_once("[$").unwrap_or((name.trim(), ""));
            // "d" marks a deleted entry.
            if name == key {
                found = Some(if options.contains('d') { "" } else { value.trim() });
            }
        }
    }
    found
}

/// Undo KConfig's escapes. A name has none of its own, so what is left of an
/// odd one only has to be harmless.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                out.extend(u8::from_str_radix(&hex, 16).ok().map(char::from));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(files: &[&str]) -> Vec<String> {
        chosen(&files.iter().map(|text| text.to_string()).collect::<Vec<_>>()).iter().map(Language::locale).collect()
    }

    #[test]
    fn both_formats_are_read_and_the_newer_one_wins() {
        assert_eq!(codes(&["[General]\nenabledLocales=en_US,it_IT\n"]), ["en_US", "it_IT"]);
        let ids = "enabledKeyboardLayoutIds=org.kde.plasma.keyboard.it_IT/mobile-qwerty,org.kde.plasma.keyboard.eo/mobile-esperanto\n";
        assert_eq!(codes(&[&format!("[General]\n{ids}")]), ["it_IT", "eo"]);
        assert_eq!(codes(&[&format!("[General]\nenabledLocales=de_DE\n{ids}")]), ["it_IT", "eo"]);
        assert_eq!(codes(&["[General]\nenabledKeyboardLayoutIds=\nenabledLocales=de_DE\n"]), ["de_DE"]);
    }

    #[test]
    fn regions_and_unknown_locales() {
        let text = "[General]\nenabledLocales=pt_BR,ja_JP,en_GB,,fr_BE, de_AT ,nonsense,../../x\n";
        assert_eq!(codes(&[text]), ["pt_BR", "en_US", "fr_FR", "de_AT"]);
    }

    #[test]
    fn only_the_general_group_counts() {
        let text = "enabledLocales=fr_FR\n[Other]\nenabledLocales=de_DE\n[General][Sub]\nenabledLocales=es_ES\n";
        assert!(codes(&[text]).is_empty());
        assert_eq!(codes(&[&format!("{text}[General]\r\n# a comment\r\nenabledLocales = it_IT\r\n")]), ["it_IT"]);
    }

    #[test]
    fn kconfig_options_and_escapes() {
        assert_eq!(codes(&["[General][$i]\nenabledLocales[$e]=\\sit_IT,e\\x6e_US\n"]), ["it_IT", "en_US"]);
        assert!(codes(&["[General]\nenabledLocales=it_IT\nenabledLocales[$d]\nenabledLocales[$d]=\n"]).is_empty());
        for odd in ["\\", "\\x", "\\x4", "\\xzz", "a\\,b", "\\0", "è\\"] {
            assert!(codes(&[&format!("[General]\nenabledLocales={odd}")]).is_empty(), "{odd}");
        }
    }

    #[test]
    fn the_system_file_is_the_default() {
        let system = "[General]\nenabledLocales=de_DE\n";
        assert_eq!(codes(&["[General]\nsoundEnabled=true\n", system]), ["de_DE"]);
        assert_eq!(codes(&["[General]\nenabledLocales=it_IT\n", system]), ["it_IT"]);
        assert!(codes(&["[General]\nenabledLocales=\n", system]).is_empty());
        assert!(codes(&[]).is_empty());
    }
}
