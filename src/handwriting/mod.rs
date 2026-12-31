//! Reading handwritten words: pen strokes in, words out, best first.
//!
//! The strokes are drawn as a small picture (`picture`), a neural network
//! says which letters are where in it (`network`), and `decode` finds the
//! dictionary words that explain that best. `gaps` finds where one word may end
//! and the next begin, and `phrase` reads them together. `ink` collects the
//! strokes, wherever they come from, `press` says what other keys do to them,
//! and `queue` keeps what is typed in order while they are read. There is no
//! Wayland code here, so it can be tested directly.
//!
//! The network was trained by tools/handwriting/train.py on print and on
//! cursive. How well it reads each is in tools/handwriting/README.md.

mod decode;
mod gaps;
pub mod ink;
pub mod late;
pub mod marks;
mod network;
pub mod phrase;
mod picture;
pub mod press;
pub mod queue;
pub mod threads;

pub use decode::{Candidate, Reading, USE};
pub use picture::Stroke;

/// The pane to write on: its layout file's name.
pub const PANE: &str = "handwriting";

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
        Some(Reader { network: network::Network::load(model, picture::CHANNELS, decode::CLASSES)? })
    }

    /// Which letters the strokes could be. `None` without any strokes.
    pub fn read(&self, strokes: &[Stroke]) -> Option<Reading> {
        let picture = picture::draw(strokes)?;
        Some(Reading::new(&self.network.run(picture)))
    }
}

#[cfg(test)]
pub mod tests;
