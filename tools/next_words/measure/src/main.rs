//! How often the keyboard's own code has the next word, with given lists.
//! See ../README.md.

#![allow(dead_code)]

#[path = "../../../../src/corrections.rs"]
mod corrections;
mod hand;
#[path = "../../../../src/handwriting/mod.rs"]
mod handwriting;
#[path = "../../../../src/hunspell.rs"]
mod hunspell;
#[path = "../../../../src/language.rs"]
mod language;
#[path = "../../../../src/layout.rs"]
mod layout;
#[path = "../../../../src/next_lists.rs"]
mod next_lists;
#[path = "../../../../src/phrases.rs"]
mod phrases;
#[path = "../../../../src/predict.rs"]
mod predict;
#[path = "../../../../src/swipe.rs"]
mod swipe;
#[path = "../../../../src/vocabulary.rs"]
mod vocabulary;

/// What the keyboard's modules need of its settings.
mod config {
    use std::path::{Path, PathBuf};
    pub fn data_dir() -> PathBuf {
        "/nonexistent/pkboard".into()
    }
    pub fn system_data_dirs() -> [PathBuf; 0] {
        []
    }
    pub fn greeter() -> bool {
        true
    }
    pub fn write_atomic(_: &Path, _: impl AsRef<[u8]>) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

use hand::{Noise, draw, qwerty};
use language::Language;
use phrases::Phrases;
use predict::{Paths, Predictor};
use std::time::{Duration, Instant};
use vocabulary::Vocabulary;

const SLOTS: usize = 5;
/// Every how many words one is swiped: that is slow to work out.
const SWIPED: usize = 5;
/// The start of a sentence, as `predict::START`.
const START: &str = "";

fn vocabulary(codes: &[&str], lists: &[String]) -> Vocabulary {
    let words = |code: &str| {
        let language = Language::of_locale(code).unwrap();
        let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../data/");
        let learned = || "/nonexistent/learned".into();
        let next = lists[usize::from(code != "en")].clone();
        let words = Some(format!("{data}{}", language.file("words")).into());
        let paths = Paths {
            words,
            hunspell: None,
            next: Some(next.into()),
            learned: learned(),
            learned_next: learned(),
            learned_swipes: learned(),
            learned_writing: learned(),
        };
        (language, Predictor::load(paths))
    };
    let (language, first) = words(codes[0]);
    let mut all = Vocabulary::new(language, first, Phrases::load(None));
    codes[1..].iter().map(|code| words(code)).for_each(|(language, words)| all.add(language, words));
    all
}

/// A word of a text, after at most two others or the start of its sentence.
struct Step<'a> {
    before: Vec<&'a str>,
    word: &'a str,
}

fn steps(sentence: &str) -> Vec<Step<'_>> {
    let mut out = Vec::new();
    for (i, clause) in sentence.split(',').enumerate() {
        let mut before = if i == 0 { vec![START] } else { Vec::new() };
        for word in clause.split(' ').filter(|word| !word.is_empty()) {
            out.push(Step { before: before[before.len().saturating_sub(2)..].to_vec(), word });
            before.push(word);
        }
    }
    out
}

#[derive(Default)]
struct Score {
    words: f64,
    in_three: f64,
    in_five: f64,
    keys: f64,
    keys_typed: f64,
    swipes: f64,
    swipes_right: f64,
    slowest: Duration,
    strips: u32,
    strip_time: Duration,
    swipe_time: Duration,
}

impl Score {
    fn count(&mut self, words: &Vocabulary, step: &Step, hand: &mut Noise) {
        let Step { before, word } = step;
        let same = |shown: &String| shown.to_lowercase() == **word;
        let next = self.time(|| words.next_words(before, SLOTS));
        let place = next.iter().position(same);
        let letters: Vec<usize> = word.char_indices().map(|(at, _)| at).collect();
        self.words += 1.0;
        self.in_three += f64::from(place.is_some_and(|place| place < 3));
        self.in_five += f64::from(place.is_some());
        self.keys += (letters.len() + 1) as f64;
        self.keys_typed += 1.0;
        if place.is_none() {
            let mut shown = |at: usize| {
                let strip = self.time(|| words.arrange(&word[..at], before, &[const { None }; SLOTS]));
                strip.iter().flatten().any(same)
            };
            let typed = letters[1..].iter().position(|at| shown(*at)).map_or(letters.len(), |at| at + 1);
            self.keys_typed += typed as f64;
        }
        if self.words as usize % SWIPED == 0 && letters.len() > 1 && !word.contains('\'') && words.knows(word) {
            let path = draw(&language::unaccented(word), 0.25, hand);
            let start = Instant::now();
            let found = words.swipe(&path, &qwerty(), "", before, 1);
            self.swipe_time += start.elapsed();
            self.swipes += 1.0;
            self.swipes_right += f64::from(found.first().is_some_and(same));
        }
    }

