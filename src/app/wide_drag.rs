//! Puts what `wide_drag.rs` works out on the screen. The pieces are
//! subsurfaces of the keyboard: they may reach past its edges, stay above it,
//! let every press through, and appear and move together with its next commit.
//! Each shows a part of the keyboard's last frame, or a single pixel. KWin
//! takes that in once: to move and stretch them uploads nothing.

use super::*;
use crate::wide_drag::{Sideways, Size, Tile, halves_at, key_tiles};
use smithay_client_toolkit::shm::slot::Buffer;
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_subsurface::WlSubsurface};

pub(super) struct WideDrag {
    subcompositor: Option<SubcompositorState>,
    /// The frame the keyboard shows now, and its scale.
    board: Option<Board>,
    /// The size a resize has reached.
    size: Option<Size>,
    picture: Option<Picture>,
    /// What `picture` replaces. It goes once that one shows.
    stale: Option<Picture>,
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

/// A frame of the whole keyboard.
pub(super) struct Board {
    pub buffer: Buffer,
    pub size: (i32, i32),
    pub scale: f32,
    /// The viewport sets the surface's size, whatever the buffer's.
    pub sized: bool,
}

/// The keys, taken off the keyboard to slide or stretch over it.
// The pieces are declared, and so dropped, before the buffers they show.
struct Picture {
    /// What the resized dock has behind its keys.
    backdrop: Option<(Piece, Plain)>,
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

pub(super) struct Piece {
    pub subsurface: WlSubsurface,
    pub surface: wl_surface::WlSurface,
    viewport: WpViewport,
    at: Option<Tile>,
}

impl Piece {
    /// Whoever shows a buffer of a pool this way has to keep it from being
    /// drawn on.
    fn show(&self, buffer: &WlBuffer) {
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
    }

    pub(super) fn put(&mut self, tile: Tile) {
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
        WideDrag { subcompositor, board: None, size: None, picture: None, stale: None, moved: false, settling: None }
    }

    /// Whether the drag has something new to show.
    pub(super) fn moved(&self) -> bool {
        self.moved
    }

