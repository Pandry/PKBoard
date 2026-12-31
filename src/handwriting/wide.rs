//! The network's inner loops, built twice: once for processors with AVX2, that
//! add eight numbers at a time. Both ways give the very same numbers, as each
//! sum is added up in the same order.

/// Do `work` with AVX2 if this processor has it. Only what is inlined into
/// `work` gains from that.
#[inline(always)]
pub fn widely<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2")]
        fn with_avx2<T>(work: impl FnOnce() -> T) -> T {
            work()
        }
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has what `with_avx2` needs, which is all
            // that makes calling it unsafe.
            return unsafe { with_avx2(work) };
        }
    }
    work()
}

/// `out[x] += sum over k of kernel[k] * input[x + k * spread]`. `input` is
/// longer than `out` by as far as the kernel looks.
#[inline(always)]
pub fn gather(out: &mut [f32], input: &[f32], kernel: &[f32], spread: usize) {
    match kernel.len() {
        1 => gather_with::<1>(out, input, kernel, spread),
        3 => gather_with::<3>(out, input, kernel, spread),
        5 => gather_with::<5>(out, input, kernel, spread),
        // The network has no others.
        _ => kernel.iter().enumerate().for_each(|(k, weight)| gather_with::<1>(out, &input[k * spread..], &[*weight], 1)),
    }
}

#[inline(always)]
fn gather_with<const K: usize>(out: &mut [f32], input: &[f32], kernel: &[f32], spread: usize) {
    let n = out.len();
    let rows: [&[f32]; K] = std::array::from_fn(|k| &input[k * spread..][..n]);
    let kernel: [f32; K] = std::array::from_fn(|k| kernel[k]);
    for x in 0..n {
        let mut sum = out[x];
        for k in 0..K {
            sum += kernel[k] * rows[k][x];
        }
        out[x] = sum;
    }
}

/// The other way round: `change[k] += sum over x of back[x] * input[x + k * spread]`.
#[inline(always)]
pub fn compare(back: &[f32], input: &[f32], change: &mut [f32], spread: usize) {
    const AT_ONCE: usize = 8;
    let (back_parts, back_rest) = back.as_chunks::<AT_ONCE>();
    for (k, change) in change.iter_mut().enumerate() {
        let (input_parts, input_rest) = input[k * spread..][..back.len()].as_chunks::<AT_ONCE>();
        let mut sums = [0.0f32; AT_ONCE];
        for (b, i) in back_parts.iter().zip(input_parts) {
            for l in 0..AT_ONCE {
                sums[l] += b[l] * i[l];
            }
        }
        *change += sums.iter().sum::<f32>() + back_rest.iter().zip(input_rest).map(|(b, i)| b * i).sum::<f32>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kernel_looks_where_it_should() {
        let input: Vec<f32> = (0..40).map(|i| (i * i % 11) as f32).collect();
        for (size, spread) in [(1, 1), (2, 3), (3, 1), (5, 1), (5, 8)] {
            let kernel: Vec<f32> = (1..=size).map(|k| k as f32).collect();
            let n = input.len() - (size - 1) * spread;
            let (mut out, mut change) = (vec![1.0; n], vec![1.0; size]);
            gather(&mut out, &input, &kernel, spread);
            compare(&input[..n], &input, &mut change, spread);
            for x in 0..n {
                assert_eq!(out[x], 1.0 + (0..size).map(|k| kernel[k] * input[x + k * spread]).sum::<f32>());
            }
            for k in 0..size {
                assert_eq!(change[k], 1.0 + (0..n).map(|x| input[x] * input[x + k * spread]).sum::<f32>());
            }
        }
    }
}
