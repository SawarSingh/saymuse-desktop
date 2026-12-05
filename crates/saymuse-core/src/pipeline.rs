//! The order things happen in after Whisper returns text. Mirrors `DictationController.process`
//! in the Mac app, minus the OS calls: the app supplies the cleanup function.

use crate::cleanup::CleanupError;
use crate::spoken_lists::{detect_list, SpokenList};
use crate::text_rules::{self, Snippet, Tone, VocabularyEntry};
use crate::postprocess;
use serde::{Deserialize, Serialize};

/// The user's dictionary and snippets.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Personal {
    #[serde(default)]
    pub vocabulary: Vec<VocabularyEntry>,
    #[serde(default)]
    pub snippets: Vec<Snippet>,
}

impl Personal {
    pub fn vocabulary_words(&self) -> Vec<String> {
        self.vocabulary.iter().map(|e| e.word.trim().to_string()).filter(|w| !w.is_empty()).collect()
    }
}

/// Step 1, always on and instant: strip Whisper markers, undo Title Case, apply dictionary
/// spellings and remove filler sounds. `None` means nothing worth typing was heard.
pub fn prepare(heard: &str, personal: &Personal, remove_fillers: bool) -> Option<String> {
    let words = personal.vocabulary_words();
    let sentence_cased = text_rules::fix_title_case(&postprocess::basic(heard), &words);
    let mut raw = text_rules::apply_vocabulary(&sentence_cased, &personal.vocabulary);
    if remove_fillers {
        raw = text_rules::remove_fillers(&raw);
    }
    (!postprocess::is_likely_hallucination(&raw)).then_some(raw)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The whole dictation was a snippet trigger: type the expansion as is.
    Snippet(String),
    /// A dictated list: clean the intro, each item and the outro on their own.
    List(SpokenList),
    Text(String),
}

/// Step 2: decide what shape the text has.
pub fn plan(raw: &str, personal: &Personal, format_lists: bool) -> Plan {
    if let Some(s) = text_rules::match_snippet(raw, &personal.snippets) {
        return Plan::Snippet(s.expansion.clone());
    }
    if format_lists {
        if let Some(list) = detect_list(raw) {
            return Plan::List(list);
        }
    }
    Plan::Text(raw.to_string())
}

/// Step 3, per piece: dictionary spellings on AI output (models re-spell names), then the app's style.
pub fn finish_piece(piece: &str, cleaned: Option<&str>, personal: &Personal, tone: Tone) -> String {
    let out = match cleaned {
        Some(c) => text_rules::apply_vocabulary(c, &personal.vocabulary),
        None => piece.to_string(),
    };
    text_rules::apply_tone(&out, tone, &personal.vocabulary_words())
}

/// Small local models stay faithful on a few sentences but drop details on long passages, so
/// long dictations are cleaned one piece at a time (sequentially: Ollama mixed up answers to
/// concurrent requests in testing). A piece whose cleanup is rejected is kept as spoken.
pub fn clean_in_pieces(
    transcript: &str,
    mut clean: impl FnMut(&str) -> Result<String, CleanupError>,
) -> Result<String, CleanupError> {
    let pieces = text_rules::chunks(transcript);
    if pieces.len() == 1 {
        return clean(transcript);
    }
    let mut results = Vec::with_capacity(pieces.len());
    for piece in &pieces {
        match clean(piece) {
            Ok(text) => results.push(text),
            Err(CleanupError::Rejected(_)) => results.push(text_rules::minimal_tidy(piece)),
            Err(e) => return Err(e),
        }
    }
    Ok(results.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn personal() -> Personal {
        Personal {
            vocabulary: vec![VocabularyEntry::new("Kathryn", &["Catherine"])],
            snippets: vec![Snippet { trigger: "my email sign off".into(), expansion: "Best,\nK".into() }],
        }
    }

    #[test]
    fn prepare_runs_the_instant_fixes_in_order() {
        let out = prepare("[BLANK_AUDIO] Um, tell Catherine the the build is ready.", &personal(), true);
        assert_eq!(out.as_deref(), Some("Tell Kathryn the build is ready."));
        assert_eq!(prepare("Thank you.", &personal(), true), None);
        assert_eq!(prepare("Um, uh.", &personal(), true), None);
    }

    #[test]
    fn plan_picks_snippet_then_list_then_text() {
        assert_eq!(plan("My email sign-off.", &personal(), true), Plan::Snippet("Best,\nK".into()));
        assert!(matches!(plan("First, eggs. Second, milk.", &personal(), true), Plan::List(_)));
        assert!(matches!(plan("First, eggs. Second, milk.", &personal(), false), Plan::Text(_)));
    }

    #[test]
    fn finish_piece_respells_and_applies_tone() {
        let p = personal();
        assert_eq!(finish_piece("x", Some("Ask Catherine."), &p, Tone::Casual), "Ask Kathryn");
        assert_eq!(finish_piece("Kathryn said hi.", None, &p, Tone::VeryCasual), "Kathryn said hi");
    }

    #[test]
    fn long_dictations_keep_rejected_pieces_as_spoken() {
        let text = (1..=6)
            .map(|i| format!("after that I went to place number {i} and bought some things for the house"))
            .collect::<Vec<_>>()
            .join(" ");
        let mut calls = 0;
        let out = clean_in_pieces(&text, |piece| {
            calls += 1;
            if calls == 2 { Err(CleanupError::Rejected("no".into())) } else { Ok(format!("[{piece}]")) }
        })
        .unwrap();
        assert!(calls > 2);
        assert!(out.starts_with('['));
        assert!(out.contains(" After that"), "rejected piece is tidied by hand: {out}");
        assert_eq!(clean_in_pieces(&text, |_| Err(CleanupError::NotRunning)), Err(CleanupError::NotRunning));
    }
}
