//! Pens, through Wayland's tablet protocol: KWin gives a program that doesn't
//! ask for it nothing at all when a pen is used, not even mouse events.
//! `pen.rs` decides what the events mean; this asks for them, and passes the
//! result to the same handlers that the mouse and fingers use.

use super::*;
use crate::pen::{self, Action, Pens};
use smithay_client_toolkit::globals::GlobalData;
use wayland_client::{Proxy, WEnum, backend::ObjectId, globals::GlobalList};
use wayland_protocols::wp::tablet::zv2::client::{
    zwp_tablet_manager_v2::ZwpTabletManagerV2,
    zwp_tablet_pad_group_v2::{self, ZwpTabletPadGroupV2},
    zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2,
    zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2,
    zwp_tablet_pad_v2::{self, ZwpTabletPadV2},
    zwp_tablet_seat_v2::{self, ZwpTabletSeatV2},
    zwp_tablet_tool_v2::{self, ZwpTabletToolV2},
    zwp_tablet_v2::{self, ZwpTabletV2},
};

/// The pens' protocol objects, and what the pens are doing.
pub(super) struct PenInput {
    manager: Option<ZwpTabletManagerV2>,
    /// The seat whose pens we hear of.
    seat: Option<(wl_seat::WlSeat, ZwpTabletSeatV2)>,
    pens: Pens<ObjectId>,
    /// A timer runs that notices when they stop reporting.
    watching: bool,
    /// The pen's cursor: a pen near the keyboard, how to give it a shape, and
    /// the serial that takes.
    cursor: Option<(ObjectId, WpCursorShapeDeviceV1, u32)>,
}

impl PenInput {
    pub(super) fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Self {
        // Version 1 has all a keyboard needs. 2 adds dials on tablets.
        let manager = globals.bind(qh, 1..=1, PenData).ok();
        PenInput { manager, seat: None, pens: Pens::new(), watching: false, cursor: None }
    }

    /// Whether the press going on is a pen's, not a finger's or the mouse's.
    pub(super) fn pressing(&self) -> bool {
        self.pens.pressing()
    }

    /// Whether that press is made with the eraser end.
    pub(super) fn erasing(&self) -> bool {
        self.pens.erasing()
    }

    /// Whether a pen is over the keyboard, if only held still.
    pub(super) fn over(&self) -> bool {
        self.pens.over()
    }

    /// The pen's cursor, while one is near.
    pub(super) fn cursor(&self) -> Option<(&WpCursorShapeDeviceV1, u32)> {
        self.cursor.as_ref().filter(|_| self.pens.near()).map(|(_, device, serial)| (device, *serial))
    }

    fn drop_cursor(&mut self) {
        if let Some((_, device, _)) = self.cursor.take() {
            device.destroy();
        }
    }
}

impl App {
    pub(super) fn listen_for_pens(&mut self, seat: wl_seat::WlSeat) {
        if self.pen.seat.is_none()
            && let Some(manager) = &self.pen.manager
        {
            let tablets = manager.get_tablet_seat(&seat, &self.qh, PenData);
            self.pen.seat = Some((seat, tablets));
        }
    }

    pub(super) fn pen_seat_gone(&mut self, seat: &wl_seat::WlSeat) {
        if let Some((_, tablets)) = self.pen.seat.take_if(|(ours, _)| ours == seat) {
            tablets.destroy();
            self.pen_surface_gone();
        }
    }

    /// Whether the pen may press this part of the keyboard, or light it up.
    pub(super) fn pen_may_press(&self, target: Target) -> bool {
        let key = matches!(target, Target::Key(..) | Target::EmojiCell(..) | Target::EmojiCat(_));
        !key || pen::may_press_keys(self.config.pen_typing, self.writing_pane())
    }

    /// Whether to ignore fingers and the mouse: the hand that holds the pen
    /// rests on the screen, and some compositors make mouse events of a pen as
    /// well. A pen that only passes over keys it may not press leaves the
    /// keyboard to them. One that pauses over the words it has written keeps
    /// it: the hand under it must not press ⌫.
    pub(super) fn pen_has_keyboard(&self) -> bool {
        let writing = self.writing_pane();
        let pauses = writing && self.pen.pens.over() && self.writing.ink.by_pen() && !self.writing.ink.is_empty();
        self.pen.pressing() || pauses || (self.pen.pens.near() && pen::may_press_keys(self.config.pen_typing, writing))
    }

    /// A finger or the mouse is pressing something, if only a menu's cell.
    fn press_underway(&self) -> bool {
        self.finger.is_some()
            || self.pressed.is_some()
            || self.drag.is_some()
            || self.clip_down.is_some()
            || self.tutorial_press.is_some()
            || self.mode_menu.as_ref().is_some_and(|menu| menu.selected.is_some())
            || self.language_menu.as_ref().is_some_and(|menu| menu.armed.is_some())
            || self.word_menu.as_ref().is_some_and(|menu| menu.armed.is_some())
    }

