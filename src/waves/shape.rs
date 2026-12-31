//! How the waves move: arithmetic only. From left to right is from low pitches
//! to high ones, and what is heard there lifts the waves there.

use std::f32::consts::TAU;

/// How many waves lie over each other.
pub const LAYERS: usize = 4;
/// Without news for so long, there is nothing to hear.
const DEAF: f32 = 0.25;
/// So little can't be seen. After as many seconds of it, they rest.
const NOTHING: f32 = 0.02;
const REST: f32 = 1.0;
/// The line that silence leaves, as a part of the full height.
const LINE: f32 = 0.012;
/// The part of the width at each end over which they come up from nothing.
const END: f32 = 0.07;
/// The waves are high by turns, so that they cross: how much of its height each
/// gives up between, how often that is across the width, and how fast its place
/// moves, in turns a second. One of them is always high, so what they reach
/// together is what is heard.
const SWELL: f32 = 0.6;
const TURNS: f32 = 2.6;
const DRIFT: f32 = 0.08;

/// One wave. Each follows the sound in its own way, so that they come apart
/// while it changes.
struct Wave {
    /// How fast it rises to a louder sound, and falls after it: the seconds for
    /// about two thirds of the way.
    rise: f32,
    fall: f32,
    /// How far aside a sound lifts it, and over how much, in bands.
    aside: f32,
    wide: f32,
    /// How high it gets.
    high: f32,
}

const WAVES: [Wave; LAYERS] = [
    Wave { rise: 0.05, fall: 0.42, aside: 0.25, wide: 0.95, high: 0.96 },
    Wave { rise: 0.035, fall: 0.30, aside: -0.25, wide: 0.85, high: 0.98 },
    Wave { rise: 0.025, fall: 0.21, aside: 0.1, wide: 0.75, high: 1.0 },
    Wave { rise: 0.015, fall: 0.14, aside: -0.1, wide: 0.65, high: 0.94 },
];

/// Where the waves are now.
pub struct Motion {
    /// How much was last heard of each band, 0 to 1, and how long ago.
    heard: Vec<f32>,
    since: f32,
    /// How much of each band every wave shows.
    shown: [Vec<f32>; LAYERS],
    /// Seconds, for what moves by itself.
    time: f32,
    /// Only the height changes, nothing drifts, and the waves stay together.
    still: bool,
    /// How long nothing can be seen but the line.
    flat: f32,
}

impl Motion {
    pub fn new(still: bool) -> Self {
        Motion { heard: Vec::new(), since: 0.0, shown: Default::default(), time: 0.0, still, flat: 0.0 }
    }

    pub fn is_still(&self) -> bool {
        self.still
    }

    /// There has been nothing but the line for a while, and nothing comes: a
    /// new frame would look like the last.
    pub fn is_resting(&self) -> bool {
        self.flat >= REST && self.heard.iter().all(|band| *band < NOTHING)
    }

    /// So much is heard now, from low pitches to high ones, 0 to 100 each.
    pub fn hear(&mut self, bands: &[u8]) {
        self.heard = bands.iter().map(|band| f32::from((*band).min(100)) / 100.0).collect();
        self.since = 0.0;
    }

    /// So many seconds went by.
    pub fn step(&mut self, seconds: f32) {
        let seconds = seconds.clamp(0.0, 1.0);
        self.since += seconds;
        self.time = (self.time + seconds) % 3600.0;
        let deaf = self.since > DEAF;
        for (shown, wave) in self.shown.iter_mut().zip(&WAVES) {
            shown.resize(self.heard.len(), 0.0);
            for (now, heard) in shown.iter_mut().zip(&self.heard) {
                let aim = if deaf { 0.0 } else { *heard };
                let time = if aim > *now { wave.rise } else { wave.fall };
                *now += (aim - *now) * (1.0 - (-seconds / time).exp());
            }
        }
        let flat = self.shown.iter().flatten().all(|band| *band < NOTHING);
        self.flat = if flat { self.flat + seconds } else { 0.0 };
    }

