//! The files the engines need, in the user's data folder. A file is there
//! whole and checked, or not at all.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::download::{Progress, disk};
use super::engine::{Engine, Pack};
use super::trouble::Trouble;

/// Gets a pack into a file, as `download::get` does.
pub type Download<'a> = &'a dyn Fn(&Pack, &Path, Progress) -> Result<(), Trouble>;

/// Whoever writes files holds on to this one.
const LOCK: &str = ".lock";
/// How long to wait for that before deleting them.
const PATIENCE: Duration = Duration::from_secs(2);

pub struct Store {
    folder: PathBuf,
}

/// Where the files of all engines are.
fn root() -> PathBuf {
    crate::config::data_dir().join("voice")
}

/// Delete them all, once whoever is still writing some has let go.
pub fn delete() -> std::io::Result<()> {
    let start = Instant::now();
    for folder in fs::read_dir(root()).into_iter().flatten().flatten() {
        let Ok(lock) = File::open(folder.path().join(LOCK)) else { continue };
        while lock.try_lock().is_err() && start.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    match fs::remove_dir_all(root()) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// How many bytes they take.
pub fn size() -> u64 {
    let files = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    files(&root()).flat_map(|folder| files(&folder)).filter_map(|file| fs::metadata(file).ok()).map(|file| file.len()).sum()
}

impl Store {
    pub fn of(engine: &dyn Engine) -> Self {
        Store { folder: root().join(engine.name()) }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn has(&self, pack: &Pack) -> bool {
        fs::metadata(self.folder.join(pack.name)).is_ok_and(|file| file.is_file() && file.len() == pack.unpacked)
    }

    pub fn has_all(&self, packs: &[Pack]) -> bool {
        packs.iter().all(|pack| self.has(pack))
    }

    /// Delete those of `packs` that aren't what they should be any more: the
    /// disk may have changed them. Whether there were any.
    pub fn discard_damaged(&self, packs: &[Pack]) -> bool {
        // All at once: whoever speaks is waiting.
        let discard = |pack: &Pack| {
            let file = self.folder.join(pack.name);
            // One that can't be read isn't known to be damaged.
            let damaged = sha256(&file).is_ok_and(|hash| hash != pack.unpacked_sha256);
            damaged && fs::remove_file(&file).is_ok()
        };
        std::thread::scope(|scope| {
            let all: Vec<_> = packs.iter().map(|pack| scope.spawn(move || discard(pack))).collect();
            all.into_iter().filter_map(|one| one.join().ok()).filter(|discarded| *discarded).count() > 0
        })
    }

    /// Get those of `packs` that aren't there. `progress` hears how much there
    /// is, and of how much, in bytes.
    pub fn fetch(&self, packs: &[Pack], download: Download, progress: &mut dyn FnMut(u64, u64)) -> Result<(), Trouble> {
        fs::create_dir_all(&self.folder).map_err(disk)?;
        // Two keyboards must not write the same file. The other's work is
        // there once it lets go.
        let lock = File::create(self.folder.join(LOCK)).map_err(disk)?;
        lock.lock().map_err(disk)?;
        let missing: Vec<&Pack> = packs.iter().filter(|pack| !self.has(pack)).collect();
        let total = missing.iter().map(|pack| pack.size).sum();
        let mut before = 0;
        for pack in missing {
            let part = self.folder.join(format!(".{}.part", pack.name));
            let downloaded = download(pack, &part, &mut |have| progress(before + have, total));
            if downloaded == Err(Trouble::DiskFull) {
                // Everything else needs the room more.
                let _ = fs::remove_file(&part);
            }
            downloaded?;
            let checked = self.unpack(pack, &part);
            // Whatever is in it isn't needed any more, or not wanted.
            let _ = fs::remove_file(&part);
            checked?;
            before += pack.size;
        }
        Ok(())
    }

    fn unpack(&self, pack: &Pack, part: &Path) -> Result<(), Trouble> {
        if sha256(part).map_err(disk)? != pack.sha256 {
            return Err(Trouble::WrongFile);
        }
        let new = self.folder.join(format!(".{}.new", pack.name));
        let unpacked = || -> std::io::Result<u64> {
            let mut from = flate2::read::GzDecoder::new(File::open(part)?).take(pack.unpacked + 1);
            let mut to = File::create(&new)?;
            let size = std::io::copy(&mut from, &mut to)?;
            to.flush()?;
            to.sync_all()?;
            Ok(size)
        }();
        let done = match unpacked {
            Ok(size) if size == pack.unpacked => fs::rename(&new, self.folder.join(pack.name)).map_err(disk),
            Ok(_) => Err(Trouble::WrongFile),
            Err(err) => Err(disk(err)),
        };
        if done.is_err() {
            let _ = fs::remove_file(&new);
        }
        done
    }
}

fn sha256(path: &Path) -> std::io::Result<String> {
    let (mut file, mut hash, mut buffer) = (File::open(path)?, Sha256::new(), vec![0; 64 * 1024]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()),
            read => hash.update(&buffer[..read]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(Store);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.folder);
        }
    }

    fn folder(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("pkboard-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Folder(Store { folder })
    }

    /// "Not speech.\n", packed.
    const PACKED: [u8; 32] = [
        0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 3, 0xf3, 0xcb, 0x2f, 0x51, 0x28, 0x2e, 0x48, 0x4d, 0x4d, 0xce, 0xd0, 0xe3, 2, 0, 0xf5, 0x65, 0x21,
        0x5f, 0x0c, 0, 0, 0,
    ];

    fn pack() -> Pack {
        super::super::scripted::Scripted.packs(&[])[0]
    }

    fn good(_: &Pack, part: &Path, progress: Progress) -> Result<(), Trouble> {
        progress(0);
        fs::write(part, PACKED).unwrap();
        progress(32);
        Ok(())
    }

    fn other(pack: &Pack, part: &Path, _: Progress) -> Result<(), Trouble> {
        fs::write(part, vec![b'x'; pack.size as usize]).map_err(disk)
    }

    fn breaks_off(_: &Pack, part: &Path, _: Progress) -> Result<(), Trouble> {
        fs::write(part, &PACKED[..9]).unwrap();
        Err(Trouble::Interrupted)
    }

    fn fills_the_disk(_: &Pack, part: &Path, _: Progress) -> Result<(), Trouble> {
        fs::write(part, &PACKED[..9]).unwrap();
        Err(Trouble::DiskFull)
    }

    fn never(_: &Pack, _: &Path, _: Progress) -> Result<(), Trouble> {
        panic!("nothing is missing")
    }

    fn names(store: &Store) -> Vec<String> {
        let mut names: Vec<String> =
            fs::read_dir(&store.folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_pack_is_checked_and_unpacked_once() {
        let folder = folder("once");
        let (store, mut steps) = (&folder.0, Vec::new());
        assert!(!store.has_all(&[pack()]) && store.has_all(&[]));
        store.fetch(&[pack()], &good, &mut |done, total| steps.push((done, total))).unwrap();
        assert_eq!(steps, [(0, 32), (32, 32)]);
        assert_eq!(fs::read_to_string(store.folder.join("scripted.txt")).unwrap(), "Not speech.\n");
        assert_eq!(names(store), [".lock", "scripted.txt"]);
        store.fetch(&[pack()], &never, &mut |_, _| ()).unwrap();
    }

    #[test]
    fn only_a_damaged_file_goes() {
        let folder = folder("damaged");
        let (store, other) = (&folder.0, Pack { name: "other.txt", ..pack() });
        store.fetch(&[pack(), other], &good, &mut |_, _| ()).unwrap();
        assert!(!store.discard_damaged(&[pack(), other]));
        // As long as before, so that only a careful look can tell.
        fs::write(store.folder.join("other.txt"), "Not speecH.\n").unwrap();
        assert!(store.has_all(&[pack(), other]) && store.discard_damaged(&[pack(), other]));
        assert_eq!(names(store), [".lock", "scripted.txt"]);
        // Missing isn't damaged.
        assert!(!store.discard_damaged(&[pack(), other]));
    }

    #[test]
    fn a_full_disk_gets_its_room_back() {
        let folder = folder("full");
        assert_eq!(folder.0.fetch(&[pack()], &fills_the_disk, &mut |_, _| ()), Err(Trouble::DiskFull));
        assert_eq!(names(&folder.0), [".lock"]);
    }

    #[test]
    fn a_wrong_file_never_gets_its_name() {
        let folder = folder("wrong");
        assert_eq!(folder.0.fetch(&[pack()], &other, &mut |_, _| ()), Err(Trouble::WrongFile));
        // The next try has to start again.
        assert_eq!(names(&folder.0), [".lock"]);
        // Right, but not what it should unpack to.
        let longer = Pack { unpacked: 11, ..pack() };
        assert_eq!(folder.0.fetch(&[longer], &good, &mut |_, _| ()), Err(Trouble::WrongFile));
        assert_eq!(names(&folder.0), [".lock"]);
    }

    #[test]
    fn what_came_before_a_break_stays_for_the_next_try() {
        let folder = folder("break");
        assert_eq!(folder.0.fetch(&[pack()], &breaks_off, &mut |_, _| ()), Err(Trouble::Interrupted));
        assert_eq!(names(&folder.0), [".lock", ".scripted.txt.part"]);
        assert!(!folder.0.has_all(&[pack()]));
        folder.0.fetch(&[pack()], &good, &mut |_, _| ()).unwrap();
        assert_eq!(names(&folder.0), [".lock", "scripted.txt"]);
    }
}
