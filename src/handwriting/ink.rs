//! The strokes of the words being written, and when their line is finished.
//! Positions are in logical pixels.

use std::time::{Duration, Instant};

use super::{Stroke, line::Line};

/// Points closer than this to the last one add nothing.
const STEP: f32 = 1.5;
/// More than a line of words needs. All of them are painted again with each
/// move of the pen, so this keeps that quick.
const MAX_POINTS: usize = 8000;
/// A stroke at least this high starts a new line if it is this far below the
/// last one or this far back from its end, in heights of a small letter: a
/// dot or a crossbar added late is lower.
const LETTER: f32 = 0.6;
const BELOW: f32 = 2.5;
const BACK: f32 = 6.0;
/// A contact that has stayed within `REST_REACH` pixels for this long is a
/// resting hand: dotting an "i" is quicker, and a letter goes further.
const REST: Duration = Duration::from_millis(200);
const REST_REACH: f32 = 10.0;

/// An eraser takes every stroke that it passes this close to, in pixels.
const RUBS: f32 = 8.0;

/// How long a pen that has written keeps the area to itself once it is gone:
/// longer than people pause to think with the hand that holds it on the
/// screen, and short enough to go on with a finger.
pub const PEN_KEEPS: Duration = Duration::from_secs(10);

/// What touches the writing area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    /// A finger or the mouse, or the hand that holds a pen.
    Hand,
    Pen,
    Eraser,
}

/// A tip that is down.
enum Down {
    /// It draws the last of the strokes, since then.
    Draws(Instant),
    /// It rubs strokes out, and is here now.
    Rubs((f32, f32)),
}

#[derive(Default)]
pub struct Ink {
    strokes: Vec<Stroke>,
    down: Option<Down>,
    /// A pen has written here, and was last seen then: for a while, whatever
    /// else touches the area is the hand that holds it.
    pen: Option<Instant>,
}

impl Ink {
    pub fn strokes(&self) -> &[Stroke] {
        &self.strokes
    }

    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    pub fn drawing(&self) -> bool {
        self.down.is_some()
    }

    /// The pen moved, wrote or left. It doesn't matter if it never wrote here.
    pub fn pen_seen(&mut self, now: Instant) {
        if let Some(seen) = &mut self.pen {
            *seen = now;
        }
    }

    /// Whether a pen was the last to write here.
    pub fn by_pen(&self) -> bool {
        self.pen.is_some()
    }

    /// When to look again whether a hand may write here, if it may not yet: a
    /// pen has only just left, or its words aren't finished.
    pub fn pen_keeps(&self, now: Instant) -> Option<Duration> {
        let left = PEN_KEEPS.saturating_sub(now.saturating_duration_since(self.pen?));
        (!left.is_zero() || !self.strokes.is_empty()).then_some(left.max(Duration::from_secs(1)))
    }

    /// Whether what is down is a hand resting on the screen, not a pen that
    /// writes.
    pub fn is_resting(&self, now: Instant) -> bool {
        let still = |stroke: &Stroke| stroke.iter().all(|p| (p.0 - stroke[0].0).hypot(p.1 - stroke[0].1) <= REST_REACH);
        let Some(Down::Draws(since)) = self.down else { return false };
        now.saturating_duration_since(since) >= REST && self.strokes.last().is_some_and(still)
    }

    /// The strokes of the line before, once the last one starts a new line:
    /// back at the left, over what is there or below it.
    pub fn take_finished_line(&mut self) -> Option<Vec<Stroke>> {
        let (last, before) = self.strokes.split_last()?;
        if before.is_empty() || last.is_empty() {
            return None;
        }
        let line = Line::of(before);
        let stroke = line.extent(last);
        let end = before.iter().filter(|stroke| !stroke.is_empty()).map(|stroke| line.extent(stroke).right).fold(f32::MIN, f32::max);
        let new = stroke.height() >= LETTER && (stroke.right < end - BACK || stroke.top + stroke.bottom > 2.0 * BELOW);
        let start = self.strokes.len() - 1;
        new.then(|| self.strokes.drain(..start).collect())
    }

    /// Nothing more fits: type what is there first.
    pub fn is_full(&self) -> bool {
        self.strokes.iter().map(Vec::len).sum::<usize>() >= MAX_POINTS
    }

