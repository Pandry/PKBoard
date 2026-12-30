//! From "which letters could be where" to words.
//!
//! The network gives, for each step from left to right, how likely each
//! letter is, or none (a "blank" between two). A word's likelihood is the sum
//! over every way to spread its letters over the steps ("connectionist
//! temporal classification"). Words are compared letter by letter, and those
//! that start alike share that work, so a whole dictionary can be compared.

use super::network::Grid;
use crate::language;

/// What the network tells apart, after the blank: CLASSES in
/// tools/handwriting/alphabet.py.
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'-áéíóúñ.,:;!?()%+=/<>\"€$@";
pub const CLASSES: usize = 89;

/// How much a word's use counts, next to what was written.
pub const USE: f32 = 0.6;
/// An accent or apostrophe left out is this much less likely than one written.
const LEFT_OUT: f32 = 0.01;
/// How much less likely a word is written with a capital or all in capitals
/// than as the dictionary has it.
const CAPITALS: f32 = 0.03;
/// What was written, letter by letter, competes with the dictionary as if it
/// were a word used this much (see `Candidate`)...
const UNKNOWN: f32 = -30.0;
/// ...and this much less for each letter over six: several words that were
/// taken for one are long...
const LONGER: f32 = 4.0;
/// ...or this much for a number.
const NUMBER: f32 = -5.0;
/// ...or this much for a letter on its own, small or capital: many look the
/// same but for their size, which says nothing here.
const LETTER: [f32; 2] = [-8.0, -16.0];
/// A word joined to another ("l'acqua") counts as this much rarer than alone.
const JOINED: f32 = 5.0;
/// The start of a word is given up when it is this unlikely...
const HOPELESS: f32 = 1e-13;
/// ...or, as a logarithm, this much less likely than the best word so far.
/// Even a very common word doesn't make up for that.
const BEHIND: f32 = 16.0;

/// A letter, digit or mark in either case, as an index into `Reading::likely`:
/// the blank, 26 letters, 10 digits, "'", "-", 6 accented letters, and
/// punctuation and signs, which aren't read yet.
type Symbol = u8;
const BLANK: usize = 0;
const APOSTROPHE: usize = 37;
const ACCENTED: usize = 39;
/// The letters with an accent, in the network's order.
const ACCENTS: [u8; 6] = *b"aeioun";
const SYMBOLS: usize = CLASSES - 26;

/// The symbol for a class of the network, whose own index counts the blank.
fn symbol_of_class(class: usize) -> usize {
    if class > 26 { class - 26 } else { class }
}

fn symbol(c: char) -> Option<Symbol> {
    let index = match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as usize - 'a' as usize + 1,
        c @ '0'..='9' => c as usize - '0' as usize + 27,
        '\'' | '’' => APOSTROPHE,
        '-' => APOSTROPHE + 1,
        _ => {
            // "è" is an "e" with some accent. Others, such as "ç", count as
            // the plain letter.
            let plain = language::unaccented(c.encode_utf8(&mut [0; 4]));
            let &[plain] = plain.as_bytes() else { return None };
            match ACCENTS.iter().position(|a| *a == plain) {
                Some(accented) => ACCENTED + accented,
                None if plain.is_ascii_lowercase() => (plain - b'a') as usize + 1,
                None => return None,
            }
        }
    };
    Some(index as Symbol)
}

/// How likely the start of a word is to be written up to each step.
struct Start {
    symbol: Symbol,
    /// Ending in its last letter at that step, or in a blank after it.
    letter: Vec<f32>,
    blank: Vec<f32>,
    /// The most likely it is at any step.
    peak: f32,
}

impl Start {
    /// How likely it is the whole word.
    fn end(&self) -> Option<f32> {
        Some(self.letter.last()? + self.blank.last()?)
    }
}

/// The words found so far, each with its score and what it is joined to.
struct Found<'a> {
    words: Vec<(f32, &'a str, &'a str)>,
    best: f32,
}

impl Found<'_> {
    /// Words less likely to be written than this need not be looked at.
    fn hopeless(&self) -> f32 {
        (self.best - BEHIND).exp().max(HOPELESS)
    }
}

/// A word to look for, and the logarithm of the share of all words it is.
#[derive(Clone, Copy)]
pub struct Candidate<'a> {
    pub word: &'a str,
    pub used: f32,
}

/// What the network saw in some strokes.
pub struct Reading {
    /// For each step, how likely each class is, next to the likeliest one.
    classes: Vec<[f32; CLASSES]>,
    /// The same for symbols.
    likely: Vec<[f32; SYMBOLS]>,
}

