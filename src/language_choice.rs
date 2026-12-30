//! Which languages to suggest and swipe words in. Several places can say, and
//! the first one that names a language with words decides. Another desktop's
//! setting would be one more entry in `sources`.

use crate::language::{ENGLISH, Language};

/// The setting that leaves the choice to the other sources.
pub const AUTOMATIC: &str = "auto";

/// A place that may name languages. One that isn't there names none.
pub struct Source {
    pub name: &'static str,
    pub languages: Vec<Language>,
}

/// The languages in use, and what chose them.
#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    pub languages: Vec<Language>,
    pub source: &'static str,
}

/// Where to look, in order. `setting` is our own, `desktop` the desktop's
/// choice for on-screen keyboards, `layouts` the names of the XKB layouts.
pub fn sources(setting: &str, desktop: Vec<Language>, layouts: &[String], active: usize) -> [Source; 3] {
    let mut desktop = desktop;
    if !desktop.is_empty() {
        // Someone who switches to a layout wants to write its language.
        desktop.extend(layouts.get(active).and_then(|name| Language::of_layout(name)));
    }
    [
        Source { name: "the keyboard's own menu", languages: from_setting(setting) },
        Source { name: "KDE's On-Screen Keyboard page", languages: desktop },
        Source { name: "the keyboard layouts", languages: from_layouts(layouts, active) },
    ]
}

/// The first source with a language that is `usable`, each language once.
/// English if none has one.
pub fn resolve(sources: &[Source], usable: impl Fn(Language) -> bool) -> Choice {
    for source in sources {
        let mut languages: Vec<Language> = Vec::new();
        for &language in &source.languages {
            // Regions share their learned words, so one of them is enough.
            if languages.iter().all(|other| other.code != language.code) && usable(language) {
                languages.push(language);
            }
        }
        if !languages.is_empty() {
            return Choice { languages, source: source.name };
        }
    }
    Choice { languages: vec![ENGLISH], source: "the default" }
}

/// "it,en" or "it_IT en_US". "auto" names none.
fn from_setting(setting: &str) -> Vec<Language> {
    setting.split([',', ' ']).filter_map(Language::of_locale).collect()
}

/// The active layout's language first, then the others'.
fn from_layouts(names: &[String], active: usize) -> Vec<Language> {
    names.get(active).into_iter().chain(names).filter_map(|name| Language::of_layout(name)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choose(setting: &str, desktop: &str, layouts: &[&str], active: usize) -> (String, &'static str) {
        let layouts: Vec<String> = layouts.iter().map(|name| name.to_string()).collect();
        // Polish stands for a language without words.
        let choice = resolve(&sources(setting, from_setting(desktop), &layouts, active), |language| language.code != "pl");
        (choice.languages.iter().map(|language| language.code).collect::<Vec<_>>().join(","), choice.source)
    }

    const US_IT: &[&str] = &["English (US)", "Italian"];

    #[test]
    fn our_setting_comes_first() {
        assert_eq!(choose("it,de", "fr", US_IT, 0), ("it,de".into(), "the keyboard's own menu"));
        assert_eq!(choose("it_IT, it de_AT", "", &[], 0).0, "it,de");
    }

    #[test]
    fn of_two_regions_the_first_counts() {
        let choice = resolve(&sources("de_AT,en,de_DE", Vec::new(), &[], 0), |_| true);
        assert_eq!(choice.languages.iter().map(Language::locale).collect::<Vec<_>>(), ["de_AT", "en_US"]);
    }

    #[test]
    fn without_it_the_desktop_decides_and_the_layout_joins() {
        for setting in [AUTOMATIC, "", "klingon", "pl"] {
            assert_eq!(choose(setting, "it", US_IT, 0), ("it,en".into(), "KDE's On-Screen Keyboard page"), "{setting:?}");
        }
        assert_eq!(choose(AUTOMATIC, "en,it", US_IT, 1).0, "en,it");
        // A layout that doesn't say its language adds none.
        assert_eq!(choose(AUTOMATIC, "fr", &["Belgian"], 0).0, "fr");
    }

    #[test]
    fn without_either_the_layouts_decide() {
        assert_eq!(choose(AUTOMATIC, "", US_IT, 0), ("en,it".into(), "the keyboard layouts"));
        assert_eq!(choose(AUTOMATIC, "", US_IT, 1).0, "it,en");
        assert_eq!(choose(AUTOMATIC, "", &["English (US)"], 0).0, "en");
        // A group the keymap doesn't have.
        assert_eq!(choose(AUTOMATIC, "", US_IT, 7).0, "en,it");
    }

    #[test]
    fn without_anything_it_is_english() {
        for layouts in [&[][..], &["Belgian"], &["Polish"]] {
            assert_eq!(choose(AUTOMATIC, "", layouts, 0), ("en".into(), "the default"));
        }
    }
}
