//! The gaps in handwriting, which may be between two words or inside one.
//! They are measured in the height of a small letter, as people write in all
//! sizes, and then against each other, as some leave more room than others.

use super::Stroke;

/// How high the band is with the middle half of the ink, in heights of a
/// small letter. That depends less on which letters are written than
/// other measures: tools/handwriting/compare_heights.py.
const MIDDLE_HALF: f32 = 0.7;
/// How long those pieces are at most, in pixels.
const PART: f32 = 4.0;
/// Ink lower than this is a dot, a crossbar or a dash, not a letter.
const MARK: f32 = 0.35;
/// A mark further than this from the middle of the line is a dot or an
/// accent. It may be well past its letter, so it fills no gap.
const ABOVE: f32 = 0.8;
/// A dot whose top is further below the middle of the line than this is where
/// a hand touched. A comma starts well above that.
const STRAY: f32 = 1.6;
/// The width of a gap that is as likely inside a word as between two, as far
/// as the other gaps of the line don't say otherwise.
const EVEN: f32 = 1.5;
/// How much they do, up to 1.
const OWN: f32 = 0.4;
/// Narrow and wide gaps are at least this far apart, as a logarithm: else they
/// are all of one kind, such as in a single word.
const TWO_KINDS: f32 = 0.9;
/// Strokes nearer than this say nothing of how somebody spaces.
const LEAST: f32 = 0.1;
/// Gaps narrower than this part of an even one are never between two words.
const INSIDE: f32 = 0.6;

/// The line that strokes were written on.
pub struct Line {
    /// The height of a small letter, in pixels.
    pub letter: f32,
    /// The middle of the ink, at the left edge, and how much it slopes down.
    middle: f32,
    slope: f32,
    /// How far the writing leans: across for each pixel down.
    lean: f32,
}

/// The ink in short pieces: the middle of each, and how far it goes.
fn lines(strokes: &[Stroke]) -> impl Iterator<Item = ((f32, f32), (f32, f32))> {
    strokes.iter().flat_map(|s| s.windows(2)).flat_map(|l| {
        let ((ax, ay), (bx, by)) = (l[0], l[1]);
        let parts = ((bx - ax).hypot(by - ay) / PART).ceil().clamp(1.0, 100.0);
        let (across, down) = ((bx - ax) / parts, (by - ay) / parts);
        (0..parts as usize).map(move |i| ((ax + across * (i as f32 + 0.5), ay + down * (i as f32 + 0.5)), (across, down)))
    })
}

impl Line {
    pub fn of(strokes: &[Stroke]) -> Line {
        let weighed = || lines(strokes).map(|((x, y), (across, down))| (x, y, across.hypot(down)));
        let total = weighed().map(|(.., ink)| ink).sum::<f32>().max(1e-3);
        let mean = |of: &dyn Fn(f32, f32) -> f32| weighed().map(|(x, y, ink)| ink * of(x, y)).sum::<f32>() / total;
        let (x0, y0) = (mean(&|x, _| x), mean(&|_, y| y));
        let wide = mean(&|x, _| (x - x0).powi(2));
        let tall = mean(&|_, y| (y - y0).powi(2));
        // A few letters say more about themselves than about the line.
        let slope = if wide > 50.0 * tall { (mean(&|x, y| (x - x0) * (y - y0)) / wide).clamp(-0.2, 0.2) } else { 0.0 };
        let middle = y0 - slope * x0;
        let mut heights: Vec<(f32, f32)> = weighed().map(|(x, y, ink)| (y - middle - slope * x, ink)).collect();
        heights.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Below how much of the ink a part of it is.
        let above = |part: f32| {
            let mut so_far = 0.0;
            heights.iter().find(|(_, ink)| {
                so_far += ink;
                so_far >= part * total
            })
        };
        let half = above(0.75).zip(above(0.25)).map_or(0.0, |(low, high)| low.0 - high.0);
        // Steep lines show how the letters lean.
        let steep = || lines(strokes).map(|(_, way)| way).filter(|(across, down)| across.abs() < down.abs());
        let lean = steep().map(|(across, down)| across * down).sum::<f32>() / steep().map(|(_, down)| down * down).sum::<f32>().max(1e-3);
        Line { letter: (half / MIDDLE_HALF).max(1.0), middle, slope, lean }
    }

