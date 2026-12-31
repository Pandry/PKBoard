//! The practice pane, and learning from it in the background: what its keys,
//! its texts and its files do in the program. What is asked and what counts is
//! up to `handwriting::practice`, and learning to `handwriting::learning`.

use super::*;
use crate::handwriting::learning::{self, Cancel, Outcome};
use crate::handwriting::practice::{self, Message, Practice, Step, Task};
use crate::handwriting::samples::{self, Samples};
use crate::handwriting::threads::{in_background, unhurried};
use crate::handwriting::{Reader, Stroke, prompts};
use crate::kde;

#[derive(Default)]
pub(super) struct Practising {
    practice: Option<Practice>,
    /// The built-in network, to tell whether a line looks like what it should
    /// be.
    reader: Option<Arc<Reader>>,
    /// Which line is being compared, if several were.
    check: u32,
    /// To close the keyboard afterwards if it was closed, or closes with its
    /// text field: whether it was shown, and on purpose.
    before: (bool, bool),
    /// Going on now, unless it is cancelled. The number tells its answer from
    /// that of an earlier one.
    learning: Option<(u32, Arc<Cancel>)>,
    last_learning: u32,
    /// Whether the user waits for what comes of it.
    tell: bool,
    /// What an earlier practice left to learn was looked for.
    looked: bool,
}

impl App {
    /// Whether the pane to practise on is open.
    pub(super) fn practising(&self) -> bool {
        self.practising.practice.is_some()
    }

    /// Open the practice, where it stopped the last time.
    pub(super) fn start_practice(&mut self) {
        if self.nobody_is_here() {
            return;
        }
        let refused = if !self.config.handwriting {
            Some("Turn on handwriting first, on the Gestures tab of the settings, and apply it.")
        } else if self.typing.is_password() {
            Some("Not in a password field. Tap somewhere else and try again.")
        } else if !self.handwriting_allowed() {
            Some("PKBoard reads only languages in Latin letters by hand. Turn one on first.")
        } else {
            None
        };
        if let Some(why) = refused {
            kde::alert("No handwriting practice now", why);
            return;
        }
        if self.practising() {
            self.show();
            return;
        }
        if self.practising.reader.is_none() {
            self.practising.reader = Reader::new().map(Arc::new);
        }
        // The key that is down isn't there any more.
        self.cancel_presses();
        // Nobody dictates and practises at once, and what comes late would be
        // typed into the app behind.
        self.drop_speech_quietly();
        // What was being written still goes where it was meant to.
        self.finish_handwriting();
        let samples = Samples::load(&learning::practice_file(&crate::config::data_dir()));
        self.practising.before = (self.shown(), self.config.kept);
        self.practising.practice = Practice::new(prompts::prompts(&self.languages), samples);
        // It needs no text field, and stays when one loses focus.
        self.show();
        self.open_pane_to_write(practice::PANE);
    }

    /// A key of the pane.
    pub(super) fn press_step(&mut self, step: Step) {
        self.feedback.tick();
        let Some(practice) = &mut self.practising.practice else { return };
        let ink = self.writing.ink.take();
        self.dirty = true;
        let task = practice.press(step, ink);
        self.do_task(task);
    }

    /// The key that takes back a stroke, and those of the strip that would
    /// type something: whether that is all the press does.
    pub(super) fn press_in_practice(&mut self, kind: Option<&Kind>, target: Target) -> bool {
        match kind {
            Some(Kind::UndoStroke) => {
                self.feedback.tick();
                self.writing.ink.undo();
                true
            }
            // Its strokes would be of two sizes.
            _ if target == Target::Resize => {
                self.writing.ink.take();
                false
            }
            _ => false,
        }
    }

    /// Whether no more strokes can be kept with this line.
    fn practice_is_full(&self) -> bool {
        self.writing.ink.is_full() || self.writing.ink.strokes().len() >= samples::MAX_STROKES
    }

    /// Something went down on the area to write on. Whether it may draw. What
    /// is there stays when no more fits, and the pane says so.
    pub(super) fn practice_takes_ink(&mut self, erasing: bool) -> bool {
        if self.practising() && self.practice_is_full() && !erasing {
            return false;
        }
        let Some(practice) = &mut self.practising.practice else { return true };
        practice.starts_stroke();
        practice.takes_ink()
    }

    fn do_task(&mut self, task: Task) {
        match task {
            Task::Nothing => {}
            Task::Check(strokes) => self.check_line(strokes),
            Task::Save => drop(self.save_practice()),
            Task::Learn => {
                if self.save_practice() {
                    self.learn_handwriting(true);
                }
            }
            Task::Close => self.close_practice(),
        }
    }

    /// Whether it worked. Without a place to keep them, writing more lines is
    /// no use.
    fn save_practice(&mut self) -> bool {
        let Some(practice) = &self.practising.practice else { return false };
        let Err(err) = practice.samples().save(&learning::practice_file(&crate::config::data_dir())) else { return true };
        kde::alert("PKBoard couldn't save your practice", format!("The last line is lost, the others are kept: {err}."));
        self.practising.practice = None;
        self.close_practice();
        false
    }

