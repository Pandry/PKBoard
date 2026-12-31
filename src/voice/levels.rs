//! How loud a sound is. A level counts decibels, from 0, which is as good as
//! nothing, to 100, the loudest there is.

/// Samples for one level: about thirty in a second.
const STEP: usize = 16000 / 30;
/// Quieter than any microphone that is on.
pub const FAINT: u8 = 25;
/// What is shown as nothing, and as loud.
const QUIET: f32 = 45.0;
const LOUD: f32 = 85.0;

#[derive(Default)]
pub struct Meter {
    /// Of the samples since the last level.
    squares: f32,
    samples: usize,
}

impl Meter {
    /// The levels that `sound` brings.
    pub fn hear(&mut self, sound: &[f32]) -> Vec<u8> {
        let mut levels = Vec::new();
        for sample in sound {
            self.squares += sample * sample;
            self.samples += 1;
            if self.samples == STEP {
                levels.push(level(self.squares / STEP as f32));
                *self = Meter::default();
            }
        }
        levels
    }
}

fn level(mean_square: f32) -> u8 {
    (100.0 + 10.0 * mean_square.max(1e-12).log10()).clamp(0.0, 100.0) as u8
}

/// How much of that to show, 0 to 100.
pub fn shown(level: u8) -> u8 {
    ((f32::from(level) - QUIET) / (LOUD - QUIET) * 100.0).clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(loud: f32, samples: usize) -> Vec<f32> {
        (0..samples).map(|i| loud * (i as f32 * 0.3).sin()).collect()
    }

    #[test]
    fn louder_is_more() {
        let of = |loud: f32| Meter::default().hear(&tone(loud, STEP))[0];
        assert_eq!((of(0.0), of(1.0), shown(of(0.0005)), shown(of(1.0))), (0, 96, 0, 100));
        assert!(shown(of(0.01)) > 10 && of(0.01) < of(0.05) && of(0.05) < of(0.2));
        // Too quiet to show, but not for telling a voice from silence.
        assert!((FAINT..FAINT + 10).contains(&of(0.0005)));
    }

    #[test]
    fn there_are_thirty_a_second_however_it_comes() {
        let mut meter = Meter::default();
        let levels: usize = tone(0.1, 16000).chunks(100).map(|piece| meter.hear(piece).len()).sum();
        assert_eq!(levels, 30);
    }
}
