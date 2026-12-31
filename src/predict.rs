//! Word suggestions ranked by frequency, boosted by words you use, and
//! next-word suggestions after a finished word, boosted by the pairs you type.
//! While you type the word after a finished one, completions that are likely
//! next words come first.
//!
//! Only words already in the dictionary, or added to it by you (see
//! `personal`), are learned, so nothing else you type (a password, say) is
//! ever written to disk.
//!
//! Each language has its own files. One without a word list of ours uses the
//! installed Hunspell dictionary: that doesn't say how common a word is, so
//! what you use decides the order there.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use crate::corrections::{Corrections, Guess};
use crate::language::{lower, unaccented};
use crate::next_lists::{NextLists, Place};
use crate::{handwriting, hunspell, swipe};

/// A suggestion is shown only if clicking it saves at least this many clicks
/// over typing the rest of the word and a space. One shows every completion
/// ("help" after "hel" saves one: "p" and space); it hides only the word
/// already typed.
const MIN_CLICKS_SAVED: usize = 1;

#[derive(Clone)]
struct Word {
    /// Lowercase, apostrophes and accents removed: what typed prefixes are
    /// matched against. `None` if that is `form`, as it is for most words.
    key: Option<Box<str>>,
    /// Display form, e.g. "don't", "I'm", "John".
    form: Box<str>,
    base: f32,
    /// Added by the user (see `personal`).
    personal: bool,
}

impl Word {
    fn new(form: &str, base: f32) -> Self {
        let key = unaccented(form);
        Word { key: (key != form).then(|| key.into()), form: form.into(), base, personal: false }
    }

    fn key(&self) -> &str {
        self.key.as_deref().unwrap_or(&self.form)
    }
}

/// In place of the word before the next one: a sentence starts there.
pub const START: &str = "";

/// The score of a next word that is certain. One a tenth as likely has 2.3
/// less, and one that never comes there but is learned starts from 0.
const CERTAIN: f32 = 10.0;

/// What a word follows.
#[derive(Clone, Copy)]
pub struct Before<'a> {
    /// The finished word before it, or `START`.
    pub word: &'a str,
    /// The one before that, or `START`, if known.
    pub earlier: Option<&'a str>,
    /// What you typed after that word and the one before it (see `phrases`).
    pub typed: &'a [(&'a str, u32)],
}

impl<'a> From<&'a str> for Before<'a> {
    fn from(word: &'a str) -> Self {
        Before { word, earlier: None, typed: &[] }
    }
}

/// The share of all words that one of an unranked dictionary is taken to have
/// next to another language's, as a logarithm: about what the words people
/// type have. Its real share is unknown. The same goes for a word you added.
const UNRANKED_SHARE: f32 = -8.0;

/// A completion, and what to rank it by.
pub struct Completion {
    pub word: String,
    /// How likely it is right after the previous word, if it is a likely one.
    pub next: Option<f32>,
    pub score: f32,
}

impl Completion {
    /// Best first: likely next words, then the rest.
    pub fn order(&self, other: &Completion) -> std::cmp::Ordering {
        // None sorts below Some.
        other.next.partial_cmp(&self.next).unwrap_or(std::cmp::Ordering::Equal).then(other.score.total_cmp(&self.score))
    }
}

/// Where the predictor's files are.
#[derive(Clone)]
pub struct Paths {
    /// Dictionary with frequencies (`words.txt`).
    pub words: Option<PathBuf>,
    /// A Hunspell dictionary (`.dic`), for when there is no `words`.
    pub hunspell: Option<PathBuf>,
    /// Common next words (`next.bin`).
    pub next: Option<PathBuf>,
    /// Words you used (`learned.txt`).
    pub learned: PathBuf,
    /// Word pairs you used (`learned_next.txt`).
    pub learned_next: PathBuf,
    /// What swipes got wrong (`learned_swipes.txt`).
    pub learned_swipes: PathBuf,
    /// What reading handwriting did (`learned_writing.txt`).
    pub learned_writing: PathBuf,
}

#[derive(Clone)]
pub struct Predictor {
    words: Vec<Word>,
    /// What joins the next word without a space, in lowercase: "l'" in
    /// "l'acqua".
    joining: HashSet<String>,
    /// `words` says how common each word is: it is a list of ours.
    ranked: bool,
    /// The logarithm of all of `words` together, on the scale of their `base`.
    total: f32,
    /// Common next words.
    next: NextLists,
    learned: HashMap<String, u32>,
    /// Word -> words you typed after it -> count, in dictionary spelling.
    learned_next: HashMap<String, HashMap<String, u32>>,
    /// What swipes got wrong, and what reading handwriting did (see `Guess`).
    /// A replaced word is in the files of the languages that have it, whatever
    /// the language of the one meant.
    corrections: [Corrections; 2],
    /// Rank with what was learned (off: the built-in dictionary alone).
    use_learned: bool,
    paths: Paths,
    dirty: bool,
}

impl Predictor {
    /// The dictionary and what was learned.
    pub fn load(paths: Paths) -> Self {
        let mut predictor = Self::dictionary(paths);
        predictor.load_learned();
        predictor
    }

    /// No words yet.
    fn empty(paths: Paths) -> Self {
        Predictor {
            words: Vec::new(),
            joining: HashSet::new(),
            ranked: true,
            total: 0.0,
            next: NextLists::default(),
            learned: HashMap::new(),
            learned_next: HashMap::new(),
            corrections: Default::default(),
            use_learned: true,
            paths,
            dirty: false,
        }
    }

