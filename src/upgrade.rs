//! Takes over from NebulaKeys, as this program was called before: ends a copy
//! that still runs, and moves the user's settings, themes and words to where
//! PKBoard keeps them.
//!
//! The keyboard does this when it starts, because a package can't do it for
//! each user. install.sh and the settings page ask for it with
//! `--move-old-data`. Things are moved, never copied: "Forget learned words"
//! must not leave a second copy behind. Nothing at the new place is replaced.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::{config_dir, data_dir};
use crate::ipc;

const OLD_NAME: &str = "nebulakeys";
/// Less than the settings page waits for an answer.
const QUIT_TIMEOUT: Duration = Duration::from_secs(2);

/// What there is to tell after a move, for the log or the installer.
#[derive(Default, PartialEq, Debug)]
pub struct Report {
    /// PKBoard has its own of these already, so the old ones stayed.
    pub kept: Vec<String>,
    /// What couldn't be moved. It is where it was.
    pub failed: Vec<String>,
}

/// NebulaKeys' folder next to one of ours.
fn old(folder: &Path) -> PathBuf {
    folder.with_file_name(OLD_NAME)
}

/// Whether NebulaKeys has a file of this name that is still to be moved here.
/// One of our own, with less in it, would keep it out for good: until it is
/// moved, PKBoard saves none.
pub fn waits(file: &Path) -> bool {
    let missing = |path: &Path| fs::symlink_metadata(path).is_err();
    let theirs = file.parent().zip(file.file_name()).map(|(folder, name)| old(folder).join(name));
    missing(file) && theirs.is_some_and(|theirs| !missing(&theirs))
}

/// Do `action` where learned words can be: with us, and with NebulaKeys if
/// some stayed there. Both are tried, whatever comes of the first.
pub fn in_data_dirs(action: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    [data_dir(), old(&data_dir())].map(|dir| action(&dir)).into_iter().collect()
}

/// End NebulaKeys and move what it saved. Quick when there is nothing to do.
/// Nobody has settings on the login screen, so nothing happens there.
pub fn take_over() -> Report {
    let mut report = Report::default();
    if crate::config::greeter() {
        return report;
    }
    if !ipc::quit_old(&old(&data_dir()), QUIT_TIMEOUT) {
        report
            .failed
            .push("NebulaKeys is still running, so its settings and words stay where they are for now. Log out and back in.".into());
        return report;
    }
    // A running PKBoard would write what it knows over what appears there.
    let move_now = !ipc::running();
    for folder in [config_dir(), data_dir()] {
        move_folder(&old(&folder), &folder, move_now, &mut report);
    }
    report
}

/// The same when the keyboard starts: there is nobody to read an answer.
pub fn take_over_at_start() {
    let report = take_over();
    for line in report.kept.iter().chain(&report.failed) {
        eprintln!("pkboard: {line}");
    }
    if !report.failed.is_empty() {
        let text = format!("{}\nUntil these are moved, PKBoard doesn't save changes to them.", report.failed.join("\n"));
        crate::kde::alert("PKBoard couldn't take over everything from NebulaKeys", text);
    }
}

