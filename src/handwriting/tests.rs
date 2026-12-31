use super::*;

/// "word WORD", then its strokes as "x,y x,y", as `samples` in
/// tools/handwriting/samples.py writes them.
pub fn samples(text: &str) -> Vec<(String, Vec<Stroke>)> {
    let mut out: Vec<(String, Vec<Stroke>)> = Vec::new();
    for line in text.lines() {
        if let Some(word) = line.strip_prefix("word ") {
            out.push((word.into(), Vec::new()));
        } else if let Some((_, strokes)) = out.last_mut() {
            let number = |n: &str| n.parse::<f32>().unwrap();
            strokes.push(line.split(' ').filter_map(|p| p.split_once(',')).map(|(x, y)| (number(x), number(y))).collect());
        }
    }
    out
}

/// A word list of data/, sorted, and what joins words in it.
type WordList = (Vec<(String, f32)>, Vec<String>);

fn dictionary(text: &str) -> WordList {
    let (mut words, mut joining) = (Vec::new(), Vec::new());
    for (word, count) in text.lines().filter_map(|line| line.split_once(' ')) {
        match word.strip_suffix('*') {
            Some(joins) => joining.push(joins.to_string()),
            None => words.push((word.to_string(), count.parse::<f32>().unwrap().ln())),
        }
    }
    words.sort_by_cached_key(|(word, _)| crate::language::unaccented(word));
    let total = words.iter().map(|(_, used)| used.exp()).sum::<f32>().ln();
    words.iter_mut().for_each(|(_, used)| *used -= total);
    (words, joining)
}

fn read(reader: &Reader, strokes: &[Stroke], dictionaries: &[WordList]) -> Vec<String> {
    let reading = reader.read(strokes).unwrap();
    let prepared = dictionaries.iter().map(|(words, joining)| {
        let joining = joining.iter().map(String::as_str).collect();
        Dictionary::new(words.iter().map(|(word, used)| Candidate { word, used: *used }), joining)
    });
    reading
        .choose(reading.words(&prepared.collect::<Vec<_>>(), f32::MIN, 5, &mut { usize::MAX }), 5)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}

#[test]
fn words_by_people_it_never_saw_are_read() {
    let reader = Reader::new().unwrap();
    // Both at once, as for someone who writes both.
    let dictionaries = [include_str!("../../data/words.txt"), include_str!("../../data/words.it.txt")].map(dictionary);
    let ink = samples(include_str!("../../tests/ink.txt"));
    assert!(ink.len() >= 10);
    // Several at once are for `phrase`, and a dash is no word.
    for (word, strokes) in ink.into_iter().filter(|(word, _)| !word.contains([' ', '-'])) {
        assert_eq!(read(&reader, &strokes, &dictionaries).first(), Some(&word));
    }
}

#[test]
fn what_was_written_can_always_be_picked() {
    let ink = samples(include_str!("../../tests/ink.txt"));
    let (_, strokes) = ink.iter().find(|(word, _)| word == "minimum").unwrap();
    let reading = Reader::new().unwrap().read(strokes).unwrap();
    let written = reading.literal();
    let similar = ["minima", "mininum", "minimun"].map(|word| Candidate { word, used: -10.0 });
    assert!(similar.iter().all(|other| other.word != written));
    let found = reading.choose(reading.words(&[Dictionary::new(similar.into_iter(), Vec::new())], f32::MIN, 3, &mut { usize::MAX }), 3);
    assert!(found.len() == 3 && found[2].0 == written, "{found:?}");
}

#[test]
fn any_scribble_is_harmless() {
    let reader = Reader::new().unwrap();
    let dictionaries = [dictionary(include_str!("../../data/words.txt"))];
    let zigzag = |n: usize, high: f32| (0..n).map(|i| (i as f32 * 3.0, if i % 2 == 0 { 0.0 } else { high })).collect::<Stroke>();
    for ink in [vec![vec![(5.0, 5.0)]], vec![vec![]; 3], vec![zigzag(5000, 1.0)], vec![zigzag(300, 900.0); 200]] {
        if ink.iter().any(|stroke| !stroke.is_empty()) {
            assert!(read(&reader, &ink, &dictionaries).len() <= 5);
        }
    }
    assert!(reader.read(&[]).is_none());
}

/// An empty folder of its own for a test, to be removed at its end.
pub fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("pkboard-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}
