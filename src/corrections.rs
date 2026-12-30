//! What swipes got wrong. A word deleted right after its swipe loses a
//! little, wherever it is swiped. A word that another one replaced loses to
//! that one: that it was wrong there says little about other swipes, so the
//! two are only told apart where a path could mean either.
//!
//! Handwriting is corrected in the same way, but on its own: words swiped
//! alike pass over the same keys ("to" and "too"), and words written alike have
//! the same shapes ("clear" and "dear"). What one gets wrong says nothing about
//! the other.
//!
//! All of it is bounded, and every time the word is swiped and kept takes one
//! step back, so nothing is ever out of reach. Completions don't use it:
//! there you see the word before you take it. It has no Wayland code.

use std::collections::BTreeMap;

/// What a deleted swipe costs its word for each step, as a logarithm like the
/// scores of `swipe::rank` and `Reading::choose`.
const DELETED: f32 = 0.3;
/// Steps past this change nothing, so few good swipes bring a word back.
const MOST_DELETED: u32 = 4;
/// What a replaced word loses, and the one meant gains, for each step.
const REPLACED: f32 = 0.5;
/// Few, because some paths mean two words equally well ("for" and "four"):
/// a rare one picked twice must not take the place of a common one. Learning
/// the word, which goes on, does that later.
const MOST_REPLACED: u32 = 2;

/// How a word was typed that may be wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guess {
    Swipe,
    Writing,
}

/// How often each word was wrong, in lowercase.
#[derive(Clone, Default)]
pub struct Corrections {
    deleted: BTreeMap<String, u32>,
    /// By the wrong word and the one meant.
    replaced: BTreeMap<(String, String), u32>,
}

impl Corrections {
    /// A line for each: "wrong count" or "wrong meant count".
    pub fn parse(text: &str) -> Self {
        let mut corrections = Corrections::default();
        for line in text.lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            let count = |count: &str, most| count.parse::<u32>().ok().map(|count| count.min(most)).filter(|count| *count > 0);
            match fields[..] {
                [wrong, n] => count(n, MOST_DELETED).map(|n| corrections.deleted.insert(wrong.into(), n)),
                [wrong, meant, n] => count(n, MOST_REPLACED).map(|n| corrections.replaced.insert((wrong.into(), meant.into()), n)),
                _ => None,
            };
        }
        corrections
    }

    pub fn text(&self) -> String {
        let deleted = self.deleted.iter().map(|(wrong, n)| format!("{wrong} {n}\n"));
        deleted.chain(self.replaced.iter().map(|((wrong, meant), n)| format!("{wrong} {meant} {n}\n"))).collect()
    }

    pub fn clear(&mut self) {
        *self = Corrections::default();
    }

    /// The `word` was deleted right away.
    pub fn deleted(&mut self, word: &str) {
        step_up(self.deleted.entry(word.to_lowercase()).or_default(), MOST_DELETED);
    }

    /// The guess was `wrong`, and `meant` is what stayed.
    pub fn replaced(&mut self, wrong: &str, meant: &str) {
        step_up(self.replaced.entry((wrong.to_lowercase(), meant.to_lowercase())).or_default(), MOST_REPLACED);
    }

    /// The `word` stayed. Returns whether that changes anything.
    pub fn kept(&mut self, word: &str) -> bool {
        let word = word.to_lowercase();
        let mut changed = false;
        let mut step_down = |n: &mut u32| {
            changed = true;
            *n -= 1;
            *n > 0
        };
        self.deleted.retain(|wrong, n| *wrong != word || step_down(n));
        self.replaced.retain(|(wrong, _), n| *wrong != word || step_down(n));
        changed
    }

    /// Forget everything about `word`.
    pub fn remove(&mut self, word: &str) {
        let word = word.to_lowercase();
        self.deleted.remove(&word);
        self.replaced.retain(|(wrong, meant), _| *wrong != word && *meant != word);
    }

    /// What `word`, in lowercase, loses wherever it could be meant.
    fn loss(&self, word: &str) -> f32 {
        self.deleted.get(word).map_or(0.0, |&n| DELETED * n as f32)
    }

    /// What `wrong` loses to `meant`, and `meant` gains.
    fn loss_to(&self, wrong: &str, meant: &str) -> f32 {
        // Most have none: spare them the copies.
        if self.replaced.is_empty() {
            return 0.0;
        }
        self.replaced.get(&(wrong.to_string(), meant.to_string())).map_or(0.0, |&n| REPLACED * n as f32)
    }
}

