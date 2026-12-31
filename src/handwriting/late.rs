//! What touches the area soon after a word was finished, and isn't a word: the
//! dot of an "i" or the bar of a "t" that came too late for it, or a tap.

use std::time::{Duration, Instant};

use super::Stroke;
use super::gaps::{Extent, Line};
use super::phrase;

/// Later than this after a word was taken, nobody goes back to it.
const SOON: Duration = Duration::from_secs(2);
/// What is higher than this, in heights of a small letter below the middle of
/// the line, is above the base line, where a full stop is.
const RAISED: f32 = 0.2;
/// To the right of the word, where a full stop is too, only what is as high as
/// the dot of an "i" is one: lines aren't that straight.
const HIGH: f32 = -0.8;
/// Dots are no larger than this, and bars no higher than that.
const DOT: f32 = 0.5;
const BAR: f32 = 0.8;

/// Where the last words were written.
pub struct Written {
    line: Line,
    left: f32,
    right: f32,
    /// When they were taken from the area.
    taken: Instant,
}

impl Written {
    /// `None` without any ink.
    fn new(strokes: &[Stroke], taken: Instant) -> Option<Written> {
        let line = Line::of(strokes);
        let extents = || strokes.iter().filter(|stroke| !stroke.is_empty()).map(|stroke| line.extent(stroke));
        let (left, right) = extents().map(|extent| (extent.left, extent.right)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        Some(Written { line, left, right, taken })
    }

    /// After `strokes` too, which came after these words. A sign or a letter on
    /// its own doesn't show where the line is, or how high letters are.
    pub fn and_then(last: Option<Written>, strokes: &[Stroke], taken: Instant) -> Option<Written> {
        if phrase::is_small(strokes, last.as_ref().map(Written::letter)) {
            return last.map(|last| Written { taken, ..last });
        }
        Written::new(strokes, taken)
    }

    /// The height of a small letter, in pixels.
    pub fn letter(&self) -> f32 {
        self.line.letter
    }

    /// Whether `strokes`, all there is and begun at `begun`, add nothing to
    /// type: they belong to these words, or are where a hand touched.
    pub fn is_late(&self, strokes: &[Stroke], begun: Instant) -> bool {
        let of_it = |stroke: &Stroke| {
            let at = self.line.extent(stroke);
            let (wide, middle) = (at.right - at.left, (at.top + at.bottom) / 2.0);
            let dot = wide.max(at.height()) < DOT;
            let bar = at.height() < BAR.min(wide);
            at.is_stray() || (dot || bar) && middle < RAISED && (self.is_over(&at) || dot && middle < HIGH)
        };
        begun.saturating_duration_since(self.taken) < SOON && strokes.iter().filter(|stroke| !stroke.is_empty()).all(of_it)
    }

    fn is_over(&self, at: &Extent) -> bool {
        let middle = (at.left + at.right) / 2.0;
        (self.left..self.right).contains(&middle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three "n"s 40 high on a base line at 100, from 0 to 140.
    fn word() -> Vec<Stroke> {
        (0..3).map(|i| i as f32 * 60.0).map(|x| vec![(x, 100.0), (x, 60.0), (x + 20.0, 60.0), (x + 20.0, 100.0)]).collect()
    }

    fn late(stroke: Stroke, after: Duration) -> bool {
        let now = Instant::now();
        Written::new(&word(), now).unwrap().is_late(&[stroke], now + after)
    }

    #[test]
    fn dots_and_bars_that_come_late_are_the_words() {
        let soon = Duration::from_millis(1500);
        let dot = |x: f32, y: f32| vec![(x, y), (x + 1.0, y + 1.0)];
        for (stroke, what) in [
            (dot(70.0, 30.0), "over an i"),
            (dot(170.0, 40.0), "over an i, but beside it"),
            (vec![(50.0, 70.0), (90.0, 66.0)], "through a t"),
            (dot(60.0, 190.0), "of a hand"),
        ] {
            assert!(late(stroke.clone(), soon), "{what}");
            assert!(!late(stroke, 3 * SOON), "{what}, much later");
        }
        for (stroke, what) in [
            (dot(160.0, 98.0), "a full stop"),
            (vec![(160.0, 95.0), (156.0, 115.0)], "a comma"),
            (vec![(200.0, 80.0), (240.0, 80.0)], "a dash after it"),
            (vec![(50.0, 100.0), (50.0, 60.0), (70.0, 100.0)], "a letter"),
        ] {
            assert!(!late(stroke, soon), "{what}");
        }
        assert!(Written::new(&[vec![]], Instant::now()).is_none());
    }

    #[test]
    fn a_sign_on_its_own_is_no_line_to_go_by() {
        let now = Instant::now();
        let after = |strokes: &[Stroke]| Written::and_then(Written::new(&word(), now), strokes, now).unwrap();
        let letter = Written::new(&word(), now).unwrap().letter();
        assert_eq!(after(&[vec![(160.0, 95.0), (156.0, 115.0)]]).letter(), letter);
        let larger: Vec<Stroke> = word().iter().map(|stroke| stroke.iter().map(|p| (p.0 * 2.0, p.1 * 2.0)).collect()).collect();
        assert_eq!(after(&larger).letter(), 2.0 * letter);
        assert!(Written::and_then(None, &word(), now).is_some());
        assert!(Written::and_then(None, &[vec![(160.0, 100.0)]], now).is_none());
    }
}
