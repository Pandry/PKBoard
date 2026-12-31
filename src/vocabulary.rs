//! The words of every language in use, as one list: a `Predictor` each, whose
//! answers are ranked together.
//!
//! Each word counts by its share of its own language, so a word list made
//! from more text doesn't win for that. The previous word tells which language
//! you are in: words of one it is unlikely in count for less. With a single
//! language, the answers are its predictor's, unchanged.
//!
//! A word that several languages have is offered once, at its best rank, and
//! learned in each of them: guessing whose it was could be wrong.

use crate::corrections::{self, Corrections, Guess};
use crate::handwriting::{self, Dictionary, Reader, Reading, marks, phrase};
use crate::language::Language;
use crate::phrases::Phrases;
use crate::predict::{Before, Completion, Predictor, START, keep_slots};
use crate::{sentences, swipe};
use std::sync::{Arc, OnceLock};

/// The most a previous word can count against a language, as a logarithm
/// (e^3 = 20 times less likely): people do mix them.
const CONTEXT: f32 = 3.0;
/// The logarithm of the share of a word a language doesn't have.
const UNKNOWN: f32 = -16.0;

/// How many readings of each handwritten word are weighed with its neighbours.
const CANDIDATES: usize = 8;

/// A clone shares the words until one of the two changes them.
#[derive(Clone)]
pub struct Vocabulary {
    /// The order only settles draws.
    parts: Vec<(Language, Arc<Predictor>)>,
    /// The user's own words, which every language gets.
    personal: Vec<String>,
    /// What was typed after which two words, of any language.
    phrases: Arc<Phrases>,
}

impl Vocabulary {
    pub fn new(language: Language, words: Predictor, phrases: Phrases) -> Self {
        Vocabulary { parts: vec![(language, Arc::new(words))], personal: Vec::new(), phrases: Arc::new(phrases) }
    }

    pub fn has(&self, language: Language) -> bool {
        self.parts.iter().any(|(held, _)| *held == language)
    }

    /// Add a language's dictionary, unless it is already there. What was
    /// learned is read only now: some of it may have been forgotten since
    /// the dictionary was read, and another region of the language, which
    /// shares the file, may have more to save.
    pub fn add(&mut self, language: Language, mut dictionary: Predictor) {
        if !self.has(language) {
            self.save();
            dictionary.load_learned();
            dictionary.set_personal(&self.personal);
            self.parts.push((language, Arc::new(dictionary)));
        }
    }

    /// Keep only `languages`, in that order. While none of them is loaded,
    /// everything stays.
    pub fn keep(&mut self, languages: &[Language]) {
        let place = |language: Language| languages.iter().position(|wanted| *wanted == language);
        if self.parts.iter().any(|(language, _)| place(*language).is_some()) {
            self.save();
            self.parts.retain(|(language, _)| place(*language).is_some());
            self.parts.sort_by_key(|(language, _)| place(*language));
        }
    }

    /// The user's own words from now on.
    pub fn set_personal(&mut self, words: &[String]) {
        self.personal = words.to_vec();
        self.each(|part| part.set_personal(words));
    }

    /// Whether a language has `word`, or the user added it.
    pub fn knows(&self, word: &str) -> bool {
        self.parts.iter().any(|(_, words)| words.knows(word))
    }

    /// Whether a language spells `word`, which has a capital, without one.
    pub fn in_lowercase(&self, word: &str) -> bool {
        // "I'm" and "I", whatever another language says about "i".
        let small = word.to_lowercase();
        small != "i" && !small.starts_with("i'") && self.parts.iter().any(|(_, words)| words.form(&small, true) == Some(small.as_str()))
    }

    /// Whether `typed` can still become a word of one of the languages.
    pub fn continues(&self, typed: &str) -> bool {
        self.parts.iter().any(|(_, words)| words.continues(typed))
    }

