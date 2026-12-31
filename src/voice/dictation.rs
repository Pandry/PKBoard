//! Where a dictation stands, and what to do when something happens. It only
//! knows what it is told, the time included.

use std::time::{Duration, Instant};

use super::activity::Activity;
use super::levels::FAINT;
use super::trouble::Trouble;
use super::wire::Said;

/// How long the microphone may take to give any sound.
const MICROPHONE: Duration = Duration::from_secs(5);
/// How long nothing at all may be heard before asking about the microphone.
const MUTED: Duration = Duration::from_secs(4);
/// How long the last words may take: a computer that is slow or busy has to
/// hear all of a long sentence again.
const ANSWER: Duration = Duration::from_secs(20);
/// How long keys wait for them: somebody is watching. It takes 0.2 seconds,
/// and at most 1.5 at half the speed. Much slower computers can't keep up with
/// speech anyway: there the keys go first rather than wait for good.
const KEYS: Duration = Duration::from_secs(6);
/// Speech this long before a final text isn't in it yet, but goes on.
const GOES_ON: Duration = Duration::from_millis(500);
/// How long to say that it ended by itself.
const NOTICE: Duration = Duration::from_secs(6);

/// What to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Get the files.
    Fetch,
    Listen,
    /// Ask for the final text of what was said, and keep listening.
    Flush,
    /// The same, and stop.
    Stop,
    /// End the worker, whatever it is doing.
    Drop,
    Type(String),
    /// The keys that waited for the text before them.
    TypeWaiting,
}

