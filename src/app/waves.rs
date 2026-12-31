//! Puts the waves on the screen while the microphone listens. They are on
//! small subsurfaces below the keyboard, which leaves its panel out there, so
//! that a new frame of them is all that has to be drawn and taken in: the
//! keyboard's own stays as it is.

use super::wide_drag::Piece;
use super::*;
use crate::theme::{OverWaves, Ring};
use crate::waves::{self, Motion};
use crate::wide_drag::Tile;

/// One pixel of the picture is so many of the keyboard's units wide and high.
const COARSE: i32 = 3;
/// Between two frames: when they flow, and when only their height changes.
const FLOWING: Duration = Duration::from_millis(33);
const STILL: Duration = Duration::from_millis(125);
/// The same while there is nothing but a line to see.
const RESTING: Duration = Duration::from_millis(500);
/// How far the panel goes on around the waves: its round corners stay whole.
const RIM: i32 = 4;

#[derive(Default)]
pub(super) struct Waves {
    motion: Option<Motion>,
    shown: Option<Shown>,
    /// What `shown` replaces, or replaced. It goes once the keyboard's frame
    /// without it is out.
    stale: Option<Shown>,
    /// The keyboard's keys are being dragged as a picture, without the waves.
    away: bool,
    /// The timer for the next frame.
    next: Option<RegistrationToken>,
}

struct Shown {
    // Dropped before the pool that has their pictures.
    parts: Vec<Part>,
    pool: SlotPool,
    /// The panel's colour and the waves' own in the last frame.
    look: Option<(Rgba, Ring)>,
    /// When that was drawn.
    at: Instant,
    /// The compositor hasn't shown that one yet.
    waiting: bool,
}

struct Part {
    piece: Piece,
    tile: Tile,
}

impl Shown {
    /// Time went by up to now: with the sound that was there, not with what
    /// comes next.
    fn catch_up(&mut self, motion: &mut Motion) {
        motion.step(self.at.elapsed().as_secs_f32());
        self.at = Instant::now();
    }
}

impl Waves {
    fn is_resting(&self) -> bool {
        self.motion.as_ref().is_some_and(Motion::is_resting)
    }

    /// How long until the next frame.
    fn pace(&self) -> Duration {
        match &self.motion {
            Some(motion) if motion.is_resting() => RESTING,
            Some(motion) if motion.is_still() => STILL,
            _ => FLOWING,
        }
    }

    /// The surface goes, or went: so does all that was on it.
    pub(super) fn surface_gone(&mut self) {
        (self.shown, self.stale) = (None, None);
    }
}

/// A frame of the waves is on the screen.
struct WavesShown;

impl Dispatch2<wl_callback::WlCallback, App> for WavesShown {
    fn event(&self, app: &mut App, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &Connection, _: &QueueHandle<App>) {
        if let Some(shown) = &mut app.waves.shown {
            shown.waiting = false;
        }
    }
}

impl App {
    /// Before the keyboard is drawn: have the waves where it will leave room
    /// for them, or have them go with this frame.
    pub(super) fn place_waves(&mut self) {
        if !self.listening() || !self.voice_allowed() {
            self.waves.motion = None;
        }
        let wanted = self.listening() && self.voice_allowed() && !self.waves.away;
        let tiles = if wanted { self.wave_tiles() } else { Vec::new() };
        let shown = self.waves.shown.iter().flat_map(|shown| &shown.parts).map(|part| part.tile);
        let same_look = self.waves.shown.as_ref().is_none_or(|shown| shown.look == Some(self.waves_look()));
        if same_look && tiles.iter().copied().eq(shown) {
            return;
        }
        if tiles.is_empty() {
            self.waves.stale = self.waves.shown.take();
            return;
        }
        self.waves.motion.get_or_insert_with(|| Motion::new(!kde::animates()));
        match &mut self.waves.shown {
            // The same ones at another size, as while the keyboard is resized,
            // or in other colours.
            Some(shown) if shown.parts.len() == tiles.len() => {
                for (part, tile) in shown.parts.iter_mut().zip(tiles) {
                    // Along with the keyboard's frame.
                    part.piece.subsurface.set_sync();
                    part.piece.put(tile);
                    part.tile = tile;
                }
            }
            _ => {
                self.waves.stale = self.waves.shown.take();
                self.waves.shown = self.new_waves(&tiles);
            }
        }
        if !self.draw_waves() {
            // The keyboard only leaves room for waves that are there.
            self.waves.stale = self.waves.shown.take();
        }
        self.keep_waving();
    }

    fn keep_waving(&mut self) {
        if self.waves.next.is_none() && self.waves.shown.is_some() {
            let next = |_, _: &mut (), app: &mut App| app.next_wave();
            self.waves.next = self.loop_handle.insert_source(Timer::from_duration(self.waves.pace()), next).ok();
        }
    }

    /// So much is heard now, from low pitches to high ones, 0 to 100 each.
    pub(super) fn show_bands(&mut self, bands: &[u8]) {
        let rested = self.waves.is_resting();
        let Waves { motion: Some(motion), shown, .. } = &mut self.waves else { return };
        if rested && let Some(shown) = shown {
            shown.catch_up(motion);
        }
        motion.hear(bands);
        if rested && !self.waves.is_resting() {
            // The next frame would be a while away.
            if let Some(next) = self.waves.next.take() {
                self.loop_handle.remove(next);
            }
            self.keep_waving();
        }
    }

