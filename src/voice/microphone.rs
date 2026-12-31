//! The microphone, through the recorder of PipeWire or PulseAudio. Both belong
//! to the sound system of the desktop, which chooses the microphone and shows
//! that it is in use. A library would save a process, but be one more thing
//! that every package has to bring, only for those who turn this on.

use std::io::{ErrorKind, Read};
use std::process::{Command, Stdio};

use super::helper::Helper;
use super::trouble::Trouble;

/// The recorders to try, and how to get raw sound at 16 kHz from them.
fn recorders() -> [Command; 2] {
    let mut pipewire = Command::new("pw-record");
    pipewire.args(["--rate", "16000", "--channels", "1", "--format", "s16", "--latency", "20ms"]);
    // From version 1.4 on it writes a file's header unless told otherwise.
    // Before, it wrote none, and didn't know this option.
    let help = Command::new("pw-record").arg("--help").stdin(Stdio::null()).stderr(Stdio::null()).output();
    if help.is_ok_and(|help| String::from_utf8_lossy(&help.stdout).contains("--raw")) {
        pipewire.arg("--raw");
    }
    pipewire.arg("-");
    let mut pulse = Command::new("parec");
    pulse.args(["--raw", "--rate=16000", "--channels=1", "--format=s16le", "--latency-msec=20", "--client-name=PKBoard"]);
    [pipewire, pulse]
}

/// The recorder that is running.
#[derive(Default)]
pub struct Microphone(Helper);

impl Microphone {
    /// Turn it off, for good. `record` returns.
    pub fn stop(&self) {
        self.0.stop();
    }

    /// Hand all it hears to `hear`, until `stop` or an error. `started` gets
    /// the process of each recorder it tries.
    pub fn record(&self, started: &mut dyn FnMut(u32), hear: &mut dyn FnMut(Vec<f32>)) -> Result<(), Trouble> {
        self.record_with(recorders(), started, hear)
    }

    fn record_with(
        &self,
        recorders: impl IntoIterator<Item = Command>,
        started: &mut dyn FnMut(u32),
        hear: &mut dyn FnMut(Vec<f32>),
    ) -> Result<(), Trouble> {
        let mut trouble = Trouble::NoRecorder;
        for mut recorder in recorders {
            recorder.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            let heard = match self.0.start(recorder) {
                Ok(Some(pipes)) => {
                    started(pipes.id);
                    pipes.from.is_some_and(|sound| read(sound, hear))
                }
                Ok(None) => return Ok(()),
                Err(_) => continue,
            };
            self.0.end();
            if self.0.is_stopped() {
                return Ok(());
            }
            // One that can't reach its sound system ends without a sound.
            trouble = Trouble::NoMicrophone;
            if heard {
                break;
            }
        }
        Err(trouble)
    }
}

/// Whether anything came.
fn read(mut from: impl Read, hear: &mut dyn FnMut(Vec<f32>)) -> bool {
    let (mut buffer, mut kept, mut heard) = ([0; 2048], 0, false);
    loop {
        match from.read(&mut buffer[kept..]) {
            Ok(0) => return heard,
            Ok(read) => {
                let there = kept + read;
                // A sample may come in two halves.
                let whole = there / 2 * 2;
                let sample = |bytes: &[u8; 2]| i16::from_le_bytes(*bytes) as f32 / 32768.0;
                if whole > 0 {
                    heard = true;
                    hear(buffer[..whole].as_chunks().0.iter().map(sample).collect());
                }
                kept = there - whole;
                buffer.copy_within(whole..there, 0);
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(_) => return heard,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut shell = Command::new("sh");
        shell.args(["-c", script]);
        shell
    }

    #[test]
    fn samples_come_whole() {
        // Gives three bytes at a time.
        struct Threes(Vec<u8>);
        impl Read for Threes {
            fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
                let count = self.0.len().min(3).min(to.len());
                to[..count].copy_from_slice(&self.0[..count]);
                self.0.drain(..count);
                Ok(count)
            }
        }
        let samples = [0i16, 1, -1, 16384, i16::MIN, 7];
        let mut heard = Vec::new();
        assert!(read(Threes(samples.iter().flat_map(|sample| sample.to_le_bytes()).collect()), &mut |sound| heard.extend(sound)));
        assert_eq!(heard, samples.map(|sample| sample as f32 / 32768.0));
        assert!(!read(Threes(vec![]), &mut |_| panic!("nothing came")));
    }

    #[test]
    fn the_next_recorder_gets_its_turn() {
        let (mut heard, mut tried) = (0, 0);
        let recorders = [Command::new("/nonexistent/recorder"), shell("exit 1"), shell("printf abcd"), shell("printf abcdef")];
        // It ended by itself: the microphone is gone.
        assert_eq!(
            Microphone::default().record_with(recorders, &mut |_| tried += 1, &mut |sound| heard += sound.len()),
            Err(Trouble::NoMicrophone)
        );
        assert_eq!((heard, tried), (2, 2));
        let none = [Command::new("/nonexistent/recorder")];
        assert_eq!(Microphone::default().record_with(none, &mut |_| (), &mut |_| ()), Err(Trouble::NoRecorder));
        assert_eq!(Microphone::default().record_with([shell("exit 1")], &mut |_| (), &mut |_| ()), Err(Trouble::NoMicrophone));
    }

    #[test]
    fn it_stops_when_told_to() {
        let microphone = Microphone::default();
        let start = std::time::Instant::now();
        // `exec`, or the shell's child would hold on to the pipe.
        assert_eq!(microphone.record_with([shell("printf ab; exec sleep 60")], &mut |_| (), &mut |_| microphone.stop()), Ok(()));
        assert!(start.elapsed().as_secs() < 30);
        assert_eq!(microphone.record_with([shell("printf ab")], &mut |_| (), &mut |_| panic!("it is off")), Ok(()));
    }
}
