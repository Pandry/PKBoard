//! One file over HTTPS, with curl: it knows the system's certificates and
//! proxies. What came before a break stays, and the next try goes on there.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use super::helper::Helper;
use super::trouble::Trouble;

/// Hears how many bytes are there.
pub type Progress<'a> = &'a mut dyn FnMut(u64);

/// Get `url`, which has `size` bytes, into `part`. Whether they are the right
/// ones is for the caller to check. Stopping `helper` ends it at any time.
pub fn get(helper: &Helper, url: &str, size: u64, part: &Path, progress: Progress) -> Result<(), Trouble> {
    get_with("curl", helper, url, size, part, progress)
}

fn get_with(curl: &str, helper: &Helper, url: &str, size: u64, part: &Path, progress: Progress) -> Result<(), Trouble> {
    let mut file = OpenOptions::new().create(true).append(true).open(part).map_err(disk)?;
    let mut have = file.metadata().map_err(disk)?.len();
    if have > size {
        file.set_len(0).map_err(disk)?;
        have = 0;
    }
    if have == size {
        return Ok(());
    }
    // `-q`: the user's own curl options may say who they are.
    let mut command = Command::new(curl);
    command
        .args(["-q", "--silent", "--fail", "--location", "--max-redirs", "5"])
        .args(["--proto", "=https", "--proto-redir", "=https", "--user-agent", "curl"])
        .args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "30"])
        .args(["--continue-at", &have.to_string(), "--output", "-", "--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let started =
        helper.start(command).map_err(|err| if err.kind() == ErrorKind::NotFound { Trouble::NoCurl } else { Trouble::Interrupted })?;
    let Some(pipes) = started else { return Err(Trouble::Stopped) };
    let copied = pipes.from.map_or(Err(Trouble::Interrupted), |from| copy(from, &mut file, have, size, progress));
    if copied.is_err() {
        helper.end();
    }
    let status = helper.wait();
    if helper.is_stopped() {
        return Err(Trouble::Stopped);
    }
    let have = copied?;
    match status.and_then(|status| status.code()) {
        Some(0) if have == size => Ok(()),
        // It ended early, but said nothing about it.
        Some(0) => Err(Trouble::WrongFile),
        Some(5..=7) => Err(Trouble::Offline),
        Some(22) => Err(Trouble::Refused),
        // The server can't go on in the middle: start again next time.
        Some(33 | 36) => {
            file.set_len(0).map_err(disk)?;
            Err(Trouble::Interrupted)
        }
        _ => Err(Trouble::Interrupted),
    }
}

/// Returns how much is there now.
fn copy(mut from: impl Read, to: &mut File, mut have: u64, size: u64, progress: Progress) -> Result<u64, Trouble> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        progress(have);
        let read = match from.read(&mut buffer) {
            Ok(0) => return Ok(have),
            Ok(read) => read,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return Err(Trouble::Interrupted),
        };
        have += read as u64;
        if have > size {
            return Err(Trouble::WrongFile);
        }
        to.write_all(&buffer[..read]).map_err(disk)?;
    }
}

pub fn disk(err: std::io::Error) -> Trouble {
    if matches!(err.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) { Trouble::DiskFull } else { Trouble::Disk }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A folder with a curl that has "0123456789" to give, `does` what it says.
    fn folder(name: &str, does: &str) -> (Folder, String) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pkboard-download-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let curl = dir.join("curl");
        fs::write(
            &curl,
            format!("#!/bin/sh\necho \"$*\" >> {}/asked\nwhile [ \"$1\" != --continue-at ]; do shift; done\n{does}\n", dir.display()),
        )
        .unwrap();
        fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
        (Folder(dir), curl.display().to_string())
    }

    const GIVES: &str = "printf 0123456789 | tail -c +$(($2 + 1))";

    /// What came, and what became of it.
    fn try_get(name: &str, does: &str, before: &str) -> (Result<(), Trouble>, String, String) {
        let (folder, curl) = folder(name, does);
        let part = folder.0.join("part");
        fs::write(&part, before).unwrap();
        let got = get_with(&curl, &Helper::default(), "https://example.invalid/x", 10, &part, &mut |_| ());
        let asked = fs::read_to_string(folder.0.join("asked")).unwrap_or_default();
        (got, fs::read_to_string(part).unwrap(), asked)
    }

    #[test]
    fn a_file_comes_whole_or_goes_on_where_it_broke_off() {
        let (got, file, asked) = try_get("whole", GIVES, "");
        assert_eq!((got, file.as_str()), (Ok(()), "0123456789"));
        // Nothing but HTTPS, and nothing about the user.
        assert!(asked.starts_with("-q ") && asked.contains("--proto =https --proto-redir =https --user-agent curl "), "{asked}");
        let (got, file, asked) = try_get("resumed", GIVES, "0123");
        assert_eq!((got, file.as_str()), (Ok(()), "0123456789"));
        assert!(asked.contains("--continue-at 4 "), "{asked}");
        // All there already, or too much, which can't be right.
        assert_eq!(try_get("there", GIVES, "0123456789").2, "");
        assert_eq!(try_get("much", GIVES, "0123456789abc").1, "0123456789");
    }

    #[test]
    fn what_goes_wrong_has_a_name() {
        for (name, does, before, trouble, left) in [
            ("broken", "printf 01234; exit 56", "", Trouble::Interrupted, "01234"),
            ("short", "printf 01234", "", Trouble::WrongFile, "01234"),
            ("long", "printf 0123456789abc", "", Trouble::WrongFile, ""),
            ("offline", "exit 6", "01", Trouble::Offline, "01"),
            ("refused", "exit 22", "", Trouble::Refused, ""),
            ("no-range", "exit 33", "01", Trouble::Interrupted, ""),
        ] {
            let (got, file, _) = try_get(name, does, before);
            assert_eq!((got, file.as_str()), (Err(trouble), left), "{name}");
        }
        let (folder, _) = folder("none", "");
        assert_eq!(get_with("/nonexistent/curl", &Helper::default(), "", 10, &folder.0.join("part"), &mut |_| ()), Err(Trouble::NoCurl));
    }

    #[test]
    fn it_stops_when_told_to() {
        // It has stalled: nothing more comes that could be a moment to stop.
        let (folder, curl) = folder("stopped", "printf 01234; exec sleep 60");
        let (start, helper) = (std::time::Instant::now(), Arc::new(Helper::default()));
        let mut stop = |have| {
            if have == 5 {
                let helper = helper.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    helper.stop();
                });
            }
        };
        let part = folder.0.join("part");
        assert_eq!(get_with(&curl, &helper, "https://example.invalid/x", 10, &part, &mut stop), Err(Trouble::Stopped));
        assert_eq!(fs::read_to_string(&part).unwrap(), "01234");
        assert!(start.elapsed().as_secs() < 30);
    }

    #[test]
    fn a_full_disk_is_told_apart() {
        assert_eq!(disk(ErrorKind::StorageFull.into()), Trouble::DiskFull);
        assert_eq!(disk(ErrorKind::PermissionDenied.into()), Trouble::Disk);
    }
}
