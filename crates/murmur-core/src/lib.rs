//! Murmur's text pipeline, shared by every desktop platform.
//!
//! Ported from the macOS app (`Sources/Murmur/Personalization/TextRules.swift`,
//! `SpokenLists.swift`, `Cleanup/*.swift`, `Transcription/TranscriptionEngine.swift`).
//! Nothing in this crate touches the OS, so it is fully unit-tested on any machine.

pub mod app_context;
pub mod cleanup;
pub mod pipeline;
pub mod postprocess;
pub mod spoken_lists;
pub mod text_rules;

pub use app_context::{AppCategory, AppContext};
pub use cleanup::{CleanupContext, CleanupError, CleanupProvider};
pub use spoken_lists::SpokenList;
pub use text_rules::{Snippet, Tone, VocabularyEntry};

/// Unicode punctuation (the general category P*), matching Swift's `.punctuationCharacters`.
/// ASCII symbols such as `$ + < = > ^ \` | ~` are not punctuation.
pub(crate) fn is_punct(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation() && !"$+<=>^`|~".contains(c);
    }
    matches!(c,
        '\u{00A1}' | '\u{00A7}' | '\u{00AB}' | '\u{00B6}' | '\u{00B7}' | '\u{00BB}' | '\u{00BF}'
        | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}' | '\u{3001}'..='\u{3003}'
        | '\u{FF01}'..='\u{FF0F}')
}

pub(crate) fn trim_punct(s: &str) -> &str {
    s.trim_matches(is_punct)
}

/// Uppercases the first character.
pub(crate) fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
