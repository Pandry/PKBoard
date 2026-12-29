//! Which language the current keyboard layout types, for the word list to
//! suggest and swipe from, and spelling words without their accents.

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
    /// dead keys)". English if it isn't one with words to look for.
    pub fn of_layout(name: &str) -> Language {
        LAYOUTS.iter().find(|(start, _, _)| name.starts_with(start)).map_or(ENGLISH, |&(_, code, region)| Language { code, region })
    }

    /// The name of this language's `name` file: "words" -> "words.it.txt".
    /// English has the plain names, from when it was the only one.
    pub fn file(&self, name: &str) -> String {
        if self.code == ENGLISH.code { format!("{name}.txt") } else { format!("{name}.{}.txt", self.code) }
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
/// `NK_HUNSPELL` names one folder to use instead, for tests.
fn hunspell_dirs() -> Vec<PathBuf> {
    if let Some(dir) = std::env::var_os("NK_HUNSPELL") {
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
            // Nothing to go by: what it was before there were others.
            ("Belgian", "en", "US"),
            ("", "en", "US"),
        ] {
            assert_eq!(Language::of_layout(name), Language { code, region }, "{name}");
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
        let dir = std::env::temp_dir().join(format!("nebulakeys-hunspell-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in ["de_AT.dic", "de_AT.aff", "de_DE_frami.dic", "de_DE_frami.aff", "del_IN.dic", "del_IN.aff", "it_IT.dic"] {
            fs::write(dir.join(name), "").unwrap();
        }
        let find = |layout| Language::of_layout(layout).hunspell_in(std::slice::from_ref(&dir));
        let found = [find("German"), find("German (Austria)"), find("German (Switzerland)"), find("Italian"), find("Greek")];
        fs::remove_dir_all(&dir).unwrap();
        // Italian lacks its rules.
        assert_eq!(
            found,
            [Some("de_DE_frami.dic"), Some("de_AT.dic"), Some("de_AT.dic"), None, None].map(|name| name.map(|name| dir.join(name)))
        );
    }
}