/// What the strip shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Strip {
    /// About the microphone or the files.
    Message(String),
    /// What is being said.
    Text(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Fetching {
        done: u64,
        total: u64,
    },
    /// The files are there now.
    Ready,
    Failed(Trouble),
    Listening(Listening),
    /// The microphone is off. The last words are on their way.
    Finishing {
        since: Instant,
    },
    /// The text field went away.
    Cancelled {
        since: Instant,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Listening {
    since: Instant,
    /// The microphone gives something, if only silence.
    sound: bool,
    /// More than nothing was heard then.
    heard: Instant,
    /// Then the text changed.
    text: Instant,
    /// Speech that may not be in any text yet.
    unanswered: Option<Instant>,
    activity: Activity,
    /// `Order::Flush` went out and has no answer yet.
    flushing: Option<Instant>,
}

#[derive(Default)]
pub struct Dictation {
    phase: Phase,
    /// What is being said, so far.
    soon: String,
    /// The code of the language it is in.
    language: Option<String>,
    /// The user went on to something else: no messages.
    hidden: bool,
    /// Since when keys wait.
    waiting: Option<Instant>,
}

impl Dictation {
    /// The microphone key. `ready`: the files are there.
    pub fn tap(&mut self, ready: bool, now: Instant) -> Option<Order> {
        self.hidden = false;
        match &self.phase {
            Phase::Fetching { .. } | Phase::Finishing { .. } => None,
            // Nothing was heard yet, so there is nothing to wait for.
            Phase::Listening(listening) if !listening.sound => {
                self.phase = Phase::Idle;
                Some(Order::Drop)
            }
            Phase::Listening(listening) => Some(self.stop(listening.flushing.unwrap_or(now))),
            _ if !ready => Some(self.fetch()),
            Phase::Idle | Phase::Ready | Phase::Failed(_) | Phase::Cancelled { .. } => {
                self.soon.clear();
                self.phase = Phase::Listening(Listening {
                    since: now,
                    sound: false,
                    heard: now,
                    text: now,
                    unanswered: None,
                    activity: Activity::default(),
                    flushing: None,
                });
                Some(Order::Listen)
            }
        }
    }

    /// Turn the microphone off. `since`: the last words were asked for then.
    fn stop(&mut self, since: Instant) -> Order {
        self.phase = Phase::Finishing { since };
        Order::Stop
    }

    /// Files are missing.
    pub fn fetch(&mut self) -> Order {
        self.phase = Phase::Fetching { done: 0, total: 0 };
        self.hidden = false;
        Order::Fetch
    }

    pub fn fetching(&mut self, done: u64, total: u64) {
        if let Phase::Fetching { .. } = self.phase {
            self.phase = Phase::Fetching { done, total };
        }
    }

    pub fn fetched(&mut self, result: Result<(), Trouble>) {
        if let Phase::Fetching { .. } = self.phase {
            self.phase = result.map_or_else(Phase::Failed, |()| Phase::Ready);
        }
    }

    /// It can't even start.
    pub fn fail(&mut self, trouble: Trouble) {
        self.soon.clear();
        self.phase = Phase::Failed(trouble);
        self.hidden = false;
    }

    /// The worker said something.
    pub fn said(&mut self, said: Said, now: Instant) -> Vec<Order> {
        if !self.is_active() {
            return Vec::new();
        }
        if let Phase::Listening(listening) = &mut self.phase {
            match &said {
                Said::Level(level) => {
                    listening.sound = true;
                    if *level > FAINT {
                        listening.heard = now;
                    }
                    listening.activity.hear(*level, now);
                    if listening.activity.last() == Some(now) {
                        listening.unanswered = Some(now);
                    }
                }
                Said::Soon(_) => listening.text = now,
                Said::Final(_) => {
                    listening.text = now;
                    listening.unanswered = listening.unanswered.filter(|at| now.saturating_duration_since(*at) < GOES_ON);
                }
                Said::Flushed => {
                    let asked = listening.flushing.take();
                    listening.unanswered = listening.unanswered.filter(|at| asked.is_some_and(|asked| *at > asked));
                }
                _ => {}
            }
        }
        match said {
            Said::Level(_) | Said::Bands(_) | Said::Recorder(_) => Vec::new(),
            Said::Language(code) => {
                self.language = Some(code);
                Vec::new()
            }
            Said::Soon(text) => {
                self.soon = text;
                Vec::new()
            }
            Said::Final(text) => {
                self.soon.clear();
                vec![Order::Type(text)]
            }
            Said::Flushed => {
                self.soon.clear();
                self.waiting = None;
                vec![Order::TypeWaiting]
            }
            // Of course: it was turned off.
            Said::Failed(Trouble::NoMicrophone) if !self.is_listening() => self.said(Said::Done, now),
            Said::Done => {
                self.phase = Phase::Idle;
                self.soon.clear();
                self.waiting = None;
                vec![Order::TypeWaiting, Order::Drop]
            }
            Said::Failed(trouble) => self.give_up(trouble),
        }
    }

    /// No more will come. What the strip showed is better than nothing.
    fn give_up(&mut self, trouble: Trouble) -> Vec<Order> {
        let soon = std::mem::take(&mut self.soon);
        self.fail(trouble);
        self.waiting = None;
        let text = (!soon.is_empty()).then_some(Order::Type(soon));
        text.into_iter().chain([Order::TypeWaiting, Order::Drop]).collect()
    }

    /// Time passes. `silence`: how long without a new word ends it.
    pub fn tick(&mut self, silence: Duration, now: Instant) -> Vec<Order> {
        let past = |since: Instant, limit: Duration| now.saturating_duration_since(since) >= limit;
        if self.waiting.is_some_and(|since| past(since, KEYS)) {
            return self.give_up(Trouble::Crashed);
        }
        match &self.phase {
            Phase::Finishing { since } if past(*since, ANSWER) => self.give_up(Trouble::Crashed),
            Phase::Cancelled { since } if past(*since, NOTICE) => {
                self.phase = Phase::Idle;
                Vec::new()
            }
            Phase::Listening(listening) => {
                if listening.flushing.is_some_and(|since| past(since, ANSWER)) {
                    self.give_up(Trouble::Crashed)
                } else if !listening.sound && past(listening.since, MICROPHONE) {
                    self.give_up(Trouble::NoMicrophone)
                } else if listening.sound && past(listening.text, silence) {
                    vec![self.stop(listening.flushing.unwrap_or(now))]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// Stop listening, but type what was said.
    pub fn finish(&mut self, now: Instant) -> Option<Order> {
        if self.is_listening() { self.tap(true, now) } else { None }
    }

    /// Forget what was said: it is for nobody any more. A download goes on.
    pub fn cancel(&mut self, now: Instant) {
        self.soon.clear();
        self.waiting = None;
        if self.is_active() {
            self.phase = Phase::Cancelled { since: now };
            self.hidden = false;
        }
    }

    /// Something is about to be typed. Whether it has to wait for what was said
    /// before it, and what to do about that.
    pub fn key(&mut self, now: Instant) -> (bool, Option<Order>) {
        self.hidden = true;
        let order = match &mut self.phase {
            Phase::Finishing { .. } => None,
            Phase::Listening(listening) if listening.flushing.is_some() => None,
            // Right after a word, it isn't known yet what it was.
            Phase::Listening(listening) if !self.soon.is_empty() || listening.unanswered.is_some() => {
                listening.flushing = Some(now);
                Some(Order::Flush)
            }
            _ => return (false, None),
        };
        self.waiting.get_or_insert(now);
        (true, order)
    }

    /// A tap on the message. Whether that means the same as one on the
    /// microphone.
    pub fn dismiss(&mut self) -> bool {
        self.hidden = true;
        matches!(self.phase, Phase::Failed(_))
    }

    /// The microphone is on.
    pub fn is_listening(&self) -> bool {
        matches!(self.phase, Phase::Listening(_))
    }

    /// There is a worker.
    pub fn is_active(&self) -> bool {
        matches!(self.phase, Phase::Listening(_) | Phase::Finishing { .. })
    }

    /// `tick` has something to do.
    pub fn needs_ticks(&self) -> bool {
        self.is_active() || matches!(self.phase, Phase::Cancelled { .. })
    }

    /// The language being recognised, by its code.
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref().filter(|_| self.is_active())
    }

    /// What the strip shows instead of suggestions.
    pub fn strip(&self, now: Instant) -> Option<Strip> {
        let message = |text: &str| Some(Strip::Message(text.into()));
        match &self.phase {
            Phase::Listening(_) | Phase::Finishing { .. } if !self.soon.is_empty() => Some(Strip::Text(self.soon.clone())),
            Phase::Listening(listening) if !listening.sound => message("Starting the microphone…"),
            Phase::Listening(listening) if now.saturating_duration_since(listening.heard) >= MUTED => {
                message("Nothing to hear. Is the microphone muted?")
            }
            Phase::Listening(_) => message("Speak now"),
            Phase::Finishing { .. } => message("One moment…"),
            _ if self.hidden => None,
            Phase::Idle => None,
            Phase::Cancelled { .. } => message("Voice typing stopped: the text field changed"),
            Phase::Fetching { total: 0, .. } => message("Downloading the speech files…"),
            Phase::Fetching { done, total } => {
                let megabytes = |bytes: &u64| bytes.div_ceil(1_000_000);
                Some(Strip::Message(format!("Downloading the speech files: {} of {} MB", megabytes(done), megabytes(total))))
            }
            Phase::Ready => message("Voice typing is ready: tap the microphone"),
            Phase::Failed(trouble) => Some(Strip::Message(format!("{}. Tap to try again.", trouble.text()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENCE: Duration = Duration::from_secs(10);

    fn after(start: Instant, seconds: f32) -> Instant {
        start + Duration::from_secs_f32(seconds)
    }

    fn listening(now: Instant) -> Dictation {
        let mut dictation = Dictation::default();
        assert_eq!(dictation.tap(true, now), Some(Order::Listen));
        assert_eq!(dictation.said(Said::Level(50), now), []);
        dictation
    }

    fn message(dictation: &Dictation, now: Instant) -> String {
        match dictation.strip(now) {
            Some(Strip::Message(text)) => text,
            other => panic!("{other:?}"),
        }
    }

    fn soon(text: &str) -> Said {
        Said::Soon(text.into())
    }

    fn done(text: &str) -> Said {
        Said::Final(text.into())
    }

    #[test]
    fn a_tap_starts_and_the_next_stops() {
        let now = Instant::now();
        let mut dictation = Dictation::default();
        assert_eq!(dictation.strip(now), None);
        assert_eq!(dictation.tap(true, now), Some(Order::Listen));
        assert!(message(&dictation, now).starts_with("Starting"));
        dictation.said(Said::Level(0), now);
        assert_eq!(message(&dictation, now), "Speak now");
        dictation.said(soon("hello wor"), now);
        assert_eq!(dictation.strip(now), Some(Strip::Text("hello wor".into())));
        assert_eq!(dictation.said(done("Hello world."), now), [Order::Type("Hello world.".into())]);
        assert_eq!(message(&dictation, now), "Speak now");
        assert_eq!(dictation.tap(true, now), Some(Order::Stop));
        // Another tap can't lose the last words.
        assert_eq!(dictation.tap(true, now), None);
        assert!(!dictation.is_listening() && dictation.is_active());
        assert_eq!(dictation.said(done("Bye."), now), [Order::Type("Bye.".into())]);
        assert_eq!(dictation.said(Said::Done, now), [Order::TypeWaiting, Order::Drop]);
        assert_eq!((dictation.strip(now), dictation.is_active()), (None, false));
    }

    #[test]
    fn missing_files_come_first() {
        let now = Instant::now();
        let mut dictation = Dictation::default();
        assert_eq!(dictation.tap(false, now), Some(Order::Fetch));
        assert_eq!(dictation.tap(false, now), None);
        dictation.fetching(1_200_000, 36_000_000);
        assert_eq!(message(&dictation, now), "Downloading the speech files: 2 of 36 MB");
        // The strip is the user's again once they type.
        assert_eq!(dictation.key(now), (false, None));
        assert_eq!(dictation.strip(now), None);
        dictation.tap(false, now);
        dictation.fetched(Err(Trouble::Offline));
        assert_eq!(message(&dictation, now), "No connection to get the speech files. Tap to try again.");
        assert_eq!(dictation.tap(false, now), Some(Order::Fetch));
        dictation.fetched(Ok(()));
        // The microphone only opens for a tap.
        assert!(message(&dictation, now).contains("ready") && !dictation.is_active());
        assert_eq!(dictation.tap(true, now), Some(Order::Listen));
    }

    #[test]
    fn a_key_waits_for_what_was_said_before_it() {
        let now = Instant::now();
        let mut dictation = listening(now);
        // Nothing to wait for.
        assert_eq!(dictation.key(now), (false, None));
        dictation.said(soon("hello"), now);
        assert_eq!(dictation.key(now), (true, Some(Order::Flush)));
        assert_eq!(dictation.key(now), (true, None));
        assert_eq!(dictation.said(done("Hello"), now), [Order::Type("Hello".into())]);
        // There may be more to come.
        assert_eq!(dictation.key(now), (true, None));
        assert_eq!(dictation.said(Said::Flushed, now), [Order::TypeWaiting]);
        assert_eq!(dictation.key(now), (false, None));
        assert!(dictation.is_listening());
        dictation.tap(true, now);
        assert_eq!(dictation.key(now), (true, None));
    }

    #[test]
    fn silence_ends_it() {
        let now = Instant::now();
        let mut dictation = listening(now);
        assert_eq!(dictation.tick(SILENCE, after(now, 9.0)), []);
        dictation.said(soon("hello"), after(now, 9.0));
        // A level is no word.
        dictation.said(Said::Level(50), after(now, 18.0));
        assert_eq!(dictation.tick(SILENCE, after(now, 18.0)), []);
        assert_eq!(dictation.tick(SILENCE, after(now, 19.0)), [Order::Stop]);
        assert_eq!(dictation.tick(SILENCE, after(now, 20.0)), []);
        // The last words never came: better what the strip showed.
        let orders = dictation.tick(SILENCE, after(now, 40.0));
        assert_eq!(orders, [Order::Type("hello".into()), Order::TypeWaiting, Order::Drop]);
        assert!(message(&dictation, now).starts_with("Voice typing stopped by itself"));
    }

    #[test]
    fn a_microphone_that_gives_nothing_is_noticed() {
        let now = Instant::now();
        let mut dictation = Dictation::default();
        dictation.tap(true, now);
        assert_eq!(dictation.tick(SILENCE, after(now, 4.0)), []);
        assert_eq!(dictation.tick(SILENCE, after(now, 5.0)), [Order::TypeWaiting, Order::Drop]);
        assert_eq!(message(&dictation, now), "No microphone found. Tap to try again.");
        // One that is muted does give silence.
        let mut dictation = listening(now);
        dictation.said(Said::Level(0), after(now, 3.0));
        assert_eq!(message(&dictation, after(now, 3.0)), "Speak now");
        assert!(message(&dictation, after(now, 4.0)).contains("muted"));
        dictation.said(Said::Level(30), after(now, 4.5));
        assert_eq!(message(&dictation, after(now, 4.5)), "Speak now");
    }

    #[test]
    fn a_crash_loses_no_keys() {
        let now = Instant::now();
        let mut dictation = listening(now);
        dictation.said(soon("hello"), now);
        dictation.key(now);
        let orders = dictation.said(Said::Failed(Trouble::Crashed), now);
        assert_eq!(orders, [Order::Type("hello".into()), Order::TypeWaiting, Order::Drop]);
        let mut dictation = listening(now);
        let orders = dictation.said(Said::Failed(Trouble::Damaged), now);
        assert_eq!(orders, [Order::TypeWaiting, Order::Drop]);
        // An answer that takes for ever is one, too.
        let mut dictation = listening(now);
        dictation.said(soon("hello"), now);
        dictation.key(now);
        assert_eq!(dictation.tick(Duration::from_secs(60), after(now, 5.9)), []);
        assert_eq!(dictation.tick(Duration::from_secs(60), after(now, 6.0)).len(), 3);
    }

    /// `seconds` of these levels, from `start` on.
    fn levels(dictation: &mut Dictation, start: Instant, seconds: f32, level: u8) {
        for i in 0..(seconds * 30.0) as u32 {
            assert_eq!(dictation.said(Said::Level(level), start + i * Duration::from_millis(33)), []);
        }
    }

    #[test]
    fn a_key_waits_for_a_word_nobody_knows_yet() {
        let now = Instant::now();
        let mut dictation = listening(now);
        levels(&mut dictation, now, 3.0, 35);
        assert_eq!(dictation.key(after(now, 3.0)), (false, None));
        levels(&mut dictation, after(now, 3.0), 0.4, 60);
        levels(&mut dictation, after(now, 3.4), 0.2, 35);
        assert_eq!(dictation.key(after(now, 3.6)), (true, Some(Order::Flush)));
        assert_eq!(dictation.said(done("Yes."), after(now, 3.7)), [Order::Type("Yes.".into())]);
        assert_eq!(dictation.said(Said::Flushed, after(now, 3.7)), [Order::TypeWaiting]);
        // That was all.
        assert_eq!(dictation.key(after(now, 3.8)), (false, None));
        // A final text has what was said a while before it, but not what is
        // being said when it comes.
        levels(&mut dictation, after(now, 4.0), 0.4, 60);
        levels(&mut dictation, after(now, 4.4), 0.7, 35);
        dictation.said(done("One."), after(now, 5.1));
        assert_eq!(dictation.key(after(now, 5.1)), (false, None));
        levels(&mut dictation, after(now, 5.2), 0.4, 60);
        dictation.said(done("Two."), after(now, 5.6));
        assert_eq!(dictation.key(after(now, 5.6)), (true, Some(Order::Flush)));
        // What is said after the key isn't in the answer to it.
        levels(&mut dictation, after(now, 5.7), 0.4, 60);
        dictation.said(Said::Flushed, after(now, 6.1));
        assert_eq!(dictation.key(after(now, 6.1)), (true, Some(Order::Flush)));
    }

    #[test]
    fn an_answer_that_is_late_gets_no_more_time() {
        let now = Instant::now();
        let mut dictation = listening(now);
        dictation.said(soon("hello"), now);
        dictation.key(after(now, 9.0));
        // The silence ends it, but the keys wait since then.
        assert_eq!(dictation.tick(SILENCE, after(now, 10.0)), [Order::Stop]);
        assert_eq!(dictation.tick(SILENCE, after(now, 14.9)), []);
        assert_eq!(dictation.tick(SILENCE, after(now, 15.0)), [Order::Type("hello".into()), Order::TypeWaiting, Order::Drop]);
        // The same if it is the user who stops.
        let mut dictation = listening(now);
        dictation.said(soon("hello"), now);
        dictation.key(now);
        dictation.tap(true, after(now, 5.0));
        assert_eq!(dictation.tick(SILENCE, after(now, 6.0)).len(), 3);
    }

    #[test]
    fn a_microphone_turned_off_is_no_trouble() {
        let now = Instant::now();
        let mut dictation = listening(now);
        dictation.tap(true, now);
        assert_eq!(dictation.said(Said::Failed(Trouble::NoMicrophone), now), [Order::TypeWaiting, Order::Drop]);
        assert_eq!(dictation.strip(now), None);
        // Before it gave any sound there is nothing to wait for.
        let mut dictation = Dictation::default();
        dictation.tap(true, now);
        assert_eq!(dictation.tap(true, now), Some(Order::Drop));
        assert!(!dictation.is_active());
    }

    #[test]
    fn what_is_cancelled_is_never_typed() {
        let now = Instant::now();
        let mut dictation = listening(now);
        dictation.said(soon("secret"), now);
        dictation.said(Said::Language("it".into()), now);
        assert_eq!(dictation.language(), Some("it"));
        dictation.cancel(now);
        assert_eq!(dictation.language(), None);
        assert_eq!(dictation.said(done("Secret."), now), []);
        assert_eq!(dictation.said(Said::Failed(Trouble::Crashed), now), []);
        // It says why nothing comes any more, for a while or up to a key.
        assert_eq!(message(&dictation, now), "Voice typing stopped: the text field changed");
        assert!(dictation.needs_ticks());
        assert_eq!(dictation.tick(SILENCE, after(now, 6.0)), []);
        assert_eq!((dictation.strip(now), dictation.needs_ticks()), (None, false));
        let mut dictation = listening(now);
        dictation.cancel(now);
        assert_eq!(dictation.key(now), (false, None));
        assert_eq!(dictation.strip(now), None);
        // With nothing going on, there is nothing to say.
        let mut dictation = Dictation::default();
        dictation.cancel(now);
        assert_eq!(dictation.strip(now), None);
        // But a download goes on.
        dictation.tap(false, now);
        dictation.cancel(now);
        assert!(message(&dictation, now).starts_with("Downloading"));
    }

    #[test]
    fn hiding_types_what_was_said() {
        let now = Instant::now();
        assert_eq!(listening(now).finish(now), Some(Order::Stop));
        assert_eq!(Dictation::default().finish(now), None);
    }
}
