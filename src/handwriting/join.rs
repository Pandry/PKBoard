//! What belongs together with no space between: punctuation and its word, and
//! what a hyphen joins.

use super::marks;
use super::phrase::{Other, Phrase};

/// With the next word too if there is a dash before it, or with the last one:
/// "well-known", as "well -" in place of "well" says little.
pub fn hyphenated(other: Other, words: &[String]) -> Other {
    let Other { at, text } = &other;
    let (before, after) = (at.start.checked_sub(1).and_then(|at| words.get(at)), words.get(at.end));
    if let (Some(text), Some(after)) = (text.strip_suffix(" -"), after) {
        Other { at: at.start..at.end + 1, text: format!("{text}-{after}") }
    } else if let (Some(text), Some(before)) = (text.strip_prefix("- "), before) {
        Other { at: at.start - 1..at.end, text: format!("{before}-{text}") }
    } else {
        other
    }
}

/// `close`, see `together`, where there is a dash. If that is a word of its own
/// it is close to both words around it or to none, but for that of "-5".
pub fn dashes_between(words: &[String], mut close: Vec<bool>) -> Vec<bool> {
    for (words, close) in words.windows(2).zip(close.iter_mut().skip(1)) {
        *close &= words[0].ends_with('-') || words[1].starts_with('-');
    }
    for at in (0..words.len()).filter(|at| words[*at] == "-") {
        let [before, after] = [at, at + 1].map(|at| close.get(at).copied().unwrap_or(false));
        // Not after a number: that is a sum.
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let sum = at.checked_sub(1).and_then(|at| words.get(at)).is_some_and(|word| digit(word.chars().next_back()));
        let next = words.get(at + 1).map_or("", String::as_str);
        // "-x" only where nothing is before it.
        let letter = at == 0 && next.chars().count() == 1 && next.chars().all(char::is_alphabetic);
        let negative = after && !before && !sum && (digit(next.chars().next()) || letter);
        if !negative {
            close.iter_mut().skip(at).take(2).for_each(|close| *close = before && after);
        }
    }
    close
}

/// "well - known" for each "well-known", and the other way around. `close`:
/// see `together`.
pub fn other_dashes(words: &[String], close: &[bool]) -> Vec<Other> {
    let is_word = |word: &String| word.chars().any(char::is_alphanumeric);
    let around = words.windows(3).zip(close.iter().skip(1)).enumerate();
    let dashes = around.filter(|(_, (words, _))| words[1] == "-" && is_word(&words[0]) && is_word(&words[2]));
    dashes.map(|(at, (words, close))| Other { at: at..at + 3, text: words.join(if *close { " " } else { "" }) }).collect()
}

/// Punctuation that was read on its own goes to its word, and so does what
/// else that could be. `close`: whether each word follows the one before with
/// no space, for a hyphen.
pub fn together(words: &[String], others: Vec<Other>, close: &[bool]) -> Phrase {
    // Whether there is a space before each.
    let close = |place: usize| close.get(place).copied().unwrap_or(false);
    let apart = |place: usize| !(place == 0 || close(place) || touch(&words[place - 1], &words[place]));
    // Which of the final words each is in.
    let mut last = 0;
    let places: Vec<usize> = (0..words.len())
        .map(|place| {
            last += usize::from(place > 0 && apart(place));
            last
        })
        .collect();
    // The words of one final word that `takes` is true for, as one.
    let joined = |of: usize, takes: &dyn Fn(usize) -> bool| -> String {
        words
            .iter()
            .zip(&places)
            .enumerate()
            .filter(|(place, (_, at))| **at == of && takes(*place))
            .map(|(_, (word, _))| word.as_str())
            .collect()
    };
    let others = others
        .into_iter()
        .filter_map(|Other { at, text }| {
            let (first, last) = (*places.get(at.start)?, *places.get(at.end.checked_sub(1)?)?);
            let before = joined(first, &|place| place < at.start);
            let after = joined(last, &|place| place >= at.end);
            let space = if before.is_empty() || touch(&before, &text) || close(at.start) { "" } else { " " };
            Some(Other { at: first..last + 1, text: format!("{before}{space}{text}{after}") })
        })
        .collect();
    let count = words.len().min(places.last().map_or(0, |last| last + 1));
    Phrase { words: (0..count).map(|of| joined(of, &|_| true)).collect(), others }
}