    /// End the pen's press without the click a release would make.
    pub(super) fn pen_cancel(&mut self) {
        if self.pen.pens.end_press() {
            self.drop_pen_press();
        }
    }

    /// The surface the pens were over is about to go.
    pub(super) fn pen_surface_gone(&mut self) {
        self.pen_cancel();
        self.pen.pens.surface_gone();
        self.pen.drop_cursor();
    }

    fn drop_pen_press(&mut self) {
        self.undo_long_press();
        self.drop_press();
    }

    /// The pen takes over from whatever a finger or the mouse was doing.
    fn end_other_presses(&mut self) {
        // It was the hand that landed before the pen.
        if self.writing.ink.drawing() {
            self.drop_resting_hand();
        }
        self.touch_cancel();
        if self.press_underway() {
            self.drop_press();
            self.hover = None;
        }
    }

    /// The pen moved without pressing.
    fn pen_hovers(&mut self, at: (f64, f64)) {
        if self.hit(at).is_some_and(|target| !self.pen_may_press(target)) {
            self.pen_lights_nothing();
        } else {
            self.pointer_pos = at;
            self.on_motion();
        }
    }

    fn pen_lights_nothing(&mut self) {
        if self.hover.take().is_some() {
            self.set_cursor(None);
            self.dirty = true;
        }
    }

    /// Notice when the pens near the keyboard stop reporting.
    fn watch_pens(&mut self) {
        if self.pen.watching {
            return;
        }
        let timer = Timer::from_duration(pen::STILL);
        let watch = |_, _: &mut (), app: &mut App| {
            let was_near = app.pen.pens.near();
            if let Some(left) = app.pen.pens.drop_still(Instant::now()) {
                return TimeoutAction::ToDuration(left);
            }
            app.pen.watching = false;
            if was_near {
                dlog("pen: still");
                app.pen_lights_nothing();
            }
            TimeoutAction::Drop
        };
        self.pen.watching = self.loop_handle.insert_source(timer, watch).is_ok();
    }

    /// A pen's frame is complete: do what it adds up to.
    fn pen_frame(&mut self, tool: &ObjectId) {
        self.writing.ink.pen_seen(Instant::now());
        while let Some(action) = self.pen.pens.next(tool) {
            match action {
                Action::Near => {
                    dlog("pen: near");
                    if self.pen_has_keyboard() && !self.pen.pressing() {
                        self.end_other_presses();
                    }
                    self.set_cursor(None);
                    self.watch_pens();
                }
                // A finger or the mouse may be at work under it.
                Action::Hover(at) => {
                    if !self.press_underway() {
                        self.pen_hovers(at);
                    }
                }
                Action::Press { at, right } => {
                    dlog("pen: press");
                    self.end_other_presses();
                    self.above_menu_again();
                    self.pointer_pos = at;
                    self.on_press(if right { BTN_RIGHT } else { BTN_LEFT });
                }
                Action::Drag(at) => {
                    self.pointer_pos = at;
                    self.on_motion();
                }
                Action::Release(at) => {
                    dlog("pen: release");
                    self.pointer_pos = at;
                    self.on_release();
                }
                Action::Cancel => {
                    dlog("pen: cancel");
                    self.drop_pen_press();
                }
                // Unlike the mouse's leaving, this closes no menu: a pen is
                // lifted between two taps.
                Action::Away => {
                    dlog("pen: away");
                    self.pen_lights_nothing();
                    self.wait_for_fingers();
                }
            }
        }
    }

    /// A pen came near one of our surfaces: it needs a cursor of its own.
    fn pen_cursor(&mut self, tool: &ZwpTabletToolV2, serial: u32) {
        self.pen.drop_cursor();
        if let Some(shapes) = &self.cursor_shapes {
            let device = shapes.inner().get_tablet_tool_v2(tool, &self.qh, GlobalData);
            self.pen.cursor = Some((tool.id(), device, serial));
        }
    }

    fn pen_unplugged(&mut self, tool: &ObjectId) {
        self.pen.pens.unplugged(tool);
        self.pen_frame(tool);
        self.pen.pens.forget(tool);
        if self.pen.cursor.as_ref().is_some_and(|(owner, ..)| owner == tool) {
            self.pen.drop_cursor();
        }
    }
}

/// User data for the tablet protocol's objects. Each kind of object an event
/// can announce needs an entry here, or the first tablet with one would end
/// the keyboard.
struct PenData;

impl Dispatch2<ZwpTabletManagerV2, App> for PenData {
    fn event(&self, _: &mut App, _: &ZwpTabletManagerV2, _: <ZwpTabletManagerV2 as Proxy>::Event, _: &Connection, _: &QueueHandle<App>) {}
}

