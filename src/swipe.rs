//! Swipe typing: which words a finger's path over the letters could mean.
//!
//! Every dictionary word has an ideal path, straight from letter to letter.
//! Words that start and end near where the finger did are compared with the
//! path it drew, and the closest win, weighed against how common they are.
//! It has no Wayland code, so it can be tested directly.
//!
//! Positions are in keys, not pixels: 1.0 is the distance to the next key.

pub type Point = (f32, f32);

/// Points a path is resampled to before comparing.
const SAMPLES: usize = 40;
/// How many samples the finger may run ahead of the ideal path or behind it.
const BAND: usize = 7;
/// How far from a word's first and last letter the finger may start and end.
const REACH: f32 = 1.4;
/// How much a path off by one key counts against a word, next to the
/// natural logarithm of how often the word is used.
const FIT: f32 = 26.0;
/// The same for where it starts and ends: people aim there.
const ENDS: f32 = 3.0;

/// Where the letters are. A layout may lack some.
#[derive(Default)]
pub struct Letters {
    latin: [Option<Point>; 26],
    /// "ü", "é", or another alphabet.
    others: Vec<(char, Point)>,
}

impl Letters {
    pub fn set(&mut self, letter: char, at: Point) {
        if letter.is_ascii_lowercase() {
            self.latin[letter as usize - 'a' as usize] = Some(at);
        } else {
            self.others.push((letter, at));
        }
    }

    fn at(&self, letter: char) -> Option<Point> {
        if letter.is_ascii_lowercase() {
            return self.latin[letter as usize - 'a' as usize];
        }
        self.others.iter().find(|(other, _)| *other == letter).map(|(_, at)| *at)
    }

    /// Straight lines through a word's letters, a double letter once.
    /// `None` if one isn't on the keyboard.
    fn path(&self, word: &str, path: &mut Vec<Point>) -> Option<()> {
        path.clear();
        for letter in word.chars() {
            let at = self.at(letter)?;
            if path.last() != Some(&at) {
                path.push(at);
            }
        }
        Some(())
    }
}

