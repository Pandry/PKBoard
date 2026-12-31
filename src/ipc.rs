//! Single instance + `--toggle/--show/--hide` over a Unix socket.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::Msg;

/// How long a client may take to send its command, and the instance to let a
/// client in.
const CLIENT_TIMEOUT: Duration = Duration::from_millis(200);
/// Longer than any command, in bytes.
const MAX_COMMAND: u64 = 32;

fn socket_path() -> PathBuf {
    socket_for(crate::config::data_dir(), "pkboard.sock")
}

/// `data`: that program's own data folder.
fn socket_for(data: PathBuf, name: &str) -> PathBuf {
    runtime_dir(data).join(name)
}

/// The user's folder for what lasts as long as the session, or else `data`.
pub fn runtime_dir(data: PathBuf) -> PathBuf {
    let own_runtime = std::fs::metadata("/proc/self").map(|me| PathBuf::from(format!("/run/user/{}", me.uid()))).ok();
    socket_dir(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from), own_runtime, data)
}

/// A folder only this user can write to. Never /tmp: another user could take
/// the socket's name there first.
fn socket_dir(xdg: Option<PathBuf>, own_runtime: Option<PathBuf>, data: PathBuf) -> PathBuf {
    xdg.filter(|dir| dir.is_absolute()).or_else(|| own_runtime.filter(|dir| dir.is_dir())).unwrap_or(data)
}

/// Send a command to the running instance. Ok(false) if none is running.
pub fn send(command: &str) -> std::io::Result<bool> {
    send_to(&socket_path(), command)
}

/// Whether an instance is running.
pub fn running() -> bool {
    someone_at(&socket_path())
}

/// Connect, or fail with TimedOut. A program that hangs lets nobody in once
/// enough of them wait, and `UnixStream::connect` would then wait for ever:
/// a thread does that instead.
fn connect(socket: &Path) -> std::io::Result<UnixStream> {
    let (tx, rx) = std::sync::mpsc::channel();
    let socket = socket.to_path_buf();
    std::thread::spawn(move || tx.send(UnixStream::connect(socket)));
    rx.recv_timeout(CLIENT_TIMEOUT).unwrap_or_else(|_| Err(ErrorKind::TimedOut.into()))
}

/// Whether a program holds this socket, also one that hangs.
fn someone_at(socket: &Path) -> bool {
    connect(socket).map_or_else(|err| err.kind() == ErrorKind::TimedOut, |_| true)
}

fn send_to(socket: &Path, command: &str) -> std::io::Result<bool> {
    match connect(socket) {
        Ok(mut stream) => {
            stream.write_all(command.as_bytes())?;
            stream.write_all(b"\n")?;
            Ok(true)
        }
        Err(err) if err.kind() == ErrorKind::TimedOut => Err(err),
        Err(_) => Ok(false),
    }
}

/// Ask a running instance to quit and wait (up to `timeout`) until it has:
/// its socket stops accepting connections when the process is gone.
pub fn quit_and_wait(timeout: Duration) {
    quit_at(&socket_path(), timeout);
}

/// The same for NebulaKeys, this program's earlier name, whose data folder is
/// `data`. False if it is still running.
pub fn quit_old(data: &Path, timeout: Duration) -> bool {
    quit_at(&socket_for(data.to_path_buf(), "nebulakeys.sock"), timeout)
}

fn quit_at(socket: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    // An error is one that is just quitting, or one with no room for us.
    let _ = send_to(socket, "quit");
    while someone_at(socket) {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Listen for commands on a background thread. If another instance is
/// already listening, its socket is left alone and commands go to it.
/// Returns whether this one listens.
pub fn listen(tx: Sender<Msg>) -> bool {
    let path = socket_path();
    if someone_at(&path) {
        eprintln!("pkboard: another instance is listening on {}", path.display());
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
            eprintln!("pkboard: could not listen on {}: {err}", path.display());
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
                "practise" => Msg::Practise,
                "delete-practice" => Msg::DeletePractice,
                "tutorial" => Msg::Tutorial,
                "voice" => Msg::TapVoice,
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
    use super::*;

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

    /// One that takes nobody in, with more waiting than there is room for.
    #[test]
    fn a_program_that_hangs_holds_nobody_up() {
        let socket = std::env::temp_dir().join(format!("pkboard-ipc-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        assert!(quit_at(&socket, Duration::ZERO), "nobody there");
        let hangs = UnixListener::bind(&socket).unwrap();
        let full = (0..5000).map_while(|_| connect(&socket).ok()).count();
        assert!(full < 5000, "the queue never filled up");
        let start = Instant::now();
        assert!(!quit_at(&socket, Duration::from_millis(100)));
        assert!(start.elapsed() < Duration::from_secs(5));
        drop(hangs);
        assert!(!someone_at(&socket));
        let _ = std::fs::remove_file(&socket);
    }
}
