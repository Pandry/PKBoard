//! The line that somebody writes on: where it is, and how high its letters
//! are, as people write in all sizes.

use super::Stroke;

/// How high the band is with the middle half of the ink, in heights of a
/// small letter. That depends less on which letters are written than
/// other measures: tools/handwriting/compare_heights.py.
const MIDDLE_HALF: f32 = 0.7;
/// How long the pieces of ink are at most, in pixels.
const PART: f32 = 4.0;
/// Ink no larger than this is a dot.
const MARK: f32 = 0.35;
/// A dot whose top is further below the middle of the line than this is where
/// a hand touched. A comma starts well above that.
const STRAY: f32 = 1.6;

/// More than this is no writing that leans.
const MOST_LEAN: f32 = 1.5;

/// A short piece of ink: its middle, and how far it goes.
pub struct Part {
    pub x: f32,
    pub y: f32,
    pub across: f32,
    pub down: f32,
}

impl Part {
    pub fn length(&self) -> f32 {
        self.across.hypot(self.down)
    }
}

/// The ink in short pieces.
pub fn parts(strokes: &[Stroke]) -> Vec<Part> {
    let lines = strokes.iter().flat_map(|s| s.windows(2));
    let parts = lines.flat_map(|l| {
        let ((ax, ay), (bx, by)) = (l[0], l[1]);
        let count = ((bx - ax).hypot(by - ay) / PART).ceil().clamp(1.0, 100.0);
        let (across, down) = ((bx - ax) / count, (by - ay) / count);
        (0..count as usize).map(move |i| Part { x: ax + across * (i as f32 + 0.5), y: ay + down * (i as f32 + 0.5), across, down })
    });
    parts.collect()
}

/// How far the writing leans: across for each pixel down. Steep ink shows
/// that, and which is steep, only once most of the leaning is known.
pub fn lean(ink: &[Part]) -> f32 {
    let mut lean = 0.0;
    for _ in 0..4 {
        let steep =
            || ink.iter().map(|part| (part.across - lean * part.down, part.down)).filter(|(across, down)| across.abs() < down.abs());
        lean += steep().map(|(across, down)| across * down).sum::<f32>() / steep().map(|(_, down)| down * down).sum::<f32>().max(1e-3);
    }
    lean.clamp(-MOST_LEAN, MOST_LEAN)
}

/// The line that straightened strokes were written on.
pub struct Line {
    /// The height of a small letter, in pixels.
    pub letter: f32,
    /// The middle of the ink.
    middle: f32,
    /// How far the writing leans: across for each pixel down.
    lean: f32,
}

impl Line {
    pub fn of(strokes: &[Stroke]) -> Line {
        let ink = parts(strokes);
        let total = ink.iter().map(Part::length).sum::<f32>().max(1e-3);
        let middle = ink.iter().map(|part| part.length() * part.y).sum::<f32>() / total;
        let mut heights: Vec<(f32, f32)> = ink.iter().map(|part| (part.y - middle, part.length())).collect();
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
        Line { letter: (half / MIDDLE_HALF).max(1.0), middle, lean: lean(&ink) }
    }

    /// How far below the middle of the line a point is, in letters.
    fn below(&self, at: (f32, f32)) -> f32 {
        (at.1 - self.middle) / self.letter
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

    /// Whether it is a dot that a hand made, not a pen.
    pub fn is_stray(&self) -> bool {
        self.height() < MARK && self.right - self.left < MARK && self.top > STRAY
    }
}
