//! Where the floating split's two halves sit. They move as mirror images:
//! one distance from both side edges, one height above the bottom edge.

/// The least room left between the halves, in logical pixels, on top of
/// what their uneven inner edges need.
const MIN_GAP: f32 = 24.0;

/// The halves' position, in logical pixels. The default is where the split
/// starts out: at the side edges, on the bottom of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// From each side edge of the screen to the half next to it.
    pub inset: i32,
    /// From the bottom edge of the screen up to the halves.
    pub lift: i32,
}

/// How far the halves can go: the largest inset and lift that keep them on
/// the screen and apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    inset: i32,
    lift: i32,
}

impl Room {
    /// Before the screen's size is known the surface isn't screen-wide, so
    /// there is no room to move the halves in; the height is taken on trust.
    pub const UNKNOWN: Room = Room { inset: 0, lift: i32::MAX };

    /// `board` is the size of both halves put together. `overhang` is how
    /// far a key reaches past the board's middle, in pixels: rows split at
    /// a key's edge, so some do.
    pub fn new(screen: (i32, i32), board: (u32, u32), overhang: f32) -> Room {
        let gap = 2.0 * overhang.max(0.0) + MIN_GAP;
        Room {
            inset: (((screen.0 as f32 - board.0 as f32 - gap) / 2.0).floor() as i32).max(0),
            lift: screen.1.saturating_sub_unsigned(board.1).max(0),
        }
    }
}

impl Place {
    pub fn within(self, room: Room) -> Place {
        Place { inset: self.inset.clamp(0, room.inset), lift: self.lift.clamp(0, room.lift) }
    }

    /// Where a drag by `(right, down)` on the right half takes both. The
    /// move grip is on that half, so left is inwards: the grip stays under
    /// the finger, and the left half mirrors it. `self` is where the drag
    /// began, so coming back from past a limit picks the halves up again
    /// where they were left.
    pub fn dragged(self, (right, down): (f64, f64), room: Room) -> Place {
        Place { inset: self.inset.saturating_sub(right.round() as i32), lift: self.lift.saturating_sub(down.round() as i32) }.within(room)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i32, i32) = (1920, 1080);
    const BOARD: (u32, u32) = (936, 343);

    #[test]
    fn a_drag_on_the_right_half_moves_inwards_and_up() {
        let room = Room::new(SCREEN, BOARD, 30.0);
        let start = Place { inset: 100, lift: 50 };
        assert_eq!(start.dragged((-40.0, -25.0), room), Place { inset: 140, lift: 75 });
        assert_eq!(start.dragged((40.4, 25.4), room), Place { inset: 60, lift: 25 });
    }

    #[test]
    fn the_halves_stay_on_the_screen_and_apart() {
        for overhang in [0.0, 30.8, 154.0] {
            let room = Room::new(SCREEN, BOARD, overhang);
            let closest = Place::default().dragged((-9999.0, -9999.0), room);
            let gap = (SCREEN.0 - 2 * closest.inset - BOARD.0 as i32) as f32;
            assert!((0.0..2.0).contains(&(gap - 2.0 * overhang - MIN_GAP)), "{overhang}: {gap}");
            assert_eq!(closest.lift + BOARD.1 as i32, SCREEN.1);
            assert_eq!(closest.dragged((9999.0, 9999.0), room), Place::default());
        }
    }

    #[test]
    fn a_saved_place_fits_a_smaller_screen() {
        let saved = Place { inset: 400, lift: 600 };
        assert_eq!(saved.within(Room::new((1280, 800), BOARD, 30.0)), Place { inset: 130, lift: 457 });
        // Too small for the board at all: back to the edges.
        assert_eq!(saved.within(Room::new((800, 300), BOARD, 30.0)), Place::default());
        assert_eq!(Place { inset: -5, lift: i32::MIN }.within(Room::UNKNOWN), Place::default());
        assert_eq!(saved.within(Room::UNKNOWN), Place { inset: 0, lift: 600 });
    }

    #[test]
    fn absurd_numbers_dont_overflow() {
        let room = Room::new((i32::MIN, i32::MIN), (u32::MAX, u32::MAX), f32::NAN);
        let far = Place { inset: i32::MAX, lift: i32::MIN };
        assert_eq!(far.dragged((f64::NEG_INFINITY, f64::INFINITY), room), Place::default());
    }
}
