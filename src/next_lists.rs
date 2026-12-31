//! The built-in lists of what often comes next, from `next.bin`: after one
//! word, after two, and at the start of a sentence.
//!
//! tools/next_words/build.py writes the file and describes it. It names its
//! words itself, so it also works beside an older or different `words.txt`: a
//! word that isn't in the dictionary is left out. Anything damaged makes the
//! whole file count as missing.

use std::collections::HashMap;

const MAGIC: &[u8] = b"PKBoard next words 1\n";
/// Instead of a word: the start of a sentence, or no word before the last.
const START: u16 = 0xFFFF;
const NONE: u16 = 0xFFFE;
/// What a word counts for that is only known after the last word, when others
/// are known after the last two.
const SHORTER: f32 = 0.4;

/// What comes before the next word. Words are places in the dictionary.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Start,
    After(usize),
}

#[derive(Clone, Default)]
pub struct NextLists {
    /// The dictionary's place of each word of the file.
    words: Vec<Option<u32>>,
    /// And back.
    numbers: HashMap<u32, u16>,
    /// The word before the last and the last word, sorted. The entries of
    /// one start where those of the one before it end.
    contexts: Vec<([u16; 2], u32)>,
    /// A word, and -16 times the logarithm of its share.
    entries: Vec<(u16, u8)>,
}

impl NextLists {
    /// `find`: the place of a word in the dictionary.
    pub fn read(mut data: &[u8], find: impl Fn(&str) -> Option<usize>) -> Option<NextLists> {
        data = data.strip_prefix(MAGIC)?;
        let mut count = || Some(u32::from_le_bytes(*take(&mut data, 4)?.first_chunk()?) as usize);
        let (words, contexts, entries) = (count()?, count()?, count()?);
        if words > NONE as usize {
            return None;
        }
        let mut lists = NextLists::default();
        for number in 0..words {
            let end = data.iter().position(|byte| *byte == b'\n')?;
            let place = find(std::str::from_utf8(take(&mut data, end)?).ok()?).map(|place| place as u32);
            take(&mut data, 1)?;
            lists.words.push(place);
            lists.numbers.extend(place.map(|place| (place, number as u16)));
        }
        let table = take(&mut data, contexts.checked_mul(5)?)?;
        if data.len() != entries.checked_mul(3)? {
            return None;
        }
        let mut end = 0;
        for &[a, b, c, d, len] in table.as_chunks().0 {
            end += len as u32;
            lists.contexts.push(([u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])], end));
        }
        lists.entries = data.as_chunks().0.iter().map(|&[a, b, cost]| (u16::from_le_bytes([a, b]), cost)).collect();
        (end as usize == entries && lists.contexts.is_sorted_by(|a, b| a.0 < b.0)).then_some(lists)
    }

    /// The words of the dictionary have moved: `moved` tells where to.
    pub fn move_words(&mut self, moved: &HashMap<u32, u32>) {
        for place in &mut self.words {
            *place = place.and_then(|place| moved.get(&place).copied());
        }
        self.numbers = self.words.iter().zip(0..).filter_map(|(place, number)| Some(((*place)?, number))).collect();
    }

    /// The words that often come after `last`, and the logarithm of how
    /// likely each is there. What is known after both `earlier` and `last`
    /// comes first, then what is known after `last` alone.
    pub fn after(&self, earlier: Option<Place>, last: Place) -> Vec<(usize, f32)> {
        let Some(last) = self.number(last) else { return Vec::new() };
        let mut found = earlier.and_then(|earlier| self.number(earlier)).map_or(Vec::new(), |earlier| self.list([earlier, last]));
        let known = found.len();
        let less = if known > 0 { SHORTER.ln() } else { 0.0 };
        for (word, share) in self.list([NONE, last]) {
            if !found[..known].iter().any(|(other, _)| *other == word) {
                found.push((word, share + less));
            }
        }
        found
    }

    fn number(&self, place: Place) -> Option<u16> {
        match place {
            Place::Start => Some(START),
            Place::After(word) => self.numbers.get(&u32::try_from(word).ok()?).copied(),
        }
    }

    fn list(&self, context: [u16; 2]) -> Vec<(usize, f32)> {
        let Ok(at) = self.contexts.binary_search_by_key(&context, |(context, _)| *context) else { return Vec::new() };
        let start = at.checked_sub(1).map_or(0, |before| self.contexts[before].1);
        let entries = self.entries.get(start as usize..self.contexts[at].1 as usize).unwrap_or_default();
        let word = |&(number, cost): &(u16, u8)| Some(((*self.words.get(number as usize)?)? as usize, cost as f32 / -16.0));
        entries.iter().filter_map(word).collect()
    }
}

