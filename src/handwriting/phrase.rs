//! Several words written in a row, read together.
//!
//! A wide gap ends a word, and a narrow one doesn't. For those in between,
//! every way to cut there is read, and the one wins whose words explain the
//! ink best, come up most, and follow each other best.

use std::collections::HashSet;
use std::ops::Range;

use super::gaps::{self, Piece};
use super::marks;
use super::threads::in_parallel;
use super::{Reader, Reading, Stroke};

/// Gaps wider than this are always between two words.
const BETWEEN: f32 = 1.7;
/// How fast a space gets likelier with the width of a gap, both as logarithms.
const SURER: f32 = 7.0;
/// A word is made of at most this many pieces...
const PIECES: usize = 12;
/// ...or fewer, if there would be more than this many to read: the words
/// would come too late.
const SPANS: usize = 90;
/// So many ways to read the words so far are kept to go on from.
const WAYS: usize = 6;
/// A dash with narrower gaps than this on both sides joins its words.
const HYPHEN: f32 = 1.0;
/// The network sees everything at one size, so it can't tell a full stop from
/// a letter "o". If all there is is smaller than this, in pixels, it is one.
const DOT: f32 = 10.0;
/// A single stroke smaller than this may be a comma, in heights of a small
/// letter, or in pixels if nothing was written yet to compare it with.
const SMALL: f32 = 1.3;
const SMALL_PIXELS: f32 = 80.0;

/// The dictionaries to read with.
pub trait Words: Sync {
    /// What a word could be, best first, with scores as in `Reading::choose`.
    /// `first`: it is the first one.
    fn find(&self, reading: &Reading, first: bool) -> Vec<(String, f32)>;

    /// How much to add to the score of each of `words` after `written`: the one
    /// or two words before it, the last one nearest. One is the first of all.
    fn after(&self, written: &[&str], words: &[(String, f32)]) -> Vec<f32>;
}

/// What was written.
#[derive(Debug, PartialEq)]
pub struct Phrase {
    pub words: Vec<String>,
    /// The likeliest mistake first.
    pub others: Vec<Other>,
}

/// What else some words could be.
#[derive(Clone, Debug, PartialEq)]
pub struct Other {
    /// Which words.
    pub at: Range<usize>,
    /// One or more words, with a space between.
    pub text: String,
}

/// Some pieces read as one word.
struct Span {
    from: usize,
    to: usize,
    /// What it could be, best first.
    found: Vec<(String, f32)>,
    /// What it is letter by letter.
    literal: String,
}

/// A span, and which of the words found for it.
type Chosen = (usize, usize);

/// One way to read the pieces up to some place: which spans, and which of the
/// words found for each.
#[derive(Clone, Default)]
struct Way {
    score: f32,
    words: Vec<Chosen>,
}

/// What to read.
#[derive(Clone, Copy)]
pub struct Line<'a> {
    pub strokes: &'a [Stroke],
    /// How high small letters were in the last words, if there were any.
    pub letter: Option<f32>,
}

