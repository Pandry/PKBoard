//! What can go wrong with voice typing, and how to say it. Never what was
//! said, nor the words of another program, which might have that.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoCurl,
    Offline,
    Refused,
    Interrupted,
    WrongFile,
    DiskFull,
    Disk,
    /// Nobody is told: voice typing was switched off meanwhile.
    Stopped,
    NoRecorder,
    NoMicrophone,
    /// Some of the files changed on the disk. They are gone now.
    Damaged,
    /// The files are as they should be, but the engine can't use them.
    Unusable,
    Crashed,
}

const ALL: &[(Trouble, &str, &str)] = &[
    (Trouble::NoCurl, "no-curl", "Voice typing needs the program curl"),
    (Trouble::Offline, "offline", "No connection to get the speech files"),
    (Trouble::Refused, "refused", "The server refused the speech files"),
    (Trouble::Interrupted, "interrupted", "The download broke off"),
    (Trouble::WrongFile, "wrong-file", "The wrong speech files came"),
    (Trouble::DiskFull, "disk-full", "No room on the disk for the speech files"),
    (Trouble::Disk, "disk", "Could not save the speech files"),
    (Trouble::Stopped, "stopped", ""),
    (Trouble::NoRecorder, "no-recorder", "Voice typing needs pw-record or parec"),
    (Trouble::NoMicrophone, "no-microphone", "No microphone found"),
    (Trouble::Damaged, "damaged", "The speech files were damaged"),
    (Trouble::Unusable, "unusable", "Could not load the speech files"),
    (Trouble::Crashed, "crashed", "Voice typing stopped by itself"),
];

impl Trouble {
    /// For people. The strip adds how to try again.
    pub fn text(self) -> &'static str {
        ALL.iter().find(|(trouble, ..)| *trouble == self).map_or("", |(_, _, text)| text)
    }

    /// For the lines between the worker and the keyboard.
    pub fn name(self) -> &'static str {
        ALL.iter().find(|(trouble, ..)| *trouble == self).map_or("", |(_, name, _)| name)
    }

    pub fn parse(name: &str) -> Option<Trouble> {
        ALL.iter().find(|(_, known, _)| *known == name).map(|(trouble, ..)| *trouble)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_trouble_has_words() {
        for (trouble, name, text) in ALL {
            assert_eq!((trouble.name(), Trouble::parse(name)), (*name, Some(*trouble)));
            assert_eq!(text.is_empty(), *trouble == Trouble::Stopped);
        }
        assert_eq!(Trouble::parse("nonsense"), None);
    }
}
