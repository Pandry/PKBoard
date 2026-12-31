//! What a click types. Takes a key or suggestion click and returns what to
//! send; knows nothing about Wayland, uinput or the screen, so it can be tested
//! against real XKB layouts.

use std::ops::Range;
use std::time::{Duration, Instant};

use crate::corrections::Guess;
use crate::handwriting::marks;
use crate::handwriting::{self, phrase::Other};
use crate::keymap::{self, SystemKeymap, Typed};
use crate::layout::{self, Action, Key, Kind};
use crate::modifiers::Modifiers;
use crate::{predict, sentences};

/// How quickly the second space of `double_space_period` must follow. Two
/// deliberate taps on a touch keyboard are slower than on a real one.
const DOUBLE_SPACE: Duration = Duration::from_millis(700);

/// Something for the app to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Type text: through the input method when a text field is focused,
    /// otherwise as key presses on the system layout.
    Text(String),
    /// Tap a key through uinput with these keys held.
    Key { code: u16, held: Vec<u16> },
    /// Replace `delete`, just typed, with `text`.
    Replace { delete: String, text: String },
    /// Remember a finished word for suggestions.
    Learn(String),
    /// Remember that the second word was typed right after the first.
    LearnPair(String, String),
    /// Remember that the third word was typed right after the other two.
    LearnPhrase([String; 3]),
    /// Remember that a `word` swiped or written stayed, after it was picked
    /// over `wrong`. The field shows it as `shown`: "l'acqua".
    Kept { by: Guess, shown: String, word: String, wrong: Vec<String> },
    /// Remember that such a word was deleted right away.
    Deleted(Guess, String),
    /// Several words typed at once: `learn` this once the field shows them,
    /// and `learn_after` if it also shows the ones `before` them.
    Together { shown: String, learn: Vec<Output>, before: Vec<String>, learn_after: Vec<Output> },
    /// A media row entry that isn't a key: run a command, open a URL,
    /// launch an app. The app runs it; the field sees nothing.
    Action(Action),
}

impl Output {
    /// Something to remember, and nothing to send.
    pub fn is_learning(&self) -> bool {
        matches!(
            self,
            Output::Learn(_)
                | Output::LearnPair(..)
                | Output::LearnPhrase(_)
                | Output::Kept { .. }
                | Output::Deleted(..)
                | Output::Together { .. }
        )
    }
}

/// That `word` was typed right after the words in `before`, the last of them
/// nearest to it.
fn learn_next(before: &[String], word: &str) -> Vec<Output> {
    let mut out = Vec::new();
    if let [.., previous] = before {
        out.push(Output::LearnPair(previous.clone(), word.into()));
    }
    if let [.., earlier, previous] = before {
        out.push(Output::LearnPhrase([earlier.clone(), previous.clone(), word.into()]));
    }
    out
}

/// `before`, with `word` after it: the last two words.
fn followed_by(mut before: Vec<String>, word: String) -> Vec<String> {
    before.push(word);
    before.drain(..before.len().saturating_sub(2));
    before
}

/// The same for a `marked` word, which is `word` without its punctuation.
fn followed_by_written(before: Vec<String>, word: &str, marked: &str) -> Vec<String> {
    let mut before = marks::followed(before, word.to_string(), marked);
    before.drain(..before.len().saturating_sub(2));
    before
}

#[derive(Default)]
pub struct Typing {
    mods: Modifiers,
    /// Samsung-style modifier taps (`modifier_tap`): a tap cycles
    /// off → one-shot → locked → off and a locked Shift is caps.
    /// Off: a tap sends the modifier alone; a long press cycles.
    tap_mode: bool,
    /// The modifiers `tap_mode` applies to (`tap_modifiers`): a tap on the
    /// rest sends the modifier alone — the usual fire-once keys like Super.
    tap_mods: Vec<u16>,
    /// When a modifier's one-shot was tapped on, for the double-tap-to-lock
    /// window: a quick second tap locks (Shift's caps rule, now general).
    mod_tap_at: Option<(u16, Instant)>,
    /// `caps_double_tap_ms`: Shift's one-shot + a tap inside it is caps;
    /// outside it, off.
    caps_window: Duration,
    /// The word being typed, for suggestions.
    word: String,
    /// The last finished word, while only a space has come after it, and
    /// before it the one it followed in the same way, if any: next words are
    /// suggested for them, and the next word is learned as following them.
    previous: Vec<String>,
    /// A password or other sensitive field: learn nothing.
    pub sensitive: bool,
    /// The screen itself asks for a password: the lock or login screen, whose
    /// fields may not say that they are sensitive.
    password_screen: bool,
    /// The last thing typed was an accepted suggestion and the space after
    /// it, so punctuation typed next replaces that space ("hello ." -> "hello.").
    auto_space: bool,
    /// What a digit or symbol ended (see `Undo`), until the next key.
    restorable: Option<Undo>,
    /// The last thing typed was a swiped word, until the next key.
    swiped: Option<Swiped>,
    /// What was swiped or written and deleted here, in lowercase: another try at the
    /// same place means none of it. Until the next key that isn't a swipe.
    rejected: Vec<String>,
    /// `rejected` before the last key, for a press that became a swipe.
    rejected_before: Vec<String>,
    /// `last_char` before the last key, for a press that became a swipe.
    char_before: Option<char>,
    /// The last key undid a digit or symbol (see `Undo`).
    undid: bool,
    /// `auto_caps`: a sentence start arms a one-shot Shift.
    auto_caps: bool,
    /// `double_space_period`: a second space right after a word types ". ".
    double_space: bool,
    /// The "?123" symbols layer is up: Char keys type `symbol_label`.
    symbols: bool,
    /// The last character a key sent, for sentence boundaries.
    last_char: Option<char>,
    /// What preceded the last space emitted, and when.
    last_space: Option<(char, Instant)>,
    /// The sink's view of the text before the cursor, refreshed at each
    /// press: a key can check the real field where our own bookkeeping
    /// was cleared (a backspace, a field reset). `last_char` fills in
    /// where the field can't be read.
    field_before: Option<String>,
    /// The ". " a double space just made: the very next Backspace undoes
    /// it into "  ".
    period_undo: bool,
    /// A sentence boundary was just typed: arm Shift after the key's
    /// modifiers clear (see `sentence_start`).
    cap_next: bool,
    /// The symbols layer is the pane to write words on by hand: Space and
    /// Enter don't leave it, as more words follow.
    writing: bool,
    /// Shift is on because of `auto_caps`, not a tap.
    auto_shift: bool,
    /// Digits typed while Alt is armed stack into an altcode — the OEM
    /// page by default, the ANSI page with a leading zero, or raw hex
    /// once `+` opens that run. A non-digit key — or Alt again — commits
    /// the mapped char.
    /// A pending altcode: the accumulated value, its page, digits typed.
    alt_code: Option<(u32, AltKind, u8)>,
    /// `altcodes`: whether Alt + digits stacks a code at all.
    altcodes: bool,
}

/// The state before a digit or symbol ended a word (or the chain after a
/// word's space). If the very next key is Backspace, it deletes that one
/// character and this comes back, undoing a misclick on the number row just
/// below the suggestion strip. Learning the ended word waits for that key.
struct Undo {
    word: String,
    previous: Vec<String>,
    /// Learning held back; sent on any key but Backspace.
    learn: Vec<Output>,
}

/// A swiped word, or some written by hand, typed with a space after each. The
/// next key decides if they were right: Backspace deletes them all, a pick
/// from the strip replaces the one it is for, and anything else learns them.
struct Swiped {
    words: Vec<Guessed>,
    /// What the first was joined to: "l'" in "l'acqua".
    joined: String,
    /// The finished words before them, as in `Typing::previous`.
    before: Vec<String>,
    /// What else they could be, best first.
    others: Vec<Other>,
    /// How they were typed. `None`: they were spoken, and nothing is learned
    /// of them.
    by: Option<Guess>,
    /// All that was there before a pick replaced some of it.
    replaced: Vec<String>,
    /// Words after the end of a sentence get a capital. It goes again with the
    /// full stop, so neither `meant` nor `others` have it.
    capitals: bool,
}

/// One of the words.
struct Guessed {
    /// With the punctuation around it.
    word: String,
    /// The same without the capital that the start of a sentence gave it.
    meant: String,
    /// The words that this one was picked over.
    wrong: Vec<String>,
}

impl Guessed {
    fn new(word: &str) -> Self {
        Guessed { word: word.into(), meant: word.into(), wrong: Vec::new() }
    }
}

/// "(hello" -> "(Hello".
fn capitalized(marked: &str) -> String {
    let word = marks::unopened(marked);
    format!("{}{}", &marked[..marked.len() - word.len()], predict::capitalized(word))
}

impl Swiped {
    fn new(by: Option<Guess>, words: Vec<String>, others: Vec<Other>) -> Self {
        let words = words.iter().map(|word| Guessed::new(word)).collect();
        Swiped { words, joined: String::new(), before: Vec::new(), others, by, replaced: Vec::new(), capitals: false }
    }

    /// The words from `place` on, as they were typed.
    fn text(&self, place: usize) -> String {
        let spaced = |word: &str| format!("{word}{}", if marks::opens_next(word) { "" } else { " " });
        self.words.iter().skip(place).map(|guessed| spaced(&guessed.word)).collect()
    }

    /// Give the words that start a sentence a capital, and only those.
    fn start_sentences(&mut self) {
        if !self.capitals {
            return;
        }
        let mut starts = false;
        for guessed in &mut self.words {
            guessed.word = if starts { capitalized(&guessed.meant) } else { guessed.meant.clone() };
            starts = sentences::ends(&guessed.word);
        }
    }

    /// `other` as it would be typed.
    fn shown(&self, other: &Other) -> String {
        let before = other.at.start.checked_sub(1).and_then(|before| self.words.get(before));
        let starts = self.capitals && before.is_some_and(|before| sentences::ends(&before.word));
        if starts { capitalized(&other.text) } else { other.text.clone() }
    }

    /// Which of the others the strip shows as `text`.
    fn find(&self, text: &str) -> Option<usize> {
        self.others.iter().position(|other| self.shown(other) == text)
    }

    /// All of it with `other` in its place, to compare, in lowercase.
    fn text_with(&self, other: &Other) -> String {
        let mut words: Vec<&str> = self.words.iter().map(|guessed| guessed.word.as_str()).collect();
        words.splice(other.at.clone(), [other.text.as_str()]);
        words.iter().map(|word| format!("{word} ")).collect::<String>().to_lowercase()
    }

    /// Put one of `others` in its place, and offer what was there instead.
    /// Returns where it is now, and the words that were there.
    fn swap(&mut self, other: usize) -> (Range<usize>, Vec<Guessed>) {
        let Other { at, text } = self.others.remove(other);
        let new: Vec<Guessed> = text.split(' ').map(Guessed::new).collect();
        let now = at.start..at.start + new.len();
        let was: Vec<Guessed> = self.words.splice(at.clone(), new).collect();
        // Those for the same words still fit, and those for words after them
        // once moved along.
        self.others.retain(|other| other.at == at || other.at.end <= at.start || other.at.start >= at.end);
        for other in &mut self.others {
            if other.at == at {
                other.at = now.clone();
            } else if other.at.start >= at.end {
                other.at = other.at.start - at.end + now.end..other.at.end - at.end + now.end;
            }
        }
        let text = was.iter().map(|guessed| guessed.meant.as_str()).collect::<Vec<_>>().join(" ");
        self.others.insert(0, Other { at: now.clone(), text });
        (now, was)
    }

    /// One of `others` was picked.
    fn pick(&mut self, other: usize) {
        self.replaced.push(self.text(0));
        let (now, was) = self.swap(other);
        // A space more or less says nothing about any word.
        if let ([new], Ok([old])) = (&mut self.words[now], <[Guessed; 1]>::try_from(was)) {
            new.wrong = old.wrong;
            new.wrong.push(marks::bare(&old.meant).to_string());
            // Picked again after all, or only its punctuation or a capital was
            // wrong.
            let picked = marks::bare(&new.word).to_lowercase();
            new.wrong.retain(|word| word.to_lowercase() != picked);
        }
    }

    /// What was just deleted here can't be meant: take the best that wasn't,
    /// and offer the others last, but still offer them.
    fn avoid(&mut self, rejected: &[String]) {
        if rejected.contains(&self.text(0).to_lowercase())
            && let Some(other) = self.others.iter().position(|other| !rejected.contains(&self.text_with(other)))
        {
            self.swap(other);
        }
        let mut others = std::mem::take(&mut self.others);
        others.sort_by_cached_key(|other| rejected.contains(&self.text_with(other)));
        self.others = others;
    }

    /// What there is to learn, as all of it stayed.
    fn learned(mut self) -> Vec<Output> {
        let Some(by) = self.by else { return Vec::new() };
        // A number isn't learned, and at the end it isn't looked for either.
        let is_word = |guessed: &Guessed| guessed.word.contains(char::is_alphabetic);
        self.words.truncate(self.words.iter().rposition(is_word).map_or(0, |last| last + 1));
        let mut joined = self.joined;
        // What reaches back to the words before these is apart.
        let (mut learn, mut learn_after, mut previous) = (Vec::new(), Vec::new(), self.before.clone());
        let shown = self.words.iter().map(|guessed| guessed.word.as_str()).collect::<Vec<_>>().join(" ");
        let shown = format!("{joined}{}", marks::unclosed(&shown));
        let several = self.words.len() > 1;
        for (place, Guessed { word: marked, wrong, .. }) in self.words.into_iter().enumerate() {
            let word = marks::bare(&marked).to_string();
            let shown = std::mem::take(&mut joined) + &word;
            if marks::opens(&marked) {
                previous.clear();
            }
            if !word.is_empty() {
                for output in learn_next(&previous, &shown) {
                    let back = if let Output::LearnPhrase(_) = output { 2 } else { 1 };
                    if back > place { &mut learn_after } else { &mut learn }.push(output);
                }
                learn.push(Output::Learn(shown.clone()));
                learn.push(Output::Kept { by, shown: shown.clone(), word, wrong });
            }
            previous = followed_by_written(previous, &shown, &marked);
        }
        if several {
            vec![Output::Together { shown, learn, before: self.before, learn_after }]
        } else {
            learn_after.extend(learn);
            learn_after
        }
    }
}

/// What an Alt + digits run builds: the OEM page (CP437) by default,
/// the ANSI page (CP1252) after a leading zero, or a raw Unicode code
/// point once `+` opens a hex run — EnableHexNumpad's convention.
#[derive(Clone, Copy, PartialEq)]
pub enum AltKind {
    Oem,
    Ansi,
    Hex,
}

impl Typing {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the word being typed, for previews (`--render-png`).
    pub fn set_word(&mut self, word: &str) {
        self.word = word.to_string();
    }

    pub fn word(&self) -> &str {
        &self.word
    }

    /// The last of `before`, if any.
    #[cfg(test)]
    pub fn previous(&self) -> Option<&str> {
        self.previous.last().map(String::as_str)
    }

    /// The finished words that the next one follows: at most two, the last of
    /// them nearest to it.
    pub fn before(&self) -> Vec<&str> {
        self.previous.iter().map(String::as_str).collect()
    }

    /// The same for words swiped or written now, which end one typed so far. `joins`: that
    /// takes the next one without a space ("l'").
    pub fn before_guess(&self, joins: bool) -> Vec<&str> {
        let ended = Some(self.word()).filter(|word| !word.is_empty() && !joins);
        self.before().into_iter().chain(ended).collect()
    }

    /// The words just finished, the last one first, each with what came after
    /// it: several if they were written by hand together.
    pub fn finished(&self) -> Vec<(String, String)> {
        match &self.swiped {
            _ if self.sensitive => Vec::new(),
            Some(swiped) if swiped.by.is_none() => Vec::new(),
            Some(swiped) if swiped.words.len() > 1 || swiped.by == Some(Guess::Writing) => {
                let parts = swiped.words.iter().enumerate().rev().map(|(place, guessed)| {
                    let word = marks::bare(&guessed.word);
                    let closing = &guessed.word[marks::unclosed(&guessed.word).len()..];
                    let joined = if place == 0 { swiped.joined.as_str() } else { "" };
                    (format!("{joined}{word}"), format!("{closing} {}", swiped.text(place + 1)))
                });
                parts.filter(|(word, _)| !word.is_empty()).collect()
            }
            _ => self.previous.last().into_iter().map(|word| (word.clone(), " ".to_string())).collect(),
        }
    }

