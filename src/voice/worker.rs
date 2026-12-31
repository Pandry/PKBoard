//! The program that listens: the keyboard's own, started once more. It has the
//! microphone and the recogniser, says what it hears on its standard output,
//! and does what it is told on its standard input (see `wire`).

use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use super::balance::Balance;
use super::bands::Bands;
use super::engine::{Heard, Recognizer, find};
use super::levels::Meter;
use super::microphone::Microphone;
use super::store::Store;
use super::trouble::Trouble;
use super::wire::{Asked, Said};

/// What starts it.
pub const OPTION: &str = "--voice-worker";

/// What the recogniser has to deal with, in order.
enum Input {
    Sound(Vec<f32>),
    Flush,
    /// The microphone is off.
    Ended(Result<(), Trouble>),
}

pub fn run() {
    keep_quiet();
    let mut lines = std::io::stdin().lock().lines();
    let Some(Asked::Start { engine, languages }) = lines.next().and_then(Result::ok).and_then(|line| Asked::parse(&line)) else { return };
    drop(lines);
    let (tx, rx) = channel();
    let microphone = Arc::new(Microphone::default());
    std::thread::spawn({
        let (microphone, tx) = (microphone.clone(), tx.clone());
        move || obey(&microphone, &tx)
    });
    // It listens while the models load, so that nobody has to wait for that.
    std::thread::spawn(move || {
        let (mut meter, mut bands, mut balance) = (Meter::default(), Bands::default(), Balance::default());
        let ended = microphone.record(&mut |process| say(&Said::Recorder(process)), &mut |sound| {
            meter.hear(&sound).into_iter().for_each(|level| say(&Said::Level(level)));
            bands.hear(&sound).into_iter().for_each(|bands| say(&Said::Bands(balance.even(bands))));
            let _ = tx.send(Input::Sound(sound));
        });
        let _ = tx.send(Input::Ended(ended));
    });
    // Typing comes first.
    let _ = rustix::process::nice(5);
    let engine = find(&engine);
    let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
    let store = Store::of(engine);
    if store.discard_damaged(&engine.packs(&languages)) {
        return say(&Said::Failed(Trouble::Damaged));
    }
    match engine.load(store.folder(), &languages) {
        Ok(recognizer) => say(&recognize(recognizer, &rx, &mut |said| say(said))),
        // Its reason may name files, but nothing that was said.
        Err(err) => {
            eprintln!("pkboard: could not load the speech files: {err}");
            say(&Said::Failed(Trouble::Unusable));
        }
    }
}

/// What was said must not end up in a log or in a crash's memory dump.
fn keep_quiet() {
    let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable);
    std::panic::set_hook(Box::new(|info| {
        // Only where: the message may have what was said.
        eprintln!("pkboard: voice typing crashed at {}", info.location().map_or("?".into(), |at| at.to_string()));
        std::process::exit(101);
    }));
}

fn say(said: &Said) {
    let mut out = std::io::stdout().lock();
    if out.write_all(said.line().as_bytes()).and_then(|()| out.flush()).is_err() {
        // Nobody listens any more.
        std::process::exit(0);
    }
}

fn obey(microphone: &Microphone, tx: &Sender<Input>) {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        match Asked::parse(&line) {
            Some(Asked::Flush) => {
                let _ = tx.send(Input::Flush);
            }
            Some(Asked::Stop) => microphone.stop(),
            _ => {}
        }
    }
    // The keyboard gave up, or is gone.
    microphone.stop();
    std::process::exit(0);
}

/// Passes on what is new.
struct Teller<'a> {
    say: &'a mut dyn FnMut(&Said),
    /// What was said last to be coming.
    soon: String,
}

impl Teller<'_> {
    fn tell(&mut self, heard: Vec<Heard>) {
        let mut heard = heard.into_iter().peekable();
        while let Some(one) = heard.next() {
            let said = match one {
                Heard::Language(code) => Said::Language(code.into()),
                // Only the newest counts, if it is new.
                Heard::Soon(_) if matches!(heard.peek(), Some(Heard::Soon(_))) => continue,
                Heard::Soon(text) if text == self.soon => continue,
                Heard::Soon(text) => {
                    self.soon.clone_from(&text);
                    Said::Soon(text)
                }
                Heard::Final(text) => {
                    self.soon.clear();
                    Said::Final(text)
                }
            };
            (self.say)(&said);
        }
    }
}

/// Recognise all that comes. Returns how it ended.
fn recognize(mut recognizer: Box<dyn Recognizer>, rx: &Receiver<Input>, say: &mut dyn FnMut(&Said)) -> Said {
    let mut teller = Teller { say, soon: String::new() };
    let mut next = None;
    loop {
        match next.take().or_else(|| rx.recv().ok()) {
            Some(Input::Sound(mut sound)) => {
                // All that came meanwhile, at once: that is less work.
                while let Ok(input) = rx.try_recv() {
                    match input {
                        Input::Sound(more) => sound.extend(more),
                        other => {
                            next = Some(other);
                            break;
                        }
                    }
                }
                teller.tell(recognizer.hear(&sound));
            }
            Some(Input::Flush) => {
                teller.tell(recognizer.finish());
                teller.soon.clear();
                (teller.say)(&Said::Flushed);
            }
            Some(Input::Ended(ended)) => {
                teller.tell(recognizer.finish());
                return ended.map_or_else(Said::Failed, |()| Said::Done);
            }
            None => return Said::Failed(Trouble::Crashed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says how many samples there were; done with them when asked to finish.
    #[derive(Default)]
    struct Counter(usize);

    impl Recognizer for Counter {
        fn hear(&mut self, sound: &[f32]) -> Vec<Heard> {
            self.0 += sound.len();
            // As if it had thought twice.
            vec![Heard::Soon("so far".into()), Heard::Soon(self.0.to_string())]
        }

        fn finish(&mut self) -> Vec<Heard> {
            match std::mem::take(&mut self.0) {
                0 => vec![],
                count => vec![Heard::Final(count.to_string())],
            }
        }
    }

    fn all(inputs: Vec<Input>) -> (Vec<Said>, Said) {
        let (tx, rx) = channel();
        inputs.into_iter().for_each(|input| tx.send(input).unwrap());
        drop(tx);
        let mut said = Vec::new();
        let last = recognize(Box::new(Counter::default()), &rx, &mut |one| said.push(one.clone()));
        (said, last)
    }

    #[test]
    fn what_was_said_before_a_flush_comes_before_its_answer() {
        let sound = |samples| Input::Sound(vec![0.0; samples]);
        let (said, last) = all(vec![sound(2), sound(3), Input::Flush, sound(0), sound(4), Input::Ended(Ok(()))]);
        let (soon, done) = (|text: &str| Said::Soon(text.into()), |text: &str| Said::Final(text.into()));
        // The sound that waited is heard in one go.
        assert_eq!(said, [soon("5"), done("5"), Said::Flushed, soon("4"), done("4")]);
        assert_eq!(last, Said::Done);
    }

    #[test]
    fn a_microphone_that_goes_away_loses_nothing() {
        let (said, last) = all(vec![Input::Sound(vec![0.0; 7]), Input::Ended(Err(Trouble::NoMicrophone))]);
        assert_eq!(said.last(), Some(&Said::Final("7".into())));
        assert_eq!(last, Said::Failed(Trouble::NoMicrophone));
        assert_eq!(all(vec![]).1, Said::Failed(Trouble::Crashed));
    }
}