impl<'a> Line<'a> {
    /// The first words.
    #[cfg(test)]
    pub fn alone(strokes: &'a [Stroke]) -> Line<'a> {
        Line { strokes, letter: None }
    }
}

/// `None` if there is nothing to read. `limit` is for `others`.
pub fn read(reader: &Reader, line: Line, words: &impl Words, limit: usize) -> Option<Phrase> {
    let Line { strokes, letter } = line;
    let (width, height) = size(strokes)?;
    if width.max(height) < DOT {
        return Some(Phrase { words: vec![".".into()], others: vec![Other { at: 0..1, text: ",".into() }] });
    }
    let pieces = gaps::pieces(strokes);
    let spans = spans(&pieces);
    let read = |&(from, to): &(usize, usize)| {
        let mut ink: Vec<usize> = pieces[from..to].iter().flat_map(|piece| &piece.strokes).copied().collect();
        ink.sort_unstable();
        let ink: Vec<Stroke> = ink.into_iter().map(|i| strokes[i].clone()).collect();
        let reading = reader.read(&ink)?;
        Some(Span { from, to, found: words.find(&reading, from == 0), literal: reading.literal() })
    };
    let spans: Vec<Span> = in_parallel(&spans, read).into_iter().flatten().collect();
    let best = best_way(&pieces, &spans, words)?;
    let phrase = phrase(&best, &pieces, &spans, words, limit);
    Some(if is_small(strokes, letter) { maybe_comma(phrase, width < height, limit) } else { phrase })
}

/// Whether it is a single stroke that may be a sign. `letter`: see `Line`.
pub fn is_small(strokes: &[Stroke], letter: Option<f32>) -> bool {
    let most = letter.map_or(SMALL_PIXELS, |letter| SMALL * letter);
    strokes.len() == 1 && size(strokes).is_some_and(|(width, height)| width.max(height) < most)
}

/// What a small stroke on its own could be, `phrase` going by its shape: a
/// comma rather than something tall and thin, and a sign in any case.
fn maybe_comma(phrase: Phrase, upright: bool, limit: usize) -> Phrase {
    let thin = |text: &str| text.chars().all(|c| "Iil1Jj/()'!".contains(c));
    let read = phrase.words.join(" ");
    let first = if upright && thin(&read) { "," } else { &read };
    let single = phrase.others.iter().filter(|other| other.at == (0..phrase.words.len())).map(|other| other.text.as_str());
    let mut others: Vec<&str> = Vec::new();
    for text in [",", ".", &read].into_iter().chain(single) {
        if text != first && !others.contains(&text) {
            others.push(text);
        }
    }
    others.truncate(limit);
    let others = others.into_iter().map(|text| Other { at: 0..1, text: text.into() }).collect();
    Phrase { words: vec![first.into()], others }
}

/// The width and height of it all.
fn size(strokes: &[Stroke]) -> Option<(f32, f32)> {
    let mut points = strokes.iter().flatten();
    let &(x, y) = points.next()?;
    let (left, right, top, bottom) =
        points.fold((x, x, y, y), |(left, right, top, bottom), &(x, y)| (left.min(x), right.max(x), top.min(y), bottom.max(y)));
    Some((right - left, bottom - top))
}

/// Every run of pieces that may be a word.
fn spans(pieces: &[Piece]) -> Vec<(usize, usize)> {
    let up_to = |most| spans_up_to(most, pieces);
    (4..=PIECES).rev().map(up_to).find(|spans| spans.len() <= SPANS).unwrap_or_else(|| up_to(3))
}

/// Those of at most `most` pieces.
fn spans_up_to(most: usize, pieces: &[Piece]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for from in 0..pieces.len() {
        let more = pieces[from + 1..].iter().take(most - 1).take_while(|piece| piece.gap < BETWEEN).count();
        spans.extend((from + 1..=from + 1 + more).map(|to| (from, to)));
    }
    spans
}

/// How likely it is that a word starts where `span` does, from the gap there.
fn space(pieces: &[Piece], span: &Span) -> f32 {
    if span.from == 0 { 0.0 } else { SURER * pieces[span.from].gap.min(BETWEEN).ln() }
}

fn best_way(pieces: &[Piece], spans: &[Span], words: &impl Words) -> Option<Way> {
    let mut ways: Vec<Vec<Way>> = vec![Vec::new(); pieces.len() + 1];
    ways[0].push(Way::default());
    for to in 1..=pieces.len() {
        let mut here: Vec<Way> = Vec::new();
        for (s, span) in spans.iter().enumerate().filter(|(_, span)| span.to == to) {
            let space = space(pieces, span);
            for way in &ways[span.from] {
                let after = match way.words.last() {
                    Some(_) => words.after(&last_two(&way.words, spans), &span.found),
                    None => vec![0.0; span.found.len()],
                };
                for (w, ((_, score), after)) in span.found.iter().zip(after).enumerate() {
                    let mut words = way.words.clone();
                    words.push((s, w));
                    here.push(Way { score: way.score + space + score + after, words });
                }
            }
        }
        here.sort_by(|a, b| b.score.total_cmp(&a.score));
        here.truncate(WAYS);
        ways[to] = here;
    }
    ways.pop()?.into_iter().next().filter(|way| !way.words.is_empty())
}

/// How well these words explain the ink and follow each other.
fn score(way: &[Chosen], pieces: &[Piece], spans: &[Span], words: &impl Words) -> f32 {
    let alone: f32 = way.iter().map(|&(s, word)| space(pieces, &spans[s]) + spans[s].found[word].1).sum();
    let after =
        way.iter().enumerate().skip(1).map(|(place, &(span, word))| {
            words.after(&last_two(&way[..place], spans), &spans[span].found[word..=word]).iter().sum::<f32>()
        });
    alone + after.sum::<f32>()
}

/// The last words of `way`, at most two.
fn last_two<'a>(way: &[Chosen], spans: &'a [Span]) -> Vec<&'a str> {
    way[way.len().saturating_sub(2)..].iter().map(|&(span, word)| spans[span].found[word].0.as_str()).collect()
}

