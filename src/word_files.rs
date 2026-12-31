//! Where each language's word lists are, and loading them.

use std::path::PathBuf;

use crate::config::data_dir;
use crate::language::Language;
use crate::phrases::Phrases;
use crate::predict::{Paths, Predictor};

/// One of our data files, wherever this copy was installed.
fn data_file(name: &str) -> Option<PathBuf> {
    std::iter::once(data_dir())
        .chain(crate::config::system_data_dirs())
        .map(|d| d.join(name))
        .chain(std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("../../data").join(name))))
        .find(|path| path.exists())
}

/// The word files of `language`. `learn`: with what was learned.
pub fn paths(language: Language, learn: bool) -> Paths {
    let learned = |name: &str| if learn { data_dir().join(name) } else { PathBuf::from("/dev/null") };
    let words = data_file(&language.file("words"));
    Paths {
        hunspell: if words.is_none() { language.hunspell() } else { None },
        words,
        next: data_file(&language.data_file("next")),
        learned: learned(&language.file("learned")),
        learned_next: learned(&language.file("learned_next")),
        learned_swipes: learned(&language.file("learned_swipes")),
        learned_writing: learned(&language.file("learned_writing")),
    }
}

/// What was typed after two words. `learn`: with what was learned.
pub fn phrases(learn: bool) -> Phrases {
    Phrases::load(phrases_file(learn, crate::config::greeter()))
}

/// None on the login screen (`greeter`): nothing is read there, and without a
/// file nothing is ever written.
fn phrases_file(learn: bool, greeter: bool) -> Option<PathBuf> {
    (learn && !greeter).then(|| data_dir().join("learned_phrases.txt"))
}

/// Whether there are words for `language`: a list of ours or a dictionary.
pub fn exist(language: Language) -> bool {
    data_file(&language.file("words")).is_some() || language.hunspell().is_some()
}

/// The dictionaries of `languages`, without what was learned. One that is
/// damaged has no words.
pub fn load(languages: &[Language]) -> Vec<(Language, Predictor)> {
    languages.iter().map(|&language| (language, Predictor::dictionary(paths(language, true)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_screen_has_no_file_of_phrases() {
        assert!(phrases_file(true, false).is_some_and(|path| path.ends_with("learned_phrases.txt")));
        assert_eq!([phrases_file(true, true), phrases_file(false, false)], [None, None]);
    }
}