/// Whether there is no space between the two.
fn touch(before: &str, after: &str) -> bool {
    marks::only_closes(after) || marks::opens_next(before)
}

#[cfg(test)]
pub mod tests {
    use std::ops::Range;

    use super::*;

    pub fn other(at: Range<usize>, text: &str) -> Other {
        Other { at, text: text.into() }
    }

    #[test]
    fn punctuation_goes_to_its_word() {
        let join = |words: &str, others: &[Other], close: &[bool]| {
            let phrase = together(&words.split(' ').map(str::to_string).collect::<Vec<_>>(), others.to_vec(), close);
            (phrase.words.join(" "), phrase.others)
        };
        // A pick replaces the word with what is around it.
        let others = [other(0..1, "Hallo"), other(2..3, "word"), other(1..2, "."), other(1..3, "now")];
        let (words, others) = join("hello , world", &others, &[]);
        assert_eq!(words, "hello, world");
        assert_eq!(others, [other(0..1, "Hallo,"), other(1..2, "word"), other(0..1, "hello."), other(0..2, "hello now")]);
        assert_eq!(join("so ( well ) ?", &[], &[]).0, "so (well)?");
        assert_eq!(join("well - known", &[], &[false, true, true]).0, "well-known");
        assert_eq!(join("well -knuwn one", &[], &[false, true, false]).0, "well-knuwn one");
        assert_eq!(join("well - known", &[], &[]).0, "well - known");
        assert_eq!(join(". so", &[], &[]).0, ". so");
        let words: Vec<String> = "a well known one".split(' ').map(str::to_string).collect();
        for dash in [other(1..2, "well -"), other(2..3, "- known")] {
            assert_eq!(hyphenated(dash, &words), other(1..3, "well-known"));
        }
        assert_eq!(hyphenated(other(3..4, "one -"), &words), other(3..4, "one -"));
        let words: Vec<String> = "a well - known one".split(' ').map(str::to_string).collect();
        for (is_close, other_text) in [(true, "well - known"), (false, "well-known")] {
            let close = [false, false, is_close, is_close, false];
            let others = other_dashes(&words, &close);
            assert_eq!(others, [other(1..4, other_text)]);
            let at = if is_close { 1..2 } else { 1..4 };
            assert_eq!(together(&words, others, &close).others, [other(at, other_text)]);
        }
        // Where no dash was read there is a space.
        assert_eq!(dashes_between(&["of", "the", "-one"].map(str::to_string), vec![false, true, true]), [false, false, true]);
        // A negative number, but not a sum.
        let negative = |text: &str| {
            let words: Vec<String> = text.split(' ').map(str::to_string).collect();
            let close = words.iter().enumerate().map(|(at, _)| at > 0 && words[at - 1] == "-").collect();
            together(&words, Vec::new(), &dashes_between(&words, close)).words.join(" ")
        };
        for (text, want) in [
            ("- 5", "-5"),
            ("is - 10 today", "is -10 today"),
            ("- 5%", "-5%"),
            ("- x", "-x"),
            ("- so", "- so"),
            ("5 - 3", "5 - 3"),
            ("a - b", "a - b"),
        ] {
            assert_eq!(negative(text), want);
        }
        // One side is never close alone otherwise.
        assert_eq!(dashes_between(&words, vec![false, false, true, true, false]), [false, false, true, true, false]);
        assert_eq!(dashes_between(&words, vec![false, false, true, false, false]), [false; 5]);
        assert_eq!(dashes_between(&words[..3], vec![false, false, true]), [false; 3]);
    }
}
