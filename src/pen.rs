//! What a pen (a graphics tablet's stylus, or one for the screen) does on the
//! keyboard, worked out from what the compositor reports about it.
//!
//! The compositor describes one moment in several events and ends them with a
//! frame, so nothing happens until the frame, at the position the pen has by
//! then. A pen works like the left mouse button: it hovers while it is near,
//! and the tip presses. Three choices:
//! - A button on the pen's barrel makes a tap a right click, whichever button
//!   it is. On its own it does nothing: it is easily squeezed by accident.
//! - The eraser end is a tip like any other, except to handwriting.
//! - Pressure is ignored. The compositor has already decided what is a touch.
//!
//! Only one pen presses at a time. A press whose pen goes away without lifting
//! is cancelled and types nothing.
//!
//! A pen that reports nothing for a while no longer counts as near, until it
//! reports again: KWin doesn't tell when a pen goes from the keyboard to a
//! title bar, and one may be left lying on the screen.
//! It has no Wayland code, so it can be tested directly.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The buttons on a pen's barrel: Linux's BTN_STYLUS3, BTN_STYLUS and
/// BTN_STYLUS2.
const BARREL: [u32; 3] = [0x149, 0x14b, 0x14c];

/// How long a pen that reports nothing still counts as near. One held in a
/// hand is never this still.
pub const STILL: Duration = Duration::from_millis(1500);

type Point = (f64, f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// A pen came near the keyboard.
    Near,
    Hover(Point),
    Press {
        at: Point,
        right: bool,
    },
    Drag(Point),
    Release(Point),
    /// The press ended without the tip lifting.
    Cancel,
    /// No pen is near the keyboard any more.
    Away,
}

/// Something that waits for its frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Enter,
    Down,
    Up,
    Leave,
}

struct Tool<Id> {
    id: Id,
    tablet: Option<Id>,
    eraser: bool,
    /// The compositor's word: the pen is over the keyboard.
    over: bool,
    /// It is, and has reported lately.
    near: bool,
    heard: Option<Instant>,
    at: Point,
    moved: bool,
    barrel: Vec<u32>,
    steps: VecDeque<Step>,
}

/// Every pen the compositor knows. `Id` tells pens and tablets apart.
pub struct Pens<Id> {
    tools: Vec<Tool<Id>>,
    pressing: Option<Id>,
}

/// Whether the pen may press the keys. The setting is about the normal keys;
/// the writing pane is there for the pen. The strip, the grips and the menus
/// don't ask: they always take the pen.
pub fn may_press_keys(pen_typing: bool, writing: bool) -> bool {
    pen_typing || writing
}

impl<Id: Clone + PartialEq> Pens<Id> {
    pub fn new() -> Self {
        Pens { tools: Vec::new(), pressing: None }
    }

    /// Whether a pen is close enough to the keyboard to hover over it.
    pub fn near(&self) -> bool {
        self.tools.iter().any(|tool| tool.near)
    }

    /// Whether the press going on is a pen's.
    pub fn pressing(&self) -> bool {
        self.pressing.is_some()
    }

    /// Whether that press is an eraser's.
    pub fn erasing(&self) -> bool {
        self.tools.iter().any(|tool| tool.eraser && self.pressing.as_ref() == Some(&tool.id))
    }

    /// Whether a pen is over the keyboard, though it may have been still for
    /// long.
    pub fn over(&self) -> bool {
        self.tools.iter().any(|tool| tool.over)
    }

    /// The compositor said what the pen is: its eraser end is a pen of its own.
    pub fn is_eraser(&mut self, id: &Id) {
        self.tool(id).eraser = true;
    }

    fn tool(&mut self, id: &Id) -> &mut Tool<Id> {
        let index = self.tools.iter().position(|tool| tool.id == *id).unwrap_or_else(|| {
            let (at, steps) = ((0.0, 0.0), VecDeque::new());
            let (over, near, moved) = (false, false, false);
            self.tools.push(Tool {
                id: id.clone(),
                tablet: None,
                eraser: false,
                over,
                near,
                heard: None,
                at,
                moved,
                barrel: Vec::new(),
                steps,
            });
            self.tools.len() - 1
        });
        &mut self.tools[index]
    }