impl Dispatch2<ZwpTabletSeatV2, App> for PenData {
    fn event(&self, _: &mut App, _: &ZwpTabletSeatV2, event: zwp_tablet_seat_v2::Event, _: &Connection, _: &QueueHandle<App>) {
        if let zwp_tablet_seat_v2::Event::ToolAdded { .. } = event {
            dlog("pen: a new one");
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => qh.make_data::<ZwpTabletV2, _>(PenData),
            zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => qh.make_data::<ZwpTabletToolV2, _>(PenData),
            zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => qh.make_data::<ZwpTabletPadV2, _>(PenData),
            _ => panic!("unexpected child object for zwp_tablet_seat_v2 opcode {opcode}"),
        }
    }
}

impl Dispatch2<ZwpTabletV2, App> for PenData {
    fn event(&self, app: &mut App, tablet: &ZwpTabletV2, event: zwp_tablet_v2::Event, _: &Connection, _: &QueueHandle<App>) {
        if let zwp_tablet_v2::Event::Removed = event {
            // KWin says nothing about the pens that were on it.
            for tool in app.pen.pens.on_tablet(&tablet.id()) {
                app.pen.pens.unplugged(&tool);
                app.pen_frame(&tool);
            }
            tablet.destroy();
        }
    }
}

impl Dispatch2<ZwpTabletToolV2, App> for PenData {
    fn event(&self, app: &mut App, tool: &ZwpTabletToolV2, event: zwp_tablet_tool_v2::Event, _: &Connection, _: &QueueHandle<App>) {
        use zwp_tablet_tool_v2::Event;
        let id = tool.id();
        if !matches!(event, Event::ProximityOut | Event::Frame { .. }) {
            app.pen.pens.heard(&id, Instant::now());
        }
        match event {
            Event::ProximityIn { serial, tablet, surface } => {
                let ours = app.surface().is_some_and(|s| s == surface);
                app.pen.pens.enter(&id, tablet.id(), ours);
                if ours {
                    app.pen_cursor(tool, serial);
                }
            }
            Event::ProximityOut => app.pen.pens.leave(&id),
            Event::Motion { x, y } => app.pen.pens.motion(&id, app.wide.settled((x, y))),
            Event::Down { serial } => {
                app.press_serial = serial;
                app.pen.pens.tip(&id, true);
            }
            Event::Up => app.pen.pens.tip(&id, false),
            Event::Type { tool_type: WEnum::Value(zwp_tablet_tool_v2::Type::Eraser) } => app.pen.pens.is_eraser(&id),
            Event::Button { button, state, .. } => {
                let down = matches!(state, WEnum::Value(zwp_tablet_tool_v2::ButtonState::Pressed));
                app.pen.pens.button(&id, button, down);
            }
            Event::Frame { .. } => app.pen_frame(&id),
            Event::Removed => {
                app.pen_unplugged(&id);
                tool.destroy();
            }
            _ => {}
        }
    }
}

// The buttons, rings and strips on the tablet itself do nothing here. Each
// goes as soon as it has announced all it is made of.
impl Dispatch2<ZwpTabletPadV2, App> for PenData {
    fn event(&self, _: &mut App, pad: &ZwpTabletPadV2, event: zwp_tablet_pad_v2::Event, _: &Connection, _: &QueueHandle<App>) {
        if let zwp_tablet_pad_v2::Event::Done = event {
            pad.destroy();
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            zwp_tablet_pad_v2::EVT_GROUP_OPCODE => qh.make_data::<ZwpTabletPadGroupV2, _>(PenData),
            _ => panic!("unexpected child object for zwp_tablet_pad_v2 opcode {opcode}"),
        }
    }
}

impl Dispatch2<ZwpTabletPadGroupV2, App> for PenData {
    fn event(&self, _: &mut App, group: &ZwpTabletPadGroupV2, event: zwp_tablet_pad_group_v2::Event, _: &Connection, _: &QueueHandle<App>) {
        match event {
            zwp_tablet_pad_group_v2::Event::Ring { ring } => ring.destroy(),
            zwp_tablet_pad_group_v2::Event::Strip { strip } => strip.destroy(),
            zwp_tablet_pad_group_v2::Event::Done => group.destroy(),
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            zwp_tablet_pad_group_v2::EVT_RING_OPCODE => qh.make_data::<ZwpTabletPadRingV2, _>(PenData),
            zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => qh.make_data::<ZwpTabletPadStripV2, _>(PenData),
            _ => panic!("unexpected child object for zwp_tablet_pad_group_v2 opcode {opcode}"),
        }
    }
}

impl Dispatch2<ZwpTabletPadRingV2, App> for PenData {
    fn event(&self, _: &mut App, _: &ZwpTabletPadRingV2, _: <ZwpTabletPadRingV2 as Proxy>::Event, _: &Connection, _: &QueueHandle<App>) {}
}

impl Dispatch2<ZwpTabletPadStripV2, App> for PenData {
    fn event(&self, _: &mut App, _: &ZwpTabletPadStripV2, _: <ZwpTabletPadStripV2 as Proxy>::Event, _: &Connection, _: &QueueHandle<App>) {}
}