/// Everything that one correction could make of `way`: another word in the
/// place of one, one in the place of several, or two in the place of one.
/// Each is the place, and what it has instead.
fn corrections(way: &[Chosen], spans: &[Span]) -> Vec<(Range<usize>, Vec<Chosen>)> {
    let mut all = Vec::new();
    for (from, &(first, chosen)) in way.iter().enumerate() {
        all.extend((0..spans[first].found.len()).filter(|word| *word != chosen).map(|word| (from..from + 1, vec![(first, word)])));
        let starting = || spans.iter().enumerate().filter(|(_, span)| span.from == spans[first].from && !span.found.is_empty());
        for (to, &(last, _)) in way.iter().enumerate().skip(from + 1) {
            let one = starting().filter(|(_, span)| span.to == spans[last].to);
            all.extend(one.map(|(s, _)| (from..to + 1, vec![(s, 0)])));
        }
        for (a, before) in starting().filter(|(_, span)| span.to < spans[first].to) {
            let rest = spans.iter().enumerate().filter(|(_, span)| span.from == before.to && span.to == spans[first].to);
            all.extend(rest.filter(|(_, span)| !span.found.is_empty()).map(|(b, _)| (from..from + 1, vec![(a, 0), (b, 0)])));
        }
    }
    all
}

/// The words of `way`, and what else they could be.
fn phrase(way: &Way, pieces: &[Piece], spans: &[Span], words: &impl Words, limit: usize) -> Phrase {
    let text = |some: &[Chosen]| some.iter().map(|&(span, word)| spans[span].found[word].0.as_str()).collect::<Vec<_>>().join(" ");
    let mut others: Vec<(f32, Other)> = corrections(&way.words, spans)
        .into_iter()
        .map(|(at, instead)| {
            let corrected = [&way.words[..at.start], &instead, &way.words[at.end..]].concat();
            (score(&corrected, pieces, spans, words), Other { at, text: text(&instead) })
        })
        .collect();
    others.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Each once: the strip shows no places.
    let mut seen = HashSet::new();
    let mut others: Vec<Other> = others.into_iter().map(|(_, other)| other).filter(|other| seen.insert(other.text.clone())).collect();
    // A single word can always be had as it was written.
    if let [(span, _)] = way.words[..]
        && let Some(at) = others.iter().position(|other| other.text == spans[span].literal)
        && at >= limit
    {
        others.swap(at, limit.saturating_sub(1));
    }
    others.truncate(limit);
    let words: Vec<String> = way.words.iter().map(|word| text(&[*word])).collect();
    let gap = |piece: usize| pieces.get(piece).map_or(f32::MAX, |piece| piece.gap);
    let hyphen = |&(span, _): &Chosen| {
        let span = &spans[span];
        span.from > 0 && gap(span.from) < HYPHEN && gap(span.to) < HYPHEN
    };
    let hyphens: Vec<bool> = way.words.iter().zip(&words).map(|(chosen, word)| word == "-" && hyphen(chosen)).collect();
    together(words, others, &hyphens)
}