/// The words `path` could mean, best first: each its index in `words` and its
/// score. `words` are each a word in lowercase without accents and how it is written: a
/// finger may go to "ü" or to "u" for "über". `weight` is the logarithm of how likely one is.
pub fn rank<'a>(
    path: &[Point],
    letters: &Letters,
    words: impl Iterator<Item = (&'a str, &'a str)>,
    weight: impl Fn(usize) -> f32,
    limit: usize,
) -> Vec<(usize, f32)> {
    let (Some(&start), Some(&end)) = (path.first(), path.last()) else { return Vec::new() };
    let drawn_length = length(path);
    let drawn = resample(path, drawn_length);
    let mut ideal = Vec::new();
    let mut found: Vec<(usize, f32)> = Vec::new();
    let mut fit = |word: &str| -> Option<f32> {
        let (first, last) = (letters.at(word.chars().next()?)?, letters.at(word.chars().next_back()?)?);
        let (off_start, off_end) = (distance(start, first), distance(end, last));
        if off_start > REACH || off_end > REACH || letters.path(word, &mut ideal).is_none() || ideal.len() < 2 {
            return None;
        }
        let ideal_length = length(&ideal);
        // Corners get cut and lines wobble, but not by this much.
        if (ideal_length - drawn_length).abs() > 1.5 + 0.3 * ideal_length {
            return None;
        }
        Some(mismatch(&drawn, &resample(&ideal, ideal_length)) * FIT + (off_start * off_start + off_end * off_end) * ENDS)
    };
    for (i, (word, written)) in words.enumerate() {
        let mut off = fit(word);
        if !letters.others.is_empty()
            && !written.is_ascii()
            && let Some(other) = fit(&crate::language::lower(written))
        {
            off = Some(off.map_or(other, |off| off.min(other)));
        }
        if let Some(off) = off {
            found.push((i, weight(i) - off));
        }
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    found.truncate(limit);
    found
}

fn distance(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn length(path: &[Point]) -> f32 {
    path.windows(2).map(|p| distance(p[0], p[1])).sum()
}

/// `SAMPLES` points at equal distances along a path.
fn resample(path: &[Point], length: f32) -> [Point; SAMPLES] {
    let mut out = [path[0]; SAMPLES];
    let step = length / (SAMPLES - 1) as f32;
    let (mut segment, mut walked) = (0, 0.0);
    for (i, point) in out.iter_mut().enumerate() {
        let target = step * i as f32;
        while segment + 2 < path.len() && walked + distance(path[segment], path[segment + 1]) < target {
            walked += distance(path[segment], path[segment + 1]);
            segment += 1;
        }
        let Some(&next) = path.get(segment + 1) else { break };
        let from = path[segment];
        let part = ((target - walked) / distance(from, next).max(1e-6)).clamp(0.0, 1.0);
        *point = (from.0 + (next.0 - from.0) * part, from.1 + (next.1 - from.1) * part);
    }
    out
}

/// The mean squared distance between two paths, each point against the best
/// one near its place on the other (dynamic time warping).
fn mismatch(a: &[Point; SAMPLES], b: &[Point; SAMPLES]) -> f32 {
    let mut above = [f32::INFINITY; SAMPLES + 1];
    above[0] = 0.0;
    for (i, &p) in a.iter().enumerate() {
        let mut row = [f32::INFINITY; SAMPLES + 1];
        for j in i.saturating_sub(BAND)..(i + BAND + 1).min(SAMPLES) {
            let d = (p.0 - b[j].0).powi(2) + (p.1 - b[j].1).powi(2);
            row[j + 1] = d + above[j].min(above[j + 1]).min(row[j]);
        }
        above = row;
    }
    above[SAMPLES] / SAMPLES as f32
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn qwerty() -> Letters {
        let mut letters = Letters::default();
        for (y, (indent, row)) in [(0.0, "qwertyuiop"), (0.25, "asdfghjkl"), (0.75, "zxcvbnm")].into_iter().enumerate() {
            for (x, letter) in row.chars().enumerate() {
                letters.set(letter, (indent + x as f32, y as f32));
            }
        }
        letters
    }

    fn dictionary() -> Vec<(String, f32)> {
        include_str!("../data/words.txt")
            .lines()
            .filter_map(|line| {
                let (word, count) = line.split_once(' ')?;
                Some((word.replace('\'', "").to_lowercase(), count.parse::<f32>().ok()?.ln()))
            })
            .collect()
    }

    /// Repeatable noise: roughly normal, with a spread of 1.
    pub struct Noise(pub u64);
    impl Noise {
        pub fn next(&mut self) -> f32 {
            (0..12)
                .map(|_| {
                    self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (self.0 >> 40) as f32 / (1u64 << 24) as f32
                })
                .sum::<f32>()
                - 6.0
        }
    }

    /// A hand's version of a word: letters missed by `miss` keys, corners
    /// cut, and a wobble on the way.
    pub fn draw(letters: &Letters, word: &str, miss: f32, noise: &mut Noise) -> Vec<Point> {
        let mut corners = Vec::new();
        letters.path(word, &mut corners).unwrap();
        for p in &mut corners {
            *p = (p.0 + noise.next() * miss, p.1 + noise.next() * miss);
        }
        let mut line: Vec<Point> = corners
            .windows(2)
            .flat_map(|p| {
                (0..12).map(move |i| i as f32 / 12.0).map(move |t| (p[0].0 + (p[1].0 - p[0].0) * t, p[0].1 + (p[1].1 - p[0].1) * t))
            })
            .collect();
        line.push(*corners.last().unwrap());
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

    /// The share of every `step`th of the `count` most common words that
    /// comes first, and that is among the first five.
    fn accuracy(miss: f32, count: usize, step: usize) -> (f32, f32) {
        let (letters, words) = (qwerty(), dictionary());
        let mut noise = Noise(7);
        let (mut first, mut shown, mut total) = (0, 0, 0);
        for (word, _) in words.iter().take(count).step_by(step).filter(|(w, _)| w.len() > 1) {
            let path = draw(&letters, word, miss, &mut noise);
            if path.len() < 2 {
                continue;
            }
            let ranked = rank(&path, &letters, words.iter().map(|w| (w.0.as_str(), w.0.as_str())), |i| words[i].1, 5);
            total += 1;
            first += usize::from(ranked.first().is_some_and(|&(i, _)| words[i].0 == *word));
            shown += usize::from(ranked.iter().any(|&(i, _)| words[i].0 == *word));
        }
        (first as f32 / total as f32, shown as f32 / total as f32)
    }

    #[test]
    fn sloppy_swipes_find_the_word() {
        let (first, shown) = accuracy(0.25, 3000, 40);
        assert!(first > 0.75 && shown > 0.93, "first {first}, among five {shown}");
    }

    #[test]
    fn nothing_matches_a_path_that_ends_off_the_letters() {
        let words = dictionary();
        let up = [(4.0, 0.0), (4.0, -1.0), (4.0, -3.0)];
        assert!(rank(&up, &qwerty(), words.iter().map(|w| (w.0.as_str(), w.0.as_str())), |i| words[i].1, 5).is_empty());
        assert!(rank(&[], &qwerty(), words.iter().map(|w| (w.0.as_str(), w.0.as_str())), |i| words[i].1, 5).is_empty());
    }

    #[test]
    fn letters_the_layout_lacks_are_skipped() {
        let mut letters = Letters::default();
        letters.set('t', (4.0, 0.0));
        letters.set('o', (8.0, 0.0));
        letters.set('é', (1.0, 0.0));
        let ranked = rank(&[(4.0, 0.0), (8.0, 0.0)], &letters, ["two", "to", "t"].map(|w| (w, w)).into_iter(), |_| 0.0, 5);
        assert_eq!(ranked.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn an_accented_letter_is_reached_on_its_key_or_the_plain_one() {
        let mut letters = qwerty();
        letters.set('ü', (10.0, 0.0));
        let words = [("fur", "für"), ("four", "four")];
        for u in [(6.0, 0.0), (10.0, 0.0)] {
            assert_eq!(rank(&[(3.25, 1.0), u, (3.0, 0.0)], &letters, words.into_iter(), |_| 0.0, 1)[0].0, 0, "{u:?}");
        }
        // Without that key, only the plain one.
        assert!(rank(&[(3.25, 1.0), (10.0, 0.0), (3.0, 0.0)], &qwerty(), words.into_iter().take(1), |_| 0.0, 1).is_empty());
    }
}
