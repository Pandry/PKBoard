//! The picture of a line of words that the network reads: where the pen went, and in
//! which direction. Must match `render` in tools/handwriting/picture.py.

use super::network::Grid;

pub type Stroke = Vec<(f32, f32)>;

/// Where the ink is, and how much of it goes right, left, down and up.
pub const CHANNELS: usize = 5;
const HEIGHT: usize = 40;
const MAX_WIDTH: usize = 1600;
/// The spread of the ink above and below its middle, in the picture.
const SPREAD: f32 = 6.0;
/// The picture's largest size for a dash: no letter shows how large it is.
const FLAT: f32 = 30.0;

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// How wide and high ink is, if there is any.
pub fn size<'a>(mut points: impl Iterator<Item = &'a (f32, f32)>) -> Option<(f32, f32)> {
    let &(x, y) = points.next()?;
    let (left, right, top, bottom) =
        points.fold((x, x, y, y), |(left, right, top, bottom), &(x, y)| (left.min(x), right.max(x), top.min(y), bottom.max(y)));
    Some((right - left, bottom - top))
}

/// Whether a stroke is flat, and goes one way only, unlike a row of letters.
pub fn is_dash(stroke: &Stroke) -> bool {
    let length = || stroke.windows(2).map(|l| distance(l[0], l[1])).sum::<f32>();
    size(stroke.iter()).is_some_and(|(wide, tall)| tall < 0.3 * wide && length() < 1.3 * wide)
}

/// How strokes are scaled and moved into the picture, and its width.
struct Fit {
    scale: f32,
    left: f32,
    top: f32,
    width: usize,
}

/// Any size of writing comes out the same: by the spread of its ink rather
/// than its height, so that "one" and "fly" have letters of similar size.
fn fit(strokes: &[Stroke]) -> Option<Fit> {
    let points = || strokes.iter().flatten();
    if points().next().is_none() || points().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return None;
    }
    let low = points().fold((f32::MAX, f32::MAX), |low, p| (low.0.min(p.0), low.1.min(p.1)));
    let high = points().fold((f32::MIN, f32::MIN), |high, p| (high.0.max(p.0), high.1.max(p.1)));
    let (wide, tall) = (high.0 - low.0, high.1 - low.1);
    // Each line counts at its middle, by its length.
    let lines = || strokes.iter().flat_map(|s| s.windows(2)).map(|l| (distance(l[0], l[1]), (l[0].1 + l[1].1) / 2.0));
    let length: f32 = lines().map(|(d, _)| d).sum();
    let total = length.max(1e-3);
    let mean = if length > 1e-3 { lines().map(|(d, y)| d * y).sum::<f32>() / total } else { (low.1 + high.1) / 2.0 };
    let spread = (lines().map(|(d, y)| d * (y - mean).powi(2)).sum::<f32>() / total).sqrt();
    let mut scale = (SPREAD / spread.max(1e-3)).min((HEIGHT - 3) as f32 / tall.max(1e-3)).min((MAX_WIDTH - 6) as f32 / wide.max(1e-3));
    let written = || strokes.iter().filter(|stroke| !stroke.is_empty());
    if written().all(is_dash) {
        scale = scale.min(FLAT / written().filter_map(|stroke| Some(size(stroke.iter())?.0)).fold(1e-3, f32::max));
    } else if spread < 1e-3 {
        scale = scale.min(FLAT / wide.max(tall).max(1e-3));
    }
    // The ink's weight in the middle, unless its ends would stick out.
    let top = (HEIGHT as f32 / 2.0 - mean * scale).max((HEIGHT - 2) as f32 - high.1 * scale).min(1.0 - low.1 * scale);
    let width = ((wide * scale).ceil() as usize + 6).min(MAX_WIDTH).next_multiple_of(4);
    Some(Fit { scale, left: 3.0 - low.0 * scale, top, width })
}

pub fn draw(strokes: &[Stroke]) -> Option<Grid> {
    let fit = fit(strokes)?;
    let mut picture = Grid::new(CHANNELS, HEIGHT, fit.width);
    for stroke in strokes {
        let line = simplify(stroke.iter().map(|p| (p.0 * fit.scale + fit.left, p.1 * fit.scale + fit.top)));
        let Some(&first) = line.first() else { continue };
        if line.windows(2).map(|l| distance(l[0], l[1])).sum::<f32>() < 1.0 {
            dab(&mut picture, first, [1.0, 0.0, 0.0, 0.0, 0.0]);
            continue;
        }
        for l in line.windows(2) {
            let (a, b, length) = (l[0], l[1], distance(l[0], l[1]));
            if length <= 0.0 {
                continue;
            }
            let n = (length / 0.5).ceil();
            let (right, down) = ((b.0 - a.0) / length, (b.1 - a.1) / length);
            let ink = [1.0, right.max(0.0), (-right).max(0.0), down.max(0.0), (-down).max(0.0)].map(|part| part * length / n);
            for i in 0..n as usize {
                let t = (i as f32 + 0.5) / n;
                dab(&mut picture, (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), ink);
            }
        }
    }
    picture.data.iter_mut().for_each(|ink| *ink = ink.min(1.0));
    Some(picture)
}

