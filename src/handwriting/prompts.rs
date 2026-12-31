//! What to ask somebody to write, so that the network learns their hand.

use crate::language::{ENGLISH, Language};

const PROMPTS: &str = include_str!("../../data/practice.txt");
/// What is the same in every language: numbers and equations.
const EVERYBODY: &str = "-";
/// How many lines make up the practice.
const COUNT: usize = 50;
/// One in so many is such a number or equation: without any, those are read
/// worse after the practice than before.
const NUMBERS: usize = 4;

/// The lines for somebody who writes `languages`, in order. They get as many
/// of each. A language without lines of its own gets the English ones: the
/// letters are much the same.
pub fn prompts(languages: &[Language]) -> Vec<&'static str> {
    lines_for(languages, PROMPTS)
}

fn lines_for<'a>(languages: &[Language], text: &'a str) -> Vec<&'a str> {
    let of = |code: &str| -> Vec<&'a str> {
        let lines = text.lines().filter_map(|line| line.split_once(' '));
        lines.filter(|(language, _)| *language == code).map(|(_, prompt)| prompt).collect()
    };
    let mut words: Vec<Vec<&str>> = Vec::new();
    for language in languages.iter().filter(|language| language.is_latin()) {
        let own = Some(of(language.code)).filter(|own| !own.is_empty()).unwrap_or_else(|| of(ENGLISH.code));
        if !words.contains(&own) {
            words.push(own);
        }
    }
    let longest = words.iter().map(Vec::len).max().unwrap_or(0);
    let mut in_turn = (0..longest).flat_map(|i| words.iter().filter_map(move |own| own.get(i).copied()));
    let mut numbers = of(EVERYBODY).into_iter();
    let next = |i: usize| if (i + 1).is_multiple_of(NUMBERS) { numbers.next().or_else(|| in_turn.next()) } else { in_turn.next() };
    (0..COUNT).map_while(next).collect()
}

#[cfg(test)]
mod tests {
    use super::super::symbols;
    use super::*;

    fn of(locales: &[&str]) -> Vec<&'static str> {
        prompts(&locales.iter().filter_map(|locale| Language::of_locale(locale)).collect::<Vec<_>>())
    }

    #[test]
    fn everybody_gets_their_languages() {
        let (english, italian, both) = (of(&["en"]), of(&["it"]), of(&["en", "it"]));
        assert_eq!([english.len(), italian.len(), both.len()], [COUNT; 3]);
        let has = |list: &[&str], other: &[&str]| list.iter().filter(|line| other.contains(line)).count();
        // Only numbers and equations are for both.
        assert_eq!(has(&english, &italian), COUNT / NUMBERS);
        assert!(has(&both, &english) >= COUNT / 2 && has(&both, &italian) >= COUNT / 2);
        // Lines of their own there are none of.
        assert_eq!(of(&["de"]), english);
        assert_eq!(of(&["de", "fr", "en"]), english);
        assert_eq!(of(&["it", "ru"]), italian);
        assert!(of(&["ru"]).is_empty());
    }

    #[test]
    fn a_line_can_be_written_and_read() {
        for list in [of(&["en"]), of(&["it"])] {
            for (i, line) in list.iter().enumerate() {
                assert!(line.chars().count() <= 26, "too long: {line}");
                assert_eq!(symbols::classes(line).len(), line.chars().count(), "{line}");
                assert!(!list[..i].contains(line), "twice: {line}");
            }
        }
    }

    #[test]
    fn all_letters_and_signs_are_asked_for() {
        for languages in [&["en"][..], &["it"], &["en", "it"]] {
            let list = of(languages);
            let missing = |lines: &[&str], of: &str| of.chars().filter(|c| !lines.iter().any(|line| line.contains(*c))).collect::<String>();
            assert_eq!(missing(&list, "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'-.,:;!?()%+=/<>\"€$@"), "", "{languages:?}");
            // The first half has every small letter already.
            assert_eq!(missing(&list[..COUNT / 2], "abcdefghijklmnopqrstuvwxyz"), "", "{languages:?}");
        }
        assert_eq!("àèìòùé".chars().filter(|c| !of(&["it"]).concat().contains(*c)).count(), 0);
    }
}