    /// The dictionary alone: `load_learned` adds what was learned.
    pub fn dictionary(paths: Paths) -> Self {
        let mut predictor = Self::empty(paths);
        if let Some(text) = predictor.paths.words.as_ref().and_then(|path| fs::read_to_string(path).ok()) {
            for line in text.lines() {
                let Some((form, count)) = line.split_once(' ') else { continue };
                let Ok(count) = count.trim().parse::<f32>() else { continue };
                match form.strip_suffix('*') {
                    Some(joining) => _ = predictor.joining.insert(joining.to_lowercase()),
                    None => predictor.words.push(Word::new(form, count.max(1.0).ln())),
                }
            }
        } else if let Some(found) = predictor.paths.hunspell.as_ref().and_then(|path| hunspell::read(path)) {
            predictor.ranked = false;
            predictor.joining.extend(found.joining);
            // Short words and base words are likelier than long, derived ones.
            let base = |word: &str, base| if base { 1.0 } else { 0.0 } - 0.15 * word.chars().count() as f32;
            predictor.words = found.words.iter().map(|(word, is_base)| Word::new(word, base(word, *is_base))).collect();
        }
        predictor.words.sort_by(|a, b| a.key().cmp(b.key()));
        // f64: tens of thousands of small counts add up to a big one.
        let total: f64 = predictor.words.iter().map(|w| (w.base as f64).exp()).sum();
        predictor.total = if predictor.ranked { total.max(1.0).ln() as f32 } else { -UNRANKED_SHARE };
        predictor.load_next();
        predictor
    }

    /// Have `words` besides the dictionary's, instead of the ones from the
    /// last call. One that is in the dictionary already stays as it is there.
    pub fn set_personal(&mut self, words: &[String]) {
        if words.is_empty() && !self.words.iter().any(|word| word.personal) {
            return;
        }
        let base = self.total + UNRANKED_SHARE;
        let missing = |word: &&String| self.find(word).is_none_or(|i| self.words[i].personal);
        let new: Vec<Word> = words.iter().filter(missing).map(|word| Word { personal: true, ..Word::new(word, base) }).collect();
        // `next` goes by the places of the dictionary's words.
        let mut placed: Vec<(Option<u32>, Word)> = (0..).map(Some).zip(std::mem::take(&mut self.words)).collect();
        placed.retain(|(_, word)| !word.personal);
        placed.extend(new.into_iter().map(|word| (None, word)));
        placed.sort_by(|a, b| a.1.key().cmp(b.1.key()));
        let moved: HashMap<u32, u32> = placed.iter().zip(0..).filter_map(|((old, _), new)| Some(((*old)?, new))).collect();
        self.words = placed.into_iter().map(|(_, word)| word).collect();
        self.next.move_words(&moved);
    }

