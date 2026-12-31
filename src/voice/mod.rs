//! Voice typing: what is said is recognised on this computer and typed.
//!
//! The keyboard starts itself once more as a `worker`, which has the microphone
//! and the recogniser and answers with text (`wire`, `link`). Whatever goes
//! wrong in there, the keyboard goes on. `dictation` knows what is going on and
//! what to do next. The recognisers are behind `engine`; the files they need
//! come from `store`. The typing itself is in `app/voice.rs`.

mod activity;
mod balance;
mod bands;
mod dictation;
mod download;
mod engine;
mod fetch;
mod helper;
mod levels;
mod link;
mod microphone;
mod scripted;
mod store;
mod tinyasr;
mod trouble;
mod wire;
mod worker;

pub use dictation::{Dictation, Order, Strip};
pub use engine::{engines, find};
pub use fetch::Fetch;
pub use link::Link;
pub use store::{Store, delete, size};
pub use wire::{Asked, Said};
pub use worker::{OPTION as WORKER_OPTION, run as run_worker};

use trouble::Trouble;

/// What the threads tell the keyboard.
pub enum News {
    /// The files came a bit further, in bytes, or they are all there.
    Fetching {
        done: u64,
        total: u64,
    },
    Fetched(Result<(), Trouble>),
    /// The worker that `Link::id` names said something.
    Said {
        id: u32,
        said: Said,
    },
}
