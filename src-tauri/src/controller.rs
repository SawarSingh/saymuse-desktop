//! The dictation pipeline: hotkey → record → transcribe → (optional AI cleanup) → paste.
//! Gesture rules match the Mac app:
//! - Hold the key: push-to-talk, finishes on release.
//! - Double-tap the key: hands-free, keeps listening until you tap the key again.
//! - Esc cancels either; any other key while holding cancels (it was a shortcut, e.g. Ctrl+C).

use crate::audio::Recorder;
use crate::cleanup_http;
use crate::foreground::{self, Foreground};
use crate::hotkey::{Backend, KeyEvent, KeyId};
use crate::indicator::Indicator;
use crate::paste;
use crate::settings::{self, DictationRecord, Settings};
use crate::transcribe::{self, Engine};
use saymuse_core::cleanup::{CleanupContext, CleanupError};
use saymuse_core::pipeline::{self, Plan};
use saymuse_core::CleanupProvider;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const TAP_MAX: Duration = Duration::from_millis(300);
const DOUBLE_TAP_WINDOW: Duration = Duration::from_millis(450);
const MAX_HOLD: Duration = Duration::from_secs(300);
const MAX_HANDS_FREE: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Recording,
    Transcribing,
    Polishing,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ModelStatus {
    Idle,
    Downloading { progress: f64 },
    Loading,
    Ready,
    Failed { message: String },
}

impl ModelStatus {
    pub fn label(&self) -> String {
        match self {
            ModelStatus::Idle => "Speech model not loaded".into(),
            ModelStatus::Downloading { progress } => format!("Downloading speech model… {}%", (progress * 100.0) as u32),
            ModelStatus::Loading => "Preparing speech model…".into(),
            ModelStatus::Ready => "Ready".into(),
            ModelStatus::Failed { message } => format!("Model error: {message}"),
        }
    }
}

