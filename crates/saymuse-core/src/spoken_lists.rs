//! Dictated lists ("first…, second…") typed as bullet points. Port of `SpokenLists.swift`.

use crate::capitalize_first;
use fancy_regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenList {
    pub intro: Option<String>,
    pub items: Vec<String>,
    pub outro: Option<String>,
    pub numbered: bool,
}

impl SpokenList {
    /// Plain-text list that renders as a list in Markdown apps and reads cleanly everywhere else.
    pub fn formatted(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        if let Some(intro) = self.intro.as_deref().filter(|s| !s.is_empty()) {
            lines.push(intro.to_string());
        }
        for (i, item) in self.items.iter().enumerate() {
            lines.push(if self.numbered { format!("{}. {item}", i + 1) } else { format!("- {item}") });
        }
        let mut text = lines.join("\n");
        if let Some(outro) = self.outro.as_deref().filter(|s| !s.is_empty()) {
            text.push_str("\n\n");
            text.push_str(outro);
        }
        text
    }
}

fn ordinal(word: &str) -> Option<usize> {
    Some(match word {
        "first" | "firstly" => 1,
        "second" | "secondly" => 2,
        "third" | "thirdly" => 3,
        "fourth" | "fourthly" => 4,
        "fifth" => 5,
        "sixth" => 6,
        "seventh" => 7,
        "eighth" => 8,
        "ninth" => 9,
        "tenth" => 10,
        _ => return None,
    })
}

fn number_word(word: &str) -> Option<usize> {
    let words = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    words.iter().position(|w| *w == word).map(|i| i + 1).or_else(|| word.parse().ok())
}

const CLOSING_STARTS: &[&str] = &[
    "let me know", "thanks", "thank you", "please let me know", "that's it", "that's all", "that is all",
    "that's everything",
];

static LIST_RE: LazyLock<Regex> = LazyLock::new(|| {
    let prefix = r"(^|[.,;:!?]\s+|\s+(?:and then|and|then|also)\s+)";
    let marker = r"((?:number|point|step|item)\s+(one|two|three|four|five|six|seven|eight|nine|ten|\d{1,2})|first(?:ly)?|second(?:ly)?|third(?:ly)?|fourth(?:ly)?|fifth|sixth|seventh|eighth|ninth|tenth|finally|lastly|bullet(?:\s+point)?|next\s+point|new\s+point)\b[,:.]?\s*";
    Regex::new(&format!("(?i){prefix}{marker}")).expect("valid regex")
});
static SENTENCE_END_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?]\s+").unwrap());

fn clean(s: &str) -> String {
    let trim_set = |c: char| c.is_whitespace() || ",;:".contains(c);
    let mut t = s.trim_matches(trim_set).to_string();
    for tail in [" and then", " and", " then", " also"] {
        if t.to_lowercase().ends_with(tail) {
            t = t[..t.len() - tail.len()].trim_matches(trim_set).to_string();
        }
    }
    capitalize_first(&t)
}

