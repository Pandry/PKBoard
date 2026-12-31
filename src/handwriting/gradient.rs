//! Which way each of the network's numbers should change for some writing to
//! be read as what it says: the network run backwards.

use super::network::{ACROSS, Convolution, Grid, Network, PICTURE};
use super::wide::{compare, gather, widely};

/// A number for each of a layer's.
#[derive(Clone)]
pub struct Change {
    pub weights: Vec<f32>,
    pub bias: Vec<f32>,
}

impl Change {
    /// None, for every layer.
    pub fn none(network: &Network) -> Vec<Change> {
        network.layers().map(|l| Change { weights: vec![0.0; l.weights.len()], bias: vec![0.0; l.bias.len()] }).collect()
    }

    /// Its numbers together with those of another list.
    fn pairs<'a>(&'a mut self, other: &'a Change) -> impl Iterator<Item = (&'a mut f32, &'a f32)> {
        self.weights.iter_mut().zip(&other.weights).chain(self.bias.iter_mut().zip(&other.bias))
    }

    pub fn add(&mut self, other: &Change, part: f32) {
        self.pairs(other).for_each(|(a, b)| *a += b * part);
    }

    pub fn squares(&self) -> f64 {
        self.weights.iter().chain(&self.bias).map(|n| f64::from(*n).powi(2)).sum()
    }
}

/// How a layer is used: as `Convolution::run` takes it.
#[derive(Clone, Copy)]
struct Use {
    pad: bool,
    spread: usize,
}

/// `back` says how the loss changes with each number that `layer` made of
/// `input`. Adds to `change` how it does with the layer's own numbers, and
/// gives how it does with `input`, or nothing if no layer is `before` it.
fn through(layer: &Convolution, input: &Grid, back: &Grid, used: Use, change: &mut Change, before: bool) -> Grid {
    widely(|| through_here(layer, input, back, used, change, before))
}

#[inline(always)]
fn through_here(layer: &Convolution, input: &Grid, back: &Grid, used: Use, change: &mut Change, before: bool) -> Grid {
    let above = if used.pad { layer.height / 2 } else { 0 };
    let mut out = Grid::new(layer.inputs, input.height, input.width);
    let more = layer.width / 2 * used.spread;
    let (input, wider) = (input.wider(more), back.wider(more));
    let mut kernels = layer.weights.chunks_exact(layer.width).zip(change.weights.chunks_exact_mut(layer.width));
    for o in 0..layer.outputs {
        change.bias[o] += (0..back.height).map(|y| back.row(o, y).iter().sum::<f32>()).sum::<f32>();
        for i in 0..layer.inputs {
            for ky in 0..layer.height {
                let Some((kernel, change)) = kernels.next() else { return out };
                let mut turned = [0.0; 5];
                let Some(turned) = turned.get_mut(..kernel.len()) else { return out };
                turned.iter_mut().zip(kernel.iter().rev()).for_each(|(to, from)| *to = *from);
                for y in 0..back.height {
                    let Some(from) = (y + ky).checked_sub(above).filter(|from| *from < input.height) else { continue };
                    compare(back.row(o, y), input.row(i, from), change, used.spread);
                    if before {
                        gather(out.row_mut(i, from), wider.row(o, y), turned, used.spread);
                    }
                }
            }
        }
    }
    out
}

/// Back through `Grid::relu`, which gave `out`.
fn only_where(back: &mut Grid, out: &Grid) {
    back.data.iter_mut().zip(&out.data).filter(|(_, out)| **out <= 0.0).for_each(|(back, _)| *back = 0.0);
}

/// Back through `Grid::shrink`, which was given `full`: to the largest number
/// of each cell.
fn grow(full: &Grid, back: &Grid, across: usize) -> Grid {
    let mut out = Grid::new(full.channels, full.height, full.width);
    for c in 0..back.channels {
        for y in 0..back.height {
            for (x, back) in back.row(c, y).iter().enumerate() {
                let cell = (0..2).flat_map(|dy| (0..across).map(move |dx| (2 * y + dy, x * across + dx)));
                let largest = cell.max_by(|a, b| full.row(c, a.0)[a.1].total_cmp(&full.row(c, b.0)[b.1]));
                if let Some((y, x)) = largest {
                    out.row_mut(c, y)[x] = *back;
                }
            }
        }
    }
    out
}

