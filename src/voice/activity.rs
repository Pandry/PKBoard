//! Whether somebody seems to be speaking, by how loud it is: known long before
//! the first words are. Steady noise isn't speech, and neither is a knock.

use std::collections::VecDeque;
use std::time::Instant;

use super::levels::FAINT;

/// Levels to look back on for how loud it is without speech: three seconds.
/// Even fast speech has a gap in that time.
const PAST: usize = 90;
/// Levels that make one step in how loud it is: one alone jumps about.
const STEP: usize = 3;
/// How much louder than the rest speech is: 8 decibels.
const LOUDER: u16 = 8;
/// So many of the last levels have to be that loud: a sixth of a second in a
/// third.
const NEEDED: u32 = 5;
const OF: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activity {
    past: VecDeque<u8>,
    /// Which of the last levels were loud, a bit each, the newest lowest.
    loud: u32,
    last: Option<Instant>,
}

impl Activity {
    /// The next level (see `levels`).
    pub fn hear(&mut self, level: u8, now: Instant) {
        self.past.push_back(level);
        if self.past.len() > PAST {
            self.past.pop_front();
        }
        let sums = (0..=self.past.len().saturating_sub(STEP))
            .map(|at| self.past.range(at..).take(STEP).map(|level| u16::from(*level)).sum::<u16>());
        let quiet = if self.past.len() < STEP { 0 } else { sums.min().unwrap_or(0) / STEP as u16 }.max(u16::from(FAINT));
        self.loud = (self.loud << 1 | u32::from(u16::from(level) >= quiet + LOUDER)) & ((1 << OF) - 1);
        if self.loud.count_ones() >= NEEDED {
            self.last = Some(now);
        }
    }

    /// When there was speech last.
    pub fn last(&self) -> Option<Instant> {
        self.last
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// How many of these levels count as speech.
    fn speech(levels: impl IntoIterator<Item = u8>) -> usize {
        let (mut activity, start) = (Activity::default(), Instant::now());
        let at = |i: usize| start + Duration::from_millis(33 * i as u64);
        levels
            .into_iter()
            .enumerate()
            .filter(|(i, level)| {
                activity.hear(*level, at(*i));
                activity.last() == Some(at(*i))
            })
            .count()
    }

    /// A noise that goes up and down a little.
    fn noise(level: u8, count: usize) -> Vec<u8> {
        (0..count).map(|i| level + [0, 2, 1, 3, 1][i % 5]).collect()
    }

    #[test]
    fn a_short_word_is_heard() {
        let word = [40, 46, 52, 53, 51, 48, 44, 40];
        assert!(speech([noise(0, 30), word.to_vec()].concat()) > 0);
        assert!(speech([noise(35, 100), word.map(|level| level + 10).to_vec()].concat()) > 0);
        // Right at the start.
        assert!(speech([vec![0, 0, 0], word.to_vec()].concat()) > 0);
    }

    #[test]
    fn steady_noise_is_no_speech() {
        assert_eq!(speech(noise(20, 300)) + speech(vec![0; 300]), 0);
        // One that lets nothing through until there is something.
        assert_eq!(speech([vec![0; 90], noise(25, 90)].concat()), 0);
        // It has to be known for a moment.
        assert!(speech(noise(60, 900)) < 10);
        // A fan that starts is one after some seconds.
        assert!(speech([noise(35, 90), noise(60, 900)].concat()) < 100);
    }

    #[test]
    fn neither_is_a_knock() {
        assert_eq!(speech([noise(35, 30), vec![90, 70, 50], noise(35, 30)].concat()), 0);
    }
}