impl Reading {
    pub(super) fn new(scores: &Grid) -> Reading {
        let mut classes = vec![[0.0; CLASSES]; scores.width];
        for class in 0..CLASSES.min(scores.channels) {
            for (step, score) in classes.iter_mut().zip(scores.row(class, 0)) {
                step[class] = *score;
            }
        }
        for step in &mut classes {
            let best = step.iter().copied().fold(f32::MIN, f32::max);
            step.iter_mut().for_each(|score| *score = (*score - best).exp());
        }
        let likely = classes
            .iter()
            .map(|step| {
                let mut likely = [0.0; SYMBOLS];
                for (class, p) in step.iter().enumerate() {
                    likely[symbol_of_class(class)] += p;
                }
                for (i, plain) in ACCENTS.iter().enumerate() {
                    likely[ACCENTED + i] += LEFT_OUT * likely[(plain - b'a') as usize + 1];
                }
                likely[APOSTROPHE] += LEFT_OUT * likely[BLANK];
                likely
            })
            .collect();
        Reading { classes, likely }
    }

    /// What was written, letter by letter.
    pub fn literal(&self) -> String {
        self.likeliest(|c| c.is_alphanumeric() || "'-".contains(c))
    }

    /// The likeliest letters without a dictionary, of those `allowed`.
    fn likeliest(&self, allowed: impl Fn(char) -> bool) -> String {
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

    /// The words of a dictionary that this is most likely to be, each with its
    /// score, for `choose`: enough to fill `limit` places. `joining` are what
    /// a word may follow without a space, such as "l'". Quickest if words that
    /// start alike come one after the other.
    pub fn words<'a>(&self, words: impl Iterator<Item = Candidate<'a>> + Clone, joining: &[&'a str], limit: usize) -> Vec<(String, f32)> {
        let mut found = Found { words: Vec::new(), best: f32::MIN };
        self.search(Vec::new(), "", words.clone(), &mut found);
        let elided = words
            .filter(|c| c.word.starts_with(|c: char| "aeiouhAEIOUH".contains(c) || !c.is_ascii()))
            .map(|c| Candidate { used: c.used - JOINED, ..c });
        for joining in joining {
            if let Some(starts) = self.starts(joining, found.hopeless()) {
                self.search(starts, joining, elided.clone(), &mut found);
            }
        }
        let mut found = found.words;
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(2 * limit);
        let capitals = |(score, joining, word)| {
            let (cased, word) = self.with_capitals(&format!("{joining}{word}"));
            (word, score + cased)
        };
        found.into_iter().map(capitals).collect()
    }

    /// The `limit` best of what `words` found in every dictionary, and of what
    /// it says without one, best first, with their scores. What was written
    /// letter by letter is always among them.
    pub fn choose(&self, mut ranked: Vec<(String, f32)>, limit: usize) -> Vec<(String, f32)> {
        // Without the dictionary: a name, or a number, whose digits may look
        // more like letters ("0" and "O").
        let written = self.literal();
        let longer = written.chars().count().saturating_sub(6) as f32;
        let unknown = self.spelled(written, UNKNOWN - LONGER * longer);
        ranked.extend(unknown.clone());
        let number = self.spelled(self.likeliest(|c| c.is_ascii_digit()), NUMBER);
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

    /// `text` as if it were a word used this much.
    fn spelled(&self, text: String, used: f32) -> Option<(String, f32)> {
        let score = self.written(&text)?.ln() + USE * used;
        Some((text, score))
    }

    /// Add how well each word fits, after `starts`, to `found`.
    fn search<'a>(&self, mut starts: Vec<Start>, joining: &'a str, words: impl Iterator<Item = Candidate<'a>>, found: &mut Found<'a>) {
        let fixed = starts.len();
        for Candidate { word, used } in words {
            // Keep what this word shares with the last one.
            let mut shared = fixed;
            let mut letters = word.chars().peekable();
            while let Some(start) = starts.get(shared)
                && letters.peek().is_some_and(|c| symbol(*c) == Some(start.symbol))
            {
                letters.next();
                shared += 1;
            }
            starts.truncate(shared);
            let hopeless = found.hopeless();
            for c in letters {
                if starts.last().is_some_and(|start| start.peak < hopeless) {
                    break;
                }
                let Some(symbol) = symbol(c) else {
                    // Not in this alphabet: nothing to find.
                    starts.truncate(fixed);
                    break;
                };
                starts.push(self.next(starts.last(), symbol));
            }
            if let Some(whole) = starts.last().filter(|_| starts.len() > fixed && starts.len() == fixed + word.chars().count())
                && let Some(end) = whole.end().filter(|end| *end >= hopeless)
            {
                let score = end.ln() + USE * used;
                found.best = found.best.max(score);
                found.words.push((score, joining, word));
            }
        }
    }

    /// The starts of a word that begins with `text`, if it may be one.
    fn starts(&self, text: &str, hopeless: f32) -> Option<Vec<Start>> {
        let mut starts: Vec<Start> = Vec::new();
        for c in text.chars() {
            starts.push(self.next(starts.last(), symbol(c)?));
            if starts.last()?.peak < hopeless {
                return None;
            }
        }
        Some(starts)
    }

    /// One letter more after `before`, or the first one.
    fn next(&self, before: Option<&Start>, symbol: Symbol) -> Start {
        let doubled = before.is_some_and(|before| before.symbol == symbol);
        let chances = self.likely.iter().map(|step| (step[symbol as usize], step[BLANK]));
        let (letter, blank) = go_on(before.map(|b| (&b.letter[..], &b.blank[..])), doubled, chances);
        let peak = letter.iter().copied().fold(0.0, f32::max);
        Start { symbol, letter, blank, peak }
    }

    /// How likely `text` was written just so, capitals and accents included.
    fn written(&self, text: &str) -> Option<f32> {
        let mut before: Option<(Vec<f32>, Vec<f32>)> = None;
        let mut last = 0;
        for c in text.chars() {
            let class = LETTERS.chars().position(|l| l == c)? + 1;
            let chances = self.classes.iter().map(|step| (step[class], step[BLANK]));
            let (letter, blank) = go_on(before.as_ref().map(|b| (&b.0[..], &b.1[..])), class == last, chances);
            before = Some((letter, blank));
            last = class;
        }
        let (letter, blank) = before?;
        Some((letter.last()? + blank.last()?).max(f32::MIN_POSITIVE))
    }

    /// `word` with the capitals it was written with, and by how much that
    /// makes it less likely.
    fn with_capitals(&self, word: &str) -> (f32, String) {
        let mut chars = word.chars();
        let capitalized: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
        // The network doesn't tell capitals with an accent apart, nor which
        // accent it is.
        let plain = |text: &str| -> String {
            text.chars()
                .map(|c| match symbol(c).map(usize::from) {
                    Some(s) if s >= ACCENTED => LETTERS.chars().nth(s + 25).unwrap_or(c),
                    _ => c,
                })
                .collect()
        };
        let chance = |text: &str| self.written(&plain(text)).unwrap_or(f32::MIN_POSITIVE);
        let as_is = chance(word);
        let mut best = (as_is, word.to_string());
        for other in [capitalized, word.to_uppercase()] {
            let chance = chance(&other) * CAPITALS;
            if other != word && chance > best.0 {
                best = (chance, other);
            }
        }
        (if best.1 == word { 0.0 } else { CAPITALS.ln() }, best.1)
    }
}

/// How likely one letter more is written up to each step, ending in it or in
/// a blank. `before` is the same without that letter. `chances` are each
/// step's for the letter and for a blank. A `doubled` letter needs a blank in
/// between.
fn go_on(before: Option<(&[f32], &[f32])>, doubled: bool, chances: impl ExactSizeIterator<Item = (f32, f32)>) -> (Vec<f32>, Vec<f32>) {
    let mut letters = Vec::with_capacity(chances.len());
    let mut blanks = Vec::with_capacity(chances.len());
    let (mut letter, mut blank) = (0.0f32, 0.0f32);
    // Before the first letter: blanks up to here.
    let mut nothing = 1.0f32;
    for (step, (is_letter, is_blank)) in chances.enumerate() {
        let from = match before {
            None => nothing,
            Some(_) if step == 0 => 0.0,
            Some((letters, blanks)) => blanks[step - 1] + if doubled { 0.0 } else { letters[step - 1] },
        };
        nothing *= is_blank;
        blank = is_blank * (blank + letter);
        letter = is_letter * (letter + from);
        // Numbers any smaller are slow to count with.
        letter = if letter < 1e-30 { 0.0 } else { letter };
        blank = if blank < 1e-30 { 0.0 } else { blank };
        nothing = if nothing < 1e-30 { 0.0 } else { nothing };
        letters.push(letter);
        blanks.push(blank);
    }
    (letters, blanks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reading of `text` that is sure of each letter, but for `doubts`:
    /// (step, letter, how likely next to the sure one). Letters are at every
    /// other step.
    fn reading(text: &str, doubts: &[(usize, char, f32)]) -> Reading {
        let class = |c: char| LETTERS.chars().position(|l| l == c).unwrap() + 1;
        let mut scores = Grid::new(CLASSES, 1, 2 * text.chars().count() + 1);
        scores.data.fill(-20.0);
        for step in 0..scores.width {
            let sure = if step % 2 == 1 { class(text.chars().nth(step / 2).unwrap()) } else { 0 };
            scores.row_mut(sure, 0)[step] = 0.0;
        }
        for &(at, letter, chance) in doubts {
            scores.row_mut(class(letter), 0)[2 * at + 1] = chance.ln();
        }
        Reading::new(&scores)
    }

    fn words(reading: &Reading, words: &[(&str, f32)]) -> Vec<String> {
        // `used` is of a count, out of about e^20.
        let found = reading.words(words.iter().map(|&(word, used)| Candidate { word, used: used - 20.0 }), &["l'", "un'"], 5);
        reading.choose(found, 5).into_iter().map(|(word, _)| word).collect()
    }

    #[test]
    fn classes_are_letters() {
        assert_eq!(LETTERS.chars().count() + 1, CLASSES);
        for (i, c) in LETTERS.chars().take_while(|c| *c != '.').enumerate() {
            assert_eq!(symbol(c).map(usize::from), Some(symbol_of_class(i + 1)), "{c}");
        }
        assert_eq!(symbol('È'), symbol('é'));
        assert_eq!(symbol('ç'), symbol('c'));
        assert_eq!(symbol('ж'), None);
    }

    #[test]
    fn common_words_win_where_the_writing_is_unclear() {
        let unclear = reading("cat", &[(1, 'u', 0.8)]);
        assert_eq!(words(&unclear, &[("cat", 5.0), ("cut", 5.0)])[..2], ["cat", "cut"]);
        assert_eq!(words(&unclear, &[("cat", 5.0), ("cut", 9.0)])[..2], ["cut", "cat"]);
        // But not where it is clear.
        assert_eq!(words(&reading("cat", &[]), &[("cat", 0.0), ("cut", 15.0)])[0], "cat");
    }

    #[test]
    fn doubled_letters_are_two() {
        let list = [("palla", 5.0), ("pala", 5.0)];
        assert_eq!(words(&reading("palla", &[]), &list)[0], "palla");
        assert_eq!(words(&reading("pala", &[]), &list)[0], "pala");
    }

    #[test]
    fn capitals_come_from_the_writing() {
        for (written, word) in [("Casa", "Casa"), ("CASA", "CASA"), ("casa", "casa"), ("john", "John")] {
            assert_eq!(words(&reading(written, &[]), &[("casa", 5.0), ("John", 5.0)])[0], word);
        }
    }

    #[test]
    fn accents_choose_between_words_and_may_be_left_out() {
        let list = [("e", 15.0), ("è", 14.0), ("perché", 9.0), ("don't", 9.0)];
        assert_eq!(words(&reading("é", &[]), &list)[0], "è");
        assert_eq!(words(&reading("e", &[]), &list)[0], "e");
        assert_eq!(words(&reading("perche", &[]), &list)[0], "perché");
        assert_eq!(words(&reading("dont", &[]), &list)[0], "don't");
    }

    #[test]
    fn a_letter_on_its_own_may_be_small_or_a_capital() {
        let list = [("so", 12.0), ("I", 15.0)];
        assert_eq!(words(&reading("S", &[(0, 's', 0.4)]), &list)[..2], ["s", "S"]);
        assert_eq!(words(&reading("I", &[(0, 'l', 0.5)]), &list)[0], "I");
    }

    #[test]
    fn joined_words_are_found() {
        assert_eq!(words(&reading("l'acqua", &[]), &[("acqua", 9.0), ("lacca", 5.0)])[0], "l'acqua");
        assert_eq!(words(&reading("lacca", &[]), &[("acqua", 9.0), ("lacca", 5.0)])[0], "lacca");
    }

    #[test]
    fn names_and_numbers_need_no_dictionary() {
        assert_eq!(words(&reading("Zorgblat", &[]), &[("casa", 9.0)]), ["Zorgblat"]);
        assert_eq!(words(&reading("1984", &[]), &[]), ["1984"]);
        assert_eq!(words(&reading("2O", &[(1, '0', 0.3)]), &[("casa", 9.0)]), ["20", "2O"]);
        assert!(words(&reading("", &[]), &[("casa", 9.0), ("мир", 9.0), ("", 9.0)]).is_empty());
    }
}
