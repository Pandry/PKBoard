//! Dragging the docked keyboard or the floating split, which are as wide as
//! the screen. To paint all of that anew for each step is slow, and each new
//! height of the docked one has KWin rearrange the screen. So the keyboard
//! stays as it is during a drag: a resize shows an outline of the size to
//! come, and a move slides a picture of the keys. This works out the size, and
//! where these pieces go; `app/wide_drag.rs` puts them on the screen.

use crate::split::Place;

/// How thick the outline is, in logical pixels.
const LINE: i32 = 3;

/// What a resize changes: the width of the keys, and the keyboard's height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// What dragging the grip sideways does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sideways {
    /// The keys fill the dock: nothing.
    Nothing,
    /// The keys are centred: a pixel to the right adds one on both sides.
    BothSides,
    /// The grip is at the right half's inner edge: to the left grows both.
    Inwards,
}

impl Size {
    /// The size after the grip was dragged by `(right, down)`. The keyboard
    /// stands on its bottom edge, so up makes it higher.
    pub fn dragged(self, (right, down): (f64, f64), sideways: Sideways, min: Size, max: Size) -> Size {
        let grown = match sideways {
            Sideways::Nothing => 0.0,
            Sideways::BothSides => 2.0 * right,
            Sideways::Inwards => -right,
        };
        let within = |v: f64, min: u32, max: u32| (v.round() as u32).clamp(min, max.max(min));
        Size {
            width: if sideways == Sideways::Nothing { self.width } else { within(f64::from(self.width) + grown, min.width, max.width) },
            height: within(f64::from(self.height) - down, min.height, max.height),
        }
    }
}

/// A piece's place, in logical pixels from the keyboard's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Tile {
    /// The whole pixels that `start..end` touches, `height` high.
    pub fn column(start: f32, end: f32, height: i32) -> Tile {
        let x = start.floor() as i32;
        Tile { x, y: 0, w: (end.ceil() as i32 - x).max(1), h: height.max(1) }
    }

    pub fn moved(self, right: i32, down: i32) -> Tile {
        Tile { x: self.x + right, y: self.y + down, ..self }
    }

    /// The part of the keyboard's picture under this tile, as x, y, width and
    /// height in the picture's pixels, `scale` to a logical one. Never past
    /// its edges, where rounding could take it: that is a protocol error.
    pub fn source(self, scale: f64, (pw, ph): (i32, i32)) -> (f64, f64, f64, f64) {
        let along = |at: i32, len: i32, end: i32| {
            // Wayland counts in 1/256.
            let fixed = |v: f64| (v.clamp(0.0, f64::from(end)) * 256.0).floor() / 256.0;
            let start = fixed(f64::from(at) * scale).min(f64::from(end - 1));
            (start, (fixed(f64::from(at + len) * scale) - start).max(1.0))
        };
        let ((x, w), (y, h)) = (along(self.x, self.w, pw), along(self.y, self.h, ph));
        (x, y, w, h)
    }
}

/// What a piece of the outline is filled with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Inside,
    Line,
}

/// The outline of the coming `size`, on a keyboard that is `height` high now.
/// The keys lie from `start` on for `width` pixels: all of it, or if there are
/// halves, each as wide as `half` at either end.
pub fn outline(size: Size, (start, width): (f32, f32), half: Option<f32>, height: u32) -> Vec<(Tile, Ink)> {
    let end = start + width;
    let columns = match half.map(|half| half.min(width / 2.0)) {
        Some(half) => vec![(start, start + half), (end - half, end)],
        None => vec![(start, end)],
    };
    let high = size.height as i32;
    columns.into_iter().flat_map(|(from, to)| frame(Tile::column(from, to, high).moved(0, height as i32 - high))).collect()
}

fn frame(t: Tile) -> [(Tile, Ink); 5] {
    let sides = Tile { y: t.y + LINE, h: (t.h - 2 * LINE).max(1), ..t };
    [
        (Tile { x: t.x + LINE, w: (t.w - 2 * LINE).max(1), ..sides }, Ink::Inside),
        (Tile { h: LINE, ..t }, Ink::Line),
        (Tile { y: t.y + t.h - LINE, h: LINE, ..t }, Ink::Line),
        (Tile { w: LINE, ..sides }, Ink::Line),
        (Tile { x: t.x + t.w - LINE, w: LINE, ..sides }, Ink::Line),
    ]
}

