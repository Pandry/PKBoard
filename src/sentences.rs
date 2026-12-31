//! Where a sentence starts, for capitals and for the words that come there.

/// Whether a sentence starts after `before`: it is empty, ends in a newline,
/// or ends in a sentence mark and a space.
pub fn starts_after(before: &str) -> bool {
    before.is_empty() || before.ends_with('\n') || before.strip_suffix(' ').is_some_and(ends)
}

/// Whether `text` ends in a sentence mark.
pub fn ends(text: &str) -> bool {
    text.ends_with(['.', '!', '?']) && !ends_in_abbreviation(text)
}

/// What is written with a dot in the middle of a sentence, in English and
/// Italian. Not those that are words too, such as "no.", or that end a
/// sentence as often, such as "p.m.". One list for all languages: sentences
/// mix them.
const ABBREVIATIONS: [&str; 22] = [
    "approx.", "cf.", "dr.", "e.g.", "etc.", "i.e.", "mr.", "mrs.", "ms.", "prof.", "vs.", // English
    "avv.", "dott.", "ecc.", "egr.", "es.", "ing.", "p.es.", "pag.", "sig.", "spett.", "tel.",
];

/// Whether the dot at the end of `text` belongs to its last word.
pub fn ends_in_abbreviation(text: &str) -> bool {
    let word = text.rsplit(|c: char| c.is_whitespace() || c == '\'').next().unwrap_or("");
    // "(e.g.", "l'ing."
    ABBREVIATIONS.contains(&word.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::starts_after;

    #[test]
    fn a_sentence_starts_after_a_mark_but_not_an_abbreviation() {
        for before in ["", "so.\n", "So it is. ", "Is it? ", "No! ", "an ex. ", "nodr. ", "etc.\n", "etc? "] {
            assert!(starts_after(before), "{before:?}");
        }
        for before in
            ["so", "so.", "so, ", "e.g. ", "(E.g. ", "apples, etc. ", "Ask Dr. ", "ask\nmr. ", "pane, ecc. ", "Il Sig. ", "l'ing. "]
        {
            assert!(!starts_after(before), "{before:?}");
        }
    }
}
