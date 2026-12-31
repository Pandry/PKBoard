//! Several words written in a row, read together.
//!
//! The network reads the whole line, spaces too. Wherever it thinks there may
//! be one, the line is taken as cut there and as not, and the way wins whose
//! words explain the ink best, come up most, and follow each other best.

use std::collections::HashSet;
use std::ops::Range;

use super::alone;
use super::decode::Cut;
use super::join::{dashes_between, hyphenated, other_dashes, together};
use super::pieces::{Best, Edges, PIECES, Scores, is_close, likeliest, space, spans};
use super::threads::in_parallel;
use super::{Reader, Reading, Stroke};

/// How much is compared at most, as letters times steps, for a stretch, and for
/// all of them until no longer ones are read: nearly twice what real
/// lines need. Scribbles can be a little like every word.
const WORK: usize = 12_000_000;
const ALL_WORK: usize = 200_000_000;
/// Several pieces are only read as one word that is at most this much worse, as
/// a logarithm, than the words they are when cut.
const WORSE: f32 = 3.0;
/// So many ways to read the words so far are kept to go on from.
const WAYS: usize = 6;

/// The dictionaries to read with.
pub trait Words: Sync {
    /// What a word could be, best first, with scores as in `Reading::choose`.
    /// `first`: it is the first one. Words with a lower score than `least`
    /// need not be found. `work`: see `Reading::words`.
    fn find(&self, reading: &Reading, first: bool, least: f32, work: &mut usize) -> Vec<(String, f32)>;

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
pub struct Sample<'a> {
    pub strokes: &'a [Stroke],
    /// How high small letters were in the last words, if there were any.
    pub letter: Option<f32>,
}

