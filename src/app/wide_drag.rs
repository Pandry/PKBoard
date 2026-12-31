//! Puts what `wide_drag.rs` works out on the screen. The pieces are
//! subsurfaces of the keyboard: they may reach past its edges, stay above it,
//! let every press through, and appear and move together with its next commit.
//! Each shows a part of a picture KWin already has, or a single pixel
//! stretched: moving them uploads nothing.

use super::*;
use crate::wide_drag::{Ink, Sideways, Size, Tile, halves_at, outline};
use smithay_client_toolkit::shm::slot::Buffer;
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_subsurface::WlSubsurface};

/// How strongly the outline's inside is tinted, of 255.
const TINT: u8 = 70;

pub(super) struct WideDrag {
    subcompositor: Option<SubcompositorState>,
    /// The frame the keyboard shows now, and its scale.
    board: Option<Board>,
    /// The size a resize has reached.
    size: Option<Size>,
    shown: Option<Shown>,
    /// The drag went on since the last frame.
    moved: bool,
    settling: Option<Settling>,
}

/// A drag is over, and the frame that shows its result isn't on the screen
/// yet. The keys already count as being where that frame has them.
struct Settling {
    /// How far the keyboard's top edge goes up with it: positions still count
    /// from the old one.
    up: f64,
    /// The frame is on its way.
    drawn: bool,
}

struct Board {
    buffer: Buffer,
    size: (i32, i32),
    scale: f32,
    /// The viewport sets the surface's size, whatever the buffer's.
    sized: bool,
}

enum Shown {
    Outline(Outline),
    Carried(Carried),
}

// The pieces are declared, and so dropped, before the buffers they show.
struct Outline {
    pieces: Vec<Piece>,
    inside: Plain,
    line: Plain,
}

/// The keys, taken off the keyboard to slide over it.
struct Carried {
    pieces: Vec<Piece>,
    /// Where they were on the keyboard: the dock's keys, or the two halves.
    tiles: Vec<Tile>,
    /// Where the halves were on the screen.
    from: Place,
    /// What the keyboard underneath shows instead. None: still the keys.
    empty: Option<Plain>,
    board: Board,
}

/// A picture of one colour, a single pixel where that can be stretched. In a
/// pool of its own: next to the keyboard's frames it could have that one double.
struct Plain {
    buffer: Buffer,
    _pool: SlotPool,
}

struct Piece {
    subsurface: WlSubsurface,
    surface: wl_surface::WlSurface,
    viewport: WpViewport,
    at: Option<Tile>,
}

impl Piece {
    fn put(&mut self, tile: Tile) {
        if self.at.replace(tile) != Some(tile) {
            self.subsurface.set_position(tile.x, tile.y);
            self.viewport.set_destination(tile.w, tile.h);
            // Waits for the keyboard's own commit.
            self.surface.commit();
        }
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.viewport.destroy();
        self.subsurface.destroy();
        self.surface.destroy();
    }
}

impl WideDrag {
    pub(super) fn new(subcompositor: Option<SubcompositorState>) -> Self {
        WideDrag { subcompositor, board: None, size: None, shown: None, moved: false, settling: None }
    }

    /// Whether the drag has something new to show.
    pub(super) fn moved(&self) -> bool {
        self.moved
    }

    /// Whether the keys are off the keyboard, which then isn't drawn.
    pub(super) fn carrying(&self) -> bool {
        matches!(self.shown, Some(Shown::Carried(_))) && self.settling.is_none()
    }

    /// Whether a drag has to wait for the end of the one before.
    pub(super) fn settling(&self) -> bool {
        self.settling.is_some()
    }

    /// Whether what a drag came to isn't drawn yet.
    pub(super) fn waits_for_frame(&self) -> bool {
        self.settling.as_ref().is_some_and(|settling| !settling.drawn)
    }

    /// A position as it is once the last drag's result is on the screen.
    pub(super) fn settled(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x, y + self.settling.as_ref().map_or(0.0, |settling| settling.up))
    }

    /// The surface goes, or went: so does all that was on it.
    pub(super) fn surface_gone(&mut self) {
        (self.shown, self.board, self.size, self.moved) = (None, None, None, false);
        self.settling = None;
    }
}

/// The compositor has the frame that ended a drag.
struct Settled;

impl Dispatch2<wl_callback::WlCallback, App> for Settled {
    fn event(&self, app: &mut App, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &Connection, _: &QueueHandle<App>) {
        if app.wide.settling.take_if(|settling| settling.drawn).is_some() {
            app.resume_drag();
        }
    }
}

