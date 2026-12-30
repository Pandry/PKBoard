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

use crate::corrections::{self, Corrections};
use crate::language::Language;
use crate::predict::{Completion, Predictor, keep_slots};
use crate::swipe;

/// The most a previous word can count against a language, as a logarithm
/// (e^3 = 20 times less likely): people do mix them.
const CONTEXT: f32 = 3.0;
/// The logarithm of the share of a word a language doesn't have.
const UNKNOWN: f32 = -16.0;

pub struct Vocabulary {
    /// The order only settles draws.
    parts: Vec<(Language, Predictor)>,
    /// The user's own words, which every language gets.
    personal: Vec<String>,
}

impl Vocabulary {
    pub fn new(language: Language, words: Predictor) -> Self {
        Vocabulary { parts: vec![(language, words)], personal: Vec::new() }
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
            self.parts.push((language, dictionary));
        }
    }

    /// Keep only `languages`, in that order. While none of them is loaded,
    /// everything stays.
    pub fn keep(&mut self, languages: &[Language]) {
        let place = |language: Language| languages.iter().position(|wanted| *wanted == language);
        if self.parts.iter().any(|(language, _)| place(*language).is_some()) {
            for (_, words) in self.parts.iter_mut().filter(|(language, _)| place(*language).is_none()) {
                words.save();
            }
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

    /// Suggestions for `typed` in fixed slots (see `Predictor::arrange`).
    pub fn arrange(&self, typed: &str, previous_word: Option<&str>, previous: &[Option<String>]) -> Vec<Option<String>> {
        if let [(_, words)] = self.parts.as_slice() {
            return words.arrange(typed, previous_word, previous);
        }
        let mut all: Vec<Completion> = Vec::new();
        for ((_, words), context) in self.parts.iter().zip(self.context(previous_word)) {
            let next_total = previous_word.map_or(0.0, |previous| words.next_total(previous));
            all.extend(words.completions(typed, previous_word).into_iter().map(|completion| Completion {
                next: completion.next.map(|next| next - next_total + context),
                score: completion.score - words.total() + context,
                ..completion
            }));
        }
        all.sort_by(Completion::order);
        keep_slots(previous, each_once(all.into_iter().map(|completion| completion.word)))
    }

    /// Up to `limit` words to suggest after the finished word `previous`.
    pub fn next_words(&self, previous: &str, limit: usize) -> Vec<String> {
        if let [(_, words)] = self.parts.as_slice() {
            return words.next_words(previous, limit);
        }
        let mut all = Vec::new();
        for ((_, words), context) in self.parts.iter().zip(self.context(Some(previous))) {
            let shift = context - words.next_total(previous);
            all.extend(words.scored_next_words(previous, limit).into_iter().map(|(word, score)| (word, score + shift)));
        }
        best(all, limit)
    }

    /// Up to `limit` words a swipe along `path` could mean, best first.
    /// `typed` is what is before it without a space: after "l'", only the
    /// languages that join words so have a say.
    pub fn swipe(&self, path: &[swipe::Point], letters: &swipe::Letters, typed: &str, previous: Option<&str>, limit: usize) -> Vec<String> {
        let joins = self.joins(typed);
        let mut all = Vec::new();
        for ((_, words), context) in self.parts.iter().zip(self.context(previous)) {
            if !joins || words.joins(typed) {
                let shift = context - words.total();
                // More than asked for: corrections can move one up.
                all.extend(words.swipe(path, letters, previous, 2 * limit).into_iter().map(|(word, score)| (word, score + shift)));
            }
        }
        let known: Vec<&Corrections> = self.parts.iter().filter_map(|(_, words)| words.corrections()).collect();
        corrections::weigh(&mut all, &known);
        best(all, limit)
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

    /// See `Predictor::swipe_deleted`.
    pub fn swipe_deleted(&mut self, word: &str) {
        self.each(|words| words.swipe_deleted(word));
    }

    /// See `Predictor::swipe_kept`.
    pub fn swipe_kept(&mut self, word: &str, wrong: &[String]) {
        self.each(|words| words.swipe_kept(word, wrong));
    }

    /// Forget that `word` was ever used.
    pub fn unlearn(&mut self, word: &str) {
        self.each(|words| words.unlearn(word));
    }

    pub fn set_use_learned(&mut self, on: bool) {
        self.each(|words| words.set_use_learned(on));
    }

    pub fn save(&mut self) {
        self.each(Predictor::save);
    }

    /// Forget what was learned in every language here. The error names a file
    /// that couldn't be written; the others are still cleared.
    pub fn forget(&mut self) -> Result<(), String> {
        let mut result = Ok(());
        for (_, words) in &mut self.parts {
            result = result.and(words.forget());
        }
        result
    }

    fn each(&mut self, act: impl Fn(&mut Predictor)) {
        self.parts.iter_mut().for_each(|(_, words)| act(words));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::predict::Paths;
    use crate::swipe::tests::{Noise, draw, qwerty};
    use std::path::{Path, PathBuf};

    fn part(code: &str, learned: &Path) -> (Language, Predictor) {
        let data = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data"));
        let language = Language::of_locale(code).unwrap();
        let words = Predictor::load(Paths {
            words: Some(data.join(language.file("words"))),
            hunspell: None,
            next: Some(data.join(language.file("next"))),
            learned: learned.join(language.file("learned")),
            learned_next: learned.join(language.file("learned_next")),
            learned_swipes: learned.join(language.file("learned_swipes")),
        });
        (language, words)
    }

    fn vocabulary(codes: &[&str], learned: &Path) -> Vocabulary {
        Vocabulary { parts: codes.iter().map(|code| part(code, learned)).collect(), personal: Vec::new() }
    }

    fn both() -> Vocabulary {
        vocabulary(&["en", "it"], Path::new("/nonexistent"))
    }

    fn strip(words: &Vocabulary, typed: &str, previous: Option<&str>) -> Vec<String> {
        words.arrange(typed, previous, &vec![None; 5]).into_iter().flatten().collect()
    }

    /// Languages with made-up lists, as (code, words, next words). One without
    /// counts has only a dictionary.
    fn made_up(name: &str, parts: &[(&str, &str, &str)]) -> Vocabulary {
        let dir = std::env::temp_dir().join(format!("nebulakeys-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: String, text: &str| {
            std::fs::write(dir.join(&name), text).unwrap();
            Some(dir.join(name))
        };
        let read = |&(code, words, next): &(&str, &str, &str)| {
            let counted = words.contains(' ');
            if !counted {
                file(format!("{code}.aff"), "SET UTF-8\n");
            }
            let list = file(format!("{code}.dic"), words);
            let paths = Paths {
                words: list.clone().filter(|_| counted),
                hunspell: list.filter(|_| !counted),
                next: file(format!("{code}.next"), next),
                learned: "/nonexistent/learned".into(),
                learned_next: "/nonexistent/learned_next".into(),
                learned_swipes: "/nonexistent/learned_swipes".into(),
            };
            (Language::of_locale(code).unwrap(), Predictor::load(paths))
        };
        let parts = parts.iter().map(read).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        Vocabulary { parts, personal: Vec::new() }
    }

    /// English counts are from ten thousand times more text than Italian ones.
    /// "a" is as common in both, so it doesn't tell the language.
    fn unequal(name: &str) -> Vocabulary {
        let english = "the 890000\na 100000\nzone 5000\ntable 1000\ncote 1000\n";
        let italian = "a 10\ntango 40\nzebra 10\ncoté 40\n";
        made_up(name, &[("en", english, "a zone:1000000 table:1000\n"), ("it", italian, "a tango:60 zebra:40\n")])
    }

    #[test]
    fn a_list_from_more_text_does_not_win_for_that() {
        let words = unequal("share");
        assert_eq!(strip(&words, "ta", None), ["tango", "table"]);
        let letters = qwerty();
        let path = draw(&letters, "cote", 0.0, &mut Noise(7));
        assert_eq!(words.swipe(&path, &letters, "", None, 2), ["coté", "cote"]);
    }

    #[test]
    fn nor_does_it_among_next_words() {
        let words = unequal("next");
        assert_eq!(words.next_words("a", 4), ["zone", "tango", "zebra", "table"]);
        assert_eq!(strip(&words, "ta", Some("a")), ["tango", "table"]);
    }

    #[test]
    fn a_word_without_a_count_ranks_between_common_and_rare_ones() {
        let words = made_up("unranked", &[("en", "the 1000000\ntable 100000\ntabard 3\n", ""), ("it", "1\ntaberna\n", "")]);
        assert_eq!(strip(&words, "tab", None), ["table", "taberna", "tabard"]);
    }

    #[test]
    fn one_language_answers_as_its_predictor() {
        let none = Path::new("/nonexistent");
        let (words, (_, predictor)) = (vocabulary(&["en"], none), part("en", none));
        for (typed, previous) in [("h", None), ("m", Some("how")), ("dont", None)] {
            assert_eq!(strip(&words, typed, previous), predictor.suggest(typed, previous, 5));
        }
        assert_eq!(words.next_words("how", 5), predictor.next_words("how", 5));
    }

    #[test]
    fn both_languages_are_suggested_and_a_shared_word_once() {
        let words = both();
        assert_eq!(strip(&words, "buongior", None)[0], "buongiorno");
        assert_eq!(strip(&words, "tomorro", None)[0], "tomorrow");
        // "in" and "come" are in both lists.
        for typed in ["i", "com"] {
            let all: Vec<String> = words.arrange(typed, None, &vec![None; 5000]).into_iter().flatten().collect();
            let once: std::collections::HashSet<&String> = all.iter().collect();
            assert_eq!(once.len(), all.len(), "{typed}");
        }
        assert_eq!(words.next_words("grazie", 1), ["per"]);
        assert_eq!(words.next_words("how", 1), ["to"]);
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
        assert_eq!(words.swipe(&path, &letters, "", None, 1), ["house"]);
        assert!(!words.swipe(&path, &letters, "l'", None, 6).contains(&"house".to_string()));
    }

    #[test]
    fn words_are_learned_in_every_language_that_has_them() {
        let dir = std::env::temp_dir().join(format!("nebulakeys-vocabulary-{}", std::process::id()));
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
            assert_eq!(words.next_words(before, 1), ["Pandolfi"]);
        }
        let letters = qwerty();
        let path = draw(&letters, "pandolfi", 0.0, &mut Noise(7));
        assert_eq!(words.swipe(&path, &letters, "", None, 1), ["Pandolfi"]);
        assert_eq!((words.joined("l'acqua"), words.joined("don't"), words.joined("acqua")), ("l'", "", ""));
    }

    #[test]
    fn regions_share_what_was_learned() {
        let dir = std::env::temp_dir().join(format!("nebulakeys-regions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("list"), "gut 5\nservus 5\n").unwrap();
        let [germany, austria] = ["de_DE", "de_AT"].map(|code| Language::of_locale(code).unwrap());
        let dictionary = || {
            let [learned, learned_next, learned_swipes] = ["learned", "learned_next", "learned_swipes"].map(|name| dir.join(name));
            Predictor::dictionary(Paths {
                words: Some(dir.join("list")),
                hunspell: None,
                next: None,
                learned,
                learned_next,
                learned_swipes,
            })
        };
        let mut words = Vocabulary::new(germany, dictionary());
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
                let found = words.swipe(&path, &letters, "", None, 5);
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
            let found = words.swipe(&draw(&letters, meant, 0.25, &mut noise), &letters, "", None, 6);
            first[i % 2] += usize::from(found.first().is_some_and(|found| found == meant));
            if correct && found.iter().any(|found| found == meant) {
                let wrong: Vec<String> = found.into_iter().take(1).filter(|found| found != meant).collect();
                words.swipe_kept(meant, &wrong);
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
        let offered = |words: &Vocabulary, limit| words.swipe(&path, &letters, "", None, limit);
        let found = offered(&words, 3);
        for _ in 0..2 {
            words.swipe_kept(&found[2], &found[..2]);
        }
        assert!(offered(&words, 2).contains(&found[2]));
    }

    #[test]
    fn two_picks_take_no_common_word_away() {
        let (letters, mut noise) = (qwerty(), Noise(7));
        let mut words = vocabulary(&["en"], Path::new("/nonexistent"));
        for _ in 0..2 {
            words.swipe_kept("four", &["for".into()]);
            words.learn("four");
        }
        let finds = |word: &String| word == "for";
        let found =
            (0..100).filter(|_| words.swipe(&draw(&letters, "for", 0.25, &mut noise), &letters, "", None, 6).first().is_some_and(finds));
        assert!(found.count() > 50);
    }
}
