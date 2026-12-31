//! Whether what the network learned from somebody is worth using. A part of
//! their lines is set aside for that, which it doesn't learn from.

use super::network::Network;
use super::teach::Lesson;
use super::threads::in_parallel_on;
use super::{gradient, picture};

/// One line in so many is set aside.
const ASIDE: usize = 5;
/// How much more unlikely, per letter, other people's lines may get. They
/// always do a little: it was 0.07 for most.
const OTHERS: f32 = 0.2;

/// Whether the line written as number `i` is one to check with: a mix of
/// words, numbers and languages, as the prompts take turns at another pace.
pub fn is_aside(i: usize) -> bool {
    i % ASIDE == 2
}

/// How well a network reads some lines.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    pub letters: usize,
    /// Read wrong, missing or too many, without a dictionary's help.
    pub wrong: usize,
    /// How unlikely it finds what the lines say, per letter.
    pub loss: f32,
}

/// What a network makes of a person's lines that were set aside, and of other
/// people's.
#[derive(Clone, Copy)]
pub struct Scores {
    pub theirs: Score,
    pub others: Score,
}

impl Scores {
    /// Whether a network with these reads them better than one with `before`:
    /// the right letters are likelier, and no more of them are wrong.
    pub fn better_than(&self, before: &Scores) -> bool {
        self.theirs.letters > 0
            && self.theirs.loss < before.theirs.loss
            && self.theirs.wrong <= before.theirs.wrong
            && self.others.loss < before.others.loss + OTHERS
    }
}

pub fn score(network: &Network, lessons: &[Lesson], threads: usize) -> Score {
    let each = in_parallel_on(threads, lessons, |lesson| {
        let scores = network.run_on(1, &picture::draw(&lesson.strokes)?);
        let loss = gradient::unlikely(&scores, &lesson.classes)?.0;
        let likeliest = |t: usize| (0..scores.channels).max_by(|a, b| scores.row(*a, 0)[t].total_cmp(&scores.row(*b, 0)[t])).unwrap_or(0);
        let mut read: Vec<usize> = (0..scores.width).map(likeliest).collect();
        read.dedup();
        read.retain(|class| *class != 0);
        Some(Score { letters: lesson.classes.len(), wrong: differences(&lesson.classes, &read), loss })
    });
    let mut all = Score::default();
    for score in each.into_iter().flatten() {
        all.letters += score.letters;
        all.wrong += score.wrong;
        all.loss += score.loss;
    }
    all.loss /= all.letters.max(1) as f32;
    all
}

/// How many letters to change, take out or put in to get from one to the other.
fn differences(a: &[usize], b: &[usize]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, a) in a.iter().enumerate() {
        let mut corner = i;
        let mut left = i + 1;
        for (b, above) in b.iter().zip(&mut row[1..]) {
            left = (left + 1).min(*above + 1).min(corner + usize::from(a != b));
            corner = std::mem::replace(above, left);
        }
        row[0] = i + 1;
    }
    row.last().copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::super::{MODEL, symbols, tests::samples};
    use super::*;

    #[test]
    fn letters_are_compared() {
        for (a, b, expected) in [("", "", 0), ("abc", "", 3), ("", "ab", 2), ("kitten", "sitting", 3), ("same", "same", 0), ("ab", "ba", 2)]
        {
            assert_eq!(differences(&symbols::classes(a), &symbols::classes(b)), expected, "{a} {b}");
        }
    }

    #[test]
    fn the_right_text_is_likelier_than_another() {
        let network = Network::load(MODEL, picture::CHANNELS, symbols::CLASSES).unwrap();
        let ink = samples(include_str!("../../tests/ink.txt"));
        let lessons =
            |text: &dyn Fn(&str) -> String| ink.iter().take(5).map(|(word, strokes)| Lesson::new(&text(word), strokes)).collect::<Vec<_>>();
        let right = score(&network, &lessons(&|word| word.into()), 2);
        let other = score(&network, &lessons(&|_| "something".into()), 2);
        assert!(right.loss < 0.5 && other.loss > 1.0, "{right:?} {other:?}");
        assert!(right.wrong * 4 < right.letters && other.wrong * 2 > other.letters);
        assert_eq!(score(&network, &[], 2), Score::default());
    }

    #[test]
    fn only_what_helps_is_used() {
        let score = |wrong, loss| Score { letters: 100, wrong, loss };
        let others = score(6, 0.2);
        let before = Scores { theirs: score(16, 0.8), others };
        let after = |theirs, others| Scores { theirs, others }.better_than(&before);
        assert!(after(score(8, 0.4), score(8, 0.27)));
        // Likelier letters count even if as many are wrong.
        assert!(after(score(16, 0.7), others));
        assert!(!after(score(17, 0.7), others));
        assert!(!after(score(8, 0.9), others));
        assert!(!after(score(8, f32::NAN), others));
        // Not if it forgot how others write.
        assert!(!after(score(8, 0.4), score(20, 0.9)));
        assert!(!before.better_than(&before));
        assert!(!Scores { theirs: Score::default(), others }.better_than(&before));
    }

    #[test]
    fn a_fifth_is_set_aside() {
        assert_eq!((0..50).filter(|i| is_aside(*i)).count(), 10);
        assert_eq!((0..10).filter(|i| is_aside(*i)).count(), 2);
    }
}
