//! How the waves move: arithmetic only.

use std::collections::VecDeque;
use std::f32::consts::TAU;

/// How many waves lie over each other.
pub const LAYERS: usize = 4;
/// How long a sound takes from the middle to the ends, in seconds.
const TRAVEL: f32 = 0.5;
/// The past is kept in steps of so many seconds.
const STEP: f32 = 1.0 / 60.0;
const PAST: usize = (TRAVEL / STEP) as usize + 1;
/// How fast the waves rise to a louder sound, and fall after it: the time for
/// about two thirds of the way.
const RISE: f32 = 0.04;
const FALL: f32 = 0.28;
/// Without news for so long, there is nothing to hear.
const DEAF: f32 = 0.25;
/// So little can't be seen. After as many seconds of it, they rest.
const NOTHING: f32 = 0.02;
const REST: f32 = 1.0;
/// The line that silence leaves, as a part of the full height.
const LINE: f32 = 0.012;

/// One wave: how many hills it has, how fast they drift, where they begin and
/// how high they get.
struct Wave {
    hills: f32,
    drift: f32,
    start: f32,
    high: f32,
}

const WAVES: [Wave; LAYERS] = [
    Wave { hills: 1.3, drift: 0.21, start: 0.0, high: 1.0 },
    Wave { hills: 1.9, drift: -0.27, start: 0.31, high: 0.86 },
    Wave { hills: 2.6, drift: 0.34, start: 0.57, high: 0.7 },
    Wave { hills: 3.4, drift: -0.43, start: 0.83, high: 0.55 },
];

/// Where the waves are now.
pub struct Motion {
    /// How loud it last was, 0 to 1, and how long ago that was.
    heard: f32,
    since: f32,
    /// How loud it looks, the newest first: sounds travel outwards.
    past: VecDeque<f32>,
    /// Seconds not yet in `past`.
    rest: f32,
    /// How far the waves have drifted. They hurry when it is loud.
    drifted: f32,
    /// Only the height changes, nothing travels or drifts.
    still: bool,
    /// How long nothing can be seen but the line.
    flat: f32,
}

impl Motion {
    pub fn new(still: bool) -> Self {
        Motion { heard: 0.0, since: 0.0, past: VecDeque::from([0.0; PAST]), rest: 0.0, drifted: 0.0, still, flat: 0.0 }
    }

    pub fn is_still(&self) -> bool {
        self.still
    }

    /// There has been nothing but the line for a while, and nothing comes: a
    /// new frame would look like the last.
    pub fn is_resting(&self) -> bool {
        self.flat >= REST && self.heard < NOTHING
    }

    /// It is so loud now, 0 to 100.
    pub fn hear(&mut self, level: u8) {
        // Speech is rarely near the loudest: the root brings it up.
        self.heard = (f32::from(level.min(100)) / 100.0).powf(0.7);
        self.since = 0.0;
    }

    /// So many seconds went by.
    pub fn step(&mut self, seconds: f32) {
        let seconds = seconds.clamp(0.0, 1.0);
        self.since += seconds;
        let aim = if self.since > DEAF { 0.0 } else { self.heard };
        self.rest += seconds;
        while self.rest >= STEP {
            self.rest -= STEP;
            let now = self.loud();
            let time = if aim > now { RISE } else { FALL };
            self.past.pop_back();
            self.past.push_front(now + (aim - now) * (1.0 - (-STEP / time).exp()));
        }
        self.flat = if self.past.iter().all(|loud| *loud < NOTHING) { self.flat + seconds } else { 0.0 };
        if !self.still {
            self.drifted += seconds * (0.5 + 1.5 * self.loud());
        }
    }

    fn loud(&self) -> f32 {
        self.past.front().copied().unwrap_or(0.0)
    }

    /// How loud it looks so far from the middle, 0 to 1.
    fn loud_at(&self, out: f32) -> f32 {
        let at = if self.still { 0.0 } else { out * (PAST - 1) as f32 };
        let of = |place: usize| self.past.get(place).copied().unwrap_or(0.0);
        let (from, part) = (at.floor(), at.fract());
        of(from as usize) * (1.0 - part) + of(from as usize + 1) * part
    }

