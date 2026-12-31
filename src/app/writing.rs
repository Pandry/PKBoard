//! Writing words by hand: what the pane, its keys and its pause do. What the
//! strokes mean is up to `handwriting`, which has no Wayland code; this feeds
//! it the pen, a finger or the mouse, and types what it reads.

use super::*;
use crate::handwriting::ink::{PEN_KEEPS, Tip};
use crate::handwriting::late::Written;
use crate::handwriting::queue::{Later, Queue};
use crate::handwriting::threads::in_background;
use crate::handwriting::{Reader, Stroke, learning, phrase, phrase::Phrase};

/// The words being written, and those being read.
#[derive(Default)]
pub(super) struct Writing {
    pub(super) ink: Ink,
    /// When the first of these strokes began.
    begun: Option<Instant>,
    /// Where the words before were, for what comes late or on its own.
    last: Option<Written>,
    /// Runs while the pen is up: the words are finished when it ends.
    pause: Option<RegistrationToken>,
    /// Loaded when the pane first opens, and again when it has learned.
    pub(super) reader: Option<Arc<Reader>>,
    pub(super) queue: Queue,
    /// A finger was ignored, as the pen has the area: say so.
    refused: bool,
    /// The fingers that were ignored, and are still down. A hand that rests
    /// on the screen stays there while the pen is put away.
    resting: Vec<i32>,
    /// A timer runs that notices when fingers may write again.
    waiting_for_fingers: bool,
}

