//! Learning somebody's handwriting from their practice, from file to file:
//! `samples` in, `learned` out. `teach` does it, `verdict` says whether it
//! was any use. All of it can take a minute, so it belongs in the background.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::learned::{Learned, checksum};
use super::network::Network;
use super::samples::Samples;
use super::teach::{Lesson, teach};
use super::verdict::{Scores, is_aside, score};
use super::{MODEL, Reader, others, picture, symbols, threads};

/// Fewer lines than this have too little to teach, and to check with: from 10,
/// words were read better but numbers worse; from 20, numbers no longer got
/// worse on average.
pub const ENOUGH: usize = 20;

/// A line this many times as unlikely as the person's usual one, and at least
/// `FAR_OFF`, says something else: somebody wrote the wrong line and kept it.
/// Those were 8 to 90 per letter, and right ones no more than 2.4. It goes by
/// what is usual, as a hand that is hard to read is the one to learn.
const UNUSUAL: f32 = 8.0;
const FAR_OFF: f32 = 4.0;

/// How much of what was learned to try, in this order: the first that passes is
/// taken. All of it helps most. Less still helps, and forgets less, when all of
/// it is a little too much. Taking the best of them instead would go by luck,
/// with so few lines to check with.
const PARTS: [f32; 3] = [1.0, 0.75, 0.5];

/// Held while the files change, so that nothing learned meanwhile comes back
/// after they were deleted.
static FILES: Mutex<()> = Mutex::new(());

pub fn practice_file(folder: &Path) -> PathBuf {
    folder.join("handwriting-practice.txt")
}

fn learned_file(folder: &Path) -> PathBuf {
    folder.join("handwriting-learned.bin")
}

/// Set once nobody wants the result any more.
#[derive(Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn wanted(&self) -> bool {
        !self.0.load(Ordering::Relaxed)
    }
}

/// What came of learning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// Reading is better now: of so many letters set aside to check with, so
    /// many were read wrong before, and so many now.
    Better { letters: usize, before: usize, now: usize },
    /// The built-in network reads them as well, so it is used.
    NoBetter,
    /// The same, but until now it was one that had learned from the practice.
    BuiltInAgain,
    /// It couldn't be saved: this much was wrong.
    NotSaved(ErrorKind),
}

/// The network to read this person's writing with: the one that learned it,
/// or else the built-in one.
pub fn reader(folder: &Path) -> Option<Reader> {
    Learned::load(&learned_file(folder)).network.and_then(|network| Reader::load(&network)).or_else(Reader::new)
}

/// Learn from the practice in `folder`, unless that was done already, or there
/// is too little of it, or `cancel` stops it: then `None`.
pub fn learn(folder: &Path, cancel: &Cancel) -> Option<Outcome> {
    let samples = Samples::load(&practice_file(folder));
    let practice = checksum(samples.print().as_bytes());
    let mut learned = Learned::load(&learned_file(folder));
    if samples.len() < ENOUGH || !learned.may_learn(practice) {
        return None;
    }
    let save = |learned: &Learned| -> Option<Result<(), Outcome>> {
        let _held = FILES.lock().unwrap_or_else(PoisonError::into_inner);
        cancel.wanted().then(|| learned.save(&learned_file(folder)).map_err(|err| Outcome::NotSaved(err.kind())))
    };
    // First of all, so that it isn't tried again and again if it can't be
    // saved, or never comes to an end.
    learned.begin(practice);
    if let Err(failed) = save(&learned)? {
        return Some(failed);
    }
    let (better, outcome) = compare(&samples, learned.network.take(), cancel)?;
    learned.finish(better);
    Some(save(&learned)?.err().unwrap_or(outcome))
}