    /// The keyboard's frame is out, and what `place_waves` did with it.
    pub(super) fn waves_placed(&mut self) {
        self.waves.stale = None;
        let Some(shown) = &mut self.waves.shown else { return };
        // From now on they needn't wait for the keyboard's next frame.
        shown.parts.iter().for_each(|part| part.piece.subsurface.set_desync());
    }

    /// The panel's whole rectangles, as `paint` fills them.
    fn wave_tiles(&self) -> Vec<Tile> {
        let (width, height) = self.size();
        let whole = |start: f32, end: f32, rim: i32| {
            let (x, end) = (start.ceil() as i32 + rim, end.floor() as i32 - rim);
            Tile { x, y: rim, w: end - x, h: height as i32 - 2 * rim }
        };
        let tiles = if self.docked() {
            vec![whole(0.0, width as f32, 0)]
        } else if let Some(panels) = self.split_panels() {
            panels.map(|(start, end)| whole(start, end, RIM)).to_vec()
        } else {
            let (start, width) = self.key_area();
            vec![whole(start, start + width, RIM)]
        };
        if tiles.iter().all(|tile| tile.w > 0 && tile.h > 0) { tiles } else { Vec::new() }
    }

    fn new_waves(&self, tiles: &[Tile]) -> Option<Shown> {
        let keyboard = self.surface()?;
        let part = |tile: &Tile| {
            let mut piece = self.new_piece()?;
            piece.subsurface.place_below(&keyboard);
            piece.put(*tile);
            Some(Part { piece, tile: *tile })
        };
        let parts = tiles.iter().map(part).collect::<Option<Vec<_>>>()?;
        let pool = SlotPool::new(4096, &self.shm).ok()?;
        Some(Shown { parts, pool, look: None, at: Instant::now(), waiting: false })
    }

    /// Time for another frame. Nothing is drawn while nobody sees it.
    fn next_wave(&mut self) -> TimeoutAction {
        match &self.waves.shown {
            Some(shown) if self.listening() => {
                if !shown.waiting {
                    self.draw_waves();
                }
                TimeoutAction::ToDuration(self.waves.pace())
            }
            _ => {
                self.waves.next = None;
                TimeoutAction::Drop
            }
        }
    }

    fn waves_look(&self) -> (Rgba, Ring) {
        (self.panel_fill(), self.palette().waves)
    }

    /// Whether the waves show through `target`. Only the loudest get as far as
    /// the strip and the bottom row: those stay as they always are.
    pub(super) fn lets_waves_through(&self, target: Target) -> bool {
        matches!(target, Target::Key(row, _) if row + 1 < self.rows.rows.len())
    }

    /// Draw the waves as they are by now. Whether that worked.
    fn draw_waves(&mut self) -> bool {
        let (panel, colours) = self.waves_look();
        let Waves { motion: Some(motion), shown: Some(shown), .. } = &mut self.waves else { return false };
        shown.catch_up(motion);
        shown.look = Some((panel, colours));
        // On a split keyboard the pitches go on from one half to the other.
        let width = 1.0 / shown.parts.len().max(1) as f32;
        for (i, part) in shown.parts.iter().enumerate() {
            let (w, h) = ((part.tile.w / COARSE).max(1), (part.tile.h / COARSE).max(1));
            let Ok((buffer, canvas)) = shown.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return false };
            waves::paint(canvas, w as usize, panel, colours.colours(), motion, (i as f32 * width, width));
            let surface = &part.piece.surface;
            if buffer.attach_to(surface).is_err() {
                return false;
            }
            surface.damage_buffer(0, 0, w, h);
            if i == 0 {
                surface.frame(&self.qh, WavesShown);
                shown.waiting = true;
            }
            surface.commit();
        }
        true
    }

    /// Take the panel's colour away where the waves have it, and give the
    /// colours for the keys over them, if there are any.
    pub(super) fn open_to_waves(&self, pixmap: &mut PixmapMut, f: f32) -> Option<OverWaves> {
        let shown = self.waves.shown.as_ref()?;
        for Part { tile, .. } in &shown.parts {
            // Whole pixels inside the waves, or a gap could show at an edge.
            let inside = |start: i32, length: i32| {
                let from = (start as f32 * f).ceil();
                (from, ((start + length) as f32 * f).floor() - from)
            };
            let ((x, w), (y, h)) = (inside(tile.x, tile.w), inside(tile.y, tile.h));
            self.renderer.clear_rect(pixmap, x, y, w, h);
        }
        Some(self.palette().over_waves(self.panel_fill()))
    }

    /// The keys are about to be dragged as a picture: that has to be whole.
    pub(super) fn put_waves_away(&mut self) {
        self.waves.away = true;
        self.dirty |= self.waves.shown.is_some();
    }

    pub(super) fn bring_waves_back(&mut self) {
        if std::mem::take(&mut self.waves.away) && self.listening() {
            self.dirty = true;
        }
    }
}
