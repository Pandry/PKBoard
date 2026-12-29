//! The words in a Hunspell dictionary, for languages without a word list of
//! our own.
//!
//! The `.dic` file has base words with flags, and the `.aff` file says what
//! endings and beginnings each flag allows. This lists the words that makes,
//! up to a limit. It leaves out compounds, which have no end, endings that go
//! on other endings, and words marked as not to be suggested.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Some languages make millions of words. Base words come first, then endings,
/// then beginnings, so the plainest are kept.
const MAX_WORDS: usize = 400_000;
/// Real ones are up to about 10 MB.
const MAX_FILE: u64 = 64 << 20;
const MAX_LETTERS: usize = 24;

#[derive(Default)]
pub struct Words {
    /// Each word, and whether it is a base word.
    pub words: Vec<(String, bool)>,
    /// Beginnings that end in an apostrophe: "l'".
    pub joining: Vec<String>,
}

#[derive(Clone, Copy, Default)]
enum FlagKind {
    #[default]
    Short,
    Long,
    Number,
}

type Flag = u32;

struct Affix {
    strip: String,
    add: String,
    /// What the word must end (or start) with: each letter one of these, or
    /// none of them.
    condition: Vec<(bool, Vec<char>)>,
}

#[derive(Default)]
struct Rules {
    kind: FlagKind,
    /// `AF`: flags in the dictionary are numbers of these lists.
    aliases: Vec<Vec<Flag>>,
    suffixes: HashMap<Flag, Vec<Affix>>,
    prefixes: HashMap<Flag, Vec<Affix>>,
    /// Affixes that go with one at the other end.
    cross: HashSet<Flag>,
    /// Words with one of these are left out.
    hidden: Vec<Flag>,
    /// The base word with this isn't a word itself.
    need_affix: Option<Flag>,
}

/// The words of the dictionary at `dic`, with the rules next to it. `None` if
/// they can't be read.
pub fn read(dic: &Path) -> Option<Words> {
    let (aff, dic) = (load(&dic.with_extension("aff"))?, load(dic)?);
    let encoding =
        aff.split(|b| *b == b'\n').find_map(|line| line.strip_prefix(b"SET ")).map_or("ISO8859-1".into(), String::from_utf8_lossy);
    let (aff, dic) = (decode(&aff, encoding.trim())?, decode(&dic, encoding.trim())?);
    Some(expand(&Rules::parse(&aff), &dic))
}

