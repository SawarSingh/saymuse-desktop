//! Rule-based text fixes. Port of `TextRules.swift`.

use crate::{capitalize_first, is_punct, trim_punct};
use fancy_regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::LazyLock;

/// How a dictation should read once it's typed. Applied per app category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Formal,
    Casual,
    VeryCasual,
}

impl Tone {
    pub fn title(self) -> &'static str {
        match self {
            Tone::Formal => "Formal",
            Tone::Casual => "Casual",
            Tone::VeryCasual => "Very casual",
        }
    }

    /// Guidance given to the cleanup model.
    pub fn prompt_guidance(self) -> &'static str {
        match self {
            Tone::Formal => "Use complete sentences with standard capitalization and punctuation.",
            Tone::Casual => "Keep it relaxed and conversational, like a chat message. Standard capitalization; no period at the very end.",
            Tone::VeryCasual => "Keep it relaxed like a quick text: lowercase sentence starts (keep names and \"I\" capitalized) and no period at the very end.",
        }
    }
}

/// A word or name Saymuse should always spell your way. `misheard` holds spellings the speech
/// model produced instead, which are replaced automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VocabularyEntry {
    pub word: String,
    #[serde(default)]
    pub misheard: Vec<String>,
}

impl VocabularyEntry {
    pub fn new(word: &str, misheard: &[&str]) -> Self {
        Self { word: word.into(), misheard: misheard.iter().map(|s| s.to_string()).collect() }
    }
}

/// Say the trigger phrase on its own and Saymuse types the expansion instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub trigger: String,
    pub expansion: String,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid regex")
}

/// `replace_all` that never fails (fancy-regex can hit its backtrack limit on odd input; the
/// text is then left as it was).
fn replace_all(regex: &Regex, text: &str, rep: &str) -> String {
    regex.try_replacen(text, 0, rep).map(|c| c.into_owned()).unwrap_or_else(|_| text.to_string())
}

// MARK: Vocabulary

/// Replaces known mis-hearings with the dictionary spelling and fixes the casing of dictionary words.
pub fn apply_vocabulary(text: &str, entries: &[VocabularyEntry]) -> String {
    let mut result = text.to_string();
    for entry in entries {
        let word = entry.word.trim();
        if word.is_empty() {
            continue;
        }
        for variant in entry.misheard.iter().map(String::as_str).chain(std::iter::once(word)) {
            let v = variant.trim();
            if v.is_empty() {
                continue;
            }
            let pattern = format!(r"(?i)(?<![\p{{L}}\p{{N}}]){}(?![\p{{L}}\p{{N}}])", fancy_regex::escape(v));
            let Ok(regex) = Regex::new(&pattern) else { continue };
            if let Ok(out) = regex.try_replacen(&result, 0, fancy_regex::NoExpand(word)) {
                result = out.into_owned();
            }
        }
    }
    result
}

// MARK: Title Case glitch

/// Whisper occasionally Title Cases A Whole Transcript. When most words are capitalized,
/// switch back to sentence case, keeping "I", acronyms and dictionary words.
pub fn fix_title_case(text: &str, keep: &[String]) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let letters: Vec<&&str> = words.iter().filter(|w| w.chars().next().is_some_and(char::is_alphabetic)).collect();
    if letters.len() < 6 {
        return text.to_string();
    }
    let capitalized = letters.iter().filter(|w| w.chars().next().unwrap().is_uppercase()).count();
    if (capitalized as f64) / (letters.len() as f64) <= 0.6 {
        return text.to_string();
    }

    let keep_lower: HashSet<String> = keep.iter().map(|k| k.to_lowercase()).collect();
    let mut out: Vec<String> = Vec::new();
    let mut sentence_start = true;
    for raw in words {
        let mut word = raw.to_string();
        let bare = trim_punct(raw);
        let is_i = bare == "I" || bare.starts_with("I'") || bare.starts_with("I’");
        let is_acronym = bare.chars().count() > 1 && bare == bare.to_uppercase() && bare.chars().any(char::is_alphabetic);
        if !sentence_start && !is_i && !is_acronym && !keep_lower.contains(&bare.to_lowercase()) {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                if first.is_uppercase() {
                    word = first.to_lowercase().collect::<String>() + chars.as_str();
                }
            }
        }
        if let Some(last) = word.chars().last() {
            sentence_start = ".!?".contains(last);
        }
        out.push(word);
    }
    out.join(" ")
}

