//! From "which letters could be where" to words.
//!
//! The network gives, for each step from left to right, how likely each
//! letter is, or none (a "blank" between two). A word's likelihood is the sum
//! over every way to spread its letters over the steps ("connectionist
//! temporal classification"). Words are compared letter by letter, and those
//! that start alike share that work, so a whole dictionary can be compared.

use std::ops::Range;

use super::dictionary::{Candidate, Candidates, Dictionary, USE};
use super::marks;
use super::network::Grid;
use super::symbols::{
    ACCENTED, ACCENTS, APOSTROPHE, BLANK, CLASSES, HYPHEN, LETTERS, SPACE, SPACE_CLASS, SYMBOLS, Symbol, mark, plain, symbol,
    symbol_of_class,
};

/// An accent or apostrophe left out is this much less likely than one written.
const LEFT_OUT: f32 = 0.01;
/// How much less likely a word is written with a capital or all in capitals
/// than as the dictionary has it.
const CAPITALS: f32 = 0.03;
/// The start of a word is given up when it is this unlikely...
const HOPELESS: f32 = 1e-13;
/// ...or if no word that starts like it can have a score less than this below
/// the best one's.
const OUTDONE: f32 = 16.0;
/// No word is looked for whose score is this much less than that of the letters
/// that were written, taken for an unknown word.
const BELOW_LETTERS: f32 = 6.0;
/// A letter that is nowhere this likely isn't there, and a word can be this
/// much likelier than the likeliest way to spread its letters over the steps.
const SEEN: f32 = 1e-4;
const WAYS: f32 = 20.0;
/// More letters than this can explain any ink as well as letters do.
const MOST_LETTERS: usize = 24;
/// Most words' score is less than this below that of the likeliest letters,
/// if those were a word that is used all the time.
const NEAR: f32 = 12.0;
/// What is this small next to the likeliest step for a letter isn't counted.
const NEGLIGIBLE: f32 = 1e-8;
/// How many ways to end the likeliest word are offered besides the best.
const OTHER_MARKS: usize = 3;

/// A space this much less likely than anything else there isn't tried.
const HARDLY: f32 = 0.002;
/// A dash at least this likely, next to the likeliest, may join two words.
const DASH: f32 = 0.3;

/// How likely the start of a word is to be written up to each step.
struct Start {
    symbol: Symbol,
    ends: Ends,
    /// The most likely it is at any step.
    peak: f32,
}

/// For each step from `first` on, how likely it is that some letters end
/// there, in the last one or in a blank after it. It is next to nothing at the
/// steps before and after these.
struct Ends {
    first: usize,
    letter: Vec<f32>,
    blank: Vec<f32>,
}

impl Ends {
    /// Both together, at `step`.
    fn at(&self, step: usize) -> f32 {
        step.checked_sub(self.first).and_then(|i| Some(self.letter.get(i)? + self.blank.get(i)?)).unwrap_or(0.0)
    }
}

impl Start {
    /// How likely it is the whole word up to the last of `steps`, with the
    /// likeliest of `endings`, if any.
    fn end(&self, steps: usize, endings: &[Ending]) -> (f32, &'static str) {
        let alone = self.ends.at(steps - 1);
        let ended = endings.iter().map(|ending| (self.end_with(ending), ending.text));
        ended.fold((alone, ""), |best, other| if other.0 > best.0 { other } else { best })
    }

    fn end_with(&self, ending: &Ending) -> f32 {
        let here = self.ends.letter.iter().zip(&self.ends.blank).map(|(letter, blank)| letter + blank);
        here.zip(ending.after.iter().skip(self.ends.first)).map(|(here, after)| here * after).sum()
    }
}

/// How likely the steps from each one on are to be at most some letters,
/// whichever they are: the most that any end of a word can be.
struct Rest(Vec<Vec<f32>>);

