//! Voice typing: what the microphone key does, what the strip shows, and
//! typing what was said. Where a dictation stands is up to `voice::Dictation`,
//! which has no Wayland code, and all the work happens outside this process.

use std::collections::VecDeque;

use super::*;
use crate::language_choice;
use crate::voice::{self, Dictation, Fetch, Link, News, Order, Store, Strip};

/// How often to look at the time while listening.
const TICK: Duration = Duration::from_millis(250);

/// Something typed while what was said before it is still on its way. What it
/// types depends on the text before it, so that isn't worked out yet.
pub(super) enum Later {
    /// `right`: clicked with the right button.
    Key {
        key: Key,
        right: bool,
    },
    /// The `label` that was picked from the alternates of `key`.
    Pick {
        key: Key,
        label: String,
    },
    /// A swipe that started on `key`.
    Swipe {
        key: Key,
        path: Box<SwipePath>,
    },
    Outputs(Vec<Output>),
}

#[derive(Default)]
pub(super) struct Speech {
    dictation: Dictation,
    link: Option<Link>,
    fetch: Option<Fetch>,
    /// The languages whose files were last asked for, so that a download that
    /// failed isn't tried again and again on its own.
    asked_for: Vec<&'static str>,
    waiting: VecDeque<Later>,
    last_id: u32,
    ticking: bool,
    /// What is typed now is the speech, or had its turn.
    in_turn: bool,
    /// What the strip shows since the last tick.
    shown: Option<Strip>,
    /// Told when the computer is about to sleep.
    watches_sleep: bool,
}

impl App {
    /// Never where a password may be asked for, nor for someone who hasn't
    /// logged in. In the practice nothing is typed.
    pub(super) fn voice_allowed(&self) -> bool {
        self.config.voice && !self.typing.is_password() && !self.nobody_is_here() && !self.practising()
    }

