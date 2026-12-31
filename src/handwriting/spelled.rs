//! What was written, letter by letter: names that no dictionary has, numbers
//! and sums, and signs on their own. They compete with the words that `decode`
//! finds.

use super::decode::Reading;
use super::dictionary::USE;
use super::marks;
use super::symbols::LETTERS;

/// What was written, letter by letter, competes with the dictionary as if it
/// were a word used this much (see `Candidate`)...
const UNKNOWN: f32 = -30.0;
/// ...and this much less for each letter over six: several words that were
/// taken for one are long...
const LONGER: f32 = 4.0;
/// ...or this much for a number.
const NUMBER: f32 = -5.0;
/// ...or for one with signs, such as "3x+5=20", "3.50" and "50%"...
const SUM: f32 = -8.0;
/// ...or for an address...
const ADDRESS: f32 = -12.0;
/// ...or for a sign on its own...
const SIGN: f32 = -8.0;
/// ...or for a dash, which most often is between two words...
const DASH: f32 = -2.5;
/// ...or this much for a letter on its own, small or capital: many look the
/// same but for their size, which says nothing here.
const LETTER: [f32; 2] = [-8.0, -16.0];

impl Reading {
    /// What was written, letter by letter.
    pub fn literal(&self) -> String {
        let word = |c: char| c.is_alphanumeric() || "'-".contains(c);
        let marked = self.likeliest(|c| word(c) || ".,:;!?()\"".contains(c));
        let bare = marks::bare(&marked);
        if !bare.is_empty() && bare.chars().all(word) { marked } else { self.likeliest(word) }
    }

    /// What isn't a word but a sum, a price, an address or a sign on its own.
    fn signed(&self) -> Option<(String, f32)> {
        let text = self.likeliest(|c| c != ' ');
        let bare = marks::bare(&text);
        let is_sign = |c: char| !c.is_alphanumeric() && c != '\'';
        let digits = bare.chars().any(|c| c.is_ascii_digit());
        // "3x+5", but not a word with a digit in it.
        let words = bare.split(|c: char| !c.is_alphabetic()).any(|letters| letters.chars().count() > 1);
        let used = if text == "-" {
            DASH
        } else if (1..=3).contains(&text.chars().count()) && text.chars().all(is_sign) {
            SIGN
        } else if digits && !words && text.chars().any(is_sign) {
            SUM
        } else if bare.split_once('@').is_some_and(|(name, place)| !name.is_empty() && place.contains('.')) {
            ADDRESS
        } else {
            return None;
        };
        self.spelled(text, used)
    }

    /// A number with a sign that belongs to it, in case its digits look more
    /// like letters: "$20", "50%", or "5." at the end of a sentence.
    fn amount(&self) -> Option<(String, f32)> {
        let text = self.likeliest(|c| c.is_ascii_digit() || "€$%.,:;!?".contains(c));
        let number = text.trim_start_matches(['€', '$']).trim_end_matches(|c: char| !c.is_ascii_digit());
        let whole = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
        let is_number = number.split_once(['.', ',', ':']).map_or(whole(number), |(before, after)| whole(before) && whole(after));
        (is_number && text != number).then(|| self.spelled(text, NUMBER))?
    }

    /// The likeliest letters without a dictionary, of those `allowed`.
    pub(super) fn likeliest(&self, allowed: impl Fn(char) -> bool) -> String {
        let allowed: Vec<bool> = std::iter::once(true).chain(LETTERS.chars().map(allowed)).collect();
        let mut out = String::new();
        let mut last = 0;
        for step in &self.classes {
            let class = step
                .iter()
                .enumerate()
                .filter(|(class, _)| allowed[*class])
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map_or(0, |(class, _)| class);
            if class != last && class != 0 {
                out.extend(LETTERS.chars().nth(class - 1));
            }
            last = class;
        }
        out
    }

    /// The `limit` best of what `words` found in every dictionary, and of what
    /// it says without one, best first, with their scores. What was written
    /// letter by letter is always among them.
    pub fn choose(&self, mut ranked: Vec<(String, f32)>, limit: usize) -> Vec<(String, f32)> {
        // Without the dictionary: a name, or a number, whose digits may look
        // more like letters ("0" and "O").
        let unknown = self.unknown();
        ranked.extend(unknown.clone());
        let number = self.spelled(self.likeliest(|c| c.is_ascii_digit()), NUMBER);
        ranked.extend(self.signed());
        ranked.extend(self.amount());
        // But not a number that a word looks a little like.
        ranked.extend(number.filter(|(_, score)| *score > USE * NUMBER - 9.0));
        if let Some((text, _)) = &unknown
            && text.chars().count() == 1
        {
            ranked.extend(self.spelled(text.to_lowercase(), LETTER[0]));
            ranked.extend(self.spelled(text.to_uppercase(), LETTER[1]));
        }
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut out: Vec<(String, f32)> = Vec::new();
        for (word, score) in ranked {
            if out.len() < limit && !out.iter().any(|(other, _)| *other == word) {
                out.push((word, score));
            }
        }
        // What was written is always there to pick.
        if let Some(written) = unknown
            && !out.iter().any(|(other, _)| *other == written.0)
            && let Some(last) = out.last_mut()
        {
            *last = written;
        }
        out
    }

    /// What was written letter by letter, as a word that no dictionary has.
    pub(super) fn unknown(&self) -> Option<(String, f32)> {
        let written = self.literal();
        let longer = written.chars().count().saturating_sub(6) as f32;
        self.spelled(written, UNKNOWN - LONGER * longer)
    }

    /// `text` as if it were a word used this much.
    fn spelled(&self, text: String, used: f32) -> Option<(String, f32)> {
        let score = self.written(&text)?.ln() + USE * used;
        Some((text, score))
    }
}

#[cfg(test)]
mod tests {
    use crate::handwriting::decode::tests::{reading, words};

    #[test]
    fn a_letter_on_its_own_may_be_small_or_a_capital() {
        let list = [("so", 12.0), ("I", 15.0)];
        assert_eq!(words(&reading("S", &[(0, 's', 0.4)]), &list)[..2], ["s", "S"]);
        assert_eq!(words(&reading("I", &[(0, 'l', 0.5)]), &list)[0], "I");
    }

    #[test]
    fn names_and_numbers_need_no_dictionary() {
        assert_eq!(words(&reading("Zorgblat", &[]), &[("casa", 9.0)]), ["Zorgblat"]);
        assert_eq!(words(&reading("1984", &[]), &[]), ["1984"]);
        assert_eq!(words(&reading("2O", &[(1, '0', 0.3)]), &[("casa", 9.0)]), ["20", "2O"]);
        assert!(words(&reading("", &[]), &[("casa", 9.0), ("мир", 9.0), ("", 9.0)]).is_empty());
    }

    #[test]
    fn a_sign_stays_with_its_number() {
        assert_eq!(words(&reading("5.", &[]), &[("s", 9.0)])[0], "5.");
        // Digits that look a little more like letters.
        assert_eq!(words(&reading("$2O", &[(2, '0', 0.6)]), &[])[0], "$20");
        assert_eq!(words(&reading("l984,", &[(0, '1', 0.6)]), &[])[0], "1984,");
        assert!(!words(&reading("so.", &[(0, '5', 0.01), (1, '0', 0.01)]), &[("so", 9.0)])[0].contains('5'));
    }
}
