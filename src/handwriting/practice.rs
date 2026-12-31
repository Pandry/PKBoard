//! The practice: line after line to write, so that the keyboard learns
//! somebody's handwriting. This says what is asked, and what each key does.
//! `prompts` has the lines, `samples` keeps them, `learning` learns from them.

use super::Stroke;
use super::learning::{ENOUGH, Outcome};
use super::samples::Samples;

/// Its pane: the layout file's name.
pub const PANE: &str = "practice";
/// Ink that is more unlikely than this, per letter, to say what it should is
/// asked about. Of 240 lines by people the network never saw one was, and 230
/// with one wrong word in them.
const DOUBTFUL: f32 = 2.3;
/// So much more is allowed for each one that was kept all the same: somebody
/// whose writing is hard to read isn't asked each time.
const PATIENCE: f32 = 0.7;

/// The keys of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Stop,
    Skip,
    Again,
    /// Done with this line, or keep it as it is.
    Next,
}

/// What the keyboard has to do after a key.
#[derive(Debug, PartialEq)]
pub enum Task {
    Nothing,
    /// Find out how unlikely these strokes are to say the line, for `checked`.
    Check(Vec<Stroke>),
    /// Save the samples.
    Save,
    /// Save the samples, and learn from them.
    Learn,
    /// Close the pane.
    Close,
}

#[derive(Debug, PartialEq)]
enum Stage {
    Write,
    Check(Vec<Stroke>),
    /// Again, or keep it?
    Ask(Vec<Stroke>),
    Learn,
    Done(Message),
}

/// Something to tell the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub title: String,
    pub text: String,
}

fn message(title: &str, text: impl Into<String>) -> Message {
    Message { title: title.into(), text: text.into() }
}

/// What came of learning, in words.
pub fn result(outcome: Option<&Outcome>) -> Message {
    match outcome {
        Some(Outcome::Better { letters, before, now }) if now < before => message(
            "PKBoard has learned your handwriting",
            format!("Of {letters} letters set aside to check with, {before} were read wrong before, and {now} are now."),
        ),
        Some(Outcome::Better { .. }) => message("PKBoard has learned your handwriting", "It is surer of your letters now."),
        // It was tried and never came to an end, or there was no thread for it.
        None => message("PKBoard didn't learn from it this time", "Your lines are saved. It tries again after the next line you write."),
        Some(Outcome::NoBetter) => message("Nothing has changed", "The practice didn't make reading better. More lines may help."),
        Some(Outcome::BuiltInAgain) => message(
            "PKBoard reads as it did without practice",
            "With the lines you added, what it had learned no longer makes reading better. More lines may help.",
        ),
        Some(Outcome::NotSaved(why)) => {
            message("PKBoard couldn't learn your handwriting", format!("It couldn't save what it learned: {why}."))
        }
    }
}

pub struct Practice {
    prompts: Vec<&'static str>,
    at: usize,
    samples: Samples,
    /// Lines written this time.
    written: usize,
    /// Lines kept though they looked wrong.
    kept: usize,
    stage: Stage,
}

impl Practice {
    /// Go on with the first line that isn't in `samples`. If all are, start
    /// over: what is written now replaces what was. `None` without prompts.
    pub fn new(prompts: Vec<&'static str>, samples: Samples) -> Option<Practice> {
        let at = prompts.iter().position(|prompt| !samples.has(prompt)).unwrap_or(0);
        (!prompts.is_empty()).then_some(Practice { prompts, at, samples, written: 0, kept: 0, stage: Stage::Write })
    }

    pub fn samples(&self) -> &Samples {
        &self.samples
    }

