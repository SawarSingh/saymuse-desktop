//! Small fixes applied to every Whisper transcript. Port of `TranscriptPostProcessor`.

use fancy_regex::Regex;
use std::sync::LazyLock;

static MARKERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[[^\]]*\]|\((?:music|applause|silence|inaudible|laughs?|sighs?)\)").unwrap()
});
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Removes non-speech markers like `[BLANK_AUDIO]`, `(music)` or `[inaudible]` and collapses whitespace.
pub fn basic(text: &str) -> String {
    let t = MARKERS.replace_all(text, "");
    SPACES.replace_all(&t, " ").trim().to_string()
}

/// Whisper tends to "hear" these on near-silent clips.
pub fn is_likely_hallucination(text: &str) -> bool {
    let normalized = text.trim_matches(|c: char| crate::is_punct(c) || c.is_whitespace()).to_lowercase();
    ["", "you", "thank you", "thanks for watching", "thank you for watching", "bye"].contains(&normalized.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_non_speech_markers() {
        assert_eq!(basic(" [BLANK_AUDIO] Hello (music)  there [inaudible]"), "Hello there");
    }

    #[test]
    fn flags_silence_hallucinations() {
        assert!(is_likely_hallucination("Thank you."));
        assert!(is_likely_hallucination("  "));
        assert!(!is_likely_hallucination("Thank you for the help."));
    }
}
