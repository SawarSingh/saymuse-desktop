//! Saymuse for Windows and Linux: a tray app. Hold a key, speak, release, and the words are
//! typed into whatever app has focus.

mod audio;
mod cleanup_http;
mod controller;
mod foreground;
mod hotkey;
mod indicator;
mod migrate;
mod paste;
mod settings;
mod transcribe;

use controller::{Core, Msg, Phase};
use serde_json::{json, Value};
use settings::Settings;
use std::sync::{mpsc, Arc, OnceLock};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

type CoreState = Arc<Core>;

static STATUS_ITEM: OnceLock<MenuItem<tauri::Wry>> = OnceLock::new();

// MARK: Commands (called from ui/*.js)

#[tauri::command]
fn get_state(core: State<'_, CoreState>, app: AppHandle) -> Value {
    log::debug!("Window requested app state");
    let settings = core.settings();
    let status = core.model_status.lock().unwrap().clone();
    json!({
        "settings": settings,
        "modelStatus": status,
        "modelStatusLabel": status.label(),
        "phase": core.phase(),
        "lastError": *core.last_error.lock().unwrap(),
        "models": transcribe::MODELS.iter().map(|m| json!({"id": m.id, "name": m.name, "size": m.size,
            "downloaded": transcribe::is_downloaded(&core.models_dir, m.id)})).collect::<Vec<_>>(),
        "hotkeys": settings::HotkeyChoice::ALL.iter().map(|h| json!({"id": h, "label": h.label()})).collect::<Vec<_>>(),
        "hotkeyLabel": settings.hotkey.label(),
        "ollamaModels": saymuse_core::cleanup::OLLAMA_MODELS.iter().map(|(id, name, size, note)|
            json!({"id": id, "name": name, "size": size, "note": note})).collect::<Vec<_>>(),
        "platform": std::env::consts::OS,
        "wayland": hotkey::is_wayland(),
        "keyBackend": *core.key_backend.lock().unwrap(),
        "evdevAvailable": hotkey::evdev_available(),
        "pasteTools": { "wtype": which("wtype"), "ydotool": which("ydotool") },
        "hasApiKey": cleanup_http::api_key().is_some(),
        "hasGeminiKey": cleanup_http::gemini_api_key().is_some(),
        "launchAtLogin": app.autolaunch().is_enabled().unwrap_or(false),
        "history": *core.history.lock().unwrap(),
        "version": env!("CARGO_PKG_VERSION"),
    })
}

fn which(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(cmd).is_file()))
        .unwrap_or(false)
}

#[tauri::command]
fn save_settings(core: State<'_, CoreState>, settings: Settings) {
    let model_changed = {
        let mut current = core.settings.lock().unwrap();
        let changed = current.model != settings.model;
        *current = settings;
        current.save(&core.settings_path);
        changed
    };
    if model_changed {
        core.load_model();
    }
    update_tray(&core);
}

#[tauri::command]
async fn set_api_key(key: Option<String>) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cleanup_http::set_api_key(key.as_deref())?;
        Ok(cleanup_http::api_key().is_some())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_gemini_api_key(key: Option<String>) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cleanup_http::set_gemini_api_key(key.as_deref())?;
        Ok(cleanup_http::gemini_api_key().is_some())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn ollama_status() -> Value {
    tauri::async_runtime::spawn_blocking(|| match cleanup_http::ollama_models() {
        Some(models) => json!({"running": true, "models": models}),
        None => json!({"running": false, "models": []}),
    })
    .await
    .unwrap_or(json!({"running": false, "models": []}))
}

#[tauri::command]
fn ollama_pull(app: AppHandle, model: String) {
    std::thread::spawn(move || {
        let result = cleanup_http::ollama_pull(&model, |progress, status| {
            let _ = app.emit("ollama-pull", json!({"model": model, "progress": progress, "status": status}));
        });
        let done = match result {
            Ok(()) => json!({"model": model, "progress": 1.0, "status": "success"}),
            Err(e) => json!({"model": model, "progress": 0.0, "status": "error", "error": e}),
        };
        let _ = app.emit("ollama-pull", done);
    });
}

