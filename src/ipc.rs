//! Single instance + `--toggle/--show/--hide` over a Unix socket.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::Msg;

/// How long a client may take to send its command.
const CLIENT_TIMEOUT: Duration = Duration::from_millis(200);
/// Longer than any command, in bytes.
const MAX_COMMAND: u64 = 32;

fn socket_path() -> PathBuf {
    let own_runtime = std::fs::metadata("/proc/self").map(|me| PathBuf::from(format!("/run/user/{}", me.uid()))).ok();
    socket_dir(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from), own_runtime, crate::config::data_dir()).join("nebulakeys.sock")
}

/// A folder only this user can write to. Never /tmp: another user could take
/// the socket's name there first.
fn socket_dir(xdg: Option<PathBuf>, own_runtime: Option<PathBuf>, data: PathBuf) -> PathBuf {
    xdg.filter(|dir| dir.is_absolute()).or_else(|| own_runtime.filter(|dir| dir.is_dir())).unwrap_or(data)
}

/// Send a command to the running instance. Ok(false) if none is running.
pub fn send(command: &str) -> std::io::Result<bool> {
    match UnixStream::connect(socket_path()) {
        Ok(mut stream) => {
            stream.write_all(command.as_bytes())?;
            stream.write_all(b"\n")?;
            Ok(true)
        }
        Err(_) => Ok(false),
    }
}

/// Ask a running instance to quit and wait (up to `timeout`) until it has:
/// its socket stops accepting connections when the process is gone.
pub fn quit_and_wait(timeout: Duration) {
    if !matches!(send("quit"), Ok(true)) {
        return;
    }
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline && UnixStream::connect(socket_path()).is_ok() {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Listen for commands on a background thread. If another instance is
/// already listening, its socket is left alone and commands go to it.
/// Returns whether this one listens.
pub fn listen(tx: Sender<Msg>) -> bool {
    let path = socket_path();
    if UnixStream::connect(&path).is_ok() {
        eprintln!("nebulakeys: another instance is listening on {}", path.display());
        return false;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Left behind by an instance that has exited.
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("nebulakeys: could not listen on {}: {err}", path.display());
            return false;
        }
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            // A client that sends nothing, or no end of it, must not keep
            // the others waiting.
            let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
            if BufReader::new(stream.take(MAX_COMMAND)).read_line(&mut line).is_err() {
                continue;
            }
            let msg = match line.trim() {
                "toggle" => Msg::Toggle,
                "show" => Msg::Show,
                "hide" => Msg::Hide,
                "quit" => Msg::Quit,
                "reload" => Msg::Reload,
                "forget" => Msg::ForgetLearned,
                "tutorial" => Msg::Tutorial,
                _ => continue,
            };
            // Fails only while quitting. Keep the socket open even then: a
            // new instance binds it once it closes, and `close` would remove
            // that one's.
            let _ = tx.send(msg);
        }
    });
    true
}

/// Remove the socket `listen` made, so nothing takes it for a running instance.
pub fn close() {
    let _ = std::fs::remove_file(socket_path());
}

#[cfg(test)]
mod tests {
    use super::socket_dir;
    use std::path::PathBuf;

    #[test]
    fn the_socket_is_never_in_a_shared_folder() {
        let (here, gone, data) = (std::env::temp_dir(), PathBuf::from("/nonexistent/run"), PathBuf::from("/home/me/data"));
        let xdg = PathBuf::from("/run/user/1");
        assert_eq!(socket_dir(Some(xdg.clone()), Some(here.clone()), data.clone()), xdg);
        // Unset, or not a full path: the user's own runtime folder, if any.
        assert_eq!(socket_dir(None, Some(here.clone()), data.clone()), here);
        assert_eq!(socket_dir(Some(PathBuf::new()), Some(gone.clone()), data.clone()), data);
        assert_eq!(socket_dir(None, None, data.clone()), data);
    }
}