    /// Whether the "?123" symbols layer is up.
    pub fn symbols(&self) -> bool {
        self.symbols
    }

    /// Force the layer — a settings change can turn it off under the pane.
    pub fn set_symbols(&mut self, on: bool) {
        self.symbols = on;
        self.writing = false;
    }

    /// `altcodes`: whether Alt + digits stacks a code point at all.
    pub fn set_altcodes(&mut self, on: bool) {
        self.altcodes = on;
        if !on {
            self.alt_code = None;
        }
    }

    /// The altcode run's value, kind, and the char it would type.
    pub fn alt_code(&self) -> Option<(u32, AltKind, char)> {
        let (code, kind, _) = self.alt_code?;
        let c = match kind {
            AltKind::Ansi => crate::altcodes::char_for(code, true),
            AltKind::Oem => crate::altcodes::char_for(code, false),
            AltKind::Hex => char::from_u32(code).filter(|c| !c.is_control()),
        }?;
        Some((code, kind, c))
    }

    /// Drop a pending altcode — a hidden or refocused board starts clean.
    pub fn alt_reset(&mut self) {
        self.alt_code = None;
    }

    /// Caps lock: under `tap_mode` a locked Shift is caps (letters only,
    /// not shifted digits).
    pub fn caps(&self) -> bool {
        self.mods.active().iter().any(|&m| layout::is_shift(m) && self.tap_cycles(m) && self.mods.is_locked(m))
    }

    pub fn mods_mut(&mut self) -> &mut Modifiers {
        &mut self.mods
    }

    pub fn mods(&self) -> &Modifiers {
        &self.mods
    }

    /// A modifier other than Shift is on, so keys go out as shortcuts.
    pub fn command_active(&self) -> bool {
        self.command_modifier().is_some()
    }

    /// The command modifier that is on, so its shortcut hints can show.
    pub fn command_modifier(&self) -> Option<u16> {
        self.mods.emit_active().into_iter().find(|&m| !layout::is_shift(m))
    }

    /// Shift counts as held for what a key types: a one-shot always does;
    /// under `tap_mode` a locked Shift is caps instead of a held Shift.
    pub fn shift_held(&self) -> bool {
        self.mods.active().iter().any(|&m| layout::is_shift(m) && (!self.tap_cycles(m) || !self.mods.is_locked(m)))
    }

    /// A Shift modifier is on at all (one-shot or locked).
    pub fn shift_active(&self) -> bool {
        self.mods.active().iter().any(|&m| layout::is_shift(m))
    }

    /// What is typed here is a password, or may be one: it goes out exactly
    /// as tapped, with no automatic capitals or periods.
    pub fn is_password(&self) -> bool {
        self.sensitive || self.password_screen
    }

    /// The field said what it is: `sensitive` or not. Some fields report their
    /// text first, and an empty one has armed Shift by then.
    pub fn set_sensitive(&mut self, sensitive: bool) {
        self.sensitive = sensitive;
        self.drop_auto_shift();
    }

    /// Set `password_screen`.
    pub fn set_password_screen(&mut self, on: bool) {
        self.password_screen = on;
        self.drop_auto_shift();
    }

    /// Where passwords are typed, only a Shift the user tapped counts.
    fn drop_auto_shift(&mut self) {
        if self.is_password() && std::mem::take(&mut self.auto_shift) {
            self.mods.consume(layout::MOD_SHIFT_L);
        }
    }

    /// Clear one-shot modifiers; locked ones stay.
    pub fn clear_mods(&mut self) {
        self.auto_shift = false;
        self.mods.clear_one_shot();
    }

    /// Set the `modifier_tap` mode.
    pub fn set_tap_mode(&mut self, tap_mode: bool) {
        self.tap_mode = tap_mode;
    }

    /// Set the `tap_modifiers` list (`tap_mode` must also be on).
    pub fn set_tap_modifiers(&mut self, mods: Vec<u16>) {
        self.tap_mods = mods;
    }

    /// Whether a tap on `code` cycles one-shot → locked → off (vs. sending
    /// the modifier alone). Fn always does — a lone KEY_FN press types
    /// nothing, so arming is the only useful tap — and the linked Shift
    /// reads as its `shift` name.
    pub fn tap_cycles(&self, code: u16) -> bool {
        code == layout::KEY_FN || (self.tap_mode && self.tap_mods.contains(&layout::canonical_modifier(code)))
    }

    /// `caps_double_tap_ms`.
    pub fn set_caps_window(&mut self, ms: u64) {
        self.caps_window = Duration::from_millis(ms);
    }

    /// Set `auto_caps`.
    pub fn set_auto_caps(&mut self, on: bool) {
        self.auto_caps = on;
    }

    /// Set `double_space_period`.
    pub fn set_double_space(&mut self, on: bool) {
        self.double_space = on;
    }

    /// The sink's view of the text before the cursor (see `field_before`).
    pub fn set_field_before(&mut self, text: Option<String>) {
        self.field_before = text;
    }

    /// A sentence start (an empty field, after ". "/"! "/"? ", or a
    /// newline): `auto_caps` one-shots Shift for the next letter. Never disarms.
    /// Not in a password.
    pub fn sentence_start(&mut self) {
        if self.auto_caps && !self.is_password() && !self.shift_active() && !self.caps() {
            self.auto_shift = true;
            self.mods.arm(layout::MOD_SHIFT_L);
        }
    }

    /// A click on a modifier. One that's on (one-shot or locked) turns off;
    /// otherwise the key is sent on its own, like tapping the physical key
    /// (Super opens the launcher). Other modifiers are neither added nor used up.
    fn modifier_click(&mut self, code: u16) -> Vec<Output> {
        if self.mods.is_active(code) {
            self.mods.release(code);
            return Vec::new();
        }
        let mut out = vec![Output::Key { code, held: Vec::new() }];
        out.extend(self.end_word(false));
        out
    }

    /// The user pressed a modifier: from here on Shift is as they set it.
    fn touched_modifier(&mut self, code: u16) {
        if layout::is_shift(code) {
            self.auto_shift = false;
        }
    }

    /// Turn off modifiers whose key is no longer on the keyboard (AltGr after
    /// a switch to a layout without it): nothing could turn them off again.
    pub fn drop_mods(&mut self, present: impl Fn(u16) -> bool) {
        self.mods.retain(present);
    }

    /// The text field changed under us (focus moved, the app reset its
    /// content): forget the word, and a dead key waiting for its letter,
    /// which the app never saw. Learns nothing.
    pub fn field_reset(&mut self, keymap: Option<&mut SystemKeymap>) -> Vec<Output> {
        if let Some(km) = keymap {
            km.reset_compose();
        }
        // A reset can also mean that learning has just been enabled.
        // Do not flush undo's previous word into the new state.
        self.restorable = None;
        self.swiped = None;
        self.rejected.clear();
        self.last_char = None;
        self.last_space = None;
        self.period_undo = false;
        self.cap_next = false;
        self.end_word(false)
    }

    /// A long press (or right click) on a modifier. On a tap-cycling
    /// modifier the cycle is the tap; its long press instead sends the
    /// modifier alone — except Shift, where it engages caps (locked
    /// Shift). On the rest a long press cycles off → one-shot → locked →
    /// off: the "hold to arm" gesture for fire-once keys like Super.
    pub fn long_press(&mut self, code: u16) -> Vec<Output> {
        self.touched_modifier(code);
        // Fn never emits — a long press cycles arm → lock → off like a
        // fire-once key's.
        if !self.tap_cycles(code) || code == layout::KEY_FN {
            self.mods.cycle(code);
            return Vec::new();
        }
        if layout::is_shift(code) {
            self.mods.lock(code);
            Vec::new()
        } else if self.mods.is_active(code) {
            self.mods.release(code);
            Vec::new()
        } else {
            vec![Output::Key { code, held: Vec::new() }]
        }
    }

    pub fn cancel_long_press(&mut self, code: u16, previous: crate::modifiers::Latch) {
        self.mods.restore(code, previous);
    }

    /// A finger rests on a modifier while others type: on until it lifts.
    /// Not a lock, so a held Shift is not caps under tap mode.
    pub fn hold_modifier(&mut self, code: u16) {
        self.touched_modifier(code);
        self.mods.hold(code);
    }

    /// The finger lifted.
    pub fn release_modifier(&mut self, code: u16) {
        self.mods.release(code);
    }

    /// End the current word, learning it if `learn` and it's worth learning.
    /// Anything but a space after it (see `finish_word`) means no next words.
    pub fn end_word(&mut self, learn: bool) -> Vec<Output> {
        self.finish_word(learn, false)
    }

    /// End the current word. `then_space`: a space followed it, so it stays
    /// as the previous word for next-word suggestions.
    fn finish_word(&mut self, learn: bool, then_space: bool) -> Vec<Output> {
        self.auto_space = false;
        let mut out = self.flush_undo();
        let word = std::mem::take(&mut self.word);
        let previous = std::mem::take(&mut self.previous);
        if !learn || self.sensitive || word.is_empty() {
            return out;
        }
        out.extend(learn_next(&previous, &word));
        // One-letter words are too short to suggest, but "I" and "a" still pair.
        if word.chars().count() > 1 {
            out.push(Output::Learn(word.clone()));
        }
        if then_space {
            self.previous = followed_by(previous, word);
        }
        out
    }

    /// A Backspace as the next key would undo the last key (see `Undo`).
    pub fn can_undo(&self) -> bool {
        self.restorable.is_some()
    }

    /// The last key was a Backspace that undid a digit or symbol.
    pub fn undid(&self) -> bool {
        self.undid
    }

    /// Give up the chance to undo: the held-back learning goes out.
    fn flush_undo(&mut self) -> Vec<Output> {
        let mut out = self.restorable.take().map(|undo| undo.learn).unwrap_or_default();
        if self.swiped.is_some() {
            // This try stayed.
            self.rejected.clear();
            self.rejected_before.clear();
        }
        if let Some(swiped) = self.swiped.take()
            && !self.sensitive
        {
            out.extend(swiped.learned());
        }
        out
    }

    /// Whether the field shows the word just swiped right before the cursor.
    fn shows_swiped(&self) -> bool {
        let Some(swiped) = &self.swiped else { return false };
        self.field_before.as_ref().is_some_and(|before| before.ends_with(&swiped.text(0)))
    }