/// The network that reads these samples best, unless that is the built-in
/// one: a new one, or `earlier`, that learned from fewer of them.
fn compare(samples: &Samples, earlier: Option<Vec<u8>>, cancel: &Cancel) -> Option<(Option<Vec<u8>>, Outcome)> {
    let load = |network: &[u8]| Network::load(network, picture::CHANNELS, symbols::CLASSES);
    // The other cores are for what the user does meanwhile.
    let cores = threads::cores().div_ceil(2);
    let mut network = load(MODEL)?;
    let all: Vec<Lesson> = samples.iter().map(|sample| Lesson::new(&sample.text, &sample.strokes)).collect();
    let unlikely = threads::in_parallel_on(cores, &all, |lesson| unlikely_lesson(&network, lesson));
    let most = most_unlikely(&unlikely);
    let (mut aside, mut lessons) = (Vec::new(), Vec::new());
    for (i, (lesson, unlikely)) in all.into_iter().zip(unlikely).enumerate() {
        if unlikely > most {
            continue;
        }
        if is_aside(i) { aside.push(lesson) } else { lessons.push(lesson) }
    }
    let (others, check) = others::lessons();
    let scores = |network: &Network| Scores { theirs: score(network, &aside, cores), others: score(network, &check, cores) };

    let built_in = scores(&network);
    teach(&mut network, &lessons, &others, cores, &|| cancel.wanted())?;
    // As it is saved, since that is what will be used.
    let judge = |saved: Vec<u8>| {
        let found = scores(&load(&saved)?);
        found.better_than(&built_in).then_some((saved, found.theirs))
    };
    let before = load(MODEL)?;
    let new = PARTS.iter().find_map(|part| {
        let mut some = network.clone();
        some.go_back(&before, 1.0 - part);
        judge(some.save())
    });
    let had_learned = earlier.is_some();
    let best = new.into_iter().chain(earlier.and_then(judge)).min_by(|(_, a), (_, b)| a.loss.total_cmp(&b.loss));
    Some(match best {
        Some((network, now)) => (Some(network), Outcome::Better { letters: now.letters, before: built_in.theirs.wrong, now: now.wrong }),
        None if had_learned => (None, Outcome::BuiltInAgain),
        None => (None, Outcome::NoBetter),
    })
}

/// How unlikely, per letter, the built-in network finds it that `strokes` say
/// `text`. More than about 2 is hardly ever right.
pub fn unlikely(reader: &Reader, text: &str, strokes: &[super::Stroke]) -> f32 {
    unlikely_lesson(&reader.network, &Lesson::new(text, strokes))
}

fn unlikely_lesson(network: &Network, lesson: &Lesson) -> f32 {
    let found = score(network, std::slice::from_ref(lesson), 1);
    // With no room for the text, say, there is no answer.
    if found.letters == 0 { f32::INFINITY } else { found.loss }
}

/// How unlikely a line may be, given all of them, to be learned from.
fn most_unlikely(lines: &[f32]) -> f32 {
    let mut sorted = lines.to_vec();
    sorted.sort_by(f32::total_cmp);
    (UNUSUAL * sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)).max(FAR_OFF)
}

