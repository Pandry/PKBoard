//! Writing as the network learned to read it: on a level line, not leaning
//! too far, and with round curves however few points the device reported.

use super::Stroke;
use super::line::{Line, Part, lean, parts};

/// How far ink is from the middle of its line, on average, in heights of a
/// small letter.
const SPREAD: f32 = 0.6;
/// How much lines usually slope, and how much they bend, in small letters for
/// each letter from the middle, squared. The words that people wrote slope
/// less: tools/handwriting/baselines.py. No data shows how whole lines bend.
const SLOPE: f32 = 0.08;
const BEND: f32 = 0.002;
/// How far the writing may lean, across for each pixel up: the network
/// learned that people do.
const LEAN: f32 = 0.3;
/// Wider gaps than this, in small letters, are made this wide.
const WIDEST: f32 = 3.0;
/// How far apart points may be, in small letters, and in pixels.
const APART: f32 = 0.15;
const LEAST_APART: f32 = 1.0;

/// The line that was written on: how it slopes and bends about its middle.
struct Course {
    x: f32,
    y: f32,
    slope: f32,
    bend: f32,
    /// How far the ink is from the middle, across: the average square.
    wide: f32,
    /// The height of a small letter.
    letter: f32,
}

impl Course {
    /// How far the line is below its middle at `x`.
    fn below(&self, x: f32) -> f32 {
        let x = x - self.x;
        self.slope * x + self.bend * (x * x - self.wide)
    }

    fn of(ink: &[Part]) -> Course {
        let total = ink.iter().map(Part::length).sum::<f32>().max(1e-3);
        let mean = |of: &dyn Fn(f32, f32) -> f32| ink.iter().map(|part| part.length() * of(part.x, part.y)).sum::<f32>() / total;
        let (x0, y0) = (mean(&|x, _| x), mean(&|_, y| y));
        let wide = mean(&|x, _| (x - x0).powi(2));
        let mut course = Course { x: x0, y: y0, slope: 0.0, bend: 0.0, wide, letter: 1.0 };
        let (left, right) = ink.iter().fold((f32::MAX, f32::MIN), |(left, right), part| (left.min(part.x), right.max(part.x)));
        // The letters look higher than they are until the line is known.
        for _ in 0..4 {
            let off = mean(&|x, y| (y - y0 - course.below(x)).powi(2)).max(1e-3);
            course.letter = off.sqrt() / SPREAD;
            // A few letters say more about themselves than about the line: a
            // least-squares fit that doubts any slope or bend that is unusual.
            let doubt = off * course.letter / (right - left).max(course.letter);
            let square = |x: f32| (x - x0).powi(2) - wide;
            let a = wide + doubt / SLOPE.powi(2);
            let b = mean(&|x, _| (x - x0) * square(x));
            let c = mean(&|x, _| square(x).powi(2)) + doubt / (BEND / course.letter).powi(2);
            let (d, e) = (mean(&|x, y| (x - x0) * (y - y0)), mean(&|x, y| square(x) * (y - y0)));
            let of = a * c - b * b;
            let (slope, bend) = ((d * c - e * b) / of, (a * e - b * d) / of);
            if !slope.is_finite() || !bend.is_finite() {
                break;
            }
            (course.slope, course.bend) = (slope, bend);
        }
        course
    }
}

