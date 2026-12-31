//! An engine for tests/smoke.py, which goes through everything the real ones
//! do. It hears no speech: the sound is text, one letter per sample, and its
//! lines say what to answer. Only `PKBOARD_TEST_VOICE` lets it in.

use std::path::Path;

use super::engine::{Engine, Heard, Pack, Recognizer};

/// Whether the tests ask for it.
pub fn wanted() -> bool {
    std::env::var_os("PKBOARD_TEST_VOICE").is_some()
}

pub struct Scripted;

/// "Not speech.\n", packed. The tests have it too.
const PACK: Pack = Pack {
    name: "scripted.txt",
    url: "https://voice.invalid/scripted.txt.gz",
    size: 32,
    unpacked: 12,
    sha256: "3744d23d77a981c1b93f6437d6c9c83820562a5bb62f56dab26d7202526b7a54",
    unpacked_sha256: "3a6c4848083899fe96cfc15eca78b3f893d3497f96e021283b5733a69b5b66f3",
};

const CONTENT: &str = "Not speech.\n";

impl Engine for Scripted {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn title(&self) -> &'static str {
        "Scripted (for tests)"
    }

    fn knows(&self, _language: &str) -> bool {
        true
    }

    fn packs(&self, _languages: &[&str]) -> Vec<Pack> {
        vec![PACK]
    }

    fn load(&self, folder: &Path, _languages: &[&str]) -> Result<Box<dyn Recognizer>, String> {
        let there = std::fs::read_to_string(folder.join(PACK.name)).map_err(|err| err.to_string())?;
        if there == CONTENT { Ok(Box::new(Reader::default())) } else { Err("not the right file".into()) }
    }
}

/// Reads lines: "soon TEXT", "final TEXT", "later TEXT" (final once asked to
/// finish), "language it" and "panic".
#[derive(Default)]
struct Reader {
    line: String,
    later: Vec<String>,
}

impl Reader {
    fn obey(&mut self, line: &str) -> Option<Heard> {
        let (order, text) = line.split_once(' ').unwrap_or((line, ""));
        match order {
            "soon" => return Some(Heard::Soon(text.into())),
            "final" => return Some(Heard::Final(text.into())),
            "language" => return Some(Heard::Language(if text == "it" { "it" } else { "en" })),
            "later" => self.later.push(text.into()),
            "panic" => panic!("as the test asked, with the secret {text}"),
            _ => {}
        }
        None
    }
}

impl Recognizer for Reader {
    fn hear(&mut self, sound: &[f32]) -> Vec<Heard> {
        let mut heard = Vec::new();
        for sample in sound {
            match char::from_u32((sample * 32768.0).round().max(0.0) as u32) {
                Some('\n') => {
                    let line = std::mem::take(&mut self.line);
                    heard.extend(self.obey(&line));
                }
                // Silence.
                Some('\0') | None => {}
                Some(letter) => self.line.push(letter),
            }
        }
        heard
    }

    fn finish(&mut self) -> Vec<Heard> {
        self.later.drain(..).map(Heard::Final).collect()
    }
}