/// The first `count` bytes of `data`, which goes on after them.
fn take<'a>(data: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (taken, rest) = data.split_at_checked(count)?;
    *data = rest;
    Some(taken)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A file with these lists: "a b" or "b" or "^" (a sentence's start), and
    /// what comes next with its cost.
    pub fn file(lists: &[(&str, &[(&str, u8)])]) -> Vec<u8> {
        let mut words: Vec<&str> = lists.iter().flat_map(|(context, next)| context.split(' ').chain(next.iter().map(|n| n.0))).collect();
        words.retain(|word| *word != "^");
        words.sort();
        words.dedup();
        let number = |word: &str| if word == "^" { START } else { words.iter().position(|w| *w == word).unwrap() as u16 };
        let mut rows: Vec<_> = lists
            .iter()
            .map(|(context, next)| (context.split_once(' ').map_or_else(|| [NONE, number(context)], |(a, b)| [number(a), number(b)]), next))
            .collect();
        rows.sort();
        let entries: Vec<_> = rows.iter().flat_map(|(_, next)| next.iter()).collect();
        let mut out = MAGIC.to_vec();
        for count in [words.len(), rows.len(), entries.len()] {
            out.extend((count as u32).to_le_bytes());
        }
        words.iter().for_each(|word| out.extend(format!("{word}\n").bytes()));
        for ([a, b], next) in &rows {
            out.extend([a.to_le_bytes(), b.to_le_bytes()].concat());
            out.push(next.len() as u8);
        }
        for (word, cost) in entries {
            out.extend(number(word).to_le_bytes());
            out.push(*cost);
        }
        out
    }

    /// The words of a file, in lowercase, and as "a b" which comes right after
    /// which anywhere: in what the lists follow, or as a suggestion.
    pub fn words_and_pairs(data: &[u8]) -> std::collections::HashSet<String> {
        let words = std::cell::RefCell::new(Vec::new());
        let number = |word: &str| {
            words.borrow_mut().push(word.to_lowercase());
            Some(words.borrow().len() - 1)
        };
        let lists = NextLists::read(data, number).unwrap();
        let words = words.into_inner();
        let mut found = std::collections::HashSet::new();
        for ([earlier, last], _) in &lists.contexts {
            // The start of a sentence is none.
            let Some(last_word) = words.get(*last as usize) else { continue };
            found.extend(words.get(*earlier as usize).map(|earlier| format!("{earlier} {last_word}")));
            found.extend(lists.list([*earlier, *last]).iter().map(|(next, _)| format!("{last_word} {}", words[*next])));
        }
        found.extend(words);
        found
    }

    #[test]
    fn words_and_pairs_are_read_from_every_place() {
        let expected = ["a", "b", "c", "d", "e", "x", "a b", "a c", "a d", "a e", "a x", "b a"];
        assert_eq!(words_and_pairs(&file(LISTS)), expected.map(String::from).into());
    }

    /// "a" is word 0, "b" 1 and so on; there is no "x".
    fn find(word: &str) -> Option<usize> {
        "abcde".find(word)
    }

    const LISTS: &[(&str, &[(&str, u8)])] =
        &[("^", &[("a", 16)]), ("^ a", &[("d", 32)]), ("a", &[("b", 16), ("c", 32), ("x", 40)]), ("b a", &[("c", 0), ("e", 8)])];

    #[test]
    fn two_words_come_before_one() {
        let lists = NextLists::read(&file(LISTS), find).unwrap();
        let (a, b) = (Place::After(0), Place::After(1));
        assert_eq!(lists.after(None, a), [(1, -1.0), (2, -2.0)]);
        // "b" is as likely as before times 0.4.
        let found = lists.after(Some(b), a);
        assert_eq!(found[..2], [(2, 0.0), (4, -0.5)]);
        assert!(found.len() == 3 && found[2].0 == 1 && (found[2].1 + 1.916).abs() < 0.001, "{found:?}");
        // Nothing known after both: as after one.
        assert_eq!(lists.after(Some(a), a), lists.after(None, a));
        assert_eq!(lists.after(None, Place::Start), [(0, -1.0)]);
        assert_eq!(lists.after(Some(Place::Start), a)[0], (3, -2.0));
        assert!(lists.after(None, b).is_empty() && lists.after(None, Place::After(9)).is_empty());
    }

    #[test]
    fn the_lists_follow_words_that_move() {
        let mut lists = NextLists::read(&file(LISTS), find).unwrap();
        // "b" is gone.
        lists.move_words(&HashMap::from([(0, 5), (2, 7), (3, 8), (4, 9)]));
        assert_eq!(lists.after(None, Place::After(5)), [(7, -2.0)]);
        assert!(lists.after(None, Place::After(0)).is_empty());
    }

    #[test]
    fn a_damaged_file_is_no_file() {
        let good = file(LISTS);
        for end in 0..good.len() {
            assert!(NextLists::read(&good[..end], find).is_none(), "cut at {end}");
        }
        assert!(NextLists::read(&[&good[..], b"."].concat(), find).is_none());
        assert!(NextLists::read(b"how to:8957 many:4371\n", find).is_none());
        // Changed in one place, it may still read, but must not panic.
        for at in 0..good.len() {
            for byte in [0, 1, 0x7F, 0xFF] {
                let mut bad = good.clone();
                bad[at] = byte;
                let Some(lists) = NextLists::read(&bad, find) else { continue };
                for place in [Place::Start, Place::After(0), Place::After(1)] {
                    lists.after(Some(place), Place::After(0));
                    lists.after(None, place);
                }
            }
        }
    }
}