    fn time<T>(&mut self, act: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let out = act();
        let took = start.elapsed();
        self.strips += 1;
        self.strip_time += took;
        self.slowest = self.slowest.max(took);
        out
    }

    fn print(&self, name: &str) {
        let share = |a: f64, b: f64| 100.0 * a / b.max(1.0);
        println!(
            "{name:34} {:6} {:5.1} {:5.1} {:5.1} {:5.1}   {:?} a strip, {:?} at most, {:?} a swipe",
            self.words,
            share(self.in_three, self.words),
            share(self.in_five, self.words),
            share(self.keys - self.keys_typed, self.keys),
            share(self.swipes_right, self.swipes),
            self.strip_time / self.strips.max(1),
            self.slowest,
            self.swipe_time / (self.swipes as u32).max(1),
        );
    }
}

fn learn(words: &mut Vocabulary, step: &Step, two: bool) {
    words.learn(step.word);
    match step.before.as_slice() {
        [] | [START] => {}
        [START, one] => words.learn_pair(one, step.word),
        [.., last] => {
            words.learn_pair(last, step.word);
            if let ([a, b], true) = (step.before.as_slice(), two) {
                words.learn_phrase([a, b, step.word]);
            }
        }
    }
}

/// Someone who uses 40 phrases again and again, most of them rarely: three
/// sentences in ten are one of those. Counts the second half, the phrases and
/// the rest apart.
fn own(codes: &[&str], lists: &[String], text: &str) {
    let (mut phrases, mut rest) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let own = (4..=8).contains(&line.split([' ', ',']).count()) && line.len() % 7 == 0;
        if own { phrases.push(line) } else { rest.push(line) }
    }
    for (how, learns, two) in [("nothing", false, false), ("pairs", true, false), ("and two words", true, true)] {
        let mut words = vocabulary(codes, lists);
        let (mut chance, mut hand, mut rest) = (Noise(3), Noise(7), rest.iter());
        let mut scores = [Score::default(), Score::default()];
        for i in 0..3000 {
            let own = chance.even() < 0.3;
            let line = if own { Some(&phrases[40f32.powf(chance.even()) as usize - 1]) } else { rest.next() };
            for step in line.into_iter().flat_map(|line| steps(line)) {
                if i >= 1500 {
                    scores[usize::from(own)].count(&words, &step, &mut hand);
                }
                if learns {
                    learn(&mut words, &step, two);
                }
            }
        }
        scores[1].print(&format!("  own phrases, learning {how}"));
        scores[0].print(&format!("  the rest, learning {how}"));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [tests, lists @ ..] = args.as_slice() else { panic!("see ../README.md") };
    assert_eq!(lists.len(), 2, "see ../README.md");
    println!("{:34} words  in 3  in 5  keys  swipes", "");
    for codes in [&["en"][..], &["it"], &["en", "it"]] {
        let start = Instant::now();
        let words = vocabulary(codes, lists);
        println!("{} ({:?} to load the words and lists)", codes.join("+"), start.elapsed());
        for test in ["tatoeba", "requests", "chat"] {
            let texts: Vec<String> =
                codes.iter().filter_map(|code| std::fs::read_to_string(format!("{tests}/{code}.{test}.txt")).ok()).collect();
            if texts.len() < codes.len() {
                continue;
            }
            // Both languages: a sentence of one, then of the other.
            let lines: Vec<Vec<&str>> = texts.iter().map(|text| text.lines().collect()).collect();
            let most = lines.iter().map(Vec::len).max().unwrap_or(0);
            let mixed: Vec<&str> = (0..most).flat_map(|i| lines.iter().filter_map(move |lines| lines.get(i).copied())).take(6000).collect();
            let (mut score, mut hand) = (Score::default(), Noise(7));
            for step in mixed.iter().flat_map(|line| steps(line)) {
                score.count(&words, &step, &mut hand);
            }
            score.print(&format!("  {test}"));
            if test == "tatoeba" {
                own(codes, lists, &mixed.join("\n"));
            }
        }
    }
}