    /// How far wave number `layer` reaches up and down from the middle line at
    /// `across`, 0 on the left to 1 on the right. 1 is the full height.
    pub fn reach(&self, layer: usize, across: f32) -> (f32, f32) {
        let Some(wave) = WAVES.get(layer) else { return (0.0, 0.0) };
        let out = ((across - 0.5).abs() * 2.0).clamp(0.0, 1.0);
        // Nothing at the ends, most in the middle.
        let bell = (1.0 - out * out).powf(1.5);
        let high = self.loud_at(out) * wave.high;
        // Up and down differ, or it would be a row of beads.
        let hill = |turn: f32, drift: f32| {
            let slow = (TAU * (across * wave.hills + wave.start + turn + self.drifted * drift)).sin();
            let fast = (TAU * (across * wave.hills * 2.3 - wave.start + turn - self.drifted * drift * 1.7)).sin();
            0.5 + 0.36 * slow + 0.14 * fast
        };
        let (up, down) = (hill(0.0, wave.drift), hill(0.4, wave.drift * 0.8));
        (bell * (LINE + (1.0 - LINE) * high * up), bell * (LINE + (1.0 - LINE) * high * down))
    }

    /// How far the colours have moved along, in rounds.
    pub fn turned(&self) -> f32 {
        self.drifted * 0.06
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 30.0;

    /// The highest point there is.
    fn highest(motion: &Motion) -> f32 {
        let points = (0..LAYERS).flat_map(|layer| (0..=100).map(move |x| (layer, x as f32 / 100.0)));
        points.map(|(layer, across)| motion.reach(layer, across)).map(|(up, down)| up.max(down)).fold(0.0, f32::max)
    }

    fn after(level: u8, frames: usize) -> Motion {
        let mut motion = Motion::new(false);
        for _ in 0..frames {
            motion.hear(level);
            motion.step(FRAME);
        }
        motion
    }

    #[test]
    fn silence_is_a_line_and_loud_is_high() {
        assert!(highest(&Motion::new(false)) <= LINE);
        assert!(highest(&after(0, 90)) <= LINE);
        let (quiet, loud) = (highest(&after(30, 30)), highest(&after(100, 30)));
        assert!(quiet > 0.2 && quiet < 0.5, "{quiet}");
        assert!(loud > 0.7 && loud <= 1.0, "{loud}");
    }

    #[test]
    fn it_rises_faster_than_it_falls() {
        let up = after(100, 3).loud();
        assert!(up > 0.85, "{up}");
        let mut motion = after(100, 30);
        for _ in 0..3 {
            motion.hear(0);
            motion.step(FRAME);
        }
        assert!(motion.loud() > 0.6, "{}", motion.loud());
        (0..60).for_each(|_| motion.step(FRAME));
        assert!(highest(&motion) < 0.02);
    }

    #[test]
    fn a_microphone_that_says_nothing_more_is_silent() {
        let mut motion = after(80, 30);
        (0..90).for_each(|_| motion.step(FRAME));
        assert!(highest(&motion) < 0.02);
    }

    #[test]
    fn it_rests_in_lasting_silence_and_wakes_at_once() {
        let mut motion = after(60, 30);
        assert!(!motion.is_resting());
        let mut frames = 0;
        while !motion.is_resting() {
            motion.hear(0);
            motion.step(FRAME);
            frames += 1;
        }
        // Not while anything still moves.
        assert!((45..120).contains(&frames) && highest(&motion) < 0.02, "{frames}");
        motion.hear(60);
        assert!(!motion.is_resting());
        motion.step(FRAME);
        assert!(!motion.is_resting() && motion.loud() > 0.2);
    }

    #[test]
    fn a_sound_travels_outwards() {
        let motion = after(100, 5);
        assert!(motion.loud_at(0.0) > 0.9 && motion.loud_at(0.9) < 0.1);
        let still = Motion { still: true, ..after(100, 5) };
        assert_eq!(still.loud_at(0.9), still.loud_at(0.0));
    }

    #[test]
    fn any_time_and_place_will_do() {
        let mut motion = after(255, 10);
        for seconds in [-1.0, 0.0, 1e9, f32::INFINITY] {
            motion.step(seconds);
        }
        for across in [-3.0, 0.0, 0.5, 1.0, 9.0] {
            for layer in 0..LAYERS + 1 {
                let (up, down) = motion.reach(layer, across);
                assert!((0.0..=1.0).contains(&up) && (0.0..=1.0).contains(&down), "{layer} {across}: {up} {down}");
            }
        }
    }
}
