//! Where each language's word lists are, and loading them.

use std::path::PathBuf;

use crate::config::data_dir;
use crate::language::Language;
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
        next: data_file(&language.file("next")),
        learned: learned(&language.file("learned")),
        learned_next: learned(&language.file("learned_next")),
        learned_swipes: learned(&language.file("learned_swipes")),
        learned_writing: learned(&language.file("learned_writing")),
    }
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