    /// The pen reported something, whatever it was, short of leaving. One that
    /// had been still for long comes near again.
    pub fn heard(&mut self, id: &Id, now: Instant) {
        let tool = self.tool(id);
        tool.heard = Some(now);
        if tool.over && !tool.near && !tool.steps.iter().any(|step| matches!(step, Step::Enter | Step::Leave)) {
            tool.steps.push_front(Step::Enter);
        }
    }

    /// Stop counting pens as near that have been still for long, except one
    /// that presses. Returns when to look again, if there is still one near.
    pub fn drop_still(&mut self, now: Instant) -> Option<Duration> {
        let pressing = self.pressing.clone();
        let mut next = None;
        for tool in self.tools.iter_mut().filter(|tool| tool.near) {
            let still = tool.heard.map_or(STILL, |heard| now.saturating_duration_since(heard));
            let left = if pressing.as_ref() == Some(&tool.id) { STILL } else { STILL.saturating_sub(still) };
            tool.near = !left.is_zero();
            if tool.near {
                next = Some(next.map_or(left, |next: Duration| next.min(left)));
            }
        }
        next
    }

    /// The pen came near a surface; `ours` if that is the keyboard.
    pub fn enter(&mut self, id: &Id, tablet: Id, ours: bool) {
        let tool = self.tool(id);
        tool.tablet = Some(tablet);
        tool.steps.push_back(if ours { Step::Enter } else { Step::Leave });
    }

    pub fn leave(&mut self, id: &Id) {
        self.tool(id).steps.push_back(Step::Leave);
    }

    pub fn motion(&mut self, id: &Id, at: Point) {
        let tool = self.tool(id);
        (tool.at, tool.moved) = (at, true);
    }

    pub fn tip(&mut self, id: &Id, down: bool) {
        self.tool(id).steps.push_back(if down { Step::Down } else { Step::Up });
    }

    /// Kept at once: KWin sends no frame after a button.
    pub fn button(&mut self, id: &Id, button: u32, down: bool) {
        let tool = self.tool(id);
        tool.barrel.retain(|held| *held != button);
        if down && BARREL.contains(&button) {
            tool.barrel.push(button);
        }
    }

    /// The next thing to do now that the pen's frame is complete. Call it
    /// until there is none. One at a time, so that `near` and `pressing` fit
    /// the action being handled.
    pub fn next(&mut self, id: &Id) -> Option<Action> {
        loop {
            let pressing = self.pressing.as_ref() == Some(id);
            let free = self.pressing.is_none();
            let tool = self.tool(id);
            // A last bit of the way still counts before the tip lifts.
            if pressing && tool.moved && matches!(tool.steps.front(), None | Some(Step::Up)) {
                tool.moved = false;
                return Some(Action::Drag(tool.at));
            }
            let Some(step) = tool.steps.pop_front() else {
                let hovers = std::mem::take(&mut tool.moved) && tool.near && free;
                return hovers.then_some(Action::Hover(tool.at));
            };
            match step {
                Step::Enter => {
                    (tool.over, tool.near) = (true, true);
                    return Some(Action::Near);
                }
                Step::Down if tool.near && free => {
                    tool.moved = false;
                    let press = Action::Press { at: tool.at, right: !tool.barrel.is_empty() };
                    self.pressing = Some(id.clone());
                    return Some(press);
                }
                Step::Up if pressing => {
                    let at = tool.at;
                    self.pressing = None;
                    return Some(Action::Release(at));
                }
                Step::Leave if pressing => {
                    tool.steps.push_front(Step::Leave);
                    self.pressing = None;
                    return Some(Action::Cancel);
                }
                Step::Leave => {
                    (tool.over, tool.moved) = (false, false);
                    tool.barrel.clear();
                    if std::mem::take(&mut tool.near) && !self.near() {
                        return Some(Action::Away);
                    }
                }
                Step::Down | Step::Up => {}
            }
        }
    }

    /// The keyboard ended the press itself: the rest of it does nothing.
    /// Returns whether there was one.
    pub fn end_press(&mut self) -> bool {
        self.pressing.take().is_some()
    }

    /// The pen won't report anything more; what `next` says is still to be done.
    pub fn unplugged(&mut self, id: &Id) {
        let tool = self.tool(id);
        tool.steps.clear();
        tool.steps.push_back(Step::Leave);
    }