fn load(path: &Path) -> Option<Vec<u8>> {
    if fs::metadata(path).ok()?.len() > MAX_FILE {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(bytes.strip_prefix(b"\xef\xbb\xbf").map(<[u8]>::to_vec).unwrap_or(bytes))
}

/// ISO 8859-2 from 0xA1.
const LATIN2: &str = "Ą˘Ł¤ĽŚ§¨ŠŞŤŹ\u{ad}ŽŻ°ą˛ł´ľśˇ¸šşťź˝žżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";

fn decode(bytes: &[u8], encoding: &str) -> Option<String> {
    let table = |from: u8, letters: &str| {
        let letters: Vec<char> = letters.chars().collect();
        bytes.iter().map(|&b| b.checked_sub(from).and_then(|i| letters.get(usize::from(i)).copied()).unwrap_or(char::from(b))).collect()
    };
    match encoding.to_ascii_uppercase().replace("ISO-", "ISO").as_str() {
        "UTF-8" => Some(String::from_utf8_lossy(bytes).into_owned()),
        "ISO8859-1" => Some(bytes.iter().map(|&b| char::from(b)).collect()),
        "ISO8859-2" => Some(table(0xa1, LATIN2)),
        "ISO8859-15" => Some(
            bytes
                .iter()
                .map(|&b| match b {
                    0xa6 => 'Š',
                    0xa8 => 'š',
                    0xb4 => 'Ž',
                    0xb8 => 'ž',
                    0xbc => 'Œ',
                    0xbd => 'œ',
                    0xbe => 'Ÿ',
                    b => char::from(b),
                })
                .collect(),
        ),
        _ => None,
    }
}

impl Rules {
    fn parse(aff: &str) -> Rules {
        // The flag format must be known before any flag is read.
        let kind = match aff.lines().find_map(|line| line.strip_prefix("FLAG ")).map(str::trim) {
            Some("long") => FlagKind::Long,
            Some("num") => FlagKind::Number,
            _ => FlagKind::Short,
        };
        let mut rules = Rules { kind, ..Rules::default() };
        let mut alias_header = true;
        for line in aff.lines() {
            let mut fields = line.split_whitespace();
            let (Some(name), Some(first)) = (fields.next(), fields.next()) else { continue };
            match name {
                // The first one is how many follow.
                "AF" if std::mem::take(&mut alias_header) => {}
                "AF" => rules.aliases.push(rules.split_flags(first)),
                "FORBIDDENWORD" | "NOSUGGEST" | "ONLYINCOMPOUND" => rules.hidden.extend(rules.split_flags(first)),
                "NEEDAFFIX" | "PSEUDOROOT" => rules.need_affix = rules.split_flags(first).first().copied(),
                "SFX" | "PFX" => {
                    let (Some(&flag), Some(second), Some(third)) = (rules.split_flags(first).first(), fields.next(), fields.next()) else {
                        continue;
                    };
                    let Some(condition) = fields.next().filter(|field| !field.starts_with('#')) else {
                        // The header: "SFX A Y 12". An affix may leave its
                        // condition out, but then it doesn't look like that.
                        if matches!(second, "Y" | "N") && third.parse::<u32>().is_ok() {
                            if second == "Y" {
                                rules.cross.insert(flag);
                            }
                        } else {
                            rules.add(name == "SFX", flag, second, third, ".");
                        }
                        continue;
                    };
                    rules.add(name == "SFX", flag, second, third, condition);
                }
                _ => {}
            }
        }
        rules
    }

    fn add(&mut self, suffix: bool, flag: Flag, strip: &str, add: &str, condition: &str) {
        let part = |text: &str| if text == "0" { String::new() } else { text.replace('’', "'") };
        // After a slash: flags for what may go on this affix.
        let (add, more) = add.split_once('/').unwrap_or((add, ""));
        if self.flags(more).iter().any(|flag| self.hidden.contains(flag) || self.need_affix == Some(*flag)) {
            return;
        }
        let affix = Affix { strip: part(strip), add: part(add), condition: parse_condition(condition) };
        let affixes = if suffix { &mut self.suffixes } else { &mut self.prefixes };
        affixes.entry(flag).or_default().push(affix);
    }

    fn split_flags(&self, text: &str) -> Vec<Flag> {
        let chars = || text.chars().map(|c| c as u32);
        match self.kind {
            FlagKind::Short => chars().collect(),
            // Two characters a flag, ASCII in practice.
            FlagKind::Long => chars().collect::<Vec<_>>().chunks(2).map(|c| c[0] << 16 | c.get(1).unwrap_or(&0) & 0xffff).collect(),
            FlagKind::Number => text.split(',').filter_map(|n| n.trim().parse().ok()).collect(),
        }
    }

    fn flags(&self, text: &str) -> Vec<Flag> {
        if self.aliases.is_empty() || text.is_empty() {
            return self.split_flags(text);
        }
        text.parse::<usize>().ok().and_then(|n| self.aliases.get(n.checked_sub(1)?).cloned()).unwrap_or_default()
    }
}

fn parse_condition(text: &str) -> Vec<(bool, Vec<char>)> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '.' => (false, Vec::new()),
            '[' => {
                let set: Vec<char> = chars.by_ref().take_while(|c| *c != ']').collect();
                match set.split_first() {
                    Some(('^', rest)) => (false, rest.to_vec()),
                    _ => (true, set),
                }
            }
            c => (true, vec![c]),
        });
    }
    out
}

