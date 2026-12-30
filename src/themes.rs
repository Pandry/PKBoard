//! Which themes there are, and the one in use: the built-in ones, the user's
//! theme files, and the desktop's colours. What a file says is up to
//! `theme_file`; the drawing only ever sees the palette.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::theme::{BUILT_IN, DARK, Palette, built_in};
use crate::theme_file::{self, ThemeFile};

const SYSTEM_COLORS: &str = "system-colors";
/// Was the light/dark-following theme, removed in 0.2.7. The colour scheme
/// theme also follows the desktop, so it takes its place.
const OLD_SYSTEM: &str = "system";

/// The example is under 2 KB; anything near this isn't a theme.
const MAX_FILE_BYTES: u64 = 64 << 10;
/// The most files the settings page lists. Any file still works by its name.
const MAX_LISTED: usize = 100;
/// The most bad lines to log for one file.
const MAX_COMPLAINTS: usize = 10;

/// Where a theme's colours come from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Fixed(Palette),
    /// The desktop's KDE colour scheme (dark/light by preference without one).
    SystemColors,
}

/// A theme to choose from.
#[derive(Debug, PartialEq)]
pub struct Entry {
    /// As the config file spells it.
    pub value: String,
    /// The name for people.
    pub title: String,
}

/// The theme in use. It is loaded by name, and again when its file changes.
pub struct CurrentTheme {
    folders: Vec<PathBuf>,
    look: Look,
    stamp: Stamp,
    /// The last check found the file empty, and let it be.
    empty: bool,
}

/// What tells one state of a theme's files from another: for each folder, the
/// file's state if it has one.
type Stamp = Vec<Option<FileState>>;

#[derive(Clone, Copy, PartialEq)]
struct FileState {
    modified: (i64, i64),
    /// Also moves when the file is made readable or unreadable.
    changed: (i64, i64),
    size: u64,
    number: u64,
}

impl CurrentTheme {
    pub fn new(name: &str) -> Self {
        Self::in_folders(folders(), name)
    }

    fn in_folders(folders: Vec<PathBuf>, name: &str) -> Self {
        let mut theme = CurrentTheme { folders, look: Look::Fixed(DARK), stamp: Stamp::new(), empty: false };
        theme.load(name);
        theme
    }

    pub fn look(&self) -> Look {
        self.look
    }

    /// Switch to the theme called `name`: dark if there is none, as when its
    /// file is gone. The config keeps the name, for when the file is back.
    pub fn load(&mut self, name: &str) {
        self.stamp = stamp(&self.folders, name);
        self.empty = false;
        self.look = find(&self.folders, name).unwrap_or_else(|| {
            eprintln!("nebulakeys: no usable theme called {name:?}; using dark");
            Look::Fixed(DARK)
        });
    }

    /// Load the theme again if its file changed. True if it looks different now.
    pub fn refresh(&mut self, name: &str) -> bool {
        let now = stamp(&self.folders, name);
        if now == self.stamp {
            return false;
        }
        // Many editors empty a file before they write it. Give them until the
        // next check, so that a save doesn't flash the base's colours.
        let empty = now.iter().flatten().next().is_some_and(|file| file.size == 0);
        if empty && !std::mem::replace(&mut self.empty, true) {
            return false;
        }
        let before = self.look;
        self.load(name);
        self.look != before
    }
}

/// Every theme there is, for the settings page: the built-in ones, the
/// desktop's colours, then the files.
pub fn list() -> Vec<Entry> {
    list_in(&folders())
}

/// The user's themes folder, made if need be. An empty one gets an example.
pub fn prepare_folder() -> std::io::Result<PathBuf> {
    let folder = user_folder();
    prepare(&folder)?;
    Ok(folder)
}

fn user_folder() -> PathBuf {
    crate::config::config_dir().join("themes")
}

/// Where theme files are. The first folder with a name wins. The login screen
/// has no user's files.
fn folders() -> Vec<PathBuf> {
    let user = (!crate::config::greeter()).then(user_folder);
    user.into_iter().chain(crate::config::system_data_dirs().map(|dir| dir.join("themes"))).collect()
}

/// Whether `name` can be a theme file's: just a name, never a path.
fn is_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name.trim() == name
        && !name.starts_with('.')
        && !name.contains(|c: char| c == '/' || c.is_control())
        && ![SYSTEM_COLORS, OLD_SYSTEM].contains(&name)
}

fn path_in(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.theme"))
}

