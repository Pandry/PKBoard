//! The words of a language, prepared so that reading can go through all of
//! them: those that start alike come one after the other and share the work.

use super::symbols::{Symbol, symbol};

/// How much a word's use counts, next to what was written.
pub const USE: f32 = 0.6;
/// A word joined to another ("l'acqua") counts as this much rarer than alone.
const JOINED: f32 = 5.0;

/// A word to look for, and the logarithm of the share of all words it is.
#[derive(Clone, Copy)]
pub struct Candidate<'a> {
    pub word: &'a str,
    pub used: f32,
}

/// Words to look for, prepared: those that start alike share work.
pub struct Candidates<'a> {
    pub words: Vec<Candidate<'a>>,
    /// The symbols of all of them, one after the other.
    pub symbols: Vec<Symbol>,
    /// For each word, where its symbols end, and with how many it starts like
    /// the one before.
    pub places: Vec<(usize, usize)>,
    /// For each symbol, what is known of all words that start like that one up
    /// to there. Only right where the word before starts otherwise.
    pub alike: Vec<Alike>,
}

/// Words next to each other that start alike.
#[derive(Clone, Copy, Default)]
pub struct Alike {
    /// The first word after them.
    pub until: usize,
    /// The most that the use of any adds to its score, not as a logarithm.
    pub most: f32,
    /// How many letters more the longest has.
    pub longest: usize,
}

impl<'a> Candidates<'a> {
    /// Without those that have letters of another alphabet.
    fn new(words: impl Iterator<Item = Candidate<'a>>) -> Candidates<'a> {
        let mut out = Candidates { words: Vec::new(), symbols: Vec::new(), places: Vec::new(), alike: Vec::new() };
        let mut last = 0..0;
        for candidate in words {
            let start = out.symbols.len();
            out.symbols.extend(candidate.word.chars().map_while(symbol));
            let new = start..out.symbols.len();
            if new.is_empty() || new.len() < candidate.word.chars().count() {
                out.symbols.truncate(start);
                continue;
            }
            let shared = out.symbols[last].iter().zip(&out.symbols[new.clone()]).take_while(|(a, b)| a == b).count();
            out.places.push((new.end, shared));
            out.words.push(candidate);
            last = new;
        }
        out.alike = out.find_alike();
        out
    }

    fn find_alike(&self) -> Vec<Alike> {
        let mut alike = vec![Alike::default(); self.symbols.len()];
        // From the last word to the first: for each length of a start, the
        // words that share it with the one after this.
        let mut open: Vec<Alike> = Vec::new();
        for (i, candidate) in self.words.iter().enumerate().rev() {
            let (end, _) = self.places[i];
            let begin = i.checked_sub(1).map_or(0, |before| self.places[before].0);
            let most = (USE * candidate.used).exp();
            let shared = self.places.get(i + 1).map_or(0, |(_, shared)| *shared);
            open.truncate(shared);
            for (at, alike) in open.iter_mut().enumerate() {
                (alike.most, alike.longest) = (alike.most.max(most), alike.longest.max(end - begin - at - 1));
            }
            let new = open.len()..end - begin;
            open.extend(new.map(|at| Alike { until: i + 1, most, longest: end - begin - at - 1 }));
            alike[begin..end].copy_from_slice(&open);
        }
        alike
    }
}

/// The words of a language to look for, ready to be compared.
pub struct Dictionary<'a> {
    pub words: Candidates<'a>,
    /// What a word may follow without a space, such as "l'", and those words.
    pub joining: Vec<&'a str>,
    pub joined: Candidates<'a>,
}

impl<'a> Dictionary<'a> {
    /// Quickest if words that start alike come one after the other.
    pub fn new(words: impl Iterator<Item = Candidate<'a>>, joining: Vec<&'a str>) -> Dictionary<'a> {
        let words = Candidates::new(words);
        let vowel = |c: char| "aeiouhAEIOUH".contains(c) || !c.is_ascii();
        let joined = words.words.iter().filter(|c| !joining.is_empty() && c.word.starts_with(vowel));
        let joined = Candidates::new(joined.map(|c| Candidate { used: c.used - JOINED, ..*c }));
        Dictionary { words, joining, joined }
    }
}