/// How unlikely it is that `scores`, what `Network::run` gives, say `classes`
/// (CTC): the logarithm, and how it changes with each number of `scores`.
/// `None` if there isn't room for them.
pub fn unlikely(scores: &Grid, classes: &[usize]) -> Option<(f32, Grid)> {
    let (steps, n) = (scores.width, 2 * classes.len() + 1);
    if steps == 0 || classes.iter().any(|class| *class >= scores.channels) {
        return None;
    }
    let mut likely = vec![vec![0.0f64; scores.channels]; steps];
    for (t, likely) in likely.iter_mut().enumerate() {
        let most = (0..scores.channels).map(|c| scores.row(c, 0)[t]).fold(f32::MIN, f32::max);
        likely.iter_mut().enumerate().for_each(|(c, p)| *p = f64::from(scores.row(c, 0)[t] - most).exp());
        let sum: f64 = likely.iter().sum();
        likely.iter_mut().for_each(|p| *p = (*p / sum).max(1e-30));
    }
    // A blank before, between and after the classes.
    let class = |s: usize| if s.is_multiple_of(2) { 0 } else { classes[s / 2] };
    let skips = |s: usize| s >= 2 && s % 2 == 1 && class(s) != class(s - 2);
    // Scaled at each step, so that nothing gets too small.
    let (mut fore, mut size) = (vec![vec![0.0f64; n]; steps], 0.0);
    for t in 0..steps {
        for s in 0..n {
            let from = if t == 0 {
                if s < 2 { 1.0 } else { 0.0 }
            } else {
                let before = &fore[t - 1];
                before[s] + if s > 0 { before[s - 1] } else { 0.0 } + if skips(s) { before[s - 2] } else { 0.0 }
            };
            fore[t][s] = from * likely[t][class(s)];
        }
        let sum: f64 = fore[t].iter().sum();
        if sum <= 0.0 {
            return None;
        }
        fore[t].iter_mut().for_each(|p| *p /= sum);
        size += sum.ln();
    }
    let ends: f64 = fore[steps - 1].iter().rev().take(2).sum();
    if ends <= 0.0 {
        return None;
    }
    let mut back = vec![0.0f64; n];
    back.iter_mut().rev().take(2).for_each(|p| *p = 1.0);
    let mut out = Grid::new(scores.channels, 1, steps);
    for t in (0..steps).rev() {
        let sum: f64 = (0..n).map(|s| fore[t][s] * back[s]).sum::<f64>().max(1e-300);
        for (c, likely) in likely[t].iter().enumerate() {
            out.row_mut(c, 0)[t] = *likely as f32;
        }
        for s in 0..n {
            out.row_mut(class(s), 0)[t] -= (fore[t][s] * back[s] / sum) as f32;
        }
        let on = |s: usize| if s < n { back[s] * likely[t][class(s)] } else { 0.0 };
        let next: Vec<f64> = (0..n).map(|s| on(s) + on(s + 1) + if s + 2 < n && skips(s + 2) { on(s + 2) } else { 0.0 }).collect();
        let most = next.iter().copied().fold(1e-300, f64::max);
        back = next.into_iter().map(|p| p / most).collect();
    }
    Some((-(size + ends.ln()) as f32, out))
}

impl Network {
    /// Add to `change`, times `part`, how unlikely `classes` are for this
    /// picture changes with the network's numbers. How unlikely they are.
    pub fn gradient(&self, picture: Grid, classes: &[usize], part: f32, change: &mut [Change]) -> Option<f32> {
        // Forwards as in `run_part`, but keeping what each layer was given
        // and what it made of that.
        let (mut given, mut made) = (Vec::new(), Vec::new());
        let mut x = picture;
        for (i, layer) in self.picture.iter().enumerate() {
            let out = layer.run(&x, i + 1 < PICTURE, 1).relu();
            let next = if i + 1 < PICTURE { out.shrink(ACROSS[i]) } else { out.clone() };
            given.push(std::mem::replace(&mut x, next));
            made.push(out);
        }
        for (i, layer) in self.line.iter().enumerate() {
            let out = layer.run(&x, true, 1 << i).relu();
            let mut next = x.clone();
            next.data.iter_mut().zip(&out.data).for_each(|(x, more)| *x += more);
            given.push(std::mem::replace(&mut x, next));
            made.push(out);
        }
        let (loss, mut back) = unlikely(&self.last.run(&x, true, 1), classes)?;
        back.data.iter_mut().for_each(|b| *b *= part);
        let (last, change) = change.split_last_mut()?;
        let mut back = through(&self.last, &x, &back, Use { pad: true, spread: 1 }, last, true);
        let mut layers = given.iter().zip(&made).zip(change).rev();
        for (i, layer) in self.line.iter().enumerate().rev() {
            let ((given, made), change) = layers.next()?;
            let mut out = back.clone();
            only_where(&mut out, made);
            let more = through(layer, given, &out, Use { pad: true, spread: 1 << i }, change, true);
            back.data.iter_mut().zip(more.data).for_each(|(back, more)| *back += more);
        }
        for (i, layer) in self.picture.iter().enumerate().rev() {
            let ((given, made), change) = layers.next()?;
            if i + 1 < PICTURE {
                back = grow(made, &back, ACROSS[i]);
            }
            only_where(&mut back, made);
            back = through(layer, given, &back, Use { pad: i + 1 < PICTURE, spread: 1 }, change, i > 0);
        }
        Some(loss)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MODEL, picture, symbols, tests::samples};
    use super::*;