impl Affix {
    fn fits(&self, letters: impl Iterator<Item = char>) -> bool {
        let mut letters = letters;
        self.condition.iter().all(|(among, set)| letters.next().is_some_and(|c| set.contains(&c) == *among))
    }

    fn ending(&self, word: &str) -> Option<String> {
        let skip = word.chars().count().checked_sub(self.condition.len())?;
        let rest = word.strip_suffix(self.strip.as_str())?;
        self.fits(word.chars().skip(skip)).then(|| format!("{rest}{}", self.add))
    }

    fn beginning(&self, word: &str) -> Option<String> {
        let rest = word.strip_prefix(self.strip.as_str())?;
        self.fits(word.chars()).then(|| format!("{}{rest}", self.add))
    }
}

/// Letters and apostrophes, with no capital after the first: no "10th",
/// "e-mail" or "UNESCO".
fn plain_word(word: &str) -> bool {
    let mut count = 0;
    word.chars().all(|c| {
        count += 1;
        c == '\'' || (c.is_alphabetic() && (count == 1 || !c.is_uppercase()))
    }) && count <= MAX_LETTERS
        && !word.starts_with('\'')
}

fn expand(rules: &Rules, dic: &str) -> Words {
    let mut out = Words::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut keep = |word: String, base: bool, words: &mut Vec<(String, bool)>| {
        if words.len() < MAX_WORDS && !word.is_empty() && plain_word(&word) && !seen.contains(&word) {
            seen.insert(word.clone());
            words.push((word, base));
        }
    };

    let mut bases: Vec<(String, Vec<Flag>)> = Vec::new();
    let mut hidden: HashSet<String> = HashSet::new();
    // The first line is how many words follow.
    for line in dic.lines().skip(1) {
        // "word/FLAGS po:noun": only the word and flags matter here.
        let entry = line.split_whitespace().next().unwrap_or("");
        let (word, flags) = entry.split_once('/').unwrap_or((entry, ""));
        let word = word.replace('’', "'");
        if !plain_word(&word) || word.is_empty() {
            continue;
        }
        let flags = rules.flags(flags);
        if flags.iter().any(|flag| rules.hidden.contains(flag)) {
            hidden.insert(word);
        } else {
            bases.push((word, flags));
        }
    }
    bases.retain(|(word, _)| !hidden.contains(word));

    for (word, flags) in &bases {
        if !rules.need_affix.is_some_and(|flag| flags.contains(&flag)) {
            keep(word.clone(), true, &mut out.words);
        }
    }
    // One ending of every word, then a second one, and so on: at the limit,
    // words late in the alphabet have as many as early ones.
    let mut endings: Vec<_> = bases
        .iter()
        .map(|(word, flags)| flags.iter().filter_map(|flag| rules.suffixes.get(flag)).flatten().filter_map(|affix| affix.ending(word)))
        .collect();
    while !endings.is_empty() && out.words.len() < MAX_WORDS {
        endings.retain_mut(|endings| {
            let ending = endings.next();
            let more = ending.is_some();
            if let Some(ending) = ending.filter(|ending| !hidden.contains(ending)) {
                keep(ending, false, &mut out.words);
            }
            more
        });
    }
    let mut beginnings: Vec<_> = bases
        .iter()
        .map(|(word, flags)| {
            let prefixes = flags.iter().filter_map(|flag| Some((flag, rules.prefixes.get(flag)?)));
            let prefixes = prefixes.flat_map(|(flag, prefixes)| prefixes.iter().map(move |prefix| (flag, prefix)));
            prefixes.filter(|(_, prefix)| !prefix.add.ends_with('\'')).flat_map(move |(flag, prefix)| {
                let both = flags.iter().filter(|other| rules.cross.contains(flag) && rules.cross.contains(other));
                let endings = both.filter_map(|flag| rules.suffixes.get(flag)).flatten().filter_map(|affix| affix.ending(word));
                std::iter::once(word.clone()).chain(endings).filter_map(|word| prefix.beginning(&word))
            })
        })
        .collect();
    while !beginnings.is_empty() && out.words.len() < MAX_WORDS {
        beginnings.retain_mut(|beginnings| {
            let whole = beginnings.next();
            let more = whole.is_some();
            if let Some(whole) = whole.filter(|whole| !hidden.contains(whole)) {
                keep(whole, false, &mut out.words);
            }
            more
        });
    }

    // "l'" is no part of a word: it goes before many.
    let joining: HashSet<String> = rules
        .prefixes
        .values()
        .flatten()
        .filter(|prefix| prefix.add.ends_with('\'') && prefix.strip.is_empty())
        .map(|prefix| prefix.add.to_lowercase())
        .collect();
    out.joining = joining.into_iter().collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(aff: &str, dic: &str) -> Vec<String> {
        let mut words: Vec<String> = expand(&Rules::parse(aff), dic).words.into_iter().map(|(word, _)| word).collect();
        words.sort();
        words
    }

    #[test]
    fn endings_and_beginnings_make_words() {
        let aff = "SET UTF-8\nSFX A Y 2\nSFX A are o [^i]are\nSFX A iare io iare\nPFX R Y 1\nPFX R 0 ri .\nPFX N N 1\nPFX N 0 non .\nPFX L Y 2\nPFX L 0 l' [aeiou]\nPFX L a l'A a\n";
        let made = words(aff, "4\nparlare/AR\nmangiare/A\nora/LN\nUNESCO\n");
        assert_eq!(made, ["mangiare", "mangio", "nonora", "ora", "parlare", "parlo", "riparlare", "riparlo"]);
        assert_eq!(expand(&Rules::parse(aff), "1\nora/L\n").joining, ["l'"]);
    }

    #[test]
    fn words_not_to_suggest_are_left_out() {
        let aff = "NOSUGGEST !\nFORBIDDENWORD *\nNEEDAFFIX ~\nSFX A Y 1\nSFX A 0 s .\n";
        assert_eq!(words(aff, "4\nslur/!A\nwrongs/*\nwrong/A\nstem/~A\n"), ["stems", "wrong"]);
    }

    #[test]
    fn every_way_to_write_flags_works() {
        for (aff, flags) in [
            ("FLAG long\nSFX Aa Y 1\nSFX Aa 0 s .\n", "ZzAa"),
            ("FLAG num\nSFX 1201 Y 1\nSFX 1201 0 s .\n", "7,1201"),
            ("FLAG UTF-8\nSFX Ý Y 1\nSFX Ý 0 s/ab .\n", "Ý"),
            ("AF 2\nAF X # 1\nAF XA # 2\nSFX A Y 1\nSFX A 0 s .\n", "2"),
        ] {
            assert_eq!(words(aff, &format!("1\ncat/{flags}\tpo:noun\n")), ["cat", "cats"], "{aff}");
        }
    }

    #[test]
    fn older_encodings_are_read() {
        assert_eq!(decode(b"\xb3\xf3d\xbc", "ISO8859-2").unwrap(), "łódź");
        assert_eq!(decode(b"sch\xf6n", "ISO8859-1").unwrap(), "schön");
        assert_eq!(decode(b"c\xbdur", "iso-8859-15").unwrap(), "cœur");
        assert!(decode(b"", "TIS620").is_none());
    }

    #[test]
    fn nonsense_does_not_crash() {
        words("AF\nAF x\nSFX\nSFX A\nSFX A Y\nSFX A [ [\nSFX A 0 é [^\nPFX A 0 ' .\nFLAG long\n", "\n/A\n///\n'\nx/A\né/\n");
        words("", "");
    }
}
