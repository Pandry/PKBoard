//! Whether the keyboard may open now, and what a tap on its tray icon does.
//!
//! Someone who asks for the keyboard always gets it: `--show`, the tray menu,
//! Plasma's Input Method button. Everything else is the keyboard opening by
//! itself, and all of that is decided here. The lock and login screens don't
//! ask: nobody could log in without a keyboard there.
//! It has no Wayland or D-Bus code, so it can be tested directly.
//!
//! The keyboard is either kept (`Config::kept`): opened on purpose or pinned,
//! it stays until somebody closes it. Or a text field opened it, and it closes
//! with that.

use crate::config::Config;

/// What the decision depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    /// The switch on the tray icon.
    switched_on: bool,
    /// KWin runs the keyboard, so it hears of text fields. Otherwise it never
    /// opens by itself, and the switch means nothing.
    hears_fields: bool,
    auto_show: bool,
    /// "Only in tablet mode" is off, or this is tablet mode.
    tablet_fits: bool,
}

/// What a tap on the tray icon does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tap {
    Switch,
    ShowOrHide,
}

/// Whether the docked keyboard is the input method's panel. KWin shows one
/// only while a text field has focus, so a dock that is kept is a layer surface
/// instead: also in a field, so that nothing jumps with the focus. The login
/// screen always has a field.
pub fn dock_is_panel(kept: bool, login_screen: bool) -> bool {
    !kept || login_screen
}

impl Opening {
    pub fn new(config: &Config, hears_fields: bool, tablet_mode: bool) -> Self {
        Opening {
            switched_on: config.switched_on,
            hears_fields,
            auto_show: config.auto_show,
            // Taken literally: on a machine that can never be in tablet mode,
            // choosing it means never opening for a field.
            tablet_fits: !config.auto_show_tablet_only || tablet_mode,
        }
    }

    /// Whether there is anything to switch.
    pub fn has_switch(self) -> bool {
        self.hears_fields
    }

    pub fn is_off(self) -> bool {
        self.hears_fields && !self.switched_on
    }

    /// A text field has focus. `requested`: KWin would show a keyboard for it
    /// (a finger or a pen touched it), which counts even without auto-show.
    pub fn for_field(self, requested: bool) -> bool {
        !self.is_off() && self.tablet_fits && (requested || self.auto_show)
    }

    /// KWin activated the keyboard and says that the program in front takes no
    /// text. That is mostly somebody's request, but not always (`on_purpose`).
    pub fn without_text_client(self, on_purpose: bool) -> bool {
        on_purpose || !self.is_off()
    }

    /// The program starts, and the keyboard was showing when it last ran, on
    /// purpose. The docked one takes a part of the screen from every window:
    /// nobody should find that at login because they once left it open.
    pub fn at_start(self, was_showing: bool, docked: bool) -> bool {
        was_showing && !docked && !self.is_off()
    }

    /// Whether there is a pin that keeps the keyboard open. Not where it never
    /// closes by itself, nor on the login screen.
    pub fn has_pin(self, login_screen: bool) -> bool {
        self.hears_fields && !login_screen
    }

    /// The About box had put the keyboard away, and closed. Whether it comes
    /// back, and then whether kept. `field`: one waits for it.
    pub fn after_about(self, before: Opening, was_kept: bool, field: bool) -> Option<bool> {
        let switched_off_meanwhile = self.is_off() && !before.is_off();
        (!switched_off_meanwhile && (was_kept || field)).then_some(was_kept)
    }

    /// A tap switches where the keyboard opens for text fields. Where it
    /// doesn't, nobody would notice that, and a tap shows or hides it. In
    /// between is "only in tablet mode" on a laptop with its keyboard out:
    /// what was switched off as a tablet can be switched on again there.
    pub fn tap(self) -> Tap {
        if self.hears_fields && self.auto_show && (self.tablet_fits || self.is_off()) { Tap::Switch } else { Tap::ShowOrHide }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Opening = Opening { switched_on: true, hears_fields: true, auto_show: true, tablet_fits: true };
    const OFF: Opening = Opening { switched_on: false, ..ON };

    #[test]
    fn switched_on_the_settings_decide() {
        assert!(ON.for_field(false) && ON.for_field(true));
        let no_auto_show = Opening { auto_show: false, ..ON };
        assert!(!no_auto_show.for_field(false) && no_auto_show.for_field(true));
        let laptop = Opening { tablet_fits: false, ..ON };
        assert!(!laptop.for_field(false) && !laptop.for_field(true));
        assert!(ON.at_start(true, false) && !ON.at_start(false, false) && !ON.at_start(true, true));
        assert!(ON.without_text_client(false));
    }

    #[test]
    fn switched_off_it_opens_only_on_purpose() {
        for auto_show in [false, true] {
            let off = Opening { auto_show, ..OFF };
            assert!(!off.for_field(false) && !off.for_field(true));
            assert!(!off.at_start(true, false) && !off.without_text_client(false));
            assert!(off.without_text_client(true));
        }
    }

    #[test]
    fn a_kept_dock_needs_no_text_field() {
        assert!(!dock_is_panel(true, false) && dock_is_panel(false, false));
        assert!(dock_is_panel(true, true) && dock_is_panel(false, true));
        assert!(ON.has_pin(false) && OFF.has_pin(false) && !ON.has_pin(true));
        assert!(!Opening { hears_fields: false, ..ON }.has_pin(false));
    }

    #[test]
    fn after_the_about_box_it_is_as_before() {
        assert_eq!(ON.after_about(ON, true, false), Some(true));
        assert_eq!(ON.after_about(ON, false, true), Some(false));
        assert_eq!(ON.after_about(ON, false, false), None);
        assert_eq!((OFF.after_about(ON, true, true), OFF.after_about(OFF, true, false)), (None, Some(true)));
    }

    #[test]
    fn a_tap_switches_only_where_that_is_noticed() {
        assert_eq!((ON.tap(), OFF.tap()), (Tap::Switch, Tap::Switch));
        for opening in [ON, OFF] {
            assert_eq!(Opening { auto_show: false, ..opening }.tap(), Tap::ShowOrHide);
            assert_eq!(Opening { hears_fields: false, ..opening }.tap(), Tap::ShowOrHide);
        }
        assert_eq!(Opening { tablet_fits: false, ..ON }.tap(), Tap::ShowOrHide);
        assert_eq!(Opening { tablet_fits: false, ..OFF }.tap(), Tap::Switch);
    }

    /// Switched off once, and now started without KWin: no switch, no effect.
    #[test]
    fn without_kwin_the_switch_means_nothing() {
        let alone = Opening { hears_fields: false, ..OFF };
        assert!(!alone.has_switch() && !alone.is_off() && alone.at_start(true, false));
    }

    #[test]
    fn tablet_mode_counts_only_if_the_setting_asks_for_it() {
        let config = |only| Config { auto_show_tablet_only: only, ..Config::default() };
        for (only, tablet, opens) in [(false, false, true), (false, true, true), (true, false, false), (true, true, true)] {
            assert_eq!(Opening::new(&config(only), true, tablet).for_field(false), opens, "{only} {tablet}");
        }
    }
}
