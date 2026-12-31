//! What the keyboard and its worker tell each other, one line each.

use super::bands::BANDS;
use super::trouble::Trouble;

/// From the keyboard. The end of the lines means: stop at once, forget it all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The first line. On the command line everyone could read it.
    Start { engine: String, languages: Vec<String> },
    /// Everything said so far is final. Keep listening.
    Flush,
    /// The same, and that was all.
    Stop,
}

/// From the worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// The process that has the microphone, so that the keyboard can end it
    /// itself.
    Recorder(u32),
    /// How loud it is (see `levels`), many times a second.
    Level(u8),
    /// How much of it is at which pitch, from low to high, 0 to 100 each (see
    /// `balance`). As often as `Level`.
    Bands([u8; BANDS]),
    /// The language it recognises now, by its code.
    Language(String),
    /// What is being said, so far. Replaces the last one.
    Soon(String),
    /// It is typed as it stands.
    Final(String),
    /// Everything said before `Asked::Flush` is out.
    Flushed,
    /// Everything is, and the worker ends.
    Done,
    /// The worker ends because of this.
    Failed(Trouble),
}

impl Asked {
    pub fn line(&self) -> String {
        match self {
            Asked::Start { engine, languages } => format!("start {engine} {}\n", languages.join(",")),
            Asked::Flush => "flush\n".into(),
            Asked::Stop => "stop\n".into(),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let mut parts = line.trim().split(' ');
        match (parts.next()?, parts.next(), parts.next()) {
            ("start", Some(engine), Some(languages)) => {
                Some(Asked::Start { engine: engine.into(), languages: languages.split(',').map(str::to_string).collect() })
            }
            ("flush", None, None) => Some(Asked::Flush),
            ("stop", None, None) => Some(Asked::Stop),
            _ => None,
        }
    }
}

/// `text` without what would end its line, or press a key when typed.
fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_control() || c.is_whitespace()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// As many as there have to be, each no more than 100.
fn bands(text: &str) -> Option<[u8; BANDS]> {
    let all: Option<Vec<u8>> = text.split(',').take(BANDS + 1).map(|band| band.parse().ok().filter(|band| *band <= 100)).collect();
    all?.try_into().ok()
}

impl Said {
    pub fn line(&self) -> String {
        match self {
            Said::Recorder(process) => format!("recorder {process}\n"),
            Said::Level(level) => format!("level {level}\n"),
            Said::Bands(bands) => format!("bands {}\n", bands.map(|band| band.to_string()).join(",")),
            Said::Language(code) => format!("language {code}\n"),
            Said::Soon(text) => format!("soon {}\n", one_line(text)),
            Said::Final(text) => format!("final {}\n", one_line(text)),
            Said::Flushed => "flushed\n".into(),
            Said::Done => "done\n".into(),
            Said::Failed(trouble) => format!("failed {}\n", trouble.name()),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let line = line.trim_end_matches('\n');
        let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
        Some(match what {
            "recorder" => Said::Recorder(rest.parse().ok()?),
            "level" => Said::Level(rest.parse::<u8>().ok()?.min(100)),
            "bands" => Said::Bands(bands(rest)?),
            "language" => Said::Language(rest.into()),
            "soon" => Said::Soon(one_line(rest)),
            "final" => Said::Final(one_line(rest)),
            "flushed" => Said::Flushed,
            "done" => Said::Done,
            "failed" => Said::Failed(Trouble::parse(rest)?),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_arrives() {
        for said in [
            Said::Recorder(1234),
            Said::Level(42),
            Said::Bands(std::array::from_fn(|band| band as u8 * 9)),
            Said::Language("it".into()),
            Said::Soon(String::new()),
            Said::Final("Perché no?".into()),
            Said::Flushed,
            Said::Done,
            Said::Failed(Trouble::NoMicrophone),
        ] {
            assert_eq!(Said::parse(&said.line()), Some(said));
        }
        for asked in [Asked::Start { engine: "tinyasr".into(), languages: vec!["en".into(), "it".into()] }, Asked::Flush, Asked::Stop] {
            assert_eq!(Asked::parse(&asked.line()), Some(asked));
        }
    }

    #[test]
    fn a_text_is_one_line_and_presses_no_keys() {
        assert_eq!(Said::Final("a\nfinal b\u{1b}[A\tc ".into()).line(), "final a final b [A c\n");
        assert_eq!(Said::parse("final a\u{8}b"), Some(Said::Final("a b".into())));
    }

    #[test]
    fn nonsense_is_nothing() {
        for line in ["", "level", "level x", "recorder", "recorder -1", "level 300", "failed because", "hello there"] {
            assert_eq!(Said::parse(line), None, "{line}");
        }
        let bands = |count: usize, last: &str| Said::parse(&format!("bands {}{last}", "7,".repeat(count - 1)));
        assert_eq!(bands(BANDS, "100"), Some(Said::Bands(std::array::from_fn(|band| if band + 1 < BANDS { 7 } else { 100 }))));
        for (count, last) in
            [(BANDS - 1, "7"), (BANDS + 1, "7"), (99999, "7"), (BANDS, "101"), (BANDS, "-1"), (BANDS, ""), (BANDS, "x"), (1, "")]
        {
            assert_eq!(bands(count, last), None, "{count} {last}");
        }
        for line in ["", "start", "start tinyasr", "stop now", "quit"] {
            assert_eq!(Asked::parse(line), None, "{line}");
        }
    }
}
