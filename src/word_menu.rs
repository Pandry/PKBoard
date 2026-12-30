//! The question before one of your own words is taken out again. It opens
//! under the strip, clear of the finger that held the word there, and only a
//! new press on "Remove" that is also released on it removes. It has no
//! Wayland code.

use tiny_skia::PixmapMut;

use crate::layout::{PAD, Rect};
use crate::render::Renderer;
use crate::theme::Palette;

const SIZE: (f32, f32) = (300.0, 84.0);
/// In the order of the cells.
const CHOICES: [&str; 2] = ["Keep", "Remove"];

pub struct WordMenu {
    word: String,
    /// Where the word was held: the strip can change under the question.
    slot: Rect,
    /// The cell pressed: a release on it picks it.
    pub armed: Option<usize>,
}

impl WordMenu {
    pub fn new(word: String, slot: Rect) -> Self {
        WordMenu { word, slot, armed: None }
    }

    /// The word to remove if `cell` was picked.
    pub fn pick(self, cell: usize) -> Option<String> {
        (CHOICES.get(cell) == Some(&"Remove")).then_some(self.word)
    }

    /// The menu's rectangle on a `size` panel, below the word in the strip,
    /// and its cells.
    pub fn place(&self, size: (f32, f32)) -> (Rect, [Rect; 2]) {
        let slot = self.slot;
        let w = SIZE.0.min(size.0 - 2.0 * PAD);
        let h = SIZE.1.min(size.1 - slot.y - slot.h - 2.0 * PAD);
        let x = (slot.x + slot.w / 2.0 - w / 2.0).min(size.0 - w - PAD).max(PAD);
        let y = slot.y + slot.h + PAD;
        let cell = |i: usize| Rect { x: x + w / 2.0 * i as f32, y: y + h / 2.0, w: w / 2.0, h: h / 2.0 }.grown(-PAD / 2.0);
        (Rect { x, y, w, h }, [cell(0), cell(1)])
    }

    /// Draw it at scale `f` where `place` says, with text `px` high.
    pub fn paint(&self, renderer: &mut Renderer, pixmap: &mut PixmapMut, p: &Palette, (rect, cells): (Rect, [Rect; 2]), f: f32, px: f32) {
        let (x, y, w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
        renderer.fill_round_rect(pixmap, x, y, w, h, 8.0 * f, p.suggestion);
        renderer.stroke_round_rect(pixmap, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 8.0 * f, 1.0 * f, p.text_dim);
        let title = format!("Remove “{}” from your words?", self.word);
        renderer.text_centered(pixmap, &title, x + w / 2.0, y + h / 4.0, w - 12.0 * f, px, p.text);
        for (i, cell) in cells.into_iter().enumerate() {
            let (x, y, w, h) = (cell.x * f, cell.y * f, cell.w * f, cell.h * f);
            let fill = if self.armed == Some(i) { p.key_pressed } else { p.key };
            renderer.fill_round_rect(pixmap, x, y, w, h, 6.0 * f, fill);
            renderer.text_centered(pixmap, CHOICES[i], x + w / 2.0, y + h / 2.0, w - 8.0 * f, px, p.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_remove_removes() {
        let slot = Rect { x: 0.0, y: 0.0, w: 9.0, h: 9.0 };
        let pick = |cell| WordMenu::new("quux".into(), slot).pick(cell);
        assert_eq!([pick(0), pick(1), pick(2)], [None, Some("quux".into()), None]);
    }

    #[test]
    fn it_opens_clear_of_the_word_and_on_the_panel() {
        for (x, size) in [(0.0, (936.0, 343.0)), (400.0, (936.0, 343.0)), (900.0, (936.0, 343.0)), (100.0, (420.0, 170.0))] {
            let slot = Rect { x, y: 8.0, w: 36.0, h: 30.0 };
            let (rect, cells) = WordMenu::new("quux".into(), slot).place(size);
            assert!(rect.y > slot.y + slot.h && rect.x >= 0.0 && rect.x + rect.w <= size.0 && rect.y + rect.h <= size.1, "{rect:?}");
            for cell in cells {
                assert!(cell.x >= rect.x && cell.y >= rect.y && cell.x + cell.w <= rect.x + rect.w && cell.y + cell.h <= rect.y + rect.h);
                assert!(cell.h > 25.0 && cell.w > 60.0);
            }
        }
    }
}
