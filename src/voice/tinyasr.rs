//! The TinyASR recogniser (third_party/tinyasr). One of its models does a handful of
//! languages, but one at a time, and has to be told which. So each sentence is
//! also given to its small network that tells languages apart, and is
//! recognised again if it was taken for another one.

use std::path::Path;

use tinyasr::{Event, Models, Options, Session, Word, lid};

use super::engine::{Engine, Heard, Pack, Recognizer};

/// Samples in a second.
const RATE: usize = 16000;

/// Where the files are: a fixed revision, so that they are always the same.
macro_rules! model {
    ($name:literal, $file:literal, $size:literal, $unpacked:literal, $sha256:literal, $unpacked_sha256:literal) => {
        Pack {
            name: $name,
            url: concat!(
                "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/",
                $file,
                ".gz"
            ),
            size: $size,
            unpacked: $unpacked,
            sha256: $sha256,
            unpacked_sha256: $unpacked_sha256,
        }
    };
}

/// Tells speech from silence.
const SPEECH: Pack = model!(
    "silero_vad.onnx",
    "silero_vad.onnx",
    1936861,
    2204103,
    "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
    "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31"
);

/// Tells languages apart.
const WHICH: Pack = model!(
    "tinylid.bin",
    "tinylid.bin",
    3877996,
    4443098,
    "40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876",
    "fd4535843d26625a3267b5ca269e145007c62188da718672930bb409653e64bc"
);

/// The models and their languages. English is in two: alone, it gets the first,
/// which made fewer mistakes in English.
#[rustfmt::skip]
const MODELS: &[(&[&str], Pack)] = &[
    (&["en", "ru", "uk"], model!("en-ru-uk.tzf", "en-ru-uk.tzf", 33400935, 38257705, "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53", "78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69")),
    (&["en", "es", "it", "pt"], model!("en-es-it-pt.tzf", "en-es-it-pt.tzf", 32201841, 36923569, "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20", "93d31b5893148bc52012611ad0075fd84d1b51eee5b32bac8fca39fa1c8afdf3")),
    (&["fr", "de"], model!("fr-de.tzf", "fr-de.tzf", 32274593, 37013290, "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226", "18d414e8063fc51930fde88790432d1072043f8a23962c494371471d3cdbb4dc")),
    (&["be"], model!("be.tzf", "be.tzf", 36771925, 41182431, "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744", "9a7deed4e0a6d5e9a6c700b4f50a450fccd0866c13aebea8cd6600aca3491e40")),
    (&["bg", "hr", "bs", "sl", "mk"], model!("bg-sr-hr-bs-sl-mk.tzf", "bg-sr-hr-bs-sl-mk.tzf", 36792910, 41178617, "5a0818f88129b4ca15a6e5684901329a056661d9b8b8025d69ac8bb242d9d189", "e368b3d48c6cf6d33f7b601eda3eed32c29240ac84ee03950daedcc41e4f9eb3")),
    (&["el"], model!("el.tzf", "el.tzf", 35845004, 40113843, "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361", "1812d4438bf59356ffc03658f2a6889b59a7dec00269f3735a0c7465e55c5c6a")),
    (&["hu", "fi", "et"], model!("hu-fi-et.tzf", "hu-fi-et.tzf", 37774766, 42240304, "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353", "0195c174615b8ebf537631b4d7e701afccb4267fbca371d0db6b58ab89790566")),
    (&["lt", "lv"], model!("lt-lv.tzf", "lt-lv.tzf", 36807639, 41175992, "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991", "6b9cd898258b9e7eef85879e0b41a2af56e91ca6975aa5a570ef3e5f3b388148")),
    (&["nl", "sv", "nb", "da", "is"], model!("nl-sv-no-da-is-af.tzf", "nl-sv-no-da-is-af.tzf", 38278216, 42774575, "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234", "e1e95c3cee91f2c3f812ef772588260b91312858924b791976af831baa1604be")),
    (&["pl", "cs", "sk"], model!("pl-cs-sk.tzf", "pl-cs-sk.tzf", 31813763, 39697123, "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd", "85fe86f3c4dd21c290d8e564def1b3c0b45c92590a39f17baf3205d16189ca84")),
    (&["ro", "sq"], model!("ro-sq.tzf", "ro-sq.tzf", 36809390, 41175750, "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91", "4e87e1938a0ec5c6e709c9e8188cb206e70c85abaa02097ce4ea2d7e6da335bf")),
    (&["tr"], model!("tr-az.tzf", "tr-az.tzf", 31313496, 37020527, "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78", "7026d94521e77c9a85daa14a24a5b255cb27fce9455de2bb4d1c92a3ff2cd3e6")),
];