    /// Read `learned.txt`, `learned_next.txt`, `learned_swipes.txt` and
    /// `learned_writing.txt`.
    pub fn load_learned(&mut self) {
        self.learned = fs::read_to_string(&self.paths.learned)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let (word, count) = line.split_once(' ')?;
                Some((word.to_string(), count.trim().parse().ok()?))
            })
            .collect();
        self.corrections = [&self.paths.learned_swipes, &self.paths.learned_writing]
            .map(|path| Corrections::parse(&fs::read_to_string(path).unwrap_or_default()));
        self.learned_next.clear();
        for line in fs::read_to_string(&self.paths.learned_next).unwrap_or_default().lines() {
            let mut fields = line.split(' ');
            if let (Some(a), Some(b), Some(count)) = (fields.next(), fields.next(), fields.next())
                && let Ok(count) = count.trim().parse()
            {
                self.learned_next.entry(a.to_string()).or_default().insert(b.to_string(), count);
            }
        }
    }

    /// Whether `typed` joins the next word without a space: "l'".
    pub fn joins(&self, typed: &str) -> bool {
        typed.ends_with('\'') && self.joining.contains(&typed.to_lowercase())
    }

    /// Whether the word is in the dictionary, or is one of its words with the
    /// accents and apostrophes left out: "dont", "perche".
    pub fn knows(&self, word: &str) -> bool {
        let (_, word) = self.split_joining(word);
        self.find(word).is_some() || (word.to_lowercase() == unaccented(word) && self.find_key(word).is_some())
    }

    /// Whether a word goes on from `typed`, with or without its accents.
    pub fn continues(&self, typed: &str) -> bool {
        let (_, typed) = self.split_joining(typed);
        let key = unaccented(typed);
        let i = self.words.partition_point(|w| w.key() < key.as_str());
        self.words.get(i).is_some_and(|w| w.key().starts_with(&key))
    }

    /// "l'acqua" -> "l'" and "acqua". Most words have nothing before them.
    fn split_joining<'a>(&self, word: &'a str) -> (&'a str, &'a str) {
        match word.rfind('\'') {
            Some(at) if self.joins(&word[..=at]) => word.split_at(at + 1),
            _ => ("", word),
        }
    }

    /// Read `next.bin`.
    fn load_next(&mut self) {
        let data = self.paths.next.as_ref().and_then(|path| fs::read(path).ok());
        self.next = data.and_then(|data| NextLists::read(&data, |word| self.find(word))).unwrap_or_default();
    }

    /// The first dictionary entry spelled like `word` without apostrophes:
    /// "im" -> "I'm".
    fn find_key(&self, word: &str) -> Option<usize> {
        let key = unaccented(word);
        let i = self.words.partition_point(|w| w.key() < key.as_str());
        (self.words.get(i)?.key() == key).then_some(i)
    }

    /// The dictionary entry for `word`, ignoring case.
    fn find(&self, word: &str) -> Option<usize> {
        let key = unaccented(word);
        let start = self.words.partition_point(|w| w.key() < key.as_str());
        self.words[start..]
            .iter()
            .take_while(|w| w.key() == key)
            .position(|w| *w.form == *word || w.form.to_lowercase() == word.to_lowercase())
            .map(|i| start + i)
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Rank with learned words and pairs (on), or with the built-in
    /// dictionary alone (off). What was learned stays either way.
    pub fn set_use_learned(&mut self, on: bool) {
        self.use_learned = on;
    }

    fn score(&self, word: &Word) -> f32 {
        let used = if self.use_learned { self.learned.get(&*word.form).copied().unwrap_or(0) as f32 } else { 0.0 };
        word.base + 4.0 * (1.0 + used).ln()
    }

    /// The logarithm of all words' counts together: `score` less this can be
    /// compared with another language's.
    pub fn total(&self) -> f32 {
        self.total
    }

    /// The logarithm of the share `word` has of all words, if it is one.
    pub fn share(&self, word: &str) -> Option<f32> {
        let (_, word) = self.split_joining(word);
        Some(self.words[self.lookup(word)?].base - self.total)
    }

    /// The dictionary's spelling of `word`, without what joins it. `exactly`:
    /// only if that differs in nothing but case.
    pub fn form(&self, word: &str, exactly: bool) -> Option<&str> {
        let (_, word) = self.split_joining(word);
        let found = if exactly { self.find(word) } else { self.lookup(word) };
        found.map(|i| &*self.words[i].form)
    }

    /// The dictionary entry for a finished word, as typed.
    fn lookup(&self, word: &str) -> Option<usize> {
        self.find(word).or_else(|| self.find_key(word))
    }

    /// Up to `limit` completions of `typed`, best first, matching its case.
    /// After the finished word `previous`, words likely to follow it come
    /// first (best next word first), then the rest by frequency.
    pub fn suggest(&self, typed: &str, previous: Option<Before>, limit: usize) -> Vec<String> {
        let mut matches = self.completions(typed, previous);
        matches.sort_by(Completion::order);
        matches.truncate(limit);
        matches.into_iter().map(|completion| completion.word).collect()
    }

    /// Every completion of `typed`, in no order.
    pub fn completions(&self, typed: &str, previous: Option<Before>) -> Vec<Completion> {
        let (joining, typed) = self.split_joining(typed);
        let key = unaccented(typed);
        if key.is_empty() {
            return Vec::new();
        }
        let spelled = lower(typed);
        let accented = spelled != key;
        let next = previous.map(|previous| self.next_scores(previous)).unwrap_or_default();
        let start = self.words.partition_point(|w| w.key() < key.as_str());
        self.words[start..]
            .iter()
            .enumerate()
            .take_while(|(_, w)| w.key().starts_with(&key))
            // An accent typed is meant; one left out may not be.
            .filter(|(_, w)| !accented || lower(&w.form).starts_with(&spelled))
            .map(|(i, w)| (match_case(typed, &w.form), next.get(&(start + i)).copied(), self.score(w)))
            .filter(|(shown, _, _)| clicks_saved(typed, shown) >= MIN_CLICKS_SAVED)
            .map(|(shown, next, score)| Completion { word: format!("{joining}{shown}"), next, score })
            .collect()
    }

    /// Up to `limit` words a swipe along `path` could mean, best first, each
    /// with its score. What you use counts for less than in `suggest`: the
    /// path says more.
    pub fn swipe(&self, path: &[swipe::Point], letters: &swipe::Letters, previous: Option<Before>, limit: usize) -> Vec<(String, f32)> {
        let ranked = swipe::rank(path, letters, self.words.iter().map(|w| (w.key(), &*w.form)), self.likelihood(previous), limit);
        ranked.into_iter().map(|(i, score)| (self.words[i].form.to_string(), score)).collect()
    }

    /// The words that handwriting could mean, each with its score, for
    /// `Reading::choose`. `shift` is added to how likely each is.
    pub fn handwritten(&self, reading: &handwriting::Reading, previous: Option<Before>, shift: f32, limit: usize) -> Vec<(String, f32)> {
        let likelihood = self.likelihood(previous);
        let used = |i| likelihood(i) + shift;
        let words = self.words.iter().enumerate().map(|(i, word)| handwriting::Candidate { word: &word.form, used: used(i) });
        let joining: Vec<&str> = self.joining.iter().map(String::as_str).collect();
        reading.words(words, &joining, limit)
    }

    /// How likely each of `words` is after `previous`, as in `handwritten`.
    /// None for those that aren't in the dictionary.
    pub fn used_after(&self, previous: Option<Before>, words: &[(String, f32)]) -> Vec<Option<f32>> {
        let likelihood = self.likelihood(previous);
        words.iter().map(|(word, _)| self.lookup(self.split_joining(word).1).map(&likelihood)).collect()
    }

    /// How likely each word (an index into `words`) is to come after
    /// `previous`, as a logarithm, whatever was drawn for it.
    fn likelihood(&self, previous: Option<Before>) -> impl Fn(usize) -> f32 {
        let next = previous.map(|previous| self.next_scores(previous)).unwrap_or_default();
        move |i| {
            let word = &self.words[i];
            let used = if self.use_learned { self.learned.get(&*word.form).copied().unwrap_or(0) as f32 } else { 0.0 };
            let used = (1.0 + used).ln().min(3.0);
            // With nothing else to go by, use says more.
            word.base + if self.ranked { used } else { 2.0 * used } + next.get(&i).map_or(0.0, |score| 1.0 + 0.3 * score.min(10.0))
        }
    }

    /// Suggestions for `typed` in `previous.len()` fixed slots. A word already
    /// shown keeps its slot while it is still a suggestion, so a target the
    /// pointer is heading for doesn't move; freed slots take the best new
    /// words. Pass empty slots to start a new word.
    /// `previous_word` is the finished word before `typed`, if any.
    pub fn arrange(&self, typed: &str, previous_word: Option<Before>, previous: &[Option<String>]) -> Vec<Option<String>> {
        keep_slots(previous, self.suggest(typed, previous_word, usize::MAX))
    }

    /// Up to `limit` words to suggest after `previous`, best first: common
    /// next words, boosted by the ones you type there.
    pub fn next_words(&self, previous: Before, limit: usize) -> Vec<String> {
        self.scored_next_words(previous, limit).into_iter().map(|(word, _)| word).collect()
    }

    /// `next_words`, each with its score.
    pub fn scored_next_words(&self, previous: Before, limit: usize) -> Vec<(String, f32)> {
        let mut ranked: Vec<(usize, f32)> = self.next_scores(previous).into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        ranked.into_iter().take(limit).map(|(i, score)| (self.words[i].form.to_string(), score)).collect()
    }

    /// Words likely to follow `previous` (index into `words` -> score):
    /// common next words, boosted by the ones you type after it, and again by
    /// the ones you type after the last two words. The scores of two
    /// languages can be compared.
    fn next_scores(&self, previous: Before) -> HashMap<usize, f32> {
        let place = |word| if word == START { Some(Place::Start) } else { self.lookup(self.split_joining(word).1).map(Place::After) };
        let last = place(previous.word);
        let listed = last.map_or(Vec::new(), |last| self.next.after(previous.earlier.and_then(place), last));
        let mut scores: HashMap<usize, f32> = listed.into_iter().map(|(word, share)| (word, (share + CERTAIN).max(0.0))).collect();
        if !self.use_learned {
            return scores;
        }
        let form = last.and_then(|last| if let Place::After(word) = last { Some(&*self.words[word].form) } else { None });
        let after_one = form.and_then(|form| self.learned_next.get(form)).into_iter().flatten();
        // The two words may be another language's.
        let after_two = previous.typed.iter().map(|(word, count)| (*word, *count));
        for (word, count) in after_one.map(|(word, count)| (word.as_str(), *count)).chain(after_two) {
            if let Some(i) = self.find(word) {
                *scores.entry(i).or_insert(0.0) += 4.0 * (1.0 + count as f32).ln();
            }
        }
        scores
    }

    /// Note that `word` was used, if it is a dictionary word.
    pub fn learn(&mut self, word: &str) {
        let (_, word) = self.split_joining(word);
        if let Some(i) = self.find(word) {
            *self.learned.entry(self.words[i].form.to_string()).or_insert(0) += 1;
            self.dirty = true;
        }
    }

    /// Note that `word` was typed right after `previous`, if both are
    /// dictionary words.
    pub fn learn_pair(&mut self, previous: &str, word: &str) {
        let ((_, previous), (_, word)) = (self.split_joining(previous), self.split_joining(word));
        if let (Some(a), Some(b)) = (self.find(previous), self.find(word)) {
            let (a, b) = (self.words[a].form.to_string(), self.words[b].form.to_string());
            *self.learned_next.entry(a).or_default().entry(b).or_insert(0) += 1;
            self.dirty = true;
        }
    }

    /// What such guesses got wrong, unless what was learned doesn't count.
    pub fn corrections(&self, by: Guess) -> Option<&Corrections> {
        self.use_learned.then_some(&self.corrections[by as usize])
    }

    /// A word swiped or written was deleted right away.
    pub fn guess_deleted(&mut self, by: Guess, word: &str) {
        if self.find(word).is_some() {
            self.corrections[by as usize].deleted(word);
            self.dirty = true;
        }
    }

    /// Such a word stayed, picked instead of `wrong` if there are any.
    pub fn guess_kept(&mut self, by: Guess, word: &str, wrong: &[String]) {
        self.dirty |= self.corrections[by as usize].kept(word);
        for wrong in wrong {
            if self.find(wrong).is_some() {
                self.corrections[by as usize].replaced(wrong, word);
                self.dirty = true;
            }
        }
    }

    /// Forget that `word` was ever used, as you no longer want it listed.
    pub fn unlearn(&mut self, word: &str) {
        self.learned.remove(word);
        self.learned_next.remove(word);
        self.learned_next.values_mut().for_each(|next| _ = next.remove(word));
        self.corrections.iter_mut().for_each(|corrections| corrections.remove(word));
        self.dirty = true;
    }

    /// Forget every learned word and pair, and write the empty lists now, so
    /// nothing learned survives on disk or in a later save.
    ///
    /// If a file can't be written, the error names it. The lists stay
    /// empty in memory, and the next save tries again.
    pub fn forget(&mut self) -> Result<(), String> {
        self.learned.clear();
        self.learned_next.clear();
        self.corrections.iter_mut().for_each(Corrections::clear);
        self.dirty = true;
        self.write()?;
        self.dirty = false;
        Ok(())
    }

    /// Whether `save` has something to do.
    pub fn unsaved(&self) -> bool {
        self.dirty
    }

    pub fn save(&mut self) {
        let waits = self.files().into_iter().any(|file| crate::upgrade::waits(file));
        if self.dirty && !waits && !crate::config::greeter() && self.write().is_ok() {
            self.dirty = false;
        }
    }

    fn files(&self) -> [&PathBuf; 4] {
        [&self.paths.learned, &self.paths.learned_next, &self.paths.learned_swipes, &self.paths.learned_writing]
    }

    fn write(&self) -> Result<(), String> {
        if let Some(dir) = self.paths.learned.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let mut rows: Vec<_> = self.learned.iter().collect();
        rows.sort();
        let words: String = rows.iter().map(|(w, c)| format!("{w} {c}\n")).collect();
        let mut pairs: Vec<(&String, &String, &u32)> =
            self.learned_next.iter().flat_map(|(a, next)| next.iter().map(move |(b, c)| (a, b, c))).collect();
        pairs.sort();
        let pairs: String = pairs.iter().map(|(a, b, c)| format!("{a} {b} {c}\n")).collect();
        let [swipes, writing] = self.corrections.each_ref().map(Corrections::text);
        for (path, text) in self.files().into_iter().zip([words, pairs, swipes, writing]) {
            crate::config::write_atomic(path, &text).map_err(|err| format!("{}: {err}", path.display()))?;
        }
        Ok(())
    }
}