// MARK: Filler sounds

const FILLER_SOUNDS: &str = r"(?:u+[hm]+|e+r+m*|a+h+|h+m+|m+h*m+|hurm|uhm)";

/// Short words people stutter on. Repeats of other words ("very very", "had had") are kept.
const STUTTER_WORDS: &[&str] = &[
    "the", "a", "an", "i", "to", "and", "of", "in", "it", "we", "you", "so", "but", "or", "is", "are", "was", "my",
    "for", "on", "at", "with", "this", "if", "be", "can", "will",
];

/// Extra words that mark a repeated two-word phrase as a stutter ("does that, does that").
const PHRASE_STUTTER_WORDS: &[&str] =
    &["that", "does", "do", "did", "what", "how", "there", "they", "he", "she", "have", "has", "think", "mean"];

static FILLER_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?i),?\s*(?<![\p{{L}}\p{{N}}'’]){FILLER_SOUNDS}(?![\p{{L}}\p{{N}}'’])\s*(?:,|\.\.\.|…)?"
    ))
});
static STUTTER_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)(?<![\p{L}\p{N}])(\p{L}+)(?:,?\s+\1)+(?![\p{L}\p{N}])"));
static PHRASE_STUTTER_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)(?<![\p{L}\p{N}])([\p{L}']+\s+[\p{L}']+)(?:,?\s+\1)+(?![\p{L}\p{N}])"));
static TIDY: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (re(r"(,\s*)+,"), ","),           // ", ,"
        (re(r"^[\s,.;:]+"), ""),          // leading punctuation left by a removed filler
        (re(r"([.!?])\s*,"), "$1"),       // "sentence., next"
        (re(r",\s*([.!?])"), "$1"),       // "word, ."
        (re(r",(?=\S)"), ", "),           // ",word"
        (re(r"\s+([,.!?])"), "$1"),       // "word ,"
        (re(r"[\s,]+$"), ""),             // trailing commas
        (re(r"\s{2,}"), " "),
    ]
});

/// Collapses each repeat matched by `regex` to one copy when `keep(group1)` says it's a stutter.
fn collapse_repeats(text: &str, regex: &Regex, is_stutter: impl Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let mut last = 0;
    for caps in regex.captures_iter(text) {
        let Ok(caps) = caps else { break };
        let whole = caps.get(0).unwrap();
        let unit = caps.get(1).unwrap().as_str();
        if !is_stutter(unit) {
            continue;
        }
        out.push_str(&text[last..whole.start()]);
        out.push_str(unit);
        last = whole.end();
    }
    out.push_str(&text[last..]);
    out
}

/// Removes filler *sounds* (um, uh, er, hmm) and stuttered repeats ("the, the report").
/// Deliberately leaves words that are only sometimes fillers ("like", "you know", "I mean");
/// telling those apart needs a language model, which the cleanup step provides.
pub fn remove_fillers(text: &str) -> String {
    let mut t = replace_all(&FILLER_RE, text, ",");
    t = collapse_repeats(&t, &STUTTER_RE, |w| STUTTER_WORDS.contains(&w.to_lowercase().as_str()));
    t = collapse_repeats(&t, &PHRASE_STUTTER_RE, |phrase| {
        phrase
            .to_lowercase()
            .split_whitespace()
            .any(|w| STUTTER_WORDS.contains(&w) || PHRASE_STUTTER_WORDS.contains(&w))
    });
    for (regex, template) in TIDY.iter() {
        t = replace_all(regex, &t, template);
    }
    capitalize_sentence_starts(t.trim())
}