impl App {
    /// A resize of the dock or the floating split went on to `(right, down)`
    /// from where it began. Applied by `apply_wide_resize`.
    pub(super) fn wide_resize(&mut self, start: Size, by: (f64, f64)) {
        if self.wide.settling() {
            return;
        }
        let (ow, oh) = self.output_size().unwrap_or((MAX_SIDE as i32, MAX_SIDE as i32));
        let (sideways, margin, high) = if self.floating_split() {
            (Sideways::Inwards, layout::KEY_GAP, (oh - self.split_place(self.output_size()).lift) as f32)
        } else if self.split_active() {
            (Sideways::Inwards, layout::KEY_GAP, max_dock_height(oh) as f32)
        } else if self.config.dock_layout == "full" {
            (Sideways::Nothing, 0.0, max_dock_height(oh) as f32)
        } else {
            (Sideways::BothSides, 2.0 * layout::PAD, max_dock_height(oh) as f32)
        };
        let max = Size { width: (ow as f32 - margin) as u32, height: high as u32 };
        let size = start.dragged(by, sideways, Size { width: MIN_W, height: MIN_H }, max);
        if self.wide.size.unwrap_or(start) != size {
            self.wide.size = Some(size);
            self.wide.moved = true;
        }
    }

    pub(super) fn wide_size(&self) -> Size {
        if self.docked() {
            Size { width: self.config.dock_width, height: self.dock_height() }
        } else {
            Size { width: self.config.width, height: self.config.height }
        }
    }

    fn set_wide_size(&mut self, size: Size) {
        if self.docked() {
            self.config.dock_width = size.width
        } else {
            self.config.width = size.width
        }
        self.config.height = size.height;
    }

    /// The finger or button that dragged the grip lifted.
    pub(super) fn apply_wide_resize(&mut self) {
        let Some(size) = self.wide.size.take() else { return };
        if self.floating_split() {
            // A lift saved on a taller screen would come out of hiding as the
            // height shrinks.
            self.config.split_lift = self.split_place(self.output_size()).lift;
        }
        let up = f64::from(size.height) - f64::from(self.wide_size().height);
        self.set_wide_size(size);
        self.config_dirty = true;
        self.settle(up);
    }

    /// The surface takes the size and place that a drag came to, together with
    /// its next frame. What the drag showed goes with that too.
    fn settle(&mut self, up: f64) {
        self.wide.settling = Some(Settling { up, drawn: false });
        self.arrange_layer(self.output_size());
        // See `record_position`.
        self.mouse_pos.1 += up;
        self.hover = None;
        self.layout_hits();
        self.dirty = true;
    }

    /// The keyboard was drawn, and committed.
    pub(super) fn wide_drawn(&mut self, buffer: Buffer, size: (i32, i32), scale: f32, sized: bool) {
        self.wide.board = Some(Board { buffer, size, scale, sized });
        if let Some(settling) = &mut self.wide.settling
            && !std::mem::replace(&mut settling.drawn, true)
        {
            self.wide.shown = None;
            self.conn.display().sync(&self.qh, Settled);
        }
    }

    /// Catch up with a drag that began while the last one settled.
    fn resume_drag(&mut self) {
        match self.drag {
            Some(Drag::WideResize { .. } | Drag::DockMove { .. } | Drag::SplitMoveAbsolute { .. }) => self.on_motion(),
            Some(Drag::SplitMove { offset, start }) => {
                self.move_split(start, offset);
            }
            _ => {}
        }
    }

    /// A move of the dock's keys or the split's halves is about to begin or go
    /// on: slide a picture of them. False if it can't, so that the keyboard
    /// has to be drawn at every step.
    pub(super) fn carry(&mut self) -> bool {
        if !self.wide.carrying() {
            let height = self.size().1 as i32;
            let tiles: Vec<Tile> = match self.split_panels() {
                Some(panels) => panels.iter().map(|&(start, end)| Tile::column(start, end, height)).collect(),
                None => {
                    let (x, w) = self.key_area();
                    vec![Tile::column(x, x + w, height)]
                }
            };
            let from = self.split_place(self.output_size());
            let Some(board) = self.wide.board.take() else { return false };
            let new = |tile: &Tile| self.new_piece(board.buffer.wl_buffer(), Some(tile.source(f64::from(board.scale), board.size)));
            let Some(pieces) = tiles.iter().map(new).collect() else {
                self.wide.board = Some(board);
                return false;
            };
            self.wide.shown = Some(Shown::Carried(Carried { pieces, tiles, from, empty: None, board }));
        }
        self.wide.moved = true;
        true
    }

    fn new_piece(&self, buffer: &WlBuffer, source: Option<(f64, f64, f64, f64)>) -> Option<Piece> {
        let (parent, viewporter) = (self.surface()?, self.viewporter.as_ref()?);
        let (subsurface, surface) = self.wide.subcompositor.as_ref()?.create_subsurface(parent, &self.qh);
        let viewport = viewporter.get_viewport(&surface, &self.qh, ProtocolData);
        if let Some((x, y, w, h)) = source {
            viewport.set_source(x, y, w, h);
        }
        // The press that drags stays the keyboard's, and so do its positions.
        let nothing = self.compositor.wl_compositor().create_region(&self.qh, ProtocolData);
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        surface.attach(Some(buffer), 0, 0);
        surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        Some(Piece { subsurface, surface, viewport, at: None })
    }

