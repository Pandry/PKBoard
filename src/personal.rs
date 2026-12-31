//! The words you added yourself, by tapping what you typed in the strip:
//! `personal.txt`, one word per line, for every language. One list, because
//! most of them are names, which have no language, and because nobody would
//! say which language a word is in while typing it.
//!
//! It is yours to edit: lines that aren't words, such as comments, are left
//! alone and stay in the file. It has no Wayland code.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Longer is rather a password, a key or a slip than a word.
const LETTERS: std::ops::RangeInclusive<usize> = 2..=24;
/// Shorter ones are offered only once they are finished.
const OFFERED_FROM: usize = 3;
/// All capitals up to this long are an abbreviation, and more are shouting.
const ABBREVIATION: usize = 5;
/// Far more than anyone adds. Each one costs a little when typing.
const MAX_WORDS: usize = 20_000;

/// The word being typed, as the strip shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    pub word: String,
    /// A tap adds it. If not, it is one of yours already.
    pub new: bool,
}

/// Where a typed word is.
pub struct Around<'a> {
    /// The field's text before it.
    pub before: String,
    /// And after the cursor.
    pub after: &'a str,
    /// A space ended it.
    pub finished: bool,
}

/// What the languages in use make of a typed word.
#[derive(Clone, Copy, PartialEq)]
pub enum Familiar {
    Known,
    /// Not a word, but the beginning of one.
    Begun,
    New,
}

pub struct PersonalWords {
    /// `None` where nothing is read or kept: on the login screen, in pictures.
    path: Option<PathBuf>,
    words: Vec<String>,
}

impl PersonalWords {
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut personal = PersonalWords { path, words: Vec::new() };
        if let Err(err) = personal.reload() {
            eprintln!("pkboard: could not read your own words: {err}");
        }
        personal
    }

    /// Read the file again. Returns whether its words changed. If it can't be
    /// read, they stay as they were.
    pub fn reload(&mut self) -> io::Result<bool> {
        let words = words_in(&self.read()?);
        let changed = words != self.words;
        self.words = words;
        Ok(changed)
    }

    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// The word as it is in the list, whatever its case.
    pub fn find(&self, word: &str) -> Option<&str> {
        self.words.iter().find(|own| same(own, word)).map(String::as_str)
    }

    /// What the strip shows of `typed`, the last word typed. `joined` is
    /// what comes before the word itself without a space ("l'").
    ///
    /// While typing, a word is offered only once no known one can come of it:
    /// ordinary words, which are unknown until their last letter, never are.
    /// A new word that begins a known one, such as "tomo", is offered when a
    /// space has ended it.
    pub fn typed(&self, typed: &str, joined: &str, around: &Around, familiar: Familiar) -> Option<Typed> {
        let word = typed.strip_prefix(joined)?;
        let before = &around.before;
        let new = match self.find(word) {
            // Added in lowercase, perhaps where every word has a capital:
            // here it could be a name after all.
            Some(own) => own == own.to_lowercase() && listed_form(word, before) != own,
            None if around.finished => familiar != Familiar::Known,
            None => familiar == Familiar::New && word.chars().count() >= OFFERED_FROM,
        };
        // Written another way than in the list, that is a completion.
        let shown = if new {
            is_word(word) && stands_alone(before) && ends_there(around.after)
        } else {
            !around.finished && self.find(word) == Some(word)
        };
        shown.then(|| Typed { word: typed.to_string(), new })
    }

    /// Add `word` as it should be listed, after `before` in its field. If the
    /// file can't be written, it counts until the file is read again. One that
    /// can't be read is left alone.
    pub fn add(&mut self, word: &str, before: &str) -> io::Result<()> {
        if self.path.is_none() || !is_word(word) {
            return Ok(());
        }
        let word = listed_form(word, before);
        let text = self.read()?;
        self.words = words_in(&text);
        if self.words.contains(&word) {
            return Ok(());
        }
        let mut text = without(&text, &word);
        if !text.is_empty() && !text.ends_with(b"\n") {
            text.push(b'\n');
        }
        text.extend(format!("{word}\n").bytes());
        self.words = words_in(&text);
        self.write(&text)
    }

    /// Take `word` out of the list, whatever its case.
    pub fn remove(&mut self, word: &str) -> io::Result<()> {
        let text = without(&self.read()?, word);
        self.words = words_in(&text);
        self.write(&text)
    }

    /// The file as it is: bytes, because a line in another encoding must not
    /// cost the others. Only a missing file is an empty one.
    fn read(&self) -> io::Result<Vec<u8>> {
        let Some(path) = &self.path else { return Ok(Vec::new()) };
        match fs::read(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            read => read,
        }
    }

    fn write(&self, text: &[u8]) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        if crate::upgrade::waits(path) {
            return Err(io::Error::other("your words from NebulaKeys have to be moved first. Log out and back in."));
        }
        let path = linked(path);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        crate::config::write_atomic(&path, text)
    }
}

