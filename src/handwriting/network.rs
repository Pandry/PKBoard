//! Running the small convolutional network that tools/handwriting/train.py
//! trains. Its shape is fixed here and there; its numbers are in the model.

use super::threads::in_parallel;

/// Numbers in `channels` layers of `height` x `width`.
pub struct Grid {
    pub channels: usize,
    pub height: usize,
    pub width: usize,
    pub data: Vec<f32>,
}

impl Grid {
    pub fn new(channels: usize, height: usize, width: usize) -> Grid {
        Grid { channels, height, width, data: vec![0.0; channels * height * width] }
    }

    pub fn row(&self, channel: usize, y: usize) -> &[f32] {
        let start = (channel * self.height + y) * self.width;
        &self.data[start..start + self.width]
    }

    pub fn row_mut(&mut self, channel: usize, y: usize) -> &mut [f32] {
        let start = (channel * self.height + y) * self.width;
        &mut self.data[start..start + self.width]
    }

    fn columns(&self, columns: std::ops::Range<usize>) -> Grid {
        let mut out = Grid::new(self.channels, self.height, columns.len());
        for channel in 0..self.channels {
            for y in 0..self.height {
                out.row_mut(channel, y).copy_from_slice(&self.row(channel, y)[columns.clone()]);
            }
        }
        out
    }

    fn relu(mut self) -> Grid {
        self.data.iter_mut().for_each(|v| *v = v.max(0.0));
        self
    }

    /// The largest number of every 2 rows and `across` columns.
    fn shrink(&self, across: usize) -> Grid {
        let mut out = Grid::new(self.channels, self.height / 2, self.width / across);
        for channel in 0..out.channels {
            for y in 0..out.height {
                let (a, b) = (self.row(channel, 2 * y), self.row(channel, 2 * y + 1));
                let cells = a.chunks_exact(across).zip(b.chunks_exact(across));
                for (out, (a, b)) in out.row_mut(channel, y).iter_mut().zip(cells) {
                    *out = a.iter().chain(b).copied().fold(f32::MIN, f32::max);
                }
            }
        }
        out
    }
}

struct Convolution {
    outputs: usize,
    inputs: usize,
    height: usize,
    width: usize,
    bias: Vec<f32>,
    weights: Vec<f32>,
}

impl Convolution {
    /// As `export` in the training script writes it.
    fn load(bytes: &mut &[u8]) -> Option<Convolution> {
        let mut take = |n: usize| bytes.split_off(..n);
        let sizes: Vec<usize> = take(8)?.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b) as usize).collect();
        let [outputs, inputs, height, width] = sizes.try_into().ok()?;
        let mut floats = || Some(take(outputs * 4)?.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect());
        let (scales, bias): (Vec<f32>, Vec<f32>) = (floats()?, floats()?);
        let each = inputs * height * width;
        let raw = take(outputs * each)?;
        let weights = raw.iter().enumerate().map(|(i, b)| *b as i8 as f32 * scales[i / each]).collect();
        Some(Convolution { outputs, inputs, height, width, bias, weights })
    }

    /// The width stays the same; the height does if `pad`, and otherwise
    /// only whole kernels fit. `spread` is the distance between the columns
    /// a kernel looks at.
    fn run(&self, input: &Grid, pad: bool, spread: usize) -> Grid {
        let above = if pad { self.height / 2 } else { 0 };
        let height = (input.height + 2 * above + 1).saturating_sub(self.height);
        let mut out = Grid::new(self.outputs, height, input.width);
        let mut weights = self.weights.chunks_exact(self.width);
        for o in 0..self.outputs {
            for y in 0..height {
                out.row_mut(o, y).fill(self.bias[o]);
            }
            for i in 0..self.inputs {
                for ky in 0..self.height {
                    let Some(kernel) = weights.next() else { return out };
                    for y in 0..height {
                        let Some(from) = (y + ky).checked_sub(above).filter(|from| *from < input.height) else { continue };
                        for (kx, &weight) in kernel.iter().enumerate() {
                            add(out.row_mut(o, y), input.row(i, from), weight, kx * spread, self.width / 2 * spread);
                        }
                    }
                }
            }
        }
        out
    }
}

/// `out[x] += weight * input[x + ahead - behind]`, where there is such a one.
fn add(out: &mut [f32], input: &[f32], weight: f32, ahead: usize, behind: usize) {
    let out = out.get_mut(behind.saturating_sub(ahead)..).unwrap_or_default();
    let input = input.get(ahead.saturating_sub(behind)..).unwrap_or_default();
    for (out, input) in out.iter_mut().zip(input) {
        *out += weight * input;
    }
}

