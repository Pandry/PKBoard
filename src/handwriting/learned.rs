//! What was learned from somebody's handwriting, as a file: a whole network
//! in place of the built-in one, and what it was made from. It counts only for
//! that built-in network, so a new one starts over, from the same practice.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use super::MODEL;
use crate::config::write_atomic;

/// How the file starts: what it is, and the version of its format.
const MARK: &[u8; 8] = b"PKBhand1";
/// The mark, two checksums, how far it got, and the checksum of it all.
const HEAD: usize = 8 + 8 + 8 + 1 + 8;
/// How often to try to learn from the same practice, if it never came to an
/// end: the program was quit, or there wasn't enough memory.
pub const TRIES: u8 = 3;
const DONE: u8 = u8::MAX;

/// Tells contents apart, not more: nobody gains from forging these.
pub fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| (sum ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Learned {
    /// The checksum of the practice that was last learned from.
    practice: u64,
    /// How often that was begun, or DONE.
    tries: u8,
    /// What to use instead of the built-in network, if that is better.
    pub network: Option<Vec<u8>>,
}

impl Learned {
    /// Nothing, if there is no file, it is damaged, or was made for another
    /// built-in network.
    pub fn load(path: &Path) -> Learned {
        let mut bytes = Vec::new();
        let most = (HEAD + MODEL.len()) as u64;
        // One more, to notice what is too long.
        let read = File::open(path).and_then(|file| file.take(most + 1).read_to_end(&mut bytes));
        read.ok().and_then(|_| Learned::parse(&bytes)).unwrap_or_default()
    }

    fn parse(bytes: &[u8]) -> Option<Learned> {
        let (mut head, network) = bytes.split_at_checked(HEAD)?;
        if head.split_off(..8)? != MARK || !(network.is_empty() || network.len() == MODEL.len()) {
            return None;
        }
        let whole = checksum(network) ^ checksum(&bytes[..HEAD - 8]);
        let mut number = || head.split_off(..8)?.try_into().ok().map(u64::from_le_bytes);
        let (built_in, practice) = (number()?, number()?);
        let tries = *head.split_off_first()?;
        let sum = u64::from_le_bytes(head.try_into().ok()?);
        let network = (!network.is_empty()).then(|| network.to_vec());
        (sum == whole && built_in == checksum(MODEL)).then_some(Learned { practice, tries, network })
    }

    /// Only the user can read it, as it says something about their writing.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let network = self.network.as_deref().unwrap_or_default();
        let mut bytes = MARK.to_vec();
        bytes.extend(checksum(MODEL).to_le_bytes());
        bytes.extend(self.practice.to_le_bytes());
        bytes.push(self.tries);
        bytes.extend((checksum(network) ^ checksum(&bytes)).to_le_bytes());
        bytes.extend(network);
        write_atomic(path, bytes)
    }

    /// Whether there is something to learn from this practice.
    pub fn may_learn(&self, practice: u64) -> bool {
        self.practice != practice || self.tries < TRIES
    }

    /// Learning from this practice begins. What was learned before stays
    /// until it is done.
    pub fn begin(&mut self, practice: u64) {
        self.tries = if self.practice == practice { self.tries.saturating_add(1) } else { 1 };
        self.practice = practice;
    }

    /// It came to an end: `network` is the better one, if there is one.
    pub fn finish(&mut self, network: Option<Vec<u8>>) {
        self.tries = DONE;
        self.network = network;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn what_was_learned_comes_back_and_is_private() {
        let folder = super::super::tests::folder("learned");
        let path = folder.join("learned.bin");
        assert_eq!(Learned::load(&path), Learned::default());
        let mut learned = Learned::default();
        assert!(learned.may_learn(7));
        learned.begin(7);
        learned.finish(Some(MODEL.to_vec()));
        learned.save(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Learned::load(&path), learned);
        // Done with that practice, but not with another.
        assert!(!learned.may_learn(7) && learned.may_learn(8));
        learned.begin(8);
        assert!(learned.network.is_some(), "the old one is good until then");
        learned.finish(None);
        learned.save(&path).unwrap();
        assert_eq!(Learned::load(&path), learned);
        assert!(!learned.may_learn(8));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn learning_that_never_ends_is_given_up() {
        let mut learned = Learned::default();
        for _ in 0..TRIES {
            assert!(learned.may_learn(7));
            learned.begin(7);
        }
        assert!(!learned.may_learn(7) && learned.may_learn(8));
    }

    #[test]
    fn damaged_files_count_as_none() {
        let folder = super::super::tests::folder("damaged");
        let path = folder.join("learned.bin");
        let mut learned = Learned::default();
        learned.begin(7);
        learned.finish(Some(MODEL.to_vec()));
        learned.save(&path).unwrap();
        let good = std::fs::read(&path).unwrap();
        assert!(Learned::parse(&good).is_some());
        for cut in (0..HEAD + 5).chain([good.len() / 2, good.len() - 1]) {
            assert!(Learned::parse(&good[..cut]).is_none(), "{cut}");
        }
        for at in (0..HEAD).chain([HEAD, good.len() / 2, good.len() - 1]) {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(Learned::parse(&bad).is_none(), "{at}");
        }
        // Nor is a huge one read to its end.
        std::fs::File::create(&path).unwrap().set_len(1 << 40).unwrap();
        assert_eq!(Learned::load(&path), Learned::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn it_counts_only_for_the_network_it_was_made_from() {
        let mut learned = Learned::default();
        learned.begin(7);
        learned.finish(None);
        let folder = super::super::tests::folder("other-network");
        let path = folder.join("learned.bin");
        learned.save(&path).unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        // As one made for another network, and whole.
        bytes[8] ^= 1;
        let sum = checksum(&[]) ^ checksum(&bytes[..HEAD - 8]);
        bytes[HEAD - 8..].copy_from_slice(&sum.to_le_bytes());
        assert_eq!(Learned::parse(&bytes), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