    /// The pen, or whatever is used as one, went down.
    pub fn start(&mut self, at: (f32, f32), tip: Tip, now: Instant) {
        let had_pen = std::mem::replace(&mut self.pen, (tip != Tip::Hand).then_some(now)).is_some();
        if tip != Tip::Hand && !had_pen {
            // The hand came first.
            self.strokes.clear();
        }
        if tip == Tip::Eraser {
            self.down = Some(Down::Rubs(at));
            self.rub(at, at);
            return;
        }
        if !self.is_full() {
            self.strokes.push(vec![at]);
        }
        self.down = Some(Down::Draws(now));
    }

    /// The pen moved. Whether that drew something, or rubbed it out.
    pub fn draw(&mut self, at: (f32, f32)) -> bool {
        match self.down {
            None => return false,
            Some(Down::Rubs(from)) => {
                self.down = Some(Down::Rubs(at));
                return self.rub(from, at);
            }
            Some(Down::Draws(_)) if self.is_full() => return false,
            Some(Down::Draws(_)) => {}
        }
        let Some(stroke) = self.strokes.last_mut() else { return false };
        let far = stroke.last().is_none_or(|last| (at.0 - last.0).hypot(at.1 - last.1) >= STEP);
        if far {
            stroke.push(at);
        }
        far
    }

    /// The eraser passed from one point to another: take out what it touched.
    fn rub(&mut self, from: (f32, f32), to: (f32, f32)) -> bool {
        let before = self.strokes.len();
        let steps = ((to.0 - from.0).hypot(to.1 - from.1) / RUBS).ceil().max(1.0) as usize;
        let way = (0..=steps).map(|i| i as f32 / steps as f32).map(|t| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
        for at in way {
            self.strokes.retain(|stroke| distance(at, stroke) > RUBS);
        }
        self.strokes.len() < before
    }

    /// The pen went up. Whether it had drawn, rather than rubbed out.
    pub fn lift(&mut self) -> bool {
        matches!(self.down.take(), Some(Down::Draws(_)))
    }

    /// Take back the last stroke.
    pub fn undo(&mut self) {
        self.strokes.pop();
        self.down = None;
    }

    /// All the strokes, leaving none.
    pub fn take(&mut self) -> Vec<Stroke> {
        self.down = None;
        std::mem::take(&mut self.strokes)
    }
}

/// How far `at` is from the nearest place on a stroke.
fn distance(at: (f32, f32), stroke: &Stroke) -> f32 {
    let nearest = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let along = ((at.0 - a.0) * dx + (at.1 - a.1) * dy) / (dx * dx + dy * dy).max(f32::EPSILON);
        let along = along.clamp(0.0, 1.0);
        (a.0 + dx * along - at.0).hypot(a.1 + dy * along - at.1)
    };
    let points = stroke.iter().copied();
    points.clone().zip(points.clone().skip(1).chain(points.last())).map(|(a, b)| nearest(a, b)).fold(f32::MAX, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ink: &mut Ink, from: (f32, f32), to: (f32, f32)) {
        ink.start(from, Tip::Hand, Instant::now());
        ink.draw(to);
        ink.lift();
    }

    #[test]
    fn strokes_are_kept_until_taken_or_undone() {
        let mut ink = Ink::default();
        assert!(!ink.draw((1.0, 1.0)), "the pen isn't down");
        line(&mut ink, (0.0, 0.0), (0.0, 60.0));
        assert!(!ink.draw((9.0, 9.0)), "the pen was lifted");
        line(&mut ink, (20.0, 0.0), (20.0, 60.0));
        ink.undo();
        assert_eq!(ink.strokes(), [[(0.0, 0.0), (0.0, 60.0)]]);
        assert_eq!(ink.take().len(), 1);
        assert!(ink.is_empty());
        ink.undo();
    }

    /// A row of letters 40 high and 40 apart, on a baseline at `y`.
    fn letters(ink: &mut Ink, y: f32, across: std::ops::Range<usize>) {
        for i in across {
            let x = i as f32 * 40.0;
            ink.start((x, y), Tip::Hand, Instant::now());
            for at in [(x, y - 40.0), (x + 20.0, y - 40.0), (x + 20.0, y)] {
                ink.draw(at);
            }
            ink.lift();
        }
    }