    pub fn forget(&mut self, id: &Id) {
        self.tools.retain(|tool| tool.id != *id);
    }

    /// The pens last seen on a tablet.
    pub fn on_tablet(&self, tablet: &Id) -> Vec<Id> {
        self.tools.iter().filter(|tool| tool.tablet.as_ref() == Some(tablet)).map(|tool| tool.id.clone()).collect()
    }

    /// The surface under the pens is gone. A new one announces them again.
    pub fn surface_gone(&mut self) {
        self.pressing = None;
        for tool in &mut self.tools {
            (tool.over, tool.near, tool.moved) = (false, false, false);
            tool.barrel.clear();
            tool.steps.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEN: u32 = 1;
    const OTHER: u32 = 2;
    const TABLET: u32 = 9;

    fn frame(pens: &mut Pens<u32>, id: u32) -> Vec<Action> {
        std::iter::from_fn(|| pens.next(&id)).collect()
    }

    /// A pen that hovers at (1, 1).
    fn hovering() -> Pens<u32> {
        let mut pens = Pens::new();
        pens.enter(&PEN, TABLET, true);
        pens.motion(&PEN, (1.0, 1.0));
        assert!(!pens.near(), "nothing happens before the frame");
        assert_eq!(frame(&mut pens, PEN), [Action::Near, Action::Hover((1.0, 1.0))]);
        pens
    }

    fn pressing() -> Pens<u32> {
        let mut pens = hovering();
        pens.tip(&PEN, true);
        assert_eq!(frame(&mut pens, PEN), [Action::Press { at: (1.0, 1.0), right: false }]);
        assert!(pens.pressing());
        pens
    }

    #[test]
    fn a_tap_is_a_press_and_a_release() {
        let mut pens = pressing();
        pens.tip(&PEN, false);
        assert_eq!(frame(&mut pens, PEN), [Action::Release((1.0, 1.0))]);
        assert!(pens.near() && !pens.pressing());
        pens.leave(&PEN);
        assert_eq!(frame(&mut pens, PEN), [Action::Away]);
        assert!(!pens.near());
    }

    #[test]
    fn a_frame_acts_at_its_final_position() {
        let mut pens = hovering();
        // The order within a frame means nothing for the position.
        pens.tip(&PEN, true);
        pens.motion(&PEN, (2.0, 2.0));
        pens.motion(&PEN, (3.0, 3.0));
        assert_eq!(frame(&mut pens, PEN), [Action::Press { at: (3.0, 3.0), right: false }]);
        pens.motion(&PEN, (4.0, 4.0));
        assert_eq!(frame(&mut pens, PEN), [Action::Drag((4.0, 4.0))]);
        pens.motion(&PEN, (5.0, 5.0));
        pens.tip(&PEN, false);
        assert_eq!(frame(&mut pens, PEN), [Action::Drag((5.0, 5.0)), Action::Release((5.0, 5.0))]);
    }

    #[test]
    fn a_whole_tap_fits_in_one_frame() {
        let mut pens = Pens::new();
        pens.enter(&PEN, TABLET, true);
        pens.motion(&PEN, (1.0, 1.0));
        pens.tip(&PEN, true);
        pens.tip(&PEN, false);
        pens.leave(&PEN);
        let at = (1.0, 1.0);
        assert_eq!(frame(&mut pens, PEN), [Action::Near, Action::Press { at, right: false }, Action::Release(at), Action::Away]);
    }

    #[test]
    fn a_barrel_button_makes_a_tap_a_right_click() {
        for button in BARREL {
            let mut pens = hovering();
            pens.button(&PEN, button, true);
            assert_eq!(frame(&mut pens, PEN), [], "a button alone does nothing");
            pens.tip(&PEN, true);
            assert_eq!(frame(&mut pens, PEN), [Action::Press { at: (1.0, 1.0), right: true }]);
            pens.button(&PEN, button, false);
            pens.tip(&PEN, false);
            assert_eq!(frame(&mut pens, PEN), [Action::Release((1.0, 1.0))]);
            pens.tip(&PEN, true);
            assert_eq!(frame(&mut pens, PEN), [Action::Press { at: (1.0, 1.0), right: false }]);
        }
    }

    #[test]
    fn a_press_that_loses_its_pen_is_cancelled() {
        let mut pens = pressing();
        pens.leave(&PEN);
        assert_eq!(frame(&mut pens, PEN), [Action::Cancel, Action::Away]);

        let mut pens = pressing();
        assert_eq!(pens.on_tablet(&TABLET), [PEN]);
        assert_eq!(pens.on_tablet(&PEN), []);
        pens.unplugged(&PEN);
        assert_eq!(frame(&mut pens, PEN), [Action::Cancel, Action::Away]);
        pens.forget(&PEN);
        assert!(!pens.near() && !pens.pressing());
    }

    #[test]
    fn a_press_the_keyboard_ended_stays_ended() {
        let mut pens = pressing();
        assert!(pens.end_press());
        pens.tip(&PEN, false);
        assert_eq!(frame(&mut pens, PEN), []);
        assert!(pens.near());
    }

    #[test]
    fn a_surface_that_goes_takes_the_press_along() {
        let mut pens = pressing();
        pens.surface_gone();
        assert!(!pens.near() && !pens.pressing());
        pens.motion(&PEN, (2.0, 2.0));
        pens.tip(&PEN, false);
        pens.tip(&PEN, true);
        assert_eq!(frame(&mut pens, PEN), []);
    }

    #[test]
    fn a_still_pen_is_not_near_until_it_reports_again() {
        let mut pens = hovering();
        let start = Instant::now();
        pens.heard(&PEN, start);
        assert_eq!(frame(&mut pens, PEN), [], "it was near already");
        assert_eq!(pens.drop_still(start + STILL / 3), Some(STILL - STILL / 3));
        assert!(pens.near());
        assert_eq!(pens.drop_still(start + STILL), None);
        assert!(!pens.near());
        pens.heard(&PEN, start + STILL * 2);
        pens.motion(&PEN, (2.0, 2.0));
        assert_eq!(frame(&mut pens, PEN), [Action::Near, Action::Hover((2.0, 2.0))]);
        assert_eq!(pens.drop_still(start + STILL * 2), Some(STILL));
    }

    #[test]
    fn a_pressing_pen_may_be_still() {
        let mut pens = pressing();
        let start = Instant::now();
        pens.heard(&PEN, start);
        assert_eq!(pens.drop_still(start + STILL * 10), Some(STILL));
        assert!(pens.near() && pens.pressing());
    }

    #[test]
    fn a_still_pen_that_leaves_does_not_come_near_first() {
        let mut pens = hovering();
        let start = Instant::now();
        assert_eq!(pens.drop_still(start + STILL * 10), None);
        // KWin reports the axes once more after the leaving.
        pens.leave(&PEN);
        pens.heard(&PEN, start);
        assert_eq!(frame(&mut pens, PEN), []);
        pens.heard(&PEN, start);
        pens.motion(&PEN, (2.0, 2.0));
        assert_eq!(frame(&mut pens, PEN), []);
        assert!(!pens.near());
    }

    #[test]
    fn another_surface_is_not_the_keyboard() {
        let mut pens = Pens::new();
        pens.enter(&PEN, TABLET, false);
        pens.motion(&PEN, (1.0, 1.0));
        pens.tip(&PEN, true);
        assert_eq!(frame(&mut pens, PEN), []);
        assert!(!pens.near());
    }

    #[test]
    fn one_pen_presses_at_a_time() {
        let mut pens = pressing();
        pens.enter(&OTHER, TABLET, true);
        pens.motion(&OTHER, (7.0, 7.0));
        pens.tip(&OTHER, true);
        assert_eq!(frame(&mut pens, OTHER), [Action::Near]);
        pens.tip(&OTHER, false);
        pens.leave(&OTHER);
        assert_eq!(frame(&mut pens, OTHER), [], "the first one is still there");
        pens.tip(&PEN, false);
        assert_eq!(frame(&mut pens, PEN), [Action::Release((1.0, 1.0))]);
    }

    #[test]
    fn the_setting_is_about_the_normal_keys() {
        assert!(may_press_keys(true, false) && may_press_keys(true, true));
        assert!(!may_press_keys(false, false));
        assert!(may_press_keys(false, true));
    }
}