/// Capitalizes the first letter of the text and after . ! ?
fn capitalize_sentence_starts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut capitalize_next = true;
    for ch in text.chars() {
        if capitalize_next && ch.is_alphabetic() {
            out.extend(ch.to_uppercase());
            capitalize_next = false;
        } else {
            out.push(ch);
            if ".!?".contains(ch) {
                capitalize_next = true;
            } else if !ch.is_whitespace() {
                capitalize_next = false;
            }
        }
    }
    out
}

// MARK: Long dictations

/// Words that may start a new thought in run-on speech, where a long transcript can be split.
const BREAK_WORDS: &[&str] = &["after", "then", "so", "but", "also", "because", "here", "anyway"];
const AND_BREAK_FOLLOWERS: &[&str] = &["then", "i", "also", "after", "we", "here", "now"];

/// Splits a transcript into pieces of roughly 20…45 words, at sentence ends when there is
/// punctuation, else before words like "after that" / "and then" / "so".
pub fn chunks(text: &str) -> Vec<String> {
    chunks_with(text, 20, 45)
}

pub fn chunks_with(text: &str, target: usize, max_words: usize) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() <= max_words {
        return vec![text.to_string()];
    }
    let bare = |w: &str| trim_punct(&w.to_lowercase()).to_string();
    let mut pieces: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if current.len() >= target {
            let previous_ends_sentence =
                current.last().and_then(|w| w.chars().last()).is_some_and(|c| ".!?".contains(c));
            let w = bare(word);
            let next = words.get(i + 1).map(|n| bare(n)).unwrap_or_default();
            let is_break = previous_ends_sentence
                || BREAK_WORDS.contains(&w.as_str())
                || (w == "and" && AND_BREAK_FOLLOWERS.contains(&next.as_str()));
            if is_break || current.len() >= max_words {
                pieces.push(std::mem::take(&mut current));
            }
        }
        current.push(word);
    }
    // Don't leave a tiny tail on its own.
    if !current.is_empty() {
        if current.len() < 8 && !pieces.is_empty() {
            pieces.last_mut().unwrap().extend(current);
        } else {
            pieces.push(current);
        }
    }
    pieces.into_iter().map(|p| p.join(" ")).collect()
}

/// Fallback formatting for a piece kept as spoken: capital first letter, final period.
pub fn minimal_tidy(text: &str) -> String {
    let t = text.trim();
    if t.is_empty() {
        return String::new();
    }
    let mut t = capitalize_first(t);
    if !t.ends_with(['.', '!', '?']) {
        t.push('.');
    }
    t
}

/// Words that carry little meaning, ignored when checking nothing important was lost.
const LIGHT_WORDS: &[&str] = &[
    "like", "just", "really", "actually", "basically", "literally", "okay", "yeah", "well", "right", "know", "mean",
    "kind", "sort", "maybe", "some", "that", "this", "there", "then", "they", "them", "their", "what", "when",
    "which", "with", "have", "were", "been", "from", "into", "also", "very", "going", "gonna", "wanna", "thing",
    "things", "stuff", "will", "would", "could", "should", "about", "after", "before", "here", "only", "even",
    "still", "because", "while", "where", "those", "these", "other", "more", "much", "many", "your", "than", "does",
    "doing", "done", "want", "wait", "said", "went", "came", "come", "goes", "make", "made", "take", "took", "give",
    "gave", "away", "back", "again", "today", "morning", "think", "thinking", "guess", "sure", "please",
];

fn letter_runs(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// Meaningful words (4+ letters, not glue words), deduplicated, in order.
pub fn content_words(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    letter_runs(text)
        .into_iter()
        .filter(|w| w.chars().count() >= 4 && !LIGHT_WORDS.contains(&w.as_str()))
        .filter(|w| seen.insert(w.clone()))
        .collect()
}

fn prefix4(s: &str) -> String {
    s.chars().take(4).collect()
}

/// Spoken numbers, which a cleanup model may rightly write as digits ("ten thirty" → "10:30").
const NUMBER_WORDS: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty",
    "fifty", "sixty", "seventy", "eighty", "ninety", "hundred", "thousand", "million", "billion", "half", "quarter",
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh",
    "twelfth", "thirteenth", "fourteenth", "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth",
    "twentieth", "thirtieth",
];