fn step_up(n: &mut u32, most: u32) {
    *n = (*n + 1).min(most);
}

/// Change the scores of `words`, all that could be meant, by what
/// earlier ones got wrong. `all` has the corrections of each language: a word
/// that two have loses once.
pub fn weigh(words: &mut [(String, f32)], all: &[&Corrections]) {
    let most = |loss: &dyn Fn(&Corrections) -> f32| all.iter().map(|corrections| loss(corrections)).fold(0.0, f32::max);
    let lower: Vec<String> = words.iter().map(|(word, _)| word.to_lowercase()).collect();
    for (i, (_, score)) in words.iter_mut().enumerate() {
        let word = &lower[i];
        let others = || lower.iter().filter(|other| *other != word);
        let lost = others().map(|other| most(&|corrections| corrections.loss_to(word, other))).fold(0.0, f32::max);
        let won = others().map(|other| most(&|corrections| corrections.loss_to(other, word))).fold(0.0, f32::max);
        *score += won - lost - most(&|corrections| corrections.loss(word));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(corrections: &[&Corrections]) -> Vec<String> {
        let mut words = [("the", 3.0), ("three", 2.0), ("tree", 1.9)].map(|(word, score)| (word.to_string(), score));
        weigh(&mut words, corrections);
        words.sort_by(|a, b| b.1.total_cmp(&a.1));
        words.into_iter().map(|(word, _)| word).collect()
    }

    #[test]
    fn a_replaced_word_loses_to_the_one_meant_and_no_other() {
        let mut found = Corrections::default();
        found.replaced("The", "Tree");
        assert_eq!(order(&[&found]), ["the", "tree", "three"]);
        found.replaced("the", "tree");
        assert_eq!(order(&[&found]), ["tree", "the", "three"]);
        // Where "tree" doesn't fit, nothing changes.
        let mut words = [("the".to_string(), 3.0), ("three".to_string(), 2.0)];
        weigh(&mut words, &[&found]);
        assert_eq!(words.map(|(_, score)| score), [3.0, 2.0]);
        // Two languages that both have it count once.
        let twice = Corrections::parse(&found.text());
        let score = |all: &[&Corrections]| {
            let mut words = [("the".to_string(), 3.0), ("tree".to_string(), 2.0)];
            weigh(&mut words, all);
            words[0].1
        };
        assert_eq!(score(&[&found]), score(&[&found, &twice]));
    }

    #[test]
    fn deleting_never_buries_a_word_and_keeping_brings_it_back() {
        let mut found = Corrections::default();
        found.deleted("the");
        assert_eq!(order(&[&found])[0], "the");
        for _ in 0..100 {
            found.deleted("the");
        }
        assert!(found.loss("the") <= MOST_DELETED as f32 * DELETED);
        for _ in 0..MOST_DELETED {
            assert!(found.kept("The"));
        }
        assert!(!found.kept("the") && found.text().is_empty());
    }

    #[test]
    fn both_of_two_words_stay_in_reach() {
        let mut found = Corrections::default();
        for _ in 0..100 {
            found.replaced("the", "tree");
        }
        assert_eq!(order(&[&found])[0], "tree");
        // Keeping "tree" says nothing new; keeping "the" does.
        found.kept("tree");
        assert_eq!(found.loss_to("the", "tree"), MOST_REPLACED as f32 * REPLACED);
        for _ in 0..MOST_REPLACED {
            found.kept("the");
        }
        assert_eq!(order(&[&found]), ["the", "three", "tree"]);
    }

    #[test]
    fn the_file_reads_back_and_damage_is_skipped() {
        let text = "of 2\nthe 1\nthe tree 2\n";
        assert_eq!(Corrections::parse(text).text(), text);
        assert_eq!(Corrections::parse("\nx\nthe x\nthe 0\nthe tree 99\na b c d\nof 1 x\n").text(), "the tree 2\n");
        let mut found = Corrections::parse(text);
        found.remove("Tree");
        assert_eq!(found.text(), "of 2\nthe 1\n");
    }
}