/// Finds a dictated list. Markers only count at the start of a clause (after a full stop,
/// comma, "and" or "then"), must run in order starting from one ("first… second…",
/// "number one… number two…", "step one…"), or be explicit ("bullet point…"), and there
/// must be at least two items.
pub fn detect_list(text: &str) -> Option<SpokenList> {
    struct Hit {
        cut: usize,
        content_start: usize,
    }
    let mut hits: Vec<Hit> = Vec::new();
    let mut expected = 1;
    let mut numbered = false;
    let mut bullet_mode = false;

    for caps in LIST_RE.captures_iter(text) {
        let Ok(caps) = caps else { break };
        let whole = caps.get(0).unwrap();
        let prefix = caps.get(1).unwrap();
        let word = caps.get(2).unwrap().as_str().to_lowercase();
        // Keep a sentence-ending mark with the previous item; drop commas and "and".
        let cut = prefix.start() + usize::from(prefix.as_str().starts_with(['.', '!', '?']));
        let content_start = whole.end();

        if word.starts_with("bullet") || (word.ends_with("point") && !word.starts_with("point")) {
            if hits.is_empty() {
                bullet_mode = true;
            }
            if bullet_mode {
                hits.push(Hit { cut, content_start });
            }
            continue;
        }
        let mut finished = false;
        let value = if let Some(n) = caps.get(3) {
            if hits.is_empty() && ["number", "step", "item", "point"].iter().any(|p| word.starts_with(p)) {
                numbered = true;
            }
            number_word(&n.as_str().to_lowercase())
        } else if word == "finally" || word == "lastly" {
            finished = expected >= 3;
            finished.then_some(expected)
        } else {
            ordinal(&word)
        };
        if bullet_mode || value != Some(expected) {
            continue;
        }
        hits.push(Hit { cut, content_start });
        expected += 1;
        if finished {
            break;
        }
    }
    if hits.len() < 2 {
        return None;
    }

    let mut intro = clean(&text[..hits[0].cut]);
    if !intro.is_empty() {
        while intro.ends_with(['.', ',', ';', ':']) {
            intro.pop();
        }
        intro.push(':');
    }
    let mut items: Vec<String> = Vec::new();
    for (i, hit) in hits.iter().enumerate() {
        let end = hits.get(i + 1).map_or(text.len(), |h| h.cut);
        items.push(if hit.content_start < end { clean(&text[hit.content_start..end]) } else { String::new() });
    }
    // A closing remark after the last item ("…deploy it. Let me know when it's done.").
    let mut outro = None;
    let last = items.last().unwrap().clone();
    if let Ok(Some(m)) = SENTENCE_END_RE.find(&last) {
        let rest = &last[m.end()..];
        if CLOSING_STARTS.iter().any(|c| rest.to_lowercase().starts_with(c)) {
            *items.last_mut().unwrap() = last[..m.end()].trim().to_string();
            outro = Some(rest.to_string());
        }
    }
    if items.iter().any(String::is_empty) {
        return None;
    }
    Some(SpokenList { intro: (!intro.is_empty()).then_some(intro), items, outro, numbered })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinal_list() {
        let list = detect_list("Here is what I need you to do. First, update the README, second, add tests and third, deploy it to Railway.");
        assert_eq!(
            list.unwrap().formatted(),
            "Here is what I need you to do:\n- Update the README\n- Add tests\n- Deploy it to Railway."
        );
    }

    #[test]
    fn numbered_list() {
        assert!(
            detect_list("So the plan is number one fix the login bug number two add dark mode and finally ship it").is_none(),
            "markers must start a clause"
        );
        let spoken = detect_list("So the plan is, number one, fix the login bug. Number two, add dark mode. Number three, ship it.");
        assert_eq!(spoken.unwrap().formatted(), "So the plan is:\n1. Fix the login bug.\n2. Add dark mode.\n3. Ship it.");
    }

    #[test]
    fn finally_closes_a_list_of_three_or_more() {
        let list = detect_list("First, buy milk. Second, call mom. Finally, book the tickets.").unwrap();
        assert_eq!(list.items, vec!["Buy milk.", "Call mom.", "Book the tickets."]);
    }

    #[test]
    fn closing_remark_becomes_outro() {
        let list = detect_list("Firstly, rename the file. Secondly, push the branch. Let me know when it's done.").unwrap();
        assert_eq!(list.formatted(), "- Rename the file.\n- Push the branch.\n\nLet me know when it's done.");
    }

    #[test]
    fn explicit_bullet_points() {
        let list = detect_list("Bullet point eggs, bullet point milk, bullet point bread").unwrap();
        assert_eq!(list.items, vec!["Eggs", "Milk", "Bread"]);
    }

    #[test]
    fn ordinary_use_of_ordinals_is_not_a_list() {
        assert!(detect_list("At first I didn't like it, but give it a second and you'll see.").is_none());
        assert!(detect_list("First, let me say thanks for the help yesterday.").is_none());
        assert!(detect_list("Second, I think we should wait. First, though, coffee.").is_none());
    }
}
