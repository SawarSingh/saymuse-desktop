//! Typing the result into the focused app: put it on the clipboard, press the paste shortcut,
//! then put back what was on the clipboard before.

use arboard::{Clipboard, ImageData};
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use std::sync::Mutex;
use std::time::Duration;

enum Saved {
    Text(String),
    Image(ImageData<'static>),
    Nothing,
}

/// The X11/Wayland clipboard is served by the process that owns it, so one clipboard handle
/// lives as long as the app.
static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pasted,
    /// The text is on the clipboard but no paste shortcut could be sent (Wayland without
    /// wtype/ydotool): the user presses Ctrl+V.
    ClipboardOnly,
}

fn with_clipboard<T>(f: impl FnOnce(&mut Clipboard) -> T) -> Result<T, String> {
    let mut guard = CLIPBOARD.lock().unwrap();
    if guard.is_none() {
        *guard = Some(Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?);
    }
    Ok(f(guard.as_mut().unwrap()))
}

/// `terminal`: Linux terminals paste with Ctrl+Shift+V.
pub fn insert(text: &str, terminal: bool) -> Result<Outcome, String> {
    let saved = with_clipboard(|c| {
        if let Ok(t) = c.get_text() {
            Saved::Text(t)
        } else if let Ok(img) = c.get_image() {
            Saved::Image(img.to_owned_img())
        } else {
            Saved::Nothing
        }
    })?;
    with_clipboard(|c| c.set_text(text.to_string()))?.map_err(|e| format!("Couldn't use the clipboard: {e}"))?;
    std::thread::sleep(Duration::from_millis(60));

    let outcome = send_paste(terminal);
    if outcome == Outcome::ClipboardOnly {
        // Leave the dictation on the clipboard so Ctrl+V works.
        return Ok(outcome);
    }
    // Give the target app time to read the clipboard before restoring it.
    std::thread::sleep(Duration::from_millis(350));
    let _ = with_clipboard(|c| {
        if c.get_text().ok().as_deref() != Some(text) {
            return; // something else changed it meanwhile; leave it alone
        }
        let _ = match saved {
            Saved::Text(t) => c.set_text(t),
            Saved::Image(img) => c.set_image(img),
            Saved::Nothing => c.clear(),
        };
    });
    Ok(outcome)
}

/// Copies text without pasting (used by "Copy" in history).
pub fn copy(text: &str) -> Result<(), String> {
    with_clipboard(|c| c.set_text(text.to_string()))?.map_err(|e| e.to_string())
}

fn send_paste(terminal: bool) -> Outcome {
    if crate::hotkey::is_wayland() {
        // Wayland has no general way for an app to type into another app. wtype works on
        // wlroots compositors (Sway, Hyprland…); ydotool works anywhere via /dev/uinput.
        let wtype: &[&str] = if terminal {
            &["-M", "ctrl", "-M", "shift", "-k", "v", "-m", "shift", "-m", "ctrl"]
        } else {
            &["-M", "ctrl", "-k", "v", "-m", "ctrl"]
        };
        if run("wtype", wtype) {
            return Outcome::Pasted;
        }
        // Linux input codes: 29 = Left Ctrl, 42 = Left Shift, 47 = V.
        let ydotool: &[&str] = if terminal {
            &["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"]
        } else {
            &["key", "29:1", "47:1", "47:0", "29:0"]
        };
        if run("ydotool", ydotool) {
            return Outcome::Pasted;
        }
        // XTest still reaches XWayland apps, but we can't tell whether the focused one is.
        let _ = press_with_enigo(terminal);
        return Outcome::ClipboardOnly;
    }
    match press_with_enigo(terminal) {
        Ok(()) => Outcome::Pasted,
        Err(e) => {
            log::error!("Couldn't send the paste shortcut: {e}");
            Outcome::ClipboardOnly
        }
    }
}

fn run(cmd: &str, args: &[&str]) -> bool {
    std::process::Command::new(cmd)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn press_with_enigo(terminal: bool) -> Result<(), String> {
    let mut enigo = Enigo::new(&Settings::default()).map_err(|e| e.to_string())?;
    let modifier = if cfg!(target_os = "macos") { Key::Meta } else { Key::Control };
    let e = |r: Result<(), enigo::InputError>| r.map_err(|e| e.to_string());
    e(enigo.key(modifier, Direction::Press))?;
    if terminal {
        e(enigo.key(Key::Shift, Direction::Press))?;
    }
    let result = e(enigo.key(Key::Unicode('v'), Direction::Click));
    if terminal {
        let _ = enigo.key(Key::Shift, Direction::Release);
    }
    let _ = enigo.key(modifier, Direction::Release);
    result
}