    /// How far below the middle of the line a point is, in letters.
    fn below(&self, at: (f32, f32)) -> f32 {
        (at.1 - self.middle - self.slope * at.0) / self.letter
    }

    /// Where a stroke is.
    pub fn extent(&self, stroke: &Stroke) -> Extent {
        let mut extent = Extent { left: f32::MAX, right: f32::MIN, top: f32::MAX, bottom: f32::MIN };
        for &(x, y) in stroke {
            // As if it didn't lean: an "l" may hang over the next word.
            let (across, below) = ((x - self.lean * y) / self.letter, self.below((x, y)));
            extent.left = extent.left.min(across);
            extent.right = extent.right.max(across);
            extent.top = extent.top.min(below);
            extent.bottom = extent.bottom.max(below);
        }
        extent
    }
}

/// In letters: across, and below the middle of the line.
#[derive(Clone, Copy)]
pub struct Extent {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Extent {
    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    fn is_mark(&self) -> bool {
        self.height() < MARK
    }

    /// Whether it is a dot that a hand made, not a pen.
    pub fn is_stray(&self) -> bool {
        self.is_mark() && self.right - self.left < MARK && self.top > STRAY
    }

    /// How far it is from `other`, if they don't overlap.
    fn distance(&self, other: &Extent) -> f32 {
        (other.left - self.right).max(self.left - other.right).max(0.0)
    }
}

/// Strokes that are part of one word for certain.
#[derive(Debug)]
pub struct Piece {
    /// Which strokes, in the order they were written.
    pub strokes: Vec<usize>,
    /// The gap before it: 1 is as likely inside a word as between two.
    pub gap: f32,
}

/// The strokes from left to right, cut wherever a word might end.
pub fn pieces(strokes: &[Stroke]) -> Vec<Piece> {
    let line = Line::of(strokes);
    let extents: Vec<(usize, Extent)> =
        strokes.iter().enumerate().filter(|(_, stroke)| !stroke.is_empty()).map(|(i, stroke)| (i, line.extent(stroke))).collect();
    let (marks, mut letters): (Vec<_>, Vec<_>) = extents.iter().copied().partition(|(_, extent)| extent.is_mark());
    if letters.is_empty() {
        return if marks.is_empty() { Vec::new() } else { vec![Piece { strokes: marks.iter().map(|(i, _)| *i).collect(), gap: 0.0 }] };
    }
    let marks: Vec<_> = marks.into_iter().filter(|(_, mark)| !mark.is_stray()).collect();
    // A dash fills the gap it is in.
    letters.extend(marks.iter().filter(|(_, mark)| mark.top.abs() < ABOVE));
    letters.sort_by(|a, b| a.1.left.total_cmp(&b.1.left));
    // How far each is from all before it.
    let mut end = f32::MIN;
    let gaps: Vec<f32> = letters
        .iter()
        .map(|(_, extent)| {
            let gap = if end == f32::MIN { 0.0 } else { extent.left - end };
            end = end.max(extent.right);
            gap
        })
        .collect();
    let even = even(&gaps);
    let mut pieces: Vec<(Piece, Extent)> = Vec::new();
    for ((i, extent), gap) in letters.into_iter().zip(gaps) {
        match pieces.last_mut() {
            Some((piece, so_far)) if gap < INSIDE * even => {
                piece.strokes.push(i);
                so_far.right = so_far.right.max(extent.right);
            }
            _ => pieces.push((Piece { strokes: vec![i], gap: gap / even }, extent)),
        }
    }
    for (i, mark) in marks.iter().filter(|(_, mark)| mark.top.abs() >= ABOVE) {
        if let Some((piece, _)) = pieces.iter_mut().min_by(|a, b| a.1.distance(mark).total_cmp(&b.1.distance(mark))) {
            piece.strokes.push(*i);
        }
    }
    pieces
        .into_iter()
        .map(|(mut piece, _)| {
            piece.strokes.sort_unstable();
            piece
        })
        .collect()
}

/// The width of a gap that is as likely inside a word as between two, on a
/// line with these: where they best fall into narrow and wide ones.
fn even(gaps: &[f32]) -> f32 {
    let mut sizes: Vec<f32> = gaps.iter().filter(|gap| **gap > LEAST).map(|gap| gap.ln()).collect();
    sizes.sort_by(f32::total_cmp);
    let mean = |some: &[f32]| some.iter().sum::<f32>() / some.len() as f32;
    // The two groups with the most between them, for how many they are.
    let apart = |at: usize| {
        let (narrow, wide) = sizes.split_at(at);
        let (low, high) = (mean(narrow), mean(wide));
        ((narrow.len() * wide.len()) as f32 * (high - low).powi(2), high - low, (low + high) / 2.0)
    };
    let best = (1..sizes.len()).map(apart).max_by(|a, b| a.0.total_cmp(&b.0));
    let own = best.filter(|(_, between, _)| *between > TWO_KINDS).map_or(EVEN.ln(), |(.., middle)| middle);
    (OWN * own + (1.0 - OWN) * EVEN.ln()).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An "n" of about `size` at `x`, leaning by `lean`.
    fn letter(x: f32, size: f32, lean: f32) -> Stroke {
        let corners = [(0.0, 0.0), (0.0, -1.0), (0.5, -1.0), (0.5, 0.0)];
        let line = corners
            .windows(2)
            .flat_map(|c| (0..=10).map(|i| i as f32 / 10.0).map(|t| (c[0].0 + (c[1].0 - c[0].0) * t, c[0].1 + (c[1].1 - c[0].1) * t)));
        line.map(|(across, up)| (x + (across - up * lean) * size, 100.0 + up * size)).collect()
    }

    fn cuts(strokes: &[Stroke]) -> Vec<Vec<usize>> {
        pieces(strokes).into_iter().map(|piece| piece.strokes).collect()
    }

    #[test]
    fn gaps_count_in_letters_not_pixels() {
        for size in [15.0, 40.0, 150.0] {
            for lean in [0.0, 0.8] {
                let word = |at: &[f32]| -> Vec<Stroke> { at.iter().map(|x| letter(x * size, size, lean)).collect() };
                let pieces = pieces(&word(&[0.0, 0.8, 2.8, 3.6]));
                assert_eq!(pieces.iter().map(|piece| piece.strokes.clone()).collect::<Vec<_>>(), [vec![0, 1], vec![2, 3]]);
                assert!((1.0..2.0).contains(&pieces[1].gap), "{size} {lean}: {pieces:?}");
            }
        }
    }

    #[test]
    fn late_dots_go_to_their_word() {
        let dot = vec![(75.0, 30.0), (77.0, 31.0)];
        let ink = [letter(0.0, 40.0, 0.0), letter(30.0, 40.0, 0.0), letter(150.0, 40.0, 0.0), dot];
        // It is past the end of its word, but the gap is as wide as before.
        assert_eq!(cuts(&ink), [vec![0, 1, 3], vec![2]]);
        assert_eq!(pieces(&ink)[1].gap, pieces(&ink[..3])[1].gap * Line::of(&ink[..3]).letter / Line::of(&ink).letter);
    }

    #[test]
    fn a_dot_by_the_hand_is_no_ink() {
        let dot = |y: f32| vec![(75.0, y), (76.0, y + 1.0)];
        let ink = |y| [letter(0.0, 40.0, 0.0), dot(y), letter(150.0, 40.0, 0.0)];
        // On the line it is a full stop.
        assert_eq!(cuts(&ink(98.0)).concat(), [0, 1, 2]);
        assert_eq!(cuts(&ink(170.0)).concat(), [0, 2]);
    }

    #[test]
    fn a_dash_fills_a_gap() {
        let dash = vec![(28.0, 78.0), (82.0, 78.0)];
        assert_eq!(cuts(&[letter(0.0, 40.0, 0.0), dash, letter(90.0, 40.0, 0.0)]), [[0, 1, 2]]);
        assert_eq!(cuts(&[letter(0.0, 40.0, 0.0), letter(90.0, 40.0, 0.0)]).len(), 2);
    }

    #[test]
    fn odd_ink_is_cut_without_harm() {
        assert!(pieces(&[]).is_empty());
        assert!(pieces(&[vec![], vec![]]).is_empty());
        assert_eq!(cuts(&[vec![(5.0, 5.0)]]), [[0]]);
        assert_eq!(cuts(&[vec![], vec![(5.0, 5.0), (90.0, 5.0)]]), [[1]]);
    }
}
