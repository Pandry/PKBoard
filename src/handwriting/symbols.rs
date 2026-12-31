//! The characters that the network tells apart, and those that words are
//! compared by: the same, but for capitals.

use crate::language;

/// What the network tells apart, after the blank: CLASSES in
/// tools/handwriting/alphabet.py.
pub const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'-áéíóúñ.,:;!?()%+=/<>\"€$@ ";
pub const CLASSES: usize = 90;

/// A letter, digit or mark in either case, as an index into `Reading::likely`:
/// the blank, 26 letters, 10 digits, "'", "-", 6 accented letters, and
/// punctuation and signs, and the space.
pub type Symbol = u8;
pub const BLANK: usize = 0;
pub const APOSTROPHE: usize = 37;
pub const ACCENTED: usize = 39;
/// The letters with an accent, in the network's order.
pub const ACCENTS: [u8; 6] = *b"aeioun";
pub const SYMBOLS: usize = CLASSES - 26;
/// The space between two words, as a class and as a symbol.
pub const SPACE_CLASS: usize = CLASSES - 1;
pub const SPACE: usize = SYMBOLS - 1;
pub const HYPHEN: usize = APOSTROPHE + 1;

/// The symbol for a class of the network, whose own index counts the blank.
pub fn symbol_of_class(class: usize) -> usize {
    if class > 26 { class - 26 } else { class }
}

pub fn symbol(c: char) -> Option<Symbol> {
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

/// The same for punctuation.
pub fn mark(c: char) -> Option<usize> {
    LETTERS.chars().position(|letter| letter == c).map(|class| symbol_of_class(class + 1))
}

/// `text` as the network's classes have it: it doesn't tell capitals with an
/// accent apart, nor which accent it is.
pub fn plain(text: &str) -> String {
    text.chars()
        .map(|c| match symbol(c).map(usize::from) {
            Some(s) if s >= ACCENTED => LETTERS.chars().nth(s + 25).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// The network's classes for `text`, without what it has none for.
pub fn classes(text: &str) -> Vec<usize> {
    plain(text).chars().filter_map(|c| LETTERS.chars().position(|letter| letter == c)).map(|class| class + 1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_letters() {
        assert_eq!(LETTERS.chars().count() + 1, CLASSES);
        for (i, c) in LETTERS.chars().take_while(|c| *c != '.').enumerate() {
            assert_eq!(symbol(c).map(usize::from), Some(symbol_of_class(i + 1)), "{c}");
        }
        assert_eq!(symbol('È'), symbol('é'));
        assert_eq!(symbol('ç'), symbol('c'));
        assert_eq!(symbol('ж'), None);
        assert_eq!(classes("aB è\u{16a0}1"), [1, 28, SPACE_CLASS, 66, 54]);
    }
}
