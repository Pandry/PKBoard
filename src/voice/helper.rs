//! Another program at work for voice typing: it ends when it is told to, and
//! whenever this one does, however that comes.

use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rustix::process::{Pid, Signal, getppid, set_parent_process_death_signal};

/// How often to look whether it ended.
const LOOK: Duration = Duration::from_millis(5);

/// One program at a time, that any thread can stop.
#[derive(Default)]
pub struct Helper(Mutex<State>);

#[derive(Default)]
struct State {
    child: Option<Child>,
    stopped: bool,
}

/// What the program says, and what it hears, if the command asked for that.
pub struct Pipes {
    pub id: u32,
    pub to: Option<ChildStdin>,
    pub from: Option<ChildStdout>,
}

impl Helper {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start `command`; nothing if it was all stopped. It lives no longer than
    /// the thread that calls this.
    pub fn start(&self, mut command: Command) -> std::io::Result<Option<Pipes>> {
        let parent = rustix::process::getpid();
        // SAFETY: only makes system calls, which is allowed there.
        unsafe {
            command.pre_exec(move || end_with(parent));
        }
        let mut state = self.state();
        if state.stopped {
            return Ok(None);
        }
        let mut child = command.spawn()?;
        let pipes = Pipes { id: child.id(), to: child.stdin.take(), from: child.stdout.take() };
        state.child = Some(child);
        Ok(Some(pipes))
    }

    /// End what runs, for good: nothing starts any more.
    pub fn stop(&self) {
        let mut state = self.state();
        state.stopped = true;
        if let Some(child) = &mut state.child {
            let _ = child.kill();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.state().stopped
    }

    /// End what runs. Another may start.
    pub fn end(&self) {
        if let Some(mut child) = self.state().child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Wait until it ends by itself, or is stopped.
    pub fn wait(&self) -> Option<ExitStatus> {
        loop {
            // Not while holding on to it: `stop` must get in.
            let ended = self.state().child.as_mut()?.try_wait();
            match ended {
                Ok(None) => std::thread::sleep(LOOK),
                ended => {
                    self.state().child = None;
                    return ended.ok().flatten();
                }
            }
        }
    }
}

/// In the new process: get killed once `parent` is gone.
fn end_with(parent: Pid) -> std::io::Result<()> {
    set_parent_process_death_signal(Some(Signal::KILL))?;
    // It may be gone already.
    if getppid() == Some(parent) { Ok(()) } else { Err(std::io::ErrorKind::BrokenPipe.into()) }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::Arc;
    use std::time::Instant;

    use super::*;

    fn shell(script: &str) -> Command {
        let mut shell = Command::new("sh");
        shell.args(["-c", script]).stdout(Stdio::piped());
        shell
    }

    #[test]
    fn stopping_ends_it_while_somebody_waits() {
        let helper = Arc::new(Helper::default());
        let start = Instant::now();
        assert!(helper.start(shell("exec sleep 60")).unwrap().is_some());
        let stopper = std::thread::spawn({
            let helper = helper.clone();
            move || helper.stop()
        });
        assert!(helper.wait().is_some_and(|status| !status.success()));
        stopper.join().unwrap();
        assert!(start.elapsed().as_secs() < 30 && helper.is_stopped());
        assert!(helper.start(shell("exit")).unwrap().is_none());
        assert!(helper.wait().is_none());
    }

    #[test]
    fn it_ends_with_the_thread_that_started_it() {
        let start = Instant::now();
        // Without a word to it: as when this whole program is killed.
        let pipes = std::thread::spawn(|| {
            let mut child = {
                let mut command = shell("echo there; exec sleep 60");
                let parent = rustix::process::getpid();
                // SAFETY: as above.
                unsafe { command.pre_exec(move || end_with(parent)) };
                command.spawn().unwrap()
            };
            let mut from = child.stdout.take().unwrap();
            let mut there = [0; 6];
            from.read_exact(&mut there).unwrap();
            from
        });
        let mut from = pipes.join().unwrap();
        assert_eq!(from.read(&mut [0; 9]).unwrap(), 0);
        assert!(start.elapsed().as_secs() < 30);
    }
}