    fn network() -> Network {
        Network::load(MODEL, picture::CHANNELS, symbols::CLASSES).unwrap()
    }

    #[test]
    fn changes_are_as_measured() {
        let mut network = network();
        let (word, strokes) = samples(include_str!("../../tests/ink.txt")).swap_remove(0);
        let classes = symbols::classes(&word);
        let picture = || picture::draw(&strokes).unwrap();
        let mut change = Change::none(&network);
        network.gradient(picture(), &classes, 1.0, &mut change).unwrap();
        for (layer, change) in change.iter().enumerate() {
            // The number that matters most in each layer: the loss changes
            // enough with it to measure that.
            let largest = |list: &[f32]| (0..list.len()).max_by(|a, b| list[*a].abs().total_cmp(&list[*b].abs())).unwrap();
            let (weight, bias) = (largest(&change.weights), largest(&change.bias));
            let mut measure = |number: &dyn Fn(&mut Convolution) -> &mut f32| {
                let by = 1e-3;
                let mut loss = |by: f32| {
                    *number(network.layers_mut().nth(layer).unwrap()) += by;
                    unlikely(&network.run(&picture()), &classes).unwrap().0
                };
                let (more, less) = (loss(by), loss(-2.0 * by));
                loss(by);
                (more - less) / (2.0 * by)
            };
            let found =
                [(change.weights[weight], measure(&|l| &mut l.weights[weight])), (change.bias[bias], measure(&|l| &mut l.bias[bias]))];
            for (worked_out, measured) in found {
                assert!((worked_out - measured).abs() < 0.05 * measured.abs() + 0.01, "layer {layer}: {worked_out}, measured {measured}");
            }
        }
    }

    #[test]
    fn with_or_without_avx2_the_changes_are_the_same() {
        let network = network();
        let mut input = Grid::new(5, 40, 53);
        input.data.iter_mut().enumerate().for_each(|(i, ink)| *ink = (i * i % 97) as f32 / 97.0);
        let layer = &network.picture[0];
        let back = layer.run(&input, true, 1);
        let used = Use { pad: true, spread: 1 };
        let [mut fast, mut plain] = [0, 0].map(|_| Change::none(&network).swap_remove(0));
        let (a, b) = (through(layer, &input, &back, used, &mut fast, true), through_here(layer, &input, &back, used, &mut plain, true));
        assert_eq!(a.data, b.data);
        assert_eq!((fast.weights, fast.bias), (plain.weights, plain.bias));
    }

    #[test]
    fn what_has_no_room_or_no_sense_is_refused() {
        let scores = Grid::new(symbols::CLASSES, 1, 3);
        assert!(unlikely(&scores, &[1, 2, 3]).is_some());
        assert!(unlikely(&scores, &[]).is_some());
        assert!(unlikely(&scores, &[1, 2, 3, 4]).is_none());
        // The same letter twice needs a gap.
        assert!(unlikely(&scores, &[1, 1, 1]).is_none());
        assert!(unlikely(&scores, &[symbols::CLASSES]).is_none());
        assert!(unlikely(&Grid::new(symbols::CLASSES, 1, 0), &[1]).is_none());
        let mut nan = Grid::new(symbols::CLASSES, 1, 3);
        nan.data.fill(f32::NAN);
        assert!(unlikely(&nan, &[1]).is_none_or(|(loss, _)| loss.is_finite()));
    }
}
