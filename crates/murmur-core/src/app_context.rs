//! Which app you're dictating into, from its executable / window class and window title.
//! Port of `AppContext.swift`, with Windows process names and Linux WM_CLASS values in place of
//! macOS bundle identifiers.

use serde::{Deserialize, Serialize};

/// Groups of apps that get their own writing style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AppCategory {
    Messaging,
    Email,
    Documents,
    Code,
    #[default]
    Other,
}

impl AppCategory {
    pub const ALL: [AppCategory; 5] =
        [AppCategory::Messaging, AppCategory::Email, AppCategory::Documents, AppCategory::Code, AppCategory::Other];

    pub fn title(self) -> &'static str {
        match self {
            AppCategory::Messaging => "Messages & chat",
            AppCategory::Email => "Email",
            AppCategory::Documents => "Documents & notes",
            AppCategory::Code => "Code & terminal",
            AppCategory::Other => "Everything else",
        }
    }

    pub fn default_tone(self) -> crate::Tone {
        if self == AppCategory::Messaging { crate::Tone::Casual } else { crate::Tone::Formal }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppContext {
    pub app_name: Option<String>,
    pub category: AppCategory,
    /// An AI assistant (Claude, ChatGPT…), which reads raw speech fine, so cleanup can be skipped.
    pub is_ai_chat: bool,
}

/// Lowercased process names (Windows, without `.exe`) and WM_CLASS values (Linux).
const BY_APP: &[(&str, AppCategory)] = &[
    ("slack", AppCategory::Messaging), ("whatsapp", AppCategory::Messaging), ("discord", AppCategory::Messaging),
    ("telegram", AppCategory::Messaging), ("telegramdesktop", AppCategory::Messaging), ("ms-teams", AppCategory::Messaging),
    ("teams", AppCategory::Messaging), ("signal", AppCategory::Messaging), ("element", AppCategory::Messaging),
    ("outlook", AppCategory::Email), ("olk", AppCategory::Email), ("thunderbird", AppCategory::Email),
    ("evolution", AppCategory::Email), ("geary", AppCategory::Email), ("mailspring", AppCategory::Email),
    ("winword", AppCategory::Documents), ("notepad", AppCategory::Documents), ("notion", AppCategory::Documents),
    ("obsidian", AppCategory::Documents), ("onenote", AppCategory::Documents), ("libreoffice-writer", AppCategory::Documents),
    ("soffice", AppCategory::Documents), ("gedit", AppCategory::Documents), ("gnome-text-editor", AppCategory::Documents),
    ("kate", AppCategory::Documents), ("logseq", AppCategory::Documents),
    ("code", AppCategory::Code), ("cursor", AppCategory::Code), ("zed", AppCategory::Code), ("devenv", AppCategory::Code),
    ("windowsterminal", AppCategory::Code), ("cmd", AppCategory::Code), ("powershell", AppCategory::Code),
    ("pwsh", AppCategory::Code), ("gnome-terminal-server", AppCategory::Code), ("konsole", AppCategory::Code),
    ("kitty", AppCategory::Code), ("alacritty", AppCategory::Code), ("wezterm-gui", AppCategory::Code),
    ("xterm", AppCategory::Code), ("tilix", AppCategory::Code),
];

const BROWSERS: &[&str] = &[
    "chrome", "google-chrome", "chromium", "chromium-browser", "msedge", "microsoft-edge", "firefox", "brave",
    "brave-browser", "opera", "vivaldi", "vivaldi-stable", "arc", "zen",
];

const AI_CHAT_APPS: &[&str] = &["claude", "chatgpt", "perplexity"];
const AI_CHAT_TITLES: &[&str] = &["claude", "chatgpt", "gemini", "perplexity"];

const TITLE_KEYWORDS: &[(&str, AppCategory)] = &[
    ("gmail", AppCategory::Email), ("outlook", AppCategory::Email), ("inbox", AppCategory::Email),
    ("proton mail", AppCategory::Email), ("slack", AppCategory::Messaging), ("whatsapp", AppCategory::Messaging),
    ("messenger", AppCategory::Messaging), ("discord", AppCategory::Messaging), ("telegram", AppCategory::Messaging),
    ("microsoft teams", AppCategory::Messaging), ("linkedin messaging", AppCategory::Messaging),
    ("google docs", AppCategory::Documents), ("notion", AppCategory::Documents), ("confluence", AppCategory::Documents),
    ("github", AppCategory::Code), ("gitlab", AppCategory::Code),
];

impl AppContext {
    /// `process` is a Windows executable name ("Slack.exe") or a Linux WM_CLASS ("slack").
    pub fn classify(process: Option<&str>, window_title: Option<&str>, display_name: Option<String>) -> AppContext {
        let key = process
            .map(|p| p.to_lowercase())
            .map(|p| p.strip_suffix(".exe").map(String::from).unwrap_or(p))
            .unwrap_or_default();
        let title = window_title.unwrap_or("").to_lowercase();
        let is_browser = BROWSERS.contains(&key.as_str());
        let category = if is_browser {
            TITLE_KEYWORDS.iter().find(|(k, _)| title.contains(k)).map_or(AppCategory::Other, |(_, c)| *c)
        } else if key.starts_with("idea") || key.starts_with("pycharm") || key.starts_with("jetbrains-") {
            AppCategory::Code
        } else {
            BY_APP.iter().find(|(k, _)| *k == key).map_or(AppCategory::Other, |(_, c)| *c)
        };
        let is_ai_chat =
            AI_CHAT_APPS.contains(&key.as_str()) || (is_browser && AI_CHAT_TITLES.iter().any(|t| title.contains(t)));
        let app_name = display_name.or_else(|| (!key.is_empty()).then(|| key.clone()));
        AppContext { app_name, category, is_ai_chat }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_windows_and_linux_apps() {
        assert_eq!(AppContext::classify(Some("Slack.exe"), None, None).category, AppCategory::Messaging);
        assert_eq!(AppContext::classify(Some("thunderbird"), None, None).category, AppCategory::Email);
        assert_eq!(AppContext::classify(Some("Code.exe"), None, None).category, AppCategory::Code);
        assert_eq!(AppContext::classify(Some("idea64.exe"), None, None).category, AppCategory::Code);
        assert_eq!(AppContext::classify(Some("mystery"), None, None).category, AppCategory::Other);
    }

    #[test]
    fn browsers_use_the_page_title() {
        let gmail = AppContext::classify(Some("chrome.exe"), Some("Inbox (3) - Gmail - Google Chrome"), None);
        assert_eq!(gmail.category, AppCategory::Email);
        assert!(!gmail.is_ai_chat);
        let claude = AppContext::classify(Some("firefox"), Some("Claude — Mozilla Firefox"), None);
        assert!(claude.is_ai_chat);
        assert!(AppContext::classify(Some("Claude.exe"), None, None).is_ai_chat);
    }
}