/// Where `path` leads: a link stays one, and what it names is written.
fn linked(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        // One that leads to no file yet.
        .or_else(|_| fs::read_link(path).map(|target| path.parent().unwrap_or(Path::new("/")).join(target)))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Whether `word` can be added: letters, with apostrophes only between them.
/// No digits, so no codes and most passwords; no hyphens, because each part
/// is typed, completed and learned as a word of its own.
pub fn is_word(word: &str) -> bool {
    LETTERS.contains(&word.chars().filter(|c| c.is_alphabetic()).count())
        && word.chars().all(|c| c.is_alphabetic() || c == '\'')
        && !word.starts_with('\'')
        && !word.ends_with('\'')
        && !word.contains("''")
}

/// Whether a word typed after `before` is one, and not the end of an address,
/// a path or a code: nothing but an opening mark, or a word and a hyphen
/// ("Jean-"), stands before it without a space.
fn stands_alone(before: &str) -> bool {
    let start = before.rsplit(char::is_whitespace).next().unwrap_or("");
    let start = start.trim_start_matches(['"', '(', '[', '{', '“', '„', '‘', '«', '¿', '¡', '*', '_']);
    let hyphenated = |start: &str| start.split('-').all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic));
    start.is_empty() || start.strip_suffix('-').is_some_and(hyphenated)
}

/// Whether the word at the cursor ends there, with `after` next in the field:
/// not in the middle of another one or of an address.
fn ends_there(after: &str) -> bool {
    let next = after.split(char::is_whitespace).next().unwrap_or("");
    next.starts_with('-') || !next.contains(|c: char| c.is_alphanumeric() || "_@/\\".contains(c))
}

/// How to list `word`. A capital in the middle of a sentence is part of it,
/// but at its start every word has one, so there it says nothing. Capitals
/// further in are meant ("McDonald", "iPhone"), unless they all are.
fn listed_form(word: &str, before: &str) -> String {
    let capitals = word.chars().filter(|c| c.is_uppercase()).count();
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    let first = word.chars().next().is_some_and(char::is_uppercase);
    let shouted = capitals == letters && letters > ABBREVIATION;
    let sentence = capitals == 1 && first && crate::sentences::starts_after(before);
    if shouted || sentence { word.to_lowercase() } else { word.to_string() }
}