/// Punctuation that was read on its own goes to its word, and so does what
/// else that could be.
fn together(words: Vec<String>, others: Vec<Other>, hyphens: &[bool]) -> Phrase {
    // Whether there is a space before each.
    let hyphen = |place: usize| hyphens.get(place).copied().unwrap_or(false);
    let apart = |place: usize| !(place == 0 || hyphen(place) || hyphen(place - 1) || touch(&words[place - 1], &words[place]));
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
            let space = if before.is_empty() || touch(&before, &text) || hyphen(at.start - 1) || hyphen(at.start) { "" } else { " " };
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
mod tests {
    use super::*;
    use crate::handwriting::tests::samples;

    /// Knows some words, and which follow one word or two.
    struct Known<'a>(&'a [&'a str], &'a [(&'a str, &'a str)]);

    impl Words for Known<'_> {
        fn find(&self, reading: &Reading, _: bool) -> Vec<(String, f32)> {
            let words = self.0.iter().map(|word| crate::handwriting::Candidate { word, used: -8.0 });
            reading.choose(reading.words(words, &[], 5), 5)
        }

        fn after(&self, written: &[&str], words: &[(String, f32)]) -> Vec<f32> {
            let previous = [written[written.len() - 1], &written.join(" ")];
            words
                .iter()
                .map(|(word, _)| if previous.iter().any(|previous| self.1.contains(&(previous, word))) { 5.0 } else { 0.0 })
                .collect()
        }
    }

    /// Words of tests/ink.txt side by side, with gaps in small letters.
    fn written(words: &[&str], gap: f32) -> Vec<Stroke> {
        let ink = samples(include_str!("../../tests/ink.txt"));
        let mut line: Vec<Stroke> = Vec::new();
        for word in words {
            let (_, strokes) = ink.iter().find(|(name, _)| name == word).unwrap();
            let letter = gaps::Line::of(strokes).letter;
            let edge = |strokes: &[Stroke], start: f32, most: fn(f32, f32) -> f32| strokes.iter().flatten().map(|p| p.0).fold(start, most);
            let right = if line.is_empty() { 0.0 } else { edge(&line, f32::MIN, f32::max) + gap * 40.0 };
            let left = edge(strokes, f32::MAX, f32::min) / letter * 40.0;
            line.extend(
                strokes.iter().map(|s| s.iter().map(|p| (p.0 / letter * 40.0 - left + right, p.1 / letter * 40.0)).collect::<Stroke>()),
            );
        }
        line
    }

    #[test]
    fn spaces_are_read() {
        let reader = Reader::new().unwrap();
        let known = Known(&["hello", "world", "the", "casa", "minimum"], &[]);
        for (words, gap) in [(&["hello", "world"][..], 2.0), (&["the", "minimum", "casa", "world"], 2.0), (&["casa"], 0.0)] {
            assert_eq!(read(&reader, Line::alone(&written(words, gap)), &known, 3).unwrap().words, words);
        }
        let ink = written(&["casa", "1984", "the"], 1.6);
        assert_eq!(read(&reader, Line::alone(&ink), &known, 3).unwrap().words, ["casa", "1984", "the"]);
        assert_eq!(read(&reader, Line::alone(&[]), &known, 3), None);
        assert_eq!(read(&reader, Line::alone(&[vec![]]), &known, 3), None);
    }

    #[test]
    fn the_dictionary_settles_doubtful_gaps() {
        let reader = Reader::new().unwrap();
        let ink = written(&["the", "casa"], 1.0);
        let apart = Known(&["the", "casa"], &[]);
        assert_eq!(read(&reader, Line::alone(&ink), &apart, 3).unwrap().words, ["the", "casa"]);
        let together = Known(&["the", "casa", "thecasa"], &[]);
        assert_eq!(read(&reader, Line::alone(&ink), &together, 3).unwrap().words, ["thecasa"]);
    }

    #[test]
    fn a_dot_on_its_own_is_a_full_stop() {
        let reader = Reader::new().unwrap();
        for dot in [vec![(50.0, 90.0)], vec![(50.0, 90.0), (53.0, 92.0)]] {
            assert_eq!(read(&reader, Line::alone(&[dot]), &Known(&["a", "i"], &[]), 3).unwrap().words, ["."]);
        }
    }

    #[test]
    fn a_small_stroke_on_its_own_may_be_a_comma() {
        let reader = Reader::new().unwrap();
        let known = Known(&["a", "i", "l", "I"], &[]);
        // As the network sees it, an "l" and this are the same.
        let stroke = |high: f32| vec![vec![(50.0 + high / 8.0, 90.0), (50.0 + high / 8.0, 90.0 + high / 2.0), (50.0, 90.0 + high)]];
        let read = |high, letter| super::read(&reader, Line { strokes: &stroke(high), letter }, &known, 5).unwrap();
        for (high, letter) in [(40.0, None), (90.0, Some(80.0))] {
            let found = read(high, letter);
            assert_eq!(found.words, [","]);
            assert!(found.others.contains(&other(0..1, ".")), "{found:?}");
        }
        for (high, letter) in [(140.0, None), (90.0, Some(40.0))] {
            assert_ne!(read(high, letter).words, [","]);
        }
        // A small letter stays, but a sign can be had.
        let found = maybe_comma(Phrase { words: vec!["e".into()], others: vec![other(0..1, "è"), other(0..1, "c")] }, true, 4);
        assert_eq!(found, Phrase { words: vec!["e".into()], others: [",", ".", "è", "c"].map(|text| other(0..1, text)).into() });
        // A dash isn't upright.
        assert_eq!(maybe_comma(Phrase { words: vec!["I".into()], others: vec![] }, false, 4).words, ["I"]);
    }

    #[test]
    fn punctuation_goes_to_its_word() {
        let join = |words: &str, others: &[Other], hyphens: &[bool]| {
            let phrase = together(words.split(' ').map(str::to_string).collect(), others.to_vec(), hyphens);
            (phrase.words.join(" "), phrase.others)
        };
        // A pick replaces the word with what is around it.
        let others = [other(0..1, "Hallo"), other(2..3, "word"), other(1..2, "."), other(1..3, "now")];
        let (words, others) = join("hello , world", &others, &[]);
        assert_eq!(words, "hello, world");
        assert_eq!(others, [other(0..1, "Hallo,"), other(1..2, "word"), other(0..1, "hello."), other(0..2, "hello now")]);
        assert_eq!(join("so ( well ) ?", &[], &[]).0, "so (well)?");
        assert_eq!(join("well - known", &[], &[false, true, false]).0, "well-known");
        assert_eq!(join("well - known", &[], &[]).0, "well - known");
        assert_eq!(join(". so", &[], &[]).0, ". so");
    }

    fn other(at: Range<usize>, text: &str) -> Other {
        Other { at, text: text.into() }
    }

    fn piece(gap: f32) -> Piece {
        Piece { strokes: vec![0], gap }
    }

    fn span(from: usize, to: usize, found: &[(&str, f32)]) -> Span {
        Span { from, to, found: found.iter().map(|(word, score)| (word.to_string(), *score)).collect(), literal: "?".into() }
    }

    #[test]
    fn words_that_follow_each_other_win() {
        let pieces = [piece(0.0), piece(2.0)];
        let spans = [span(0, 1, &[("cat", -1.0), ("eat", -2.0)]), span(1, 2, &[("tins", -1.0), ("this", -2.0)])];
        let plain = Known(&[], &[]);
        let way = best_way(&pieces, &spans, &plain).unwrap();
        let found = phrase(&way, &pieces, &spans, &plain, 3);
        assert_eq!(found, Phrase { words: vec!["cat".into(), "tins".into()], others: vec![other(0..1, "eat"), other(1..2, "this")] });
        let known = Known(&[], &[("eat", "this")]);
        let way = best_way(&pieces, &spans, &known).unwrap();
        assert_eq!(phrase(&way, &pieces, &spans, &known, 1).words, ["eat", "this"]);
        // A third one looks at both words before it.
        let pieces = [piece(0.0), piece(2.0), piece(2.0)];
        let spans: Vec<Span> = spans.into_iter().chain([span(2, 3, &[("tame", -1.0), ("time", -2.0)])]).collect();
        let known = Known(&[], &[("cat tins", "time")]);
        let way = best_way(&pieces, &spans, &known).unwrap();
        assert_eq!(phrase(&way, &pieces, &spans, &known, 1).words, ["cat", "tins", "time"]);
    }

    #[test]
    fn a_single_word_can_be_had_as_written() {
        let found: Vec<(&str, f32)> = [("a", -1.0), ("b", -2.0), ("c", -3.0), ("?", -9.0)].into();
        let spans = [span(0, 1, &found)];
        let plain = Known(&[], &[]);
        let way = best_way(&[piece(0.0)], &spans, &plain).unwrap();
        assert_eq!(phrase(&way, &[piece(0.0)], &spans, &plain, 2).others, [other(0..1, "b"), other(0..1, "?")]);
    }

    #[test]
    fn a_wrong_space_can_be_corrected() {
        let pieces = [piece(0.0), piece(1.2), piece(1.0)];
        let parts = [span(0, 1, &[("an", -1.0)]), span(1, 2, &[("of", -1.0)]), span(2, 3, &[("fice", -1.0)])];
        let joined = [span(1, 3, &[("office", -4.0), ("orifice", -5.0)]), span(0, 3, &[("anoffice", -9.0)])];
        let spans: Vec<Span> = parts.into_iter().chain(joined).collect();
        let plain = Known(&[], &[]);
        let way = Way { score: 0.0, words: vec![(0, 0), (1, 0), (2, 0)] };
        assert_eq!(phrase(&way, &pieces, &spans, &plain, 5).others, [other(1..3, "office"), other(0..3, "anoffice")]);
        let way = Way { score: 0.0, words: vec![(0, 0), (3, 0)] };
        assert_eq!(phrase(&way, &pieces, &spans, &plain, 2).others, [other(1..2, "of fice"), other(1..2, "orifice")]);
    }

    #[test]
    fn only_gaps_that_a_word_may_have_are_crossed() {
        assert_eq!(spans(&[piece(0.0), piece(1.0), piece(BETWEEN), piece(1.0)]), [(0, 1), (0, 2), (1, 2), (2, 3), (2, 4), (3, 4)]);
        let many: Vec<Piece> = (0..25).map(|_| piece(1.0)).collect();
        assert!(spans_up_to(PIECES, &many).iter().all(|(from, to)| to - from <= PIECES));
        // All of these would take too long, but every piece is in some.
        let found = spans(&many);
        assert!(found.len() <= SPANS && (0..25).all(|i| found.contains(&(i, i + 1))), "{found:?}");
    }
}