    /// Whether the keys are off the keyboard, which then isn't drawn.
    pub(super) fn carrying(&self) -> bool {
        self.picture.is_some() && self.settling.is_none()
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
        (self.picture, self.stale, self.board) = (None, None, None);
        (self.size, self.moved, self.settling) = (None, false, None);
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
            // Even if it can't be shown, the size changes at the end.
            self.wide.size = Some(size);
            self.pick_up();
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
    pub(super) fn wide_drawn(&mut self, board: Board) {
        self.wide.board = Some(board);
        if let Some(settling) = &mut self.wide.settling
            && !std::mem::replace(&mut settling.drawn, true)
        {
            (self.wide.picture, self.wide.stale) = (None, None);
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

    /// A drag is about to begin or go on: show a picture of the keys instead
    /// of the keyboard's own. False if that can't be.
    pub(super) fn pick_up(&mut self) -> bool {
        if !self.wide.carrying() {
            if self.wide.subcompositor.is_none() || self.viewporter.is_none() {
                return false;
            }
            self.put_waves_away();
            if self.dirty {
                // Else the picture could have a key lit that is let go by now.
                self.draw();
                if self.dirty {
                    return false;
                }
            }
            let Some(board) = self.wide.board.take() else { return false };
            match self.picture_of(board) {
                Ok(picture) => self.wide.picture = Some(picture),
                Err(board) => {
                    self.wide.board = Some(board);
                    return false;
                }
            }
        }
        self.wide.moved = true;
        true
    }

    /// The keyboard changed during a drag, for example as a password field
    /// took the focus and the suggestions went.
    pub(super) fn change_picture(&mut self, board: Board) {
        let Ok(mut picture) = self.picture_of(board) else { return };
        if let Some(old) = self.wide.picture.take() {
            // The surface itself is where it was.
            picture.from.lift = old.from.lift;
            self.wide.stale = Some(old);
        }
        self.wide.picture = Some(picture);
        self.wide.moved = true;
    }

    fn picture_of(&self, board: Board) -> Result<Picture, Board> {
        // The first piece is the lowest.
        let backdrop = if self.docked() && self.wide.size.is_some() { self.new_backdrop() } else { None };
        let tiles = self.key_tiles();
        let new = |tile: &Tile| {
            let piece = self.new_piece()?;
            let (x, y, w, h) = tile.source(f64::from(board.scale), board.size);
            piece.viewport.set_source(x, y, w, h);
            piece.show(board.buffer.wl_buffer());
            Some(piece)
        };
        let Some(pieces) = tiles.iter().map(new).collect() else { return Err(board) };
        Ok(Picture { backdrop, pieces, tiles, from: self.split_place(self.output_size()), empty: None, board })
    }

    /// Where the keyboard has keys, at the size and place it has now.
    fn key_tiles(&self) -> Vec<Tile> {
        let size = self.wide_size();
        // Some keys reach past the middle of the unsplit keyboard.
        let half = self.split_active().then(|| size.width as f32 / 2.0 + self.split_overhang(size.width) + layout::KEY_GAP);
        key_tiles(self.key_area(), half, size.height)
    }

    fn new_backdrop(&self) -> Option<(Piece, Plain)> {
        let color = self.plain(1, 1, self.dock_color())?;
        let piece = self.new_piece()?;
        piece.show(color.buffer.wl_buffer());
        Some((piece, color))
    }

    fn dock_color(&self) -> Rgba {
        let bg = self.palette().bg;
        Rgba(bg.0, bg.1, bg.2, 255)
    }

    /// A subsurface of the keyboard, above it and still without a picture.
    pub(super) fn new_piece(&self) -> Option<Piece> {
        let (parent, viewporter) = (self.surface()?, self.viewporter.as_ref()?);
        let (subsurface, surface) = self.wide.subcompositor.as_ref()?.create_subsurface(parent, &self.qh);
        let viewport = viewporter.get_viewport(&surface, &self.qh, ProtocolData);
        // Every press stays the keyboard's, and so do its positions.
        let nothing = self.compositor.wl_compositor().create_region(&self.qh, ProtocolData);
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        Some(Piece { subsurface, surface, viewport, at: None })
    }

    /// Show how far the drag is. Called once a frame at most.
    pub(super) fn show_drag(&mut self) {
        self.wide.moved = false;
        let Some(surface) = self.surface() else { return };
        // Out of `self` while it is worked on.
        let Some(mut picture) = self.wide.picture.take() else { return };
        let tiles = match self.wide.size {
            Some(size) => self.resized_tiles(size),
            None => self.moved_tiles(&picture),
        };
        for (piece, tile) in picture.pieces.iter_mut().zip(tiles) {
            piece.put(tile);
        }
        if let (Some((backdrop, _)), Some(size)) = (&mut picture.backdrop, self.wide.size) {
            let whole = Tile { x: 0, y: 0, w: self.size().0 as i32, h: size.height as i32 };
            backdrop.put(whole.moved(0, self.top_shift(size)));
        }
        if picture.empty.is_none() {
            // The pieces show this frame from now on: nothing may be drawn over
            // it before KWin gives it back. (An error means it's marked already.)
            let _ = picture.board.buffer.activate();
            // The resized dock's background is a piece of its own: this one
            // would still show the old height.
            let solid = self.docked() && picture.backdrop.is_none();
            picture.empty = self.attach_empty_board(&surface, &picture.board, solid);
        }
        self.wide.picture = Some(picture);
        surface.frame(&self.qh, FrameCallbackData(surface.clone()));
        surface.commit();
        self.wide.stale = None;
        self.frame_pending = true;
    }

    fn moved_tiles(&self, picture: &Picture) -> Vec<Tile> {
        match picture.tiles[..] {
            [left, right] => halves_at([left, right], picture.from, self.split_place(self.output_size())).to_vec(),
            _ => self.key_tiles(),
        }
    }

    /// Where the keys will be at the coming `size`.
    fn resized_tiles(&mut self, size: Size) -> Vec<Tile> {
        let shift = self.top_shift(size);
        // Ask the layout, as if it had that size.
        let (now, saved_height) = (self.wide_size(), self.config.height);
        self.set_wide_size(size);
        let tiles = self.key_tiles();
        self.set_wide_size(now);
        // More than there is room for, maybe.
        self.config.height = saved_height;
        tiles.into_iter().map(|tile| tile.moved(0, shift)).collect()
    }

    /// How far down the top edge goes with `size`: the bottom one stays.
    fn top_shift(&self, size: Size) -> i32 {
        self.wide_size().height as i32 - size.height as i32
    }

    /// The keyboard without its keys: the dock's background if `solid`, or
    /// nothing. As large as before, so nothing around it moves.
    fn attach_empty_board(&self, surface: &wl_surface::WlSurface, board: &Board, solid: bool) -> Option<Plain> {
        let color = if solid { self.dock_color() } else { Rgba(0, 0, 0, 0) };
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

    /// The drag ended, or was cancelled. A size that wasn't applied by now is
    /// forgotten; moves stay where they got to.
    pub(super) fn end_wide_drag(&mut self) {
        (self.wide.size, self.wide.moved) = (None, false);
        self.bring_waves_back();
        if self.wide.settling() {
            return;
        }
        let up = match &self.wide.picture {
            Some(picture) if self.floating_split() => f64::from(self.split_place(self.output_size()).lift - picture.from.lift),
            Some(_) => 0.0,
            None => return,
        };
        // Only now does the surface follow the halves.
        self.settle(up);
    }
}