    /// The line to write.
    pub fn prompt(&self) -> &'static str {
        self.prompts.get(self.at).copied().unwrap_or_default()
    }

    /// What to show above the writing area: large, and small below it. `full`
    /// if no more ink fits there.
    pub fn says(&self, full: bool) -> Message {
        let line = || format!("Line {} of {}", self.at + 1, self.prompts.len());
        match &self.stage {
            Stage::Write if full => message(self.prompt(), "There is no room for more ink. Tap Next, or Again to start over."),
            Stage::Write if self.written == 0 => message(self.prompt(), format!("Write this as you usually write. {}", line())),
            Stage::Write | Stage::Check(_) => message(self.prompt(), line()),
            Stage::Ask(_) => message(self.prompt(), "That doesn't look like this line. Write it again, or keep it?"),
            Stage::Learn => message("Learning your handwriting", "This can take a minute. You can close this and go on."),
            Stage::Done(message) => message.clone(),
        }
    }

    /// What a key says now. Nothing if it does nothing.
    pub fn label(&self, step: Step) -> &'static str {
        match (step, &self.stage) {
            (Step::Stop, Stage::Learn | Stage::Done(_)) => "Close",
            (Step::Stop, _) => "Stop",
            _ if !self.asks() => "",
            (Step::Skip, _) => "Skip",
            (Step::Again, _) => "Again",
            (Step::Next, Stage::Ask(_)) => "Keep",
            (Step::Next, _) => "Next",
        }
    }

    /// Whether the pen may write now.
    pub fn takes_ink(&self) -> bool {
        matches!(self.stage, Stage::Write | Stage::Ask(_))
    }

    /// Whether there is a stroke that could be taken back.
    pub fn takes_undo(&self) -> bool {
        matches!(self.stage, Stage::Write | Stage::Check(_))
    }

    /// Whether there is something to write.
    pub fn asks(&self) -> bool {
        !matches!(self.stage, Stage::Learn | Stage::Done(_))
    }

    /// The pen went down: after a question, that is another try.
    pub fn starts_stroke(&mut self) {
        if matches!(self.stage, Stage::Ask(_)) {
            self.stage = Stage::Write;
        }
    }

    /// The strokes that aren't to be changed any more.
    pub fn strokes(&self) -> &[Stroke] {
        if let Stage::Check(strokes) | Stage::Ask(strokes) = &self.stage { strokes } else { &[] }
    }

    /// `ink` is what is written: empty after `Task::Check`, as this has it.
    pub fn press(&mut self, step: Step, ink: Vec<Stroke>) -> Task {
        let stage = std::mem::replace(&mut self.stage, Stage::Write);
        match (step, stage) {
            (Step::Stop, Stage::Learn | Stage::Done(_)) => Task::Close,
            (Step::Stop, _) => self.stop(),
            (_, stage @ (Stage::Learn | Stage::Done(_))) => {
                self.stage = stage;
                Task::Nothing
            }
            (Step::Skip, _) => self.go_on(Task::Nothing),
            (Step::Again, _) => Task::Nothing,
            (Step::Next, Stage::Write) if ink.is_empty() => Task::Nothing,
            (Step::Next, Stage::Write) => {
                self.stage = Stage::Check(ink.clone());
                Task::Check(ink)
            }
            (Step::Next, stage @ Stage::Check(_)) => {
                self.stage = stage;
                Task::Nothing
            }
            (Step::Next, Stage::Ask(ink)) => {
                self.kept += 1;
                self.keep(ink)
            }
        }
    }

    /// How unlikely the strokes of `Task::Check` are, per letter.
    pub fn checked(&mut self, unlikely: f32) -> Task {
        let Stage::Check(ink) = std::mem::replace(&mut self.stage, Stage::Write) else { return Task::Nothing };
        // Also if it is no number.
        if unlikely <= DOUBTFUL + PATIENCE * self.kept as f32 {
            return self.keep(ink);
        }
        self.stage = Stage::Ask(ink);
        Task::Nothing
    }

    /// Whether the pane shows what came of learning.
    pub fn learned(&mut self, result: &Message) -> bool {
        let waits = self.stage == Stage::Learn;
        if waits {
            self.stage = Stage::Done(result.clone());
        }
        waits
    }

    fn keep(&mut self, ink: Vec<Stroke>) -> Task {
        if !self.samples.put(self.prompt(), ink) {
            return Task::Nothing;
        }
        self.written += 1;
        self.go_on(Task::Save)
    }

    fn go_on(&mut self, task: Task) -> Task {
        self.at += 1;
        if self.at < self.prompts.len() {
            return task;
        }
        // For if the pane is still there after the end.
        self.at = self.prompts.len() - 1;
        self.stop()
    }

    /// Whether there is something new to learn from.
    pub fn can_learn(&self) -> bool {
        self.written > 0 && self.samples.len() >= ENOUGH
    }

    /// What to say to somebody who stops before that.
    pub fn too_few(&self) -> Option<Message> {
        let lines = self.samples.len();
        (self.written > 0 && lines < ENOUGH).then(|| {
            message("Your practice is saved", format!("Write {} more, and PKBoard learns your handwriting from them.", ENOUGH - lines))
        })
    }

    fn stop(&mut self) -> Task {
        if !self.can_learn() {
            return Task::Close;
        }
        self.stage = Stage::Learn;
        self.written = 0;
        Task::Learn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINES: [&str; 22] =
        ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v"];

    fn ink() -> Vec<Stroke> {
        vec![vec![(1.0, 1.0)]]
    }

    fn practice(samples: Samples) -> Practice {
        Practice::new(LINES.to_vec(), samples).unwrap()
    }

    fn write(practice: &mut Practice) -> Task {
        assert_eq!(practice.press(Step::Next, ink()), Task::Check(ink()));
        practice.checked(0.5)
    }

    #[test]
    fn one_line_after_the_other_to_the_end() {
        let mut p = practice(Samples::default());
        assert_eq!((p.prompt(), p.label(Step::Next)), ("a", "Next"));
        assert_eq!(p.press(Step::Next, vec![]), Task::Nothing, "nothing is written");
        assert_ne!(p.says(true), p.says(false));
        for line in &LINES[..21] {
            assert_eq!(p.prompt(), *line);
            assert_eq!(write(&mut p), Task::Save);
        }
        assert_eq!(p.says(false).text, "Line 22 of 22");
        assert_eq!(write(&mut p), Task::Learn);
        assert_eq!((p.samples().len(), p.label(Step::Stop), p.label(Step::Next)), (22, "Close", ""));
        assert!(!p.takes_ink() && !p.takes_undo() && !p.asks());
        assert_eq!(p.press(Step::Next, ink()), Task::Nothing);
        assert!(p.learned(&result(Some(&Outcome::Better { letters: 48, before: 9, now: 4 }))));
        assert!(!p.learned(&result(None)));
        assert_ne!(result(None), result(Some(&Outcome::NoBetter)));
        assert_ne!(result(Some(&Outcome::BuiltInAgain)).title, result(Some(&Outcome::NoBetter)).title);
        assert_eq!(p.says(false).text, "Of 48 letters set aside to check with, 9 were read wrong before, and 4 are now.");
        assert_eq!(p.press(Step::Stop, vec![]), Task::Close);
    }

    #[test]
    fn a_line_that_looks_wrong_is_asked_about() {
        let mut p = practice(Samples::default());
        for unlikely in [5.0, f32::NAN, f32::INFINITY] {
            p.press(Step::Next, ink());
            assert_eq!(p.checked(unlikely), Task::Nothing);
            assert_eq!((p.label(Step::Next), p.strokes()), ("Keep", &ink()[..]));
            // Either key for another try, or just writing.
            if unlikely.is_nan() {
                p.starts_stroke()
            } else {
                assert_eq!(p.press(Step::Again, vec![]), Task::Nothing)
            }
            assert_eq!((p.prompt(), p.label(Step::Next), p.strokes().len()), ("a", "Next", 0));
        }
        p.press(Step::Next, ink());
        p.checked(2.5);
        assert_eq!(p.press(Step::Next, vec![]), Task::Save);
        assert_eq!((p.prompt(), p.samples().len()), ("b", 1));
        // It has seen that this hand is hard to read.
        p.press(Step::Next, ink());
        assert_eq!(p.checked(2.5), Task::Save);
        // An answer that nobody waits for any more.
        p.press(Step::Next, ink());
        p.press(Step::Again, vec![]);
        assert_eq!(p.checked(0.0), Task::Nothing);
        assert_eq!(p.samples().len(), 2);
    }

    #[test]
    fn it_goes_on_where_it_stopped() {
        let mut p = practice(Samples::default());
        write(&mut p);
        assert_eq!(p.press(Step::Skip, ink()), Task::Nothing);
        write(&mut p);
        assert_eq!(p.press(Step::Stop, ink()), Task::Close, "too few to learn from");
        assert_eq!(p.too_few().unwrap().text, "Write 18 more, and PKBoard learns your handwriting from them.");
        // The one that was skipped comes back.
        let mut p = practice(p.samples);
        assert_eq!(p.prompt(), "b");
        assert_eq!(p.press(Step::Stop, vec![]), Task::Close);
        assert!(p.too_few().is_none(), "nothing new");
        (0..21).for_each(|_| drop(write(&mut p)));
        assert_eq!(p.samples().len(), LINES.len());
        // All written: from the start again, in place of the old lines.
        let mut p = practice(p.samples);
        assert_eq!(p.prompt(), "a");
        write(&mut p);
        assert_eq!(p.samples().len(), LINES.len());
        assert_eq!(p.press(Step::Stop, vec![]), Task::Learn);
        assert!(Practice::new(vec![], Samples::default()).is_none());
    }

    #[test]
    fn skipping_to_the_end_learns_nothing() {
        let mut p = practice(Samples::default());
        for _ in 0..21 {
            assert_eq!(p.press(Step::Skip, vec![]), Task::Nothing);
        }
        assert_eq!(p.press(Step::Skip, vec![]), Task::Close);
    }
}
