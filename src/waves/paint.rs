//! Paints the waves, pixel by pixel. The picture is small and is stretched on
//! the screen, which also softens it.

use super::shape::{LAYERS, Motion};
use crate::render::Rgba;

/// How much of what is below a wave it hides: at its middle, and at its edge.
const THIN: f32 = 0.24;
const DENSE: f32 = 0.78;
/// How many pixels an edge takes to fade: a hard one shows steps when the
/// picture is stretched.
const SOFT: f32 = 2.0;
/// How far around the ring of colours the waves go from left to right, and
/// each from the one before. Colours far apart would mix to grey.
const ACROSS: f32 = 0.75;
const APART: f32 = 0.1;
/// The highest wave, as a part of the room above and below the middle: about
/// as far as the strip and the bottom row, which hide it.
const ROOM: f32 = 0.74;

/// Paint a picture `width` pixels wide into `canvas` (Argb8888, premultiplied):
/// the panel's colour with the waves on it. `part` says which part of them:
/// where it starts and how wide it is, 1 being all.
pub fn paint(canvas: &mut [u8], width: usize, panel: Rgba, colours: &[Rgba], motion: &Motion, part: (f32, f32)) {
    let pixels = canvas.as_chunks_mut::<4>().0;
    if width == 0 || pixels.len() < width {
        return;
    }
    let height = pixels.len() / width;
    let middle = height as f32 / 2.0;
    let below = mix_ready(panel);
    for x in 0..width {
        let across = part.0 + part.1 * (x as f32 + 0.5) / width as f32;
        let layers: [_; LAYERS] = std::array::from_fn(|layer| {
            let (up, down) = motion.reach(layer, across);
            let place = across * ACROSS + layer as f32 * APART;
            (up * middle * ROOM, down * middle * ROOM, colour_at(colours, place))
        });
        for (y, pixel) in pixels.iter_mut().skip(x).step_by(width).take(height).enumerate() {
            let from_middle = y as f32 + 0.5 - middle;
            let mut colour = below;
            for (up, down, [r, g, b]) in layers {
                let (reach, away) = (if from_middle < 0.0 { up } else { down }, from_middle.abs());
                let inside = ((reach - away) / SOFT + 0.5).clamp(0.0, 1.0);
                if inside > 0.0 {
                    let edge = (away / reach.max(1.0)).min(1.0);
                    let alpha = inside * (THIN + (DENSE - THIN) * edge * edge * edge);
                    for (part, new) in colour.iter_mut().zip([b, g, r, 255.0]) {
                        *part += (new - *part) * alpha;
                    }
                }
            }
            *pixel = colour.map(|part| part.round() as u8);
        }
    }
}

/// Blue, green, red and alpha, premultiplied.
fn mix_ready(Rgba(r, g, b, alpha): Rgba) -> [f32; 4] {
    let part = |c: u8| f32::from(c) * f32::from(alpha) / 255.0;
    [part(b), part(g), part(r), f32::from(alpha)]
}

/// The colour at `place` of a ring of `colours`; 1 is once around.
fn colour_at(colours: &[Rgba], place: f32) -> [f32; 3] {
    let parts = |colour: Rgba| [colour.0, colour.1, colour.2].map(f32::from);
    let at = place.rem_euclid(1.0) * colours.len() as f32;
    let (Some(&from), Some(&to)) = (colours.get(at as usize % colours.len().max(1)), colours.get((at as usize + 1) % colours.len().max(1)))
    else {
        return [255.0; 3];
    };
    let (from, to) = (parts(from), parts(to));
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * at.fract())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: Rgba = Rgba(10, 20, 30, 255);
    const RED: Rgba = Rgba(255, 0, 0, 255);
    const BLUE: Rgba = Rgba(0, 0, 255, 255);

    fn picture(level: u8, panel: Rgba, colours: &[Rgba]) -> Vec<[u8; 4]> {
        let mut motion = Motion::new(false);
        for _ in 0..30 {
            motion.hear(&[level; 5]);
            motion.step(0.033);
        }
        let mut canvas = vec![7; 80 * 30 * 4];
        paint(&mut canvas, 80, panel, colours, &motion, (0.0, 1.0));
        canvas.as_chunks().0.to_vec()
    }

    fn changed(picture: &[[u8; 4]]) -> usize {
        picture.iter().filter(|pixel| **pixel != [30, 20, 10, 255]).count()
    }

    #[test]
    fn louder_covers_more() {
        let of = |level| changed(&picture(level, PANEL, &[RED, BLUE]));
        // Silence is a thin line at most.
        assert!(of(0) <= 320, "{}", of(0));
        assert!(of(30) > of(0) && of(90) > of(30) * 3 / 2, "{} {} {}", of(0), of(30), of(90));
    }

    #[test]
    fn a_panel_can_be_see_through() {
        let picture = picture(0, Rgba(100, 200, 50, 128), &[RED]);
        assert_eq!(picture[0], [25, 100, 50, 128]);
        assert!(picture.iter().all(|[b, g, r, a]| b.max(g).max(r) <= a), "not premultiplied");
    }

    #[test]
    fn colours_go_around() {
        assert_eq!(colour_at(&[RED, BLUE], 0.0), [255.0, 0.0, 0.0]);
        assert_eq!(colour_at(&[RED, BLUE], 0.25), [127.5, 0.0, 127.5]);
        assert_eq!(colour_at(&[RED, BLUE], 0.75), colour_at(&[RED, BLUE], -0.25));
        assert_eq!(colour_at(&[RED], 0.9), [255.0, 0.0, 0.0]);
        assert_eq!(colour_at(&[], 0.9), [255.0; 3]);
    }

    #[test]
    fn no_size_is_too_small() {
        let motion = Motion::new(false);
        paint(&mut [], 0, PANEL, &[RED], &motion, (0.0, 1.0));
        paint(&mut [0; 4], 1, PANEL, &[RED], &motion, (0.0, 1.0));
        paint(&mut [0; 4], 9, PANEL, &[RED], &motion, (0.0, 1.0));
    }
}