    /// What was just swiped or written is being deleted: go back to before it,
    /// and note it as wrong, with the words it was picked over. Of several
    /// words, or a word and its punctuation, nobody knows which was wrong, so
    /// only this very text is.
    fn reject_swiped(&mut self) -> Vec<Output> {
        let Some(mut swiped) = self.swiped.take() else { return Vec::new() };
        swiped.replaced.push(swiped.text(0));
        self.rejected.append(&mut self.rejected_before);
        self.rejected.extend(swiped.replaced.iter().map(|text| text.to_lowercase()));
        self.previous = swiped.before;
        self.word = swiped.joined;
        match (swiped.by, <[Guessed; 1]>::try_from(swiped.words)) {
            (Some(by), Ok([Guessed { word, wrong, .. }])) if !self.sensitive && marks::bare(&word) == word => {
                wrong.into_iter().chain([word]).map(|word| Output::Deleted(by, word)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The other words the last swipe could mean, until the next key.
    pub fn swiped_others(&self) -> Option<Vec<String>> {
        let swiped = self.swiped.as_ref()?;
        let mut others: Vec<String> = Vec::new();
        for other in &swiped.others {
            let text = swiped.shown(other);
            if !others.contains(&text) {
                others.push(text);
            }
        }
        Some(others)
    }

    /// What a pick of `other` would replace, if that isn't all that was just
    /// typed.
    pub fn part_replaced(&self, other: &str) -> Option<String> {
        let swiped = self.swiped.as_ref()?;
        let at = &swiped.others.get(swiped.find(other)?)?.at;
        let part = swiped.words.get(at.clone()).filter(|part| part.len() < swiped.words.len())?;
        Some(part.iter().map(|guessed| guessed.word.as_str()).collect::<Vec<_>>().join(" "))
    }

    /// The press that typed `typed`, never sent, turned out not to be a tap.
    pub fn unpress(&mut self, typed: &str) {
        if self.word.ends_with(typed) {
            self.word.truncate(self.word.len() - typed.len());
        }
        self.last_char = self.char_before;
        self.rejected = std::mem::take(&mut self.rejected_before);
    }

    /// A swipe that started as a press typing `typed` (see `unpress`) and
    /// could mean `words`, best first. Types the first, with a space after it
    /// and, if text is right before the cursor, one before it. `joins`: the
    /// word typed so far takes the next one without a space ("l'").
    pub fn swipe(&mut self, typed: &str, words: Vec<String>, joins: bool) -> Vec<Output> {
        let capital = typed.chars().any(char::is_uppercase);
        let mut words = words.into_iter();
        let Some(word) = words.next() else { return Vec::new() };
        self.type_words(Some(Guess::Swipe), capital, vec![word], words.map(|text| Other { at: 0..1, text }).collect(), joins)
    }

    /// Type `words`, the first with a `capital`, a space after each. `others`
    /// are what else they could be, best first.
    fn type_words(&mut self, by: Option<Guess>, capital: bool, words: Vec<String>, others: Vec<Other>, joins: bool) -> Vec<Output> {
        let caps = self.caps();
        let cased = |place: usize, word: String| match word {
            _ if caps => word.to_uppercase(),
            _ if place == 0 && capital => capitalized(&word),
            _ => word,
        };
        let words: Vec<String> = words.into_iter().enumerate().map(|(place, word)| cased(place, word)).collect();
        let mut different: Vec<Other> = Vec::new();
        for Other { at, text } in others {
            let other = Other { text: cased(at.start, text), at };
            if words.get(other.at.clone()).is_some_and(|words| words.join(" ") != other.text) && !different.contains(&other) {
                different.push(other);
            }
        }
        let mut swiped = Swiped { capitals: self.auto_caps && !self.is_password(), ..Swiped::new(by, words, different) };
        if self.swiped.is_some() {
            // The last try stayed.
            self.rejected.clear();
        }
        // Deleted here a moment ago.
        swiped.avoid(&self.rejected);
        swiped.start_sentences();
        let text = swiped.text(0);
        let before = self.field_before.as_deref().map_or(self.last_char, |text| text.chars().last());
        let closes = swiped.words.first().is_some_and(|guessed| marks::only_closes(&guessed.word));
        if closes && std::mem::take(&mut self.auto_space) && before == Some(' ') {
            // It goes where our space is, as when it is typed.
            let mut out = self.flush_undo();
            out.push(Output::Replace { delete: " ".into(), text });
            self.typed_words(swiped);
            return out;
        }
        if joins {
            let mut out = self.flush_undo();
            out.push(Output::Text(text));
            let joined = std::mem::take(&mut self.word);
            self.typed_words(Swiped { joined, ..swiped });
            return out;
        }
        let joined = !closes && (!self.word.is_empty() || before.is_some_and(|c| c.is_alphanumeric() || ".,!?;:)\"”".contains(c)));
        // A word typed by tapping ends here, as if by a space.
        let mut out = if self.word.is_empty() { self.flush_undo() } else { self.finish_word(true, true) };
        out.push(Output::Text(format!("{}{text}", if joined { " " } else { "" })));
        self.typed_words(swiped);
        out
    }

    /// Words written by hand, like `swipe`. No key was pressed to say whether
    /// the first gets a `capital`: Shift did when the pen went up, or the start
    /// of a sentence, which is right after the ".", as the space comes with the
    /// word.
    pub fn written(&mut self, words: Vec<String>, others: Vec<Other>, capital: bool, joins: bool) -> Vec<Output> {
        if self.starts_sentence() {
            self.sentence_start();
        }
        self.type_words(Some(Guess::Writing), capital || self.shift_held(), words, others, joins)
    }

    /// Whether the next words are the first of a sentence, though the space
    /// after the last one is missing.
    fn starts_sentence(&self) -> bool {
        let last = match &self.field_before {
            Some(text) => text.trim_end_matches(' ').to_string(),
            None => self.last_char.map_or(" ".into(), String::from),
        };
        last.is_empty() || last.ends_with('\n') || sentences::ends(&last)
    }

    /// Words that were spoken, with their capitals and marks. The recogniser
    /// takes every piece for the start of a sentence: where it goes on with one,
    /// a first word that is `usually_small` loses its capital. Nothing is
    /// learned from these words, nor that others follow them.
    pub fn spoken(&mut self, mut words: Vec<String>, joins: bool, usually_small: impl Fn(&str) -> bool) -> Vec<Output> {
        if words.is_empty() {
            return Vec::new();
        }
        // In a field that shows no text, after a space that was typed here.
        let after_space = self.last_space.filter(|_| self.field_before.is_none() && self.last_char == Some(' '));
        let after_sentence = after_space.is_some_and(|(before, _)| sentences::ends(&before.to_string()));
        let unknown = self.field_before.is_none() && self.last_char.is_none();
        if self.starts_sentence() || after_sentence {
            self.sentence_start();
        } else if !unknown
            && let Some(first) = words.first_mut()
            && usually_small(marks::bare(first))
        {
            *first = first.to_lowercase();
        }
        self.type_words(None, self.shift_held(), words, Vec::new(), joins)
    }

    /// `swiped` went out, each word with a space after it. The word before is
    /// still `previous`.
    fn typed_words(&mut self, swiped: Swiped) {
        let last = swiped.words.last().map_or("", |guessed| &guessed.word).to_string();
        self.auto_space = !marks::opens_next(&last);
        self.last_char = if self.auto_space { Some(' ') } else { last.chars().last() };
        self.last_space = last.chars().last().filter(|_| self.auto_space).map(|c| (c, Instant::now()));
        let before = std::mem::take(&mut self.previous);
        if !self.sensitive && swiped.by.is_some() {
            let first = std::iter::once(swiped.joined.as_str()).chain(std::iter::repeat(""));
            self.previous = swiped.words.iter().zip(first).fold(before.clone(), |before, (Guessed { word, .. }, joined)| {
                followed_by_written(before, &format!("{joined}{}", marks::bare(word)), word)
            });
        }
        self.swiped = Some(Swiped { before, ..swiped });
        self.clear_mods();
        if sentences::ends(&last) {
            self.sentence_start();
        }
    }

    /// A decided piece of text commits: a double space becomes ". ", a
    /// suggestion's space is taken back, and word tracking follows what
    /// went out. The Char arm and `Text` keys share it.
    fn emit_text(&mut self, text: String, auto_space: bool, out: &mut Vec<Output>) {
        let wordy = text.chars().all(|c| c.is_alphabetic() || c == '\'');
        let replaced = auto_space && marks::attaches(&text);
        // A second space right after a word: ". " instead.
        let double_space = text == " "
            && self.double_space
            && !self.is_password()
            && self.last_space.is_some_and(|(before, at)| at.elapsed() < DOUBLE_SPACE && (before.is_alphanumeric() || before == '\''));
        if double_space {
            self.last_space = None;
            self.last_char = Some(' ');
            self.cap_next = true;
            self.period_undo = true;
            out.push(Output::Replace { delete: " ".into(), text: ". ".into() });
        } else {
            if text == " " {
                // The char before this space: the field's own text where
                // it can be read — it survives the backspaces and resets
                // that clear `last_char` — which is the fallback.
                let text =
                    self.field_before.clone().filter(|text| !text.is_empty()).or(self.last_char.map(String::from)).unwrap_or_default();
                let before = text.chars().last();
                self.cap_next |= sentences::ends(&text);
                self.last_space = before.map(|c| (c, Instant::now()));
            } else {
                // The window is for a second space right after the first —
                // a key between ends it.
                self.last_space = None;
            }
            if replaced {
                out.push(Output::Replace { delete: " ".into(), text: text.clone() });
            } else {
                out.push(Output::Text(text.clone()));
            }
            if wordy {
                self.word.push_str(&text);
            } else if text != " " && !replaced && text.chars().count() == 1 {
                // One Backspace deletes exactly this character, so
                // keep what it ended in case that comes next.
                let (word, previous) = (self.word.clone(), self.previous.clone());
                let learn = self.finish_word(true, false);
                self.restorable = Some(Undo { word, previous, learn });
            } else {
                out.extend(self.finish_word(true, text == " "));
            }
            self.last_char = text.chars().last();
        }
    }

    /// A pending altcode commits its char. Hex runs reach every point —
    /// control chars can't ride the wire (a NUL outright breaks
    /// commit_string), and pages' empty slots type nothing.
    fn alt_commit(&mut self, auto_space: bool, out: &mut Vec<Output>) {
        let Some((code, kind, _)) = self.alt_code.take() else { return };
        let c = match kind {
            AltKind::Ansi => crate::altcodes::char_for(code, true),
            AltKind::Oem => crate::altcodes::char_for(code, false),
            AltKind::Hex => char::from_u32(code),
        };
        if let Some(c) = c.filter(|c| !c.is_control()) {
            self.emit_text(c.to_string(), auto_space, out);
        }
    }

    /// A click on `key`; `right_click` shifts a character key. A modifier
    /// gets the same click either way (see `modifier_click`).
    pub fn key(&mut self, key: &Key, right_click: bool, keymap: Option<&mut SystemKeymap>) -> Vec<Output> {
        // Only the very next key can take back the space after a suggestion.
        let auto_space = std::mem::take(&mut self.auto_space);
        // And only the very next Backspace undoes a double space's ". ".
        let period_undo = std::mem::take(&mut self.period_undo);
        // Likewise, only the very next key can undo a digit or symbol.
        self.undid = false;
        // A key that types nothing, such as Shift for the next try, doesn't
        // end it.
        if !matches!(key.kind, Kind::Modifier(_) | Kind::Symbols | Kind::Language | Kind::Pane(_)) {
            self.rejected_before = std::mem::take(&mut self.rejected);
        }
        let undo = self.restorable.take();
        self.char_before = self.last_char;
        if let Some(swiped) = &self.swiped
            && !self.command_active()
        {
            // Delete a wrong word whole, but only where the field shows it is
            // still what comes before the cursor.
            if key.code == layout::KEY_BACKSPACE && self.shows_swiped() {
                let count = swiped.text(0).chars().count();
                let mut out = vec![Output::Key { code: key.code, held: Vec::new() }; count];
                out.extend(self.reject_swiped());
                self.last_char = None;
                self.last_space = None;
                self.clear_mods();
                return out;
            }
            // The space is already there. Another one makes a period.
            if key.kind == Kind::Space && auto_space {
                self.auto_space = true;
                self.clear_mods();
                return self.flush_undo();
            }
        }
        let undoing = undo.is_some()
            && key.code == layout::KEY_BACKSPACE
            && !self.command_active()
            && !keymap.as_ref().is_some_and(|km| km.compose_pending());
        let mut out = Vec::new();
        if let Some(undo) = undo {
            if undoing {
                // The misclicked character is about to be deleted.
                self.word = undo.word;
                self.previous = undo.previous;
                self.undid = true;
                self.last_char = None;
                self.last_space = None;
                out.push(Output::Key { code: key.code, held: self.mods.emit_active() });
                self.clear_mods();
                return out;
            }
            out.extend(undo.learn);
        }
        out.extend(self.flush_undo());
        // Alt + digits stacks an altcode instead of a shortcut: the
        // run's digits build the value while Alt stays armed (the early
        // return keeps a one-shot from releasing on the first digit),
        // and a non-digit key — or Alt again — commits the mapped char.
        // `+` opens a hex run (EnableHexNumpad's convention): letters
        // a–f count as digits, and the committed char is the raw code
        // point — Linux's native Unicode input, no toolkit needed.
        let alt_on = self.altcodes && self.mods.active().contains(&layout::MOD_ALT_L);
        let hex_on = matches!(self.alt_code, Some((_, AltKind::Hex, _)));
        let mut keymap = keymap;
        let mut label = |code: u16| keymap.as_mut().and_then(|km| km.label(code, self.shift_held(), self.caps()));
        let digit = match &key.kind {
            Kind::Char | Kind::Space => match key.code {
                // The number row, evdev order KEY_1..KEY_0.
                c @ 2..=11 => Some((if c == 11 { 0 } else { c - 1 }) as u32),
                _ if hex_on => label(key.code).and_then(|l| u32::from_str_radix(&l, 16).ok()).filter(|&n| n >= 10),
                _ => None,
            },
            Kind::Text(t) if hex_on => u32::from_str_radix(t, 16).ok(),
            Kind::Text(t) => t.parse::<u32>().ok().filter(|&n| n < 10),
            _ => None,
        };
        let plus = match &key.kind {
            Kind::Text(t) => t == "+",
            Kind::Char | Kind::Space => label(key.code).as_deref() == Some("+"),
            _ => false,
        };
        let alt_key = matches!(key.kind, Kind::Modifier(_)) && key.code == layout::MOD_ALT_L;
        // An open run ends on a non-digit (not a modifier — those just
        // cycle themselves), an Alt tap, or max length — never on Alt
        // spending, which a one-shot does after any cleared key.
        if self.alt_code.is_some() {
            if let Some(d) = digit {
                let (acc, kind, count) = self.alt_code.as_mut().unwrap();
                *acc = match kind {
                    AltKind::Hex => (*acc * 16 + d).min(0x10FFFF),
                    _ => (*acc * 10 + d).min(0x10FFFF),
                };
                *count += 1;
                // 0x10FFFF needs at most six hex or seven decimal digits.
                let max = if matches!(kind, AltKind::Hex) { 6 } else { 7 };
                if *count >= max {
                    self.alt_commit(auto_space, &mut out);
                }
                return out;
            }
            if alt_key || !matches!(key.kind, Kind::Modifier(_)) {
                self.alt_commit(auto_space, &mut out);
                // A modifier key's own arm settles its state — an Alt
                // tap committing must not be re-armed by a clear.
                if !matches!(key.kind, Kind::Modifier(_)) {
                    self.clear_mods();
                }
            }
        }
        if alt_on && plus && self.alt_code.is_none() {
            self.alt_code = Some((0, AltKind::Hex, 0));
            return out;
        }
        if alt_on && let Some(d) = digit {
            self.alt_code = Some((d, if d == 0 { AltKind::Ansi } else { AltKind::Oem }, 1));
            return out;
        }
        match &key.kind {
            // Spacer cells pad a grid; they type nothing. Nor does the globe.
            Kind::Resize
            | Kind::Blank
            | Kind::Header(_)
            | Kind::Write
            | Kind::UndoStroke
            | Kind::Prompt
            | Kind::Practice(_)
            | Kind::Language => return out,
            // A media row action: the app runs it, the field sees nothing.
            Kind::Action(action) => {
                out.push(Output::Action(action.clone()));
            }
            Kind::Modifier(_) => {
                // Tap-cycling modifiers arm one-shot on a tap; a second
                // tap inside the window locks (a locked Shift is caps),
                // a slow one toggles off. A tap on a different modifier
                // arms it alongside — the armed group releases together
                // on the next key. The rest send the modifier alone, as
                // a click always has. The two Shift keys are one button.
                let code = layout::canonical_modifier(key.code);
                self.touched_modifier(code);
                if self.tap_cycles(code) {
                    if self.mods.is_one_shot(code) {
                        // A tap on an armed modifier: inside the window a
                        // deliberate double tap locks it; a slow second
                        // tap just toggles it off — Shift's caps rule.
                        let double = self.mod_tap_at.is_some_and(|(c, at)| c == code && at.elapsed() < self.caps_window);
                        if double {
                            self.mods.lock(code);
                        } else {
                            self.mods.release(code);
                        }
                    } else {
                        self.mods.cycle(code);
                        if self.mods.is_one_shot(code) {
                            self.mod_tap_at = Some((code, Instant::now()));
                        }
                    }
                } else {
                    out.extend(self.modifier_click(code));
                }
                return out;
            }
            Kind::Symbols => {
                self.set_symbols(!self.symbols);
                self.clear_mods();
                return out;
            }
            // A pane key jumps to another pane — it stays on the layer.
            Kind::Pane(name) => {
                self.set_symbols(true);
                self.writing = handwriting::is_pane(name);
                if self.writing {
                    // Shift is for the word to come.
                    let others = self.mods.active().into_iter().filter(|m| !layout::is_shift(*m));
                    others.for_each(|m| self.mods.consume(m));
                } else {
                    self.clear_mods();
                }
                return out;
            }
            Kind::Special(_) => {
                // Enter is the way off the symbols layer, like on GBoard;
                // Backspace keeps it — it deletes the symbol just typed.
                if key.code == layout::KEY_ENTER && !self.writing {
                    self.symbols = false;
                }
                let backspace = key.code == layout::KEY_BACKSPACE && !self.command_active();
                if backspace && period_undo {
                    // Undo the ". " a double space just made — the quick
                    // way to type real double spaces, e.g. in code.
                    out.push(Output::Replace { delete: ". ".into(), text: "  ".into() });
                    self.last_char = Some(' ');
                    self.last_space = None;
                } else if backspace
                    && let Some(km) = keymap
                    && km.compose_pending()
                {
                    // The accent is pending locally. The app has nothing to delete.
                    km.reset_compose();
                } else {
                    out.push(Output::Key { code: key.code, held: self.mods.emit_active() });
                    // A newline also starts a sentence.
                    self.cap_next |= key.code == layout::KEY_ENTER;
                    self.last_char = None;
                    self.last_space = None;
                    if !backspace {
                        let learn = matches!(key.code, layout::KEY_ENTER | layout::KEY_TAB);
                        out.extend(self.end_word(learn));
                    } else if self.word.pop().is_none() {
                        // The space after the previous word is gone.
                        self.previous.clear();
                    }
                }
            }
            // A Text key types its label — no keymap, no shifting. It's the
            // whole point of the symbols pane, so the layer stays up.
            Kind::Text(text) => self.emit_text(text.clone(), auto_space, &mut out),
            Kind::Space | Kind::Char => match keymap {
                Some(km) if !self.command_active() || self.symbols => {
                    let shift = right_click || self.shift_held();
                    let typed = km.press(key.code, shift, self.caps());
                    // Space is a way off the symbols layer, like Enter —
                    // GBoard's ?123 convention. Char keys on the pane are
                    // the digits row and keep it up.
                    if self.symbols && key.kind == Kind::Space && !self.writing {
                        self.symbols = false;
                    }
                    if let Typed::Text(text) = typed {
                        self.emit_text(text, auto_space, &mut out);
                    }
                }
                _ => {
                    let mut held = self.mods.emit_active();
                    if right_click && !self.shift_active() {
                        held.push(keymap::shift_code());
                    }
                    out.push(Output::Key { code: key.code, held });
                    out.extend(self.end_word(false));
                    self.last_char = None;
                    self.last_space = None;
                }
            },
        }
        self.clear_mods();
        if std::mem::take(&mut self.cap_next) {
            self.sentence_start();
        }
        out
    }

    /// A word delete from a backspace swipe (Ctrl+Backspace): the word in
    /// the field is gone, so the word and the space before it are forgotten.
    /// `rejected` stays: the press it began with may have deleted a wrong
    /// swipe, and another try still means another word.
    pub fn word_delete(&mut self) -> Vec<Output> {
        self.restorable = None;
        self.swiped = None;
        self.word.clear();
        self.previous.clear();
        self.last_char = None;
        self.last_space = None;
        vec![Output::Key { code: layout::KEY_BACKSPACE, held: vec![layout::MOD_CTRL_L] }]
    }

    /// A pick from the alternates popup: the press's `typed` was held back
    /// and never sent, so `pick` simply goes out. `word` already recorded
    /// `typed`, so its end swaps to the pick.
    pub fn pick_alternate(&mut self, typed: &str, pick: &str) -> Vec<Output> {
        self.undid = false;
        self.auto_space = false;
        self.last_char = pick.chars().last();
        self.last_space = None;
        if self.word.ends_with(typed) {
            self.word.truncate(self.word.len() - typed.len());
            if pick.chars().all(|c| c.is_alphabetic() || c == '\'') {
                self.word.push_str(pick);
            }
        }
        self.clear_mods();
        vec![Output::Text(pick.into())]
    }

    /// A click on a suggestion: complete the word and add a space, or put it
    /// in place of the word just swiped.
    pub fn accept(&mut self, suggestion: &str) -> Vec<Output> {
        if let Some(mut swiped) = self.swiped.take_if(|swiped| swiped.find(suggestion).is_some())
            && let Some(at) = swiped.find(suggestion)
        {
            let delete = swiped.text(swiped.others[at].at.start);
            let start = swiped.others[at].at.start;
            swiped.pick(at);
            swiped.start_sentences();
            let text = swiped.text(start);
            self.previous = std::mem::take(&mut swiped.before);
            self.typed_words(swiped);
            return vec![Output::Replace { delete, text }];
        }
        self.rejected.clear();
        let mut out = self.flush_undo();
        let typed = std::mem::take(&mut self.word);
        out.push(match suggestion.strip_prefix(typed.as_str()) {
            Some(rest) => Output::Text(format!("{rest} ")),
            // e.g. "dont" -> "don't": replace the typed word.
            None => Output::Replace { delete: typed, text: format!("{suggestion} ") },
        });
        self.word = suggestion.to_string();
        out.extend(self.finish_word(true, true));
        self.auto_space = true;
        // The suggestion went out with a space after it, for double-space.
        self.last_char = Some(' ');
        self.last_space = suggestion.chars().last().map(|c| (c, Instant::now()));
        self.clear_mods();
        out
    }
}

/// Finished words (`Output::Learn` and the like) waiting for their
/// field to show them. A word is learned only once the field shows it right
/// before the cursor, so a field that never does, such as a terminal behind
/// a field that seemed to have focus, learns nothing.
#[derive(Default)]
pub struct Unconfirmed(Vec<Output>);

impl Unconfirmed {
    /// Hold `learning` until its field shows it. Learning held for an
    /// earlier word is dropped: that word never showed.
    pub fn hold(&mut self, learning: Output) {
        let word = learned_word(&learning).to_string();
        self.0.retain(|held| learned_word(held) == word);
        self.0.push(learning);
    }

    /// Take the learning the field now shows. `shows` gets a word, or it
    /// and the one or two before it, and says whether they are the last words
    /// before the cursor in the field's report of its text.
    pub fn confirmed(&mut self, shows: impl Fn(&[&str]) -> bool) -> Vec<Output> {
        let (shown, waiting): (Vec<Output>, Vec<Output>) = std::mem::take(&mut self.0).into_iter().partition(|learning| match learning {
            Output::Learn(word) => shows(&[word]),
            Output::LearnPair(previous, word) => shows(&[previous, word]),
            Output::LearnPhrase(words) => shows(&words.each_ref().map(String::as_str)),
            Output::Kept { shown, .. } => shows(&[shown]),
            Output::Together { shown, .. } => shows(&shown.split(' ').collect::<Vec<_>>()),
            _ => false,
        });
        self.0 = waiting;
        let apart = |learning| match learning {
            Output::Together { shown, mut learn, before, learn_after } => {
                let all: Vec<&str> = before.iter().map(String::as_str).chain(shown.split(' ')).collect();
                learn.extend(learn_after.into_iter().filter(|_| shows(&all)));
                learn
            }
            _ => vec![learning],
        };
        shown.into_iter().flat_map(apart).collect()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// The word, or words, that learning is for, as the field shows them.
fn learned_word(output: &Output) -> &str {
    match output {
        Output::Learn(word)
        | Output::LearnPair(_, word)
        | Output::LearnPhrase([.., word])
        | Output::Kept { shown: word, .. }
        | Output::Together { shown: word, .. } => word,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{KEY_BACKSPACE, KEY_ENTER, KEY_SPACE, MOD_ALT_R, MOD_CTRL_L, MOD_SHIFT_L, MOD_SHIFT_R, MOD_SUPER_L};

    const KEY_A: u16 = 30;
    const KEY_C: u16 = 46;
    const KEY_E: u16 = 18;
    const KEY_H: u16 = 35;
    const KEY_I: u16 = 23;
    const KEY_M: u16 = 50;
    const KEY_Q: u16 = 16;
    const KEY_1: u16 = 2;
    const KEY_4: u16 = 5;
    const KEY_5: u16 = 6;
    const KEY_9: u16 = 10;
    const KEY_O: u16 = 24;
    const KEY_R: u16 = 19;
    const KEY_W: u16 = 17;
    const KEY_L: u16 = 38;
    const KEY_MINUS: u16 = 12;
    const KEY_SEMICOLON: u16 = 39;
    const KEY_COMMA: u16 = 51;
    const KEY_DOT: u16 = 52;
    const KEY_SLASH: u16 = 53;
    /// Left of 1: `^` (dead) on German.
    const KEY_GRAVE: u16 = 41;

    fn find(code: u16) -> Key {
        [false, true]
            .iter()
            .flat_map(|&iso| layout::rows(iso, true, true).rows)
            .flatten()
            .find(|k| k.code == code)
            .unwrap_or_else(|| panic!("no key {code}"))
    }

    struct Test {
        typing: Typing,
        km: SystemKeymap,
    }

    impl Test {
        fn new(layout: &str) -> Self {
            Test { typing: Typing::new(), km: keymap::for_layout(layout, "") }
        }

        fn click(&mut self, code: u16) -> Vec<Output> {
            self.typing.key(&find(code), false, Some(&mut self.km))
        }

        fn right_click(&mut self, code: u16) -> Vec<Output> {
            self.typing.key(&find(code), true, Some(&mut self.km))
        }

        /// Long-press a modifier once: armed for one key.
        fn arm(&mut self, code: u16) {
            self.typing.long_press(code);
        }

        /// Lock a modifier directly — the tap paths are covered in the
        /// click tests; this skips the double-tap dance.
        fn lock(&mut self, code: u16) {
            self.typing.mods_mut().lock(code);
        }

        /// Click keys and collect the text they type.
        fn type_keys(&mut self, codes: &[u16]) -> String {
            let mut text = String::new();
            for &code in codes {
                for o in self.click(code) {
                    if let Output::Text(t) = o {
                        text += &t;
                    }
                }
            }
            text
        }

        /// Click keys and collect everything that comes of it.
        fn type_all(&mut self, codes: &[u16]) -> Vec<Output> {
            codes.iter().flat_map(|&code| self.click(code)).collect()
        }

        /// `modifier_tap = toggle`, with every named modifier tap-cycling.
        fn tap_mode(&mut self) {
            self.typing.set_tap_mode(true);
            self.typing.set_tap_modifiers(layout::tap_modifiers("shift ctrl alt altgr super"));
            self.typing.set_caps_window(300);
        }
    }

    fn text(s: &str) -> Output {
        Output::Text(s.into())
    }

    #[test]
    fn letters_type_and_build_the_word() {
        let mut t = Test::new("us");
        assert_eq!(t.click(KEY_H), [text("h")]);
        assert_eq!(t.click(KEY_I), [text("i")]);
        assert_eq!(t.typing.word(), "hi");
    }

    #[test]
    fn space_ends_the_word_and_learns_it() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_SPACE), [text(" "), Output::Learn("hi".into())]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn one_letter_words_and_password_fields_learn_nothing() {
        let mut t = Test::new("us");
        t.click(KEY_A);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        t.typing.sensitive = true;
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_ENTER), [Output::Key { code: KEY_ENTER, held: vec![] }]);
    }

    #[test]
    fn shift_long_press_arms_it_and_a_second_locks_it() {
        let mut t = Test::new("us");
        t.arm(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        t.lock(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I, KEY_1]), "HI!");
        // A third long press turns it off.
        t.typing.long_press(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn clicking_an_active_modifier_turns_it_off() {
        let mut t = Test::new("us");
        for code in [MOD_SHIFT_L, MOD_CTRL_L, MOD_SUPER_L] {
            t.arm(code);
            assert!(t.click(code).is_empty());
            assert!(!t.typing.mods().is_active(code));
            t.lock(code);
            assert!(t.click(code).is_empty());
            assert!(!t.typing.mods().is_active(code));
        }
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn fn_arms_without_emitting_and_never_reaches_the_field() {
        let mut t = Test::new("us");
        // A tap arms one-shot even without `modifier_tap`; nothing emits —
        // apps have no Fn keycode to see.
        assert!(t.click(layout::KEY_FN).is_empty());
        assert!(t.typing.mods().is_active(layout::KEY_FN));
        // A key under armed Fn goes out bare — Fn is not in `held`.
        assert_eq!(t.click(63), [Output::Key { code: 63, held: vec![] }]);
        assert!(!t.typing.mods().is_active(layout::KEY_FN));
    }

    #[test]
    fn fn_long_press_cycles_instead_of_emitting() {
        let mut t = Test::new("us");
        assert!(t.typing.long_press(layout::KEY_FN).is_empty());
        assert!(t.typing.mods().is_active(layout::KEY_FN));
    }

    const SUPER_ALONE: [Output; 1] = [Output::Key { code: MOD_SUPER_L, held: vec![] }];

    #[test]
    fn super_click_sends_super_alone() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert_eq!(t.typing.word(), "");
        // Nothing stays armed: the next key types normally, and every click
        // opens the launcher.
        assert_eq!(t.click(KEY_E), [text("e")]);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
    }

    #[test]
    fn super_click_leaves_other_modifiers_out_and_untouched() {
        let mut t = Test::new("us");
        t.lock(MOD_CTRL_L);
        t.arm(MOD_SHIFT_L);
        assert_eq!(t.click(MOD_SUPER_L), SUPER_ALONE);
        assert_eq!(t.typing.mods().active(), vec![MOD_CTRL_L, MOD_SHIFT_L]);
    }

    #[test]
    fn super_long_press_arms_it_for_a_shortcut() {
        let mut t = Test::new("us");
        t.arm(MOD_SUPER_L);
        assert_eq!(t.click(KEY_E), [Output::Key { code: KEY_E, held: vec![MOD_SUPER_L] }]);
        assert_eq!(t.click(KEY_E), [text("e")]);
    }

    #[test]
    fn super_second_long_press_locks_it() {
        let mut t = Test::new("us");
        t.lock(MOD_SUPER_L);
        assert_eq!(t.click(KEY_E), [Output::Key { code: KEY_E, held: vec![MOD_SUPER_L] }]);
        assert_eq!(t.click(KEY_E), [Output::Key { code: KEY_E, held: vec![MOD_SUPER_L] }]);
        assert!(t.click(MOD_SUPER_L).is_empty()); // unlock, no launcher
        assert_eq!(t.click(KEY_E), [text("e")]);
    }

    #[test]
    fn right_shift_works_like_left() {
        let mut t = Test::new("us");
        t.arm(MOD_SHIFT_R);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        t.lock(MOD_SHIFT_R);
        assert_eq!(t.type_keys(&[KEY_H, KEY_1]), "H!");
    }

    #[test]
    fn caps_shifts_letters_but_not_digits() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_SHIFT_L);
        t.click(MOD_SHIFT_L);
        assert!(t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H, KEY_I, KEY_1]), "HI1");
        t.click(MOD_SHIFT_L);
        assert!(!t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn right_click_shifts_one_key_without_touching_modifiers() {
        let mut t = Test::new("us");
        assert_eq!(t.right_click(KEY_1), [text("!")]);
        assert!(!t.typing.shift_active());
        assert_eq!(t.type_keys(&[KEY_1]), "1");
    }

    #[test]
    fn ctrl_makes_a_shortcut_and_ends_the_word() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.arm(MOD_CTRL_L);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_CTRL_L] }]);
        assert_eq!(t.typing.word(), "");
        // One-shot: the next key types normally.
        assert_eq!(t.click(KEY_C), [text("c")]);
    }

    #[test]
    fn esc_takes_modifiers_like_any_key() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.arm(MOD_CTRL_L);
        let out = t.typing.key(&layout::ESC, false, Some(&mut t.km));
        assert_eq!(out, [Output::Key { code: layout::KEY_ESC, held: vec![MOD_CTRL_L] }]);
        assert_eq!(t.typing.word(), "");
        // One-shot Ctrl was used up by Esc.
        assert_eq!(t.click(KEY_C), [text("c")]);
    }

    #[test]
    fn right_click_with_ctrl_adds_shift() {
        let mut t = Test::new("us");
        t.arm(MOD_CTRL_L);
        let held = vec![MOD_CTRL_L, keymap::shift_code()];
        assert_eq!(t.right_click(KEY_C), [Output::Key { code: KEY_C, held }]);
    }

    #[test]
    fn altgr_goes_to_the_system_as_a_held_key() {
        // German AltGr+Q is @: sent as keys so the system layout makes it.
        let mut t = Test::new("de");
        t.arm(MOD_ALT_R);
        assert_eq!(t.click(KEY_Q), [Output::Key { code: KEY_Q, held: vec![MOD_ALT_R] }]);
    }

    #[test]
    fn backspace_edits_the_word() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: vec![] }]);
        assert_eq!(t.typing.word(), "h");
        // Ctrl+Backspace deletes a whole word in most apps: drop ours.
        t.arm(MOD_CTRL_L);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn dead_keys_compose_and_backspace_cancels_them() {
        let mut t = Test::new("de");
        assert_eq!(t.type_keys(&[KEY_GRAVE, KEY_E]), "ê");
        assert_eq!(t.typing.word(), "ê");
        t.click(KEY_GRAVE);
        t.click(KEY_BACKSPACE);
        // The pending accent is dropped, not a letter of the word.
        assert_eq!(t.typing.word(), "ê");
        assert_eq!(t.type_keys(&[KEY_E]), "e");
    }

    #[test]
    fn backspace_cancelling_a_dead_key_sends_nothing_to_the_app() {
        let mut t = Test::new("de");
        assert_eq!(t.click(KEY_E), [text("e")]);
        assert!(t.click(KEY_GRAVE).is_empty());
        assert!(t.km.compose_pending());
        assert!(t.click(KEY_BACKSPACE).is_empty());
        assert!(!t.km.compose_pending());
        assert_eq!(t.typing.word(), "e");
        // The next Backspace really does delete the letter.
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: vec![] }]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn a_reset_discards_learning_held_by_undo() {
        for last in [KEY_DOT, KEY_5] {
            let mut t = Test::new("us");
            t.type_keys(&[KEY_H, KEY_I, last]);
            assert!(t.typing.can_undo());
            assert!(t.typing.field_reset(Some(&mut t.km)).is_empty());
            assert!(!t.typing.can_undo());
            assert_eq!(t.typing.previous(), None);
        }
    }

    #[test]
    fn a_field_reset_cancels_a_pending_dead_key() {
        let mut t = Test::new("de");
        assert!(t.click(KEY_GRAVE).is_empty());
        assert!(t.km.compose_pending());
        t.typing.field_reset(Some(&mut t.km));
        assert!(!t.km.compose_pending());
        assert_eq!(t.click(KEY_E), [text("e")]);
    }

    #[test]
    fn drop_mods_turns_off_a_vanished_modifier() {
        let mut t = Test::new("de");
        t.typing.long_press(MOD_ALT_R);
        t.typing.long_press(MOD_ALT_R); // AltGr locked
        t.typing.drop_mods(|code| code != MOD_ALT_R);
        assert!(!t.typing.mods().is_active(MOD_ALT_R));
    }

    #[test]
    fn a_dead_key_composes_under_caps() {
        let mut t = Test::new("de");
        t.tap_mode();
        t.click(KEY_GRAVE);
        t.click(MOD_SHIFT_L);
        t.click(MOD_SHIFT_L);
        assert!(t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_E]), "Ê");
    }

    #[test]
    fn suggestion_completes_the_word() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_E]);
        assert_eq!(t.typing.accept("hello"), [text("llo "), Output::Learn("hello".into())]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn suggestion_that_changes_the_word_replaces_it() {
        let mut t = Test::new("us");
        t.typing.word = "dont".into();
        let out = t.typing.accept("don't");
        assert_eq!(out[0], Output::Replace { delete: "dont".into(), text: "don't ".into() });
    }

    #[test]
    fn punctuation_after_a_suggestion_takes_the_space() {
        for (code, shift, mark) in [
            (KEY_DOT, false, "."),
            (KEY_COMMA, false, ","),
            (KEY_1, true, "!"),
            (KEY_SLASH, true, "?"),
            (KEY_SEMICOLON, false, ";"),
            (KEY_SEMICOLON, true, ":"),
        ] {
            let mut t = Test::new("us");
            t.type_keys(&[KEY_H, KEY_E]);
            t.typing.accept("hello");
            let out = if shift { t.right_click(code) } else { t.click(code) };
            assert_eq!(out, [Output::Replace { delete: " ".into(), text: mark.into() }], "{mark}");
        }
    }

    #[test]
    fn only_the_next_key_takes_the_space() {
        let mut t = Test::new("us");
        t.typing.accept("hello");
        t.click(KEY_A);
        assert_eq!(t.click(KEY_DOT)[0], text("."));
        // A second mark after the first one stays as typed: "hello.."
        t.typing.accept("hello");
        t.click(KEY_DOT);
        assert_eq!(t.click(KEY_DOT), [text(".")]);
    }

    #[test]
    fn other_characters_keep_the_space() {
        let mut t = Test::new("us");
        t.typing.accept("hello");
        assert_eq!(t.right_click(KEY_9), [text("(")]);
        t.typing.accept("hello");
        assert_eq!(t.click(KEY_MINUS), [text("-")]);
    }

    #[test]
    fn a_reset_or_backspace_cancels_taking_the_space() {
        let mut t = Test::new("us");
        t.typing.accept("hello");
        t.typing.end_word(false);
        assert_eq!(t.click(KEY_DOT), [text(".")]);
        t.typing.accept("hello");
        t.click(KEY_BACKSPACE);
        assert_eq!(t.click(KEY_DOT), [text(".")]);
    }

    #[test]
    fn a_space_keeps_the_word_for_next_words() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.typing.previous(), None);
        t.click(KEY_SPACE);
        assert_eq!(t.typing.previous(), Some("hi"));
        // Typing the next word keeps it until that word is finished.
        t.type_keys(&[KEY_A]);
        assert_eq!(t.typing.previous(), Some("hi"));
    }

    #[test]
    fn finishing_the_next_word_learns_the_pair() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_I, KEY_SPACE, KEY_A, KEY_M]);
        let out = t.click(KEY_SPACE);
        assert!(out.contains(&Output::LearnPair("i".into(), "am".into())), "{out:?}");
        assert!(out.contains(&Output::Learn("am".into())));
        assert_eq!(t.typing.previous(), Some("am"));
    }

    #[test]
    fn a_word_is_learned_after_the_two_before_it() {
        let phrases = |out: Vec<Output>| out.into_iter().filter(|o| matches!(o, Output::LearnPhrase(_))).collect::<Vec<_>>();
        let how_are = |codes: &[u16]| {
            let mut t = Test::new("us");
            t.type_keys(&[KEY_H, KEY_O, KEY_W, KEY_SPACE, KEY_A, KEY_R, KEY_E]);
            t.type_keys(codes);
            let mut out = t.type_all(&[KEY_H, KEY_E]);
            out.extend(t.click(KEY_SPACE));
            (phrases(out), t)
        };
        let (learned, t) = how_are(&[KEY_SPACE]);
        assert_eq!(learned, [phrase(["how", "are", "he"])]);
        // Only the last two stay.
        assert_eq!(t.typing.before(), ["are", "he"]);
        // Not over the end of a sentence or line, nor for the text elsewhere
        // that a deleted space leaves.
        for codes in [&[KEY_DOT, KEY_SPACE][..], &[KEY_SPACE, KEY_ENTER], &[KEY_SPACE, KEY_BACKSPACE, KEY_SPACE]] {
            assert_eq!(how_are(codes).0, [], "{codes:?}");
        }
        // A swipe ends the word before it, and what it was picked over or
        // deleted for is in no phrase.
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!((t.typing.before_guess(false), t.typing.before_guess(true)), (vec!["hi"], vec![]));
        swipe(&mut t, H, &["how"]);
        swipe(&mut t, H, &["hello", "hero", "her"]);
        assert_eq!(phrases(t.typing.accept("hero")), []);
        assert_eq!(t.typing.before(), ["how", "hero"]);
        t.typing.set_field_before(Some("hi how hero ".into()));
        assert_eq!(phrases(t.click(KEY_BACKSPACE)), []);
        assert_eq!(t.typing.before(), ["hi", "how"]);
        swipe(&mut t, H, &["her"]);
        assert_eq!(phrases(t.click(KEY_A)), [phrase(["hi", "how", "her"])]);
        // Ctrl+Backspace leaves nobody knows what.
        swipe(&mut t, H, &["him"]);
        t.typing.word_delete();
        assert_eq!(t.typing.before(), Vec::<&str>::new());
        // A password field keeps no words at all.
        t.typing.field_reset(None);
        t.typing.sensitive = true;
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE, KEY_H, KEY_I, KEY_SPACE, KEY_H, KEY_I]);
        assert_eq!((phrases(t.click(KEY_SPACE)), t.typing.before()), (vec![], vec![]));
    }

    #[test]
    fn an_accepted_suggestion_pairs_and_chains() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        let out = t.typing.accept("there");
        assert!(out.contains(&Output::LearnPair("hi".into(), "there".into())), "{out:?}");
        assert_eq!(t.typing.previous(), Some("there"));
    }

    #[test]
    fn punctuation_enter_and_resets_end_the_chain() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_DOT);
        assert_eq!(t.typing.previous(), None);
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.click(KEY_ENTER);
        assert_eq!(t.typing.previous(), None);
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.typing.end_word(false);
        assert_eq!(t.typing.previous(), None);
        // After punctuation, the next word doesn't pair with the one before it.
        t.type_keys(&[KEY_H, KEY_I, KEY_DOT, KEY_SPACE, KEY_A, KEY_M]);
        assert!(!t.click(KEY_SPACE).iter().any(|o| matches!(o, Output::LearnPair(..))));
    }

    #[test]
    fn backspace_after_a_misclicked_digit_or_symbol_brings_next_words_back() {
        let mut t = Test::new("us");
        // "how " then a misclick on the number row, then Backspace.
        t.type_keys(&[KEY_H, KEY_O, KEY_W, KEY_SPACE, KEY_4]);
        assert_eq!(t.typing.previous(), None);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), Some("how"));
        // The pair is still learned.
        t.type_keys(&[KEY_A, KEY_R, KEY_E]);
        assert!(t.click(KEY_SPACE).contains(&Output::LearnPair("how".into(), "are".into())));
        // Same for a symbol.
        t.type_keys(&[KEY_MINUS]);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), Some("are"));
    }

    #[test]
    fn only_the_very_next_backspace_brings_the_word_back() {
        let mut t = Test::new("us");
        // Two misclicks: the first Backspace deletes only the second one.
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE, KEY_4, KEY_5]);
        t.click(KEY_BACKSPACE);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), None);
        // Punctuation that replaced a suggestion's space: the space is gone.
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.typing.accept("there");
        t.click(KEY_DOT);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), None);
    }

    #[test]
    fn backspace_after_a_misclick_mid_word_brings_the_word_back() {
        let mut t = Test::new("us");
        // "how hel", then "5" instead of a suggestion, then Backspace.
        t.type_keys(&[KEY_H, KEY_O, KEY_W, KEY_SPACE, KEY_H, KEY_E, KEY_L]);
        let out = t.click(KEY_5);
        assert_eq!(t.typing.word(), "");
        // Nothing is learned yet: "hel" + "5" may be a misclick.
        assert!(!out.iter().any(|o| matches!(o, Output::Learn(_) | Output::LearnPair(..))), "{out:?}");
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: vec![] }]);
        assert_eq!(t.typing.word(), "hel");
        assert_eq!(t.typing.previous(), Some("how"));
        // Finishing the word learns it, and the pair, as if nothing happened.
        t.type_keys(&[KEY_L, KEY_O]);
        let out = t.click(KEY_SPACE);
        assert!(out.contains(&Output::LearnPair("how".into(), "hello".into())), "{out:?}");
        assert!(out.contains(&Output::Learn("hello".into())));
    }

    #[test]
    fn a_word_ended_by_a_digit_or_symbol_is_learned_on_the_next_key() {
        let mut t = Test::new("us");
        // "well-known": the hyphen is meant, so the next key sends the learning.
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L]);
        assert!(!t.click(KEY_MINUS).contains(&Output::Learn("well".into())));
        let out = t.click(KEY_A);
        assert!(out.contains(&Output::Learn("well".into())), "{out:?}");
        assert_eq!(t.typing.word(), "a");
        // Accepting a suggestion, or the word ending some other way, sends it too.
        t.typing.end_word(false);
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L, KEY_4]);
        assert!(t.typing.accept("are").contains(&Output::Learn("well".into())));
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L, KEY_4]);
        assert!(t.typing.end_word(false).contains(&Output::Learn("well".into())));
        // So does arming a modifier.
        t.type_keys(&[KEY_W, KEY_E, KEY_L, KEY_L, KEY_4]);
        assert!(t.click(MOD_CTRL_L).contains(&Output::Learn("well".into())));
    }

    #[test]
    fn a_phrase_waits_until_all_of_it_shows() {
        // A password prompt that hides what is typed shows none of it, and a
        // field that shows only the end may be another one.
        let all = ["how", "are", "things"];
        let mut held = Unconfirmed::default();
        held.hold(phrase(all));
        for shown in 0..3 {
            assert_eq!(held.confirmed(|words| all[3 - shown..].ends_with(words)), [], "{shown} words show");
        }
        assert_eq!(held.confirmed(|words| all.ends_with(words)), [phrase(all)]);
    }

    #[test]
    fn backspacing_the_space_ends_the_chain() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]);
        t.click(KEY_BACKSPACE);
        assert_eq!(t.typing.previous(), None);
    }

    #[test]
    fn password_fields_keep_no_previous_word_and_learn_no_pairs() {
        let mut t = Test::new("us");
        t.typing.sensitive = true;
        t.type_keys(&[KEY_I, KEY_SPACE, KEY_A, KEY_M]);
        assert_eq!(t.typing.previous(), None);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
    }

    #[test]
    fn suggestion_clears_one_shot_shift() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H]);
        t.arm(MOD_SHIFT_L);
        t.typing.accept("hello");
        assert!(!t.typing.shift_active());
    }

    #[test]
    fn without_a_keymap_keys_go_out_as_keys() {
        let mut typing = Typing::new();
        let out = typing.key(&find(KEY_A), false, None);
        assert_eq!(out, [Output::Key { code: KEY_A, held: vec![] }]);
    }

    /// A text field that shows what is typed in it, and the learning its
    /// reports confirm. Learning is checked when it is held, against the
    /// field's last report and what was committed since, then against the
    /// reports of what the click typed.
    struct Field {
        text: String,
        /// Whether the field reports its text: a terminal behind a field
        /// that seemed to have focus never does.
        reports: bool,
        /// Enter starts a new paragraph, which Qt fields report on its own.
        paragraphs: bool,
        /// Reports a change only when the next one comes, as Firefox on
        /// Fedora does.
        lags: bool,
        report: String,
        /// Edits sent since the report, as (deleted, inserted). Keys are
        /// left out, as `Sink` leaves them out.
        pending: Vec<(String, String)>,
        held: Unconfirmed,
        learned: Vec<Output>,
    }

    impl Field {
        fn new(reports: bool) -> Self {
            Field {
                text: String::new(),
                reports,
                paragraphs: true,
                lags: false,
                report: String::new(),
                pending: vec![],
                held: Unconfirmed::default(),
                learned: vec![],
            }
        }

        fn send(&mut self, outputs: Vec<Output>) {
            // The text before each change this click makes, and its edit.
            let mut changes = vec![];
            for output in outputs {
                let before = self.text.clone();
                let edit = match output {
                    Output::Text(t) => (String::new(), t),
                    Output::Replace { delete, text } => (delete, text),
                    Output::Key { code, .. } => {
                        match code {
                            KEY_BACKSPACE => drop(self.text.pop()),
                            KEY_ENTER if self.paragraphs => self.text.clear(),
                            KEY_ENTER => self.text += "\n",
                            _ => {}
                        }
                        changes.push((before, None));
                        continue;
                    }
                    learning => {
                        self.held.hold(learning);
                        self.confirm(false);
                        continue;
                    }
                };
                self.text.truncate(self.text.len() - edit.0.len());
                self.text += &edit.1;
                self.pending.push(edit.clone());
                changes.push((before, Some(edit)));
            }
            if self.reports && !changes.is_empty() {
                if self.lags {
                    // Everything but the last change is reported.
                    let (before, edit) = changes.pop().unwrap();
                    self.report = before;
                    self.pending = edit.into_iter().collect();
                } else {
                    self.report = self.text.clone();
                    self.pending.clear();
                }
                self.confirm(true);
            }
        }

        /// As `Sink::shows_words` does.
        fn confirm(&mut self, reported: bool) {
            let report = &self.report;
            let mut expected = report.clone();
            for (delete, insert) in &self.pending {
                expected.truncate(expected.len() - delete.len());
                expected += insert;
            }
            self.learned.extend(self.held.confirmed(|words| {
                crate::sink::field_shows(report, &expected, words) || (reported && crate::sink::field_shows(report, report, words))
            }));
        }
    }

    fn learn(word: &str) -> Output {
        Output::Learn(word.into())
    }

    fn phrase(words: [&str; 3]) -> Output {
        Output::LearnPhrase(words.map(String::from))
    }

    fn pair(previous: &str, word: &str) -> Output {
        Output::LearnPair(previous.into(), word.into())
    }

    #[test]
    fn a_word_is_learned_once_its_field_shows_it() {
        let mut t = Test::new("us");
        let mut f = Field::new(true);
        for code in [KEY_H, KEY_I, KEY_SPACE, KEY_H, KEY_E, KEY_L] {
            f.send(t.click(code));
        }
        assert_eq!(f.learned, [learn("hi")]);
        // A suggestion shows in the report after it.
        f.send(t.typing.accept("hello"));
        assert_eq!(f.report, "hi hello ");
        assert_eq!(f.learned, [learn("hi"), pair("hi", "hello"), learn("hello")]);
        // Ended by Enter, which Qt reports as a new, empty paragraph.
        for code in [KEY_W, KEY_E, KEY_ENTER] {
            f.send(t.click(code));
        }
        assert_eq!(f.report, "");
        assert_eq!(f.learned[3..], [pair("hello", "we"), phrase(["hi", "hello", "we"]), learn("we")]);
        // Ended by a digit: learned on the next key.
        for code in [KEY_W, KEY_E, KEY_5, KEY_A] {
            f.send(t.click(code));
        }
        assert_eq!(f.learned[6..], [learn("we")]);
        // A field that reports the whole text, with the newline.
        let mut t = Test::new("us");
        let mut f = Field::new(true);
        f.paragraphs = false;
        for code in [KEY_H, KEY_I, KEY_ENTER] {
            f.send(t.click(code));
        }
        f.send(t.typing.accept("hello"));
        assert_eq!(f.report, "hi\nhello ");
        assert_eq!(f.learned, [learn("hi"), learn("hello")]);
    }

    #[test]
    fn a_field_that_reports_late_still_shows_the_words() {
        let mut t = Test::new("us");
        let mut f = Field::new(true);
        f.lags = true;
        f.paragraphs = false;
        for code in [KEY_H, KEY_I, KEY_SPACE, KEY_W, KEY_E, KEY_ENTER] {
            f.send(t.click(code));
        }
        assert_eq!(f.learned, [learn("hi"), pair("hi", "we"), learn("we")]);
        f.send(t.click(KEY_H));
        f.send(t.typing.accept("hello"));
        // Only "h" has been reported. The next commit confirms the suggestion.
        assert_eq!(f.learned.len(), 3);
        // The replacement needs its own report too.
        for code in [KEY_I, KEY_M] {
            f.send(t.click(code));
        }
        f.send(t.typing.accept("I'm"));
        assert_eq!(f.report, "hi we\nhello im");
        assert_eq!(f.learned[3..], [learn("hello")]);
        f.send(t.click(KEY_A));
        assert_eq!(f.report, "hi we\nhello I'm ");
        assert_eq!(f.learned[4..], [pair("hello", "I'm"), learn("I'm")]);
    }

    #[test]
    fn a_field_that_never_shows_the_words_learns_nothing() {
        let mut t = Test::new("us");
        let mut f = Field::new(false);
        // Its last report, from before it lost focus.
        f.report = "so hello ".into();
        for code in [KEY_H, KEY_I, KEY_SPACE, KEY_W, KEY_E, KEY_SPACE] {
            f.send(t.click(code));
        }
        f.send(t.typing.accept("hello"));
        assert_eq!(f.text, "hi we hello ");
        assert!(f.learned.is_empty());
        // Only the last word's learning is still held, and the field changing drops it.
        assert_eq!(f.held.confirmed(|_| true), [pair("we", "hello"), phrase(["hi", "we", "hello"]), learn("hello")]);
        f.held.hold(learn("we"));
        f.held.clear();
        assert!(f.held.confirmed(|_| true).is_empty());
    }

    #[test]
    fn a_tap_cycles_shift_oneshot_caps_off() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(t.typing.shift_held());
        assert!(!t.typing.caps());
        assert_eq!(t.click(MOD_SHIFT_L), []);
        // A locked Shift is caps: it doesn't count as a held Shift.
        assert!(!t.typing.shift_held());
        assert!(t.typing.caps());
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(!t.typing.shift_active());
        assert!(!t.typing.caps());
    }

    #[test]
    fn caps_capitalizes_letters_but_not_digits() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_SHIFT_L);
        t.click(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "HI");
        assert_eq!(t.type_keys(&[KEY_4, KEY_5]), "45");
    }

    /// The `?123` key — found by kind since it shares code 0 with the grip.
    fn symbols_key() -> Key {
        [false, true]
            .iter()
            .flat_map(|&iso| layout::rows(iso, true, true).rows)
            .flatten()
            .find(|k| matches!(k.kind, Kind::Symbols))
            .expect("a ?123 key")
    }

    /// A pane key — the ?123 page's keys are `Text`, typing their label.
    fn text_key(text: &str) -> Key {
        Key { code: 0, width: 1.0, kind: Kind::Text(text.to_string()) }
    }

    /// Click `Text` keys and collect what they type.
    fn type_texts(t: &mut Test, texts: &[&str]) -> String {
        let mut out = String::new();
        for text in texts {
            for o in t.typing.key(&text_key(text), false, Some(&mut t.km)) {
                if let Output::Text(t) = o {
                    out += &t;
                }
            }
        }
        out
    }

    #[test]
    fn the_symbols_layer_types_symbols_until_toggled_back() {
        let mut t = Test::new("us");
        let symbols = symbols_key();
        t.typing.key(&symbols, false, Some(&mut t.km));
        assert!(t.typing.symbols());
        assert_eq!(type_texts(&mut t, &["@", "~", "…"]), "@~…");
        // The layer is sticky — a second tap returns to letters.
        t.typing.key(&symbols, false, Some(&mut t.km));
        assert!(!t.typing.symbols());
        assert_eq!(t.type_keys(&[KEY_A]), "a");
    }

    #[test]
    fn char_keys_on_the_symbols_layer_type_normally() {
        // The pane's digits are Char keys — they keep the keymap's labels.
        let mut t = Test::new("us");
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        assert_eq!(t.type_keys(&[KEY_1, KEY_4]), "14");
    }

    #[test]
    fn space_and_enter_leave_the_symbols_layer() {
        let mut t = Test::new("us");
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        type_texts(&mut t, &["@"]);
        t.click(KEY_SPACE);
        assert!(!t.typing.symbols());
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        t.click(KEY_ENTER);
        assert!(!t.typing.symbols());
    }

    fn writing_pane() -> Key {
        Key { code: 0, width: 1.0, kind: Kind::Pane(handwriting::PANE.into()) }
    }

    #[test]
    fn space_and_enter_keep_the_handwriting_pane() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.typing.key(&writing_pane(), false, Some(&mut t.km));
        for code in [KEY_SPACE, KEY_SPACE, KEY_ENTER, KEY_SPACE] {
            t.click(code);
            assert!(t.typing.symbols(), "{code}");
        }
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        assert!(!t.typing.symbols());
        // It was only that pane.
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        t.click(KEY_SPACE);
        assert!(!t.typing.symbols());
    }

    #[test]
    fn written_words_get_capitals() {
        let write = |t: &mut Test, before: Option<&str>| {
            t.typing.set_field_before(before.map(str::to_string));
            let out = t.typing.written(vec!["word".into()], Vec::new(), false, false);
            out.iter().find_map(|o| if let Output::Text(text) = o { Some(text.trim().to_string()) } else { None }).unwrap()
        };
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(write(&mut t, Some("")), "word", "auto_caps is off");
        // Shift tapped before the pane opened. A Ctrl isn't for the word.
        t.click(MOD_SHIFT_L);
        t.click(MOD_CTRL_L);
        t.typing.key(&writing_pane(), false, Some(&mut t.km));
        assert!(t.typing.shift_active() && !t.typing.command_active());
        assert_eq!(write(&mut t, Some("a ")), "Word");
        assert_eq!(write(&mut t, Some("a Word ")), "word");
        t.typing.set_auto_caps(true);
        for (before, word) in [
            (Some(""), "Word"),
            (Some("Hi."), "Word"),
            (Some("Hi. "), "Word"),
            (Some("Hi!\n"), "Word"),
            (Some("Hi, "), "word"),
            (Some("l'"), "word"),
            // Not known: what was typed last.
            (None, "word"),
        ] {
            assert_eq!(write(&mut t, before), word, "{before:?}");
        }
        t.typing.set_field_before(None);
        type_texts(&mut t, &["."]);
        assert_eq!(write(&mut t, None), "Word");
    }

    #[test]
    fn digits_and_backspace_keep_the_symbols_layer() {
        let mut t = Test::new("us");
        t.typing.key(&symbols_key(), false, Some(&mut t.km));
        t.type_keys(&[KEY_1]);
        assert!(t.typing.symbols());
        t.click(KEY_BACKSPACE);
        assert!(t.typing.symbols());
    }

    #[test]
    fn a_one_shot_shift_shifts_once() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_SHIFT_L);
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        assert!(!t.typing.shift_active());
    }

    #[test]
    fn a_shift_hold_engages_caps() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.typing.long_press(MOD_SHIFT_L), []);
        assert!(t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "HI");
    }

    #[test]
    fn a_modifier_tap_sends_no_key() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.click(MOD_SUPER_L), []);
        assert!(t.typing.mods().is_active(MOD_SUPER_L));
    }

    #[test]
    fn a_modifier_off_the_tap_list_fires_once_and_holds_to_arm() {
        let mut t = Test::new("us");
        t.typing.set_tap_mode(true);
        t.typing.set_tap_modifiers(layout::tap_modifiers("shift ctrl alt"));
        // Super fires once on tap, like the key.
        assert_eq!(t.click(MOD_SUPER_L), [Output::Key { code: MOD_SUPER_L, held: vec![] }]);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
        // Holding it arms it for a chord instead; the chord spends it.
        assert_eq!(t.typing.long_press(MOD_SUPER_L), []);
        assert!(t.typing.mods().is_active(MOD_SUPER_L));
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_SUPER_L] }]);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
        // Two holds lock it on for repeated chords; a tap takes it off.
        t.typing.long_press(MOD_SUPER_L);
        t.typing.long_press(MOD_SUPER_L);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_SUPER_L] }]);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_SUPER_L] }]);
        t.click(MOD_SUPER_L);
        assert!(!t.typing.mods().is_active(MOD_SUPER_L));
    }

    #[test]
    fn a_slow_second_shift_tap_turns_off_not_caps() {
        let mut t = Test::new("us");
        t.tap_mode();
        // The caps window is measured from the tap that armed Shift; an
        // expired window (0ms here) makes the second tap just turn it off.
        t.typing.set_caps_window(0);
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(t.typing.shift_held());
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert!(!t.typing.shift_active());
        assert!(!t.typing.caps());
    }

    #[test]
    fn a_ctrl_double_tap_locks_and_a_slow_tap_only_toggles() {
        let mut t = Test::new("us");
        t.tap_mode();
        // A deliberate double tap locks Ctrl, like Shift's caps.
        t.click(MOD_CTRL_L);
        t.click(MOD_CTRL_L);
        assert!(t.typing.mods().is_locked(MOD_CTRL_L));
        t.click(MOD_CTRL_L); // a tap frees a locked modifier
        assert!(!t.typing.mods().is_active(MOD_CTRL_L));
        // A slow second tap is just the toggle: off, never locked.
        t.typing.set_caps_window(0);
        t.click(MOD_CTRL_L);
        t.click(MOD_CTRL_L);
        assert!(!t.typing.mods().is_active(MOD_CTRL_L));
        assert!(!t.typing.mods().is_locked(MOD_CTRL_L));
    }

    #[test]
    fn a_modifier_hold_sends_it_alone() {
        let mut t = Test::new("us");
        t.tap_mode();
        assert_eq!(t.typing.long_press(MOD_SUPER_L), [Output::Key { code: MOD_SUPER_L, held: vec![] }]);
        // And it turns a live one off, like the click did.
        t.click(MOD_CTRL_L); // one-shot
        assert_eq!(t.typing.long_press(MOD_CTRL_L), []);
        assert!(!t.typing.mods().is_active(MOD_CTRL_L));
    }

    #[test]
    fn a_ctrl_tap_arms_a_shortcut() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_CTRL_L);
        assert_eq!(t.click(KEY_C), [Output::Key { code: KEY_C, held: vec![MOD_CTRL_L] }]);
        assert!(!t.typing.command_active());
    }

    /// Press a key and swipe on from it: the press is taken back.
    fn kept(word: &str, wrong: &[&str]) -> Output {
        Output::Kept { by: Guess::Swipe, shown: word.into(), word: word.into(), wrong: wrong.iter().map(|w| w.to_string()).collect() }
    }

    fn swipe(t: &mut Test, code: u16, words: &[&str]) -> Vec<Output> {
        let out = t.click(code);
        let Some(Output::Text(typed)) = out.last().cloned() else { panic!("{out:?}") };
        t.typing.unpress(&typed);
        let mut sent = out[..out.len() - 1].to_vec();
        sent.extend(t.typing.swipe(&typed, words.iter().map(|w| w.to_string()).collect(), t.typing.word() == "l'"));
        sent
    }

    const H: u16 = 35;

    #[test]
    fn a_swipe_joins_an_elided_article() {
        let mut t = Test::new("us");
        t.click(38);
        t.click(40);
        assert_eq!(t.typing.word(), "l'");
        assert_eq!(swipe(&mut t, H, &["hotel", "hot"]), [text("hotel ")]);
        assert_eq!(t.typing.previous(), Some("l'hotel"));
        // Deleting it leaves the article.
        t.typing.set_field_before(Some("l'hotel ".into()));
        let out = t.click(KEY_BACKSPACE);
        assert_eq!(out.iter().filter(|o| !o.is_learning()).count(), 6);
        assert_eq!(out[6..], [Output::Deleted(Guess::Swipe, "hotel".into())]);
        assert_eq!(t.typing.word(), "l'");
        // Learned as the field shows it.
        t.typing.set_field_before(None);
        assert_eq!(swipe(&mut t, H, &["hotel"]), [text("hotel ")]);
        assert_eq!(
            swipe(&mut t, H, &["home"]),
            [
                Output::Learn("l'hotel".into()),
                Output::Kept { by: Guess::Swipe, shown: "l'hotel".into(), word: "hotel".into(), wrong: Vec::new() },
                text("home ")
            ]
        );
    }

    #[test]
    fn swiped_words_are_spaced_and_learned_when_kept() {
        let mut t = Test::new("us");
        assert_eq!(swipe(&mut t, H, &["hello", "hero"]), [text("hello ")]);
        assert_eq!(t.typing.swiped_others().unwrap(), ["hero"]);
        assert_eq!(swipe(&mut t, H, &["home"]), [Output::Learn("hello".into()), kept("hello", &[]), text("home ")]);
        // Punctuation takes the space, and ends the pair.
        let out = t.click(52);
        assert_eq!(
            out,
            [
                Output::LearnPair("hello".into(), "home".into()),
                Output::Learn("home".into()),
                kept("home", &[]),
                Output::Replace { delete: " ".into(), text: ".".into() }
            ]
        );
        assert_eq!(swipe(&mut t, H, &["hey"]), [text(" hey ")]);
    }

    #[test]
    fn a_swipe_after_tapped_letters_starts_a_new_word() {
        let mut t = Test::new("us");
        t.click(23); // i
        t.click(20); // t
        assert_eq!(swipe(&mut t, H, &["has"]), [Output::Learn("it".into()), text(" has ")]);
        // Nothing found: as if the press never was.
        t.click(23);
        assert_eq!(swipe(&mut t, H, &[]), []);
        assert_eq!(t.typing.word(), "i");
    }

    fn other(at: Range<usize>, text: &str) -> Other {
        Other { at, text: text.into() }
    }

    fn write(t: &mut Test, words: &str, others: &[Other]) -> Vec<Output> {
        t.typing.written(words.split(' ').map(String::from).collect(), others.to_vec(), false, false)
    }

    /// Press Backspace right after `before`, and see what is to be learned.
    fn reject(t: &mut Test, before: &str) -> Vec<Output> {
        t.typing.set_field_before(Some(before.into()));
        let mut out = t.click(KEY_BACKSPACE);
        out.retain(Output::is_learning);
        t.typing.set_field_before(None);
        out
    }

    #[test]
    fn written_words_are_typed_learned_and_deleted_together() {
        let others = [other(1..2, "worlds"), other(0..1, "Hallo"), other(1..2, "word")];
        let mut t = Test::new("us");
        assert_eq!(swipe(&mut t, H, &["oh"]), [text("oh ")]);
        let out = write(&mut t, "hello world again", &others);
        assert_eq!(out, [Output::Learn("oh".into()), kept("oh", &[]), text("hello world again ")]);
        assert_eq!(t.typing.previous(), Some("again"));
        let finished = [("again", " "), ("world", " again "), ("hello", " world again ")];
        assert_eq!(t.typing.finished(), finished.map(|(word, after)| (word.to_string(), after.to_string())));
        assert_eq!(t.typing.swiped_others().unwrap(), ["worlds", "Hallo", "word"]);
        // A pick replaces the word it is for, wherever that is.
        assert_eq!(t.typing.part_replaced("Hallo").as_deref(), Some("hello"));
        assert_eq!(t.typing.part_replaced("worlds").as_deref(), Some("world"));
        assert_eq!(t.typing.part_replaced("again"), None);
        let out = t.typing.accept("worlds");
        assert_eq!(out, [Output::Replace { delete: "world again ".into(), text: "worlds again ".into() }]);
        assert_eq!(t.typing.swiped_others().unwrap(), ["world", "Hallo", "word"]);
        t.typing.accept("Hallo");
        // All are learned, in order, once something else is typed.
        let learned = swipe(&mut t, H, &["hey"]);
        let pair = |a: &str, b: &str| Output::LearnPair(a.into(), b.into());
        let word = |a: &str| Output::Learn(a.into());
        let stayed = |word: &str, wrong: &[&str]| {
            let wrong = wrong.iter().map(|word| word.to_string()).collect();
            Output::Kept { by: Guess::Writing, shown: word.into(), word: word.into(), wrong }
        };
        let learn = vec![
            word("Hallo"),
            stayed("Hallo", &["hello"]),
            pair("Hallo", "worlds"),
            word("worlds"),
            stayed("worlds", &["world"]),
            pair("worlds", "again"),
            phrase(["Hallo", "worlds", "again"]),
            word("again"),
            stayed("again", &[]),
        ];
        let learn_after = vec![pair("oh", "Hallo"), phrase(["oh", "Hallo", "worlds"])];
        let together = Output::Together {
            shown: "Hallo worlds again".into(),
            learn: learn.clone(),
            before: vec!["oh".into()],
            learn_after: learn_after.clone(),
        };
        assert_eq!(learned, [together, text("hey ")]);
        // As soon as the field shows them all.
        let mut held = Unconfirmed::default();
        held.hold(learned[0].clone());
        assert_eq!(held.confirmed(|words| words == ["again"]), []);
        assert_eq!(held.confirmed(|words| words == ["Hallo", "worlds", "again"]), learn);
        // What reaches back to the word before them needs that shown too.
        held.hold(learned[0].clone());
        assert_eq!(held.confirmed(|words| ["oh", "Hallo", "worlds", "again"].ends_with(words)), [learn, learn_after].concat());
        assert_eq!(t.typing.before(), ["again", "hey"]);
        // A number after them can't be told from what ended the last word.
        let mut t = Test::new("us");
        write(&mut t, "hello world 12", &[]);
        let learned = swipe(&mut t, H, &["hey"]);
        assert!(matches!(&learned[0], Output::Together { shown, learn, .. } if shown == "hello world" && learn.len() == 5), "{learned:?}");
        // Backspace deletes them all, where they still show.
        let mut t = Test::new("us");
        write(&mut t, "hello world", &others);
        t.typing.set_field_before(Some("Oh hello world ".into()));
        assert_eq!(t.click(KEY_BACKSPACE).len(), "hello world ".len());
        assert!(t.typing.swiped_others().is_none());
        // Deleted, they are in no phrase, and nothing follows them.
        assert_eq!(t.typing.before(), Vec::<&str>::new());
        let learned = [swipe(&mut t, H, &["her"]), t.click(KEY_A)].concat();
        assert!(!learned.iter().any(|output| matches!(output, Output::LearnPhrase(_) | Output::Together { .. })), "{learned:?}");
        // Shift is for the first word.
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(MOD_SHIFT_L);
        assert_eq!(write(&mut t, "hello world", &others), [text("Hello world ")]);
    }

    #[test]
    fn spoken_words_are_typed_and_teach_nothing() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        let speak = |t: &mut Test, before: &str, words: &str| {
            t.typing.set_field_before(Some(before.into()));
            t.typing.spoken(words.split(' ').map(String::from).collect(), false, |word| word == "Hello" || word == "How")
        };
        assert_eq!(speak(&mut t, "", "Hello there. How are you?"), [Output::Text("Hello there. How are you? ".into())]);
        assert!(t.typing.finished().is_empty() && t.typing.before().is_empty());
        // The next piece is a sentence of its own, or goes on with one.
        assert_eq!(speak(&mut t, "Fine. ", "Hello, Anna"), [Output::Text("Hello, Anna ".into())]);
        assert_eq!(speak(&mut t, "I said", "Hello, Anna"), [Output::Text(" hello, Anna ".into())]);
        assert_eq!(speak(&mut t, "I met ", "Anna"), [Output::Text("Anna ".into())]);
        // Where the field doesn't show its text, our own has to do.
        let mut blind = Test::new("us");
        let words = || vec!["Hello".to_string(), "there.".to_string()];
        assert_eq!(blind.typing.spoken(words(), false, |_| true), [Output::Text("Hello there. ".into())]);
        assert_eq!(blind.typing.spoken(words(), false, |_| true), [Output::Text("Hello there. ".into())]);
        blind.click(16);
        assert_eq!(blind.typing.spoken(words(), false, |_| true), [Output::Text(" hello there. ".into())]);
        // What is typed next isn't learned as coming after it.
        t.typing.set_field_before(None);
        for code in [16, 17, KEY_SPACE] {
            let out = t.click(code);
            assert!(
                !out.iter().any(|output| matches!(output, Output::LearnPair(..) | Output::Kept { .. } | Output::Together { .. })),
                "{out:?}"
            );
        }
        // Backspace takes back a whole piece, and that teaches nothing either.
        speak(&mut t, "So ", "it is");
        t.typing.set_field_before(Some("So it is ".into()));
        let out = t.click(KEY_BACKSPACE);
        assert_eq!(out.len(), "it is ".len());
        assert!(!out.iter().any(Output::is_learning));
        assert!(t.typing.spoken(vec![], false, |_| true).is_empty());
    }

    #[test]
    fn a_written_space_can_be_corrected() {
        let mut t = Test::new("us");
        write(&mut t, "hello world again", &[other(0..2, "helloworld"), other(2..3, "a gain"), other(1..2, "word")]);
        let out = t.typing.accept("helloworld");
        assert_eq!(out, [Output::Replace { delete: "hello world again ".into(), text: "helloworld again ".into() }]);
        assert_eq!(t.typing.swiped_others().unwrap(), ["hello world", "a gain"]);
        let out = t.typing.accept("a gain");
        assert_eq!(out, [Output::Replace { delete: "again ".into(), text: "a gain ".into() }]);
        assert_eq!(t.typing.previous(), Some("gain"));
        let out = t.typing.accept("hello world");
        assert_eq!(out, [Output::Replace { delete: "helloworld a gain ".into(), text: "hello world a gain ".into() }]);
        // No word was wrong.
        let Some(Output::Together { shown, learn: learned, .. }) = swipe(&mut t, H, &["hey"]).into_iter().next() else {
            panic!("nothing learned")
        };
        assert_eq!(shown, "hello world a gain");
        assert!(learned.iter().all(|output| !matches!(output, Output::Kept { wrong, .. } if !wrong.is_empty())));
    }

    #[test]
    fn another_try_at_writing_means_something_else() {
        // A single word is like a swiped one, but learned apart.
        let mut t = Test::new("us");
        let others = [other(0..1, "dear"), other(0..1, "cleat")];
        assert_eq!(write(&mut t, "clear", &others), [text("clear ")]);
        assert_eq!(reject(&mut t, "oh clear "), [Output::Deleted(Guess::Writing, "clear".into())]);
        assert_eq!(write(&mut t, "clear", &others), [text("dear ")]);
        assert_eq!(t.typing.swiped_others().unwrap(), ["cleat", "clear"]);
        assert_eq!(t.typing.part_replaced("cleat"), None, "there is only one");
        // Which of several was wrong isn't known, but it wasn't this phrase.
        let mut t = Test::new("us");
        let others = [other(1..2, "sky"), other(0..1, "dear")];
        write(&mut t, "clear shy", &others);
        assert_eq!(reject(&mut t, "clear shy "), []);
        assert_eq!(write(&mut t, "clear shy", &others), [text("clear sky ")]);
        t.typing.accept("dear");
        assert_eq!(reject(&mut t, "dear sky "), []);
        assert_eq!(write(&mut t, "clear shy", &others), [text("dear shy ")]);
        // The same words after others are something new.
        assert_eq!(write(&mut t, "clear shy", &others).last(), Some(&text("clear shy ")));
    }

    /// The text that `out` makes of `before`.
    fn after(before: &str, out: &[Output]) -> String {
        out.iter().fold(before.to_string(), |shown, output| match output {
            Output::Text(text) => shown + text,
            Output::Replace { delete, text } => shown.strip_suffix(delete.as_str()).unwrap().to_string() + text,
            _ => shown,
        })
    }

    #[test]
    fn written_punctuation_is_spaced_like_typed() {
        for (before, written, after_it) in [
            ("", "hello, world.", "hello, world. "),
            ("so ", "l'acqua, è.", "so l'acqua, è. "),
            // Too late for the word: it goes where our space is.
            ("so ", ".", "so. "),
            ("so ", "?!", "so?! "),
            ("so", ",", "so, "),
            ("so. ", "(well)", "so. (well) "),
            ("so ", "(", "so ("),
            ("so (", "well)", "so (well) "),
            ("so ", "- well", "so - well "),
        ] {
            let mut t = Test::new("us");
            t.tap_mode();
            t.typing.auto_space = before.ends_with(' ');
            t.typing.set_field_before(Some(before.into()));
            assert_eq!(after(before, &write(&mut t, written, &[])), after_it, "{before}|{written}");
        }
        // What is typed after a bracket is in it.
        let mut t = Test::new("us");
        write(&mut t, "(", &[]);
        assert_eq!(t.click(KEY_DOT), [text(".")]);
        // A space of the user's stays.
        let mut t = Test::new("us");
        t.typing.set_field_before(Some("so ".into()));
        assert_eq!(after("so ", &write(&mut t, ".", &[])), "so . ");
    }

    #[test]
    fn a_written_sentence_mark_gives_the_next_word_a_capital() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.typing.set_field_before(Some(String::new()));
        let others = [other(0..1, "so,"), other(1..2, "than")];
        let shown = after("", &write(&mut t, "so. (then) no", &others));
        assert_eq!(shown, "So. (Then) no ");
        assert!(!t.typing.shift_active());
        // It goes with the mark, and comes back with it.
        let shown = after(&shown, &t.typing.accept("So,"));
        assert_eq!(shown, "So, (then) no ");
        let shown = after(&shown, &t.typing.accept("So."));
        assert_eq!(shown, "So. (Then) no ");
        // What is typed next too, where the field doesn't say.
        t.typing.set_field_before(None);
        write(&mut t, "yes!", &[]);
        assert!(t.typing.shift_active());
        t.typing.set_auto_caps(false);
        assert_eq!(after("", &write(&mut Test::new("us"), "so. then", &[])), "so. then ");
    }

    #[test]
    fn a_capital_goes_with_its_full_stop_wherever_it_is_shown() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.typing.set_field_before(Some(String::new()));
        let others = [other(0..1, "so,"), other(1..2, "than"), other(1..2, "then,")];
        let mut shown = after("", &write(&mut t, "so. then no", &others));
        for (pick, strip, text) in [
            ("So,", ["So.", "than", "then,"], "So, then no "),
            ("than", ["then", "So.", "then,"], "So, than no "),
            ("So.", ["So,", "Then", "Then,"], "So. Than no "),
            ("Then,", ["Than", "So,", "Then"], "So. Then, no "),
            ("So,", ["So.", "than", "then"], "So, then, no "),
        ] {
            shown = after(&shown, &t.typing.accept(pick));
            assert_eq!((shown.as_str(), t.typing.swiped_others().unwrap()), (text, strip.map(String::from).to_vec()), "{pick}");
        }
        // "then" was right but for its capital and its comma.
        let [Output::Together { learn, .. }] = &t.typing.end_word(true)[..] else { panic!() };
        let wrong =
            learn.iter().find_map(|o| if let Output::Kept { word, wrong, .. } = o { (word == "then").then_some(wrong) } else { None });
        assert_eq!(wrong.unwrap(), &["than"]);
    }

    #[test]
    fn where_a_password_may_be_nothing_is_changed_or_told() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.typing.set_field_before(Some(String::new()));
        t.typing.set_password_screen(true);
        assert_eq!(after("", &write(&mut t, "so. then no", &[other(0..1, "so!")])), "so. then no ");
        assert_eq!(t.typing.accept("so!"), [Output::Replace { delete: "so. then no ".into(), text: "so! then no ".into() }]);
        let mut t = Test::new("us");
        write(&mut t, "so then", &[]);
        assert_eq!(t.typing.finished().len(), 2);
        t.typing.set_sensitive(true);
        assert_eq!(t.typing.finished(), []);
    }

    #[test]
    fn punctuation_is_not_learned_with_a_word() {
        let mut t = Test::new("us");
        write(&mut t, "(well, you know) this.", &[other(0..1, "(well"), other(1..2, "your")]);
        assert_eq!(t.typing.previous(), None);
        let finished = [("this", ". "), ("know", ") this. "), ("you", " know) this. "), ("well", ", you know) this. ")];
        assert_eq!(t.typing.finished(), finished.map(|(word, after)| (word.to_string(), after.to_string())));
        // Only its punctuation was wrong, so the word wasn't.
        t.typing.accept("(well");
        t.typing.accept("your");
        let [Output::Together { shown, learn: all, .. }] = &t.typing.end_word(true)[..] else { panic!() };
        assert_eq!(shown, "(well your know) this");
        let pairs: Vec<_> =
            all.iter().filter_map(|o| if let Output::LearnPair(a, b) = o { Some((a.as_str(), b.as_str())) } else { None }).collect();
        assert_eq!(pairs, [("well", "your"), ("your", "know")]);
        let kept: Vec<_> = all
            .iter()
            .filter_map(|o| if let Output::Kept { word, wrong, .. } = o { Some((word.as_str(), wrong.join(" "))) } else { None })
            .collect();
        assert_eq!(kept, [("well", String::new()), ("your", "you".into()), ("know", String::new()), ("this", String::new())]);
        // Deleted: it may have been the punctuation. That isn't tried again.
        let mut t = Test::new("us");
        let shown = after("", &write(&mut t, "hello.", &[]));
        t.typing.set_field_before(Some(shown));
        assert!(!t.click(KEY_BACKSPACE).contains(&Output::Deleted(Guess::Writing, "hello".into())));
        t.typing.set_field_before(Some(String::new()));
        assert_eq!(after("", &write(&mut t, "hello.", &[other(0..1, "hello,")])), "hello, ");
    }

    #[test]
    fn no_phrase_goes_over_a_written_sign() {
        let learned = |before: &str, written: &str, pick: Option<&str>| {
            let mut t = Test::new("us");
            for word in before.split(' ') {
                swipe(&mut t, H, &[word]);
            }
            write(&mut t, written, &[other(0..1, "she."), other(0..1, "she")]);
            pick.map(|pick| t.typing.accept(pick));
            // What is typed next follows from what was written, too.
            let mut out = swipe(&mut t, H, &["next"]);
            out.extend(t.click(KEY_A));
            let mut held = Unconfirmed::default();
            let all = |output: Output| {
                held.hold(output);
                held.confirmed(|_| true)
            };
            let out: Vec<Output> = out.into_iter().filter(Output::is_learning).flat_map(all).collect();
            let shown = |output: &Output| match output {
                Output::LearnPair(a, b) => Some(format!("{a} {b}")),
                Output::LearnPhrase(words) => Some(words.join(" ")),
                _ => None,
            };
            let mut found: Vec<String> = out.iter().filter_map(shown).collect();
            found.sort();
            found.join(", ")
        };
        assert_eq!(learned("oh so", "he", None), "he next, oh so he, so he, so he next");
        assert_eq!(learned("oh so", "he.", None), "oh so he, so he");
        assert_eq!(learned("oh so", "(he", None), "he next");
        assert_eq!(learned("oh so", "he, who is", None), "is next, oh so he, so he, who is, who is next");
        assert_eq!(learned("oh so", "- he", None), "he next");
        // Picked over: nothing with "he", whatever its sign was.
        assert_eq!(learned("oh so", "he.", Some("she")), "oh so she, she next, so she, so she next");
        assert_eq!(learned("oh so", "he", Some("she.")), "oh so she, so she");
        // Deleted: nor any with that.
        let mut t = Test::new("us");
        swipe(&mut t, H, &["oh"]);
        swipe(&mut t, H, &["so"]);
        write(&mut t, "he.", &[]);
        t.typing.set_field_before(Some("oh so he. ".into()));
        assert!(!t.click(KEY_BACKSPACE).iter().any(Output::is_learning));
        assert_eq!(t.typing.before(), ["oh", "so"]);
    }

    #[test]
    fn a_written_abbreviation_ends_no_sentence() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.typing.set_field_before(Some("ask ".into()));
        assert_eq!(after("", &write(&mut t, "dr. who, etc. so. then", &[])), "dr. who, etc. so. Then ");
        write(&mut t, "dr.", &[]);
        assert!(!t.typing.shift_active());
        t.typing.set_field_before(Some("ask dr. ".into()));
        assert_eq!(after("", &write(&mut t, "who", &[])), "who ");
    }

    #[test]
    fn a_pick_replaces_the_swiped_word() {
        let mut t = Test::new("us");
        swipe(&mut t, H, &["hello", "hero", "halo"]);
        assert_eq!(t.typing.accept("halo"), [Output::Replace { delete: "hello ".into(), text: "halo ".into() }]);
        assert_eq!(t.typing.swiped_others().unwrap(), ["hello", "hero"]);
        assert_eq!(swipe(&mut t, H, &["home"]), [Output::Learn("halo".into()), kept("halo", &["hello"]), text("home ")]);
        // Back to the first word: it was right after all.
        let mut t = Test::new("us");
        swipe(&mut t, H, &["hello", "hero", "halo"]);
        t.typing.accept("hero");
        t.typing.accept("hello");
        assert_eq!(swipe(&mut t, H, &["home"]), [Output::Learn("hello".into()), kept("hello", &["hero"]), text("home ")]);
    }

    #[test]
    fn another_try_means_none_of_the_words_deleted_there() {
        let mut t = Test::new("us");
        let words = ["hello", "hero", "halo"];
        let deleted = |word: &str| Output::Deleted(Guess::Swipe, word.into());
        let reject = |t: &mut Test, word: &str| {
            t.typing.set_field_before(Some(format!("oh {word} ")));
            let mut out = t.click(KEY_BACKSPACE);
            out.retain(Output::is_learning);
            t.typing.set_field_before(Some("oh ".into()));
            out
        };
        assert_eq!(swipe(&mut t, H, &words), [text("hello ")]);
        assert_eq!(reject(&mut t, "hello"), [deleted("hello")]);
        assert_eq!(swipe(&mut t, H, &words), [text("hero ")]);
        assert_eq!(t.typing.swiped_others().unwrap(), ["halo", "hello"]);
        assert_eq!(reject(&mut t, "hero"), [deleted("hero")]);
        assert_eq!(swipe(&mut t, H, &words), [text("halo ")]);
        // Kept, so it is over: the next word is another one.
        assert_eq!(swipe(&mut t, H, &words).last().unwrap(), &text("hello "));
        // A pick deleted too: neither was meant, and nothing is learned.
        t.typing.accept("hero");
        assert_eq!(reject(&mut t, "hero"), [deleted("hello"), deleted("hero")]);
        assert_eq!(swipe(&mut t, H, &words), [text("halo ")]);
        reject(&mut t, "halo");
        // With nothing else left, the best one is as good as any.
        assert_eq!(swipe(&mut t, H, &words), [text("hello ")]);
    }

    #[test]
    fn a_deleted_word_is_back_after_anything_else() {
        let other = |act: fn(&mut Test)| {
            let mut t = Test::new("us");
            swipe(&mut t, H, &["hello", "hero"]);
            t.typing.set_field_before(Some("hello ".into()));
            t.click(KEY_BACKSPACE);
            t.typing.set_field_before(Some(String::new()));
            act(&mut t);
            swipe(&mut t, H, &["hello", "hero"]).pop().unwrap()
        };
        assert_eq!(other(|_| {}), text("hero "));
        assert_eq!(other(|t| _ = t.click(KEY_BACKSPACE)), text("hello "));
        assert_eq!(other(|t| _ = t.typing.field_reset(None)), text("hello "));
        assert_eq!(other(|t| _ = t.typing.accept("so")), text("hello "));
        // But not after a key that types nothing, or a slide on Backspace.
        assert_eq!(other(|t| _ = t.click(MOD_SHIFT_L)), text("hero "));
        assert_eq!(other(|t| _ = t.typing.word_delete()), text("hero "));
        // Nor is a try that stayed forgotten later.
        assert_eq!(other(|t| _ = swipe(t, H, &["hello", "hero"])), text("hello "));
    }

    #[test]
    fn backspace_deletes_a_swiped_word_only_where_it_shows() {
        let back = Output::Key { code: layout::KEY_BACKSPACE, held: vec![] };
        for (field, times) in [(Some("oh hey "), 4), (Some("oh he"), 1), (None, 1)] {
            let mut t = Test::new("us");
            swipe(&mut t, H, &["hey"]);
            t.typing.set_field_before(field.map(String::from));
            let mut out = t.click(layout::KEY_BACKSPACE);
            out.retain(|o| !o.is_learning());
            assert_eq!(out, vec![back.clone(); times]);
            t.typing.set_field_before(None);
            assert_eq!(t.click(layout::KEY_BACKSPACE), std::slice::from_ref(&back));
        }
    }

    #[test]
    fn a_space_after_a_swipe_is_already_there() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        swipe(&mut t, H, &["hey"]);
        assert_eq!(t.click(57), [Output::Learn("hey".into()), kept("hey", &[])]);
        assert_eq!(t.click(57), [Output::Replace { delete: " ".into(), text: ". ".into() }]);
    }

    #[test]
    fn swiped_words_follow_shift_and_caps() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.click(layout::MOD_SHIFT_L);
        assert_eq!(swipe(&mut t, H, &["hey", "John"]), [text("Hey ")]);
        assert_eq!(swipe(&mut t, H, &["John"]).last(), Some(&text("John ")));
        t.typing.long_press(layout::MOD_SHIFT_L);
        assert_eq!(swipe(&mut t, H, &["don't"]).last(), Some(&text("DON'T ")));
    }

    #[test]
    fn password_fields_learn_no_swipes() {
        let mut t = Test::new("us");
        t.typing.sensitive = true;
        swipe(&mut t, H, &["hey"]);
        assert_eq!(t.typing.previous(), None);
        assert_eq!(swipe(&mut t, H, &["home"]), [text("home ")]);
    }

    #[test]
    fn a_popup_pick_types_instead_of_the_held_back_press() {
        let mut t = Test::new("us");
        t.click(KEY_H);
        t.click(KEY_E);
        assert_eq!(t.typing.word(), "he");
        assert_eq!(t.typing.pick_alternate("e", "é"), [text("é")]);
        assert_eq!(t.typing.word(), "hé");
        // The word the pick finished is what gets learned.
        assert_eq!(t.click(KEY_SPACE), [text(" "), Output::Learn("hé".into())]);
    }

    #[test]
    fn a_popup_pick_after_a_one_shot_shift_types_instead() {
        let mut t = Test::new("us");
        t.tap_mode();
        // Shift armed then a key: the pick replaces the shifted glyph.
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert_eq!(t.click(KEY_SEMICOLON), [text(":")]);
        assert_eq!(t.typing.pick_alternate(":", ";"), [text(";")]);
        // Shift armed and tapped back off, then a key: same pick works.
        t.typing.set_caps_window(0);
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert_eq!(t.click(MOD_SHIFT_L), []);
        assert_eq!(t.click(KEY_SEMICOLON), [text(";")]);
        assert_eq!(t.typing.pick_alternate(";", ":"), [text(":")]);
    }

    #[test]
    fn a_popup_pick_after_a_symbol_keeps_the_word_gone() {
        let mut t = Test::new("us");
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_4);
        assert_eq!(t.typing.pick_alternate("4", "⁴"), [text("⁴")]);
        assert_eq!(t.typing.word(), "");
    }

    #[test]
    fn a_sentence_start_arms_shift() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.typing.sentence_start();
        assert!(t.typing.shift_held());
        // Again doesn't cycle to caps: it only arms.
        t.typing.sentence_start();
        assert!(t.typing.shift_held());
        // And it spends on the next letter.
        assert_eq!(t.type_keys(&[KEY_H, KEY_I]), "Hi");
        assert!(!t.typing.shift_active());
    }

    /// Both ways to say that a password is typed here.
    const PASSWORD: [fn(&mut Typing, bool); 2] = [Typing::set_sensitive, Typing::set_password_screen];

    #[test]
    fn a_password_gets_no_capitals_or_periods() {
        for set_password in PASSWORD {
            let mut t = Test::new("us");
            t.typing.set_auto_caps(true);
            t.typing.set_double_space(true);
            set_password(&mut t.typing, true);
            t.typing.sentence_start();
            assert_eq!(t.type_keys(&[KEY_A, KEY_SPACE, KEY_SPACE, KEY_A, KEY_DOT, KEY_SPACE, KEY_A]), "a  a. a");
            t.click(KEY_ENTER);
            assert!(!t.typing.shift_active());
            // The next field that isn't one has both again.
            set_password(&mut t.typing, false);
            t.typing.field_reset(None);
            t.typing.sentence_start();
            assert_eq!(t.type_keys(&[KEY_H, KEY_I, KEY_SPACE]), "Hi ");
            assert!(matches!(t.click(KEY_SPACE)[..], [Output::Replace { .. }, ..]));
            assert!(t.typing.shift_held());
        }
    }

    #[test]
    fn a_field_that_turns_out_to_be_a_password_drops_only_automatic_shift() {
        for set_password in PASSWORD {
            let mut t = Test::new("us");
            t.tap_mode();
            t.typing.set_auto_caps(true);
            t.typing.sentence_start();
            set_password(&mut t.typing, true);
            assert!(!t.typing.shift_active());

            // Tapped before the report, or tapped off and on again after it.
            for tapped_first in [true, false] {
                set_password(&mut t.typing, false);
                if tapped_first {
                    t.click(MOD_SHIFT_L);
                    t.typing.sentence_start();
                } else {
                    t.typing.sentence_start();
                    t.typing.mod_tap_at = None;
                    t.click(MOD_SHIFT_L);
                    assert!(!t.typing.shift_active());
                    t.click(MOD_SHIFT_L);
                }
                set_password(&mut t.typing, true);
                assert!(t.typing.shift_held(), "tapped first: {tapped_first}");
                t.typing.clear_mods();
            }
        }
    }

    #[test]
    fn a_period_space_arms_shift() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_DOT);
        assert!(!t.typing.shift_active());
        t.click(KEY_SPACE);
        assert!(t.typing.shift_held());
    }

    #[test]
    fn sentence_marks_arm_shift() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        // "!" and "?" count too; other marks (",") do not.
        for mark in [KEY_1, KEY_SLASH] {
            t.type_keys(&[KEY_H, KEY_I]);
            t.arm(MOD_SHIFT_L);
            t.click(mark);
            assert!(!t.typing.shift_active());
            t.click(KEY_SPACE);
            assert!(t.typing.shift_held(), "mark {mark} should arm");
            t.typing.clear_mods();
        }
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_COMMA);
        t.click(KEY_SPACE);
        assert!(!t.typing.shift_held());
        // Nor does the dot of an abbreviation, where the field shows it.
        for (before, arms) in [("ask dr.", false), ("ask her.", true)] {
            t.typing.clear_mods();
            t.typing.set_field_before(Some(before.into()));
            t.click(KEY_SPACE);
            assert_eq!(t.typing.shift_held(), arms, "{before}");
        }
    }

    #[test]
    fn enter_arms_shift_for_the_new_line() {
        let mut t = Test::new("us");
        t.typing.set_auto_caps(true);
        t.click(KEY_ENTER);
        assert!(t.typing.shift_held());
    }

    #[test]
    fn a_second_space_after_a_word_types_a_period() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.typing.set_auto_caps(true);
        t.type_keys(&[KEY_H, KEY_I]);
        assert_eq!(t.click(KEY_SPACE), [text(" "), Output::Learn("hi".into())]);
        assert_eq!(t.click(KEY_SPACE), [Output::Replace { delete: " ".into(), text: ". ".into() }]);
        // The ". " is a sentence start: Shift one-shots for the next word.
        assert!(t.typing.shift_held());
        assert_eq!(t.type_keys(&[KEY_W]), "W");
    }

    #[test]
    fn a_second_space_without_a_word_just_spaces() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        // And after punctuation the space after it isn't a word's.
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_DOT);
        t.click(KEY_SPACE);
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
    }

    #[test]
    fn a_backspace_then_double_space_still_types_a_period() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_BACKSPACE);
        // The Backspace cleared `last_char`, but the field still ends in
        // "h" — the space's check reads the field where it can.
        t.typing.set_field_before(Some("h".into()));
        assert_eq!(t.click(KEY_SPACE), [text(" ")]);
        t.typing.set_field_before(Some("h ".into()));
        assert_eq!(t.click(KEY_SPACE), [Output::Replace { delete: " ".into(), text: ". ".into() }]);
    }

    #[test]
    fn a_backspace_undoes_a_double_spaces_period() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_SPACE);
        assert_eq!(t.click(KEY_SPACE), [Output::Replace { delete: " ".into(), text: ". ".into() }]);
        // The very next Backspace turns it back into two spaces —
        // the escape for typing code.
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Replace { delete: ". ".into(), text: "  ".into() }]);
        // Only that one: the next Backspace is ordinary.
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: Vec::new() }]);
    }

    #[test]
    fn a_key_between_ends_the_period_undo() {
        let mut t = Test::new("us");
        t.typing.set_double_space(true);
        t.type_keys(&[KEY_H, KEY_I]);
        t.click(KEY_SPACE);
        t.click(KEY_SPACE);
        t.type_keys(&[KEY_1]);
        assert_eq!(t.click(KEY_BACKSPACE), [Output::Key { code: KEY_BACKSPACE, held: Vec::new() }]);
    }

    #[test]
    fn a_held_shift_chords_without_being_caps() {
        let mut t = Test::new("us");
        t.tap_mode();
        t.typing.hold_modifier(MOD_SHIFT_L);
        assert!(t.typing.shift_held());
        assert!(!t.typing.caps());
        assert_eq!(t.type_keys(&[KEY_H, KEY_4]), "H$");
        t.typing.release_modifier(MOD_SHIFT_L);
        assert!(!t.typing.shift_active());
        assert_eq!(t.type_keys(&[KEY_H]), "h");
    }

    #[test]
    fn alt_digits_stack_an_altcode() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        // The digits go nowhere — they build the run (Alt+169 → ⌐).
        for code in [KEY_1, 7, KEY_9] {
            assert!(t.click(code).is_empty());
        }
        // A non-digit commits the char, then types as usual.
        assert_eq!(t.click(KEY_H), [text("⌐"), text("h")]);
    }

    #[test]
    fn a_leading_zero_reads_the_ansi_page() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        for code in [11, KEY_1, 7, KEY_9] {
            assert!(t.click(code).is_empty());
        }
        assert_eq!(t.click(KEY_H), [text("©"), text("h")]);
    }

    #[test]
    fn alt_plus_opens_a_hex_run() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        // `+` (a Text key on the pad) switches the run to hex — the
        // committed char is the code point itself (a1 → ¡).
        assert!(t.typing.key(&Key { code: 0, width: 1.0, kind: Kind::Text("+".into()) }, false, Some(&mut t.km)).is_empty());
        assert!(t.click(KEY_A).is_empty());
        assert!(t.click(KEY_1).is_empty());
        assert_eq!(t.click(KEY_H), [text("¡"), text("h")]);
    }

    #[test]
    fn altcodes_off_sends_the_chord() {
        let mut t = Test::new("us");
        t.lock(layout::MOD_ALT_L);
        // Off: Alt + 1 is a plain chord, nothing stacks.
        assert_eq!(t.click(KEY_1), [Output::Key { code: KEY_1, held: vec![layout::MOD_ALT_L] }]);
    }

    #[test]
    fn a_modifier_release_does_not_end_a_run() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        t.arm(MOD_SHIFT_L);
        // Shift+= is `+`: a hex run opens at code 0.
        assert!(t.click(13).is_empty());
        // Releasing Shift cycles itself — the run stays open.
        assert!(t.click(MOD_SHIFT_L).is_empty());
        assert!(!t.typing.shift_active());
        // Hex digits keep stacking without Alt held: f f → 0xFF = ÿ.
        assert!(t.click(33).is_empty());
        assert!(t.click(33).is_empty());
        assert_eq!(t.click(KEY_H), [text("ÿ"), text("h")]);
    }

    #[test]
    fn a_hex_run_commits_at_max_length() {
        let mut t = Test::new("us");
        t.typing.set_altcodes(true);
        t.arm(layout::MOD_ALT_L);
        assert!(t.typing.key(&Key { code: 0, width: 1.0, kind: Kind::Text("+".into()) }, false, Some(&mut t.km)).is_empty());
        // 1 0 0 0 0 — five of six hex digits, still open.
        for code in [KEY_1, 11, 11, 11, 11] {
            assert!(t.click(code).is_empty());
        }
        // The sixth commits on its own: U+100000.
        assert_eq!(t.click(11), [text("\u{100000}")]);
    }
}