fn stamp(folders: &[PathBuf], name: &str) -> Stamp {
    if !is_file_name(name) {
        return Stamp::new();
    }
    let of = |folder: &PathBuf| {
        let m = fs::metadata(path_in(folder, name)).ok()?;
        Some(FileState { modified: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()), size: m.len(), number: m.ino() })
    };
    folders.iter().map(of).collect()
}

fn find(folders: &[PathBuf], name: &str) -> Option<Look> {
    if name == SYSTEM_COLORS || name == OLD_SYSTEM {
        return Some(Look::SystemColors);
    }
    let file = read_theme(folders, name, |message| eprintln!("nebulakeys: {message}"));
    file.map(|file| file.palette).or_else(|| built_in(name).map(|theme| theme.palette)).map(Look::Fixed)
}

/// The theme file called `name`, if there is one that can be read. One named
/// as a built-in theme adjusts that theme, so it builds on it.
fn read_theme(folders: &[PathBuf], name: &str, mut log: impl FnMut(String)) -> Option<ThemeFile> {
    if !is_file_name(name) {
        return None;
    }
    let path = folders.iter().map(|folder| path_in(folder, name)).find(|path| path.exists())?;
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(err) => {
            log(format!("{}: {err}", path.display()));
            return None;
        }
    };
    let base = built_in(name).map_or(DARK, |theme| theme.palette);
    let mut complaints = 0;
    let file = theme_file::parse(&text, base, |line, problem| {
        complaints += 1;
        if complaints <= MAX_COMPLAINTS {
            log(format!("{}:{line}: {problem}", path.display()));
        }
    });
    if complaints > MAX_COMPLAINTS {
        log(format!("{}: {} more lines like that", path.display(), complaints - MAX_COMPLAINTS));
    }
    Some(file)
}

