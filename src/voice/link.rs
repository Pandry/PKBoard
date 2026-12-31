//! The keyboard's end of its worker. Nothing here waits for it: what it says
//! arrives from a thread, and dropping the link ends it at once.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

use super::News;
use super::helper::Helper;
use super::trouble::Trouble;
use super::wire::{Asked, Said};

/// The longest line to take from the worker, in bytes: far more than anybody
/// says without a pause.
const LINE: u64 = 64 * 1024;

pub struct Link {
    /// What it says comes with this, so that nobody listens to an old one.
    pub id: u32,
    worker: Arc<Helper>,
    to: ChildStdin,
    /// What has the microphone. A process number could be another's by now;
    /// this can't.
    recorder: Arc<Mutex<Option<OwnedFd>>>,
}

impl Link {
    /// Start a worker that listens for `languages`, the likeliest first.
    pub fn start(id: u32, engine: &str, languages: &[&str], tell: impl Fn(News) + Send + 'static) -> Result<Link, Trouble> {
        // The file of this very program, also after an update replaced it.
        let mut command = Command::new("/proc/self/exe");
        command.arg0("pkboard").arg(super::WORKER_OPTION);
        let start = Asked::Start { engine: engine.into(), languages: languages.iter().map(|code| code.to_string()).collect() };
        Self::start_with(command, id, &start, tell)
    }

    fn start_with(mut command: Command, id: u32, start: &Asked, tell: impl Fn(News) + Send + 'static) -> Result<Link, Trouble> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let worker = Arc::new(Helper::default());
        let pipes = worker.start(command).ok().flatten().ok_or(Trouble::Crashed)?;
        let (Some(to), Some(from)) = (pipes.to, pipes.from) else { return Err(Trouble::Crashed) };
        let recorder = Arc::new(Mutex::new(None));
        let mut link = Link { id, worker: worker.clone(), to, recorder: recorder.clone() };
        link.ask(start);
        let listen = move || {
            let mut ended = false;
            for said in lines(BufReader::new(from)).filter_map(|line| Said::parse(&line)) {
                if let Said::Recorder(process) = said {
                    *recorder.lock().unwrap_or_else(PoisonError::into_inner) = open(process);
                    continue;
                }
                ended |= matches!(said, Said::Done | Said::Failed(_));
                tell(News::Said { id, said });
            }
            if !ended {
                tell(News::Said { id, said: Said::Failed(Trouble::Crashed) });
            }
            worker.end();
        };
        std::thread::Builder::new().spawn(listen).map_err(|_| Trouble::Crashed)?;
        Ok(link)
    }

    /// One that is gone says so itself.
    pub fn ask(&mut self, asked: &Asked) {
        let _ = self.to.write_all(asked.line().as_bytes());
        if *asked == Asked::Stop {
            // Not only asked for: the worker may be stuck. What was recorded
            // is with it already.
            if let Some(recorder) = self.recorder.lock().unwrap_or_else(PoisonError::into_inner).take() {
                let _ = pidfd_send_signal(recorder, Signal::KILL);
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The recorder ends with it.
        self.worker.stop();
    }
}

fn open(process: u32) -> Option<OwnedFd> {
    pidfd_open(Pid::from_raw(process.try_into().ok()?)?, PidfdFlags::empty()).ok()
}

/// The lines of `from`, up to its end or one that is too long.
fn lines(mut from: impl BufRead) -> impl Iterator<Item = String> {
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        let read = from.by_ref().take(LINE).read_until(b'\n', &mut line).ok()?;
        if read == 0 || !line.ends_with(b"\n") { None } else { String::from_utf8(line).ok() }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_line_has_an_end() {
        let of = |text: &[u8]| lines(text).collect::<Vec<_>>();
        assert_eq!(of(b"level 1\ndone\n"), ["level 1\n", "done\n"]);
        let endless = std::io::repeat(b'x');
        assert_eq!(lines(BufReader::new(endless)).count(), 0);
        // Half a line may be half of what was said.
        assert_eq!(of(b"level 1\nfinal I nev"), ["level 1\n"]);
    }

    #[test]
    fn the_recorder_ends_whatever_the_worker_does() {
        // The worker never reads another line, nor ends its recorder.
        let (mut link, rx) = start("read a; sleep 60 & echo recorder $!; echo level 5; wait $!; echo soon $?; exec sleep 60");
        assert_eq!(next(&rx), Said::Level(5));
        link.ask(&Asked::Flush);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        link.ask(&Asked::Stop);
        assert_eq!(next(&rx), Said::Soon("137".into()));
    }

    fn start(script: &str) -> (Link, Receiver<News>) {
        let (tx, rx) = channel();
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let asked = Asked::Start { engine: "e".into(), languages: vec!["en".into(), "it".into()] };
        let link = Link::start_with(command, 7, &asked, move |news| drop(tx.send(news))).ok().unwrap();
        (link, rx)
    }

    fn next(rx: &Receiver<News>) -> Said {
        match rx.recv_timeout(Duration::from_secs(20)) {
            Ok(News::Said { id: 7, said }) => said,
            _ => panic!("nothing came"),
        }
    }

    #[test]
    fn it_passes_on_what_is_asked_and_said() {
        let (mut link, rx) = start("read a; echo soon $a; read b; echo final $b; echo nonsense; echo done");
        assert_eq!(next(&rx), Said::Soon("start e en,it".into()));
        link.ask(&Asked::Stop);
        assert_eq!((next(&rx), next(&rx)), (Said::Final("stop".into()), Said::Done));
        // It ended as it should.
        assert!(rx.recv_timeout(Duration::from_secs(20)).is_err());
    }

    #[test]
    fn a_crash_is_noticed() {
        let (_link, rx) = start("read a; echo level 5; kill -9 $$");
        assert_eq!((next(&rx), next(&rx)), (Said::Level(5), Said::Failed(Trouble::Crashed)));
    }

    #[test]
    fn dropping_it_ends_the_worker() {
        let (link, rx) = start("read a; echo level 5; exec sleep 60");
        assert_eq!(next(&rx), Said::Level(5));
        drop(link);
        assert_eq!(next(&rx), Said::Failed(Trouble::Crashed));
    }
}
