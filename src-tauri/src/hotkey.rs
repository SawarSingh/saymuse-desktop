//! Global key events (press *and* release, which ordinary global-shortcut APIs don't give).
//!
//! - Windows and Linux/X11: `rdev` (a low-level keyboard hook / the XRecord extension).
//! - Linux/Wayland: Wayland doesn't let apps see other apps' keys, so we read the keyboards
//!   directly from /dev/input with `evdev` when the user is allowed to (the `input` group).
//!
//! The listener only reports keys; the controller decides what they mean.

use crate::settings::{HotkeyChoice, LinuxKeySource};
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyId {
    Hotkey(HotkeyChoice),
    Escape,
    Other,
}

#[derive(Debug, Clone, Copy)]
pub struct KeyEvent {
    pub key: KeyId,
    pub down: bool,
}

/// Which backend ended up listening (shown in onboarding/settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[serde(rename_all = "camelCase")]
pub enum Backend {
    Hook,
    X11,
    Evdev,
}

fn from_rdev(key: rdev::Key) -> KeyId {
    use rdev::Key::*;
    match key {
        ControlRight => KeyId::Hotkey(HotkeyChoice::RightCtrl),
        AltGr => KeyId::Hotkey(HotkeyChoice::RightAlt),
        ShiftRight => KeyId::Hotkey(HotkeyChoice::RightShift),
        ScrollLock => KeyId::Hotkey(HotkeyChoice::ScrollLock),
        Pause => KeyId::Hotkey(HotkeyChoice::Pause),
        Escape => KeyId::Escape,
        _ => KeyId::Other,
    }
}

fn spawn_rdev(tx: Sender<KeyEvent>) {
    std::thread::Builder::new()
        .name("saymuse-keys".into())
        .spawn(move || {
            let result = rdev::listen(move |event| {
                let ev = match event.event_type {
                    rdev::EventType::KeyPress(k) => KeyEvent { key: from_rdev(k), down: true },
                    rdev::EventType::KeyRelease(k) => KeyEvent { key: from_rdev(k), down: false },
                    _ => return,
                };
                let _ = tx.send(ev);
            });
            if let Err(e) = result {
                log::error!("Global key listener stopped: {e:?}");
            }
        })
        .expect("spawn key thread");
}

pub fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland")))
}

/// Starts listening and returns the backend in use.
pub fn start(tx: Sender<KeyEvent>, source: LinuxKeySource) -> Backend {
    #[cfg(target_os = "linux")]
    {
        let want_evdev = match source {
            LinuxKeySource::Evdev => true,
            LinuxKeySource::X11 => false,
            LinuxKeySource::Auto => is_wayland(),
        };
        if want_evdev {
            match evdev_backend::spawn(tx.clone()) {
                Ok(n) => {
                    log::info!("Listening to {n} keyboard(s) via /dev/input");
                    return Backend::Evdev;
                }
                Err(e) => log::warn!("Can't read /dev/input ({e}); falling back to X11"),
            }
        }
        spawn_rdev(tx);
        Backend::X11
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = source;
        spawn_rdev(tx);
        Backend::Hook
    }
}

/// True when the current user can read keyboards from /dev/input (Linux only).
pub fn evdev_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        evdev_backend::keyboards().map(|k| !k.is_empty()).unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(target_os = "linux")]
mod evdev_backend {
    use super::{KeyEvent, KeyId};
    use crate::settings::HotkeyChoice;
    use evdev::{Device, EventSummary, KeyCode};
    use std::sync::mpsc::Sender;

    pub fn keyboards() -> std::io::Result<Vec<Device>> {
        let mut found = Vec::new();
        let mut any_denied = false;
        let dir = std::fs::read_dir("/dev/input")?;
        for entry in dir.flatten() {
            let path = entry.path();
            if !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("event")) {
                continue;
            }
            match Device::open(&path) {
                Ok(dev) => {
                    let is_keyboard =
                        dev.supported_keys().is_some_and(|k| k.contains(KeyCode::KEY_A) && k.contains(KeyCode::KEY_ENTER));
                    if is_keyboard {
                        found.push(dev);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => any_denied = true,
                Err(_) => {}
            }
        }
        if found.is_empty() && any_denied {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "not in the input group"));
        }
        Ok(found)
    }

    fn map(code: KeyCode) -> KeyId {
        match code {
            KeyCode::KEY_RIGHTCTRL => KeyId::Hotkey(HotkeyChoice::RightCtrl),
            KeyCode::KEY_RIGHTALT => KeyId::Hotkey(HotkeyChoice::RightAlt),
            KeyCode::KEY_RIGHTSHIFT => KeyId::Hotkey(HotkeyChoice::RightShift),
            KeyCode::KEY_SCROLLLOCK => KeyId::Hotkey(HotkeyChoice::ScrollLock),
            KeyCode::KEY_PAUSE => KeyId::Hotkey(HotkeyChoice::Pause),
            KeyCode::KEY_ESC => KeyId::Escape,
            _ => KeyId::Other,
        }
    }

    pub fn spawn(tx: Sender<KeyEvent>) -> std::io::Result<usize> {
        let devices = keyboards()?;
        if devices.is_empty() {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no keyboards found"));
        }
        let n = devices.len();
        for mut dev in devices {
            let tx = tx.clone();
            std::thread::spawn(move || loop {
                let Ok(events) = dev.fetch_events() else { break };
                for ev in events {
                    if let EventSummary::Key(_, code, value) = ev.destructure() {
                        // 1 = down, 0 = up, 2 = auto-repeat (ignored; the controller dedupes anyway).
                        if value == 2 {
                            continue;
                        }
                        if tx.send(KeyEvent { key: map(code), down: value == 1 }).is_err() {
                            return;
                        }
                    }
                }
            });
        }
        Ok(n)
    }
}