    /// What stands before the word itself in `typed`: "l'" in "l'acqua".
    pub fn joined<'a>(&self, typed: &'a str) -> &'a str {
        let end = typed.rfind('\'').map_or(0, |at| at + 1);
        if self.joins(&typed[..end]) { &typed[..end] } else { "" }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(|(_, words)| words.is_empty())
    }

    /// Whether `typed` joins the next word without a space: "l'".
    pub fn joins(&self, typed: &str) -> bool {
        self.parts.iter().any(|(_, words)| words.joins(typed))
    }

    /// What was typed after the last two of `before`, as far as they are
    /// words. An accent left out is no other word.
    fn typed_after(&self, before: &[&str]) -> Vec<(&str, u32)> {
        let form = |word| [true, false].into_iter().find_map(|exactly| self.parts.iter().find_map(|(_, words)| words.form(word, exactly)));
        match before {
            [.., earlier, previous] => form(earlier).zip(form(previous)).map_or(Vec::new(), |(a, b)| self.phrases.after([a, b])),
            _ => Vec::new(),
        }
    }

    /// Suggestions for `typed` in fixed slots (see `Predictor::arrange`).
    /// `before`: the finished words before it, the last one nearest. A
    /// sentence's start counts as one: `predict::START`.
    pub fn arrange(&self, typed: &str, before: &[&str], previous: &[Option<String>]) -> Vec<Option<String>> {
        let after_two = self.typed_after(before);
        let previous_word = follows(before, &after_two);
        if let [(_, words)] = self.parts.as_slice() {
            return words.arrange(typed, previous_word, previous);
        }
        let mut all: Vec<Completion> = Vec::new();
        for ((_, words), context) in self.parts.iter().zip(self.context(before.last().copied())) {
            all.extend(words.completions(typed, previous_word).into_iter().map(|completion| Completion {
                next: completion.next.map(|next| next + context),
                score: completion.score - words.total() + context,
                ..completion
            }));
        }
        all.sort_by(Completion::order);
        keep_slots(previous, each_once(all.into_iter().map(|completion| completion.word)))
    }

    /// Up to `limit` words to suggest after the finished words `before`.
    pub fn next_words(&self, before: &[&str], limit: usize) -> Vec<String> {
        let after_two = self.typed_after(before);
        let Some(before) = follows(before, &after_two) else { return Vec::new() };
        if let [(_, words)] = self.parts.as_slice() {
            return words.next_words(before, limit);
        }
        let mut all = Vec::new();
        for ((_, words), context) in self.parts.iter().zip(self.context(Some(before.word))) {
            all.extend(words.scored_next_words(before, limit).into_iter().map(|(word, score)| (word, score + context)));
        }
        best(all, limit)
    }

    /// Up to `limit` words a swipe along `path` could mean, best first.
    /// `typed` is what is before it without a space: after "l'", only the
    /// languages that join words so have a say.
    pub fn swipe(&self, path: &[swipe::Point], letters: &swipe::Letters, typed: &str, before: &[&str], limit: usize) -> Vec<String> {
        let after_two = self.typed_after(before);
        let previous = follows(before, &after_two);
        let joins = self.joins(typed);
        let mut all = Vec::new();
        for ((_, words), context) in self.parts.iter().zip(self.context(before.last().copied())) {
            if !joins || words.joins(typed) {
                let shift = context - words.total();
                // More than asked for: corrections can move one up.
                all.extend(words.swipe(path, letters, previous, 2 * limit).into_iter().map(|(word, score)| (word, score + shift)));
            }
        }
        self.correct(Guess::Swipe, &mut all);
        best(all, limit)
    }

    /// Change the scores of `words`, all that such a guess could mean, by
    /// what earlier ones got wrong.
    fn correct(&self, by: Guess, words: &mut [(String, f32)]) {
        let known: Vec<&Corrections> = self.parts.iter().filter_map(|(_, words)| words.corrections(by)).collect();
        corrections::weigh(words, &known);
    }

    /// The words that these strokes mean, and up to `limit` others that they
    /// could. `typed` is what is before them without a space (see `swipe`).
    /// Unlike a swipe, they may be something that no dictionary has.
    pub fn handwritten(
        &self,
        reader: &Reader,
        sample: phrase::Sample,
        typed: &str,
        before: &[&str],
        limit: usize,
    ) -> Option<phrase::Phrase> {
        phrase::read(reader, sample, &Handwritten::new(self, typed, before), limit)
    }

    /// How much the word `previous` counts against each language: nothing for
    /// the one it is likeliest in.
    fn context(&self, previous: Option<&str>) -> Vec<f32> {
        let share = |words: &Predictor| previous.and_then(|previous| words.share(previous)).unwrap_or(UNKNOWN).max(UNKNOWN);
        let shares: Vec<f32> = self.parts.iter().map(|(_, words)| share(words)).collect();
        let most = shares.iter().copied().fold(UNKNOWN, f32::max);
        shares.into_iter().map(|share| (share - most).max(-CONTEXT)).collect()
    }

    pub fn learn(&mut self, word: &str) {
        self.each(|words| words.learn(word));
    }

    pub fn learn_pair(&mut self, previous: &str, word: &str) {
        self.each(|words| words.learn_pair(previous, word));
    }

    /// Note that the last of `words` was typed right after the other two, if
    /// each is a word of some language here, or the user's own.
    pub fn learn_phrase(&mut self, words: [&str; 3]) {
        let form = |word| self.parts.iter().find_map(|(_, words)| words.form(word, true)).map(str::to_string);
        if let [Some(a), Some(b), Some(c)] = words.map(form) {
            Arc::make_mut(&mut self.phrases).learn([&a, &b, &c]);
        }
    }

    /// See `Predictor::guess_deleted`.
    pub fn guess_deleted(&mut self, by: Guess, word: &str) {
        self.each(|words| words.guess_deleted(by, word));
    }

    /// See `Predictor::guess_kept`.
    pub fn guess_kept(&mut self, by: Guess, word: &str, wrong: &[String]) {
        self.each(|words| words.guess_kept(by, word, wrong));
    }

    /// Forget that `word` was ever used.
    pub fn unlearn(&mut self, word: &str) {
        self.each(|words| words.unlearn(word));
        Arc::make_mut(&mut self.phrases).unlearn(word);
    }

    pub fn set_use_learned(&mut self, on: bool) {
        self.each(|words| words.set_use_learned(on));
    }

    pub fn save(&mut self) {
        for (_, words) in self.parts.iter_mut().filter(|(_, words)| words.unsaved()) {
            Arc::make_mut(words).save();
        }
        if self.phrases.unsaved()
            && let Err(err) = Arc::make_mut(&mut self.phrases).save()
        {
            eprintln!("pkboard: could not save the phrases you typed: {err}");
        }
    }

    /// Forget what was learned in every language here. The error names a file
    /// that couldn't be written; the others are still cleared.
    pub fn forget(&mut self) -> Result<(), String> {
        let mut result = Arc::make_mut(&mut self.phrases).forget();
        for (_, words) in &mut self.parts {
            result = result.and(Arc::make_mut(words).forget());
        }
        result
    }

    fn each(&mut self, act: impl Fn(&mut Predictor)) {
        self.parts.iter_mut().for_each(|(_, words)| act(Arc::make_mut(words)));
    }
}