/// What the models call a language.
fn code(language: &'static str) -> &'static str {
    if language == "nb" { "no" } else { language }
}

/// The fewest models that do these languages, by their places in `MODELS`, and
/// of each language which one does it.
fn choose(languages: &[&str]) -> Vec<(&'static str, usize)> {
    fn doing(language: &str) -> impl Iterator<Item = (usize, &'static (&'static [&'static str], Pack))> {
        MODELS.iter().enumerate().filter(move |(_, (known, _))| known.contains(&language))
    }
    let mut chosen: Vec<(&'static str, usize)> = Vec::new();
    // Those with no choice first: a model that has to be there anyway may do
    // the others too.
    let mut order: Vec<&str> = languages.to_vec();
    order.sort_by_key(|language| doing(language).count());
    for language in order {
        let there = |place: usize| chosen.iter().any(|(_, other)| *other == place);
        let found = doing(language).find(|(place, _)| there(*place)).or_else(|| doing(language).next());
        if let Some((place, (known, _))) = found
            && let Some(language) = known.iter().find(|known| **known == language)
        {
            chosen.push((language, place));
        }
    }
    chosen.sort_by_key(|(language, _)| languages.iter().position(|wanted| wanted == language));
    chosen.dedup();
    chosen
}

pub struct TinyAsr;

impl Engine for TinyAsr {
    fn name(&self) -> &'static str {
        "tinyasr"
    }

    fn title(&self) -> &'static str {
        "TinyASR"
    }

    fn knows(&self, language: &str) -> bool {
        MODELS.iter().any(|(languages, _)| languages.contains(&language))
    }

    fn packs(&self, languages: &[&str]) -> Vec<Pack> {
        let chosen = choose(languages);
        let mut places: Vec<usize> = chosen.iter().map(|(_, place)| *place).collect();
        places.sort();
        places.dedup();
        let which = (chosen.len() > 1).then_some(WHICH);
        let models: Vec<Pack> = places.into_iter().map(|place| MODELS[place].1).collect();
        if models.is_empty() { models } else { std::iter::once(SPEECH).chain(which).chain(models).collect() }
    }

    fn load(&self, folder: &Path, languages: &[&str]) -> Result<Box<dyn Recognizer>, String> {
        let speech = folder.join(SPEECH.name);
        let mut loaded: Vec<(usize, &'static Models)> = Vec::new();
        let mut spoken = Vec::new();
        for (language, place) in choose(languages) {
            let models = match loaded.iter().find(|(other, _)| *other == place) {
                Some((_, models)) => models,
                None => {
                    // A session borrows its models. They are needed until the
                    // worker ends, so they may as well stay.
                    let models: &'static Models = Box::leak(Box::new(Models::load_file(folder.join(MODELS[place].1.name), &speech)?));
                    loaded.push((place, models));
                    models
                }
            };
            spoken.push(Spoken { language, models });
        }
        let which = if spoken.len() > 1 {
            let mut which = lid::Model::from_file(folder.join(WHICH.name))?;
            which.set_vad(&std::fs::read(&speech).map_err(|err| err.to_string())?)?;
            Some(which)
        } else {
            None
        };
        Ok(Box::new(Listener::new(spoken, which)?))
    }
}

/// A language, and the model that does it.
#[derive(Clone, Copy)]
struct Spoken {
    language: &'static str,
    models: &'static Models,
}

impl Spoken {
    fn session(&self) -> Result<Session<'static>, String> {
        // Without `low_cpu` it took a quarter more time and made as many
        // mistakes.
        Session::new(self.models, code(self.language), Options { low_cpu: true, ..Options::default() })
    }
}

struct Listener {
    spoken: Vec<Spoken>,
    /// Only with more than one language.
    which: Option<lid::Model>,
    /// The language in use, by its place in `spoken`.
    current: usize,
    session: Session<'static>,
    /// The sound of the sentence being said, or the last bit of the silence
    /// before it. It began `begins` samples after the session did.
    sentence: Vec<f32>,
    begins: usize,
    /// When to look next which language it is, in samples of `sentence`.
    look_at: usize,
    told: bool,
    /// Some of the sentence is recognised already.
    begun: bool,
    /// Samples since the last look for speech.
    unheard: usize,
}

/// When to look which language a sentence is in, in seconds of its sound. The
/// earlier it turns out to be another, the less there is to hear again.
const LOOKS: [f32; 6] = [1.0, 1.6, 2.4, 3.2, 4.5, 6.5];
/// Samples of silence to keep: speech is noticed a moment after it began. After
/// as much silence, nothing more comes of what was said before it.
const SILENCE: usize = RATE * 3 / 2;
/// How often to look for speech while there are no words yet.
const LISTEN: usize = RATE / 2;
/// The most to keep of what brings no words, such as music.
const NOISE: usize = RATE * 20;

fn look_after(samples: usize) -> usize {
    LOOKS.iter().map(|seconds| (seconds * RATE as f32) as usize).find(|at| *at > samples).unwrap_or(usize::MAX)
}

/// Whether to change to a language that is `sure` (0 to 1) to be the one spoken
/// for `seconds`. Of less than a second nobody can tell, and of little more it
/// is often wrong, but then not sure of itself.
fn convinced(seconds: f32, sure: f32) -> bool {
    let needed = match seconds {
        ..1.0 => return false,
        ..2.0 => 0.9,
        ..4.0 => 0.7,
        _ => 0.5,
    };
    sure > needed
}

fn text(words: &[Word]) -> String {
    let mut text = String::new();
    for word in words {
        if !word.join && !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
    text
}

impl Listener {
    fn new(spoken: Vec<Spoken>, which: Option<lid::Model>) -> Result<Self, String> {
        let session = spoken.first().ok_or("no language to recognise")?.session()?;
        Ok(Listener {
            spoken,
            which,
            current: 0,
            session,
            sentence: Vec::new(),
            begins: 0,
            look_at: look_after(0),
            told: false,
            begun: false,
            unheard: 0,
        })
    }

    /// The place of the language that `sound` is in, if that is another one.
    fn other_language(&self, sound: &[f32]) -> Option<usize> {
        let which = self.which.as_ref()?;
        let speech = which.speech(sound)?;
        let seconds = speech.len() as f32 / RATE as f32;
        if !convinced(seconds, 1.0) {
            return None;
        }
        let candidates: Vec<&str> = self.spoken.iter().map(|spoken| code(spoken.language)).collect();
        let chances = which.restrict(&which.predict(&speech, lid::Mode::Fast), &candidates);
        let of = |language: &str| which.languages().iter().position(|known| known == language).and_then(|at| chances.get(at)).copied();
        let chances: Vec<f32> = candidates.iter().map(|language| of(language).unwrap_or(0.0)).collect();
        let (place, best) = chances.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
        // It is one of these, however much it sounds like yet another.
        let sure = best / chances.iter().sum::<f32>().max(f32::MIN_POSITIVE);
        (place != self.current && convinced(seconds, sure)).then_some(place)
    }

    /// Hear the sentence again in another language.
    fn change_language(&mut self, place: usize) -> Vec<Event> {
        let Ok(session) = self.spoken[place].session() else { return Vec::new() };
        self.current = place;
        self.session = session;
        self.begins = 0;
        self.told = false;
        self.session.push(&self.sentence)
    }

    /// `sentence` starts after the last word that is final.
    fn next_sentence(&mut self, last: Option<&Word>) {
        let Some(last) = last else { return };
        let ended = (last.end.max(0.0) * RATE as f32) as usize;
        self.forget(ended.saturating_sub(self.begins).min(self.sentence.len()));
    }

    /// Drop so much of the start of `sentence`.
    fn forget(&mut self, samples: usize) {
        if samples > 0 {
            self.sentence.drain(..samples);
            self.begins += samples;
            self.look_at = look_after(self.sentence.len());
        }
    }

    /// There are no words yet. Forget the silence before the sentence, but not
    /// its sound: a language it isn't in may bring no words at all.
    fn wait_for_words(&mut self, new: usize) -> Vec<Heard> {
        self.unheard += new;
        if self.unheard < LISTEN || self.sentence.len() <= SILENCE {
            return Vec::new();
        }
        self.unheard = 0;
        let quiet = self.sentence.len() - SILENCE;
        let speech = self.which.as_ref().and_then(|which| which.speech_ranges(&self.sentence)).unwrap_or_default();
        let keep_from = match (speech.first(), speech.last()) {
            (Some(_), Some((_, end))) if *end < quiet => {
                // It is over, and nothing came of it: the last chance.
                if let Some(place) = self.other_language(&self.sentence) {
                    let events = self.change_language(place);
                    return self.heard(events, false);
                }
                quiet
            }
            (Some((start, _)), _) => start.saturating_sub(LISTEN).max(self.sentence.len().saturating_sub(NOISE)),
            _ => quiet,
        };
        self.forget(keep_from);
        Vec::new()
    }

    /// Whether these events end a sentence.
    fn commits(events: &[Event]) -> bool {
        events.iter().any(|event| matches!(event, Event::Commit(words) if !words.is_empty()))
    }

    /// What to do about `events`. `ended`: the session has.
    fn heard(&mut self, mut events: Vec<Event>, ended: bool) -> Vec<Heard> {
        // Look again before anything is final.
        if Self::commits(&events)
            && let Some(place) = self.other_language(&self.sentence)
        {
            events = self.change_language(place);
            if ended {
                events.extend(self.session.finish());
            }
        }
        let mut heard = Vec::new();
        if !self.told && self.spoken.len() > 1 {
            self.told = true;
            heard.push(Heard::Language(self.spoken[self.current].language));
        }
        for event in events {
            match event {
                Event::Commit(words) if !words.is_empty() => {
                    self.next_sentence(words.last());
                    self.begun = false;
                    heard.push(Heard::Final(text(&words)));
                }
                Event::Partial { open, tail } => {
                    let soon = text(&[open, tail].concat());
                    self.begun = !soon.is_empty();
                    heard.push(Heard::Soon(soon));
                }
                Event::Commit(_) | Event::Replace(_) | Event::Eou { .. } => {}
            }
        }
        heard
    }
}

impl Recognizer for Listener {
    fn hear(&mut self, sound: &[f32]) -> Vec<Heard> {
        if self.which.is_some() {
            self.sentence.extend_from_slice(sound);
        }
        let mut events = self.session.push(sound);
        if self.sentence.len() >= self.look_at && !Self::commits(&events) {
            self.look_at = look_after(self.sentence.len());
            if let Some(place) = self.other_language(&self.sentence) {
                events = self.change_language(place);
            }
        }
        let mut heard = self.heard(events, false);
        if !self.begun && self.which.is_some() {
            heard.extend(self.wait_for_words(sound.len()));
        }
        heard
    }

    fn finish(&mut self) -> Vec<Heard> {
        let events = self.session.finish();
        let heard = self.heard(events, true);
        // A session that has ended hears nothing more.
        if let Ok(session) = self.spoken[self.current].session() {
            self.session = session;
        }
        self.sentence.clear();
        self.begins = 0;
        self.begun = false;
        self.look_at = look_after(0);
        heard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(languages: &[&str]) -> Vec<&'static str> {
        TinyAsr.packs(languages).iter().map(|pack| pack.name).collect()
    }

    #[test]
    fn only_what_the_languages_need_is_fetched() {
        // One language needs nobody to tell which it is.
        assert_eq!(names(&["it"]), ["silero_vad.onnx", "en-es-it-pt.tzf"]);
        assert_eq!(names(&["en"]), ["silero_vad.onnx", "en-ru-uk.tzf"]);
        // One model for both, whichever comes first.
        for both in [["en", "it"], ["it", "en"]] {
            assert_eq!(names(&both), ["silero_vad.onnx", "tinylid.bin", "en-es-it-pt.tzf"]);
        }
        assert_eq!(names(&["de", "en", "fr"]), ["silero_vad.onnx", "tinylid.bin", "en-ru-uk.tzf", "fr-de.tzf"]);
        assert_eq!(names(&["ca", "it"]), ["silero_vad.onnx", "en-es-it-pt.tzf"]);
        assert!(names(&["ca"]).is_empty() && !TinyAsr.knows("ca") && TinyAsr.knows("nb"));
    }

    #[test]
    fn languages_stay_in_their_order() {
        let chosen = |languages: &[&str]| choose(languages).iter().map(|(language, _)| *language).collect::<Vec<_>>();
        assert_eq!(chosen(&["en", "it", "ca", "de"]), ["en", "it", "de"]);
        assert_eq!(chosen(&["de", "it", "en"]), ["de", "it", "en"]);
    }

    #[test]
    fn a_short_word_doesnt_change_the_language() {
        assert!(!convinced(0.6, 1.0) && !convinced(1.5, 0.8) && convinced(1.5, 0.95));
        assert!(convinced(3.0, 0.75) && !convinced(8.0, 0.5) && convinced(8.0, 0.6));
        assert_eq!((look_after(0), look_after(RATE), look_after(60 * RATE)), (RATE, (1.6 * RATE as f32) as usize, usize::MAX));
    }

    #[test]
    fn words_are_joined_as_they_are_written() {
        let word = |text: &str, join| Word { text: text.into(), start: 0.0, end: 0.0, join };
        assert_eq!(text(&[word("Hello", false), word("world.", false), word("!", true)]), "Hello world.!");
        assert_eq!(text(&[]), "");
    }
}