#[tauri::command]
fn set_launch_at_login(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let manager = app.autolaunch();
    if enabled { manager.enable() } else { manager.disable() }.map_err(|e| e.to_string())?;
    manager.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
async fn test_microphone(core: State<'_, CoreState>) -> Result<f32, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.test_microphone(1.5)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn complete_onboarding(core: State<'_, CoreState>) {
    let mut s = core.settings.lock().unwrap();
    s.onboarding_complete = true;
    s.save(&core.settings_path);
}

#[tauri::command]
async fn copy_text(text: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || paste::copy(&text)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn clear_history(core: State<'_, CoreState>) {
    core.clear_history();
}

#[tauri::command]
fn retry_model(core: State<'_, CoreState>) {
    core.load_model();
}

/// Opens one of a fixed set of help pages / system settings. The page only picks a key; it
/// never supplies the address.
#[tauri::command]
fn open_external(target: String) -> Result<(), String> {
    let url = match target.as_str() {
        "ollama" => "https://ollama.com/download",
        "anthropic-console" => "https://console.anthropic.com/settings/keys",
        "google-ai-studio" => "https://aistudio.google.com/api-keys",
        "project" => "https://github.com/SawarSingh/saymuse",
        "website" => "https://saymuse.vercel.app",
        "windows-mic-privacy" => "ms-settings:privacy-microphone",
        _ => return Err("Unknown link".into()),
    };
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// MARK: Windows and tray

/// Shows the main window at a section: "onboarding", "tutorial", "settings" or "history".
fn show_main(app: &AppHandle, section: &str) {
    let window = match app.get_webview_window("main") {
        Some(w) => w,
        None => {
            let url = WebviewUrl::App(format!("index.html#{section}").into());
            let Ok(w) = WebviewWindowBuilder::new(app, "main", url)
                .title("Saymuse")
                .inner_size(820.0, 660.0)
                .min_inner_size(640.0, 540.0)
                .center()
                .build()
            else {
                return;
            };
            let handle = w.clone();
            w.on_window_event(move |event| {
                // Closing the window only hides it; Saymuse keeps running in the tray.
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = handle.hide();
                }
            });
            w
        }
    };
    let _ = app.emit_to("main", "navigate", section);
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

fn status_text(core: &Core) -> String {
    let hotkey = core.settings.lock().unwrap().hotkey.label();
    match core.phase() {
        Phase::Recording => "Listening…".into(),
        Phase::Transcribing => "Transcribing…".into(),
        Phase::Polishing => "Polishing…".into(),
        Phase::Idle => match &*core.model_status.lock().unwrap() {
            controller::ModelStatus::Ready => format!("Ready – hold {hotkey} to dictate"),
            other => other.label(),
        },
    }
}

fn update_tray(core: &Core) {
    let text = status_text(core);
    if let Some(item) = STATUS_ITEM.get() {
        let _ = item.set_text(&text);
    }
    if let Some(tray) = core.app.tray_by_id("saymuse") {
        let _ = tray.set_tooltip(Some(format!("Saymuse – {text}")));
    }
    let _ = core.app.emit("app-state", json!({"phase": core.phase(), "lastError": *core.last_error.lock().unwrap()}));
}

fn build_tray(app: &AppHandle, core: &CoreState) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", status_text(core), false, None::<&str>)?;
    let _ = STATUS_ITEM.set(status.clone());
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "paste-last", "Paste last dictation", true, None::<&str>)?,
            &MenuItem::with_id(app, "history", "Recent dictations…", true, None::<&str>)?,
            &MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?,
            &MenuItem::with_id(app, "tutorial", "How to use Saymuse", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit Saymuse", true, None::<&str>)?,
        ],
    )?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
    TrayIconBuilder::with_id("saymuse")
        .icon(icon)
        .tooltip("Saymuse")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "paste-last" => {
                let core = app.state::<CoreState>().inner().clone();
                let last = core.history.lock().unwrap().first().map(|r| r.final_text.clone());
                if let Some(text) = last {
                    // Give the menu time to close so focus returns to the previous app.
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        let _ = paste::insert(&text, foreground::current().is_terminal);
                    });
                }
            }
            "history" => show_main(app, "history"),
            "settings" => show_main(app, "settings"),
            "tutorial" => show_main(app, "tutorial"),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = transcribe::cli(&args) {
        std::process::exit(code);
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, "settings")))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_settings,
            set_api_key,
            set_gemini_api_key,
            ollama_status,
            ollama_pull,
            set_launch_at_login,
            test_microphone,
            complete_onboarding,
            copy_text,
            clear_history,
            retry_model,
            open_external,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            // Murmur → Saymuse rename: move old folders before reading settings.
            migrate::folders(&handle);
            migrate::api_key();
            migrate::launch_at_login(&handle);
            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            let core = Core::new(handle.clone(), config_dir, data_dir, Box::new(update_tray));
            app.manage(core.clone());

            core.indicator.create_window()?;
            build_tray(&handle, &core)?;

            // Global keys → controller thread.
            let (tx, rx) = mpsc::channel::<Msg>();
            let (key_tx, key_rx) = mpsc::channel();
            let backend = hotkey::start(key_tx, core.settings().linux_key_source);
            *core.key_backend.lock().unwrap() = Some(backend);
            std::thread::spawn(move || {
                for ev in key_rx {
                    if tx.send(Msg::Key(ev)).is_err() {
                        break;
                    }
                }
            });
            controller::spawn(core.clone(), rx);

            core.load_model();
            if !core.settings().onboarding_complete {
                show_main(&handle, "onboarding");
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Saymuse")
        .run(|_app, event| {
            // A tray app keeps running with no windows open.
            if let RunEvent::ExitRequested { api, code: None, .. } = event {
                api.prevent_exit();
            }
        });
}
