//! Punctuation around a word: which there is, and what it does to the words.

/// Added to all of the below: how willingly any is read.
pub const ANY: f32 = 1.5;
/// What may stand right before a word, and how likely that is next to none,
/// as a logarithm.
pub const BEFORE: [(&str, f32); 2] = [("(", -4.0), ("\"", -4.0)];
/// The same for what may stand right after one.
pub const AFTER: [(&str, f32); 16] = [
    (".", -2.5),
    (",", -2.5),
    ("?", -3.5),
    ("!", -3.5),
    (":", -4.0),
    (";", -4.5),
    (")", -4.0),
    ("\"", -4.0),
    ("...", -5.5),
    (").", -6.0),
    ("),", -6.0),
    ("\".", -6.5),
    ("\",", -6.5),
    (".\"", -6.5),
    ("?\"", -7.0),
    ("!\"", -7.0),
];

/// The most signs there are after a word.
pub const LONGEST: usize = 3;

fn opening(c: char) -> bool {
    matches!(c, '(' | '"')
}

fn closes(c: char) -> bool {
    matches!(c, ')' | '"') || attaches(c.encode_utf8(&mut [0; 4]))
}

/// Punctuation that goes right after a word when it is typed, without a space
/// before it. Not a bracket: it may be meant for later.
pub fn attaches(text: &str) -> bool {
    matches!(text, "." | "," | "!" | "?" | ";" | ":")
}

/// The words that the next one follows, after `before` and then `marked`,
/// which is `word` with its punctuation: none after a comma, and only what is
/// in the same bracket.
pub fn followed<W>(mut before: Vec<W>, word: W, marked: &str) -> Vec<W> {
    if bare(marked).is_empty() || pauses(marked) {
        return Vec::new();
    }
    if opens(marked) {
        before.clear();
    }
    before.push(word);
    before
}

/// `text` without the marks around it: "(hello," is "hello". An apostrophe is
/// part of the word ("po'"), and a sign on its own is none.
pub fn bare(text: &str) -> &str {
    let word = unclosed(unopened(text));
    if word.contains(char::is_alphanumeric) { word } else { "" }
}

/// `text` without the marks at its end.
pub fn unclosed(text: &str) -> &str {
    text.trim_end_matches(closes)
}

/// `text` without the marks at its start.
pub fn unopened(text: &str) -> &str {
    text.trim_start_matches(opening)
}

/// Whether `text` starts with a bracket or a quote.
pub fn opens(text: &str) -> bool {
    text.starts_with(opening)
}

/// Whether no space goes between `text` and what comes next.
pub fn opens_next(text: &str) -> bool {
    text == "("
}

/// Whether `text` ends a part of the sentence: the next word doesn't follow
/// from the last one.
pub fn pauses(text: &str) -> bool {
    text.ends_with(closes)
}

/// Whether `text` is only marks that go right after a word.
pub fn only_closes(text: &str) -> bool {
    !text.is_empty() && text != "\"" && text.chars().all(closes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_told_from_the_word() {
        for (text, word) in
            [("(hello,", "hello"), ("po'", "po'"), ("l'acqua.", "l'acqua"), ("3.50", "3.50"), ("?", ""), ("-", ""), ("+", "")]
        {
            assert_eq!(bare(text), word);
        }
        assert!(pauses("so,") && !pauses("so"));
        assert!(only_closes(".") && only_closes("...") && !only_closes("(") && !only_closes("\"") && !only_closes(""));
    }
}
