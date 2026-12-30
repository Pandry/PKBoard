//! The menu that chooses the languages, on the keyboard itself: "Automatic"
//! and every language with words, any number of them ticked. It stays open
//! while languages are ticked. It has no Wayland code.

use tiny_skia::PixmapMut;

use crate::language::Language;
use crate::language_choice::AUTOMATIC;
use crate::layout::{PAD, Rect};
use crate::render::Renderer;
use crate::theme::Palette;

const CELL_W: f32 = 130.0;
/// Cells are as high as the key, within what a finger hits and a screen has.
const CELL_H: (f32, f32) = (26.0, 40.0);

pub struct LanguageMenu {
    /// The languages in use now, by our choice or automatically.
    in_use: Vec<Language>,
    automatic: bool,
    /// The cells after "Automatic".
    languages: Vec<Language>,
    /// The cell pressed: a release on it picks it.
    pub armed: Option<usize>,
}

impl LanguageMenu {
    /// `setting` is the `languages` setting, `available` what has words.
    pub fn new(setting: &str, in_use: &[Language], available: impl Iterator<Item = Language>) -> Self {
        // One in use keeps its region: Brazilian Portuguese stays that.
        let known = |language: Language| in_use.iter().copied().find(|used| used.code == language.code).unwrap_or(language);
        let mut languages: Vec<Language> = available.map(known).collect();
        languages.sort_by_key(Language::name);
        LanguageMenu { in_use: in_use.to_vec(), automatic: setting == AUTOMATIC, languages, armed: None }
    }

    /// The `languages` setting after picking `cell`. The first pick keeps all
    /// that Automatic found, as nobody means to lose them by it. Taking the
    /// last tick away means Automatic, as something has to be suggested.
    pub fn pick(&self, cell: usize) -> String {
        let Some(&picked) = cell.checked_sub(1).and_then(|i| self.languages.get(i)) else { return AUTOMATIC.into() };
        let mut chosen = self.in_use.clone();
        if !chosen.contains(&picked) {
            chosen.push(picked);
        } else if !self.automatic {
            chosen.retain(|language| *language != picked);
        }
        if chosen.is_empty() {
            return AUTOMATIC.into();
        }
        chosen.iter().map(Language::locale).collect::<Vec<_>>().join(",")
    }

    /// The menu's rectangle on a `size` panel, above `key` where there is
    /// room, and its cells, in as many columns as it takes.
    pub fn place(&self, key: Rect, size: (f32, f32)) -> (Rect, Vec<Rect>) {
        let count = self.languages.len() + 1;
        let cell_h = key.h.clamp(CELL_H.0, CELL_H.1);
        let rows = (((size.1 - 4.0 * PAD) / cell_h) as usize).clamp(1, count);
        let columns = count.div_ceil(rows);
        let cell_w = CELL_W.min((size.0 - 4.0 * PAD) / columns as f32);
        let (w, h) = (cell_w * columns as f32 + PAD, cell_h * rows as f32 + PAD);
        let x = (key.x + key.w / 2.0 - w / 2.0).min(size.0 - w - PAD).max(PAD);
        let y = (key.y - h - PAD / 2.0).min(size.1 - h - PAD).max(PAD);
        let cell = |i: usize| Rect {
            x: x + PAD / 2.0 + cell_w * (i / rows) as f32,
            y: y + PAD / 2.0 + cell_h * (i % rows) as f32,
            w: cell_w,
            h: cell_h,
        };
        (Rect { x, y, w, h }, (0..count).map(cell).collect())
    }

    /// Draw it at scale `f` where `place` says, with text `px` high. Ticked
    /// cells are filled; what "Automatic" found has a ring.
    pub fn paint(&self, renderer: &mut Renderer, pixmap: &mut PixmapMut, p: &Palette, (rect, cells): (Rect, Vec<Rect>), f: f32, px: f32) {
        let (x, y, w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
        renderer.fill_round_rect(pixmap, x, y, w, h, 8.0 * f, p.suggestion);
        renderer.stroke_round_rect(pixmap, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 8.0 * f, 1.0 * f, p.text_dim);
        for (i, cell) in cells.into_iter().enumerate() {
            let cell = cell.grown(-1.5);
            let (x, y, w, h) = (cell.x * f, cell.y * f, cell.w * f, cell.h * f);
            let language = i.checked_sub(1).and_then(|i| self.languages.get(i));
            let used = language.is_none_or(|language| self.in_use.contains(language));
            let ticked = used && self.automatic == language.is_none();
            if self.armed == Some(i) {
                renderer.fill_round_rect(pixmap, x, y, w, h, 6.0 * f, p.key_pressed);
            } else if ticked {
                renderer.fill_round_rect(pixmap, x, y, w, h, 6.0 * f, p.accent);
            } else if used && language.is_some() {
                renderer.stroke_round_rect(pixmap, x + f, y + f, w - 2.0 * f, h - 2.0 * f, 6.0 * f, 2.0 * f, p.accent);
            }
            let name = language.map_or("Automatic", Language::name);
            let color = if ticked && self.armed != Some(i) { p.on_accent } else { p.text };
            renderer.text_centered(pixmap, name, x + w / 2.0, y + h / 2.0, w - 8.0 * f, px, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn languages(codes: &str) -> Vec<Language> {
        codes.split(',').filter_map(Language::of_locale).collect()
    }

    #[test]
    fn picking_ticks_and_unticks() {
        let menu = |setting: &str, in_use: &str| LanguageMenu::new(setting, &languages(in_use), languages("en,de,it").into_iter());
        // By name: Automatic, English, German, Italian.
        // The first pick keeps what Automatic found: a ring isn't a tick yet.
        let auto = menu(AUTOMATIC, "en,it");
        assert_eq!([0, 1, 2, 3, 9].map(|cell| auto.pick(cell)), ["auto", "en_US,it_IT", "en_US,it_IT,de_DE", "en_US,it_IT", "auto"]);
        let both = menu("en,it", "en,it");
        assert_eq!([0, 1, 2, 3].map(|cell| both.pick(cell)), ["auto", "it_IT", "en_US,it_IT,de_DE", "en_US"]);
        assert_eq!(menu("en", "en").pick(1), "auto");
    }

    #[test]
    fn a_region_in_use_is_kept() {
        let menu = LanguageMenu::new(AUTOMATIC, &languages("pt_BR"), languages("en,pt").into_iter());
        assert_eq!([1, 2].map(|cell| menu.pick(cell)), ["pt_BR,en_US", "pt_BR"]);
    }

    #[test]
    fn every_cell_fits_on_the_panel() {
        let key = Rect { x: 200.0, y: 300.0, w: 50.0, h: 40.0 };
        for (count, size) in [(2, (936.0, 343.0)), (99, (936.0, 343.0)), (99, (420.0, 170.0)), (1, (420.0, 170.0))] {
            let menu = LanguageMenu::new(AUTOMATIC, &[], Language::all().take(count));
            let (rect, cells) = menu.place(key, size);
            assert_eq!(cells.len(), count.min(Language::all().count()) + 1);
            assert!(rect.x >= 0.0 && rect.y >= 0.0 && rect.x + rect.w <= size.0 && rect.y + rect.h <= size.1, "{rect:?} on {size:?}");
            let inside = |c: &Rect| c.x >= rect.x && c.y >= rect.y && c.x + c.w <= rect.x + rect.w && c.y + c.h <= rect.y + rect.h;
            assert!(cells.iter().all(inside));
        }
    }
}
