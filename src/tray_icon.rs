//! The tray icon's two drawings: a keyboard, and the same one struck through
//! while it doesn't open by itself.
//!
//! They are the program's own. Breeze's input-keyboard-virtual-off looks just
//! like another keyboard, and Plasma's tray leaves out the mark that a program
//! asks for on top of an icon from the theme. As SVG files with KDE's color
//! classes they get the panel's text color, light or dark.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use resvg::usvg;
use tiny_skia::{Pixmap, Transform};

const ON: &str = include_str!("../assets/tray/on.svg");
const OFF: &str = include_str!("../assets/tray/off.svg");

pub struct TrayIcon {
    /// The files, unless they couldn't be written.
    on: Option<PathBuf>,
    off: Option<PathBuf>,
}

impl TrayIcon {
    pub fn new() -> Self {
        let dir = crate::ipc::runtime_dir(crate::config::data_dir());
        TrayIcon { on: write(&dir, "on", ON), off: write(&dir, "off", OFF) }
    }

    /// The path of the file, which hosts take as a name too.
    pub fn name(&self, off: bool) -> String {
        let file = if off { &self.off } else { &self.on };
        file.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// For hosts that can't use the file. Gray, to be seen on any panel.
    pub fn pixmaps(&self, off: bool) -> Vec<ksni::Icon> {
        [16, 22, 32, 48].into_iter().filter_map(|px| draw(if off { OFF } else { ON }, px)).map(argb).collect()
    }
}

/// Plasma keeps the picture of a path it has seen, also when we restart, so
/// another drawing needs another name.
fn write(dir: &Path, state: &str, svg: &str) -> Option<PathBuf> {
    let mut hasher = DefaultHasher::new();
    svg.hash(&mut hasher);
    let path = dir.join(format!("pkboard-{state}-{:016x}.svg", hasher.finish()));
    match crate::config::write_atomic(&path, svg) {
        Ok(()) => Some(path),
        Err(err) => {
            eprintln!("pkboard: could not write the tray icon {} ({err})", path.display());
            None
        }
    }
}

fn draw(svg: &str, px: u32) -> Option<Pixmap> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pixmap = Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width();
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(pixmap)
}

fn argb(pixmap: Pixmap) -> ksni::Icon {
    let data = pixmap.pixels().iter().map(|p| p.demultiply()).flat_map(|c| [c.alpha(), c.red(), c.green(), c.blue()]).collect();
    ksni::Icon { width: pixmap.width() as i32, height: pixmap.height() as i32, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also at the smallest size of a panel's icons.
    #[test]
    fn off_is_clearly_another_drawing() {
        for px in [16, 22, 32] {
            let [on, off] = [ON, OFF].map(|svg| argb(draw(svg, px).unwrap()));
            assert_eq!(on.data.len(), (px * px * 4) as usize);
            let alphas = |icon: &ksni::Icon| icon.data.iter().step_by(4).map(|&a| i32::from(a)).collect::<Vec<_>>();
            let differ = alphas(&on).iter().zip(alphas(&off)).filter(|(a, b)| (**a - b).abs() > 80).count();
            assert!(differ > (px * px / 6) as usize, "{differ} of {} pixels at {px}", px * px);
        }
    }

    #[test]
    fn the_panel_can_color_them() {
        for svg in [ON, OFF] {
            assert!(svg.contains(r#"id="current-color-scheme""#));
            assert_eq!(svg.matches("<path").count(), svg.matches(r#"class="ColorScheme-Text""#).count());
        }
    }
}