/// Delete the practice and what was learned from it. What is `underway` stops
/// without a result.
pub fn forget(folder: &Path, underway: Option<&Cancel>) -> Result<(), String> {
    if let Some(underway) = underway {
        underway.cancel();
    }
    let _held = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    let mut result = Ok(());
    for file in [practice_file(folder), learned_file(folder)] {
        // One that was being written when the computer went off is there too.
        for file in [file.with_extension("tmp"), file] {
            if let Err(err) = fs::remove_file(&file)
                && err.kind() != ErrorKind::NotFound
            {
                result = Err(format!("{}: {err}", file.display()));
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::Stroke;
    use super::super::tests::{folder, samples};
    use super::*;

    /// How wide somebody writes, and how far to the left it leans. Not every
    /// odd hand is learned from so few lines: this one is, which shows the
    /// whole way.
    const ODD: (f32, f32) = (1.6, 0.7);
    const USUAL: (f32, f32) = (1.0, 0.0);

    /// Some lines by somebody who writes like that.
    fn practise(folder: &Path, (wide, leaning): (f32, f32)) -> Samples {
        let odd = |stroke: &Stroke| stroke.iter().map(|(x, y)| (wide * x + leaning * y, *y)).collect();
        let mut practice = Samples::default();
        for (word, strokes) in samples(include_str!("../../tests/ink.txt")).into_iter().take(ENOUGH) {
            assert!(practice.put(&word, strokes.iter().map(odd).collect()));
        }
        assert_eq!(practice.len(), ENOUGH);
        practice.save(&practice_file(folder)).unwrap();
        practice
    }

    // cargo test --release somebody_who_writes_oddly
    #[test]
    #[cfg_attr(debug_assertions, ignore = "takes minutes unless it is optimized")]
    fn somebody_who_writes_oddly_is_read_better() {
        let folder = folder("learning");
        let practice = practise(&folder, ODD);
        let outcome = learn(&folder, &Cancel::default()).unwrap();
        let Outcome::Better { letters, before, now } = outcome else { panic!("{outcome:?}") };
        assert!(now <= before && before <= letters, "{outcome:?}");
        let (learned, built_in) = (reader(&folder).unwrap(), Reader::new().unwrap());
        let all = |reader: &Reader| practice.iter().map(|sample| unlikely(reader, &sample.text, &sample.strokes)).sum::<f32>();
        assert!(all(&learned) < 0.8 * all(&built_in), "{} {}", all(&learned), all(&built_in));
        // Once is enough.
        assert_eq!(learn(&folder, &Cancel::default()), None);
        // Now they write as the built-in network knows it: that is used again.
        practise(&folder, USUAL);
        assert_eq!(learn(&folder, &Cancel::default()), Some(Outcome::BuiltInAgain));
        assert_eq!(all(&reader(&folder).unwrap()), all(&built_in));
        forget(&folder, None).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert_eq!(all(&reader(&folder).unwrap()), all(&built_in));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_line_that_says_something_else_teaches_nothing() {
        let limit = most_unlikely(&[0.2, 0.6, 0.1, 9.0, 2.4]);
        assert!(2.4 < limit && limit < 8.0, "{limit}");
        // All of them are hard to read: that is what there is to learn.
        assert!(most_unlikely(&[3.0, 9.0, 4.0, 5.0]) > 9.0);
        assert!(most_unlikely(&[]) > 0.0 && most_unlikely(&[f32::NAN, f32::INFINITY]) > 0.0);
    }

    /// For tools/handwriting/personal.py: PKBOARD_PRACTICE names a folder with
    /// a practice file. What was learned from it is written there, if it is of
    /// use, as a network like the built-in one.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn learning_from_a_folder() {
        let folder = PathBuf::from(std::env::var("PKBOARD_PRACTICE").unwrap());
        let begun = std::time::Instant::now();
        let outcome = learn(&folder, &Cancel::default());
        println!("\nlearned\t{:.1}\t{outcome:?}", begun.elapsed().as_secs_f32());
        if let Some(network) = Learned::load(&learned_file(&folder)).network {
            fs::write(folder.join("network.bin"), network).unwrap();
        }
    }

    #[test]
    fn nothing_is_learned_from_too_little_or_against_somebodys_will() {
        let folder = folder("no-learning");
        let cancel = Cancel::default();
        assert_eq!(learn(&folder, &cancel), None);
        practise(&folder, ODD);
        forget(&folder, Some(&cancel)).unwrap();
        practise(&folder, ODD);
        assert_eq!(learn(&folder, &cancel), None);
        assert!(!learned_file(&folder).exists());
        // Files that can't be written are found out before the work.
        fs::create_dir(learned_file(&folder).with_extension("tmp")).unwrap();
        assert!(matches!(learn(&folder, &Cancel::default()), Some(Outcome::NotSaved(_))));
        assert!(forget(&folder, None).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
