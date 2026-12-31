//! A sign that was written on its own. The network sees everything at one
//! size, so it can't tell a full stop from an "o", or a comma from an "l".

use super::Stroke;
use super::phrase::{Other, Phrase, Sample};
use super::picture::{is_dash, size};

/// A stroke smaller than this, in pixels, is a full stop.
const DOT: f32 = 10.0;
/// Those of a "..." are at most this far apart: others are taps of a hand.
const DOTS_APART: f32 = 80.0;
/// A single stroke smaller than this may be a comma, in heights of a small
/// letter, or in pixels if nothing was written yet to compare it with.
const SMALL: f32 = 1.3;
const SMALL_PIXELS: f32 = 80.0;

/// The full stop or the "..." that this is, if it is nothing else.
pub fn dots(strokes: &[Stroke]) -> Option<Phrase> {
    let is_dot = |stroke: &Stroke| size(stroke.iter()).is_some_and(|(wide, tall)| wide.max(tall) < DOT);
    let (wide, tall) = size(strokes.iter().flatten())?;
    let mut lefts: Vec<f32> = strokes.iter().filter_map(|stroke| Some(stroke.first()?.0)).collect();
    lefts.sort_by(f32::total_cmp);
    let near = lefts.windows(2).all(|pair| pair[1] - pair[0] < DOTS_APART);
    let (first, other) = match strokes.iter().filter(|stroke| !stroke.is_empty()).count() {
        _ if wide.max(tall) < DOT => (".", ","),
        2.. if tall < DOT && near && strokes.iter().all(|stroke| stroke.is_empty() || is_dot(stroke)) => ("...", "."),
        _ => return None,
    };
    Some(Phrase { words: vec![first.into()], others: vec![Other { at: 0..1, text: other.into() }] })
}

/// Whether it is a single stroke that may be a sign. `letter`: see `Sample`.
pub fn is_small(strokes: &[Stroke], letter: Option<f32>) -> bool {
    let most = letter.map_or(SMALL_PIXELS, |letter| SMALL * letter);
    matches!(strokes, [stroke] if size(stroke.iter()).is_some_and(|(wide, tall)| wide.max(tall) < most))
}

/// `phrase`, which the network reads, or the sign that this is by its size: a
/// dash, or a comma rather than something tall and thin. What else it could be
/// is offered in any case.
pub fn sign(sample: Sample, phrase: Phrase, limit: usize) -> Phrase {
    let [stroke] = sample.strokes else { return phrase };
    let read = phrase.words.join(" ");
    let thin = read.chars().all(|c| "Iil1Jj/()'!".contains(c));
    let upright = size(stroke.iter()).is_some_and(|(wide, tall)| wide < tall);
    let small = is_small(sample.strokes, sample.letter);
    let signs: &[&str] = match (is_dash(stroke), small) {
        (true, _) => &["-"],
        (false, true) if upright && thin => &[",", "."],
        (false, true) => &[&read, ",", "."],
        (false, false) => return phrase,
    };
    let single = phrase.others.iter().filter(|other| other.at == (0..phrase.words.len())).map(|other| other.text.as_str());
    let mut texts: Vec<&str> = Vec::new();
    for text in signs.iter().copied().chain([read.as_str()]).chain(single) {
        if !texts.contains(&text) {
            texts.push(text);
        }
    }
    let mut texts = texts.into_iter().map(str::to_string);
    let words = texts.next().into_iter().collect();
    Phrase { words, others: texts.take(limit).map(|text| Other { at: 0..1, text }).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phrase(word: &str, others: &[&str]) -> Phrase {
        Phrase { words: vec![word.into()], others: others.iter().map(|text| Other { at: 0..1, text: text.to_string() }).collect() }
    }

    fn sign(stroke: Stroke, letter: Option<f32>, read: Phrase) -> Phrase {
        super::sign(Sample { strokes: &[stroke], letter }, read, 4)
    }

    #[test]
    fn dots_are_full_stops() {
        let dot = |x: f32, y: f32| vec![(x, y), (x + 3.0, y + 2.0)];
        assert_eq!(dots(&[vec![(50.0, 90.0)]]), Some(phrase(".", &[","])));
        assert_eq!(dots(&[dot(50.0, 90.0), vec![]]), Some(phrase(".", &[","])));
        assert_eq!(dots(&[dot(50.0, 90.0), dot(80.0, 92.0), dot(110.0, 89.0)]), Some(phrase("...", &["."])));
        // A colon, and a full stop with something else.
        assert_eq!(dots(&[dot(50.0, 90.0), dot(50.0, 120.0)]), None);
        assert_eq!(dots(&[dot(50.0, 90.0), vec![(80.0, 92.0), (110.0, 92.0)]]), None);
        // Two taps far apart.
        assert_eq!(dots(&[dot(50.0, 90.0), dot(400.0, 92.0)]), None);
        assert_eq!(dots(&[vec![]]), None);
    }

    #[test]
    fn a_small_stroke_may_be_a_comma() {
        // As the network sees it, an "l" and this are the same.
        let comma = |high: f32| vec![(50.0 + high / 8.0, 90.0), (50.0 + high / 8.0, 90.0 + high / 2.0), (50.0, 90.0 + high)];
        for (high, letter) in [(40.0, None), (90.0, Some(80.0))] {
            assert_eq!(sign(comma(high), letter, phrase("l", &["I"])), phrase(",", &[".", "l", "I"]));
        }
        for (high, letter) in [(140.0, None), (90.0, Some(40.0))] {
            assert_eq!(sign(comma(high), letter, phrase("l", &["I"])), phrase("l", &["I"]));
        }
        // A small letter stays, but a sign can be had.
        assert_eq!(sign(comma(40.0), None, phrase("e", &["è", "c"])), phrase("e", &[",", ".", "è", "c"]));
    }

    #[test]
    fn a_flat_stroke_is_a_dash() {
        for wide in [30.0, 200.0] {
            assert_eq!(sign(vec![(50.0, 90.0), (50.0 + wide, 92.0)], None, phrase("I", &["i"])), phrase("-", &["I", "i"]));
        }
        // There and back isn't, nor is a slope.
        for stroke in [vec![(50.0, 90.0), (150.0, 92.0), (50.0, 95.0)], vec![(50.0, 90.0), (150.0, 160.0)]] {
            assert_eq!(sign(stroke, None, phrase("z", &[])), phrase("z", &[]));
        }
    }
}
