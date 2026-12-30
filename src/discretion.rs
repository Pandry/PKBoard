//! What the keyboard may show of a press while a password is typed.
//!
//! With `hide_password_keys` on, nothing drawn may depend on which character
//! key was pressed: someone who sees the screen, or a recording of it, learns
//! only that one was. Keys that type no character (Shift, Backspace, Enter)
//! look the same as ever, and so do the keycaps, which say whether Shift is on.
//! Two exceptions. A long press opens the key's choices, if it has any, right
//! above it: that is the user asking to see them, and a tap never does. And
//! after Alt, a digit starts an altcode, and Alt stays lit until the code ends.
//! That tells digits from other keys, but not which digit.
//! The questions here take `types`: whether the key types a character.
//! It has no Wayland code, so it can be tested directly.

#[derive(Clone, Copy, Debug)]
pub struct Discretion {
    /// A password is being typed now.
    hiding: bool,
    /// The press going on began while one was. Focus can move on before the
    /// finger lifts, and must not light up the key then.
    press_began_hidden: bool,
}

impl Discretion {
    /// `password`: a password field has focus, or the screen is one that asks
    /// for a password (the lock and login screens).
    pub fn new(option: bool, password: bool, press_began_hidden: bool) -> Self {
        Discretion { hiding: option && password, press_began_hidden }
    }

    /// Nothing may change on screen because of what was typed: no suggestions,
    /// no altcode preview, no leaving the symbols on Space.
    pub fn hides_typing(self) -> bool {
        self.hiding
    }

    /// Whether the pressed key may look pressed and float its preview.
    pub fn shows_press(self, types: bool) -> bool {
        !types || !(self.hiding || self.press_began_hidden)
    }

    /// Whether the key under the mouse may light up. A recording may leave the
    /// pointer out, so hovering gives a key away as much as pressing it.
    pub fn shows_hover(self, types: bool) -> bool {
        !types || !self.hiding
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_only_with_the_option_on_and_a_password() {
        for (option, password) in [(false, false), (false, true), (true, false), (true, true)] {
            let discretion = Discretion::new(option, password, false);
            let hides = option && password;
            assert_eq!(discretion.hides_typing(), hides);
            assert_eq!(discretion.shows_press(true), !hides);
            assert_eq!(discretion.shows_hover(true), !hides);
        }
    }

    #[test]
    fn keys_that_type_nothing_keep_their_feedback() {
        let discretion = Discretion::new(true, true, true);
        assert!(discretion.shows_press(false) && discretion.shows_hover(false));
    }

    #[test]
    fn a_press_that_began_hidden_stays_hidden() {
        let discretion = Discretion::new(true, false, true);
        assert!(!discretion.shows_press(true));
        assert!(!discretion.hides_typing() && discretion.shows_hover(true));
    }
}