pub enum Msg {
    Key(KeyEvent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Hold,
    HandsFree,
}

/// Everything the app shares between threads and commands.
pub struct Core {
    pub app: AppHandle,
    pub settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub history_path: PathBuf,
    pub models_dir: PathBuf,
    pub history: Mutex<Vec<DictationRecord>>,
    pub model_status: Mutex<ModelStatus>,
    engine: Mutex<Option<Arc<Engine>>>,
    model_generation: AtomicU64,
    pub phase: Mutex<Phase>,
    pub last_error: Mutex<Option<String>>,
    pub indicator: Arc<Indicator>,
    recorder: Recorder,
    pub key_backend: Mutex<Option<Backend>>,
    /// Fired with the final text after each dictation (the tutorial listens for it).
    pub on_state: Box<dyn Fn(&Core) + Send + Sync>,
}

impl Core {
    pub fn new(
        app: AppHandle,
        config_dir: PathBuf,
        data_dir: PathBuf,
        on_state: Box<dyn Fn(&Core) + Send + Sync>,
    ) -> Arc<Core> {
        let settings_path = config_dir.join("settings.json");
        let history_path = data_dir.join("history.json");
        let indicator = Indicator::new(app.clone());
        let level_indicator = indicator.clone();
        Arc::new(Core {
            settings: Mutex::new(Settings::load(&settings_path)),
            history: Mutex::new(settings::load_history(&history_path)),
            settings_path,
            history_path,
            models_dir: data_dir.join("models"),
            model_status: Mutex::new(ModelStatus::Idle),
            engine: Mutex::new(None),
            model_generation: AtomicU64::new(0),
            phase: Mutex::new(Phase::Idle),
            last_error: Mutex::new(None),
            recorder: Recorder::new(Arc::new(move |level| level_indicator.level(level))),
            indicator,
            key_backend: Mutex::new(None),
            on_state,
            app,
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn phase(&self) -> Phase {
        *self.phase.lock().unwrap()
    }

    fn set_phase(&self, phase: Phase) {
        *self.phase.lock().unwrap() = phase;
        (self.on_state)(self);
    }

    fn set_error(&self, error: Option<String>) {
        *self.last_error.lock().unwrap() = error;
        (self.on_state)(self);
    }

    fn set_model_status(&self, status: ModelStatus) {
        *self.model_status.lock().unwrap() = status.clone();
        let _ = self.app.emit("model-status", &status);
        (self.on_state)(self);
    }

    // MARK: Model

    /// Downloads (first run) and loads the chosen Whisper model in the background.
    pub fn load_model(self: &Arc<Self>) {
        let generation = self.model_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let model = self.settings().model;
        *self.engine.lock().unwrap() = None;
        let core = self.clone();
        std::thread::spawn(move || {
            let current = || core.model_generation.load(Ordering::SeqCst) == generation;
            let path = transcribe::model_path(&core.models_dir, &model);
            if !transcribe::is_downloaded(&core.models_dir, &model) {
                core.set_model_status(ModelStatus::Downloading { progress: 0.0 });
                let result = transcribe::download(&core.models_dir, &model, |p| {
                    if current() {
                        core.set_model_status(ModelStatus::Downloading { progress: p });
                    }
                });
                if let Err(e) = result {
                    if current() {
                        core.set_model_status(ModelStatus::Failed { message: e });
                    }
                    return;
                }
            }
            if !current() {
                return;
            }
            core.set_model_status(ModelStatus::Loading);
            match Engine::load(&path) {
                Ok(engine) if current() => {
                    *core.engine.lock().unwrap() = Some(Arc::new(engine));
                    core.set_model_status(ModelStatus::Ready);
                }
                Ok(_) => {}
                Err(e) if current() => core.set_model_status(ModelStatus::Failed { message: e }),
                Err(_) => {}
            }
        });
    }

    pub fn record_history(&self, record: DictationRecord) {
        let mut history = self.history.lock().unwrap();
        history.insert(0, record);
        history.truncate(settings::HISTORY_LIMIT);
        settings::write_json(&self.history_path, &*history);
    }

    pub fn clear_history(&self) {
        let mut history = self.history.lock().unwrap();
        history.clear();
        settings::write_json(&self.history_path, &*history);
    }

    /// Records a short clip and returns its peak level (onboarding's microphone check).
    pub fn test_microphone(&self, seconds: f32) -> Result<f32, String> {
        if self.phase() != Phase::Idle {
            return Err("Saymuse is busy dictating.".into());
        }
        self.recorder.start()?;
        std::thread::sleep(Duration::from_secs_f32(seconds));
        let samples = self.recorder.stop();
        if samples.is_empty() {
            return Err("No audio came from the microphone.".into());
        }
        Ok(samples.iter().fold(0f32, |m, s| m.max(s.abs())))
    }
}

/// Runs the gesture state machine on its own thread.
pub fn spawn(core: Arc<Core>, rx: Receiver<Msg>) {
    std::thread::Builder::new()
        .name("saymuse-controller".into())
        .spawn(move || Controller::new(core).run(rx))
        .expect("spawn controller");
}

struct Controller {
    core: Arc<Core>,
    hotkey_down: bool,
    ignore_next_release: bool,
    last_quick_tap: Option<Instant>,
    mode: Mode,
    started: Option<Instant>,
    foreground: Option<Foreground>,
}

impl Controller {
    fn new(core: Arc<Core>) -> Controller {
        Controller {
            core,
            hotkey_down: false,
            ignore_next_release: false,
            last_quick_tap: None,
            mode: Mode::Hold,
            started: None,
            foreground: None,
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(Msg::Key(ev)) => self.handle_key(ev),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            // Safety limit on recording length.
            if self.core.phase() == Phase::Recording {
                let limit = if self.mode == Mode::HandsFree { MAX_HANDS_FREE } else { MAX_HOLD };
                if self.started.is_some_and(|s| s.elapsed() >= limit) {
                    self.finish();
                }
            }
        }
    }

    fn handle_key(&mut self, ev: KeyEvent) {
        let hotkey = self.core.settings.lock().unwrap().hotkey;
        if ev.key == KeyId::Hotkey(hotkey) {
            if ev.down {
                if self.hotkey_down {
                    return; // auto-repeat
                }
                self.hotkey_down = true;
                self.press();
            } else {
                if !self.hotkey_down {
                    return;
                }
                self.hotkey_down = false;
                self.release();
            }
        } else if ev.down {
            self.other_key(ev.key == KeyId::Escape);
        }
    }

    fn press(&mut self) {
        match (self.core.phase(), self.mode) {
            (Phase::Recording, Mode::HandsFree) => {
                self.ignore_next_release = true;
                self.finish();
            }
            (Phase::Idle, _) => {
                let double_tap = self.core.settings.lock().unwrap().double_tap_hands_free
                    && self.last_quick_tap.is_some_and(|t| t.elapsed() < DOUBLE_TAP_WINDOW);
                if double_tap {
                    self.last_quick_tap = None;
                    self.ignore_next_release = true;
                    self.begin(Mode::HandsFree);
                } else {
                    self.begin(Mode::Hold);
                }
            }
            _ => {}
        }
    }

    fn release(&mut self) {
        if self.ignore_next_release {
            self.ignore_next_release = false;
            return;
        }
        if self.core.phase() != Phase::Recording || self.mode != Mode::Hold {
            return;
        }
        let held = self.started.map_or(Duration::ZERO, |s| s.elapsed());
        if held < TAP_MAX {
            // A quick tap isn't a dictation, but it may be the first half of a double-tap.
            self.last_quick_tap = Some(Instant::now());
            // Keep the pill up through the double-tap window so a double-tap doesn't flicker.
            let double_tap = self.core.settings.lock().unwrap().double_tap_hands_free;
            self.cancel(if double_tap { Some(DOUBLE_TAP_WINDOW) } else { None });
        } else {
            self.finish();
        }
    }

    fn other_key(&mut self, escape: bool) {
        if self.core.phase() != Phase::Recording {
            return;
        }
        if self.mode == Mode::Hold && self.hotkey_down {
            self.ignore_next_release = false;
            self.cancel(None);
        } else if escape {
            self.cancel(None);
            self.core.indicator.flash("Cancelled");
        }
    }

    fn begin(&mut self, mode: Mode) {
        let core = self.core.clone();
        if core.phase() != Phase::Idle {
            return;
        }
        let status = core.model_status.lock().unwrap().clone();
        if !matches!(status, ModelStatus::Ready | ModelStatus::Loading) {
            core.indicator.flash(&status.label());
            return;
        }
        if let Err(e) = core.recorder.start() {
            core.indicator.flash(&e);
            core.set_error(Some(e));
            return;
        }
        let settings = core.settings();
        let fg = foreground::current();
        let skip = settings.skip_cleanup_in_ai_chat && fg.context.is_ai_chat;
        if settings.cleanup_provider == CleanupProvider::Local && !skip {
            cleanup_http::ollama_warm_up(&settings.ollama_model);
        }
        self.foreground = Some(fg);
        self.mode = mode;
        self.started = Some(Instant::now());
        core.set_error(None);
        log::info!("Recording ({})", if mode == Mode::HandsFree { "hands-free" } else { "hold" });
        core.set_phase(Phase::Recording);
        core.indicator.show("listening", None, mode == Mode::HandsFree, settings.hotkey.label());
    }

    fn cancel(&mut self, hide_after: Option<Duration>) {
        if self.core.phase() != Phase::Recording {
            return;
        }
        let _ = self.core.recorder.stop();
        self.core.set_phase(Phase::Idle);
        match hide_after {
            Some(d) => self.core.indicator.hide_after(d),
            None => self.core.indicator.hide(),
        }
    }

    fn finish(&mut self) {
        let core = self.core.clone();
        if core.phase() != Phase::Recording {
            return;
        }
        let samples = core.recorder.stop();
        let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
        if samples.len() < (crate::audio::SAMPLE_RATE as usize) / 4 || peak <= 0.004 {
            core.set_phase(Phase::Idle);
            core.set_error(Some("Didn't hear anything – check your microphone".into()));
            core.indicator.flash("Didn't hear anything");
            return;
        }
        core.set_phase(Phase::Transcribing);
        core.indicator.show("transcribing", None, false, "");
        let duration = samples.len() as f64 / crate::audio::SAMPLE_RATE as f64;
        let fg = self.foreground.take().unwrap_or_else(foreground::current);
        let hands_free = self.mode == Mode::HandsFree;
        std::thread::spawn(move || {
            process(&core, &samples, duration, &fg, hands_free);
            core.set_phase(Phase::Idle);
        });
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DictationEvent {
    text: String,
    cleaned: bool,
    hands_free: bool,
}

fn process(core: &Arc<Core>, samples: &[f32], duration: f64, fg: &Foreground, hands_free: bool) {
    let settings = core.settings();
    let personal = &settings.personal;
    let Some(engine) = core.engine.lock().unwrap().clone() else {
        core.indicator.flash("Speech model isn't ready");
        return;
    };
    let heard = match engine.transcribe(samples, &personal.vocabulary_words()) {
        Ok(t) => t,
        Err(e) => {
            log::error!("{e}");
            core.set_error(Some(e));
            core.indicator.flash("Transcription failed");
            return;
        }
    };
    let Some(raw) = pipeline::prepare(&heard, personal, settings.remove_fillers) else {
        core.set_error(Some("Didn't catch any words".into()));
        core.indicator.flash("Didn't catch that");
        return;
    };

    let context = &fg.context;
    let tone = settings.tone(context.category);
    let skip_ai = settings.skip_cleanup_in_ai_chat && context.is_ai_chat;
    let ctx = CleanupContext {
        app_name: context.app_name.clone(),
        category: context.category,
        tone: Some(tone),
        vocabulary: personal.vocabulary_words(),
    };
    let mut cleaned = false;
    let mut finish = |text: &str| -> String {
        let polished = if skip_ai { None } else { polish(core, &settings, text, &ctx) };
        cleaned |= polished.is_some();
        pipeline::finish_piece(text, polished.as_deref(), personal, tone)
    };
    let final_text = match pipeline::plan(&raw, personal, settings.format_lists) {
        Plan::Snippet(expansion) => expansion,
        Plan::List(mut list) => {
            list.intro = list.intro.as_deref().map(&mut finish);
            list.items = list.items.iter().map(|i| finish(i)).collect();
            list.outro = list.outro.as_deref().map(&mut finish);
            list.formatted()
        }
        Plan::Text(text) => finish(&text),
    };

    core.indicator.hide();
    log::info!("Inserting {} characters (cleaned: {cleaned})", final_text.chars().count());
    let typed = if settings.trailing_space { format!("{final_text} ") } else { final_text.clone() };
    match paste::insert(&typed, fg.is_terminal) {
        Ok(paste::Outcome::Pasted) => {}
        Ok(paste::Outcome::ClipboardOnly) => core.indicator.flash("Copied – press Ctrl+V if it didn't appear"),
        Err(e) => {
            core.set_error(Some(e.clone()));
            core.indicator.flash(&e);
        }
    }
    let _ = core.app.emit("dictation", DictationEvent { text: final_text.clone(), cleaned, hands_free });
    if settings.keep_history {
        core.record_history(DictationRecord {
            date: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            raw_text: raw,
            final_text,
            app_name: context.app_name.clone(),
            cleaned,
            duration,
        });
    }
}

/// Runs the optional AI cleanup with the chosen provider. None keeps the transcript (cleanup
/// off, Ollama not running, or a failure; the reason is shown in Settings).
fn polish(core: &Arc<Core>, settings: &Settings, text: &str, ctx: &CleanupContext) -> Option<String> {
    let provider = settings.cleanup_provider;
    let key = match provider {
        CleanupProvider::Off => return None,
        CleanupProvider::Claude => Some(cleanup_http::api_key()?),
        CleanupProvider::Gemini => Some(cleanup_http::gemini_api_key()?),
        CleanupProvider::Local => None,
    };
    core.set_phase(Phase::Polishing);
    core.indicator.show("polishing", None, false, "");
    let result = match provider {
        CleanupProvider::Claude => cleanup_http::claude(text, key.as_deref().unwrap_or_default(), ctx),
        CleanupProvider::Gemini => {
            cleanup_http::gemini(text, key.as_deref().unwrap_or_default(), &settings.gemini_model, ctx)
        }
        CleanupProvider::Local | CleanupProvider::Off => cleanup_http::ollama(text, &settings.ollama_model, ctx),
    };
    match result {
        Ok(t) => Some(t),
        Err(CleanupError::NotRunning) => {
            log::info!("Ollama not running; skipping local cleanup");
            None
        }
        Err(e) => {
            log::warn!("Cleanup failed, using transcript: {e}");
            core.set_error(Some(format!("Cleanup skipped: {e}")));
            None
        }
    }
}