/// The last words of `before`, with what was `typed` after the two.
fn follows<'a>(before: &[&'a str], typed: &'a [(&'a str, u32)]) -> Option<Before<'a>> {
    let (word, rest) = before.split_last()?;
    Some(Before { word, earlier: rest.last().copied(), typed })
}

/// The `limit` best words, each once.
fn best(mut words: Vec<(String, f32)>, limit: usize) -> Vec<String> {
    words.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut words = each_once(words.into_iter().map(|(word, _)| word));
    words.truncate(limit);
    words
}

fn each_once(words: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    words.filter(|word| seen.insert(word.clone())).collect()
}

/// The finished words that the next one follows, after `before` and then
/// `marked`, a word with its punctuation: none after a comma, and the start of
/// a sentence after a full stop.
fn followed_by_written<'a>(before: Vec<&'a str>, marked: &'a str) -> Vec<&'a str> {
    if sentences::ends(marked) { vec![START] } else { marks::followed(before, marks::bare(marked), marked) }
}

/// The words to look for in handwriting after `typed` and the finished words
/// `before` it.
struct Handwritten<'a> {
    vocabulary: &'a Vocabulary,
    typed: &'a str,
    before: &'a [&'a str],
    /// The dictionaries for the first word, and for the others: preparing them
    /// takes longer than finding a word.
    first: OnceLock<Vec<Dictionary<'a>>>,
    others: OnceLock<Vec<Dictionary<'a>>>,
}

impl<'a> Handwritten<'a> {
    fn new(vocabulary: &'a Vocabulary, typed: &'a str, before: &'a [&'a str]) -> Handwritten<'a> {
        Handwritten { vocabulary, typed, before, first: OnceLock::new(), others: OnceLock::new() }
    }

    fn dictionaries(&self, typed: &str, before: &[&str]) -> Vec<Dictionary<'a>> {
        let after_two = self.vocabulary.typed_after(before);
        let previous = follows(before, &after_two);
        let joins = self.vocabulary.joins(typed);
        let parts = self.vocabulary.parts.iter().zip(self.vocabulary.context(before.last().copied()));
        let fitting = parts.filter(|((_, words), _)| !joins || words.joins(typed));
        fitting.map(|((_, words), context)| words.handwriting(previous, context - words.total())).collect()
    }
}