/// What the names of the files with learned things start with. "Forget" in
/// kcm/kcm_pkboard.cpp has them too.
const LEARNED: [&str; 5] = ["learned.", "learned_next.", "learned_phrases.", "learned_swipes.", "learned_writing."];

/// The files with learned things in `dir`, of every language: `learned.txt`,
/// `learned.it.txt`, `learned_next.txt`...
pub fn learned_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let learned = |path: &PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
        name.ends_with(".txt") && LEARNED.iter().any(|start| name.starts_with(start))
    };
    fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).filter(learned).collect()
}

/// Take `word` out of the learned files in `dir`: the languages that aren't
/// in use may have it too. The error names the file.
pub fn unlearn_in_files(dir: &std::path::Path, word: &str) -> Result<(), String> {
    for path in learned_files(dir) {
        let text = fs::read_to_string(&path).unwrap_or_default();
        // One to three words and a count, some in lowercase.
        let same = |found: &str| found == word || found == word.to_lowercase();
        let has = |line: &str| line.rsplit_once(' ').is_some_and(|(words, _)| words.split(' ').any(same));
        if text.lines().any(has) {
            let left: String = text.split_inclusive('\n').filter(|line| !has(line.trim_end())).collect();
            crate::config::write_atomic(&path, &left).map_err(|err| format!("{}: {err}", path.display()))?;
        }
    }
    Ok(())
}