fn same(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// What a line of the file says, or nothing if it isn't UTF-8.
fn line(bytes: &[u8]) -> &str {
    str::from_utf8(bytes).unwrap_or("").trim_start_matches('\u{feff}').trim()
}

/// The words of the file, each once.
fn words_in(text: &[u8]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let words = text.split(|&byte| byte == b'\n').map(line).filter(|line| is_word(line));
    words.filter(|word| seen.insert(word.to_lowercase())).take(MAX_WORDS).map(str::to_string).collect()
}

/// The file's text without the lines that are `word`.
fn without(text: &[u8], word: &str) -> Vec<u8> {
    text.split_inclusive(|&byte| byte == b'\n').filter(|bytes| !same(line(bytes), word)).collect::<Vec<_>>().concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn list(words: &str) -> PersonalWords {
        PersonalWords { path: None, words: words_in(words.replace(' ', "\n").as_bytes()) }
    }

    fn typed(word: &str, new: bool) -> Option<Typed> {
        Some(Typed { word: word.into(), new })
    }

    #[test]
    fn only_words_can_be_added() {
        for word in ["ok", "Pandolfi", "rock'n'roll", "D'Angelo", "schöne", "мир", "McDonald"] {
            assert!(is_word(word), "{word}");
        }
        for word in ["", "x", "'x", "B2B", "2026", "well-known", "a_b", "pkboard.org", "x@y", "''", "word'", "a''b", &"a".repeat(25)] {
            assert!(!is_word(word), "{word}");
        }
    }

    #[test]
    fn the_strip_offers_what_no_language_knows() {
        let personal = list("Pandolfi grokking");
        use Familiar::{Begun, Known, New};
        let around = |before: &str, finished| Around { before: before.into(), after: "", finished };
        let shown = |word: &str, before: &str, familiar| personal.typed(word, "", &around(before, false), familiar);
        assert_eq!(shown("quux", "say ", New), typed("quux", true));
        assert_eq!(shown("hello", "say ", Known), None);
        // Not what may become a known word, nor two letters, until a space.
        let finished = |word: &str, familiar| personal.typed(word, "", &around("say ", true), familiar);
        assert_eq!((shown("tomo", "say ", Begun), finished("tomo", Begun)), (None, typed("tomo", true)));
        assert_eq!((shown("qu", "say ", New), finished("qu", New)), (None, typed("qu", true)));
        assert_eq!((finished("hello", Known), finished("Pandolfi", Known)), (None, None));
        // Yours: shown to be taken out again, once it is written as listed.
        assert_eq!(shown("Pandolfi", "", Known), typed("Pandolfi", false));
        assert_eq!(shown("pandolfi", "", Known), None);
        // A capital at the start says nothing; in the middle it may be a name.
        assert_eq!(shown("Grokking", "", Known), None);
        assert_eq!(shown("Grokking", "my ", Known), typed("Grokking", true));
        // An article isn't part of the word.
        assert_eq!(personal.typed("l'quux", "l'", &around("", false), New), typed("l'quux", true));
        assert_eq!(personal.typed("l'x", "l'", &around("", false), New), None);
    }

    #[test]
    fn parts_of_addresses_and_codes_are_not_offered() {
        for before in ["", "a ", "a\n", "(", "«", "say \"", "Jean-", "a b-c-"] {
            assert!(stands_alone(before), "{before:?}");
        }
        for before in ["https://", "pkboard.", "me@", "~/", "#", "4", "ls -", "--", "ab", "x4-", "a: b/"] {
            assert!(!stands_alone(before), "{before:?}");
        }
        for after in ["", " world", "\nx", ".", ")", "?\" he", "-Luc"] {
            assert!(ends_there(after), "{after:?}");
        }
        for after in ["world", ".org", "2", "@home", "'s", "/bin"] {
            assert!(!ends_there(after), "{after:?}");
        }
    }

    #[test]
    fn a_capital_counts_where_it_is_meant() {
        for (word, before, listed) in [
            ("Pandolfi", "Ask ", "Pandolfi"),
            ("Pandolfi", "", "pandolfi"),
            ("Pandolfi", "Yes. ", "pandolfi"),
            ("pandolfi", "Ask ", "pandolfi"),
            ("NATO", "", "NATO"),
            ("PANDOLFI", "Ask ", "pandolfi"),
            ("McDonald", "", "McDonald"),
            ("iPhone", "", "iPhone"),
        ] {
            assert_eq!(listed_form(word, before), listed, "{before:?} {word}");
        }
    }

    #[test]
    fn the_file_is_kept_as_it_was_edited() {
        let dir = std::env::temp_dir().join(format!("pkboard-personal-{}", std::process::id()));
        let path = dir.join("personal.txt");
        let read = || fs::read_to_string(&path).unwrap();
        let mut personal = PersonalWords::load(Some(path.clone()));
        assert!(personal.words().is_empty());
        personal.add("quux", "say ").unwrap();
        assert_eq!((read().as_str(), fs::metadata(&path).unwrap().permissions().mode() & 0o777), ("quux\n", 0o600));
        // By hand: a comment, blanks, something that isn't a word, no last newline.
        fs::write(&path, "# mine\nquux\n\n  Rossini \nB2B\nrossini\nzorp").unwrap();
        // Read before writing, so an edit is never lost.
        personal.add("Pandolfi", "").unwrap();
        assert_eq!(personal.words(), ["quux", "Rossini", "zorp", "pandolfi"]);
        personal.add("Pandolfi", "ask ").unwrap();
        personal.add("quux", "").unwrap();
        personal.remove("ROSSINI").unwrap();
        let left = read();
        let mut again = PersonalWords::load(Some(path.clone()));
        let reread = (again.reload().unwrap(), again.words().join(" "));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, "# mine\nquux\n\nB2B\nzorp\nPandolfi\n");
        assert_eq!(reread, (false, "quux zorp Pandolfi".into()));
    }

    #[test]
    fn what_cannot_be_read_is_never_lost() {
        let dir = std::env::temp_dir().join(format!("pkboard-personal-bytes-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("personal.txt");
        // A byte-order mark, and "Nicolò" in Latin-1.
        fs::write(&path, b"\xef\xbb\xbfRossini\r\nNicol\xf2\nzorp\n").unwrap();
        let mut personal = PersonalWords::load(Some(path.clone()));
        assert_eq!(personal.words(), ["Rossini", "zorp"]);
        personal.add("quux", "").unwrap();
        personal.remove("zorp").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfRossini\r\nNicol\xf2\nquux\n");
        // A link stays one, also one to a file that isn't there yet.
        let (link, named) = (dir.join("link"), dir.join("named"));
        std::os::unix::fs::symlink("named", &link).unwrap();
        for word in ["quux", "zorp"] {
            PersonalWords::load(Some(link.clone())).add(word, "").unwrap();
        }
        assert_eq!((fs::read_link(&link).unwrap(), fs::read_to_string(&named).unwrap()), ("named".into(), "quux\nzorp\n".into()));
        // Not a file at all: an error, and the words stay.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(personal.add("grok", "").is_err() && personal.remove("quux").is_err() && personal.reload().is_err());
        assert_eq!(personal.words(), ["Rossini", "quux"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_word_counts_even_if_the_file_cannot_be_written() {
        let mut personal = PersonalWords::load(Some("/proc/none/personal.txt".into()));
        assert!(personal.add("quux", "").is_err());
        assert_eq!(personal.words(), ["quux"]);
        // On the login screen there is no list.
        let mut none = PersonalWords::load(None);
        none.add("quux", "").unwrap();
        assert!(none.words().is_empty());
    }
}