impl phrase::Words for Handwritten<'_> {
    fn find(&self, reading: &Reading, first: bool, least: f32, work: &mut usize) -> Vec<(String, f32)> {
        let dictionaries = if first {
            self.first.get_or_init(|| self.dictionaries(self.typed, self.before))
        } else {
            self.others.get_or_init(|| self.dictionaries("", &[]))
        };
        let mut found = reading.choose(reading.words(dictionaries, least, CANDIDATES, work), CANDIDATES);
        // Which punctuation is there says nothing of the word.
        let mut bare: Vec<(String, f32)> = found.iter().map(|(word, score)| (marks::bare(word).to_string(), *score)).collect();
        self.vocabulary.correct(Guess::Writing, &mut bare);
        found.iter_mut().zip(bare).for_each(|(found, (_, score))| found.1 = score);
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        found
    }

    fn after(&self, written: &[&str], words: &[(String, f32)]) -> Vec<f32> {
        let before = written.iter().copied().fold(self.before.to_vec(), followed_by_written);
        if before.is_empty() {
            return vec![0.0; words.len()];
        }
        // Nor does what is in brackets follow from what is before them.
        let opens: Vec<bool> = words.iter().map(|(word, _)| marks::opens(word)).collect();
        let words: &Vec<(String, f32)> = &words.iter().map(|(word, score)| (marks::bare(word).to_string(), *score)).collect();
        let after_two = self.vocabulary.typed_after(&before);
        // How likely each is in the language where it is likeliest.
        let likeliest = |previous: Option<Before>| {
            let mut most = vec![None; words.len()];
            for ((_, part), context) in self.vocabulary.parts.iter().zip(self.vocabulary.context(previous.map(|before| before.word))) {
                for (most, used) in most.iter_mut().zip(part.used_after(previous, words)) {
                    let used = used.map(|used| used - part.total() + context);
                    *most = if used.unwrap_or(f32::MIN) > most.unwrap_or(f32::MIN) { used } else { *most };
                }
            }
            most
        };
        let (after, alone) = (likeliest(follows(&before, &after_two)), likeliest(None));
        after
            .into_iter()
            .zip(alone)
            .map(|(after, alone)| after.zip(alone).map_or(0.0, |(after, alone)| handwriting::USE * (after - alone)))
            .zip(opens)
            .map(|(after, opens)| if opens { 0.0 } else { after })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::next_lists;
    use crate::predict::Paths;
    use crate::swipe::tests::{Noise, draw, qwerty};
    use std::path::{Path, PathBuf};

    fn part(code: &str, learned: &Path) -> (Language, Predictor) {
        let data = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data"));
        let language = Language::of_locale(code).unwrap();
        let words = Predictor::load(Paths {
            words: Some(data.join(language.file("words"))),
            hunspell: None,
            next: Some(data.join(language.data_file("next"))),
            learned: learned.join(language.file("learned")),
            learned_next: learned.join(language.file("learned_next")),
            learned_swipes: learned.join(language.file("learned_swipes")),
            learned_writing: learned.join(language.file("learned_writing")),
        });
        (language, words)
    }

    fn shared((language, words): (Language, Predictor)) -> (Language, Arc<Predictor>) {
        (language, Arc::new(words))
    }

    fn vocabulary(codes: &[&str], learned: &Path) -> Vocabulary {
        Vocabulary {
            parts: codes.iter().map(|code| part(code, learned)).map(shared).collect(),
            personal: Vec::new(),
            phrases: Arc::new(Phrases::load(Some(learned.join("learned_phrases.txt")))),
        }
    }

    fn both() -> Vocabulary {
        vocabulary(&["en", "it"], Path::new("/nonexistent"))
    }

    fn strip(words: &Vocabulary, typed: &str, previous: Option<&str>) -> Vec<String> {
        words.arrange(typed, previous.as_slice(), &vec![None; 5]).into_iter().flatten().collect()
    }

    #[test]
    fn names_keep_their_capital() {
        let words = both();
        assert!(["Hello", "How", "Perché"].iter().all(|word| words.in_lowercase(word)));
        assert!(["I", "I'm", "Monday", "Francia", "Xyzzy", ""].iter().all(|word| !words.in_lowercase(word)));
    }

    /// Lists of next words, as in `next_lists::tests::file`.
    type Next = &'static [(&'static str, &'static [(&'static str, u8)])];

    /// Languages with made-up lists, as (code, words, next words). One without
    /// counts has only a dictionary.
    fn made_up(name: &str, parts: &[(&str, &str, Next)]) -> Vocabulary {
        let dir = std::env::temp_dir().join(format!("pkboard-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: String, text: &[u8]| {
            std::fs::write(dir.join(&name), text).unwrap();
            Some(dir.join(name))
        };
        let read = |&(code, words, next): &(&str, &str, Next)| {
            let counted = words.contains(' ');
            if !counted {
                file(format!("{code}.aff"), b"SET UTF-8\n");
            }
            let list = file(format!("{code}.dic"), words.as_bytes());
            let paths = Paths {
                words: list.clone().filter(|_| counted),
                hunspell: list.filter(|_| !counted),
                next: file(format!("{code}.next"), &next_lists::tests::file(next)),
                learned: "/nonexistent/learned".into(),
                learned_next: "/nonexistent/learned_next".into(),
                learned_swipes: "/nonexistent/learned_swipes".into(),
                learned_writing: "/nonexistent/learned_writing".into(),
            };
            (Language::of_locale(code).unwrap(), Predictor::load(paths))
        };
        let parts = parts.iter().map(read).map(shared).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        Vocabulary { parts, personal: Vec::new(), phrases: Arc::default() }
    }

    #[test]
    fn handwriting_is_read_in_every_language() {
        let reader = crate::handwriting::Reader::new().unwrap();
        let words = both();
        for (word, strokes) in crate::handwriting::tests::samples(include_str!("../tests/ink.txt")) {
            for previous in [None, Some("the"), Some("che")] {
                let found = words.handwritten(&reader, phrase::Sample::alone(&strokes), "", previous.as_slice(), 5).unwrap();
                assert_eq!(found.words.join(" "), word, "after {previous:?}");
                // Each once, though both languages may have it.
                assert!(found.others.iter().enumerate().all(|(i, other)| other.text != word && !found.others[..i].contains(other)));
            }
        }
    }

    #[test]
    fn written_words_count_after_each_other_in_any_language() {
        let words = both();
        let listen = Handwritten::new(&words, "", &[]);
        let scored = |list: &[&str]| list.iter().map(|word| (word.to_string(), 0.0)).collect::<Vec<_>>();
        let after = |previous: &str, list: &[&str]| phrase::Words::after(&listen, &[previous], &scored(list));
        for (previous, next, other) in [("thank", "you", "yon"), ("per", "favore", "favola")] {
            let scores = after(previous, &[next, other]);
            assert!(scores[0] > scores[1] + 0.5, "{previous}: {scores:?}");
        }
        // Nothing follows from what is before a sign, but a sentence has its own
        // first words. After an abbreviation there is none.
        assert_eq!(after("thank,", &["you", "yon"]), [0.0; 2]);
        assert_eq!(after("thank", &["(you", "you."])[0], 0.0);
        assert!(after("thank", &["(you", "you."])[1] > 0.5);
        let scores = after("so.", &["I", "me"]);
        assert!(scores[0] > scores[1] + 0.5, "{scores:?}");
        assert_eq!(after("etc.", &["I", "me"]), [0.0; 2]);
        let second = |written: &[&str]| phrase::Words::after(&listen, written, &scored(&["am"]));
        assert_eq!(second(&["so.", "I"]), phrase::Words::after(&Handwritten::new(&words, "", &[START]), &["I"], &scored(&["am"])));
        // One language's word makes the other's less likely.
        let scores = after("adesso", &["andiamo", "because"]);
        assert!(scores[0] > scores[1], "{scores:?}");
        // What no dictionary has doesn't say anything, on either side.
        assert_eq!(after("the", &["zorgblat"]), [0.0]);
        assert!(after("zorgblat", &["the", "che"]).iter().all(|score| score.abs() < 0.01));
    }

    #[test]
    fn a_written_word_counts_by_its_share_of_its_language() {
        // The sample is a little nearer to "mininum", which English has more
        // of, but as a rare word.
        let ink = crate::handwriting::tests::samples(include_str!("../tests/ink.txt"));
        let (_, strokes) = ink.iter().find(|(word, _)| word == "minimum").unwrap();
        let words = made_up("written", &[("en", "the 890000\nmininum 1000\n", &[]), ("it", "a 60\nminimum 40\n", &[])]);
        let found = words.handwritten(&Reader::new().unwrap(), phrase::Sample::alone(strokes), "", &[], 5).unwrap();
        assert_eq!(found.words, ["minimum"]);
        assert!(found.others.contains(&phrase::Other { at: 0..1, text: "mininum".into() }), "{:?}", found.others);
    }

    /// The first sample of `ink`, read with these words.
    fn reading_of(ink: &str, words: &Vocabulary) -> String {
        let ink = crate::handwriting::tests::samples(ink);
        words.handwritten(&Reader::new().unwrap(), phrase::Sample::alone(&ink[0].1), "", &[], 5).unwrap().words.join(" ")
    }

    /// "casa", which could be "cosa" as well.
    const UNCLEAR: &str = include_str!("../tests/unclear.txt");

    #[test]
    fn your_own_words_are_read() {
        let mut words = made_up("own", &[("en", "the 890000\n", &[])]);
        assert_ne!(reading_of(UNCLEAR, &words), "Casa");
        words.set_personal(&["Casa".to_string()]);
        assert_eq!(reading_of(UNCLEAR, &words), "Casa");
    }

    #[test]
    fn a_wrong_reading_gives_way_and_says_nothing_about_swipes() {
        let words = made_up("wrong", &[("en", "the 890000\ncosa 1000\ncasa 1000\n", &[])]);
        let first = reading_of(UNCLEAR, &words);
        let other = if first == "casa" { "cosa" } else { "casa" };
        let after = |by, times| {
            let mut words = words.clone();
            (0..times).for_each(|_| words.guess_kept(by, other, std::slice::from_ref(&first)));
            reading_of(UNCLEAR, &words)
        };
        assert_eq!(after(Guess::Writing, 2), other);
        assert_eq!(after(Guess::Swipe, 2), first);
    }

    #[test]
    fn a_sign_doesnt_hide_a_correction() {
        let mut words = made_up("signs", &[("en", "the 890000\ncosa 1000\ncasa 1000\n", &[])]);
        let ink = crate::handwriting::tests::samples(UNCLEAR);
        let mut strokes = ink[0].1.clone();
        let points = || ink[0].1.iter().flatten();
        let (right, low) = points().fold((f32::MIN, f32::MIN), |(x, y), p| (x.max(p.0), y.max(p.1)));
        strokes.push(vec![(right + 24.0, low - 6.0), (right + 25.0, low + 2.0), (right + 20.0, low + 16.0)]);
        let read = |words: &Vocabulary| {
            words.handwritten(&Reader::new().unwrap(), phrase::Sample::alone(&strokes), "", &[], 5).unwrap().words.join(" ")
        };
        let first = read(&words);
        let bare = first.trim_end_matches(',').to_string();
        assert!(first.ends_with(',') && ["casa", "cosa"].contains(&bare.as_str()), "{first}");
        let other = if bare == "casa" { "cosa" } else { "casa" };
        (0..2).for_each(|_| words.guess_kept(Guess::Writing, other, std::slice::from_ref(&bare)));
        assert_eq!(read(&words), format!("{other},"));
    }

    #[test]
    fn a_phrase_helps_reading_after_and_among_written_words() {
        let other = if reading_of(UNCLEAR, &both()) == "casa" { "cosa" } else { "casa" };
        let mut words = both();
        let ink = crate::handwriting::tests::samples(UNCLEAR);
        let read = |words: &Vocabulary, before: &[&str]| {
            words.handwritten(&Reader::new().unwrap(), phrase::Sample::alone(&ink[0].1), "", before, 5).unwrap().words.join(" ")
        };
        let unlearned = read(&words, &["quando", "dove"]);
        for _ in 0..20 {
            words.learn_phrase(["quando", "dove", other]);
        }
        assert_eq!((unlearned != other, read(&words, &["quando", "dove"]) == other), (true, true));
        assert_eq!(read(&words, &["sempre", "dove"]), unlearned);
        // The first of the written words may follow one that was typed.
        let scored = [(other.to_string(), 0.0)];
        let after = |before: &[&str], written: &[&str]| phrase::Words::after(&Handwritten::new(&words, "", before), written, &scored)[0];
        assert!(after(&["quando"], &["dove"]) > after(&["sempre"], &["dove"]));
        assert!(after(&[], &["quando", "dove"]) > after(&[], &["sempre", "dove"]));
    }

    #[test]
    fn a_clone_keeps_what_it_had() {
        let mut words = both();
        let before = words.clone();
        words.guess_deleted(Guess::Writing, "the");
        words.set_personal(&["Pandolfi".to_string()]);
        assert!(words.knows("Pandolfi") && !before.knows("Pandolfi"));
        let known = |words: &Vocabulary| words.parts[0].1.corrections(Guess::Writing).unwrap().text();
        assert_eq!((known(&words).as_str(), known(&before).as_str()), ("the 1\n", ""));
    }

    /// What the program makes of each sample: how many ms it took, the words,
    /// and what else each could be. PKBOARD_INK is a file of samples, PKBOARD_LANGUAGES
    /// such as "en it", and PKBOARD_MODEL a network other than the built-in one.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn handwriting_readings() {
        let setting = |name| std::env::var(name).ok();
        let ink = std::fs::read_to_string(setting("PKBOARD_INK").unwrap()).unwrap();
        let reader = setting("PKBOARD_MODEL").map_or_else(Reader::new, |path| Reader::load(&std::fs::read(path).unwrap())).unwrap();
        let languages = setting("PKBOARD_LANGUAGES").unwrap();
        let words = vocabulary(&languages.split(' ').collect::<Vec<_>>(), Path::new("/nonexistent"));
        for (_, strokes) in crate::handwriting::tests::samples(&ink) {
            let begun = std::time::Instant::now();
            let found = words.handwritten(&reader, phrase::Sample::alone(&strokes), "", &[], 4);
            let took = begun.elapsed().as_secs_f32() * 1000.0;
            let phrase = found.unwrap_or(phrase::Phrase { words: Vec::new(), others: Vec::new() });
            let others: String =
                phrase.others.iter().map(|phrase::Other { at, text }| format!("\t{} {} {text}", at.start, at.end)).collect();
            println!("\nread\t{took:.1}\t{}{others}", phrase.words.join(" "));
        }
    }

    /// English counts are from ten thousand times more text than Italian ones.
    /// "a" is as common in both, so it doesn't tell the language.
    fn unequal(name: &str) -> Vocabulary {
        let english = "the 890000\na 100000\nzone 5000\ntable 1000\ncote 1000\n";
        let italian = "a 10\ntango 40\nzebra 10\ncoté 40\n";
        let (after_en, after_it): (Next, Next) = (&[("a", &[("zone", 1), ("table", 110)])], &[("a", &[("tango", 8), ("zebra", 15)])]);
        made_up(name, &[("en", english, after_en), ("it", italian, after_it)])
    }

    #[test]
    fn a_list_from_more_text_does_not_win_for_that() {
        let words = unequal("share");
        assert_eq!(strip(&words, "ta", None), ["tango", "table"]);
        let letters = qwerty();
        let path = draw(&letters, "cote", 0.0, &mut Noise(7));
        assert_eq!(words.swipe(&path, &letters, "", &[], 2), ["coté", "cote"]);
    }

    #[test]
    fn nor_does_it_among_next_words() {
        let words = unequal("next");
        assert_eq!(words.next_words(&["a"], 4), ["zone", "tango", "zebra", "table"]);
        assert_eq!(strip(&words, "ta", Some("a")), ["tango", "table"]);
    }

    #[test]
    fn a_word_without_a_count_ranks_between_common_and_rare_ones() {
        let words = made_up("unranked", &[("en", "the 1000000\ntable 100000\ntabard 3\n", &[]), ("it", "1\ntaberna\n", &[])]);
        assert_eq!(strip(&words, "tab", None), ["table", "taberna", "tabard"]);
    }

    #[test]
    fn one_language_answers_as_its_predictor() {
        let none = Path::new("/nonexistent");
        let (words, (_, predictor)) = (vocabulary(&["en"], none), part("en", none));
        for (typed, previous) in [("h", None), ("m", Some("how")), ("dont", None)] {
            assert_eq!(strip(&words, typed, previous), predictor.suggest(typed, previous.map(Before::from), 5));
        }
        assert_eq!(words.next_words(&["how"], 5), predictor.next_words("how".into(), 5));
    }

    #[test]
    fn both_languages_are_suggested_and_a_shared_word_once() {
        let words = both();
        assert_eq!(strip(&words, "buongior", None)[0], "buongiorno");
        assert_eq!(strip(&words, "tomorro", None)[0], "tomorrow");
        // "in" and "come" are in both lists.
        for typed in ["i", "com"] {
            let all: Vec<String> = words.arrange(typed, &[], &vec![None; 5000]).into_iter().flatten().collect();
            let once: std::collections::HashSet<&String> = all.iter().collect();
            assert_eq!(once.len(), all.len(), "{typed}");
        }
        assert_eq!(words.next_words(&["grazie"], 1), ["per"]);
        assert_eq!(words.next_words(&["how"], 1), ["to"]);
    }

    #[test]
    fn the_previous_word_tells_the_language() {
        let words = both();
        let first = |typed: &str, previous| strip(&words, typed, previous).swap_remove(0);
        // Neither word is a listed next word of the ones before it.
        assert_eq!(first("per", Some("yesterday")), "person");
        assert_ne!(first("per", Some("ieri")), "person");
        // A name says nothing.
        assert_eq!(words.context(Some("xqzzyv")), [0.0, 0.0]);
        assert_eq!(words.context(Some("buongiorno")), [-CONTEXT, 0.0]);
    }

    #[test]
    fn elisions_are_italian_only() {
        let words = both();
        assert!(words.joins("l'") && !words.joins("don'"));
        assert_eq!(strip(&words, "dont", None)[0], "don't");
        assert_eq!(strip(&words, "l'acq", None)[0], "l'acqua");
        // After "l'", the path of "house" can only mean an Italian word.
        let letters = qwerty();
        let path = draw(&letters, "house", 0.0, &mut Noise(7));
        assert_eq!(words.swipe(&path, &letters, "", &[], 1), ["house"]);
        assert!(!words.swipe(&path, &letters, "l'", &[], 6).contains(&"house".to_string()));
    }

    #[test]
    fn words_are_learned_in_every_language_that_has_them() {
        let dir = std::env::temp_dir().join(format!("pkboard-vocabulary-{}", std::process::id()));
        let mut words = vocabulary(&["en", "it"], &dir);
        for word in ["world", "l'acqua", "come", "xqzzyv"] {
            words.learn(word);
        }
        words.learn_pair("come", "stai");
        // Dropping a language saves it first.
        words.keep(&[Language::of_locale("it").unwrap()]);
        words.save();
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        let learned = [read("learned.txt"), read("learned.it.txt"), read("learned_next.txt"), read("learned_next.it.txt")];
        let mut words = vocabulary(&["en", "it"], &dir);
        let forgot = words.forget();
        let left = [read("learned.txt"), read("learned.it.txt"), read("learned_next.it.txt")].concat();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(learned, ["come 1\nworld 1\n", "acqua 1\ncome 1\n", "", "come stai 1\n"]);
        assert_eq!((forgot, left.as_str()), (Ok(()), ""));
    }

    #[test]
    fn two_words_say_more_than_one() {
        let dir = std::env::temp_dir().join(format!("pkboard-two-{}", std::process::id()));
        let mut words = vocabulary(&["en", "it"], &dir);
        words.set_personal(&["Pandolfi".to_string()]);
        // As typed: the phrase and its last two words.
        let phrases = [
            ["how", "are", "things"],
            ["who", "are", "they"],
            ["Mister", "Pandolfi", "said"],
            ["ho", "un", "meeting"],
            ["un", "meeting", "domani"],
        ];
        for [a, b, c] in phrases {
            for _ in 0..3 {
                words.learn_pair(b, c);
                words.learn_phrase([a, b, c]);
            }
        }
        let first = |words: &Vocabulary, before: &[&str]| words.next_words(before, 1).pop();
        for [a, b, c] in phrases {
            assert_eq!(first(&words, &[a, b]).as_deref(), Some(c), "after {a} {b}");
            assert_eq!(words.arrange(&c[..1], &[a, b], &[None])[0].as_deref(), Some(c));
        }
        // What isn't a word is in no phrase, and is no reason to guess.
        words.learn_phrase(["how", "xqzzyv", "things"]);
        words.learn_phrase(["how", "are", "xqzzyv"]);
        assert!(!words.next_words(&["how", "are"], 9).contains(&"xqzzyv".to_string()));
        assert_eq!(words.next_words(&["xqzzyv", "are"], 5), words.next_words(&["are"], 5));
        words.save();
        let read = || std::fs::read_to_string(dir.join("learned_phrases.txt")).unwrap();
        let saved = read();
        // With learning off none of it counts, but it stays.
        words.set_use_learned(false);
        assert_eq!(first(&words, &["ho", "un"]), first(&vocabulary(&["en", "it"], Path::new("/nonexistent")), &["ho", "un"]));
        words.set_use_learned(true);
        words.unlearn("Pandolfi");
        words.save();
        let without = read();
        words.forget().unwrap();
        let forgotten = (read(), first(&words, &["ho", "un"]) == Some("meeting".into()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(saved, "how are things 3\nwho are they 3\nmister pandolfi said 3\nho un meeting 3\nun meeting domani 3\n");
        assert_eq!(without, saved.replace("mister pandolfi said 3\n", ""));
        assert_eq!(forgotten, (String::new(), false));
    }

    #[test]
    fn a_phrase_helps_a_swipe_but_a_correction_wins() {
        let (letters, before) = (qwerty(), ["say", "me"]);
        let mut words = vocabulary(&["en"], Path::new("/nonexistent"));
        // Halfway between the paths of the two.
        let [path, other] = ["hell", "hello"].map(|word| draw(&letters, word, 0.0, &mut Noise(7)));
        let path = [path, other[other.len() - 12..other.len() - 5].to_vec()].concat();
        let first = |words: &Vocabulary, before: &[&str]| words.swipe(&path, &letters, "", before, 1).pop().unwrap();
        for _ in 0..3 {
            words.learn_phrase(["say", "me", "hell"]);
        }
        assert_eq!((first(&words, &["me"]), first(&words, &before)), ("hello".into(), "hell".into()));
        // Now "hello" is meant there, and picked.
        for _ in 0..2 {
            words.guess_kept(Guess::Swipe, "hello", &["hell".into()]);
            words.learn_phrase(["say", "me", "hello"]);
        }
        assert_eq!(first(&words, &before), "hello");
    }

    #[test]
    fn your_own_words_are_in_every_language() {
        let none = Path::new("/nonexistent");
        let mut words = vocabulary(&["en"], none);
        assert!(words.knows("dont") && !words.knows("Pandolfi") && !words.knows("buongiorno"));
        words.set_personal(&["Pandolfi".to_string()]);
        let (it, italian) = part("it", none);
        // One that is loaded later gets them too.
        words.add(it, italian);
        assert!(words.parts.iter().all(|(_, words)| words.knows("pandolfi")) && words.knows("buongiorno"));
        assert_eq!(strip(&words, "pando", None)[0], "Pandolfi");
        // Offered once, though both have it.
        assert_eq!(strip(&words, "pando", None).iter().filter(|word| *word == "Pandolfi").count(), 1);
        for before in ["hello", "ciao"] {
            for _ in 0..30 {
                words.learn_pair(before, "Pandolfi");
            }
            assert_eq!(words.next_words(&[before], 1), ["Pandolfi"]);
        }
        let letters = qwerty();
        let path = draw(&letters, "pandolfi", 0.0, &mut Noise(7));
        assert_eq!(words.swipe(&path, &letters, "", &[], 1), ["Pandolfi"]);
        assert_eq!((words.joined("l'acqua"), words.joined("don't"), words.joined("acqua")), ("l'", "", ""));
    }

    #[test]
    fn regions_share_what_was_learned() {
        let dir = std::env::temp_dir().join(format!("pkboard-regions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("list"), "gut 5\nservus 5\n").unwrap();
        let [germany, austria] = ["de_DE", "de_AT"].map(|code| Language::of_locale(code).unwrap());
        let dictionary = || {
            let [learned, learned_next, learned_swipes, learned_writing] =
                ["learned", "learned_next", "learned_swipes", "learned_writing"].map(|name| dir.join(name));
            Predictor::dictionary(Paths {
                words: Some(dir.join("list")),
                hunspell: None,
                next: None,
                learned,
                learned_next,
                learned_swipes,
                learned_writing,
            })
        };
        let mut words = Vocabulary::new(germany, dictionary(), Phrases::default());
        let loaded = dictionary();
        // Typed while the other region's list was loading.
        words.learn("gut");
        words.add(austria, loaded);
        words.keep(&[austria]);
        words.learn("servus");
        words.save();
        let learned = std::fs::read_to_string(dir.join("learned")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(learned, "gut 1\nservus 1\n");
    }

    #[test]
    fn languages_stay_until_others_are_loaded() {
        let none = Path::new("/nonexistent");
        let [en, it] = ["en", "it"].map(|code| Language::of_locale(code).unwrap());
        let mut words = vocabulary(&["en"], none);
        words.keep(&[it]);
        assert!(words.has(en));
        words.add(it, part("it", none).1);
        words.keep(&[it, en]);
        assert_eq!(words.parts.iter().map(|(language, _)| *language).collect::<Vec<_>>(), [it, en]);
        words.keep(&[it]);
        assert!(!words.has(en));
    }

    #[test]
    fn sloppy_swipes_find_words_of_both_languages() {
        let (words, letters) = (both(), qwerty());
        for code in ["words.txt", "words.it.txt"] {
            let text = std::fs::read_to_string(format!("{}/data/{code}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let common = text.lines().filter_map(|line| line.split_once(' ')).map(|(word, _)| word).filter(|word| !word.ends_with('*'));
            let (mut noise, mut first, mut shown, mut total) = (Noise(7), 0, 0, 0);
            for word in common.take(3000).step_by(40).filter(|word| word.len() > 2) {
                let path = draw(&letters, &crate::language::unaccented(word), 0.25, &mut noise);
                let found = words.swipe(&path, &letters, "", &[], 5);
                total += 1;
                first += usize::from(found.first().is_some_and(|found| found == word));
                shown += usize::from(found.iter().any(|found| found == word));
            }
            let (first, shown) = (first as f32 / total as f32, shown as f32 / total as f32);
            assert!(first > 0.7 && shown > 0.9, "{code}: first {first}, among five {shown}");
        }
    }

    /// How often each word comes first in `tries` sloppy swipes of it, taking
    /// turns. `correct`: the user picks the right one whenever it doesn't.
    fn first_of_two(words: &mut Vocabulary, pair: [&str; 2], tries: usize, correct: bool) -> [usize; 2] {
        let (letters, mut noise, mut first) = (qwerty(), Noise(7), [0; 2]);
        for i in 0..2 * tries {
            let meant = pair[i % 2];
            let found = words.swipe(&draw(&letters, meant, 0.25, &mut noise), &letters, "", &[], 6);
            first[i % 2] += usize::from(found.first().is_some_and(|found| found == meant));
            if correct && found.iter().any(|found| found == meant) {
                let wrong: Vec<String> = found.into_iter().take(1).filter(|found| found != meant).collect();
                words.guess_kept(Guess::Swipe, meant, &wrong);
            }
        }
        first
    }

    #[test]
    fn corrections_keep_both_of_two_similar_words() {
        for pair in [["hell", "hello"], ["for", "four"], ["on", "ion"], ["if", "of"]] {
            let mut words = vocabulary(&["en"], Path::new("/nonexistent"));
            let before = first_of_two(&mut words, pair, 100, false);
            let after = first_of_two(&mut words, pair, 100, true);
            assert!(
                (0..2).all(|i| after[i] + 5 >= before[i]) && after.iter().sum::<usize>() > before.iter().sum(),
                "{pair:?} {before:?} {after:?}"
            );
        }
    }

    #[test]
    fn a_correction_brings_back_a_word_that_was_not_offered() {
        let (letters, mut noise) = (qwerty(), Noise(7));
        let mut words = vocabulary(&["en"], Path::new("/nonexistent"));
        let path = draw(&letters, "hello", 0.25, &mut noise);
        let offered = |words: &Vocabulary, limit| words.swipe(&path, &letters, "", &[], limit);
        let found = offered(&words, 3);
        for _ in 0..2 {
            words.guess_kept(Guess::Swipe, &found[2], &found[..2]);
        }
        assert!(offered(&words, 2).contains(&found[2]));
    }

    #[test]
    fn two_picks_take_no_common_word_away() {
        let (letters, mut noise) = (qwerty(), Noise(7));
        let mut words = vocabulary(&["en"], Path::new("/nonexistent"));
        for _ in 0..2 {
            words.guess_kept(Guess::Swipe, "four", &["for".into()]);
            words.learn("four");
        }
        let finds = |word: &String| word == "for";
        let found =
            (0..100).filter(|_| words.swipe(&draw(&letters, "for", 0.25, &mut noise), &letters, "", &[], 6).first().is_some_and(finds));
        assert!(found.count() > 50);
    }
}