/// Delete the learned words and pairs in `dir`. The error names the file.
pub fn forget_files(dir: &std::path::Path) -> Result<(), String> {
    let mut result = Ok(());
    for path in learned_files(dir) {
        if let Err(err) = fs::remove_file(&path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            result = Err(format!("{}: {err}", path.display()));
        }
    }
    result
}

/// Put `ranked` (best first) into `previous.len()` slots, leaving each
/// previously shown word where it was if it is still in `ranked`. Matching
/// ignores case, so "hello" can become "HELLO" in place as the typed case changes.
pub fn keep_slots(previous: &[Option<String>], ranked: Vec<String>) -> Vec<Option<String>> {
    let mut ranked: Vec<Option<String>> = ranked.into_iter().map(Some).collect();
    let mut slots: Vec<Option<String>> = previous
        .iter()
        .map(|old| {
            let old = old.as_ref()?;
            let found = ranked.iter().position(|r| r.as_ref().is_some_and(|r| r.to_lowercase() == old.to_lowercase()))?;
            ranked[found].take()
        })
        .collect();
    let mut fresh = ranked.into_iter().flatten();
    for slot in slots.iter_mut().filter(|s| s.is_none()) {
        *slot = fresh.next();
    }
    slots
}

/// Clicks saved by accepting `suggestion` (one click) instead of typing it:
/// Backspace back to the common prefix, the rest of the word, and a space.
fn clicks_saved(typed: &str, suggestion: &str) -> usize {
    let common = typed.chars().zip(suggestion.chars()).take_while(|(a, b)| a == b).count();
    let by_hand = typed.chars().count() - common + suggestion.chars().count() - common + 1;
    by_hand.saturating_sub(1)
}

/// "hello" -> "Hello".
pub fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or(String::new(), |first| first.to_uppercase().chain(chars).collect())
}

