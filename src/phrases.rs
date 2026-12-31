//! Which words you typed after which two. After "see you", that says more
//! than what follows "you" alone, which is in `learned_next.txt`.
//!
//! One list for all your languages: a sentence can mix them, so the words of
//! one phrase may be from different dictionaries. Only words of a dictionary,
//! or your own, get here (see `Vocabulary::learn_phrase`). It has no Wayland
//! code.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::ops::Bound;
use std::path::PathBuf;

/// The most phrases to keep: some 400 kB, and months of typing.
const MOST: usize = 20_000;
/// When there are more, the least useful go until this many are left, so that
/// it doesn't happen at every word.
const LEFT: usize = 18_000;
/// Every further use keeps a phrase as if it was typed this many phrases
/// later, up to `USES` of them.
const USE_KEEPS: u64 = 5_000;
const USES: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Use {
    count: u32,
    /// Greater for a phrase typed later.
    last: u64,
}

impl Use {
    fn worth(&self) -> u64 {
        self.last + USE_KEEPS * u64::from(self.count.min(USES))
    }
}

#[derive(Clone, Default)]
pub struct Phrases {
    /// `None`: learned until the program ends, and not saved.
    path: Option<PathBuf>,
    /// By the three words in lowercase, with spaces between.
    uses: BTreeMap<Box<str>, Use>,
    /// `last` of the phrase typed last.
    clock: u64,
    dirty: bool,
}

impl Phrases {
    pub fn load(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
        let mut phrases = Phrases { path, ..Phrases::default() };
        // Damaged lines are skipped. The latest phrases are last.
        for line in text.lines() {
            if let Some((phrase, count)) = line.rsplit_once(' ')
                && let Ok(count @ 1..) = count.parse()
                && phrase.split(' ').filter(|word| !word.is_empty()).count() == 3
                && phrase.matches(' ').count() == 2
            {
                phrases.clock += 1;
                phrases.uses.insert(phrase.into(), Use { count, last: phrases.clock });
            }
        }
        phrases.shrink();
        phrases
    }

    /// The words typed after these two, and how often.
    pub fn after(&self, before: [&str; 2]) -> Vec<(&str, u32)> {
        let start = format!("{} {} ", before[0].to_lowercase(), before[1].to_lowercase());
        let from = self.uses.range::<str, _>((Bound::Included(start.as_str()), Bound::Unbounded));
        from.map_while(|(phrase, used)| Some((phrase.strip_prefix(start.as_str())?, used.count))).collect()
    }

    /// The last of `words` was typed right after the other two.
    pub fn learn(&mut self, words: [&str; 3]) {
        self.clock += 1;
        let used = self.uses.entry(words.join(" ").to_lowercase().into()).or_insert(Use { count: 0, last: 0 });
        *used = Use { count: used.count.saturating_add(1), last: self.clock };
        self.dirty = true;
        self.shrink();
    }

    /// Forget what was typed long ago and seldom, if there is too much.
    fn shrink(&mut self) {
        if self.uses.len() <= MOST {
            return;
        }
        let mut worth: Vec<u64> = self.uses.values().map(Use::worth).collect();
        let (_, &mut least, _) = worth.select_nth_unstable(self.uses.len() - LEFT);
        self.uses.retain(|_, used| used.worth() >= least);
        self.dirty = true;
    }

    /// Forget every phrase with `word`.
    pub fn unlearn(&mut self, word: &str) {
        let word = word.to_lowercase();
        self.uses.retain(|phrase, _| phrase.split(' ').all(|other| other != word));
        self.dirty = true;
    }

    /// Forget them all, on disk too. The error names the file.
    pub fn forget(&mut self) -> Result<(), String> {
        self.uses.clear();
        self.dirty = true;
        self.save()
    }

    /// Whether something changed since the last `save`.
    pub fn unsaved(&self) -> bool {
        self.dirty
    }

    /// Write what changed. What can't be written is tried again next time.
    pub fn save(&mut self) -> Result<(), String> {
        if let (true, Some(path)) = (self.dirty, &self.path) {
            self.write(path).map_err(|err| format!("{}: {err}", path.display()))?;
        }
        self.dirty = false;
        Ok(())
    }

    fn write(&self, path: &std::path::Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut rows: Vec<_> = self.uses.iter().collect();
        rows.sort_by_key(|(_, used)| used.last);
        let text: String = rows.iter().map(|(phrase, used)| format!("{phrase} {}\n", used.count)).collect();
        crate::config::write_atomic(path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_kept_by_the_two_before_them() {
        let mut phrases = Phrases::default();
        for words in
            [["See", "you", "later"], ["see", "you", "later"], ["see", "you", "soon"], ["see", "your", "house"], ["you", "see", "me"]]
        {
            phrases.learn(words);
        }
        assert_eq!(phrases.after(["SEE", "you"]), [("later", 2), ("soon", 1)]);
        assert_eq!(phrases.after(["see", "yo"]), []);
        phrases.unlearn("You");
        assert_eq!((phrases.after(["see", "you"]), phrases.after(["see", "your"])), (vec![], vec![("house", 1)]));
    }

    #[test]
    fn the_file_reads_back_private_and_damage_is_skipped() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pkboard-phrases-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("learned_phrases.txt");
        fs::write(&path, "see you later 3\nsee you 4\nsee you soon x\na b c d 1\n  x 1\nsee you never 0\nhow are you 1\n").unwrap();
        let mut phrases = Phrases::load(Some(path.clone()));
        phrases.learn(["see", "you", "later"]);
        phrases.save().unwrap();
        let (text, mode) = (fs::read_to_string(&path).unwrap(), fs::metadata(&path).unwrap().permissions().mode());
        phrases.forget().unwrap();
        let left = fs::read_to_string(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        // The latest is last.
        assert_eq!((text.as_str(), mode & 0o777, left.as_str()), ("how are you 1\nsee you later 4\n", 0o600, ""));
    }

    #[test]
    fn the_oldest_and_rarest_are_forgotten() {
        let mut phrases = Phrases::default();
        phrases.learn(["an", "old", "one"]);
        for _ in 0..5 {
            phrases.learn(["an", "old", "habit"]);
        }
        for i in 0..MOST {
            phrases.learn(["word", "number", &i.to_string()]);
        }
        assert!((LEFT..=MOST).contains(&phrases.uses.len()), "{}", phrases.uses.len());
        assert_eq!(phrases.after(["an", "old"]), [("habit", 5)]);
        let last = (MOST - 1).to_string();
        assert!(phrases.after(["word", "number"]).contains(&(last.as_str(), 1)));
        // A habit given up goes in the end too.
        for i in 0..3 * MOST {
            phrases.learn(["another", "number", &i.to_string()]);
        }
        assert_eq!(phrases.after(["an", "old"]), []);
    }
}