/// For tests/smoke.py: words aren't read as long as the file that this names
/// is there, so that it can do things in the meantime.
pub(super) fn wait_for_test() {
    if let Some(file) = std::env::var_os("PKBOARD_READ_HOLD") {
        while std::path::Path::new(&file).exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl App {
    /// Whether the pane to write on is open.
    pub(super) fn writing_pane(&self) -> bool {
        self.pane_active.as_deref().is_some_and(handwriting::is_pane)
    }

    /// Not where a word must not be guessed, or its suggestions shown, nor for
    /// words in letters it can't read.
    pub(super) fn handwriting_allowed(&self) -> bool {
        self.config.handwriting && self.languages.iter().any(Language::is_latin) && !self.typing.is_password()
    }

    /// The pen key in the strip: open the pane, or go back to the letters.
    pub(super) fn toggle_writing_pane(&mut self) {
        self.feedback.tick();
        if self.writing_pane() {
            self.typing.set_symbols(false);
            self.typing.clear_mods();
        } else {
            self.load_reader();
            self.learn_what_is_left();
            self.open_pane_to_write(handwriting::PANE);
            return;
        }
        self.sync_layout();
    }

    pub(super) fn open_pane_to_write(&mut self, pane: &str) {
        self.writing.ink = Ink::default();
        self.writing.last = None;
        self.writing.refused = false;
        self.writing.resting.clear();
        self.pane_lock = false;
        self.pane_name = pane.to_string();
        let key = Key { code: 0, width: 1.0, kind: Kind::Pane(pane.to_string()) };
        let out = self.typing.key(&key, false, self.keymap.as_mut());
        self.send(out);
        self.sync_layout();
    }

    /// The network that learned from the user, unless that is switched off or
    /// there is none. Nobody practises on the login screen.
    fn load_reader(&mut self) {
        if self.writing.reader.is_none() {
            let learned = self.config.handwriting_learned && !crate::config::greeter();
            let reader = if learned { learning::reader(&crate::config::data_dir()) } else { Reader::new() };
            self.writing.reader = reader.map(Arc::new);
        }
    }

    /// Something went down on the area to write on.
    pub(super) fn start_stroke(&mut self) {
        let tip = match (self.pen.pressing(), self.pen.erasing()) {
            (false, _) => Tip::Hand,
            (true, false) => Tip::Pen,
            (true, true) => Tip::Eraser,
        };
        if tip == Tip::Hand && self.pen_keeps_area().is_some() {
            if let Some(finger) = self.finger {
                self.ignore_finger(finger);
            }
            self.writing.refused = true;
            self.wait_for_fingers();
            return;
        }
        self.writing.refused = false;
        if !self.practice_takes_ink(tip == Tip::Eraser) {
            return;
        }
        if self.writing.ink.is_full() && tip != Tip::Eraser {
            self.finish_handwriting();
        }
        self.cancel_ink_pause();
        let now = Instant::now();
        if self.writing.ink.is_empty() {
            self.writing.begun = Some(now);
        }
        self.writing.ink.start((self.pointer_pos.0 as f32, self.pointer_pos.1 as f32), tip, now);
    }

    /// The pen has the area to itself, for this long at least.
    fn pen_keeps_area(&self) -> Option<Duration> {
        let ink = &self.writing.ink;
        let stays = ink.by_pen() && (self.pen.over() || !self.writing.resting.is_empty());
        if stays { Some(PEN_KEEPS) } else { ink.pen_keeps(Instant::now()) }
    }

    /// `finger` went down where the pen writes: it is the hand's until it lifts.
    pub(super) fn ignore_finger(&mut self, finger: i32) {
        if self.writing_pane() && !self.writing.resting.contains(&finger) {
            self.writing.resting.push(finger);
        }
    }

    /// `finger` was lifted, or all were.
    pub(super) fn finger_gone(&mut self, finger: Option<i32>) {
        self.writing.resting.retain(|resting| finger.is_some_and(|finger| finger != *resting));
    }

    /// Notice when fingers may write again, to say so.
    pub(super) fn wait_for_fingers(&mut self) {
        let Some(left) = self.pen_keeps_area().filter(|_| !self.writing.waiting_for_fingers) else { return };
        let look = |_, _: &mut (), app: &mut App| {
            if let Some(left) = app.pen_keeps_area().filter(|_| app.writing_pane()) {
                return TimeoutAction::ToDuration(left);
            }
            app.writing.waiting_for_fingers = false;
            app.writing.refused = false;
            app.dirty = true;
            TimeoutAction::Drop
        };
        self.writing.waiting_for_fingers = self.loop_handle.insert_source(Timer::from_duration(left), look).is_ok();
    }

    /// The pen went up: the words are finished if it stays up for a while,
    /// and those of the line before if this was the start of a new one.
    pub(super) fn end_stroke(&mut self) {
        if self.writing.ink.lift()
            && !self.practising()
            && let Some(line) = self.writing.ink.take_finished_line()
        {
            self.type_handwriting(line);
        }
        self.wait_for_pen();
    }

    /// What was down turned out to be a hand, not the pen: take back its dot.
    pub(super) fn drop_resting_hand(&mut self) {
        self.finger = None;
        self.writing.ink.undo();
        self.dirty = true;
        self.wait_for_pen();
    }

    /// A press on `target` while words aren't typed yet. Whether that is all
    /// the press does, for now at least.
    pub(super) fn press_ends_writing(&mut self, target: Target, right: bool) -> bool {
        let key = if let Target::Key(r, i) = target { Some(self.rows[r][i].clone()) } else { None };
        if self.practising() {
            return self.press_in_practice(key.as_ref().map(|key| &key.kind), target);
        }
        let done = match press::effect(target, key.as_ref()) {
            _ if self.writing.ink.is_empty() => false,
            press::Effect::None => false,
            press::Effect::UndoStroke => {
                self.writing.ink.undo();
                true
            }
            press::Effect::RubOut => {
                self.drop_ink();
                true
            }
            press::Effect::Type => {
                self.finish_handwriting();
                true
            }
            press::Effect::TypeFirst => {
                self.finish_handwriting();
                false
            }
        };
        if done {
            self.feedback.tick();
            self.wait_for_pen();
            return true;
        }
        // A right click only types on characters.
        let waits = |key: &Key| self.writing.queue.is_busy() && (!right || key.kind == Kind::Char);
        let Some(key) = press::waits(target, key).filter(waits) else { return false };
        self.feedback.tick();
        self.writing.queue.push(Later::Key { key, right });
        true
    }

    /// Finish the words, if there are any, unless the pen comes back soon.
    fn wait_for_pen(&mut self) {
        self.cancel_ink_pause();
        // The practice has a key for that.
        if self.writing.ink.is_empty() || self.practising() {
            return;
        }
        let timer = Timer::from_duration(Duration::from_millis(self.config.handwriting_pause_ms));
        let finish = |_, _: &mut (), app: &mut App| {
            app.writing.pause = None;
            app.finish_handwriting();
            TimeoutAction::Drop
        };
        self.writing.pause = self.loop_handle.insert_source(timer, finish).ok();
    }

    fn cancel_ink_pause(&mut self) {
        if let Some(token) = self.writing.pause.take() {
            self.loop_handle.remove(token);
        }
    }

    /// Forget what is written and not finished.
    pub(super) fn drop_ink(&mut self) {
        self.cancel_ink_pause();
        self.dirty |= !self.writing.ink.is_empty();
        self.writing.ink.take();
    }

    /// Forget also the words being read, and the keys pressed after them: they
    /// were for a field that is gone.
    pub(super) fn drop_writing(&mut self) {
        // The practice is for no field.
        if !self.practising() {
            self.drop_ink();
        }
        self.writing.last = None;
        self.writing.queue.clear();
    }

    /// Type the words written so far. Those of the practice go nowhere.
    pub(super) fn finish_handwriting(&mut self) {
        self.cancel_ink_pause();
        if self.practising() {
            self.drop_ink();
        }
        if self.writing.ink.is_empty() {
            return;
        }
        let strokes = self.writing.ink.take();
        if let (Some(last), Some(begun)) = (&self.writing.last, self.writing.begun)
            && last.is_late(&strokes, begun)
        {
            self.dirty = true;
            return;
        }
        self.type_handwriting(strokes);
    }

    /// Type the words that `strokes` mean, once they are read and all that
    /// came before them is typed.
    fn type_handwriting(&mut self, strokes: Vec<Stroke>) {
        // Shift is for these, not for what is typed until they are read.
        let capital = self.typing.shift_held();
        self.typing.clear_mods();
        let letter = self.writing.last.as_ref().map(Written::letter);
        self.writing.last = Written::and_then(self.writing.last.take(), &strokes, Instant::now());
        self.writing.queue.push(Later::Words { strokes, letter, capital });
        self.type_waiting();
    }

    /// Go on with what waits, up to the next words that take a while to read.
    fn type_waiting(&mut self) {
        self.dirty = true;
        while let Some(later) = self.writing.queue.next() {
            match later {
                Later::Words { strokes, letter, capital } => self.start_reading(strokes, letter, capital),
                Later::Key { key, right } => {
                    let (out, _) = self.compute(&key, right);
                    self.send_quiet(out);
                }
            }
        }
    }

    /// Read `strokes` in the background: a line of words can take a second on
    /// a slow computer. The answer is `Msg::Written`.
    fn start_reading(&mut self, strokes: Vec<Stroke>, letter: Option<f32>, capital: bool) {
        if !self.handwriting_allowed() {
            return;
        }
        self.load_reader();
        let Some(reader) = self.writing.reader.clone() else { return };
        let (_, before) = self.before_guess();
        let (typed, before) = (self.typing.word().to_string(), before.into_iter().map(str::to_string).collect::<Vec<_>>());
        // Its own copy of the words, which costs nothing unless one is learned
        // in the meantime.
        let (vocabulary, tx) = (self.vocabulary.clone(), self.tx.clone());
        let id = self.writing.queue.start(strokes.clone());
        let read = move || {
            wait_for_test();
            let before: Vec<&str> = before.iter().map(String::as_str).collect();
            let sample = phrase::Sample { strokes: &strokes, letter };
            let phrase = vocabulary.handwritten(&reader, sample, &typed, &before, SUGGESTION_SLOTS);
            drop(vocabulary);
            let _ = tx.send(Msg::Written { id, phrase, capital });
        };
        // If no thread can be had, the keyboard waits for the words. That is
        // better than losing them.
        in_background(read);
    }

    /// `strokes` were read: type the words as if they had been swiped, then
    /// what waited for them.
    pub(super) fn handwriting_read(&mut self, id: u32, phrase: Option<Phrase>, capital: bool) {
        if !self.writing.queue.finish(id) {
            return;
        }
        if !self.handwriting_allowed() {
            // The screen was locked, say: the keys weren't for this either.
            self.drop_writing();
            return;
        }
        if let Some(phrase) = phrase {
            dlog(format!("handwriting: {} words", phrase.words.len()));
            let (joins, _) = self.before_guess();
            self.typing.set_field_before(self.sink.before_cursor());
            let out = self.typing.written(phrase.words, phrase.others, capital, joins);
            self.send(out);
        }
        self.type_waiting();
    }

    /// The area to write on, `(x, y, w, h)` in pixels, `f` to a logical one.
    pub(super) fn paint_writing(&mut self, pixmap: &mut PixmapMut, (x, y, w, h): (f32, f32, f32, f32), f: f32, font_px: f32, p: &Palette) {
        let radius = 6.0 * f;
        self.renderer.fill_round_rect(pixmap, x, y, w, h, radius, p.key);
        let line = y + h * 0.7;
        self.renderer.line(pixmap, (x + 12.0 * f, line), (x + w - 12.0 * f, line), 1.0 * f, p.text_dim);
        if self.writing.ink.is_empty() && !self.writing.queue.is_busy() && (self.writing.refused || !self.practising()) {
            let hint = if self.writing.refused {
                "Only the pen writes now. Fingers can again once it has been away for 10 seconds."
            } else if self.pen_keeps_area().is_some() {
                "Write some words with the pen"
            } else {
                "Write some words"
            };
            self.renderer.text_centered(pixmap, hint, x + w / 2.0, y + h / 2.0, w, font_px * 0.72, p.text_dim);
        }
        // Those being read are on their way out.
        self.paint_strokes(pixmap, (x, y, w, h), f, p.text_dim, self.writing.queue.strokes().chain(self.practice_strokes()));
        self.paint_strokes(pixmap, (x, y, w, h), f, p.text, self.writing.ink.strokes().iter());
    }

    /// Strokes, cut off at the edges of the area: a pen that slips off it
    /// still draws, but not over the keys.
    fn paint_strokes<'a>(
        &self,
        pixmap: &mut PixmapMut,
        (x, y, w, h): (f32, f32, f32, f32),
        f: f32,
        color: Rgba,
        strokes: impl Iterator<Item = &'a Stroke>,
    ) {
        let mut strokes = strokes.peekable();
        if strokes.peek().is_none() {
            return;
        }
        let Some(mut area) = Pixmap::new(w as u32, h as u32) else { return };
        for stroke in strokes {
            let line: Vec<(f32, f32)> = stroke.iter().map(|p| (p.0 * f - x, p.1 * f - y)).collect();
            match line[..] {
                // A tap is a dot.
                [(x, y)] => self.renderer.fill_round_rect(&mut area.as_mut(), x - 2.0 * f, y - 2.0 * f, 4.0 * f, 4.0 * f, 2.0 * f, color),
                _ => self.renderer.polyline(&mut area.as_mut(), &line, 3.5 * f, color),
            }
        }
        self.renderer.blit(pixmap, &area, x, y);
    }
}