/// Without points so close to the last that they say little of the direction.
fn simplify(points: impl Iterator<Item = (f32, f32)>) -> Stroke {
    let mut kept: Stroke = Vec::new();
    let mut skipped = None;
    for p in points {
        if kept.last().is_none_or(|last| (p.0 - last.0).abs() + (p.1 - last.1).abs() >= 1.5) {
            kept.push(p);
            skipped = None;
        } else {
            skipped = Some(p);
        }
    }
    kept.extend(skipped);
    kept
}

/// Put `ink` at a point, shared between the four pixels around it.
fn dab(picture: &mut Grid, at: (f32, f32), ink: [f32; CHANNELS]) {
    let (width, height) = (picture.width, picture.height);
    let x = at.0.clamp(0.0, (width - 1) as f32);
    let y = at.1.clamp(0.0, (height - 1) as f32);
    let (left, top) = (x as usize, y as usize);
    let (fx, fy) = (x - left as f32, y - top as f32);
    for (dx, dy, part) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        if left + dx < width && top + dy < height {
            for (channel, ink) in ink.iter().enumerate() {
                picture.row_mut(channel, top + dy)[left + dx] += ink * part;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_place_dont_matter() {
        let word: Vec<Stroke> = vec![vec![(0.0, 0.0), (4.0, 20.0), (12.0, 3.0)], vec![(15.0, 10.0), (25.0, 12.0)]];
        let moved: Vec<Stroke> = word.iter().map(|s| s.iter().map(|p| (p.0 * 7.0 + 300.0, p.1 * 7.0 + 90.0)).collect()).collect();
        let (a, b) = (draw(&word).unwrap(), draw(&moved).unwrap());
        assert_eq!(a.width, b.width);
        assert!(a.data.iter().zip(&b.data).all(|(a, b)| (a - b).abs() < 0.01));
    }

    #[test]
    fn it_is_the_picture_the_network_was_trained_with() {
        let numbers = |text: &str| -> Vec<f32> { text.split(' ').map(|n| n.parse().unwrap()).collect() };
        let same = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02);
        let text = include_str!("../../tests/pictures.txt");
        let samples: Vec<&str> = text.split("word ").skip(1).collect();
        assert!(samples.len() >= 4);
        for sample in samples {
            let mut lines = sample.lines();
            let word = lines.next().unwrap();
            let strokes: Vec<Stroke> = lines
                .by_ref()
                .take_while(|line| !line.starts_with("width"))
                .map(|line| line.split(' ').map(|p| p.split_once(',').unwrap()).map(|(x, y)| (numbers(x)[0], numbers(y)[0])).collect())
                .collect();
            let picture = draw(&strokes).unwrap();
            for channel in 0..CHANNELS {
                let rows: Vec<f32> = (0..HEIGHT).map(|y| picture.row(channel, y).iter().sum()).collect();
                let columns: Vec<f32> = (0..picture.width).map(|x| (0..HEIGHT).map(|y| picture.row(channel, y)[x]).sum()).collect();
                let expected = |name, line: Option<&str>| numbers(line.unwrap().strip_prefix(name).unwrap());
                assert!(same(&rows, &expected("rows ", lines.next())), "{word}, rows of {channel}");
                assert!(same(&columns, &expected("columns ", lines.next())), "{word}, columns of {channel}");
            }
        }
    }

    #[test]
    fn only_dashes_are_drawn_small() {
        let dash = |x: f32| vec![(x, 0.0), (x + 30.0, 1.0)];
        let digit = |x: f32| vec![(x, -5.0), (x + 1.0, 0.0), (x + 1.0, 5.0)];
        let width = |ink: &[Stroke]| draw(ink).unwrap().width;
        assert!(width(&[dash(0.0)]) < 50 && width(&[dash(0.0), dash(100.0)]) < 150);
        // With something tall it is as large as in a word.
        assert!(width(&[digit(0.0), dash(20.0), digit(100.0)]) > 200);
    }

    #[test]
    fn odd_ink_is_drawn_or_refused() {
        assert!(draw(&[]).is_none());
        assert!(draw(&[vec![]]).is_none());
        assert!(draw(&[vec![(f32::NAN, 1.0)]]).is_none());
        for ink in [
            vec![(5.0, 5.0)],
            vec![(5.0, 5.0), (5.0, 5.0)],
            vec![(0.0, 0.0), (1e9, 0.0)],
            vec![(0.0, -1e9), (0.0, 1e9)],
            vec![(0.0, 0.0), (0.0, 1e-9)],
        ] {
            let picture = draw(&[ink, vec![]]).unwrap();
            assert!(picture.width <= MAX_WIDTH && picture.data.iter().all(|p| p.is_finite()));
            assert!(picture.data.iter().sum::<f32>() > 0.5);
        }
    }
}