    #[test]
    fn going_back_starts_a_new_line() {
        let mut ink = Ink::default();
        letters(&mut ink, 100.0, 0..12);
        assert!(ink.take_finished_line().is_none());
        // Dots, crossbars and a letter near the end aren't one.
        for (from, to) in [((20.0, 40.0), (22.0, 42.0)), ((10.0, 80.0), (60.0, 78.0)), ((400.0, 60.0), (400.0, 100.0))] {
            line(&mut ink, from, to);
            assert!(ink.take_finished_line().is_none(), "{from:?}");
        }
        letters(&mut ink, 100.0, 1..2);
        assert_eq!(ink.take_finished_line().map(|line| line.len()), Some(15));
        assert_eq!(ink.strokes().len(), 1);
        // A short line can only be told by the new one being lower.
        letters(&mut ink, 100.0, 2..4);
        assert!(ink.take_finished_line().is_none());
        letters(&mut ink, 240.0, 1..2);
        assert_eq!(ink.take_finished_line().map(|line| line.len()), Some(3));
        assert!(ink.take_finished_line().is_none(), "nothing is before the first stroke");
    }

    #[test]
    fn a_full_line_takes_no_more_ink_but_still_ends() {
        let mut ink = Ink::default();
        for i in 0..2 * MAX_POINTS {
            line(&mut ink, (i as f32, 0.0), (i as f32, 60.0));
        }
        assert_eq!(ink.strokes().iter().map(Vec::len).sum::<usize>(), MAX_POINTS);
        ink.start((0.0, 0.0), Tip::Hand, Instant::now());
        assert!(!ink.draw((50.0, 50.0)));
        assert!(ink.drawing(), "the pen is down all the same");
        // One long stroke is no different.
        let mut ink = Ink::default();
        ink.start((0.0, 0.0), Tip::Hand, Instant::now());
        for i in 0..2 * MAX_POINTS {
            ink.draw((i as f32 * 2.0, 0.0));
        }
        assert_eq!(ink.strokes()[0].len(), MAX_POINTS);
    }

    #[test]
    fn a_hand_leaves_no_ink_beside_a_pen() {
        let mut ink = Ink::default();
        line(&mut ink, (0.0, 0.0), (5.0, 5.0));
        let now = Instant::now();
        assert!(ink.pen_keeps(now).is_none());
        ink.start((100.0, 0.0), Tip::Pen, now);
        ink.draw((100.0, 60.0));
        ink.lift();
        assert_eq!(ink.strokes(), [[(100.0, 0.0), (100.0, 60.0)]], "the hand came first");
        assert!(ink.pen_keeps(now + PEN_KEEPS).is_some(), "its words aren't finished");
        ink.take();
        ink.pen_seen(now + PEN_KEEPS / 2);
        assert_eq!(ink.pen_keeps(now + PEN_KEEPS), Some(PEN_KEEPS / 2), "nor while the next words are thought of");
        let later = now + PEN_KEEPS * 3 / 2;
        assert!(ink.pen_keeps(later).is_none(), "the pen was put away");
        ink.start((0.0, 0.0), Tip::Hand, later);
        assert!(!ink.by_pen() && ink.pen_keeps(later).is_none());
    }

    #[test]
    fn an_eraser_takes_the_strokes_it_touches() {
        let mut ink = Ink::default();
        ink.start((0.0, 0.0), Tip::Pen, Instant::now());
        for x in [50.0, 100.0, 150.0] {
            ink.start((x, 0.0), Tip::Pen, Instant::now());
            ink.draw((x, 60.0));
            ink.lift();
        }
        // Past the first, through the second in one quick move.
        ink.start((70.0, 30.0), Tip::Eraser, Instant::now());
        assert!(ink.drawing() && !ink.is_resting(Instant::now() + REST));
        assert_eq!(ink.strokes().len(), 4);
        assert!(ink.draw((130.0, 30.0)));
        assert!(!ink.draw((131.0, 30.0)));
        ink.lift();
        assert_eq!(ink.strokes().iter().map(|stroke| stroke[0].0).collect::<Vec<_>>(), [0.0, 50.0, 150.0]);
        // A dot too.
        ink.start((3.0, 3.0), Tip::Eraser, Instant::now());
        assert_eq!(ink.strokes().len(), 2);
    }

    #[test]
    fn a_resting_hand_is_not_a_pen() {
        let now = Instant::now();
        let later = now + REST;
        let mut ink = Ink::default();
        assert!(!ink.is_resting(later), "nothing is down");
        ink.start((50.0, 50.0), Tip::Hand, now);
        assert!(!ink.is_resting(now), "it may still be a dot, or go on");
        ink.draw((54.0, 53.0));
        assert!(ink.is_resting(later), "a hand rolls a little");
        ink.draw((54.0, 80.0));
        ink.draw((51.0, 51.0));
        assert!(!ink.is_resting(later), "it drew something");
        ink.lift();
        assert!(!ink.is_resting(later));
    }
}