/// "Hel" + "hello" -> "Hello"; "HEL" + "hello" -> "HELLO"; keeps "I'm" as is.
fn match_case(typed: &str, form: &str) -> String {
    let mut typed_chars = typed.chars().filter(|c| c.is_alphabetic());
    let first_upper = typed_chars.next().is_some_and(char::is_uppercase);
    let rest: Vec<char> = typed_chars.collect();
    if first_upper && !rest.is_empty() && rest.iter().all(|c| c.is_uppercase()) {
        return form.to_uppercase();
    }
    if first_upper {
        return capitalized(form);
    }
    form.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn predictor() -> Predictor {
        let data = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data"));
        Predictor::load(Paths {
            words: Some(data.join("words.txt")),
            hunspell: None,
            next: Some(data.join("next.bin")),
            learned: PathBuf::from("/nonexistent/learned.txt"),
            learned_next: PathBuf::from("/nonexistent/learned_next.txt"),
            learned_swipes: PathBuf::from("/nonexistent/learned_swipes.txt"),
            learned_writing: PathBuf::from("/nonexistent/learned_writing.txt"),
        })
    }

    #[test]
    fn forget_clears_memory_and_names_a_file_it_could_not_write() {
        let data = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data"));
        // Under a file, so not even root can create the folder.
        let mut p = Predictor::load(Paths {
            words: Some(data.join("words.txt")),
            hunspell: None,
            next: Some(data.join("next.bin")),
            learned: PathBuf::from("/dev/null/learned.txt"),
            learned_next: PathBuf::from("/dev/null/learned_next.txt"),
            learned_swipes: PathBuf::from("/dev/null/learned_swipes.txt"),
            learned_writing: PathBuf::from("/dev/null/learned_writing.txt"),
        });
        p.learn("hello");
        p.learn_pair("hello", "world");
        let err = p.forget().unwrap_err();
        assert!(err.contains("/dev/null/learned.txt"), "{err}");
        assert!(p.learned.is_empty() && p.learned_next.is_empty());
        // Still to be saved, so a later save tries again.
        assert!(p.dirty);

        let dir = std::env::temp_dir().join(format!("pkboard-forget-{}", std::process::id()));
        let mut p = Predictor::load(Paths {
            words: Some(data.join("words.txt")),
            hunspell: None,
            next: Some(data.join("next.bin")),
            learned: dir.join("learned.txt"),
            learned_next: dir.join("learned_next.txt"),
            learned_swipes: dir.join("learned_swipes.txt"),
            learned_writing: dir.join("learned_writing.txt"),
        });
        p.learn("hello");
        p.learn_pair("hello", "world");
        for by in [Guess::Swipe, Guess::Writing] {
            p.guess_kept(by, "dear", &["clear".into()]);
        }
        p.save();
        let files = ["learned.txt", "learned_next.txt", "learned_swipes.txt", "learned_writing.txt"];
        let sizes = || files.map(|name| fs::metadata(dir.join(name)).unwrap().len());
        assert!(sizes().iter().all(|size| *size > 0));
        assert_eq!(p.forget(), Ok(()));
        assert!(!p.dirty);
        assert_eq!(sizes(), [0; 4]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn next_words_come_from_the_shipped_list() {
        let p = predictor();
        assert_eq!(p.next_words("how".into(), 2), ["to", "many"]);
        assert_eq!(p.next_words("How".into(), 1), ["to"]);
        assert_eq!(p.next_words("i".into(), 1), ["don't"]);
        // Dictionary spelling: "im" finds "I'm".
        assert_eq!(p.next_words("im".into(), 1), ["not"]);
        assert!(p.next_words("xqzzyv".into(), 5).is_empty());
    }

    #[test]
    fn shipped_list_has_no_names() {
        let p = predictor();
        for word in ["see", "thank", "want", "tell", "ask", "with", "and"] {
            let next = p.next_words(word.into(), 5);
            assert!(!next.iter().any(|w| ["Tom", "tom", "Mary", "Boston"].contains(&w.as_str())), "{word}: {next:?}");
        }
    }

    /// The words in one of our lists of next words, and "a b" for which comes
    /// after which, in lowercase.
    fn next_words_of(name: &str) -> HashSet<String> {
        let data = fs::read(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data")).join(name)).unwrap();
        crate::next_lists::tests::words_and_pairs(&data)
    }

    #[test]
    fn shipped_next_words_leave_out_what_nobody_should_be_offered() {
        let tools = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tools/next_words"));
        for (list, unwanted) in [("next.bin", "unwanted.en.txt"), ("next.it.bin", "unwanted.it.txt")] {
            let listed = next_words_of(list);
            assert!(listed.len() > 10_000, "{list}");
            let text = fs::read_to_string(tools.join(unwanted)).unwrap();
            let words = text.lines().flat_map(|line| line.split('#').next().unwrap_or("").split(',')).map(str::trim);
            for word in words.filter(|word| !word.is_empty()) {
                assert!(!listed.contains(word), "{word} is in {list}: rebuild it");
            }
        }
    }

    #[test]
    fn a_sentence_has_its_own_first_words() {
        let mut p = predictor();
        assert_eq!(p.next_words(START.into(), 1), ["I"]);
        // "me" is common, but rarely comes first.
        assert_eq!(p.suggest("m", None, 1), ["me"]);
        assert_eq!(p.suggest("m", Some(START.into()), 1), ["my"]);
        // After the first word, that it was the first counts too.
        let after = |p: &Predictor, earlier| p.next_words(Before { earlier, ..Before::from("I") }, 5);
        assert_ne!(after(&p, Some(START)), after(&p, None));
        p.set_use_learned(false);
        assert_eq!(p.next_words(START.into(), 1), ["I"]);
    }

    #[test]
    fn two_words_before_say_more_than_one() {
        let p = predictor();
        let next = |earlier, word| p.next_words(Before { word, earlier, typed: &[] }, 1);
        assert_ne!(next(None, "you"), ["for"]);
        assert_eq!(next(Some("thank"), "you"), ["for"]);
        // What isn't a word tells nothing.
        assert_eq!(next(Some("xqzzyv"), "you"), next(None, "you"));
    }

    /// Slurs taken out of `data/words.txt` and the lists of next words, so they are never suggested, offered as a next word,
    /// or learned. Typing them still works. Keep them out if the list is
    /// ever rebuilt.
    const SLURS: &str = "nigga niggas nigger niggers chink chinks kike gook gooks spic spics wop dago Jap Japs coon coons darkie darkies honky \
        redskins squaw mulatto negro Negroes Negros wetback kraut krauts gyp fag fags faggot faggots fagot dyke dykes homo homos \
        poofter retard retards retarded spastic mongoloid midget midgets cunt cunts whore whores slut sluts slutty twat twats";

    #[test]
    fn shipped_lists_have_no_slurs() {
        let p = predictor();
        let slurs: Vec<&str> = SLURS.split_whitespace().collect();
        assert_eq!(slurs.len(), 56);
        for slur in &slurs {
            assert!(p.find(slur).is_none(), "{slur} is in words.txt");
        }
        let listed = next_words_of("next.bin");
        for slur in &slurs {
            assert!(!listed.contains(&slur.to_lowercase()), "{slur} is in next.bin");
        }
        // Everyday words that start the same way are still suggested.
        for (typed, word) in
            [("nig", "night"), ("chin", "china"), ("cun", "cunning"), ("reta", "retail"), ("mid", "middle"), ("neg", "negative")]
        {
            assert!(p.suggest(typed, None, 5).contains(&word.to_string()), "{typed}: {:?}", p.suggest(typed, None, 5));
        }
    }

    fn italian(dir: &std::path::Path) -> Predictor {
        let data = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data"));
        Predictor::load(Paths {
            words: Some(data.join("words.it.txt")),
            hunspell: None,
            next: Some(data.join("next.it.bin")),
            learned: dir.join("learned.it.txt"),
            learned_next: dir.join("learned_next.it.txt"),
            learned_swipes: dir.join("learned_swipes.it.txt"),
            learned_writing: dir.join("learned_writing.it.txt"),
        })
    }

    #[test]
    fn italian_words_get_their_accents_and_articles() {
        let mut p = italian(std::path::Path::new("/nonexistent"));
        let first = |p: &Predictor, typed: &str| p.suggest(typed, None, 1).pop().unwrap_or_default();
        for (typed, word) in
            [("perch", "perché"), ("perche", "perché"), ("Citt", "Città"), ("l'acq", "l'acqua"), ("Dell'acq", "Dell'acqua")]
        {
            assert_eq!(first(&p, typed), word, "{typed}");
        }
        // An accent that was typed is meant.
        assert!(p.suggest("è", None, 9).iter().all(|word| word.starts_with('è')));
        // Joined to the next word, so never offered with a space after it.
        assert!(!p.suggest("del", None, usize::MAX).iter().any(|word| word.ends_with('\'')));
        assert!(p.suggest("p", None, usize::MAX).contains(&"po'".to_string()));
        assert!(p.joins("L'") && !p.joins("po'") && !p.joins("l"));
        assert_eq!(p.next_words("grazie".into(), 2), ["per", "a"]);
        assert_eq!(p.next_words("po'".into(), 1), ["di"]);
        p.learn("l'acqua");
        p.learn_pair("l'acqua", "calda");
        assert_eq!(p.learned.keys().collect::<Vec<_>>(), ["acqua"]);
        assert_eq!(p.next_words("acqua".into(), 1), ["calda"]);
        assert_eq!(p.next_words("dell'acqua".into(), 1), ["calda"]);
    }

    #[test]
    fn shipped_italian_lists_have_no_slurs() {
        const SLURS: &str = "negro negri negra negre frocio froci ricchione ricchioni culattone culattoni checca checche terrone terroni \
            crucco crucchi mongoloide mongoloidi spastico spastici ritardato ritardata ritardati ritardate giudeo giudei puttana puttane \
            troia troie zoccola zoccole mignotta mignotte baldracca sgualdrina";
        let data = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data"));
        let words = fs::read_to_string(data.join("words.it.txt")).unwrap();
        let listed = next_words_of("next.it.bin");
        for slur in SLURS.split_whitespace() {
            assert!(!words.split([' ', '\n']).any(|word| word.eq_ignore_ascii_case(slur)), "{slur} in words.it.txt");
            assert!(!listed.contains(slur), "{slur} in next.it.bin");
        }
    }

    #[test]
    fn a_hunspell_dictionary_stands_in_and_use_ranks_it() {
        let dir = std::env::temp_dir().join(format!("pkboard-dictionary-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("xx.aff"), "SET UTF-8\nSFX A Y 1\nSFX A 0 en .\nPFX L Y 1\nPFX L 0 d' .\n").unwrap();
        fs::write(dir.join("xx.dic"), "3\nschön/A\nschule/AL\nschal\n").unwrap();
        let mut p = Predictor::load(Paths {
            words: None,
            hunspell: Some(dir.join("xx.dic")),
            next: None,
            learned: dir.join("learned.xx.txt"),
            learned_next: dir.join("learned_next.xx.txt"),
            learned_swipes: dir.join("learned_swipes.xx.txt"),
            learned_writing: dir.join("learned_writing.xx.txt"),
        });
        assert_eq!(p.suggest("sch", None, 9), ["schal", "schön", "schule", "schönen", "schuleen"]);
        assert_eq!(p.suggest("d'schu", None, 1), ["d'schule"]);
        p.learn("schule");
        p.learn("geheim"); // not a dictionary word: never stored
        assert_eq!(p.suggest("sch", None, 1), ["schule"]);
        p.save();
        let saved = fs::read_to_string(dir.join("learned.xx.txt")).unwrap();
        fs::write(dir.join("learned.txt"), "hello 1\n").unwrap();
        fs::write(dir.join("words.xx.txt"), "").unwrap();
        for kind in ["learned_next", "learned_phrases", "learned_swipes", "learned_writing"] {
            fs::write(dir.join(format!("{kind}.txt")), "").unwrap();
            fs::write(dir.join(format!("{kind}.it.txt")), "").unwrap();
        }
        let settings_page = include_str!("../kcm/kcm_pkboard.cpp");
        assert!(LEARNED.iter().all(|start| settings_page.contains(&format!("\"{start}*txt\""))));
        // Forgetting covers every kind and language, and nothing else.
        forget_files(&dir).unwrap();
        let mut left: Vec<_> = fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(saved, "schule 1\n");
        assert_eq!(left, ["words.xx.txt", "xx.aff", "xx.dic"]);
    }

    #[test]
    fn a_word_you_added_is_like_any_other() {
        let dir = std::env::temp_dir().join(format!("pkboard-added-{}", std::process::id()));
        let mut p = italian(&dir);
        let next =
            |p: &Predictor| (p.next_words("grazie".into(), 5), p.next_words("po'".into(), 5), p.suggest("a", Some("grazie".into()), 5));
        let before = next(&p);
        assert!(!p.knows("Pandolfi") && !p.knows("grokkare"));
        p.set_personal(&["Pandolfi", "grokkare", "acqua"].map(String::from));
        // The words around them keep their next words.
        assert_eq!(next(&p), before);
        for word in ["pandolfi", "l'acqua", "dell'Pandolfi", "perche", "perché"] {
            assert!(p.knows(word), "{word}");
        }
        assert!(!p.knows("pèrche"));
        assert_eq!(p.suggest("pandol", None, 1), ["Pandolfi"]);
        p.learn("Pandolfi");
        for _ in 0..30 {
            p.learn_pair("grazie", "pandolfi");
        }
        p.learn_pair("Pandolfi", "grokkare");
        assert_eq!(
            (p.next_words("grazie".into(), 1), p.next_words("pandolfi".into(), 1)),
            (vec!["Pandolfi".into()], vec!["grokkare".into()])
        );
        p.save();
        // Another language's file, which isn't loaded.
        fs::write(dir.join("learned.txt"), "Pandolfi 2\nhello 1\n").unwrap();
        // Taken out again: no trace of it.
        p.set_personal(&["grokkare".to_string()]);
        p.unlearn("Pandolfi");
        p.save();
        unlearn_in_files(&dir, "Pandolfi").unwrap();
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
        let left = [read("learned.txt"), read("learned.it.txt"), read("learned_next.it.txt")];
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, ["hello 1\n", "", ""]);
        assert!(!p.knows("Pandolfi") && p.knows("grokkare"));
        assert_eq!(next(&p), before);
    }

    #[test]
    fn days_months_and_languages_are_kept() {
        let p = predictor();
        assert!(p.next_words("speak".into(), 5).contains(&"English".to_string()));
        assert!(p.next_words("on".into(), 5).len() == 5);
        assert!(!p.next_words("Monday".into(), 5).is_empty());
        assert!(!p.next_words("December".into(), 5).is_empty());
    }

    #[test]
    fn learned_pairs_boost_and_add_next_words() {
        let mut p = predictor();
        assert_ne!(p.next_words("how".into(), 1), ["are"]);
        for _ in 0..30 {
            p.learn_pair("How", "are");
        }
        assert_eq!(p.next_words("how".into(), 1), ["are"]);
        // A pair the shipped list doesn't have.
        for _ in 0..3 {
            p.learn_pair("speak", "English");
        }
        assert!(p.next_words("speak".into(), 5).contains(&"English".to_string()));
        p.learn_pair("speak", "xqzzyv"); // not a dictionary word: never stored
        assert!(!p.learned_next["speak"].contains_key("xqzzyv"));
    }

    #[test]
    fn likely_next_words_come_first_while_typing() {
        let p = predictor();
        // On its own, "m" isn't completed to "many" or "much" first.
        let plain = p.suggest("m", None, 5);
        assert!(!["many", "much"].contains(&plain[0].as_str()));
        // After "how", the common next words starting with "m" lead, best first.
        let after_how = p.suggest("m", Some("how".into()), 5);
        assert_eq!(after_how[..2], ["much", "many"]);
        // The rest is still filled by frequency: "how mars" isn't listed.
        assert_eq!(p.suggest("mars", Some("how".into()), 5), p.suggest("mars", None, 5));
        // Case of the typed prefix and of the previous word doesn't matter.
        assert_eq!(p.suggest("M", Some("How".into()), 1), ["Much"]);
        // A previous word with no next-word data changes nothing.
        assert_eq!(p.suggest("m", Some("xqzzyv".into()), 5), plain);
    }

    #[test]
    fn learned_pairs_lead_while_typing() {
        let mut p = predictor();
        // Rarer after "how" than "are" is, until it is used.
        assert_ne!(p.suggest("a", Some("how".into()), 1), ["about"]);
        p.learn_pair("how", "about");
        assert_eq!(p.suggest("a", Some("how".into()), 1), ["about"]);
    }

    #[test]
    fn ranks_by_frequency() {
        let p = predictor();
        assert_eq!(p.suggest("hel", None, 3)[0], "help");
        assert!(p.suggest("hel", None, 5).contains(&"hello".to_string()));
        assert_eq!(p.suggest("th", None, 1), vec!["the"]);
    }

    #[test]
    fn apostrophes_and_case() {
        let p = predictor();
        assert_eq!(p.suggest("dont", None, 1), vec!["don't"]);
        assert_eq!(p.suggest("Hel", None, 1), vec!["Help"]);
        assert_eq!(p.suggest("HEL", None, 1), vec!["HELP"]);
        assert_eq!(p.suggest("im", None, 1), vec!["I'm"]);
    }

    #[test]
    fn dictionary_only_ignores_what_was_learned_and_keeps_it() {
        let mut p = predictor();
        for _ in 0..3 {
            p.learn("hello");
        }
        for _ in 0..30 {
            p.learn_pair("how", "are");
        }
        p.set_use_learned(false);
        assert_eq!(p.suggest("hel", None, 1), ["help"]);
        assert_ne!(p.next_words("how".into(), 1), ["are"]);
        p.set_use_learned(true);
        assert_eq!(p.suggest("hel", None, 1), ["hello"]);
        assert_eq!(p.next_words("how".into(), 1), ["are"]);
    }

    #[test]
    fn learning_boosts() {
        let mut p = predictor();
        let before = p.suggest("hel", None, 1);
        assert_eq!(before, vec!["help"]);
        for _ in 0..3 {
            p.learn("hello");
        }
        assert_eq!(p.suggest("hel", None, 1), vec!["hello"]);
        p.learn("xqzzyv"); // not a dictionary word: never stored
        assert!(!p.learned.contains_key("xqzzyv"));
    }

    #[test]
    fn suggestions_must_save_a_click() {
        let p = predictor();
        assert!(p.suggest("hel", None, 5).contains(&"help".to_string()));
        assert!(!p.suggest("hello", None, 5).contains(&"hello".to_string()));
        assert_eq!(p.suggest("dont", None, 5), vec!["don't"]);
        assert_eq!(clicks_saved("hel", "help"), 1);
        assert_eq!(clicks_saved("hel", "hello"), 2);
        assert_eq!(clicks_saved("dont", "don't"), 3);
        assert_eq!(clicks_saved("hello", "hello"), 0);
    }

    #[test]
    fn shown_words_keep_their_slots() {
        let s = |w: &str| Some(w.to_string());
        // "helped" and "helping" stay put; "help" left, so its slot takes the best new word.
        let previous = [s("hello"), s("help"), s("helping"), None];
        let ranked = vec!["helped".to_string(), "hello".to_string(), "helping".to_string(), "helix".to_string()];
        assert_eq!(keep_slots(&previous, ranked), [s("hello"), s("helped"), s("helping"), s("helix")]);
        // Case changes in place.
        assert_eq!(keep_slots(&[s("hello"), None], vec!["HELP".into(), "HELLO".into()]), [s("HELLO"), s("HELP")]);
        // Not enough words: slots stay empty.
        assert_eq!(keep_slots(&[None, None], vec!["hello".into()]), [s("hello"), None]);
    }

    #[test]
    fn arranging_from_the_shown_strip_changes_nothing() {
        // What the app relies on to undo a misclick: arranging the same word
        // again from the strip it showed gives that strip back.
        let p = predictor();
        let mut slots = vec![None; 5];
        for typed in ["s", "sh", "sha", "shap"] {
            slots = p.arrange(typed, Some("the".into()), &slots);
        }
        assert_eq!(p.arrange("shap", Some("the".into()), &slots), slots);
        // Arranging "shap" from an empty strip can give a different order,
        // which is why the shown strip is kept.
        assert!(slots.iter().flatten().count() > 1);
    }

    #[test]
    fn typing_on_keeps_suggestions_in_place() {
        let p = predictor();
        let empty = vec![None; 5];
        let first = p.arrange("hel", None, &empty);
        let next = p.arrange("help", None, &first);
        // Every word shown for "hel" that is still a suggestion for "help"
        // is in the same slot.
        for (i, word) in first.iter().enumerate() {
            if let Some(word) = word
                && next.contains(&Some(word.clone()))
            {
                assert_eq!(next[i].as_ref(), Some(word), "{word} moved");
            }
        }
        assert!(next.iter().flatten().all(|w| w.starts_with("help")));
    }
}