impl<'a> Sample<'a> {
    /// The first words.
    #[cfg(test)]
    pub fn alone(strokes: &'a [Stroke]) -> Sample<'a> {
        Sample { strokes, letter: None }
    }
}

/// `None` if there is nothing to read. `limit` is for `others`.
pub fn read(reader: &Reader, sample: Sample, words: &impl Words, limit: usize) -> Option<Phrase> {
    if let Some(dots) = alone::dots(sample.strokes) {
        return Some(dots);
    }
    let line = reader.read(sample.strokes)?;
    let cuts = likeliest(line.cuts());
    let read = |&(from, to, least): &(usize, usize, f32)| {
        let start = from.checked_sub(1).and_then(|before| cuts.get(before)).map_or(0, |cut| cut.start);
        let end = cuts.get(to - 1).map_or(line.len(), |cut| cut.end);
        let reading = line.part(start..end)?;
        let mut left = WORK;
        let found = words.find(&reading, from == 0, least, &mut left);
        Some((Span { from, to, found, literal: reading.literal() }, WORK - left))
    };
    // The short ones first: a long one only matters if it is about as good as
    // the words it would be cut into.
    let wanted = spans(&cuts);
    let mut scores = Scores::new(&cuts);
    let mut spans: Vec<Span> = Vec::new();
    let mut work = 0;
    for pieces in 1..=PIECES {
        if work > ALL_WORK {
            break;
        }
        let these = wanted.iter().filter(|(from, to)| to - from == pieces);
        let these: Vec<_> =
            these.map(|&(from, to)| (from, to, scores.in_parts(from, to).map_or(f32::MIN, |parts| parts.score - WORSE))).collect();
        let (found, worked): (Vec<Span>, Vec<usize>) = in_parallel(&these, read).into_iter().flatten().unzip();
        work += worked.iter().sum::<usize>();
        for (from, to, _) in these {
            let whole = found.iter().find(|span| (span.from, span.to) == (from, to)).and_then(|span| span.found.first());
            scores.set(from, to, whole.map(|(text, score)| Best { score: *score, edges: Edges::of(text) }));
        }
        spans.extend(found);
    }
    let best = best_way(&cuts, &spans, words)?;
    let phrase = phrase(&best, &cuts, &spans, words, limit);
    Some(alone::sign(sample, phrase, limit))
}

fn best_way(cuts: &[Cut], spans: &[Span], words: &impl Words) -> Option<Way> {
    let mut ways: Vec<Vec<Way>> = vec![Vec::new(); cuts.len() + 2];
    ways[0].push(Way::default());
    for to in 1..=cuts.len() + 1 {
        let mut here: Vec<Way> = Vec::new();
        for (s, span) in spans.iter().enumerate().filter(|(_, span)| span.to == to) {
            let edges: Vec<Edges> = span.found.iter().map(|(text, _)| Edges::of(text)).collect();
            for way in &ways[span.from] {
                let after = match way.words.last() {
                    Some(_) => words.after(&last_two(&way.words, spans), &span.found),
                    None => vec![0.0; span.found.len()],
                };
                let before = way.words.last().map_or(Edges::default(), |&(span, word)| Edges::of(&spans[span].found[word].0));
                for (w, ((_, score), after)) in span.found.iter().zip(after).enumerate() {
                    let mut words = way.words.clone();
                    words.push((s, w));
                    here.push(Way { score: way.score + space(cuts, span.from, before, edges[w]) + score + after, words });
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
fn score(way: &[Chosen], cuts: &[Cut], spans: &[Span], words: &impl Words) -> f32 {
    let mut before = Edges::default();
    let alone = way.iter().map(|&(s, word)| {
        let (text, score) = &spans[s].found[word];
        let edges = Edges::of(text);
        space(cuts, spans[s].from, std::mem::replace(&mut before, edges), edges) + score
    });
    let alone: f32 = alone.sum();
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
fn phrase(way: &Way, cuts: &[Cut], spans: &[Span], words: &impl Words, limit: usize) -> Phrase {
    let text = |some: &[Chosen]| some.iter().map(|&(span, word)| spans[span].found[word].0.as_str()).collect::<Vec<_>>().join(" ");
    let mut others: Vec<(f32, Other)> = corrections(&way.words, spans)
        .into_iter()
        .map(|(at, instead)| {
            let corrected = [&way.words[..at.start], &instead, &way.words[at.end..]].concat();
            (score(&corrected, cuts, spans, words), Other { at, text: text(&instead) })
        })
        .collect();
    others.sort_by(|a, b| b.0.total_cmp(&a.0));
    let read: Vec<String> = way.words.iter().map(|word| text(&[*word])).collect();
    let close: Vec<bool> = way.words.iter().map(|&(span, _)| is_close(cuts, spans[span].from)).collect();
    let close = dashes_between(&read, close);
    let others = other_dashes(&read, &close).into_iter().chain(others.into_iter().map(|(_, other)| hyphenated(other, &read)));
    let Phrase { words, mut others } = together(&read, others.collect(), &close);
    // Each once, as the strip shows no places, and not what is there already.
    let mut seen = HashSet::new();
    let there = |other: &Other| words.get(other.at.clone()).is_some_and(|words| words.join(" ") == other.text);
    others.retain(|other| !there(other) && seen.insert(other.text.clone()));
    // A single word can always be had as it was written.
    if let [(span, _)] = way.words[..]
        && let Some(at) = others.iter().position(|other| other.text == spans[span].literal)
        && at >= limit
    {
        others.swap(at, limit.saturating_sub(1));
    }
    others.truncate(limit);
    Phrase { words, others }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handwriting::join::tests::other;
    use crate::handwriting::pieces::tests::cut;
    use crate::handwriting::tests::samples;

    /// Knows some words, and which follow one word or two.
    struct Known<'a>(&'a [&'a str], &'a [(&'a str, &'a str)]);

    impl Words for Known<'_> {
        fn find(&self, reading: &Reading, _: bool, least: f32, work: &mut usize) -> Vec<(String, f32)> {
            let words = self.0.iter().map(|word| crate::handwriting::Candidate { word, used: -8.0 });
            let words = crate::handwriting::Dictionary::new(words, Vec::new());
            reading.choose(reading.words(&[words], least, 5, work), 5)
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
            let letter = crate::handwriting::line::Line::of(strokes).letter;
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
            assert_eq!(read(&reader, Sample::alone(&written(words, gap)), &known, 3).unwrap().words, words);
        }
        let ink = written(&["casa", "1984", "the"], 1.6);
        assert_eq!(read(&reader, Sample::alone(&ink), &known, 3).unwrap().words, ["casa", "1984", "the"]);
        assert_eq!(read(&reader, Sample::alone(&[]), &known, 3), None);
        assert_eq!(read(&reader, Sample::alone(&[vec![]]), &known, 3), None);
    }

    #[test]
    fn a_line_may_slope_bend_and_lean() {
        let reader = Reader::new().unwrap();
        let known = Known(&["hello", "world", "the", "casa", "minimum"], &[]);
        let words = ["hello", "the", "casa", "world"];
        let ink = written(&words, 2.0);
        let middle = crate::handwriting::picture::size(ink.iter().flatten()).unwrap().0 / 2.0;
        // In pixels, where a small letter is 40 high.
        for (slope, bend, lean) in [(0.25, 0.0, 0.0), (-0.25, 0.0, 0.0), (0.0, 0.0003, 0.0), (0.0, -0.0003, 0.0), (0.0, 0.0, -0.8)] {
            let to = |&(x, y): &(f32, f32)| (x + lean * y, y + slope * x + bend * (x - middle).powi(2));
            let moved: Vec<Stroke> = ink.iter().map(|stroke| stroke.iter().map(to).collect()).collect();
            assert_eq!(read(&reader, Sample::alone(&moved), &known, 3).unwrap().words, words, "{slope} {bend} {lean}");
        }
    }

    #[test]
    fn characters_with_spaces_and_hyphens_are_read() {
        let reader = Reader::new().unwrap();
        let ink = samples(include_str!("../../tests/ink.txt"));
        for text in ["1 2 3 4 5", "-", "half-open", "well-known"] {
            let (_, strokes) = ink.iter().find(|(name, _)| name == text).unwrap();
            assert_eq!(
                read(&reader, Sample::alone(strokes), &Known(&["a", "I", "well", "known", "half", "open"], &[]), 3)
                    .unwrap()
                    .words
                    .join(" "),
                text
            );
        }
    }

    #[test]
    fn the_dictionary_settles_doubtful_gaps() {
        let reader = Reader::new().unwrap();
        let ink = written(&["the", "casa"], 0.5);
        let apart = Known(&["the", "casa"], &[]);
        assert_eq!(read(&reader, Sample::alone(&ink), &apart, 3).unwrap().words, ["the", "casa"]);
        let together = Known(&["the", "casa", "thecasa"], &[]);
        assert_eq!(read(&reader, Sample::alone(&ink), &together, 3).unwrap().words, ["thecasa"]);
    }

    fn span(from: usize, to: usize, found: &[(&str, f32)]) -> Span {
        Span { from, to, found: found.iter().map(|(word, score)| (word.to_string(), *score)).collect(), literal: "?".into() }
    }

    #[test]
    fn words_that_follow_each_other_win() {
        let cuts = [cut(0.0)];
        let spans = [span(0, 1, &[("cat", -1.0), ("eat", -2.0)]), span(1, 2, &[("tins", -1.0), ("this", -2.0)])];
        let plain = Known(&[], &[]);
        let way = best_way(&cuts, &spans, &plain).unwrap();
        let found = phrase(&way, &cuts, &spans, &plain, 3);
        assert_eq!(found, Phrase { words: vec!["cat".into(), "tins".into()], others: vec![other(0..1, "eat"), other(1..2, "this")] });
        let known = Known(&[], &[("eat", "this")]);
        let way = best_way(&cuts, &spans, &known).unwrap();
        assert_eq!(phrase(&way, &cuts, &spans, &known, 1).words, ["eat", "this"]);
        // A third one looks at both words before it.
        let cuts = [cut(0.0); 2];
        let spans: Vec<Span> = spans.into_iter().chain([span(2, 3, &[("tame", -1.0), ("time", -2.0)])]).collect();
        let known = Known(&[], &[("cat tins", "time")]);
        let way = best_way(&cuts, &spans, &known).unwrap();
        assert_eq!(phrase(&way, &cuts, &spans, &known, 1).words, ["cat", "tins", "time"]);
    }

    #[test]
    fn a_single_word_can_be_had_as_written() {
        let found: Vec<(&str, f32)> = [("a", -1.0), ("b", -2.0), ("c", -3.0), ("?", -9.0)].into();
        let spans = [span(0, 1, &found)];
        let plain = Known(&[], &[]);
        let way = best_way(&[], &spans, &plain).unwrap();
        assert_eq!(phrase(&way, &[], &spans, &plain, 2).others, [other(0..1, "b"), other(0..1, "?")]);
    }

    #[test]
    fn a_wrong_space_can_be_corrected() {
        let cuts = [cut(-0.5), cut(-1.0)];
        let parts = [span(0, 1, &[("an", -1.0)]), span(1, 2, &[("of", -1.0)]), span(2, 3, &[("fice", -1.0)])];
        let joined = [span(1, 3, &[("office", -4.0), ("orifice", -5.0)]), span(0, 3, &[("anoffice", -9.0)])];
        let spans: Vec<Span> = parts.into_iter().chain(joined).collect();
        let plain = Known(&[], &[]);
        let way = Way { score: 0.0, words: vec![(0, 0), (1, 0), (2, 0)] };
        assert_eq!(phrase(&way, &cuts, &spans, &plain, 5).others, [other(1..3, "office"), other(0..3, "anoffice")]);
        let way = Way { score: 0.0, words: vec![(0, 0), (3, 0)] };
        assert_eq!(phrase(&way, &cuts, &spans, &plain, 2).others, [other(1..2, "of fice"), other(1..2, "orifice")]);
    }

    #[test]
    fn a_dash_has_spaces_as_written() {
        let spans = [span(0, 1, &[("well", -1.0)]), span(1, 2, &[("-", -1.0)]), span(2, 3, &[("known", -1.0)])];
        let way = Way { score: 0.0, words: vec![(0, 0), (1, 0), (2, 0)] };
        let read = |spaces: [f32; 2]| {
            let cuts = spaces.map(|space| Cut { dash: true, no_space: -1.0, ..cut(space) });
            let phrase = phrase(&way, &cuts, &spans, &Known(&[], &[]), 5);
            (phrase.words.join(" "), phrase.others[0].text.clone())
        };
        let (close, apart) = ("well-known".to_string(), "well - known".to_string());
        assert_eq!(read([-5.0, -5.0]), (close.clone(), apart.clone()));
        for spaces in [[0.0, 0.0], [0.0, -5.0]] {
            assert_eq!(read(spaces), (apart.clone(), close.clone()));
        }
    }
}
