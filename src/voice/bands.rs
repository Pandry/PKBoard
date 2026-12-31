//! How much of a sound is at which pitch: a few bands from low to high, as wide
//! as the ear hears them. Like speech itself, they may tell what was said: they
//! are for the waves on the screen only, never kept or logged.

use std::f32::consts::TAU;

use super::levels::{STEP, decibels};

/// How many bands there are.
pub const BANDS: usize = 12;
/// The samples looked at each time: enough to tell low pitches apart, and more
/// than `STEP`, so that nothing short falls in between.
const WINDOW: usize = 1024;
const RATE: f32 = 16000.0;
/// The middle of the first band and of the last, in hertz.
const LOWEST: f32 = 110.0;
const HIGHEST: f32 = 6200.0;

pub struct Bands {
    /// The last samples, the newest at the end.
    past: Vec<f32>,
    /// How many of them no picture had yet.
    new: usize,
    /// Fades the ends of the window, which would sound like a click.
    fade: Vec<f32>,
    /// A part of a full turn each: cosine and sine.
    turns: Vec<(f32, f32)>,
    /// How much of a pitch counts in each band.
    shares: Vec<[f32; BANDS]>,
}

impl Default for Bands {
    fn default() -> Self {
        let turn = |i: usize| TAU * i as f32 / WINDOW as f32;
        let fade: Vec<f32> = (0..WINDOW).map(|i| 0.5 - 0.5 * turn(i).cos()).collect();
        // So that the squares add up to those of the sound.
        let whole = WINDOW as f32 * fade.iter().map(|part| part * part).sum::<f32>() / 2.0;
        let shares = (0..WINDOW / 2).map(|i| shares(i as f32 * RATE / WINDOW as f32).map(|share| share / whole)).collect();
        Bands { past: vec![0.0; WINDOW], new: 0, fade, turns: (0..WINDOW / 2).map(|i| (turn(i).cos(), -turn(i).sin())).collect(), shares }
    }
}

/// Where a pitch is for the ear, which tells low ones apart better: the
/// number of its critical bands (ERB) below it.
fn place(hertz: f32) -> f32 {
    21.4 * (1.0 + 0.00437 * hertz).log10()
}

/// The pitch in the middle of a band, in hertz.
pub fn middle(band: usize) -> f32 {
    let part = band as f32 / (BANDS - 1) as f32;
    let place = place(LOWEST) + (place(HIGHEST) - place(LOWEST)) * part;
    (10f32.powf(place / 21.4) - 1.0) / 0.00437
}

/// How much a pitch counts in each band. Neighbours share what is between
/// them, so that one that rises goes over smoothly.
fn shares(hertz: f32) -> [f32; BANDS] {
    let at = (place(hertz) - place(LOWEST)) / (place(HIGHEST) - place(LOWEST)) * (BANDS - 1) as f32;
    std::array::from_fn(|band| (1.0 - (at - band as f32).abs()).max(0.0))
}

impl Bands {
    /// What `sound` brings, as often as `levels` does and in the same decibels.
    pub fn hear(&mut self, mut sound: &[f32]) -> Vec<[f32; BANDS]> {
        let mut all = Vec::new();
        while let Some((now, later)) = sound.split_at_checked(STEP - self.new) {
            self.take(now);
            all.push(self.measure());
            self.new = 0;
            sound = later;
        }
        self.take(sound);
        self.new += sound.len();
        all
    }

    /// `sound` is shorter than the window.
    fn take(&mut self, sound: &[f32]) {
        self.past.drain(..sound.len());
        self.past.extend(sound);
    }

    fn measure(&self) -> [f32; BANDS] {
        // Some microphones are off the middle line.
        let middle = self.past.iter().sum::<f32>() / WINDOW as f32;
        let mut parts: Vec<(f32, f32)> = self.past.iter().zip(&self.fade).map(|(sample, fade)| ((sample - middle) * fade, 0.0)).collect();
        transform(&mut parts, &self.turns);
        let mut squares = [0.0; BANDS];
        for ((re, im), shares) in parts.iter().zip(&self.shares) {
            let square = re * re + im * im;
            squares.iter_mut().zip(shares).for_each(|(sum, share)| *sum += square * share);
        }
        squares.map(decibels)
    }
}

/// The fast Fourier transform. The length of `parts` is a power of two, and
/// `turns` has half as many.
fn transform(parts: &mut [(f32, f32)], turns: &[(f32, f32)]) {
    let bits = parts.len().trailing_zeros();
    for i in 0..parts.len() {
        let other = i.reverse_bits() >> (usize::BITS - bits);
        if i < other {
            parts.swap(i, other);
        }
    }
    let mut half = 1;
    while half < parts.len() {
        for group in parts.chunks_exact_mut(2 * half) {
            let (low, high) = group.split_at_mut(half);
            for ((a, b), (cos, sin)) in low.iter_mut().zip(high).zip(turns.iter().step_by(turns.len() / half)) {
                let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                *b = (a.0 - turned.0, a.1 - turned.1);
                *a = (a.0 + turned.0, a.1 + turned.1);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, loud: f32, samples: usize) -> Vec<f32> {
        (0..samples).map(|i| loud * (TAU * hertz * i as f32 / RATE).sin()).collect()
    }

    /// What there is once the window is full of it.
    fn of(sound: &[f32]) -> [f32; BANDS] {
        *Bands::default().hear(sound).last().unwrap()
    }

    fn loudest(bands: [f32; BANDS]) -> usize {
        (0..BANDS).max_by(|a, b| bands[*a].total_cmp(&bands[*b])).unwrap()
    }

    #[test]
    fn a_tone_is_in_its_band() {
        for band in 0..BANDS {
            let bands = of(&tone(middle(band), 0.5, 4000));
            assert_eq!(loudest(bands), band, "{bands:?}");
            // As loud as `levels` would say: half the loudest has 9 decibels less.
            assert!((90.0..92.0).contains(&bands[band]), "{bands:?}");
            let far = (0..BANDS).filter(|other| other.abs_diff(band) > 1).map(|other| bands[other]).fold(0.0, f32::max);
            assert!(far < bands[band] - 30.0, "{bands:?}");
        }
        assert!((middle(0) - LOWEST).abs() < 1.0 && (middle(BANDS - 1) - HIGHEST).abs() < 10.0);
    }

    #[test]
    fn silence_is_nothing_even_off_the_middle() {
        assert_eq!(of(&[0.0; 4000]), [0.0; BANDS]);
        assert!(of(&[-0.3; 4000]).iter().all(|band| *band < 5.0));
    }

    #[test]
    fn a_clap_is_in_all_of_them_whenever_it_comes() {
        for at in (2000..2600).step_by(50) {
            let mut sound = vec![0.0; 5000];
            sound[at] = 1.0;
            let mut most = [0.0f32; BANDS];
            for bands in Bands::default().hear(&sound) {
                most.iter_mut().zip(bands).for_each(|(most, band)| *most = most.max(band));
            }
            assert!(most.iter().all(|band| *band > 45.0), "{at}: {most:?}");
        }
    }

    #[test]
    fn they_come_with_the_levels() {
        let sound = tone(440.0, 0.1, 16000);
        for piece in [1, 100, 533, 5000, 16000] {
            let (mut bands, mut meter) = (Bands::default(), super::super::levels::Meter::default());
            for piece in sound.chunks(piece) {
                assert_eq!(bands.hear(piece).len(), meter.hear(piece).len());
            }
        }
    }
}