    /// How much wave number `layer` shows at `across`: the bands near there,
    /// the nearest most.
    fn lift(&self, layer: usize, across: f32) -> f32 {
        // Waves that move together are one behind the other.
        let (Some(wave), Some(bands)) = (WAVES.get(layer), self.shown.get(if self.still { LAYERS - 1 } else { layer })) else { return 0.0 };
        let last = bands.len().saturating_sub(1) as f32;
        let at = (across - END) / (1.0 - 2.0 * END) * last - if self.still { 0.0 } else { wave.aside };
        // Past the ends it goes on as there.
        let near = |i: usize| (-((i as f32 - at.clamp(0.0, last)) / wave.wide).powi(2)).exp();
        let (sum, all) = bands.iter().enumerate().fold((0.0, 0.0), |(sum, all), (i, band)| (sum + band * near(i), all + near(i)));
        if all > 0.0 { sum / all } else { 0.0 }
    }

    /// How far wave number `layer` reaches up and down from the middle line at
    /// `across`, 0 on the left to 1 on the right. 1 is the full height.
    pub fn reach(&self, layer: usize, across: f32) -> (f32, f32) {
        let Some(wave) = WAVES.get(layer) else { return (0.0, 0.0) };
        let end = (across.min(1.0 - across) / END).clamp(0.0, 1.0);
        let end = end * end * (3.0 - 2.0 * end);
        let lift = self.lift(layer, across) * wave.high;
        let time = if self.still { 0.0 } else { self.time };
        // Up and down differ, or it would be a row of beads.
        let swell = |start: f32, drift: f32| {
            let turn = across * TURNS + start + layer as f32 / LAYERS as f32 + time * drift;
            1.0 - SWELL * (0.5 + 0.5 * (TAU * turn).cos())
        };
        let of = |swell: f32| end * (LINE + (1.0 - LINE) * lift * swell);
        (of(swell(0.0, DRIFT)), of(swell(0.1, -DRIFT)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 30.0;
    const PLACES: usize = 200;

    /// How high the waves are at each place, the highest of them.
    fn heights(motion: &Motion) -> Vec<f32> {
        let at = |x: usize| (0..LAYERS).map(move |layer| motion.reach(layer, x as f32 / PLACES as f32)).map(|(up, down)| up.max(down));
        (0..=PLACES).map(|x| at(x).fold(0.0, f32::max)).collect()
    }

    fn highest(motion: &Motion) -> f32 {
        heights(motion).into_iter().fold(0.0, f32::max)
    }

    /// Where they are highest, 0 to 1.
    fn top(motion: &Motion) -> f32 {
        let heights = heights(motion);
        let top = (0..=PLACES).max_by(|a, b| heights[*a].total_cmp(&heights[*b])).unwrap();
        top as f32 / PLACES as f32
    }

    /// Twelve bands, of which one is so loud.
    fn one(band: usize, level: u8) -> [u8; 12] {
        std::array::from_fn(|i| if i == band { level } else { 0 })
    }

    fn after(bands: &[u8], frames: usize) -> Motion {
        let mut motion = Motion::new(false);
        for _ in 0..frames {
            motion.hear(bands);
            motion.step(FRAME);
        }
        motion
    }

    #[test]
    fn silence_is_a_line_and_loud_is_high() {
        assert!(highest(&Motion::new(false)) <= LINE);
        assert!(highest(&after(&[0; 12], 90)) <= LINE);
        let (quiet, loud) = (highest(&after(&[30; 12], 30)), highest(&after(&[100; 12], 30)));
        assert!(quiet > 0.2 && quiet < 0.35, "{quiet}");
        assert!(loud > 0.85 && loud <= 1.0, "{loud}");
    }

    #[test]
    fn each_pitch_has_its_place() {
        let tops: Vec<f32> = (0..12).map(|band| top(&after(&one(band, 100), 10))).collect();
        assert!(tops[0] < 0.15 && tops[11] > 0.85 && tops.is_sorted(), "{tops:?}");
        // Only there.
        let low = heights(&after(&one(2, 100), 10));
        assert!(low[PLACES / 5] > 0.4 && low[PLACES / 2..].iter().all(|height| *height < 0.03), "{low:?}");
    }

    #[test]
    fn a_pitch_that_rises_wanders() {
        let mut motion = Motion::new(false);
        // Where the most of it is.
        let place = |motion: &Motion| {
            let heights = heights(motion);
            let sum = heights.iter().enumerate().map(|(x, height)| x as f32 / PLACES as f32 * height).sum::<f32>();
            sum / heights.iter().sum::<f32>()
        };
        let mut before = 0.0;
        for step in 0..=110 {
            // As the bands share what is between them.
            let at = step as f32 / 10.0;
            let bands: [u8; 12] = std::array::from_fn(|i| ((1.0 - (at - i as f32).abs()).max(0.0) * 100.0) as u8);
            motion.hear(&bands);
            motion.step(FRAME);
            let now = place(&motion);
            assert!(step < 5 || (-0.002..0.03).contains(&(now - before)), "{step}: from {before} to {now}");
            before = now;
        }
        assert!(before > 0.75, "{before}");
    }

    #[test]
    fn what_moves_by_itself_is_little() {
        let bands = std::array::from_fn::<u8, 12, _>(|i| [90, 60, 20][i % 3]);
        let mut motion = after(&bands, 60);
        let before = heights(&motion);
        for _ in 0..90 {
            motion.hear(&bands);
            motion.step(FRAME);
        }
        let most = before.iter().zip(heights(&motion)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(most > 0.0 && most < 0.16, "{most}");
    }

    #[test]
    fn it_rises_faster_than_it_falls() {
        let up = highest(&after(&[100; 12], 3));
        assert!(up > 0.75, "{up}");
        let mut motion = after(&[100; 12], 30);
        for _ in 0..3 {
            motion.hear(&[0; 12]);
            motion.step(FRAME);
        }
        assert!(highest(&motion) > 0.5, "{}", highest(&motion));
        (0..90).for_each(|_| motion.step(FRAME));
        assert!(highest(&motion) < 0.02);
    }

    #[test]
    fn a_microphone_that_says_nothing_more_is_silent() {
        let mut motion = after(&[80; 12], 30);
        (0..90).for_each(|_| motion.step(FRAME));
        assert!(highest(&motion) < 0.02);
    }

    #[test]
    fn it_rests_in_lasting_silence_and_wakes_at_once() {
        let mut motion = after(&[60; 12], 30);
        assert!(!motion.is_resting());
        let mut frames = 0;
        while !motion.is_resting() {
            motion.hear(&[0; 12]);
            motion.step(FRAME);
            frames += 1;
        }
        // Not while anything still moves.
        assert!((45..120).contains(&frames) && highest(&motion) < 0.03, "{frames}");
        motion.hear(&one(7, 60));
        assert!(!motion.is_resting());
        motion.step(FRAME);
        assert!(!motion.is_resting() && highest(&motion) > 0.1);
    }

    #[test]
    fn without_animations_only_the_height_changes() {
        let mut motion = Motion { still: true, ..after(&one(4, 90), 30) };
        let before = heights(&motion);
        for _ in 0..30 {
            motion.hear(&one(4, 90));
            motion.step(FRAME);
        }
        let most = before.iter().zip(heights(&motion)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(most < 0.01, "{most}");
        // And all waves are at one place.
        let top = |layer: usize| {
            (0..=PLACES).max_by(|a, b| motion.lift(layer, *a as f32 / 200.0).total_cmp(&motion.lift(layer, *b as f32 / 200.0)))
        };
        assert!((0..LAYERS).all(|layer| top(layer) == top(0)));
    }

    #[test]
    fn any_time_and_place_will_do() {
        for bands in [&[255; 12][..], &[255; 3], &[255], &[]] {
            let mut motion = after(bands, 10);
            for seconds in [-1.0, 0.0, 1e9, f32::INFINITY] {
                motion.step(seconds);
                motion.hear(bands);
            }
            motion.step(0.1);
            for across in [-3.0, 0.0, 0.5, 1.0, 9.0] {
                for layer in 0..LAYERS + 1 {
                    let (up, down) = motion.reach(layer, across);
                    assert!((0.0..=1.0).contains(&up) && (0.0..=1.0).contains(&down), "{layer} {across}: {up} {down}");
                }
            }
        }
    }
}
