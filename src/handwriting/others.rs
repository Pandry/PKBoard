//! Lines of writing by the people whose writing the network was trained on,
//! for it not to forget them while it learns somebody else's. Made by
//! tools/handwriting/others.py, credited in data/LICENSES.

use super::Stroke;
use super::teach::Lesson;

static LINES: &[u8] = include_bytes!("../../data/handwriting-others.bin");
/// Of these, so many at the end are to check with that it didn't forget.
const CHECK: usize = 40;
/// Starts a step that doesn't fit into half a byte each way.
const FAR: u8 = 0x80;

/// The lines to learn with, and those to check with.
pub fn lessons() -> (Vec<Lesson>, Vec<Lesson>) {
    let mut all: Vec<Lesson> = read(LINES).iter().map(|(text, strokes)| Lesson::new(text, strokes)).collect();
    let check = all.split_off(all.len().saturating_sub(CHECK));
    (all, check)
}

/// For each line the length of its text in bytes and the text, and how many
/// strokes; for each of those how many points (u16), where it starts (two
/// i16), and how far it is from each point to the next: right in the upper half
/// of a byte and down in the lower, or if that is too far, 0x80 and two i8.
fn read(mut bytes: &[u8]) -> Vec<(&str, Vec<Stroke>)> {
    let mut lines = Vec::new();
    while !bytes.is_empty() {
        let Some(line) = line(&mut bytes) else { break };
        lines.push(line);
    }
    lines
}

fn line<'a>(bytes: &mut &'a [u8]) -> Option<(&'a str, Vec<Stroke>)> {
    let length = *bytes.split_off_first()?;
    let text = std::str::from_utf8(bytes.split_off(..usize::from(length))?).ok()?;
    let count = *bytes.split_off_first()?;
    let strokes = (0..count).map(|_| stroke(bytes)).collect::<Option<_>>()?;
    Some((text, strokes))
}

fn stroke(bytes: &mut &[u8]) -> Option<Stroke> {
    let mut number = || bytes.split_off(..2)?.try_into().ok().map(i16::from_le_bytes);
    let (count, mut x, mut y) = (number()? as u16, f32::from(number()?), f32::from(number()?));
    let mut stroke = vec![(x, y)];
    for _ in 1..count.max(1) {
        let (right, down) = match *bytes.split_off_first()? {
            FAR => (*bytes.split_off_first()? as i8, *bytes.split_off_first()? as i8),
            // Shifted right again, each half keeps its sign.
            step => (step as i8 >> 4, (step << 4) as i8 >> 4),
        };
        x += f32::from(right);
        y += f32::from(down);
        stroke.push((x, y));
    }
    Some(stroke)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_lines_are_whole() {
        let lines = read(LINES);
        assert_eq!(lines.len(), 340);
        for (text, strokes) in &lines {
            assert_eq!(super::super::symbols::classes(text).len(), text.chars().count(), "{text}");
            assert!(!strokes.is_empty());
        }
        let (learn, check) = lessons();
        assert_eq!((learn.len(), check.len()), (300, CHECK));
    }

    #[test]
    fn a_line_is_read_as_written() {
        let bytes = [2, b'h', b'i', 2, 3, 0, 5, 0, 254, 255, 0x3D, FAR, 9, 253, 1, 0, 1, 0, 1, 0];
        assert_eq!(read(&bytes), [("hi", vec![vec![(5.0, -2.0), (8.0, -5.0), (17.0, -8.0)], vec![(1.0, 1.0)]])]);
        for cut in 0..bytes.len() {
            assert!(read(&bytes[..cut]).is_empty());
        }
    }
}
