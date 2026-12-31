//! Fitting the network to one person's writing. It starts from what it knows,
//! and between their lines it sees some of other people's, so that it doesn't
//! forget how those write. The same lines always give the same network.

use std::f32::consts::{PI, TAU};

use super::gradient::Change;
use super::network::Network;
use super::threads::in_parallel_on;
use super::{Stroke, line, picture, straight, symbols};

/// How much the numbers change at once, at most.
const RATE: f32 = 3e-4;
/// So many steps lead up to that. From there it falls to nothing.
const WARM_UP: f32 = 10.0;
/// Lines seen in each step.
const THEIRS: usize = 8;
const OTHERS: usize = 4;
/// A change larger than this in all is cut down to it: one odd line must not
/// spoil the rest.
const LARGEST: f32 = 2.0;

/// How different a line is each time, as nobody writes twice the same: the
/// spread of its slant, of the logarithm of its width, and of its slope.
const SLANT: f32 = 0.24;
const WIDTH: f32 = 0.2;
const SLOPE: f32 = 0.03;
/// How far it wavers, in heights of a small letter.
const WAVER: f32 = 0.12;

/// A line of writing, and what it says.
#[derive(Clone)]
pub struct Lesson {
    pub classes: Vec<usize>,
    /// Straightened, as for reading.
    pub strokes: Vec<Stroke>,
}

impl Lesson {
    pub fn new(text: &str, strokes: &[Stroke]) -> Lesson {
        Lesson { classes: symbols::classes(text), strokes: straight::straight(strokes) }
    }

    /// As the same person might write it another time.
    fn again(&self, random: &mut Random) -> Lesson {
        let unit = line::Line::of(&self.strokes).letter;
        let (slant, wide, slope) = (SLANT * random.normal(), (WIDTH * random.normal()).exp(), SLOPE * random.normal());
        let mut wave = || (TAU / (unit * (2.0 + 6.0 * random.next())), TAU * random.next());
        let (across, down) = (wave(), wave());
        let to = |&(x, y): &(f32, f32)| {
            let waver = |at: f32, (often, start): (f32, f32)| WAVER * unit * (at * often + start).sin();
            (x * wide - slant * y + waver(y, across), y + slope * x + waver(x, down))
        };
        Lesson { classes: self.classes.clone(), strokes: self.strokes.iter().map(|stroke| stroke.iter().map(to).collect()).collect() }
    }
}

/// Numbers that look random, but are the same each time.
struct Random(u64);

impl Random {
    /// From 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Around 0, about two thirds of them no further than 1.
    fn normal(&mut self) -> f32 {
        (0..12).map(|_| self.next()).sum::<f32>() - 6.0
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n.saturating_sub(1))
    }

    /// One after the other in some order, and then in another.
    fn deal<'a, T>(&mut self, all: &'a [T], left: &mut Vec<usize>) -> Option<&'a T> {
        if left.is_empty() {
            left.extend(0..all.len());
            (1..left.len()).rev().for_each(|i| left.swap(i, self.below(i + 1)));
        }
        all.get(left.pop()?)
    }
}

/// How often to look at them: more lines have more to teach.
fn steps(lines: usize) -> usize {
    (20 + lines.saturating_sub(8) * 5 / 3).min(60)
}

/// Fit `network` to `theirs`, with `threads` threads. `None` if `wanted`
/// stops saying so, and then `network` is good for nothing.
pub fn teach(network: &mut Network, theirs: &[Lesson], others: &[Lesson], threads: usize, wanted: &dyn Fn() -> bool) -> Option<()> {
    let mut random = Random(1);
    let mut adam = Adam::new(network);
    let mut order = Vec::new();
    let steps = steps(theirs.len());
    for step in 0..steps {
        if !wanted() {
            return None;
        }
        let mut lessons: Vec<Lesson> = Vec::new();
        for _ in 0..THEIRS {
            let lesson = random.deal(theirs, &mut order)?;
            lessons.push(lesson.again(&mut random));
        }
        lessons.extend((0..OTHERS).filter_map(|_| others.get(random.below(others.len())).cloned()));
        let changes = in_parallel_on(threads, &lessons, |lesson| {
            let mut change = Change::none(network);
            let part = 1.0 / (THEIRS * lesson.classes.len().max(1)) as f32;
            network.gradient(picture::draw(&lesson.strokes)?, &lesson.classes, part, &mut change)?;
            Some(change)
        });
        let mut all = Change::none(network);
        for change in changes.into_iter().flatten() {
            all.iter_mut().zip(&change).for_each(|(all, change)| all.add(change, 1.0));
        }
        let rate = RATE * ((step + 1) as f32 / WARM_UP).min(1.0) * 0.5 * (1.0 + (PI * step as f32 / steps as f32).cos());
        adam.step(network, &all, rate);
    }
    Some(())
}

