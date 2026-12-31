//! The languages there may be words for, by the names XKB layouts and locales
//! give them, and spelling words without their accents.

use std::fs;
use std::path::{Path, PathBuf};

/// A layout's language: its code, and the region whose Hunspell dictionary
/// to prefer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    region: &'static str,
}

pub const ENGLISH: Language = Language { code: "en", region: "US" };

/// XKB layout names start with the language, except that a region's own comes
/// before the language it falls under here.
const LAYOUTS: &[(&str, &str, &str)] = &[
    ("Albanian", "sq", "AL"),
    ("Belarusian", "be", "BY"),
    ("Bosnian", "bs", "BA"),
    ("Bulgarian", "bg", "BG"),
    ("Catalan", "ca", "ES"),
    ("Croatian", "hr", "HR"),
    ("Czech", "cs", "CZ"),
    ("Danish", "da", "DK"),
    ("Dutch", "nl", "NL"),
    ("Esperanto", "eo", ""),
    ("Estonian", "et", "EE"),
    ("French (Canada", "fr", "CA"),
    ("French (Switzerland", "fr", "CH"),
    ("French (Breton", "br", "FR"),
    ("French", "fr", "FR"),
    ("German (Austria", "de", "AT"),
    ("German (Switzerland", "de", "CH"),
    ("German", "de", "DE"),
    ("Greek", "el", "GR"),
    ("Hungarian", "hu", "HU"),
    ("Icelandic", "is", "IS"),
    ("Irish", "ga", "IE"),
    ("Italian", "it", "IT"),
    ("Latvian", "lv", "LV"),
    ("Lithuanian", "lt", "LT"),
    ("Macedonian", "mk", "MK"),
    ("Norwegian", "nb", "NO"),
    ("Polish", "pl", "PL"),
    ("Portuguese (Brazil", "pt", "BR"),
    ("Portuguese", "pt", "PT"),
    ("Romanian", "ro", "RO"),
    ("Russian", "ru", "RU"),
    ("Slovak", "sk", "SK"),
    ("Slovenian", "sl", "SI"),
    ("Spanish (Latin American", "es", "MX"),
    ("Spanish", "es", "ES"),
    ("Swedish", "sv", "SE"),
    ("Turkish", "tr", "TR"),
    ("Ukrainian", "uk", "UA"),
];

impl Language {
    /// The language of the layout XKB calls `name`, such as "Italian (no
    /// dead keys)". `None` if it isn't one with words to look for.
    pub fn of_layout(name: &str) -> Option<Language> {
        if name.starts_with("English") {
            return Some(ENGLISH);
        }
        LAYOUTS.iter().find(|(start, _, _)| name.starts_with(start)).map(|&(_, code, region)| Language { code, region })
    }

    /// The language of a locale: "it_IT", "it", "pt-BR", "de_AT.UTF-8". A
    /// region without an entry here gets the language's own.
    pub fn of_locale(locale: &str) -> Option<Language> {
        let mut parts = locale.trim().split(['_', '-', '.', '@']);
        let (code, region) = (parts.next()?, parts.next().unwrap_or(""));
        if code.eq_ignore_ascii_case(ENGLISH.code) {
            return Some(ENGLISH);
        }
        let known = || LAYOUTS.iter().filter(|(_, known, _)| known.eq_ignore_ascii_case(code));
        let found = known().find(|(_, _, known)| known.eq_ignore_ascii_case(region)).or_else(|| known().min_by_key(|l| l.0.contains('(')));
        found.map(|&(_, code, region)| Language { code, region })
    }

    /// Every language, each in one region.
    pub fn all() -> impl Iterator<Item = Language> {
        let first = |i: usize| LAYOUTS[..i].iter().all(|(_, code, _)| *code != LAYOUTS[i].1);
        std::iter::once(ENGLISH).chain((0..LAYOUTS.len()).filter(move |&i| first(i)).filter_map(|i| Language::of_locale(LAYOUTS[i].1)))
    }

    /// What `of_locale` reads back: "it_IT".
    pub fn locale(&self) -> String {
        if self.region.is_empty() { self.code.into() } else { format!("{}_{}", self.code, self.region) }
    }

    /// Its English name, without the region.
    pub fn name(&self) -> &'static str {
        let layouts = LAYOUTS.iter().filter(|(_, code, _)| *code == self.code);
        // Breton only has "French (Breton".
        layouts
            .map(|(name, _, _)| *name)
            .min_by_key(|name| name.contains('('))
            .map_or("English", |name| name.rsplit('(').next().unwrap_or(name))
    }

    /// Whether it is written in Latin letters.
    pub fn is_latin(&self) -> bool {
        !matches!(self.code, "be" | "bg" | "el" | "mk" | "ru" | "uk")
    }

    /// The name of this language's `name` file: "words" -> "words.it.txt".
    /// English has the plain names, from when it was the only one.
    pub fn file(&self, name: &str) -> String {
        self.named(name, "txt")
    }

    /// The same for one that isn't text: "next" -> "next.it.bin".
    pub fn data_file(&self, name: &str) -> String {
        self.named(name, "bin")
    }

    fn named(&self, name: &str, kind: &str) -> String {
        if self.code == ENGLISH.code { format!("{name}.{kind}") } else { format!("{name}.{}.{kind}", self.code) }
    }

    /// The `.dic` file of the installed Hunspell dictionary for this
    /// language: its region's if there is one, or else any.
    pub fn hunspell(&self) -> Option<PathBuf> {
        self.hunspell_in(&hunspell_dirs())
    }

    fn hunspell_in(&self, dirs: &[PathBuf]) -> Option<PathBuf> {
        let exact = format!("{}_{}", self.code, self.region);
        let mut found: Vec<(bool, String, PathBuf)> = Vec::new();
        for dir in dirs {
            for path in fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()) {
                let Some(name) = path.file_stem().and_then(|name| name.to_str()) else { continue };
                let region = name.strip_prefix(self.code);
                if path.extension().is_some_and(|ext| ext == "dic")
                    && region.is_some_and(|rest| rest.is_empty() || rest.starts_with(['_', '-']))
                    && path.with_extension("aff").is_file()
                {
                    found.push((!name.starts_with(&exact), name.to_string(), path));
                }
            }
        }
        // Stable: of two with the same name, the first folder's wins.
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        found.into_iter().next().map(|(_, _, path)| path)
    }
}

