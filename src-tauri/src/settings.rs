//! Preferences and dictation history, stored as JSON in the app's config/data folders.

use saymuse_core::pipeline::Personal;
use saymuse_core::{AppCategory, CleanupProvider, Tone};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Keys that can be held to dictate. Right-hand modifiers do nothing on their own in almost
/// every app, which makes them safe push-to-talk keys (like fn on a Mac).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HotkeyChoice {
    #[default]
    RightCtrl,
    RightAlt,
    RightShift,
    ScrollLock,
    Pause,
}

impl HotkeyChoice {
    pub const ALL: [HotkeyChoice; 5] = [
        HotkeyChoice::RightCtrl,
        HotkeyChoice::RightAlt,
        HotkeyChoice::RightShift,
        HotkeyChoice::ScrollLock,
        HotkeyChoice::Pause,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HotkeyChoice::RightCtrl => "Right Ctrl",
            HotkeyChoice::RightAlt => "Right Alt",
            HotkeyChoice::RightShift => "Right Shift",
            HotkeyChoice::ScrollLock => "Scroll Lock",
            HotkeyChoice::Pause => "Pause",
        }
    }
}

/// Where global key events come from on Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LinuxKeySource {
    /// X11 on an X11 session; /dev/input on Wayland when readable, else X11 (XWayland only).
    #[default]
    Auto,
    X11,
    Evdev,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub hotkey: HotkeyChoice,
    pub double_tap_hands_free: bool,
    /// Whisper model id: "tiny.en", "base.en", "small.en".
    pub model: String,
    pub cleanup_provider: CleanupProvider,
    pub ollama_model: String,
    pub gemini_model: String,
    pub remove_fillers: bool,
    pub format_lists: bool,
    pub skip_cleanup_in_ai_chat: bool,
    pub trailing_space: bool,
    pub keep_history: bool,
    pub tones: HashMap<AppCategory, Tone>,
    pub personal: Personal,
    pub onboarding_complete: bool,
    pub linux_key_source: LinuxKeySource,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: HotkeyChoice::RightCtrl,
            double_tap_hands_free: true,
            model: "base.en".into(),
            cleanup_provider: CleanupProvider::Local,
            ollama_model: saymuse_core::cleanup::OLLAMA_DEFAULT_MODEL.into(),
            gemini_model: saymuse_core::cleanup::GEMINI_DEFAULT_MODEL.into(),
            remove_fillers: true,
            format_lists: true,
            skip_cleanup_in_ai_chat: true,
            trailing_space: true,
            keep_history: true,
            tones: AppCategory::ALL.iter().map(|c| (*c, c.default_tone())).collect(),
            personal: Personal::default(),
            onboarding_complete: false,
            linux_key_source: LinuxKeySource::Auto,
        }
    }
}

impl Settings {
    pub fn tone(&self, category: AppCategory) -> Tone {
        self.tones.get(&category).copied().unwrap_or(category.default_tone())
    }

    pub fn load(path: &Path) -> Settings {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        write_json(path, self);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationRecord {
    /// Seconds since the Unix epoch.
    pub date: u64,
    pub raw_text: String,
    pub final_text: String,
    pub app_name: Option<String>,
    pub cleaned: bool,
    pub duration: f64,
}

pub const HISTORY_LIMIT: usize = 50;

pub fn load_history(path: &Path) -> Vec<DictationRecord> {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp: PathBuf = path.with_extension("tmp");
    if let Ok(json) = serde_json::to_vec_pretty(value) {
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_without_gemini_model_still_load() {
        let settings: Settings = serde_json::from_str(r#"{"cleanupProvider":"claude","ollamaModel":"llama3.2:3b"}"#).unwrap();
        assert_eq!(settings.cleanup_provider, CleanupProvider::Claude);
        assert_eq!(settings.ollama_model, "llama3.2:3b");
        assert_eq!(settings.gemini_model, saymuse_core::cleanup::GEMINI_DEFAULT_MODEL);
    }
}