impl Rest {
    /// Of up to `most` letters.
    fn new(likely: &[[f32; SYMBOLS]], most: usize) -> Rest {
        let steps = likely.len();
        // Only those that are anywhere to be seen.
        let letters: Vec<usize> = (BLANK + 1..SPACE).filter(|letter| likely.iter().any(|step| step[*letter] > SEEN)).collect();
        let mut rest: Vec<Vec<f32>> = Vec::with_capacity(most + 1);
        for _ in 0..=most {
            let fewer = rest.last();
            let mut here = vec![1.0; steps + 1];
            // Each letter from this step on, and then the fewer others.
            let mut from = vec![0.0f32; letters.len()];
            for (step, likely) in likely.iter().enumerate().rev() {
                let after = fewer.map_or(0.0, |fewer| fewer[step + 1]);
                from.iter_mut().zip(&letters).for_each(|(from, letter)| *from = likely[*letter] * from.max(after));
                let best = from.iter().copied().fold(likely[BLANK] * here[step + 1], f32::max);
                // Much smaller numbers would be slow to count with.
                here[step] = if best < HOPELESS { 0.0 } else { best };
                from.iter_mut().filter(|from| **from < HOPELESS).for_each(|from| *from = 0.0);
            }
            rest.push(here);
        }
        Rest(rest)
    }

    /// How likely a word is at most that has these letters up to here, and
    /// up to `more` after them.
    fn after(&self, ends: &Ends, more: usize) -> f32 {
        let Some(rest) = self.0.get(more.min(self.0.len() - 1)).and_then(|rest| rest.get(ends.first + 1..)) else { return 0.0 };
        let ends = ends.letter.iter().zip(&ends.blank).map(|(letter, blank)| letter + blank);
        ends.zip(rest).map(|(end, rest)| end * rest).fold(0.0, f32::max)
    }
}

/// Punctuation that may stand after a word.
struct Ending {
    text: &'static str,
    /// How likely it is all there is after each step.
    after: Vec<f32>,
}

/// A word, its score, and what stands before and after it.
struct Match<'a> {
    score: f32,
    before: &'a str,
    word: &'a str,
    after: &'static str,
}

/// The words found so far.
struct Found<'a> {
    words: Vec<Match<'a>>,
    best: f32,
    /// No word with a lower score than this is of use.
    least: f32,
    /// How much more may be compared.
    work: usize,
}

impl Found<'_> {
    /// Words with a lower score than this need not be looked at, not as a
    /// logarithm.
    fn hopeless(&self) -> f32 {
        (self.best - OUTDONE).max(self.least).exp()
    }
}

/// Where one word may end and the next begin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// The step after the last one of the word before.
    pub end: usize,
    /// The first step of the next word.
    pub start: usize,
    /// How likely it is that there is a space, as a logarithm.
    pub space: f32,
    /// The same for that there isn't.
    pub no_space: f32,
    /// It is next to a dash, so a word may end there without a space.
    pub dash: bool,
}

/// Whether there is no letter, but nothing or a space.
fn is_empty(likely: &[f32; SYMBOLS]) -> bool {
    likely[1..SPACE].iter().all(|letter| *letter < likely[BLANK].max(likely[SPACE]))
}