fn read_text(path: &Path) -> std::io::Result<String> {
    // Opening a pipe would wait for someone to write to it.
    if !fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(std::io::Error::other("too big for a theme"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn list_in(folders: &[PathBuf]) -> Vec<Entry> {
    // Problems are for the log of the keyboard that uses the file.
    let title = |name: &str| read_theme(folders, name, |_| {}).map(|file| file.title);
    let mut entries: Vec<Entry> = BUILT_IN
        .iter()
        .map(|theme| Entry { value: theme.name.to_string(), title: title(theme.name).flatten().unwrap_or_else(|| theme.title.to_string()) })
        .collect();
    entries.push(Entry { value: SYSTEM_COLORS.to_string(), title: "Match system theme".to_string() });
    for name in file_names(folders).into_iter().filter(|name| built_in(name).is_none()).take(MAX_LISTED) {
        let Some(title) = title(&name) else { continue };
        let mut title = title.unwrap_or_else(|| name.clone());
        if entries.iter().any(|entry| entry.title == title) {
            title = format!("{title} ({name})");
        }
        entries.push(Entry { value: name, title });
    }
    entries
}

fn file_names(folders: &[PathBuf]) -> BTreeSet<String> {
    folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.strip_suffix(".theme").map(str::to_string))
        .filter(|name| is_file_name(name))
        .collect()
}

fn prepare(folder: &Path) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    if fs::read_dir(folder)?.next().is_none() {
        // `create_new`: never over a file that is there after all.
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path_in(folder, "example"))?;
        file.write_all(theme_file::example().as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Rgba;
    use crate::theme::LIGHT;

    const RED: Rgba = Rgba(255, 0, 0, 255);

    /// Two folders of a test's own, the user's and a system one, gone after it.
    struct Folders(PathBuf);

    impl Folders {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!("nebulakeys-themes-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for name in ["user", "system"] {
                fs::create_dir_all(root.join(name)).unwrap();
            }
            Folders(root)
        }

        fn all(&self) -> Vec<PathBuf> {
            vec![self.0.join("user"), self.0.join("missing"), self.0.join("system")]
        }

        fn write(&self, file: &str, text: impl AsRef<[u8]>) {
            fs::write(self.0.join(file), text).unwrap();
        }
    }

    impl Drop for Folders {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn panel(look: Option<Look>) -> Option<Rgba> {
        match look? {
            Look::Fixed(palette) => Some(palette.bg),
            Look::SystemColors => None,
        }
    }

    #[test]
    fn built_in_names_and_the_desktops() {
        for theme in BUILT_IN {
            assert_eq!(find(&[], theme.name), Some(Look::Fixed(theme.palette)));
        }
        assert_eq!(find(&[], "system-colors"), Some(Look::SystemColors));
        assert_eq!(find(&[], "system"), Some(Look::SystemColors));
        assert_eq!(find(&[], "no-such-theme"), None);
    }

    #[test]
    fn the_users_file_comes_before_the_systems() {
        let folders = Folders::new("order");
        folders.write("system/mine.theme", "panel = #0000ff");
        assert_eq!(panel(find(&folders.all(), "mine")), Some(Rgba(0, 0, 255, 255)));
        folders.write("user/mine.theme", "panel = #ff0000");
        assert_eq!(panel(find(&folders.all(), "mine")), Some(RED));
    }

    #[test]
    fn a_file_named_as_a_built_in_adjusts_it() {
        let folders = Folders::new("adjust");
        folders.write("user/light.theme", "panel = #ffffff");
        let white = Rgba(255, 255, 255, 255);
        assert_eq!(find(&folders.all(), "light"), Some(Look::Fixed(Palette { bg: white, ..LIGHT })));
        // One that can't be read leaves the built-in theme.
        folders.write("user/light.theme", vec![b'#'; MAX_FILE_BYTES as usize + 1]);
        assert_eq!(find(&folders.all(), "light"), Some(Look::Fixed(LIGHT)));
        // The desktop's colours are not a palette to adjust.
        folders.write("user/system-colors.theme", "panel = #ff0000");
        assert_eq!(find(&folders.all(), "system-colors"), Some(Look::SystemColors));
        assert_eq!(list_in(&folders.all()).len(), BUILT_IN.len() + 1);
    }

    #[test]
    fn names_are_never_paths() {
        let folders = Folders::new("paths");
        folders.write("secret.theme", "panel = #ff0000");
        let absolute = folders.0.join("secret").display().to_string();
        for name in ["../secret", "user/../../secret", absolute.as_str(), "", ".", "..", ".hidden", " mine", "a\nb", "a\0b"] {
            assert!(!is_file_name(name), "{name:?}");
            assert_eq!(find(&folders.all(), name), None, "{name:?}");
        }
        assert!(!is_file_name(&"x".repeat(101)));
        folders.write("user/Così è, 2.0.theme", "panel = #ff0000");
        assert_eq!(panel(find(&folders.all(), "Così è, 2.0")), Some(RED));
    }

    #[test]
    fn what_is_no_theme_file_is_no_theme() {
        let folders = Folders::new("odd");
        let huge = format!("panel = #ff0000\n{}", "# padding\n".repeat(10_000));
        folders.write("user/huge.theme", huge);
        fs::create_dir(folders.0.join("user/folder.theme")).unwrap();
        for name in ["huge", "folder"] {
            assert_eq!(find(&folders.all(), name), None, "{name}");
        }
        assert_eq!(list_in(&folders.all()).len(), BUILT_IN.len() + 1);
        // Bytes that aren't text spoil their own line only.
        folders.write("user/bytes.theme", b"key = \xff\xfe\npanel = #ff0000\n");
        assert_eq!(panel(find(&folders.all(), "bytes")), Some(RED));
    }

    #[test]
    fn complaints_name_the_file_and_line_and_end() {
        let folders = Folders::new("log");
        folders.write("user/bad.theme", "panel = #ff0000\nkey = blue\n");
        let mut log = Vec::new();
        read_theme(&folders.all(), "bad", |message| log.push(message));
        assert_eq!(log.len(), 1);
        assert!(log[0].contains("user/bad.theme:2: "), "{log:?}");
        folders.write("user/bad.theme", "?\n".repeat(5000));
        log.clear();
        read_theme(&folders.all(), "bad", |message| log.push(message));
        assert_eq!(log.len(), MAX_COMPLAINTS + 1);
    }

    #[test]
    fn a_changed_file_shows_and_a_removed_one_comes_back() {
        let folders = Folders::new("refresh");
        let mut theme = CurrentTheme::in_folders(folders.all(), "mine");
        assert_eq!(theme.look(), Look::Fixed(DARK));
        assert!(!theme.refresh("mine"));
        folders.write("user/mine.theme", "panel = #ff0000");
        assert!(theme.refresh("mine"));
        assert_eq!(panel(Some(theme.look())), Some(RED));
        // A change of its comments only changes nothing.
        folders.write("user/mine.theme", "panel = #ff0000 # red");
        assert!(!theme.refresh("mine"));
        fs::remove_file(folders.0.join("user/mine.theme")).unwrap();
        assert!(theme.refresh("mine"));
        assert_eq!(theme.look(), Look::Fixed(DARK));
        folders.write("system/mine.theme", "panel = #ff0000");
        assert!(theme.refresh("mine"));
        assert_eq!(panel(Some(theme.look())), Some(RED));
    }

    #[test]
    fn an_empty_file_counts_only_on_the_second_look() {
        let folders = Folders::new("empty");
        folders.write("user/mine.theme", "panel = #ff0000");
        let mut theme = CurrentTheme::in_folders(folders.all(), "mine");
        // An editor in the middle of saving.
        for text in ["panel = #00ff00 # green", "panel = #ff0000"] {
            folders.write("user/mine.theme", "");
            assert!(!theme.refresh("mine"));
            folders.write("user/mine.theme", text);
            assert!(theme.refresh("mine"));
        }
        assert_eq!(panel(Some(theme.look())), Some(RED));
        folders.write("user/mine.theme", "");
        assert!(!theme.refresh("mine"));
        assert!(theme.refresh("mine"));
        assert_eq!(theme.look(), Look::Fixed(DARK));
    }

    #[test]
    fn small_changes_of_a_file_are_noticed() {
        let folders = Folders::new("stamp");
        let path = folders.0.join("user/mine.theme");
        folders.write("user/mine.theme", "panel = #ff0000");
        let mut theme = CurrentTheme::in_folders(folders.all(), "mine");
        // The clock behind a file's times ticks every few milliseconds.
        let tick = || std::thread::sleep(std::time::Duration::from_millis(30));
        // The same length.
        tick();
        folders.write("user/mine.theme", "panel = #00ff00");
        assert!(theme.refresh("mine"));
        // Its permissions only: neither its time nor its size. (As root it can
        // still be read, so look at the stamp.)
        let before = stamp(&folders.all(), "mine");
        tick();
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
        assert!(stamp(&folders.all(), "mine") != before);
    }

    #[test]
    fn a_pipe_is_no_theme_and_nobody_waits_for_it() {
        let folders = Folders::new("pipe");
        let made = std::process::Command::new("mkfifo").arg(folders.0.join("user/pipe.theme")).status();
        assert!(made.unwrap().success());
        std::os::unix::fs::symlink("/dev/zero", folders.0.join("user/zero.theme")).unwrap();
        let (done, wait) = std::sync::mpsc::channel();
        let all = folders.all();
        std::thread::spawn(move || {
            let _ = done.send((find(&all, "pipe"), find(&all, "zero"), list_in(&all).len()));
        });
        let found = wait.recv_timeout(std::time::Duration::from_secs(5));
        assert_eq!(found, Ok((None, None, BUILT_IN.len() + 1)));
    }

    #[test]
    fn the_list_has_files_after_the_built_ins() {
        let folders = Folders::new("list");
        folders.write("user/b.theme", "name = Ocean");
        folders.write("user/a.theme", "");
        folders.write("system/b.theme", "name = Hidden by the user's");
        folders.write("system/c.theme", "name = Ocean");
        folders.write("user/dark.theme", "name = Darker");
        folders.write("user/notes.txt", "");
        let list = list_in(&folders.all());
        let pairs: Vec<_> = list.iter().map(|entry| (entry.value.as_str(), entry.title.as_str())).collect();
        assert_eq!(pairs[0], ("dark", "Darker"));
        assert_eq!(pairs[1], ("light", "Light"));
        assert_eq!(pairs[BUILT_IN.len()], ("system-colors", "Match system theme"));
        assert_eq!(pairs[BUILT_IN.len() + 1..], [("a", "a"), ("b", "Ocean"), ("c", "Ocean (c)")]);
        for i in 0..150 {
            folders.write(&format!("user/many{i}.theme"), "");
        }
        assert_eq!(list_in(&folders.all()).len(), BUILT_IN.len() + 1 + MAX_LISTED);
    }

    #[test]
    fn the_example_goes_only_into_an_empty_folder() {
        let folders = Folders::new("example");
        let folder = folders.0.join("new/themes");
        prepare(&folder).unwrap();
        assert_eq!(find(std::slice::from_ref(&folder), "example"), Some(Look::Fixed(DARK)));
        // The user's own file stays, and so does a folder without the example.
        fs::write(folder.join("example.theme"), "panel = #ff0000").unwrap();
        prepare(&folder).unwrap();
        assert_eq!(panel(find(std::slice::from_ref(&folder), "example")), Some(RED));
        fs::rename(folder.join("example.theme"), folder.join("mine.theme")).unwrap();
        prepare(&folder).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    }
}
