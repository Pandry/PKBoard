//! The waves behind the keys while the microphone listens: what is heard, to
//! see. `shape` says how high they are where and when, `paint` turns that into
//! pixels, and `app/waves.rs` puts those on the screen. All they know of the
//! sound is how much of it is at which pitch, roughly.

mod paint;
mod shape;

pub use paint::paint;
pub use shape::Motion;