pub(crate) fn is_number_word(word: &str) -> bool {
    NUMBER_WORDS.contains(&word)
}

/// Phrases a speaker uses to correct themselves ("to Priya, no wait, to Ananya").
const CORRECTION_MARKERS: &[&[&str]] = &[
    &["no", "wait"], &["wait", "no"], &["no", "sorry"], &["sorry"], &["i", "mean"], &["or", "rather"],
    &["actually", "no"], &["no", "no"],
];

/// Words spoken just before a self-correction (up to three), which a cleanup may rightly drop.
fn corrected_away(original: &str) -> HashSet<String> {
    let words = letter_runs(original);
    let mut out = HashSet::new();
    for i in 0..words.len() {
        for marker in CORRECTION_MARKERS {
            let end = i + marker.len();
            if end <= words.len() && words[i..end].iter().zip(marker.iter()).all(|(w, m)| w == m) {
                out.extend(words[i.saturating_sub(3)..i].iter().cloned());
            }
        }
    }
    out
}

/// Meaningful words in `original` with no counterpart in `cleaned`. Matching is by the first
/// four letters, so "fetch" → "fetched" or "10 30" → "10:30" don't count as missing. Spoken
/// numbers don't count when the cleanup wrote digits, nor do words the speaker corrected away.
pub fn missing_content_words(original: &str, cleaned: &str) -> Vec<String> {
    let prefixes: HashSet<String> = letter_runs(cleaned).iter().map(|w| prefix4(w)).collect();
    let has_digits = cleaned.chars().any(|c| c.is_ascii_digit());
    let corrected = corrected_away(original);
    content_words(original)
        .into_iter()
        .filter(|w| !prefixes.contains(&prefix4(w)))
        .filter(|w| !(has_digits && NUMBER_WORDS.contains(&w.as_str())))
        .filter(|w| !corrected.contains(w))
        .collect()
}

// MARK: Snippets

pub fn normalized(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A snippet fires when the whole dictation is its trigger phrase ("my address", "sign off").
pub fn match_snippet<'a>(text: &str, snippets: &'a [Snippet]) -> Option<&'a Snippet> {
    let spoken = normalized(text);
    if spoken.is_empty() {
        return None;
    }
    snippets.iter().find(|s| {
        let trigger = normalized(&s.trigger);
        !trigger.is_empty() && trigger == spoken
    })
}

// MARK: Tone

pub fn apply_tone(text: &str, tone: Tone, keep_capitalized: &[String]) -> String {
    if tone == Tone::Formal {
        return text.to_string();
    }
    let mut t = text.trim().to_string();
    // Drop one final period ("…" and "?"/"!" stay).
    if t.ends_with('.') && !t.ends_with("..") {
        t.pop();
    }
    if tone != Tone::VeryCasual {
        return t;
    }

    // Lowercase the first word of each sentence unless it's "I…", an acronym, or a dictionary word.
    let keep: HashSet<String> = keep_capitalized.iter().map(|k| k.to_lowercase()).collect();
    let chars: Vec<char> = t.chars().collect();
    let mut output = String::with_capacity(t.len());
    let mut at_sentence_start = true;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if at_sentence_start && ch.is_alphabetic() {
            let mut end = i;
            while end < chars.len() && (chars[end].is_alphabetic() || chars[end] == '\'' || chars[end] == '’') {
                end += 1;
            }
            let word: String = chars[i..end].iter().collect();
            let is_i = word == "I" || word.starts_with("I'") || word.starts_with("I’");
            let is_acronym = word.chars().count() > 1 && word == word.to_uppercase();
            if is_i || is_acronym || keep.contains(&word.to_lowercase()) {
                output.push_str(&word);
            } else {
                let mut wc = word.chars();
                let first = wc.next().unwrap();
                output.extend(first.to_lowercase());
                output.push_str(wc.as_str());
            }
            i = end;
            at_sentence_start = false;
            continue;
        }
        output.push(ch);
        if ".!?\n".contains(ch) {
            at_sentence_start = true;
        } else if !ch.is_whitespace() && !"\"“(".contains(ch) {
            at_sentence_start = false;
        }
        i += 1;
    }
    output
}