/// The stroke with points at most about `step` apart, on a round curve through
/// those it has (a centripetal Catmull-Rom spline).
fn round(stroke: &Stroke, step: f32) -> Stroke {
    let far = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    let near = |a, b| far(a, b).sqrt().max(1e-3);
    let mut out: Stroke = stroke.first().copied().into_iter().collect();
    for (i, pair) in stroke.windows(2).enumerate() {
        let (from, to) = (pair[0], pair[1]);
        let before = i.checked_sub(1).and_then(|i| stroke.get(i)).copied();
        let after = stroke.get(i + 2).copied();
        let between = near(from, to);
        // Along one axis, `t` of the course.
        let at = |axis: fn((f32, f32)) -> f32, t: f32| {
            let (a, b) = (axis(from), axis(to));
            let start = before.map_or(b - a, |before| {
                let earlier = near(before, from);
                between * ((a - axis(before)) / earlier - (b - axis(before)) / (earlier + between)) + b - a
            });
            let end = after.map_or(b - a, |after| {
                let later = near(to, after);
                b - a + between * ((axis(after) - b) / later - (axis(after) - a) / (between + later))
            });
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * a + (t3 - 2.0 * t2 + t) * start + (3.0 * t2 - 2.0 * t3) * b + (t3 - t2) * end
        };
        let count = (far(from, to) / step).ceil().clamp(1.0, 20.0) as usize;
        out.extend((1..count).map(|i| i as f32 / count as f32).map(|t| (at(|p| p.0, t), at(|p| p.1, t))));
        out.push(to);
    }
    out
}

/// Makes ink straight as the writing it is made for has to be.
pub struct Straightener {
    course: Course,
    /// How far it leans more than people usually do.
    excess: f32,
}

impl Straightener {
    pub fn of(strokes: &[Stroke]) -> Straightener {
        let ink = parts(strokes);
        let lean = lean(&ink);
        Straightener { course: Course::of(&ink), excess: lean - lean.clamp(-LEAN, LEAN) }
    }

    /// The stroke on a level line, upright and round.
    pub fn straight(&self, stroke: &Stroke) -> Stroke {
        let step = (APART * self.course.letter).max(LEAST_APART);
        let level = |(x, y)| {
            let y = y - self.course.below(x);
            (x - self.excess * (y - self.course.y), y)
        };
        round(stroke, step).into_iter().map(level).collect()
    }
}

/// The strokes of a line, straightened, without the dots of a hand.
pub fn straight(strokes: &[Stroke]) -> Vec<Stroke> {
    let straightener = Straightener::of(strokes);
    let strokes: Vec<Stroke> = strokes.iter().map(|stroke| straightener.straight(stroke)).collect();
    let line = Line::of(&strokes);
    // If that is all there is, somebody meant it.
    let by_hand = |stroke: &Stroke| line.extent(stroke).is_stray();
    if strokes.iter().all(|stroke| stroke.is_empty() || by_hand(stroke)) {
        return strokes;
    }
    closer(strokes.into_iter().filter(|stroke| !by_hand(stroke)).collect(), WIDEST * line.letter)
}

