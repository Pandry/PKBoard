//! What to show of each band. Speech is much weaker at high pitches, rooms
//! hum, and microphones differ: this evens that out, slowly enough that a loud
//! word still looks louder than a soft one. All in the decibels of `levels`.

use super::bands::{BANDS, middle};

/// How much weaker speech is with every octave above this pitch, in hertz.
const TILT: f32 = 2.5;
const FROM: f32 = 500.0;
/// From nothing to the full height, and how few of them may do for it.
const SPAN: f32 = 38.0;
const LEAST: f32 = 18.0;
/// Room for what is louder than usual.
const ROOM: f32 = 14.0;
/// How loud speech is with a usual microphone, a bad one and a good one.
const USUAL: f32 = 64.0;
const SOFT: f32 = 34.0;
const LOUD: f32 = 90.0;
/// How much a band stands out more, or less, than it does from so many on each
/// side: that shows what makes one sound of speech differ from another.
const SHARPEN: f32 = 1.1;
const AROUND: usize = 4;
/// How fast it takes a louder sound for the usual, as a part for each
/// measurement, and a softer one, in decibels.
const LOUDER: f32 = 0.12;
const SOFTER: f32 = 0.12;
/// What stays, such as a fan, is taken for silence bit by bit: by so many
/// decibels for each measurement, or by such a part of the way down.
const RISE: f32 = 0.13;
const FALL: f32 = 0.1;
/// Noise is uneven: so much more than usual is still noise.
const UNEVEN: f32 = 8.0;
/// What silence is at first, and the least there is.
const HUSH: f32 = 32.0;
const NOTHING: f32 = 18.0;

pub struct Balance {
    tilt: [f32; BANDS],
    /// How loud speech is here.
    speech: f32,
    /// How loud each band is without any.
    noise: Option<[f32; BANDS]>,
}

impl Default for Balance {
    fn default() -> Self {
        let tilt = std::array::from_fn(|band| TILT * (middle(band) / FROM).log2().max(0.0));
        Balance { tilt, speech: USUAL, noise: None }
    }
}

impl Balance {
    /// How high to show each band, 0 to 100.
    pub fn even(&mut self, bands: [f32; BANDS]) -> [u8; BANDS] {
        let bands: [f32; BANDS] = std::array::from_fn(|i| bands[i] + self.tilt[i]);
        let noise = self.noise.get_or_insert(bands.map(|now| now.min(HUSH)));
        for (usual, now) in noise.iter_mut().zip(bands) {
            *usual = if now > *usual { (*usual + RISE).min(now) } else { *usual + (now - *usual) * FALL }.max(NOTHING);
        }
        let above = |i: usize| bands[i] - noise[i] - UNEVEN;
        let loudest = (0..BANDS).filter(|i| above(*i) > 0.0).map(|i| bands[i]).fold(0.0, f32::max);
        if loudest > self.speech {
            self.speech += (loudest - self.speech) * LOUDER;
        } else if loudest > 0.0 {
            // Silence says nothing about the voice.
            self.speech = (self.speech - SOFTER).max(loudest);
        }
        self.speech = self.speech.clamp(SOFT, LOUD);
        sharpen(std::array::from_fn(|i| {
            let none = (self.speech - SPAN).max(noise[i] + UNEVEN);
            ((bands[i] - none) / (self.speech + ROOM - none).max(LEAST)).clamp(0.0, 1.0)
        }))
        .map(|high| (high * 100.0) as u8)
    }
}

/// What is alike everywhere, such as a clap, stays as it is.
fn sharpen(high: [f32; BANDS]) -> [f32; BANDS] {
    std::array::from_fn(|i| {
        let around = &high[i.saturating_sub(AROUND)..(i + AROUND + 1).min(BANDS)];
        let usual = around.iter().sum::<f32>() / around.len() as f32;
        // Nothing doesn't become something.
        (high[i] + (high[i] - usual) * SHARPEN * high[i].min(0.5) * 2.0).clamp(0.0, 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::bands::Bands;

    const SECOND: usize = 16000;

    /// Evens it all out, and gives what is shown at each time.
    fn shown(sound: &[f32]) -> Vec<[u8; BANDS]> {
        let mut balance = Balance::default();
        Bands::default().hear(sound).into_iter().map(|bands| balance.even(bands)).collect()
    }

    fn noise(loud: f32, samples: usize) -> Vec<f32> {
        let mut state = 1u32;
        let mut next = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 16) as f32 / 32768.0 - 1.0
        };
        (0..samples).map(|_| next() * loud).collect()
    }

    fn tone(hertz: f32, loud: f32, samples: usize) -> Vec<f32> {
        (0..samples).map(|i| loud * (std::f32::consts::TAU * hertz * i as f32 / SECOND as f32).sin()).collect()
    }

    fn sum(a: Vec<f32>, b: Vec<f32>) -> Vec<f32> {
        a.into_iter().zip(b).map(|(a, b)| a + b).collect()
    }

    #[test]
    fn silence_is_nothing() {
        assert!(shown(&vec![0.0; 5 * SECOND]).iter().all(|bands| *bands == [0; BANDS]));
        // Nor is what a microphone hears in a silent room.
        assert!(shown(&noise(0.001, 5 * SECOND)).iter().all(|bands| bands.iter().all(|band| *band < 12)));
    }

    #[test]
    fn a_burst_of_noise_lifts_all_of_them() {
        let all = shown(&[noise(0.0005, SECOND), noise(0.3, SECOND / 5)].concat());
        let last = all.last().unwrap();
        let (least, most) = (last.iter().min().unwrap(), last.iter().max().unwrap());
        // Such noise has more at high pitches than speech has.
        assert!(*least >= 40 && *most <= least * 5 / 2, "{last:?}");
    }

    #[test]
    fn what_stays_is_silence_in_the_end() {
        let fan = |seconds: usize| sum(noise(0.02, seconds * SECOND), tone(110.0, 0.03, seconds * SECOND));
        let all = shown(&fan(12));
        assert!(all[10].iter().any(|band| *band > 30), "{:?}", all[10]);
        let last = &all[all.len() - 30..];
        assert!(last.iter().all(|bands| bands.iter().all(|band| *band < 15)), "{last:?}");
        // A voice is still heard over it.
        let voice = sum(fan(12), [vec![0.0; 11 * SECOND], tone(700.0, 0.2, SECOND)].concat());
        assert!(shown(&voice).last().unwrap()[4] > 60);
    }

    #[test]
    fn a_soft_microphone_shows_as_much_after_a_while() {
        // Words, more or less: a tone that comes and goes.
        let words =
            |loud: f32| -> Vec<f32> { (0..24).flat_map(|i| tone(500.0, if i % 2 == 0 { loud } else { 0.0 }, SECOND / 4)).collect() };
        let highest = |loud: f32| shown(&words(loud)).iter().skip(120).map(|bands| *bands.iter().max().unwrap()).max().unwrap();
        for loud in [0.3, 0.03, 0.01] {
            assert!(highest(loud) > 70, "{loud}: {}", highest(loud));
        }
        // Still, the first loud word is higher than the first soft one.
        let first = |loud: f32| shown(&tone(500.0, loud, SECOND / 4)).last().unwrap()[3];
        assert!(first(0.1) > first(0.01) + 20, "{} {}", first(0.1), first(0.01));
    }
}
