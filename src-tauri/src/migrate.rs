//! One-time move from the app's previous name, Murmur (identifier `app.murmur.desktop`), to
//! Saymuse. Runs at startup before anything reads settings; each step does nothing once done.

use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub const OLD_IDENTIFIER: &str = "app.murmur.desktop";
pub const OLD_NAME: &str = "Murmur";

/// Moves `<parent>/app.murmur.desktop` to the new config and data folders (settings, history,
/// downloaded speech models), when the new folder doesn't exist yet.
pub fn folders(app: &AppHandle) {
    let mut targets: Vec<PathBuf> = [app.path().app_config_dir(), app.path().app_data_dir()]
        .into_iter()
        .flatten()
        .collect();
    targets.dedup(); // the same folder on Windows
    for new in targets {
        if let Some(old) = legacy_sibling(&new) {
            match move_folder(&old, &new) {
                Ok(true) => log::info!("Moved {} to {}", old.display(), new.display()),
                Ok(false) => {}
                Err(e) => log::warn!("Couldn't move {} to {}: {e}", old.display(), new.display()),
            }
        }
    }
}

fn legacy_sibling(new: &Path) -> Option<PathBuf> {
    Some(new.parent()?.join(OLD_IDENTIFIER))
}

/// Returns Ok(true) if something was moved.
pub fn move_folder(old: &Path, new: &Path) -> std::io::Result<bool> {
    if !old.is_dir() || new.exists() {
        return Ok(false);
    }
    if let Some(parent) = new.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(old, new).is_err() {
        // Different filesystems (rare for sibling folders): copy, then remove the old one.
        copy_dir(old, new)?;
        std::fs::remove_dir_all(old)?;
    }
    Ok(true)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

/// Moves a Claude API key saved under the old credential-store service name.
pub fn api_key() {
    if let Err(e) = crate::cleanup_http::migrate_api_key(OLD_NAME) {
        log::warn!("Couldn't move the saved API key: {e}");
    }
}

/// If launch-at-login was on under the old name, removes that entry and turns it on for Saymuse.
pub fn launch_at_login(app: &AppHandle) {
    use tauri_plugin_autostart::ManagerExt;
    let Ok(exe) = std::env::current_exe() else { return };
    let mut builder = auto_launch::AutoLaunchBuilder::new();
    builder.set_app_name(OLD_NAME).set_app_path(&exe.display().to_string()).set_args(&["--hidden"]);
    let Ok(old) = builder.build() else { return };
    if old.is_enabled().unwrap_or(false) && old.disable().is_ok() {
        match app.autolaunch().enable() {
            Ok(()) => log::info!("Moved launch-at-login from {OLD_NAME} to Saymuse"),
            Err(e) => log::warn!("Couldn't turn on launch at login: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_old_folder_once_and_never_overwrites() {
        let root = std::env::temp_dir().join(format!("saymuse-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join(OLD_IDENTIFIER);
        let new = root.join("dev.saymuse.Saymuse");
        std::fs::create_dir_all(old.join("models")).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        std::fs::write(old.join("models/ggml-base.en.bin"), "model").unwrap();

        assert_eq!(legacy_sibling(&new), Some(old.clone()));
        assert!(move_folder(&old, &new).unwrap());
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(new.join("models/ggml-base.en.bin")).unwrap(), "model");
        // Second run: nothing to do.
        assert!(!move_folder(&old, &new).unwrap());
        // A new folder that already exists is never replaced.
        std::fs::create_dir_all(&old).unwrap();
        assert!(!move_folder(&old, &new).unwrap());
        assert!(old.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