// MARK: Learning from corrections

/// Looks at how the user edited a field right after Saymuse typed into it. If they replaced a
/// word or short phrase *inside the dictated text* with a similar-looking one (fixing a
/// misheard name, say), returns (what was heard, what they meant).
///
/// The desktop app has no portable way to read another app's text field, so automatic learning
/// isn't wired up yet; the rule is kept (and tested) for when it is.
pub fn correction(inserted: &str, before: &str, after: &str) -> Option<(String, String)> {
    let b: Vec<char> = before.chars().collect();
    let a: Vec<char> = after.chars().collect();
    if b == a {
        return None;
    }
    let mut p = 0;
    while p < b.len().min(a.len()) && b[p] == a[p] {
        p += 1;
    }
    let mut s = 0;
    while s < b.len().min(a.len()) - p && b[b.len() - 1 - s] == a[a.len() - 1 - s] {
        s += 1;
    }
    let is_word_char = |c: char| c.is_alphanumeric() || c == '\'' || c == '’' || c == '-';
    while p > 0 && is_word_char(b[p - 1]) {
        p -= 1;
    }
    while s > 0 && is_word_char(b[b.len() - s]) {
        s -= 1;
    }
    let trim = |chars: &[char]| -> String {
        chars.iter().collect::<String>().trim_matches(|c: char| c.is_whitespace() || is_punct(c)).to_string()
    };
    let heard = trim(&b[p..b.len() - s]);
    let corrected = trim(&a[p..a.len() - s]);
    if heard.is_empty() || corrected.is_empty() || heard == corrected {
        return None;
    }

    // The edit must fall inside the text Saymuse inserted.
    let trimmed_insert = inserted.trim();
    if trimmed_insert.is_empty() {
        return None;
    }
    let byte_start = before.rfind(trimmed_insert)?;
    let start = before[..byte_start].chars().count();
    let end = start + trimmed_insert.chars().count();
    if p < start || b.len() - s > end {
        return None;
    }

    // Short, word-like and similar: a spelling fix, not a rewrite.
    let hw = heard.split_whitespace().count();
    let cw = corrected.split_whitespace().count();
    if !(1..=3).contains(&hw) || !(1..=3).contains(&cw) {
        return None;
    }
    let allowed = |c: char| c.is_alphanumeric() || c.is_whitespace() || "'’-.&+".contains(c);
    if !corrected.chars().all(allowed) || !corrected.chars().any(char::is_alphabetic) {
        return None;
    }
    let distance = levenshtein(&heard.to_lowercase(), &corrected.to_lowercase());
    let ratio = distance as f64 / heard.chars().count().max(corrected.chars().count()) as f64;
    if ratio > 0.67 {
        return None;
    }
    Some((heard, corrected))
}

