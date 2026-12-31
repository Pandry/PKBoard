//! What a press outside the writing area does to a word that is written but not
//! typed yet.

use crate::layout::{ESC, KEY_BACKSPACE, Key, Kind, Target};

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    /// The word stays as it is.
    None,
    /// Its last stroke goes.
    UndoStroke,
    /// All of it goes.
    RubOut,
    /// It is typed, and the press has done its job: a word brings a space.
    Type,
    /// It is typed, and then the key does what it always does.
    TypeFirst,
}

/// `key` is the key `target` is, if it is one.
pub fn effect(target: Target, key: Option<&Key>) -> Effect {
    match (target, key.map(|key| &key.kind)) {
        (_, Some(Kind::Write)) => Effect::None,
        (_, Some(Kind::UndoStroke)) => Effect::UndoStroke,
        (Target::Esc, _) => Effect::RubOut,
        _ if key.is_some_and(|key| key.code == KEY_BACKSPACE) => Effect::RubOut,
        (_, Some(Kind::Space)) => Effect::Type,
        (Target::Key(..) | Target::Handwriting | Target::Emoji | Target::Numpad, _) => Effect::TypeFirst,
        _ => Effect::None,
    }
}

/// The key to press only once the words being read are typed: any that types
/// something, or changes what the next one types. The others act at once.
pub fn waits(target: Target, key: Option<Key>) -> Option<Key> {
    let at_once = |kind: &Kind| {
        matches!(
            kind,
            Kind::Write
                | Kind::UndoStroke
                | Kind::Prompt
                | Kind::Practice(_)
                | Kind::Symbols
                | Kind::Pane(_)
                | Kind::Language
                | Kind::Resize
                | Kind::Blank
                | Kind::Header(_)
        )
    };
    if target == Target::Esc { Some(ESC) } else { key.filter(|key| !at_once(&key.kind)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::KEY_ENTER;

    #[test]
    fn keys_that_type_wait_for_the_words_before_them() {
        let pane = crate::layout::load(super::super::PANE).unwrap();
        for key in pane.iter().flatten() {
            let types = matches!(key.kind, Kind::Text(_) | Kind::Space | Kind::Special(_));
            assert_eq!(waits(Target::Key(1, 0), Some(key.clone())).is_some(), types, "{key:?}");
        }
        assert_eq!(waits(Target::Esc, None), Some(ESC));
        assert_eq!(waits(Target::Suggestion(0), None), None);
    }

    #[test]
    fn each_press_does_its_part() {
        let pane = crate::layout::load(super::super::PANE).unwrap();
        let on = |is: &dyn Fn(&Key) -> bool| effect(Target::Key(1, 0), Some(pane.iter().flatten().find(|key| is(key)).unwrap()));
        assert_eq!(on(&|key| key.kind == Kind::Write), Effect::None);
        assert_eq!(on(&|key| key.kind == Kind::UndoStroke), Effect::UndoStroke);
        assert_eq!(on(&|key| key.kind == Kind::Space), Effect::Type);
        assert_eq!(on(&|key| key.kind == Kind::Symbols), Effect::TypeFirst);
        assert_eq!(on(&|key| key.kind == Kind::Text(",".into())), Effect::TypeFirst);
        assert_eq!(on(&|key| key.code == KEY_BACKSPACE), Effect::RubOut);
        assert_eq!(on(&|key| key.code == KEY_ENTER), Effect::TypeFirst);
        for (target, expected) in [
            (Target::Esc, Effect::RubOut),
            (Target::Handwriting, Effect::TypeFirst),
            (Target::Emoji, Effect::TypeFirst),
            (Target::Numpad, Effect::TypeFirst),
            // It changes the word before this one.
            (Target::Suggestion(0), Effect::None),
            (Target::Move, Effect::None),
            (Target::Settings, Effect::None),
        ] {
            assert_eq!(effect(target, None), expected, "{target:?}");
        }
    }
}