fn move_folder(old: &Path, new: &Path, move_now: bool, report: &mut Report) {
    if fs::symlink_metadata(old).is_err() {
        return;
    }
    // Only one at a time: the installer and the keyboard may both be at it.
    // Without a lock (some network folders) it still goes one by one.
    let lock = old.parent().and_then(|parent| fs::File::open(parent).ok());
    let _ = lock.as_ref().map(fs::File::lock);
    let Ok(found) = fs::symlink_metadata(old) else { return };
    let (from, to) = (old.display(), new.display());
    if !old.is_dir() {
        if found.is_symlink() {
            report.failed.push(format!("{from} is a link to a folder that isn't there, so nothing was moved from it."));
        }
        return;
    }
    let link_there = fs::symlink_metadata(new).is_ok_and(|new| new.is_symlink());
    if fs::canonicalize(old).is_ok_and(|old| fs::canonicalize(new).is_ok_and(|new| old == new)) {
        // Two links to one folder: the old one has done its work.
        if found.is_symlink()
            && link_there
            && let Err(err) = fs::remove_file(old)
        {
            report.failed.push(format!("{from}: {err}"));
        }
        return;
    }
    // An empty folder is in the way of nothing. Any other stays.
    if move_now {
        let _ = fs::remove_dir(new);
    }
    if fs::symlink_metadata(new).is_err_and(|err| err.kind() == ErrorKind::NotFound) {
        if !move_now {
            report.failed.push(format!("PKBoard moves {from} the next time it starts."));
            return;
        }
        // Also right for a link into someone's dotfiles: the link moves, and
        // a relative one still fits, because it stays in the same folder.
        if let Err(err) = fs::rename(old, new) {
            report.failed.push(format!("Could not move {from} to {to}: {err}"));
        }
        return;
    }
    if found.is_symlink() {
        report.failed.push(format!("{from} is a link, and {to} exists already, so nothing was moved. Move what you need yourself."));
        return;
    }
    let mut left = Left::default();
    merge(old, new, move_now, &mut left);
    report.failed.append(&mut left.failed);
    let names = |paths: &[PathBuf]| {
        // install.sh may have cleared away its word lists and emoji by now.
        let there = paths.iter().filter(|path| fs::symlink_metadata(path).is_ok());
        let names: Vec<_> = there.map(|path| path.strip_prefix(old).unwrap_or(path).display().to_string()).collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    if let Some(names) = names(&left.kept) {
        report.kept.push(format!("PKBoard already has its own, so these stay in {from}: {names}"));
    }
    if let Some(names) = names(&left.waiting) {
        report.failed.push(format!("PKBoard moves these from {from} the next time it starts: {names}"));
    }
}

/// What a merge leaves where it was.
#[derive(Default)]
struct Left {
    /// The new folder has another version of these.
    kept: Vec<PathBuf>,
    /// These can only be moved when PKBoard isn't running.
    waiting: Vec<PathBuf>,
    failed: Vec<String>,
}

/// Move what is in `old` to `new`, a folder in the same place or below it.
/// Without `move_now`, only find out what there is to move.
fn merge(old: &Path, new: &Path, move_now: bool, left: &mut Left) {
    let entries = match fs::read_dir(old) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return,
        Err(err) => return left.failed.push(format!("{}: {err}", old.display())),
    };
    let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for from in entries {
        let Some(to) = from.file_name().map(|name| new.join(name)) else { continue };
        let done = match fs::symlink_metadata(&to) {
            Err(err) if err.kind() == ErrorKind::NotFound && !move_now => {
                left.waiting.push(from.clone());
                Ok(())
            }
            Err(err) if err.kind() == ErrorKind::NotFound => fs::rename(&from, &to),
            Err(err) => Err(err),
            Ok(_) if is_real(&from, fs::Metadata::is_dir) && to.is_dir() => {
                merge(&from, &to, move_now, left);
                Ok(())
            }
            Ok(_) if same_files(&from, &to) => {
                if move_now {
                    fs::remove_file(&from)
                } else {
                    Ok(())
                }
            }
            Ok(_) => {
                left.kept.push(from.clone());
                Ok(())
            }
        };
        if let Err(err) = done {
            // install.sh clears away the word lists it once put there.
            if fs::symlink_metadata(&from).is_err() {
                continue;
            }
            left.failed.push(format!("Could not move {}: {err}", from.display()));
        }
    }
    // Only goes if nothing stayed in it.
    if move_now {
        let _ = fs::remove_dir(old);
    }
}

/// Whether `path` itself, not what it may link to, is of this kind.
fn is_real(path: &Path, kind: fn(&fs::Metadata) -> bool) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| kind(&found))
}