/// Where the split's halves are, taken up at `from`, once they are at `to`.
pub fn halves_at([left, right]: [Tile; 2], from: Place, to: Place) -> [Tile; 2] {
    let (inwards, up) = (to.inset - from.inset, to.lift - from.lift);
    [left.moved(inwards, -up), right.moved(-inwards, -up)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Size = Size { width: 936, height: 343 };
    const MIN: Size = Size { width: 420, height: 170 };
    const MAX: Size = Size { width: 2032, height: 960 };

    #[test]
    fn up_is_higher_and_sideways_depends_on_the_grip() {
        let to = |by, sideways| START.dragged(by, sideways, MIN, MAX);
        assert_eq!(to((-60.0, -150.4), Sideways::BothSides), Size { width: 816, height: 493 });
        assert_eq!(to((-60.0, 20.0), Sideways::Inwards), Size { width: 996, height: 323 });
        assert_eq!(to((-60.0, 0.0), Sideways::Nothing), START);
    }

    #[test]
    fn a_size_stays_within_its_limits() {
        let to = |by, max| START.dragged(by, Sideways::BothSides, MIN, max);
        assert_eq!(to((9e9, -9e9), MAX), MAX);
        assert_eq!(to((-9e9, 9e9), MAX), MIN);
        assert_eq!(to((f64::NAN, f64::NAN), MAX), MIN);
        // A screen too small for the smallest keyboard.
        assert_eq!(to((0.0, 0.0), Size { width: 0, height: 0 }), MIN);
        // Keys that fill the dock keep the width saved for when they don't.
        let wide = Size { width: 5000, ..START };
        assert_eq!(wide.dragged((9.0, 0.0), Sideways::Nothing, MIN, MAX), wide);
    }

    /// Every pixel of the outline's box is covered by exactly one piece.
    #[test]
    fn the_outline_stands_on_the_bottom_edge_without_gaps() {
        for height in [170, 343, 500] {
            let size = Size { width: 400, height };
            for (half, boxes) in
                [(None, vec![(100, 400)]), (Some(150.0), vec![(100, 150), (350, 150)]), (Some(9e9), vec![(100, 200), (300, 200)])]
            {
                let pieces = outline(size, (100.0, 400.0), half, 343);
                assert_eq!(pieces.len(), 5 * boxes.len());
                let area: i32 = pieces.iter().map(|(t, _)| t.w * t.h).sum();
                assert_eq!(area, boxes.iter().map(|(_, w)| w).sum::<i32>() * height as i32);
                for (part, (x, w)) in pieces.chunks(5).zip(boxes) {
                    assert_eq!(part.iter().map(|(t, _)| t.x).min(), Some(x));
                    assert_eq!(part.iter().map(|(t, _)| t.x + t.w).max(), Some(x + w));
                    assert_eq!(part.iter().map(|(t, _)| t.y).min(), Some(343 - height as i32));
                    assert_eq!(part.iter().map(|(t, _)| t.y + t.h).max(), Some(343));
                }
            }
        }
    }

    #[test]
    fn halves_move_as_mirror_images() {
        let halves = [Tile::column(0.0, 480.2, 343), Tile::column(1440.6, 1920.0, 343)];
        assert_eq!(halves[1], Tile { x: 1440, y: 0, w: 480, h: 343 });
        let [left, right] = halves_at(halves, Place { inset: 10, lift: 20 }, Place { inset: 110, lift: 70 });
        assert_eq!((left.x, left.y, left.w), (100, -50, 481));
        assert_eq!((right.x, right.y, right.w), (1340, -50, 480));
    }

    #[test]
    fn the_source_lines_up_and_stays_in_the_picture() {
        // 343 at 125% is 428.75 pixels, drawn as 429; at 110% 377.3, as 377.
        for (scale, high) in [(1.0, 343), (1.25, 429), (1.1, 377), (1.7, 583), (2.0, 686)] {
            let picture = ((2048.0 * scale as f32).round() as i32, high);
            for tile in [Tile::column(556.0, 1492.0, 343), Tile::column(1567.3, 2048.0, 343), Tile::column(0.0, 2048.0, 343)] {
                let (x, y, w, h) = tile.source(scale, picture);
                assert!(x >= 0.0 && y >= 0.0 && x + w <= f64::from(picture.0) && y + h <= f64::from(picture.1), "{scale} {tile:?}");
                assert!((x - f64::from(tile.x) * scale).abs() < 0.01 && (w - f64::from(tile.w) * scale).abs() <= 0.5, "{scale} {tile:?}");
                assert!((h - f64::from(picture.1)).abs() <= 0.5);
            }
        }
        assert_eq!(Tile::column(556.0, 1492.0, 343).source(1.25, (2560, 429)), (695.0, 0.0, 1170.0, 428.75));
        // Nonsense still gives a part of the picture.
        assert_eq!(Tile { x: 9999, y: -5, w: 1, h: 1 }.source(1.0, (100, 50)), (99.0, 0.0, 1.0, 1.0));
    }
}
