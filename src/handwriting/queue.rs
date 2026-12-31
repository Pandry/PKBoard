//! Words that are being read in the background, and what was typed after them.
//!
//! Reading takes a moment, and the keyboard doesn't wait for it. So that
//! everything still comes out in order, keys pressed meanwhile and more
//! words wait here for their turn.

use std::collections::VecDeque;

use super::Stroke;
use crate::layout::Key;

/// Something to type in its turn.
#[derive(Debug, PartialEq)]
pub enum Later {
    /// `capital`: Shift was on for the first word. `letter`: see
    /// `phrase::Sample`.
    Words { strokes: Vec<Stroke>, letter: Option<f32>, capital: bool },
    /// `right`: clicked with the right button.
    Key { key: Key, right: bool },
}

/// The words being read.
struct Started {
    id: u32,
    strokes: Vec<Stroke>,
}

#[derive(Default)]
pub struct Queue {
    started: Option<Started>,
    waiting: VecDeque<Later>,
    last_id: u32,
}

impl Queue {
    /// Whether what is typed now has to wait.
    pub fn is_busy(&self) -> bool {
        self.started.is_some()
    }

    pub fn push(&mut self, later: Later) {
        self.waiting.push_back(later);
    }

    /// What to do now, if nothing is being read.
    pub fn next(&mut self) -> Option<Later> {
        if self.is_busy() { None } else { self.waiting.pop_front() }
    }

    /// `strokes` are being read. What to call `finish` with.
    pub fn start(&mut self, strokes: Vec<Stroke>) -> u32 {
        self.last_id = self.last_id.wrapping_add(1);
        self.started = Some(Started { id: self.last_id, strokes });
        self.last_id
    }

    /// They have been read. Whether anyone still wants to know.
    pub fn finish(&mut self, id: u32) -> bool {
        self.started.take_if(|started| started.id == id).is_some()
    }

    /// Give up on all of it.
    pub fn clear(&mut self) {
        self.started = None;
        self.waiting.clear();
    }

    /// All the strokes that aren't typed yet.
    pub fn strokes(&self) -> impl Iterator<Item = &Stroke> {
        let waiting = self.waiting.iter().filter_map(|later| if let Later::Words { strokes, .. } = later { Some(strokes) } else { None });
        self.started.iter().map(|started| &started.strokes).chain(waiting).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::ESC;

    fn words(x: f32) -> Later {
        Later::Words { strokes: vec![vec![(x, 0.0)]], letter: None, capital: false }
    }

    fn start(queue: &mut Queue) -> u32 {
        let Some(Later::Words { strokes, .. }) = queue.next() else { panic!("no words") };
        queue.start(strokes)
    }

    #[test]
    fn everything_waits_for_its_turn() {
        let mut queue = Queue::default();
        let key = || Later::Key { key: ESC, right: false };
        queue.push(words(1.0));
        let first = start(&mut queue);
        queue.push(key());
        queue.push(words(2.0));
        queue.push(key());
        assert!(queue.is_busy() && queue.next().is_none());
        assert_eq!(queue.strokes().map(|stroke| stroke[0].0).collect::<Vec<_>>(), [1.0, 2.0]);
        assert!(queue.finish(first));
        assert_eq!(queue.next(), Some(key()));
        let second = start(&mut queue);
        assert!(queue.next().is_none());
        assert!(!queue.finish(first), "an old answer");
        assert!(queue.finish(second));
        assert_eq!((queue.next(), queue.next()), (Some(key()), None));
    }

    #[test]
    fn nobody_waits_for_what_was_given_up() {
        let mut queue = Queue::default();
        queue.push(words(1.0));
        let id = start(&mut queue);
        queue.push(Later::Key { key: ESC, right: false });
        queue.clear();
        assert!(!queue.is_busy() && queue.next().is_none() && queue.strokes().next().is_none());
        queue.push(words(2.0));
        let next = start(&mut queue);
        assert!(!queue.finish(id) && queue.finish(next));
    }
}
