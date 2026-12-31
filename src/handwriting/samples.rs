//! The lines that somebody wrote to teach the keyboard their handwriting, as
//! a file: text in the format of tools/handwriting/samples.py, so that those
//! tools read it too.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use super::{Stroke, symbols};
use crate::config::write_atomic;

/// The first line of the file. The tools see a comment in it.
const VERSION: &str = "# PKBoard handwriting practice 1";
/// Far more than anybody writes: whatever the file has beyond is damage.
const MAX_BYTES: u64 = 4_000_000;
const MAX_LINES: usize = 200;
pub const MAX_STROKES: usize = 500;
const MAX_POINTS: usize = 8000;
const MAX_POSITION: f32 = 100_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub text: String,
    pub strokes: Vec<Stroke>,
}

#[derive(Default)]
pub struct Samples {
    lines: Vec<Sample>,
}

impl Samples {
    /// None if there is no file, or nothing in it makes sense.
    pub fn load(path: &Path) -> Samples {
        let mut text = Vec::new();
        let read = File::open(path).and_then(|file| file.take(MAX_BYTES).read_to_end(&mut text));
        if read.is_err() { Samples::default() } else { Samples::parse(&String::from_utf8_lossy(&text)) }
    }

    /// Only the user can read what they wrote.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        write_atomic(path, self.print())
    }

    /// What is damaged is left out, and the rest kept.
    fn parse(text: &str) -> Samples {
        let mut samples = Samples::default();
        let mut lines = text.lines();
        if lines.next() != Some(VERSION) {
            return samples;
        }
        let mut current: Option<Sample> = None;
        for line in lines {
            if let Some(text) = line.strip_prefix("word ") {
                samples.lines.extend(current.take().filter(Sample::is_sound));
                if samples.lines.len() >= MAX_LINES {
                    return samples;
                }
                current = Some(Sample { text: text.into(), strokes: Vec::new() });
            } else if let Some(sample) = &mut current
                && !line.is_empty()
            {
                match stroke(line) {
                    Some(stroke) => sample.strokes.push(stroke),
                    None => current = None,
                }
            }
        }
        samples.lines.extend(current.filter(Sample::is_sound));
        samples
    }

    pub fn print(&self) -> String {
        let mut out = format!("{VERSION}\n");
        for sample in &self.lines {
            let _ = writeln!(out, "word {}", sample.text);
            for stroke in &sample.strokes {
                let points: Vec<String> = stroke.iter().map(|(x, y)| format!("{},{}", tenths(*x), tenths(*y))).collect();
                let _ = writeln!(out, "{}", points.join(" "));
            }
        }
        out
    }

    /// Keep `strokes` as what this person writes for `text`, in place of what
    /// they wrote for it before. Whether that is possible.
    pub fn put(&mut self, text: &str, strokes: Vec<Stroke>) -> bool {
        let sample = Sample { text: text.into(), strokes };
        if !sample.is_sound() {
            return false;
        }
        match self.lines.iter().position(|before| before.text == text) {
            Some(i) => self.lines[i] = sample,
            None if self.lines.len() < MAX_LINES => self.lines.push(sample),
            None => return false,
        }
        true
    }

    pub fn has(&self, text: &str) -> bool {
        self.lines.iter().any(|sample| sample.text == text)
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// In the order in which they were first written.
    pub fn iter(&self) -> impl Iterator<Item = &Sample> {
        self.lines.iter()
    }
}

impl Sample {
    fn is_sound(&self) -> bool {
        let points = || self.strokes.iter().flatten();
        let letters = self.text.chars().count();
        (1..=100).contains(&letters)
            && symbols::classes(&self.text).len() == letters
            && (1..=MAX_STROKES).contains(&self.strokes.len())
            && self.strokes.iter().all(|stroke| !stroke.is_empty())
            && points().count() <= MAX_POINTS
            && points().all(|(x, y)| x.abs() <= MAX_POSITION && y.abs() <= MAX_POSITION)
    }
}

/// "x,y x,y", or `None` if any of it is something else.
fn stroke(line: &str) -> Option<Stroke> {
    line.split(' ').map(|point| point.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))).collect()
}

/// A tenth of a pixel is exact enough.
fn tenths(n: f32) -> f32 {
    (n * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn samples() -> Samples {
        let mut samples = Samples::default();
        assert!(samples.put("Perché no?", vec![vec![(1.0, 2.0), (3.5, -4.0)], vec![(0.0, 0.1)]]));
        assert!(samples.put("3x + 5 = 20", vec![vec![(7.0, 8.0)]]));
        samples
    }

    #[test]
    fn what_is_saved_comes_back_and_is_private() {
        let folder = super::super::tests::folder("practice");
        let path = folder.join("new/practice.txt");
        samples().save(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Samples::load(&path).lines, samples().lines);
        assert_eq!(Samples::load(&folder.join("none")).len(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_line_written_again_replaces_the_first() {
        let mut samples = samples();
        assert!(samples.put("Perché no?", vec![vec![(9.0, 9.0)]]));
        assert_eq!(samples.len(), 2);
        assert_eq!(samples.iter().next().unwrap().strokes, [[(9.0, 9.0)]]);
        // Nor does anything get in that wouldn't be read again.
        for (text, ink) in [
            ("", vec![vec![(1.0, 1.0)]]),
            ("ж", vec![vec![(1.0, 1.0)]]),
            ("a", vec![]),
            ("a", vec![vec![]]),
            ("a", vec![vec![(f32::NAN, 0.0)]]),
        ] {
            assert!(!samples.put(text, ink));
        }
        assert_eq!(samples.len(), 2);
    }

    #[test]
    fn damage_costs_no_more_than_what_it_hit() {
        let good = samples().print();
        assert_eq!(Samples::parse(&good).len(), 2);
        assert_eq!(Samples::parse(&good.replace("3.5", "3.x")).len(), 1);
        assert_eq!(Samples::parse(&good.replace("3.5", "NaN")).len(), 1);
        assert_eq!(Samples::parse(&good.replace("3.5", "1e30")).len(), 1);
        assert_eq!(Samples::parse(&good.replace("practice 1", "practice 2")).len(), 0);
        for cut in 0..good.len() {
            assert!(Samples::parse(&String::from_utf8_lossy(&good.as_bytes()[..cut])).len() <= 2);
        }
        let endless = format!("{VERSION}\n{}", "word a\n1,1\n".repeat(10_000));
        assert_eq!(Samples::parse(&endless).len(), MAX_LINES);
        assert_eq!(Samples::parse(&format!("{VERSION}\nword a\n{}", "1,1 ".repeat(9000).trim())).len(), 0);
    }

    #[test]
    fn a_huge_file_is_not_read_to_its_end() {
        let folder = super::super::tests::folder("huge-practice");
        let path = folder.join("practice.txt");
        std::fs::File::create(&path).unwrap().set_len(1 << 40).unwrap();
        let begun = std::time::Instant::now();
        assert_eq!(Samples::load(&path).len(), 0);
        assert!(begun.elapsed().as_secs() < 5);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