/// The strokes with no gap wider than `widest`: that says no more than that
/// there is a space, and the picture would be too wide to read.
fn closer(mut strokes: Vec<Stroke>, widest: f32) -> Vec<Stroke> {
    let edges = |stroke: &Stroke| stroke.iter().fold((f32::MAX, f32::MIN), |(left, right), p| (left.min(p.0), right.max(p.0)));
    let mut order: Vec<(f32, f32, usize)> = strokes.iter().map(edges).enumerate().map(|(i, (left, right))| (left, right, i)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut end, mut moved) = (f32::INFINITY, 0.0);
    for (left, right, i) in order {
        moved += (left - end - widest).max(0.0);
        end = if end.is_finite() { end.max(right) } else { right };
        strokes[i].iter_mut().for_each(|point| point.0 -= moved);
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of "n"s 40 high, with a point every few pixels.
    fn row(count: usize) -> Vec<Stroke> {
        let corners = [(0.0, 0.0), (0.0, -40.0), (20.0, -40.0), (20.0, 0.0)];
        let letter = |at: f32| -> Stroke {
            let sides = corners.windows(2).flat_map(|c| (0..=8).map(|i| i as f32 / 8.0).map(|t| (c[0], c[1], t)));
            sides.map(|(a, b, t)| (at + a.0 + (b.0 - a.0) * t, 200.0 + a.1 + (b.1 - a.1) * t)).collect()
        };
        (0..count).map(|i| letter(i as f32 * 40.0)).collect()
    }

    fn moved(strokes: &[Stroke], to: impl Fn(f32, f32) -> (f32, f32)) -> Vec<Stroke> {
        strokes.iter().map(|stroke| stroke.iter().map(|&(x, y)| to(x, y)).collect()).collect()
    }

    /// How far the letters' lowest points are from each other.
    fn uneven(strokes: &[Stroke]) -> f32 {
        let lows = strokes.iter().map(|stroke| stroke.iter().map(|p| p.1).fold(f32::MIN, f32::max));
        lows.clone().fold(f32::MIN, f32::max) - lows.fold(f32::MAX, f32::min)
    }

    #[test]
    fn a_line_is_made_level() {
        let sloping = moved(&row(20), |x, y| (x, y + 0.1 * x));
        let bent = moved(&row(20), |x, y| (x, y + 0.0002 * (x - 300.0).powi(2)));
        for line in [sloping, bent] {
            assert!(uneven(&line) > 35.0 && uneven(&straight(&line)) < 12.0, "{}", uneven(&straight(&line)));
        }
        assert!(uneven(&straight(&row(20))) < 1.0);
    }

    #[test]
    fn writing_that_leans_too_far_is_set_upright() {
        for lean in [-0.9, 0.8] {
            let left = super::lean(&parts(&straight(&moved(&row(8), |x, y| (x + lean * y, y)))));
            assert!((left.abs() - LEAN).abs() < 0.1, "{lean}: {left}");
        }
    }

    #[test]
    fn few_points_still_make_a_round_curve() {
        let circle = |count: usize| {
            (0..=count).map(move |i| i as f32 / count as f32 * std::f32::consts::TAU).map(|a| (50.0 * a.cos(), 50.0 * a.sin()))
        };
        let round = round(&circle(8).collect(), 2.0);
        assert!(round.windows(2).all(|p| (p[0].0 - p[1].0).hypot(p[0].1 - p[1].1) < 4.0));
        let off = round.iter().map(|p| (p.0.hypot(p.1) - 50.0).abs()).fold(0.0, f32::max);
        assert!(off < 2.5, "{off}");
        let ink = straight(&row(3).iter().map(|stroke| stroke.iter().copied().step_by(8).collect()).collect::<Vec<Stroke>>());
        assert!(ink.iter().all(|stroke| stroke.len() > 12), "{ink:?}");
    }

    #[test]
    fn a_dot_by_the_hand_is_no_ink() {
        let dot = |y: f32| vec![(75.0, y), (76.0, y + 1.0)];
        let count = |y: f32| straight(&[&row(3)[..], &[dot(y)]].concat()).len();
        // On the line it is a full stop.
        assert_eq!((count(198.0), count(270.0)), (4, 3));
    }

    #[test]
    fn wide_gaps_are_closed() {
        let at = |x: f32| vec![(x, 0.0), (x + 10.0, 5.0)];
        // The bar of a "t" may come last, and an empty stroke anywhere.
        let strokes = vec![at(0.0), at(25.0), at(500.0), vec![], at(1000.0), at(8.0)];
        let lefts = |strokes: &[Stroke]| strokes.iter().filter_map(|stroke| Some(stroke.first()?.0)).collect::<Vec<_>>();
        assert_eq!(lefts(&closer(strokes, 30.0)), [0.0, 25.0, 65.0, 105.0, 8.0]);
        let far = [row(3), moved(&row(3), |x, y| (x + 2000.0, y))].concat();
        let lefts = lefts(&straight(&far));
        assert!((80.0..250.0).contains(&(lefts[3] - lefts[2])), "{lefts:?}");
    }

    #[test]
    fn odd_ink_does_no_harm() {
        assert!(straight(&[]).is_empty());
        for ink in [vec![vec![]], vec![vec![(5.0, 5.0)]], vec![vec![(5.0, 5.0); 9], vec![]], vec![vec![(0.0, 1e9), (1e9, 0.0)]]] {
            assert_eq!(straight(&ink).len(), ink.len());
            assert!(straight(&ink).iter().flatten().all(|p| p.0.is_finite() && p.1.is_finite()));
        }
    }
}
