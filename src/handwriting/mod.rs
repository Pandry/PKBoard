//! Reading handwritten words: pen strokes in, words out, best first.
//!
//! `straight` levels the line, it is drawn as a small picture (`picture`), a
//! neural network says which letters are where in it (`network`, `symbols`),
//! `decode` finds the words of a `dictionary` that explain that best, or
//! `spelled` what none has, and `phrase` the words that go together. A sign
//! `alone` has rules of its own. `ink` collects the strokes, wherever they come
//! from, `press` says what other keys do to them, `late` tells what still
//! belongs to the words before, and `queue` keeps what is typed in order while
//! they are read. There is no Wayland code here, so it can be tested directly.
//!
//! It also learns a person's handwriting. They write lines for that
//! (`practice`, `prompts`, `samples`), and `learning` makes a network of their
//! own from them (`gradient`, `teach`, `others`), if it is better (`verdict`),
//! and keeps it (`learned`). `wide` has the inner loops of all this.
//!
//! The network was trained by tools/handwriting/train.py on print and on
//! cursive. How well it reads each is in tools/handwriting/README.md.

mod alone;
mod decode;
mod dictionary;
mod gradient;
pub mod ink;
mod join;
pub mod late;
mod learned;
pub mod learning;
mod line;
pub mod marks;
mod network;
mod others;
pub mod phrase;
mod picture;
mod pieces;
pub mod practice;
pub mod press;
pub mod prompts;
pub mod queue;
pub mod samples;
mod spelled;
mod straight;
mod symbols;
mod teach;
pub mod threads;
mod verdict;
mod wide;

pub use decode::Reading;
pub use dictionary::{Candidate, Dictionary, USE};
pub use picture::Stroke;

/// The pane to write on: its layout file's name.
pub const PANE: &str = "handwriting";

/// Whether a pane is one to write on.
pub fn is_pane(name: &str) -> bool {
    name == PANE || name == practice::PANE
}

/// The trained network, built into the program: 1.1 MB.
static MODEL: &[u8] = include_bytes!("../../data/handwriting.bin");

pub struct Reader {
    network: network::Network,
}

impl Reader {
    /// `None` if the built-in model is damaged.
    pub fn new() -> Option<Reader> {
        Reader::load(MODEL)
    }

    pub fn load(model: &[u8]) -> Option<Reader> {
        Some(Reader { network: network::Network::load(model, picture::CHANNELS, symbols::CLASSES)? })
    }

    /// Which letters the strokes could be. `None` without any strokes.
    pub fn read(&self, strokes: &[Stroke]) -> Option<Reading> {
        let picture = picture::draw(&straight::straight(strokes))?;
        Some(Reading::new(&self.network.run(&picture)))
    }
}

#[cfg(test)]
pub mod tests;