/// Two files with the same in them. A link is no copy: it may point to the
/// very file that would go.
fn same_files(one: &Path, other: &Path) -> bool {
    let size = |path: &Path| fs::symlink_metadata(path).ok().filter(fs::Metadata::is_file).map(|found| found.len());
    size(one).is_some_and(|len| size(other) == Some(len)) && fs::read(one).is_ok_and(|one| fs::read(other).is_ok_and(|other| one == other))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A home folder of a test's own with an old and a new place, gone after.
    struct Home(PathBuf);

    impl Home {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!("pkboard-upgrade-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Home(root)
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }

        fn there(&self, name: &str) -> bool {
            fs::symlink_metadata(self.0.join(name)).is_ok()
        }

        fn go(&self) -> Report {
            let mut report = Report::default();
            move_folder(&self.0.join("nebulakeys"), &self.0.join("pkboard"), true, &mut report);
            report
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn everything_moves_and_a_second_run_changes_nothing() {
        let home = Home::new("all");
        assert_eq!(home.go(), Report::default());
        home.write("nebulakeys/learned.txt", "hello 3");
        home.write("nebulakeys/themes/mine.theme", "panel = #112233");
        fs::set_permissions(home.0.join("nebulakeys/learned.txt"), fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(home.go(), Report::default());
        assert!(!home.there("nebulakeys"));
        assert_eq!(home.read("pkboard/learned.txt").as_deref(), Some("hello 3"));
        assert_eq!(home.read("pkboard/themes/mine.theme").as_deref(), Some("panel = #112233"));
        assert_eq!(fs::metadata(home.0.join("pkboard/learned.txt")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(home.go(), Report::default());
        assert_eq!(home.read("pkboard/learned.txt").as_deref(), Some("hello 3"));
    }

    /// The installer puts the word lists there first, and a move that was cut
    /// short goes on the next time.
    #[test]
    fn a_new_folder_that_exists_is_filled_up() {
        let home = Home::new("fill");
        home.write("pkboard/words.txt", "hello 100");
        home.write("pkboard/personal.txt", "zorp");
        home.write("pkboard/themes/one.theme", "new");
        home.write("nebulakeys/learned.txt", "hello 3");
        home.write("nebulakeys/personal.txt", "zorp");
        home.write("nebulakeys/themes/two.theme", "old");
        assert_eq!(home.go(), Report::default());
        assert!(!home.there("nebulakeys"));
        assert_eq!(home.read("pkboard/learned.txt").as_deref(), Some("hello 3"));
        assert_eq!(home.read("pkboard/themes/one.theme").as_deref(), Some("new"));
        assert_eq!(home.read("pkboard/themes/two.theme").as_deref(), Some("old"));
    }

    #[test]
    fn nothing_at_the_new_place_is_replaced() {
        let home = Home::new("keep");
        home.write("pkboard/config", "theme = light");
        home.write("nebulakeys/config", "theme = dark");
        home.write("nebulakeys/themes/mine.theme", "old");
        let report = home.go();
        assert_eq!(report.failed, Vec::<String>::new());
        assert_eq!(report.kept.len(), 1);
        assert!(report.kept[0].ends_with(": config"), "{:?}", report.kept);
        assert_eq!(home.read("pkboard/config").as_deref(), Some("theme = light"));
        assert_eq!(home.read("nebulakeys/config").as_deref(), Some("theme = dark"));
        assert_eq!(home.read("pkboard/themes/mine.theme").as_deref(), Some("old"));
        assert_eq!(home.go(), report);
    }

    #[test]
    fn links_into_dotfiles_still_work() {
        // The folder is a link, a relative one.
        let home = Home::new("links");
        home.write("dotfiles/keys/config", "theme = dark");
        symlink("dotfiles/keys", home.0.join("nebulakeys")).unwrap();
        assert_eq!(home.go(), Report::default());
        assert!(!home.there("nebulakeys"));
        assert!(is_real(&home.0.join("pkboard"), fs::Metadata::is_symlink));
        assert_eq!(home.read("pkboard/config").as_deref(), Some("theme = dark"));
        // The installer has made the same link: only the old one goes.
        symlink("dotfiles/keys", home.0.join("nebulakeys")).unwrap();
        assert_eq!(home.go(), Report::default());
        assert!(!home.there("nebulakeys"));
        assert_eq!(home.read("pkboard/config").as_deref(), Some("theme = dark"));
        // Another folder is there: nobody's dotfiles are taken apart.
        fs::remove_file(home.0.join("pkboard")).unwrap();
        home.write("pkboard/config", "theme = light");
        symlink("dotfiles/keys", home.0.join("nebulakeys")).unwrap();
        assert_eq!(home.go().failed.len(), 1);
        assert_eq!(home.read("dotfiles/keys/config").as_deref(), Some("theme = dark"));
        assert_eq!(home.read("pkboard/config").as_deref(), Some("theme = light"));
    }

    #[test]
    fn a_link_to_an_old_file_never_costs_the_file() {
        let home = Home::new("file-link");
        home.write("nebulakeys/config", "theme = dark");
        home.write("elsewhere/personal.txt", "zorp");
        symlink("../elsewhere/personal.txt", home.0.join("nebulakeys/personal.txt")).unwrap();
        fs::create_dir(home.0.join("pkboard")).unwrap();
        symlink("../nebulakeys/config", home.0.join("pkboard/config")).unwrap();
        assert_eq!(home.go().kept.len(), 1);
        assert_eq!(home.read("pkboard/config").as_deref(), Some("theme = dark"));
        assert_eq!(home.read("pkboard/personal.txt").as_deref(), Some("zorp"));
    }

    #[test]
    fn what_cannot_be_moved_stays_and_is_named() {
        let home = Home::new("fail");
        symlink("gone", home.0.join("nebulakeys")).unwrap();
        assert_eq!(home.go().failed.len(), 1);
        assert!(home.there("nebulakeys"));
        fs::remove_file(home.0.join("nebulakeys")).unwrap();
        // While PKBoard runs, nothing appears under its feet.
        home.write("nebulakeys/learned.txt", "hello 3");
        let mut report = Report::default();
        move_folder(&home.0.join("nebulakeys"), &home.0.join("pkboard"), false, &mut report);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(home.read("nebulakeys/learned.txt").as_deref(), Some("hello 3"));
        assert!(!home.there("pkboard"));
        // Nor is anything promised that PKBoard has its own of.
        home.write("nebulakeys/config", "theme = dark");
        home.write("pkboard/config", "theme = light");
        let mut report = Report::default();
        move_folder(&home.0.join("nebulakeys"), &home.0.join("pkboard"), false, &mut report);
        assert!(report.failed.len() == 1 && report.failed[0].ends_with("starts: learned.txt"), "{report:?}");
        assert!(report.kept.len() == 1 && report.kept[0].ends_with(": config"), "{report:?}");
        assert!(home.there("nebulakeys/learned.txt") && !home.there("pkboard/learned.txt"));
    }

    #[test]
    fn nothing_is_saved_in_the_way_of_what_is_still_to_be_moved() {
        let home = Home::new("waits");
        let config = home.0.join("pkboard/config");
        assert!(!waits(&config));
        home.write("nebulakeys/config", "theme = dark");
        assert!(waits(&config));
        assert!(!waits(&home.0.join("pkboard/personal.txt")));
        home.write("pkboard/config", "theme = light");
        assert!(!waits(&config));
    }

    /// The installer and the keyboard may both be moving.
    #[test]
    fn one_move_waits_for_another() {
        let home = Home::new("lock");
        home.write("nebulakeys/config", "theme = dark");
        let other = fs::File::open(&home.0).unwrap();
        other.lock().unwrap();
        std::thread::scope(|scope| {
            let moving = scope.spawn(|| home.go());
            std::thread::sleep(Duration::from_millis(200));
            assert!(home.there("nebulakeys/config"), "moved while another was at it");
            other.unlock().unwrap();
            assert_eq!(moving.join().unwrap(), Report::default());
        });
        assert!(home.there("pkboard/config"));
    }
}