/// The usual way to change a network's numbers (Kingma and Ba, 2015): each by
/// about as much, whether it matters often or rarely.
struct Adam {
    mean: Vec<Change>,
    square: Vec<Change>,
    steps: i32,
}

impl Adam {
    fn new(network: &Network) -> Adam {
        Adam { mean: Change::none(network), square: Change::none(network), steps: 0 }
    }

    fn step(&mut self, network: &mut Network, change: &[Change], rate: f32) {
        self.steps += 1;
        let size = change.iter().map(Change::squares).sum::<f64>().sqrt() as f32;
        let part = (LARGEST / size.max(1e-6)).min(1.0);
        let (mean_so_far, square_so_far) = (1.0 - 0.9f32.powi(self.steps), 1.0 - 0.999f32.powi(self.steps));
        for (((layer, change), mean), square) in network.layers_mut().zip(change).zip(&mut self.mean).zip(&mut self.square) {
            let update = |numbers: &mut [f32], change: &[f32], mean: &mut [f32], square: &mut [f32]| {
                for (((number, change), mean), square) in numbers.iter_mut().zip(change).zip(mean).zip(square) {
                    let change = change * part;
                    *mean = 0.9 * *mean + 0.1 * change;
                    *square = 0.999 * *square + 0.001 * change * change;
                    *number -= rate * (*mean / mean_so_far) / ((*square / square_so_far).sqrt() + 1e-8);
                }
            };
            update(&mut layer.weights, &change.weights, &mut mean.weights, &mut square.weights);
            update(&mut layer.bias, &change.bias, &mut mean.bias, &mut square.bias);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::samples;
    use super::*;

    #[test]
    fn a_few_steps_make_a_line_likelier() {
        let mut network = Network::load(super::super::MODEL, picture::CHANNELS, symbols::CLASSES).unwrap();
        let (_, strokes) = samples(include_str!("../../tests/ink.txt")).swap_remove(0);
        // Not what it says.
        let lesson = Lesson::new("hallo", &strokes);
        let mut adam = Adam::new(&network);
        let losses: Vec<f32> = (0..4)
            .map(|_| {
                let mut change = Change::none(&network);
                let loss = network.gradient(picture::draw(&lesson.strokes).unwrap(), &lesson.classes, 0.2, &mut change).unwrap();
                adam.step(&mut network, &change, RATE);
                loss
            })
            .collect();
        assert!(losses.is_sorted_by(|a, b| a > b) && losses[3] < 0.8 * losses[0], "{losses:?}");
        assert_eq!(teach(&mut network, &[lesson], &[], 1, &|| false), None);
    }

    #[test]
    fn a_line_is_a_little_different_each_time() {
        let (word, strokes) = samples(include_str!("../../tests/ink.txt")).swap_remove(0);
        let lesson = Lesson::new(&word, &strokes);
        let mut random = Random(1);
        let (first, second) = (lesson.again(&mut random), lesson.again(&mut random));
        assert_eq!(first.classes, lesson.classes);
        assert_ne!(first.strokes, second.strokes);
        assert_eq!(first.strokes, lesson.again(&mut Random(1)).strokes);
        let high = |lesson: &Lesson| picture::size(lesson.strokes.iter().flatten()).unwrap().1;
        assert!((high(&first) / high(&lesson) - 1.0).abs() < 0.5);
    }

    #[test]
    fn every_line_gets_its_turn() {
        let (mut random, mut left) = (Random(3), Vec::new());
        let all: Vec<usize> = (0..7).collect();
        for _ in 0..3 {
            let mut dealt: Vec<usize> = (0..7).map(|_| *random.deal(&all, &mut left).unwrap()).collect();
            dealt.sort();
            assert_eq!(dealt, all);
        }
        assert!(random.deal(&[] as &[usize], &mut Vec::new()).is_none());
    }

    #[test]
    fn more_lines_are_looked_at_more_often() {
        assert_eq!([0, 8, 20, 32, 40, 200].map(steps), [20, 20, 40, 60, 60, 60]);
    }
}