/// Where distributions, and users without root, put Hunspell dictionaries.
/// `PKBOARD_HUNSPELL` names one folder to use instead, for tests.
fn hunspell_dirs() -> Vec<PathBuf> {
    if let Some(dir) = std::env::var_os("PKBOARD_HUNSPELL") {
        return vec![dir.into()];
    }
    let own = crate::config::data_dir().parent().map(|data| data.join("hunspell"));
    own.into_iter()
        .chain(["/usr/share/hunspell", "/usr/share/myspell/dicts", "/usr/share/myspell"].map(|dir| Path::new(dir).into()))
        .collect()
}

/// A lowercase letter as typed without its accent. Letters a language counts
/// as its own but people type plain when in a hurry are included.
fn plain(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ά' => "α",
        'έ' => "ε",
        'ή' => "η",
        'ί' | 'ϊ' | 'ΐ' => "ι",
        'ό' => "ο",
        'ύ' | 'ϋ' | 'ΰ' => "υ",
        'ώ' => "ω",
        'ё' => "е",
        _ => "",
    }
}

/// Lowercase, without apostrophes.
pub fn lower(word: &str) -> String {
    // "İ" lowercases to "i" and a combining dot.
    word.chars().filter(|c| *c != '\'').flat_map(char::to_lowercase).filter(|c| *c != '\u{307}').collect()
}

/// `lower`, without accents either: "Perché" -> "perche".
pub fn unaccented(word: &str) -> String {
    let lower = lower(word);
    if lower.is_ascii() {
        return lower;
    }
    let mut out = String::with_capacity(lower.len());
    for c in lower.chars() {
        match plain(c) {
            "" => out.push(c),
            plain => out.push_str(plain),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_name_their_language() {
        for (name, code, region) in [
            ("English (US)", "en", "US"),
            ("Italian", "it", "IT"),
            ("Italian (no dead keys)", "it", "IT"),
            ("Portuguese", "pt", "PT"),
            ("Portuguese (Brazil)", "pt", "BR"),
            ("German (Austria, no dead keys)", "de", "AT"),
        ] {
            assert_eq!(Language::of_layout(name), Some(Language { code, region }), "{name}");
        }
        // Nothing to go by.
        assert_eq!(["Belgian", ""].map(Language::of_layout), [None, None]);
    }

    #[test]
    fn locales_name_their_language() {
        for (locale, found) in [
            ("it_IT", "it_IT"),
            ("it", "it_IT"),
            ("IT", "it_IT"),
            ("pt_BR", "pt_BR"),
            ("pt-br", "pt_BR"),
            ("pt_AO", "pt_PT"),
            ("de_AT.UTF-8", "de_AT"),
            ("en_GB", "en_US"),
            ("br", "br_FR"),
            ("eo", "eo"),
        ] {
            assert_eq!(Language::of_locale(locale).map(|l| l.locale()).as_deref(), Some(found), "{locale}");
        }
        assert_eq!(["", "ja_JP", "auto", "italian"].map(Language::of_locale), [None; 4]);
    }

    #[test]
    fn every_language_is_listed_once_by_name() {
        let all: Vec<Language> = Language::all().collect();
        let mut codes: Vec<&str> = all.iter().map(|l| l.code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), all.len());
        assert!(all.iter().all(|l| Language::of_locale(&l.locale()) == Some(*l) && !l.name().contains('(')));
        assert_eq!(["en", "pt", "br"].map(|code| Language::of_locale(code).unwrap().name()), ["English", "Portuguese", "Breton"]);
    }

    #[test]
    fn some_languages_have_other_letters() {
        for (layout, latin) in [("English (US)", true), ("Italian", true), ("Turkish", true), ("Russian", false), ("Greek", false)] {
            assert_eq!(Language::of_layout(layout).unwrap().is_latin(), latin, "{layout}");
        }
    }

    #[test]
    fn accents_come_off() {
        for (word, plain) in
            [("Perché", "perche"), ("l'Età", "leta"), ("Straße", "strasse"), ("ŁÓDŹ", "lodz"), ("İyi", "iyi"), ("мир", "мир")]
        {
            assert_eq!(unaccented(word), plain);
        }
    }

    #[test]
    fn the_layouts_region_comes_first() {
        let dir = std::env::temp_dir().join(format!("pkboard-hunspell-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in ["de_AT.dic", "de_AT.aff", "de_DE_frami.dic", "de_DE_frami.aff", "del_IN.dic", "del_IN.aff", "it_IT.dic"] {
            fs::write(dir.join(name), "").unwrap();
        }
        let find = |layout| Language::of_layout(layout).unwrap().hunspell_in(std::slice::from_ref(&dir));
        let found = [find("German"), find("German (Austria)"), find("German (Switzerland)"), find("Italian"), find("Greek")];
        fs::remove_dir_all(&dir).unwrap();
        // Italian lacks its rules.
        assert_eq!(
            found,
            [Some("de_DE_frami.dic"), Some("de_AT.dic"), Some("de_AT.dic"), None, None].map(|name| name.map(|name| dir.join(name)))
        );
    }
}