/// What the network saw in some strokes.
pub struct Reading {
    /// For each step, how likely each class is, next to the likeliest one.
    pub(super) classes: Vec<[f32; CLASSES]>,
    /// The same for symbols.
    likely: Vec<[f32; SYMBOLS]>,
    /// The punctuation there may be at the end.
    endings: Vec<Ending>,
    rest: Rest,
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
                likely.map(|p| if p < HOPELESS { 0.0 } else { p })
            })
            .collect();
        Reading { classes, likely, endings: Vec::new(), rest: Rest(Vec::new()) }.with_endings()
    }

    fn with_endings(self) -> Reading {
        let reading = self;
        let endings = marks::AFTER.iter().filter_map(|&(text, prior)| reading.ending(text, prior)).collect();
        let rest = Rest::new(&reading.likely, MOST_LETTERS);
        Reading { endings, rest, ..reading }
    }

    /// Every place where a word may end, from left to right.
    pub fn cuts(&self) -> Vec<Cut> {
        let is_dash = |likely: &[f32; SYMBOLS]| likely[HYPHEN] > DASH;
        let mut cuts: Vec<Cut> = self.runs(|likely| likely[SPACE] > HARDLY && !is_dash(likely)).filter_map(|run| self.cut(run)).collect();
        for dash in self.runs(is_dash) {
            // On both sides, unless there is nothing between it and a space.
            let empty = |from: usize, to: usize| self.likely.get(from..to).is_some_and(|steps| steps.iter().all(is_empty));
            for (at, before) in [(dash.start, true), (dash.end, false)] {
                let near = |cut: &Cut| if before { empty(cut.start, at) } else { empty(at, cut.end) };
                match cuts.iter_mut().find(|cut| near(cut)) {
                    Some(cut) => cut.dash = true,
                    None => cuts.push(Cut { end: at, start: at, space: f32::MIN, no_space: 0.0, dash: true }),
                }
            }
        }
        cuts.sort_by_key(|cut| cut.end);
        // Not before the first word or after the last one.
        cuts.retain(|cut| cut.end > 0 && cut.start < self.likely.len());
        cuts.dedup_by_key(|cut| cut.end);
        cuts
    }

    /// Every run of steps that `takes` is true for.
    fn runs(&self, takes: impl Fn(&[f32; SYMBOLS]) -> bool) -> impl Iterator<Item = Range<usize>> {
        let mut end = 0;
        std::iter::from_fn(move || {
            let start = end + self.likely.get(end..)?.iter().position(&takes)?;
            end = start + self.likely.get(start..)?.iter().take_while(|likely| takes(likely)).count();
            Some(start..end)
        })
    }

    /// The likeliest place for a space among these steps.
    fn cut(&self, steps: Range<usize>) -> Option<Cut> {
        let space = |step: &usize| self.likely[*step][SPACE];
        let at = steps.max_by(|a, b| space(a).total_cmp(&space(b)))?;
        let other = self.likely[at][..SPACE].iter().copied().fold(f32::MIN_POSITIVE, f32::max);
        Some(Cut { end: at, start: at + 1, space: space(&at).ln(), no_space: other.ln(), dash: false })
    }

    /// Only these steps: one word of the line, or several taken for one.
    pub fn part(&self, steps: Range<usize>) -> Option<Reading> {
        let mut classes = self.classes.get(steps.clone())?.to_vec();
        let mut likely = self.likely.get(steps)?.to_vec();
        // Around it, a space is as good as nothing.
        let before = likely.iter().take_while(|step| is_empty(step)).count();
        let after = likely.iter().rev().take_while(|step| is_empty(step)).count();
        let count = likely.len();
        for step in (0..before).chain((count - after).max(before)..count) {
            likely[step][BLANK] = likely[step][BLANK].max(likely[step][SPACE]);
            classes[step][BLANK] = classes[step][BLANK].max(classes[step][SPACE_CLASS]);
        }
        (count > 0).then(|| Reading { classes, likely, endings: Vec::new(), rest: Rest(Vec::new()) }.with_endings())
    }

    /// How many steps there are.
    pub fn len(&self) -> usize {
        self.likely.len()
    }

    /// How likely `text` ends it all, if it may at all: from the last step to
    /// the first, as nothing comes after it.
    fn ending(&self, text: &'static str, prior: f32) -> Option<Ending> {
        let mut before: Option<Ends> = None;
        let mut last = BLANK;
        let steps = self.likely.len();
        for c in text.chars().rev() {
            let symbol = mark(c)?;
            let chance = |back: usize| self.likely.get(steps.checked_sub(back + 1)?).map(|step| (step[symbol], step[BLANK]));
            before = Some(go_on(before.as_ref(), symbol == last, chance).0);
            last = symbol;
        }
        let Ends { first, letter, .. } = before?;
        let mut after = vec![0.0; steps];
        after.iter_mut().skip(first).zip(letter).for_each(|(after, letter)| *after = letter);
        // Where its first mark is; what comes before that is one step earlier.
        after.reverse();
        after.remove(0);
        after.iter_mut().for_each(|chance| *chance *= (prior + marks::ANY).exp());
        after.iter().any(|chance| *chance > HOPELESS).then_some(Ending { text, after })
    }

    /// The words that this is most likely to be, each with its score, for
    /// `choose`: enough of each dictionary to fill `limit` places. None that
    /// has less than `least` for sure need be there. `work` is how much may be
    /// compared, as letters times steps; what is left is there after.
    pub fn words(&self, dictionaries: &[Dictionary], mut least: f32, limit: usize, work: &mut usize) -> Vec<(String, f32)> {
        // `choose` adds the letters themselves, so no word far below them counts.
        least = least.max(self.unknown().map_or(f32::MIN, |(_, score)| score - BELOW_LETTERS));
        let mut all = Vec::new();
        for dictionary in dictionaries {
            let found = self.words_of(dictionary, least, limit, work);
            least = found.iter().map(|(_, score)| score - OUTDONE).fold(least, f32::max);
            all.extend(found);
        }
        all
    }

    fn words_of(&self, dictionary: &Dictionary, least: f32, limit: usize, work: &mut usize) -> Vec<(String, f32)> {
        let Dictionary { words, joining, joined } = dictionary;
        // The better the best word so far is, the fewer others are looked at:
        // first only at those that fit about as well as any letters do.
        let fits = self.written(&self.likeliest(|c| c != ' ')).unwrap_or(f32::MIN_POSITIVE).ln();
        let mut found = Found { words: Vec::new(), best: f32::MIN, least: least.max(fits - NEAR), work: *work };
        self.search(Vec::new(), 0.0, "", words, &mut found);
        let mut found = Found { words: Vec::new(), best: found.best, least, work: found.work };
        self.search(Vec::new(), 0.0, "", words, &mut found);
        for joining in joining {
            if let Some(starts) = self.starts(joining, found.hopeless().max(HOPELESS)) {
                self.search(starts, 0.0, joining, joined, &mut found);
            }
        }
        for (opening, prior) in marks::BEFORE {
            let prior = prior + marks::ANY;
            let start = mark(opening.chars().next().unwrap_or_default()).map(|symbol| self.next(None, symbol as Symbol));
            if let Some(start) = start.filter(|start| start.peak * prior.exp() > found.hopeless().max(HOPELESS)) {
                self.search(vec![start], prior, opening, words, &mut found);
            }
        }
        *work = found.work;
        let mut found = found.words;
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        found.truncate(2 * limit);
        let mut out: Vec<(String, f32)> = Vec::new();
        for (place, Match { score, before, word, after }) in found.into_iter().enumerate() {
            // "l'" gets a capital with the word, unlike a bracket.
            let (before, word) = if marks::bare(before).is_empty() { (before, word.to_string()) } else { ("", format!("{before}{word}")) };
            let (cased, word) = self.with_capitals(before, &word, after);
            if place == 0 {
                // It may be right but for its punctuation.
                let bare = format!("{before}{word}");
                let used = score - self.marked(&bare, after).unwrap_or(score);
                let others = std::iter::once("").chain(self.endings.iter().map(|ending| ending.text)).filter(|other| *other != after);
                let mut others: Vec<(String, f32)> =
                    others.filter_map(|other| Some((format!("{bare}{other}"), self.marked(&bare, other)? + used + cased))).collect();
                others.sort_by(|a, b| b.1.total_cmp(&a.1));
                others.truncate(OTHER_MARKS);
                out.extend(others);
            }
            out.push((format!("{before}{word}{after}"), score + cased));
        }
        out
    }

    /// How likely `text` was written with `after` at its end, as a logarithm.
    fn marked(&self, text: &str, after: &str) -> Option<f32> {
        let prior = marks::AFTER.iter().find(|(mark, _)| *mark == after).map_or(0.0, |(_, prior)| prior + marks::ANY);
        Some(self.written(&plain(&format!("{text}{after}")))?.ln() + prior)
    }

    /// Add how well each word fits, after `starts`, to `found`.
    /// `extra` is for `starts` itself.
    fn search<'a>(&self, mut starts: Vec<Start>, extra: f32, joining: &'a str, words: &Candidates<'a>, found: &mut Found<'a>) {
        let fixed = starts.len();
        let mut next = 0;
        while let (Some(&Candidate { word, used }), Some(&(end, alike))) = (words.words.get(next), words.places.get(next)) {
            if found.work == 0 {
                return;
            }
            let begin = next.checked_sub(1).map_or(0, |before| words.places[before].0);
            let symbols = &words.symbols[begin..end];
            next += 1;
            // `starts` has what was needed of the words before.
            let shared = alike.min(starts.len() - fixed);
            starts.truncate(fixed + shared);
            let hopeless = found.hopeless() / extra.exp();
            for (&symbol, alike) in symbols.iter().zip(&words.alike[begin..end]).skip(shared) {
                let start = self.next(starts.last(), symbol);
                found.work = found.work.saturating_sub(start.ends.letter.len());
                let peak = start.peak;
                let fits = |most: f32| most >= HOPELESS && most * alike.most >= hopeless;
                if !(fits(peak) && fits(WAYS * self.rest.after(&start.ends, alike.longest + marks::LONGEST))) {
                    next = alike.until;
                    break;
                }
                starts.push(start);
            }
            if let Some(whole) = starts.last().filter(|_| starts.len() == fixed + symbols.len()) {
                let (end, after) = whole.end(self.len(), &self.endings);
                if end >= HOPELESS && end * (USE * used).exp() >= hopeless {
                    let score = end.ln() + extra + USE * used;
                    found.best = found.best.max(score);
                    found.words.push(Match { score, before: joining, word, after });
                }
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
        let chance = |step: usize| self.likely.get(step).map(|likely| (likely[symbol as usize], likely[BLANK]));
        let (ends, peak) = go_on(before.map(|b| &b.ends), doubled, chance);
        Start { symbol, ends, peak }
    }

    /// How likely `text` was written just so, capitals and accents included.
    pub(super) fn written(&self, text: &str) -> Option<f32> {
        let mut before: Option<Ends> = None;
        let mut last = 0;
        for c in text.chars() {
            let class = LETTERS.chars().position(|l| l == c)? + 1;
            let chance = |step: usize| self.classes.get(step).map(|likely| (likely[class], likely[BLANK]));
            before = Some(go_on(before.as_ref(), class == last, chance).0);
            last = class;
        }
        Some(before?.at(self.len().checked_sub(1)?).max(f32::MIN_POSITIVE))
    }

    /// `word` with the capitals it was written with, between the marks `before`
    /// and `after`, and by how much that makes it less likely.
    fn with_capitals(&self, before: &str, word: &str, after: &str) -> (f32, String) {
        let mut chars = word.chars();
        let capitalized: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
        let chance = |text: &str| self.written(&plain(&format!("{before}{text}{after}"))).unwrap_or(f32::MIN_POSITIVE);
        let mut best = (chance(word), word.to_string());
        for other in [capitalized, word.to_uppercase()] {
            let chance = chance(&other) * CAPITALS;
            if other != word && chance > best.0 {
                best = (chance, other);
            }
        }
        (if best.1 == word { 0.0 } else { CAPITALS.ln() }, best.1)
    }
}

/// How likely one letter more is written up to each step, and the most it is
/// at any. `before` is the same without that letter. `chance` is each step's
/// for the letter and for a blank, up to the last one. A `doubled` letter
/// needs a blank in between.
fn go_on(before: Option<&Ends>, doubled: bool, chance: impl Fn(usize) -> Option<(f32, f32)>) -> (Ends, f32) {
    let room = before.map_or(0, |before| before.letter.len() + 8);
    let first = before.map_or(0, |before| before.first + 1);
    let mut ends = Ends { first, letter: Vec::with_capacity(room), blank: Vec::with_capacity(room) };
    let last = before.map_or(0, |before| before.first + before.letter.len());
    let (mut letter, mut blank, mut peak) = (0.0f32, 0.0f32, 0.0f32);
    // Before the first letter: blanks up to here.
    let mut nothing = 1.0f32;
    let mut step = ends.first;
    while let Some((is_letter, is_blank)) = chance(step) {
        let from = match before {
            None => nothing,
            Some(before) => {
                let i = step - 1 - before.first;
                let ended = |some: &[f32]| some.get(i).copied().unwrap_or(0.0);
                ended(&before.blank) + if doubled { 0.0 } else { ended(&before.letter) }
            }
        };
        nothing *= is_blank;
        blank = is_blank * (blank + letter);
        letter = is_letter * (letter + from);
        peak = peak.max(letter);
        // Numbers any smaller are slow to count with, and add nothing.
        let least = (peak * NEGLIGIBLE).max(1e-30);
        letter = if letter < least { 0.0 } else { letter };
        blank = if blank < least { 0.0 } else { blank };
        nothing = if nothing < 1e-30 { 0.0 } else { nothing };
        step += 1;
        if letter + blank > 0.0 || !ends.letter.is_empty() {
            ends.letter.push(letter);
            ends.blank.push(blank);
        } else {
            ends.first = step;
        }
        if letter + blank == 0.0 && step > last && (before.is_some() || nothing == 0.0) {
            break;
        }
    }
    (ends, peak)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A reading of `text` that is sure of each letter, but for `doubts`:
    /// (step, letter, how likely next to the sure one). Letters are at every
    /// other step.
    pub fn reading(text: &str, doubts: &[(usize, char, f32)]) -> Reading {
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

    pub fn words(reading: &Reading, words: &[(&str, f32)]) -> Vec<String> {
        // `used` is of a count, out of about e^20.
        let words = words.iter().map(|&(word, used)| Candidate { word, used: used - 20.0 });
        let found = reading.words(&[Dictionary::new(words, vec!["l'", "un'"])], f32::MIN, 5, &mut { usize::MAX });
        reading.choose(found, 5).into_iter().map(|(word, _)| word).collect()
    }

    #[test]
    fn a_line_is_cut_at_spaces_and_dashes() {
        let line = reading("so well-made", &[(4, ' ', 0.1)]);
        let cuts = line.cuts();
        // At the space, at what might be one, and on both sides of the dash.
        assert_eq!(
            cuts.iter().map(|cut| (cut.space > -1.0, cut.dash)).collect::<Vec<_>>(),
            [(true, false), (false, false), (false, true), (false, true)]
        );
        assert!(cuts[0].no_space < -5.0 && cuts[1].no_space > -0.1);
        let part = |from: usize, to: usize| line.part(cuts[from].start..cuts[to].end).unwrap().literal();
        assert_eq!((part(0, 2).as_str(), part(2, 3).as_str()), ("well", "-"));
        assert_eq!(line.part(0..cuts[0].end).unwrap().literal(), "so");
        assert!(line.part(5..5).is_none() && line.part(0..1000).is_none());
        // Spaces that may be next to a dash don't hide it.
        let line = reading("a - b", &[(2, ' ', 0.1)]);
        let cuts = line.cuts();
        assert_eq!(cuts.iter().map(|cut| (cut.space > -1.0, cut.dash)).collect::<Vec<_>>(), [(true, true); 2]);
        assert_eq!(line.part(cuts[0].start..cuts[1].end).unwrap().literal(), "-");
        assert!(reading(" a ", &[]).cuts().iter().all(|cut| cut.end > 0));
    }

    #[test]
    fn spaces_around_a_word_are_nothing() {
        let line = reading("  so ", &[]);
        let part = line.part(0..line.len()).unwrap();
        assert!(part.written("so").unwrap() > 0.9 && line.written("so").unwrap() < 1e-6);
        let score = |reading: &Reading| {
            let dictionary = Dictionary::new([Candidate { word: "so", used: -5.0 }].into_iter(), Vec::new());
            reading.words(&[dictionary], f32::MIN, 1, &mut { usize::MAX }).first().map_or(f32::MIN, |(_, score)| *score)
        };
        let (part_score, alone) = (score(&part), score(&reading("so", &[])));
        assert!((part_score - alone).abs() < 2.0 && score(&line) < alone - 5.0, "{part_score} {alone}");
        assert_eq!(part.literal(), "so");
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
    fn no_word_is_missed_by_looking_at_fewer() {
        // All of up to four letters, rare and common, in order.
        let mut list = vec![String::new()];
        for _ in 0..4 {
            let longer: Vec<String> = list.iter().flat_map(|word| ["a", "b", "c"].map(|c| format!("{word}{c}"))).collect();
            list.extend(longer);
        }
        list.retain(|word| !word.is_empty());
        list.sort();
        list.dedup();
        let used = |i: usize| -((i * 7919 % 23) as f32);
        let dictionary = Dictionary::new(list.iter().enumerate().map(|(i, word)| Candidate { word, used: used(i) }), Vec::new());
        for (text, doubts) in [("abca", vec![(1, 'c', 0.5), (3, 'b', 0.2)]), ("cc", vec![(0, 'a', 0.9)]), ("bbb", vec![(2, 'a', 0.01)])] {
            let reading = reading(text, &doubts);
            let scores = list.iter().enumerate().map(|(i, word)| (reading.written(word).unwrap().ln() + USE * used(i), word));
            let best = scores.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            let found = reading.words(std::slice::from_ref(&dictionary), f32::MIN, 5, &mut { usize::MAX });
            let first = found.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            assert!(first.0 == *best.1 && (first.1 - best.0).abs() < 0.01, "{first:?} {best:?}");
        }
    }

    #[test]
    fn comparing_ends_when_the_work_is_done() {
        let list: Vec<String> = ('a'..='z').flat_map(|a| ('a'..='z').map(move |b| format!("{a}{b}"))).collect();
        let dictionary = [Dictionary::new(list.iter().map(|word| Candidate { word, used: -3.0 }), Vec::new())];
        let unclear = reading("zz", &[(0, 'a', 0.9), (1, 'a', 0.9)]);
        let read = |mut work: usize| (unclear.words(&dictionary, f32::MIN, 5, &mut work), work);
        let (all, left) = read(1000);
        assert!(all.iter().any(|(word, _)| word == "zz") && left > 0);
        // "az" is before "zz".
        let (some, left) = read((1000 - left) / 4);
        assert!(!some.iter().any(|(word, _)| word == "zz") && left == 0, "{some:?}");
    }

    #[test]
    fn a_few_letters_cannot_be_a_long_word() {
        let likely = &reading("house", &[]).likely;
        let rest = Rest::new(likely, 6);
        assert!(rest.0[5][0] > 0.99 && rest.0[6][0] > 0.99 && rest.0[4][0] < 1e-8);
        // From the "s" on, two letters are enough, and none after the last.
        assert!(rest.0[2][7] > 0.99 && rest.0[1][7] < 1e-8 && rest.0[0][10] > 0.99);
        // "ho" needs three more.
        let start = reading("house", &[]).starts("ho", 0.0).unwrap().pop().unwrap();
        assert!(rest.after(&start.ends, 3) > 0.99 && rest.after(&start.ends, 2) < 1e-8);
    }

    #[test]
    fn doubled_letters_are_two() {
        let list = [("palla", 5.0), ("pala", 5.0)];
        assert_eq!(words(&reading("palla", &[]), &list)[0], "palla");
        assert_eq!(words(&reading("pala", &[]), &list)[0], "pala");
        // One that takes long is still one.
        let long = |step: usize| (step < 4).then_some((1.0, 0.0));
        let (one, _) = go_on(None, false, long);
        assert!(go_on(Some(&one), false, long).1 > 0.9 && go_on(Some(&one), true, long).1 == 0.0);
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
    fn joined_words_are_found() {
        assert_eq!(words(&reading("l'acqua", &[]), &[("acqua", 9.0), ("lacca", 5.0)])[0], "l'acqua");
        assert_eq!(words(&reading("lacca", &[]), &[("acqua", 9.0), ("lacca", 5.0)])[0], "lacca");
    }
}
