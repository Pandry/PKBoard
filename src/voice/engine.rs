//! What a speech recogniser must offer, and the list of those there are. One
//! more takes a file like `tinyasr.rs` and an entry in `engines`.

use std::path::Path;

/// A file an engine needs, as it is offered for download: packed with gzip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pack {
    /// Its name on disk, once unpacked.
    pub name: &'static str,
    pub url: &'static str,
    /// In bytes, packed and unpacked.
    pub size: u64,
    pub unpacked: u64,
    /// Of the packed file, and of the one on disk.
    pub sha256: &'static str,
    pub unpacked_sha256: &'static str,
}

/// Text that was recognised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The language being recognised, whenever it changes.
    Language(&'static str),
    /// What is being said, as far as can be told. It replaces the last one.
    Soon(String),
    /// This won't change any more, and takes the place of the last `Soon`.
    Final(String),
}

pub trait Engine: Sync {
    /// What the config file calls it.
    fn name(&self) -> &'static str;
    /// The name for people.
    fn title(&self) -> &'static str;
    /// Whether it can recognise a language, by its code ("it").
    fn knows(&self, language: &str) -> bool;
    /// The files it needs for these languages.
    fn packs(&self, languages: &[&str]) -> Vec<Pack>;
    /// Get ready to recognise any of `languages`, the likeliest first, with the
    /// files in `folder`, which are checked and whole.
    fn load(&self, folder: &Path, languages: &[&str]) -> Result<Box<dyn Recognizer>, String>;
}

/// An engine at work. To give up on what was said, just drop it.
pub trait Recognizer {
    /// The next piece of sound, of any length: one channel, 16 kHz.
    fn hear(&mut self, sound: &[f32]) -> Vec<Heard>;
    /// Nothing more will be said for now: all that was said becomes final. More
    /// sound may follow later.
    fn finish(&mut self) -> Vec<Heard>;
}

/// The engines there are; the first is the default.
pub fn engines() -> Vec<&'static dyn Engine> {
    let mut engines: Vec<&'static dyn Engine> = vec![&super::tinyasr::TinyAsr];
    if super::scripted::wanted() {
        engines.push(&super::scripted::Scripted);
    }
    engines
}

/// The engine called `name`, or the default.
pub fn find(name: &str) -> &'static dyn Engine {
    let engines = engines();
    let default = engines[0];
    engines.into_iter().find(|engine| engine.name() == name).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_go_by_their_names() {
        assert_eq!(find("tinyasr").name(), "tinyasr");
        // One that is gone, or a typing mistake.
        assert_eq!(find("nonsense").name(), engines()[0].name());
    }

    #[test]
    fn packs_come_from_a_fixed_place_and_are_checked() {
        for engine in engines() {
            let languages: Vec<&str> = crate::language::Language::all().map(|language| language.code).collect();
            for pack in languages.iter().flat_map(|language| engine.packs(&[language])) {
                assert!(pack.url.starts_with("https://"), "{}", pack.url);
                for hash in [pack.sha256, pack.unpacked_sha256] {
                    assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()), "{}", pack.name);
                }
                assert!(!pack.name.contains('/') && !pack.name.starts_with('.') && pack.size > 0 && pack.unpacked > 0);
            }
        }
    }
}