    /// Show how far the drag is. Called once a frame at most.
    pub(super) fn show_drag(&mut self) {
        self.wide.moved = false;
        let Some(surface) = self.surface() else { return };
        // Out of `self` while it is worked on.
        let shown = match (self.wide.shown.take(), self.wide.size) {
            (Some(Shown::Carried(mut carried)), _) => {
                self.slide(&mut carried, &surface);
                Shown::Carried(carried)
            }
            (Some(Shown::Outline(outline)), Some(size)) => self.show_outline(outline, size),
            (_, Some(size)) => match self.new_outline() {
                Some(outline) => self.show_outline(outline, size),
                // It can't be shown: the size still changes at the end.
                None => return,
            },
            (other, None) => {
                self.wide.shown = other;
                return;
            }
        };
        self.wide.shown = Some(shown);
        surface.frame(&self.qh, FrameCallbackData(surface.clone()));
        surface.commit();
        self.frame_pending = true;
    }

    fn slide(&mut self, carried: &mut Carried, surface: &wl_surface::WlSurface) {
        let tiles = match carried.tiles[..] {
            [left, right] => halves_at([left, right], carried.from, self.split_place(self.output_size())).to_vec(),
            _ => {
                let x = self.key_area().0.floor() as i32;
                carried.tiles.iter().map(|tile| Tile { x, ..*tile }).collect()
            }
        };
        for (piece, tile) in carried.pieces.iter_mut().zip(tiles) {
            piece.put(tile);
        }
        if carried.empty.is_none() {
            carried.empty = self.attach_empty_board(surface, &carried.board);
        }
    }

    /// The keyboard without its keys: the dock's background, or nothing. As
    /// large as before, so nothing around it moves.
    fn attach_empty_board(&self, surface: &wl_surface::WlSurface, board: &Board) -> Option<Plain> {
        let bg = self.palette().bg;
        let color = if self.docked() { Rgba(bg.0, bg.1, bg.2, 255) } else { Rgba(0, 0, 0, 0) };
        // As the last frame was, not as the scale is now: that may be news.
        let (w, h) = if board.sized { (1, 1) } else { board.size };
        let empty = self.plain(w, h, color)?;
        empty.buffer.attach_to(surface).ok()?;
        surface.damage_buffer(0, 0, w, h);
        Some(empty)
    }

    /// A picture of one colour.
    fn plain(&self, w: i32, h: i32, Rgba(r, g, b, alpha): Rgba) -> Option<Plain> {
        let mut pool = SlotPool::new((w * h * 4) as usize, &self.shm).ok()?;
        let (buffer, canvas) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888).ok()?;
        let part = |c: u8| (u16::from(c) * u16::from(alpha) / 255) as u8;
        canvas.as_chunks_mut::<4>().0.fill([part(b), part(g), part(r), alpha]);
        Some(Plain { buffer, _pool: pool })
    }

    fn new_outline(&self) -> Option<Outline> {
        let Rgba(r, g, b, _) = self.palette().accent;
        let pixel = |alpha: u8| self.plain(1, 1, Rgba(r, g, b, alpha));
        Some(Outline { inside: pixel(TINT)?, line: pixel(255)?, pieces: Vec::new() })
    }

    fn show_outline(&mut self, mut shown: Outline, size: Size) -> Shown {
        // Ask the layout where the keys would be at that size.
        let now = self.wide_size();
        let saved = self.config.height;
        self.set_wide_size(size);
        let area = self.key_area();
        self.set_wide_size(now);
        // More than there is room for, maybe.
        self.config.height = saved;
        // Some keys reach past the middle of the unsplit keyboard.
        let half = self.split_active().then(|| size.width as f32 / 2.0 + self.split_overhang(size.width) + layout::KEY_GAP);
        for (i, (tile, ink)) in outline(size, area, half, now.height).into_iter().enumerate() {
            if shown.pieces.len() == i {
                let pixel = if ink == Ink::Line { &shown.line } else { &shown.inside };
                let Some(piece) = self.new_piece(pixel.buffer.wl_buffer(), None) else { break };
                shown.pieces.push(piece);
            }
            shown.pieces[i].put(tile);
        }
        Shown::Outline(shown)
    }

    /// The drag ended, or was cancelled. A size that wasn't applied by now is
    /// forgotten; moves stay where they got to.
    pub(super) fn end_wide_drag(&mut self) {
        (self.wide.size, self.wide.moved) = (None, false);
        if self.wide.settling() {
            return;
        }
        let up = match &self.wide.shown {
            Some(Shown::Carried(carried)) if self.floating_split() => {
                f64::from(self.split_place(self.output_size()).lift - carried.from.lift)
            }
            Some(_) => 0.0,
            None => return,
        };
        // Only now does the surface follow the halves.
        self.settle(up);
    }
}