/// How wide a part of the picture one thread reads...
const AT_ONCE: usize = 120;
/// ...and how much more to both sides, as far as the network looks.
const AROUND: usize = 72;

/// Layers that look at the picture, each making it less high.
const PICTURE: usize = 4;

pub struct Network {
    picture: Vec<Convolution>,
    /// Those that then look along the line, further and further.
    line: Vec<Convolution>,
    last: Convolution,
}

impl Network {
    /// `None` unless `bytes` is a whole model for these inputs and classes.
    pub fn load(mut bytes: &[u8], inputs: usize, classes: usize) -> Option<Network> {
        let mut layers = Vec::new();
        while !bytes.is_empty() {
            layers.push(Convolution::load(&mut bytes)?);
        }
        let fits = layers.windows(2).all(|pair| pair[0].outputs == pair[1].inputs);
        let last = layers.pop()?;
        let line = (layers.len() >= PICTURE).then(|| layers.split_off(PICTURE))?;
        let same = line.iter().all(|layer| layer.inputs == layer.outputs);
        (fits && same && layers.first()?.inputs == inputs && last.outputs == classes).then_some(Network { picture: layers, line, last })
    }

    /// For each half of the picture's width, how likely each class is: rows
    /// are the classes, as logarithms up to a constant. Wide pictures are read
    /// in parts, all at once.
    pub fn run(&self, picture: &Grid) -> Grid {
        let starts: Vec<usize> = (0..picture.width).step_by(AT_ONCE).collect();
        let parts = in_parallel(&starts, |start| {
            let (left, right) = (start.saturating_sub(AROUND), (start + AT_ONCE + AROUND).min(picture.width));
            (*start, left, self.run_part(picture.columns(left..right)))
        });
        let mut out = Grid::new(self.last.outputs, 1, picture.width / 2);
        for (start, left, part) in parts {
            for class in 0..out.channels {
                let from = part.row(class, 0).iter().skip((start - left) / 2).take(AT_ONCE / 2);
                out.row_mut(class, 0).iter_mut().skip(start / 2).zip(from).for_each(|(out, from)| *out = *from);
            }
        }
        out
    }

    fn run_part(&self, picture: Grid) -> Grid {
        let mut x = picture;
        for (i, layer) in self.picture.iter().enumerate() {
            let lowest = i + 1 == PICTURE;
            x = layer.run(&x, !lowest, 1).relu();
            if !lowest {
                x = x.shrink(if i == 0 { 2 } else { 1 });
            }
        }
        // Now one row high.
        for (i, layer) in self.line.iter().enumerate() {
            let more = layer.run(&x, true, 1 << i).relu();
            x.data.iter_mut().zip(more.data).for_each(|(x, more)| *x += more);
        }
        self.last.run(&x, true, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_convolution_looks_at_its_neighbours() {
        let mut input = Grid::new(1, 1, 5);
        input.data = vec![0.0, 1.0, 0.0, 0.0, 2.0];
        let layer = Convolution { outputs: 1, inputs: 1, height: 1, width: 3, bias: vec![0.5], weights: vec![1.0, 10.0, 100.0] };
        assert_eq!(layer.run(&input, true, 1).data, [100.5, 10.5, 1.5, 200.5, 20.5]);
        assert_eq!(layer.run(&input, true, 4).data, [200.5, 10.5, 0.5, 0.5, 20.5]);
    }

    #[test]
    fn a_wide_picture_reads_the_same_in_parts() {
        let network = Network::load(super::super::MODEL, 5, super::super::symbols::CLASSES).unwrap();
        let mut picture = Grid::new(5, 40, 2 * AT_ONCE + 52);
        picture.data.iter_mut().enumerate().for_each(|(i, ink)| *ink = (i * i % 97) as f32 / 97.0);
        let whole = network.run_part(picture.columns(0..picture.width));
        let parts = network.run(&picture);
        assert_eq!((parts.width, parts.channels), (whole.width, whole.channels));
        assert!(whole.data.iter().zip(&parts.data).all(|(a, b)| (a - b).abs() < 0.01));
    }

    #[test]
    fn damaged_models_are_refused() {
        let model = super::super::MODEL;
        assert!(Network::load(model, 5, super::super::symbols::CLASSES).is_some());
        for bytes in [&[][..], &model[..7], &model[..model.len() / 2], &model[1..], &[255; 64]] {
            assert!(Network::load(bytes, 5, super::super::symbols::CLASSES).is_none());
        }
    }
}
