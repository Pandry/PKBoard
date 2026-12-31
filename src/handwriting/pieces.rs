//! Which stretches of a line may be a word, from one cut to another, and how
//! good the best words for each are.

use std::collections::HashMap;

use super::decode::Cut;

/// Where there being no space is less likely than this, as a logarithm, no
/// word goes on.
const SURE: f32 = -9.0;
/// A word is made of at most this many pieces between cuts...
pub const PIECES: usize = 12;
/// ...or fewer, if there would be more than this many to read: the words
/// would come too late.
const SPANS: usize = 160;
/// Only the likeliest spaces count if there are more: not in words, but in
/// scribbles.
const MOST_CUTS: usize = SPANS / 3 - 1;
/// How readily a space is taken, added to how likely the network says it is.
const READILY: f32 = 2.0;
/// The same between two digits: no dictionary says where a number ends.
const READILY_IN_NUMBERS: f32 = 0.5;

/// Whether the first and the last of some words are numbers, signs or single
/// letters.
#[derive(Clone, Copy, Default)]
pub struct Edges {
    first: bool,
    last: bool,
}

impl Edges {
    /// Of a single one.
    pub fn of(text: &str) -> Edges {
        let is_sign = !text.split(|c: char| !c.is_alphabetic()).any(|letters| letters.chars().nth(1).is_some());
        Edges { first: is_sign, last: is_sign }
    }
}

/// The best words for a run of pieces.
#[derive(Clone, Copy)]
pub struct Best {
    pub score: f32,
    pub edges: Edges,
}

/// How good the best words are for each run of pieces.
pub struct Scores<'a> {
    cuts: &'a [Cut],
    best: HashMap<(usize, usize), Best>,
}

impl Scores<'_> {
    pub fn new(cuts: &[Cut]) -> Scores<'_> {
        Scores { cuts, best: HashMap::new() }
    }

    /// As two words or more. Shorter runs must be known.
    pub fn in_parts(&self, from: usize, to: usize) -> Option<Best> {
        let two = |at: usize| {
            let (before, after) = (self.best.get(&(from, at))?, self.best.get(&(at, to))?);
            let score = before.score + after.score + space(self.cuts, at, before.edges, after.edges);
            Some(Best { score, edges: Edges { first: before.edges.first, last: after.edges.last } })
        };
        (from + 1..to).filter_map(two).max_by(|a, b| a.score.total_cmp(&b.score))
    }

    pub fn set(&mut self, from: usize, to: usize, whole: Option<Best>) {
        let best = whole.into_iter().chain(self.in_parts(from, to)).max_by(|a, b| a.score.total_cmp(&b.score));
        self.best.extend(best.map(|best| ((from, to), best)));
    }
}

/// The likeliest cuts, if there are too many to read all that is between them.
pub fn likeliest(mut cuts: Vec<Cut>) -> Vec<Cut> {
    let space = |cut: &Cut| if cut.dash { 0.0 } else { cut.space };
    let mut spaces: Vec<f32> = cuts.iter().map(space).collect();
    spaces.sort_by(|a, b| b.total_cmp(a));
    if let Some(most) = spaces.get(MOST_CUTS) {
        cuts.retain(|cut| space(cut) > *most);
    }
    cuts
}

/// Every run of pieces between cuts that may be a word.
pub fn spans(cuts: &[Cut]) -> Vec<(usize, usize)> {
    let up_to = |most| spans_up_to(most, cuts);
    (4..=PIECES).rev().map(up_to).find(|spans| spans.len() <= SPANS).unwrap_or_else(|| up_to(3))
}

/// Those of at most `most` pieces.
fn spans_up_to(most: usize, cuts: &[Cut]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for from in 0..=cuts.len() {
        let more = cuts[from..].iter().take(most - 1).take_while(|cut| cut.no_space > SURE).count();
        spans.extend((from + 1..=from + 1 + more).map(|to| (from, to)));
    }
    spans
}

/// How likely it is that a word starts with this piece, after one that ends
/// like `before`.
pub fn space(cuts: &[Cut], from: usize, before: Edges, after: Edges) -> f32 {
    from.checked_sub(1).and_then(|at| cuts.get(at)).map_or(0.0, |cut| {
        let space = cut.space + if before.last && after.first { READILY_IN_NUMBERS } else { READILY };
        if cut.dash { space.max(cut.no_space) } else { space }
    })
}

/// Whether this piece rather follows the one before with no space: at a dash.
pub fn is_close(cuts: &[Cut], from: usize) -> bool {
    from.checked_sub(1).and_then(|at| cuts.get(at)).is_some_and(|cut| cut.dash && cut.space < cut.no_space)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A cut with a space this likely, and nothing there otherwise.
    pub fn cut(space: f32) -> Cut {
        Cut { end: 1, start: 2, space, no_space: 0.0, dash: false }
    }

    #[test]
    fn a_long_stretch_has_to_beat_its_words() {
        let cuts = [cut(-1.0), cut(-2.0)];
        let mut scores = Scores::new(&cuts);
        let score = |scores: &Scores, from, to| scores.in_parts(from, to).map(|parts| parts.score);
        let whole = |score| Some(Best { score, edges: Edges::default() });
        assert_eq!(score(&scores, 0, 1), None);
        [(0, 1, -3.0), (1, 2, -4.0), (2, 3, -5.0)].into_iter().for_each(|(from, to, score)| scores.set(from, to, whole(score)));
        assert_eq!(score(&scores, 0, 2), Some(-3.0 - 4.0 - 1.0 + READILY));
        // Better as one word, so three pieces are compared with that.
        scores.set(0, 2, whole(-6.0));
        scores.set(1, 3, None);
        assert_eq!(score(&scores, 0, 3), Some(-6.0 - 5.0 - 2.0 + READILY));
        // Digits are cut less readily.
        let digits = Edges::of("12");
        assert_eq!(space(&cuts, 1, digits, digits), -1.0 + READILY_IN_NUMBERS);
        assert_eq!(space(&cuts, 1, digits, Edges::of("an")), -1.0 + READILY);
        // Next to a dash there need not be a space.
        let dash = |space| Cut { dash: true, ..cut(space) };
        assert_eq!([-1.0, -9.0].map(|at| space(&[dash(at)], 1, digits, Edges::default())), [-1.0 + READILY, 0.0]);
    }

    #[test]
    fn a_word_goes_on_unless_there_is_surely_a_space() {
        let sure = Cut { no_space: 2.0 * SURE, ..cut(0.0) };
        assert_eq!(spans(&[cut(0.0), sure, cut(0.0)]), [(0, 1), (0, 2), (1, 2), (2, 3), (2, 4), (3, 4)]);
        // What is only likely isn't sure.
        assert_eq!(spans(&[Cut { no_space: -6.0, ..cut(0.0) }]), [(0, 1), (0, 2), (1, 2)]);
        let many = [cut(0.0); 24];
        assert!(spans_up_to(PIECES, &many).iter().all(|(from, to)| to - from <= PIECES));
        // All of these would take too long, but every piece is in some.
        let found = spans(&many);
        assert!(found.len() <= SPANS && (0..25).all(|i| found.contains(&(i, i + 1))), "{found:?}");
        // A scribble may have hundreds: the likeliest stay.
        let scribble = (0..300).map(|i| cut(-(i as f32 * 0.7 % 5.0))).collect();
        let kept = likeliest(scribble);
        assert!(kept.len() > MOST_CUTS / 2 && kept.iter().all(|cut| cut.space > -1.0));
        assert!(spans(&kept).len() <= SPANS);
        assert_eq!(likeliest(many.to_vec()).len(), 24);
    }
}