    /// The languages to listen for, that of the active layout first: a short
    /// word is taken to be in that one.
    fn voice_languages(&self) -> Vec<&'static str> {
        let engine = voice::find(&self.config.voice_engine);
        let choice = language_choice::resolve(&self.language_sources(), |language| engine.knows(language.code));
        let mut codes: Vec<&'static str> = choice.languages.iter().map(|language| language.code).collect();
        let active = self.keymap.as_ref().and_then(|keymap| Language::of_layout(keymap.layout_names().get(keymap.group as usize)?));
        codes.sort_by_key(|code| active.is_none_or(|active| active.code != *code));
        codes
    }

    /// Get what is missing for the languages in use, if voice typing is on.
    pub(super) fn follow_voice(&mut self) {
        if !self.config.voice || crate::config::greeter() {
            if self.speech.dictation.strip(Instant::now()).is_some() || self.speech.fetch.is_some() {
                self.dirty = true;
            }
            let (last_id, watches_sleep) = (self.speech.last_id, self.speech.watches_sleep);
            let speech = std::mem::replace(&mut self.speech, Speech { last_id, watches_sleep, ..Speech::default() });
            self.speech.ticking = speech.ticking;
            // The speech is gone, but the keys were meant.
            self.speech.waiting = speech.waiting;
            self.type_after_speech();
            return;
        }
        if self.keymap.is_none() {
            // The languages aren't known yet.
            return;
        }
        let mut languages = self.voice_languages();
        languages.sort();
        if languages != self.speech.asked_for && !self.speech.dictation.is_active() && !self.voice_ready() {
            let order = self.speech.dictation.fetch();
            self.obey_dictation([order]);
        }
    }

    /// Whether all the files are there.
    fn voice_ready(&self) -> bool {
        let engine = voice::find(&self.config.voice_engine);
        Store::of(engine).has_all(&engine.packs(&self.voice_languages()))
    }

    /// The microphone key, or `--voice`.
    pub(super) fn tap_voice(&mut self) {
        if !self.voice_allowed() {
            return;
        }
        self.feedback.tick();
        let ready = self.voice_ready();
        let order = self.speech.dictation.tap(ready, Instant::now());
        self.obey_dictation(order);
    }

    /// A tap on the message in the strip.
    fn tap_voice_message(&mut self) {
        if self.speech.dictation.dismiss() {
            self.tap_voice();
        }
        self.dirty = true;
    }

    fn obey_dictation(&mut self, orders: impl IntoIterator<Item = Order>) {
        self.dirty = true;
        for order in orders {
            match order {
                Order::Fetch => {
                    let tx = self.tx.clone();
                    let mut languages = self.voice_languages();
                    languages.sort();
                    let engine = voice::find(&self.config.voice_engine);
                    self.speech.fetch = Some(Fetch::start(engine, &languages, move |news| drop(tx.send(Msg::Voice(news)))));
                    self.speech.asked_for = languages;
                }
                Order::Listen => self.start_listening(),
                Order::Flush => self.ask_worker(&voice::Asked::Flush),
                Order::Stop => self.ask_worker(&voice::Asked::Stop),
                Order::Drop => self.speech.link = None,
                Order::Type(text) => self.type_speech(&text),
                Order::TypeWaiting => self.type_after_speech(),
            }
        }
    }

    fn ask_worker(&mut self, asked: &voice::Asked) {
        if let Some(link) = &mut self.speech.link {
            link.ask(asked);
        }
    }

    fn start_listening(&mut self) {
        self.speech.last_id = self.speech.last_id.wrapping_add(1);
        let tx = self.tx.clone();
        let engine = voice::find(&self.config.voice_engine);
        match Link::start(self.speech.last_id, engine.name(), &self.voice_languages(), move |news| drop(tx.send(Msg::Voice(news)))) {
            Ok(link) => self.speech.link = Some(link),
            Err(trouble) => self.speech.dictation.fail(trouble),
        }
        if !self.speech.watches_sleep {
            self.speech.watches_sleep = true;
            kde::watch_sleep(self.tx.clone());
        }
        if !self.speech.ticking {
            self.speech.ticking = true;
            let tick = |_, _: &mut (), app: &mut App| app.tick_voice();
            self.speech.ticking = self.loop_handle.insert_source(Timer::from_duration(TICK), tick).is_ok();
        }
    }

    fn tick_voice(&mut self) -> TimeoutAction {
        let now = Instant::now();
        let orders = self.speech.dictation.tick(Duration::from_secs(self.config.voice_silence_s), now);
        if !orders.is_empty() {
            self.obey_dictation(orders);
        }
        let shown = self.speech.dictation.strip(now);
        if shown != self.speech.shown {
            self.speech.shown = shown;
            self.dirty = true;
        }
        self.speech.ticking = self.speech.dictation.needs_ticks();
        if self.speech.ticking { TimeoutAction::ToDuration(TICK) } else { TimeoutAction::Drop }
    }

    /// Something from the worker, or from the download.
    pub(super) fn voice_news(&mut self, news: News) {
        if let News::Said { id, said: voice::Said::Bands(bands) } = &news {
            // That is for the waves alone.
            if self.speech.link.as_ref().is_some_and(|link| link.id == *id) && self.voice_allowed() {
                self.show_bands(bands);
            }
            return;
        }
        let before = self.speech.dictation.strip(Instant::now());
        match news {
            News::Fetching { done, total } => self.speech.dictation.fetching(done, total),
            News::Fetched(result) => {
                self.speech.fetch = None;
                self.speech.dictation.fetched(result);
                // Another language may have come meanwhile.
                self.follow_voice();
            }
            // An old one's last words are for nobody.
            News::Said { id, .. } if self.speech.link.as_ref().is_none_or(|link| link.id != id) => return,
            News::Said { said, .. } => {
                if !self.voice_allowed() {
                    self.drop_speech();
                    return;
                }
                let orders = self.speech.dictation.said(said, Instant::now());
                if !orders.is_empty() {
                    self.obey_dictation(orders);
                }
            }
        }
        // Not for every level.
        self.dirty |= before != self.speech.dictation.strip(Instant::now());
    }

    /// Type a piece of what was said, like words written by hand.
    fn type_speech(&mut self, text: &str) {
        dlog(format!("voice: {} words", text.split(' ').count()));
        let (joins, _) = self.before_guess();
        self.typing.set_field_before(self.sink.before_cursor());
        let words = text.split(' ').filter(|word| !word.is_empty()).map(str::to_string).collect();
        let vocabulary = &self.vocabulary;
        let out = self.typing.spoken(words, joins, |word| vocabulary.in_lowercase(word));
        self.send_in_turn(out);
    }

    /// The speech is typed: go on with what was pressed after it.
    fn type_after_speech(&mut self) {
        while let Some(later) = self.speech.waiting.pop_front() {
            self.do_later(later);
        }
    }

    fn do_later(&mut self, later: Later) {
        let out = match later {
            Later::Key { key, right } => self.compute(&key, right).0,
            Later::Outputs(outputs) => outputs,
            Later::Pick { key, label } => {
                let (_, typed) = self.compute(&key, false);
                self.typing.pick_alternate(&typed.unwrap_or_default(), &label)
            }
            Later::Swipe { key, path } => {
                let (outputs, typed) = self.compute(&key, false);
                let typed = typed.unwrap_or_default();
                let learned = self.take_back_press(&typed, outputs);
                self.send_in_turn(learned);
                self.guess_swipe(&path, &typed)
            }
        };
        self.send_in_turn(out);
    }

    /// `key` types something now. Whether that has to wait for what was said
    /// before it, and will.
    pub(super) fn key_waits_for_speech(&mut self, key: &Key) -> bool {
        let waits = self.waits_for_speech();
        if waits {
            self.speech.waiting.push_back(Later::Key { key: key.clone(), right: false });
        }
        waits
    }

    /// Do it now, or once what was said before it is typed.
    pub(super) fn after_what_was_said(&mut self, later: Later) {
        if self.waits_for_speech() {
            self.speech.waiting.push_back(later);
        } else {
            self.do_later(later);
        }
    }

    fn send_in_turn(&mut self, outputs: Vec<Output>) {
        self.speech.in_turn = true;
        self.send_quiet(outputs);
        self.speech.in_turn = false;
    }

    /// Whether what is typed now has to wait for what was said before it.
    fn waits_for_speech(&mut self) -> bool {
        let (waits, order) = self.speech.dictation.key(Instant::now());
        self.obey_dictation(order);
        waits
    }

    /// What a hold or a swipe that starts on `key` begins with, if either can.
    /// Only for show: what it types is found out later.
    fn begins_with(&mut self, key: &Key) -> Option<String> {
        match &key.kind {
            Kind::Text(text) => Some(text.clone()),
            Kind::Char => {
                let (shift, caps) = (self.typing.shift_held(), self.typing.caps());
                self.keymap.as_mut()?.label(key.code, shift, caps)
            }
            _ => (self.config.arrow_hold_nav && layout::nav_key(key.code).is_some()).then(String::new),
        }
    }

    /// A press on `target`. If what was said before it isn't typed yet, that is
    /// asked for now, while the finger may still go on to a hold or a swipe.
    /// Whether the press is dealt with.
    pub(super) fn press_waits_for_speech(&mut self, target: Target, right: bool) -> bool {
        if matches!(target, Target::Suggestion(_)) && self.voice_in_strip().is_some() {
            self.tap_voice_message();
            return true;
        }
        let (key, place) = match target {
            Target::Key(r, i) => (Some(self.rows[r][i].clone()), Some((r, i))),
            _ => (None, None),
        };
        // A right click only types on characters.
        let Some(key) = press::waits(target, key).filter(|key| !right || key.kind == Kind::Char) else { return false };
        if !self.waits_for_speech() {
            return false;
        }
        if key.kind == Kind::Space && self.config.spacebar_cursor && !right {
            // It types when it is let go, unless it moves the cursor.
            return false;
        }
        self.feedback.tick();
        let Some((r, i)) = place.filter(|_| !right) else {
            self.speech.waiting.push_back(Later::Key { key, right });
            return true;
        };
        if let Some(typed) = self.begins_with(&key) {
            self.press_typed = Some((key.code, typed.clone())).filter(|(_, typed)| !typed.is_empty());
            self.start_hold(r, i, HoldKind::Popup(PendingPress { typed, does: Pending::Later(key) }));
            return true;
        }
        let repeats = layout::REPEAT_KEYS.contains(&key.code) && !self.typing.mods().has_one_shot();
        self.arm_backspace_swipe(key.code);
        self.speech.waiting.push_back(Later::Key { key, right });
        if repeats {
            self.start_repeat(r, i);
        }
        true
    }

    /// The same for what is typed in any other way: an emoji, a paste, the end
    /// of a press that began before. Gives back what may go out now.
    pub(super) fn after_speech(&mut self, outputs: Vec<Output>) -> Option<Vec<Output>> {
        let types = |output: &Output| matches!(output, Output::Text(_) | Output::Key { .. } | Output::Replace { .. });
        if self.speech.in_turn || !outputs.iter().any(types) || !self.waits_for_speech() {
            return Some(outputs);
        }
        self.speech.waiting.push_back(Later::Outputs(outputs));
        None
    }

    /// Forget what is being said, and the keys pressed after it: they were for
    /// a field that is gone, or for nobody to see.
    pub(super) fn drop_speech(&mut self) {
        self.dirty |= self.speech.dictation.is_active();
        self.speech.link = None;
        self.speech.waiting.clear();
        self.speech.dictation.cancel(Instant::now());
    }

    /// The same without a message about it: the user chose something else.
    pub(super) fn drop_speech_quietly(&mut self) {
        let was_active = self.speech.dictation.is_active();
        self.drop_speech();
        if was_active {
            self.speech.dictation.dismiss();
        }
    }

    /// Stop listening, and type what was said.
    pub(super) fn finish_speech(&mut self) {
        let order = self.speech.dictation.finish(Instant::now());
        if order.is_some() {
            self.obey_dictation(order);
        }
    }

    pub(super) fn listening(&self) -> bool {
        self.speech.dictation.is_listening()
    }

    /// What the strip shows about voice typing, in place of suggestions.
    pub(super) fn voice_in_strip(&self) -> Option<Strip> {
        if self.voice_allowed() { self.speech.dictation.strip(Instant::now()) } else { None }
    }

    /// Paint `strip` over the slots of the suggestions: on a split keyboard,
    /// over those of the side with more room.
    pub(super) fn paint_voice(&mut self, pixmap: &mut PixmapMut, strip: &Strip, f: f32, px: f32) {
        let Some(rect) = self.voice_rect() else { return };
        let p = self.palette();
        let (mut x, y, mut w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
        self.renderer.fill_round_rect(pixmap, x, y, w, h, 6.0 * f, p.suggestion);
        let (pad, cy) = (8.0 * f, y + h / 2.0);
        if let Some(language) = self.speech.dictation.language() {
            // Which language it is taken for: the globe changes the first one.
            let (code, small) = (language.to_uppercase(), px * 0.8);
            let code_w = self.renderer.text_width(&code, small);
            self.renderer.text(pixmap, &code, x + pad, cy, code_w + 1.0, small, p.text_dim);
            (x, w) = (x + pad + code_w, w - pad - code_w);
        }
        let room = (w - 2.0 * pad).max(1.0);
        match strip {
            Strip::Message(text) => self.renderer.text_centered(pixmap, text, x + w / 2.0, cy, room, px, p.text_dim),
            Strip::Text(text) => {
                // The newest words, as many as fit.
                let words: Vec<&str> = text.split(' ').collect();
                let fits =
                    |from: usize, renderer: &mut Renderer| renderer.text_width(&format!("… {}", words[from..].join(" ")), px) <= room;
                let from = (0..words.len()).find(|from| fits(*from, &mut self.renderer)).unwrap_or(words.len().saturating_sub(1));
                let shown = if from == 0 { text.clone() } else { format!("… {}", words[from..].join(" ")) };
                self.renderer.text(pixmap, &shown, x + pad, cy, room, px, p.text);
            }
        }
    }

    /// Where that is.
    fn voice_rect(&self) -> Option<Rect> {
        let (start, width) = self.key_area();
        let middle = start + width / 2.0;
        let slots = self.hits.iter().filter(|(_, target)| matches!(target, Target::Suggestion(_))).map(|(rect, _)| *rect);
        let split = self.split_active();
        let (left, right): (Vec<Rect>, Vec<Rect>) = slots.partition(|rect| !split || rect.x < middle);
        let across = |rects: Vec<Rect>| {
            let end = rects.iter().map(|rect| rect.x + rect.w).fold(0.0, f32::max);
            rects.into_iter().min_by(|a, b| a.x.total_cmp(&b.x)).map(|first| Rect { w: end - first.x, ..first })
        };
        [across(left), across(right)].into_iter().flatten().max_by(|a, b| a.w.total_cmp(&b.w))
    }
}
