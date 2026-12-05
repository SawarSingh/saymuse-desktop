//! The floating recording pill. It never takes focus or clicks, so the app you're dictating
//! into stays active. The look lives in ui/indicator.html; this side only shows, hides and
//! positions the window and forwards state.

use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL: &str = "indicator";
const WIDTH: f64 = 460.0;
const HEIGHT: f64 = 64.0;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndicatorState {
    /// listening | transcribing | polishing | message | hidden
    pub mode: &'static str,
    pub text: Option<String>,
    pub hands_free: bool,
    pub hotkey: String,
}

pub struct Indicator {
    app: AppHandle,
    /// Bumped on every show/hide, so a delayed hide can't remove a pill that was shown again
    /// in the meantime (e.g. the second tap of a double-tap).
    generation: AtomicU64,
}

impl Indicator {
    pub fn new(app: AppHandle) -> Arc<Indicator> {
        Arc::new(Indicator { app, generation: AtomicU64::new(0) })
    }

    pub fn create_window(&self) -> tauri::Result<()> {
        let window = WebviewWindowBuilder::new(&self.app, LABEL, WebviewUrl::App("indicator.html".into()))
            .title("Saymuse")
            .inner_size(WIDTH, HEIGHT)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible_on_all_workspaces(true)
            .focused(false)
            .focusable(false)
            .visible(false)
            .build()?;
        let _ = window.set_ignore_cursor_events(true);
        Ok(())
    }

    fn window(&self) -> Option<WebviewWindow> {
        self.app.get_webview_window(LABEL)
    }

    pub fn show(self: &Arc<Self>, mode: &'static str, text: Option<String>, hands_free: bool, hotkey: &str) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let state = IndicatorState { mode, text, hands_free, hotkey: hotkey.to_string() };
        let _ = self.app.emit_to(LABEL, "indicator-state", state);
        if let Some(window) = self.window() {
            if !window.is_visible().unwrap_or(false) {
                self.position(&window);
                let _ = window.show();
                let _ = window.set_ignore_cursor_events(true);
            }
        }
    }

    pub fn hide(self: &Arc<Self>) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let state = IndicatorState { mode: "hidden", text: None, hands_free: false, hotkey: String::new() };
        let _ = self.app.emit_to(LABEL, "indicator-state", state);
        let this = self.clone();
        // Let the fade-out play, then take the window away.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(180));
            if this.generation.load(Ordering::SeqCst) == generation {
                if let Some(w) = this.window() {
                    let _ = w.hide();
                }
            }
        });
    }

    /// Hides after a delay unless something shows the pill again first.
    pub fn hide_after(self: &Arc<Self>, delay: Duration) {
        let generation = self.generation.load(Ordering::SeqCst);
        let this = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            if this.generation.load(Ordering::SeqCst) == generation {
                this.hide();
            }
        });
    }

    pub fn flash(self: &Arc<Self>, message: &str) {
        self.show("message", Some(message.to_string()), false, "");
        self.hide_after(Duration::from_millis(1600));
    }

    pub fn level(&self, level: f32) {
        let _ = self.app.emit_to(LABEL, "indicator-level", level);
    }

    /// Bottom centre of the screen the mouse is on, just above the taskbar/panel.
    fn position(&self, window: &WebviewWindow) {
        let monitor = self
            .app
            .cursor_position()
            .ok()
            .and_then(|p| self.app.monitor_from_point(p.x, p.y).ok().flatten())
            .or_else(|| self.app.primary_monitor().ok().flatten());
        let Some(monitor) = monitor else { return };
        let scale = monitor.scale_factor();
        let area = monitor.work_area();
        let (w, h) = (WIDTH * scale, HEIGHT * scale);
        let x = area.position.x as f64 + (area.size.width as f64 - w) / 2.0;
        let y = area.position.y as f64 + area.size.height as f64 - h - 18.0 * scale;
        let _ = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    }
}