pub fn levenshtein(x: &str, y: &str) -> usize {
    let a: Vec<char> = x.chars().collect();
    let b: Vec<char> = y.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    // Vocabulary

    #[test]
    fn replaces_misheard_spellings() {
        let entries = [VocabularyEntry::new("Sean", &["Shawn", "Shaun"])];
        assert_eq!(apply_vocabulary("Tell Shawn and shaun hi.", &entries), "Tell Sean and Sean hi.");
    }

    #[test]
    fn fixes_casing_of_dictionary_words() {
        let entries = [VocabularyEntry::new("WhisperKit", &[])];
        assert_eq!(apply_vocabulary("We use whisperkit here", &entries), "We use WhisperKit here");
    }

    #[test]
    fn does_not_replace_inside_other_words() {
        let entries = [VocabularyEntry::new("Al", &["al"])];
        assert_eq!(apply_vocabulary("I'll call Al about the alarm.", &entries), "I'll call Al about the alarm.");
    }

    #[test]
    fn vocabulary_with_regex_characters_is_literal() {
        let entries = [VocabularyEntry::new("C++", &["c plus plus"])];
        assert_eq!(apply_vocabulary("I write c plus plus daily", &entries), "I write C++ daily");
        let entries = [VocabularyEntry::new("$1 deal", &["dollar deal"])];
        assert_eq!(apply_vocabulary("a dollar deal", &entries), "a $1 deal");
    }

    // Snippets

    #[test]
    fn snippet_matches_whole_dictation_ignoring_punctuation() {
        let snippets = [Snippet { trigger: "my calendar link".into(), expansion: "https://cal.example/me".into() }];
        assert_eq!(match_snippet("My calendar link.", &snippets).map(|s| s.expansion.as_str()), Some("https://cal.example/me"));
        assert!(match_snippet("Send them my calendar link please.", &snippets).is_none());
    }

    // Tone

    #[test]
    fn formal_leaves_text_alone() {
        assert_eq!(apply_tone("See you at 4.", Tone::Formal, &[]), "See you at 4.");
    }

    #[test]
    fn casual_drops_final_period_only() {
        assert_eq!(apply_tone("Sounds good. See you at 4.", Tone::Casual, &[]), "Sounds good. See you at 4");
        assert_eq!(apply_tone("Are you coming?", Tone::Casual, &[]), "Are you coming?");
        assert_eq!(apply_tone("Well...", Tone::Casual, &[]), "Well...");
    }

    #[test]
    fn very_casual_lowercases_sentence_starts_but_keeps_names_and_i() {
        let out = apply_tone("Hey, I think so. Sean said NASA is fine. Great.", Tone::VeryCasual, &s(&["Sean"]));
        assert_eq!(out, "hey, I think so. Sean said NASA is fine. great");
    }

    // Corrections

    #[test]
    fn learns_misheard_name_fix() {
        let inserted = "Can you send it to Shawn tomorrow?";
        let before = format!("Notes: {inserted} ");
        let after = "Notes: Can you send it to Sean tomorrow? ";
        assert_eq!(correction(inserted, &before, after), Some(("Shawn".into(), "Sean".into())));
    }

    #[test]
    fn learns_multi_word_fix() {
        let inserted = "I love using whisper flow every day.";
        let fix = correction(inserted, inserted, "I love using Wispr Flow every day.");
        assert_eq!(fix, Some(("whisper flow".into(), "Wispr Flow".into())));
    }

    #[test]
    fn ignores_rewrites_and_edits_outside_the_dictation() {
        let inserted = "Meet me tomorrow.";
        assert_eq!(correction(inserted, inserted, "Meet me Monday."), None);
        assert_eq!(correction(inserted, &format!("Hi Shawn. {inserted}"), &format!("Hi Sean. {inserted}")), None);
        assert_eq!(correction(inserted, inserted, &format!("{inserted} Thanks!")), None);
    }

    // Fillers

    fn check(input: &str, expected: &str) {
        assert_eq!(remove_fillers(input), expected, "input: {input:?}");
    }

    #[test]
    fn removes_filler_sounds() {
        check("Um, so, uh, I was thinking we could, um, meet on Tuesday.", "So, I was thinking we could, meet on Tuesday.");
        check(
            "I think we should, uh, you know, push it to, like, next week.",
            "I think we should, you know, push it to, like, next week.",
        );
        check("Hmm, let me check, er, I'll get back to you.", "Let me check, I'll get back to you.");
        check("HURM let me check.", "Let me check.");
        check("It's fine. Uh, see you then.", "It's fine. See you then.");
    }

    #[test]
    fn removes_stutters() {
        check("Can you send me the, the report?", "Can you send me the report?");
        check("I I think so.", "I think so.");
        check("The the report is ready.", "The report is ready.");
    }

    #[test]
    fn keeps_real_words() {
        check("That's very very good, and he had had enough.", "That's very very good, and he had had enough.");
        check("The umbrella is in the hummus aisle.", "The umbrella is in the hummus aisle.");
        check("Erm is not a word but Emma is.", "Is not a word but Emma is.");
        check("Say ahh", "Say");
        check("Hello hello hello", "Hello hello hello");
    }

    #[test]
    fn no_leading_punctuation_after_removed_filler() {
        check("Um. So I was thinking.", "So I was thinking.");
    }

    #[test]
    fn repeated_two_word_phrase() {
        check("Does that does that work for you?", "Does that work for you?");
        check("I think, I think we should go.", "I think we should go.");
        check("Bye now bye now!", "Bye now bye now!");
    }

    // Title case

    #[test]
    fn fixes_title_cased_transcript() {
        assert_eq!(
            fix_title_case("So I Was Thinking We Could Move The Demo To Friday. Does That Work For NASA?", &s(&["Friday"])),
            "So I was thinking we could move the demo to Friday. Does that work for NASA?"
        );
    }

    #[test]
    fn leaves_normal_text_alone() {
        let normal = "Please ask Jaskaran to send the Saymuse build to Harpreet before the demo.";
        assert_eq!(fix_title_case(normal, &[]), normal);
    }

    // Long dictations

    #[test]
    fn short_text_is_one_piece() {
        assert_eq!(chunks("See you at four tomorrow."), vec!["See you at four tomorrow."]);
    }

    #[test]
    fn splits_run_on_speech_at_natural_breaks() {
        let text = (1..=6)
            .map(|i| format!("after that I went to place number {i} and bought some things for the house"))
            .collect::<Vec<_>>()
            .join(" ");
        let pieces = chunks(&text);
        assert!(pieces.len() > 1);
        assert_eq!(pieces.join(" "), text, "splitting must not lose or reorder words");
        for piece in &pieces[1..] {
            assert!(piece.starts_with("after") || piece.starts_with("and"), "{piece}");
        }
        for piece in &pieces {
            assert!(piece.split(' ').count() <= 53);
        }
    }

    #[test]
    fn detects_dropped_details() {
        let said = "and then I went to my dentist appointment which was at 10 30 am I went there and got my last sets of aligners";
        let dropped = "And then I went to my dentist appointment at 10:30 am.";
        let kept = "And then I went to my dentist appointment, which was at 10:30 AM. I went there and got my last sets of aligners.";
        let mut missing = missing_content_words(said, dropped);
        missing.sort();
        assert_eq!(missing, s(&["aligners", "last", "sets"]));
        assert!(missing_content_words(said, kept).is_empty());
    }

    #[test]
    fn numbers_written_as_digits_are_not_missing() {
        assert!(missing_content_words("meet at ten thirty tomorrow morning", "Meet at 10:30 tomorrow morning.").is_empty());
        // Without digits in the result, a dropped number still counts.
        assert_eq!(missing_content_words("meet at ten thirty tomorrow morning", "Meet tomorrow morning."), s(&["thirty"]));
    }

    #[test]
    fn words_corrected_away_are_not_missing() {
        let said = "send the invoice to Priya no wait to Ananya by five pm";
        assert!(missing_content_words(said, "Send the invoice to Ananya by 5 PM.").is_empty());
        // Without a correction, dropping a name is still caught.
        let said = "send the invoice to Priya and Ananya by five pm";
        assert_eq!(missing_content_words(said, "Send the invoice to Ananya by 5 PM."), s(&["priya"]));
    }

    #[test]
    fn minimal_tidy_capitalizes_and_ends_sentence() {
        assert_eq!(minimal_tidy("so we went home"), "So we went home.");
        assert_eq!(minimal_tidy("Is it done?"), "Is it done?");
    }

    #[test]
    fn levenshtein_distance() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
    }
}
