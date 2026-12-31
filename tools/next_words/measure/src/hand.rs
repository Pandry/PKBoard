//! A hand's version of a word, as in the tests of src/swipe.rs.

use crate::swipe::{Letters, Point};

const ROWS: [(f32, &str); 3] = [(0.0, "qwertyuiop"), (0.25, "asdfghjkl"), (0.75, "zxcvbnm")];

pub fn qwerty() -> Letters {
    let mut letters = Letters::default();
    for (letter, at) in places() {
        letters.set(letter, at);
    }
    letters
}

fn places() -> impl Iterator<Item = (char, Point)> {
    ROWS.iter().zip(0..).flat_map(|((indent, row), y)| row.chars().zip(0..).map(move |(letter, x)| (letter, (indent + x as f32, y as f32))))
}

/// Repeatable noise: roughly normal, with a spread of 1.
pub struct Noise(pub u64);

impl Noise {
    /// From 0 to 1, evenly.
    pub fn even(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn next(&mut self) -> f32 {
        (0..12).map(|_| self.even()).sum::<f32>() - 6.0
    }
}

/// Letters missed by `miss` keys, corners cut, and a wobble on the way.
pub fn draw(word: &str, miss: f32, noise: &mut Noise) -> Vec<Point> {
    let mut corners: Vec<Point> = Vec::new();
    for letter in word.chars() {
        if let Some((_, at)) = places().find(|(other, _)| *other == letter)
            && corners.last() != Some(&at)
        {
            corners.push(at);
        }
    }
    for p in &mut corners {
        *p = (p.0 + noise.next() * miss, p.1 + noise.next() * miss);
    }
    let steps = |p: &[Point]| {
        let (a, b) = (p[0], p[1]);
        (0..12).map(move |i| i as f32 / 12.0).map(move |t| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t))
    };
    let mut line: Vec<Point> = corners.windows(2).flat_map(steps).collect();
    line.extend(corners.last());
    let sharp = line.clone();
    for i in 0..line.len() {
        let near = &sharp[i.saturating_sub(2)..(i + 3).min(sharp.len())];
        let n = near.len() as f32;
        line[i] = (
            near.iter().map(|p| p.0).sum::<f32>() / n + noise.next() * 0.04,
            near.iter().map(|p| p.1).sum::<f32>() / n + noise.next() * 0.04,
        );
    }
    line
}