    fn check_line(&mut self, strokes: Vec<Stroke>) {
        let (Some(practice), Some(reader)) = (&self.practising.practice, self.practising.reader.clone()) else { return };
        self.practising.check = self.practising.check.wrapping_add(1);
        let (check, text, tx) = (self.practising.check, practice.prompt(), self.tx.clone());
        in_background(move || {
            super::writing::wait_for_test();
            let _ = tx.send(Msg::PracticeChecked { check, unlikely: learning::unlikely(&reader, text, &strokes) });
        });
    }

    pub(super) fn practice_checked(&mut self, check: u32, unlikely: f32) {
        if check != self.practising.check {
            return;
        }
        let Some(practice) = &mut self.practising.practice else { return };
        let task = practice.checked(unlikely);
        self.dirty = true;
        self.do_task(task);
    }

    /// The pane's own way out: the keyboard is as it was before.
    pub(super) fn close_practice(&mut self) {
        let (shown, kept) = self.practising.before;
        if self.pane_active.as_deref() == Some(practice::PANE) {
            self.typing.set_symbols(false);
            self.typing.clear_mods();
            self.sync_layout();
        }
        if shown && (kept || self.sink.in_field()) { self.open(kept) } else { self.hide() }
    }

    /// The pane is gone, however that came about. Each line was saved when it
    /// was done; now is the time to learn from them.
    pub(super) fn end_practice(&mut self) {
        self.practising.reader = None;
        let Some(practice) = self.practising.practice.take() else { return };
        if practice.can_learn() {
            self.learn_handwriting(true);
        } else if let Some(Message { title, text }) = practice.too_few() {
            kde::notify(title, text);
        }
    }

    /// Learn from a practice that was interrupted, by a restart say, or again
    /// if PKBoard has a new network. Only looked for once.
    pub(super) fn learn_what_is_left(&mut self) {
        if !std::mem::replace(&mut self.practising.looked, true) && self.practising.learning.is_none() {
            self.learn_handwriting(false);
        }
    }

    /// Learn in the background, if there is something new to learn from. `tell`
    /// the user what comes of it.
    fn learn_handwriting(&mut self, tell: bool) {
        if crate::config::greeter() || !(tell || self.config.handwriting_learned) {
            return;
        }
        if let Some((_, earlier)) = self.practising.learning.take() {
            earlier.cancel();
        }
        let id = self.practising.last_learning.wrapping_add(1);
        self.practising.last_learning = id;
        self.practising.tell = tell;
        let cancel = Arc::new(Cancel::default());
        self.practising.learning = Some((id, cancel.clone()));
        let tx = self.tx.clone();
        let learn = move || {
            super::writing::wait_for_test();
            let _ = tx.send(Msg::HandwritingLearned { id, outcome: learning::learn(&crate::config::data_dir(), &cancel) });
        };
        if !unhurried(learn) {
            // The next start tries again.
            self.handwriting_learned(id, None);
        }
    }

    pub(super) fn handwriting_learned(&mut self, id: u32, outcome: Option<Outcome>) {
        if self.practising.learning.take_if(|(learning, _)| *learning == id).is_none() {
            return;
        }
        dlog(format!("handwriting practice: {outcome:?}"));
        if outcome.is_some() {
            // Read again when it is needed next.
            self.writing.reader = None;
        }
        if !std::mem::take(&mut self.practising.tell) {
            return;
        }
        let result = practice::result(outcome.as_ref());
        let shown = self.practising.practice.as_mut().is_some_and(|practice| practice.learned(&result));
        self.dirty |= shown;
        if !shown {
            kde::notify(result.title, result.text);
        }
    }

    /// Delete the practice and what was learned from it.
    pub(super) fn delete_practice(&mut self) {
        let learning = self.practising.learning.take();
        // Before the pane goes, which would learn from it.
        if self.practising.practice.take().is_some() {
            self.close_practice();
        }
        if let Err(err) = learning::forget(&crate::config::data_dir(), learning.as_ref().map(|(_, cancel)| &**cancel)) {
            kde::alert("PKBoard couldn't delete your handwriting practice", err);
        }
        self.writing.reader = None;
    }

    /// What to write, and below it how far it is or what is wrong.
    pub(super) fn paint_prompt(&mut self, pixmap: &mut PixmapMut, (x, y, w, h): (f32, f32, f32, f32), font_px: f32) {
        let Some(practice) = &self.practising.practice else { return };
        let (Message { title, text }, p) = (practice.says(self.practice_is_full()), self.palette());
        let (middle, wide) = (x + w / 2.0, w * 0.96);
        self.renderer.text_centered(pixmap, &title, middle, y + h * 0.34, wide, (font_px * 1.3).min(h * 0.5), p.text);
        self.renderer.text_centered(pixmap, &text, middle, y + h * 0.8, wide, (font_px * 0.72).min(h * 0.3), p.text_dim);
    }

    /// Whether ↶ and the writing area are there: not in a question, or once
    /// there is nothing more to write.
    pub(super) fn shows_undo(&self) -> bool {
        self.practising.practice.as_ref().is_none_or(Practice::takes_undo)
    }

    pub(super) fn shows_writing_area(&self) -> bool {
        self.practising.practice.as_ref().is_none_or(Practice::asks)
    }

    pub(super) fn step_label(&self, step: Step) -> &'static str {
        self.practising.practice.as_ref().map_or("", |practice| practice.label(step))
    }

    /// The strokes of a line that is done, or asked about.
    pub(super) fn practice_strokes(&self) -> &[Stroke] {
        self.practising.practice.as_ref().map_or(&[], Practice::strokes)
    }
}
