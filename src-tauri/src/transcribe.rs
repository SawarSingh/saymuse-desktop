//! On-device speech recognition with whisper.cpp, and downloading its models on first run.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct ModelOption {
    pub id: &'static str,
    pub name: &'static str,
    pub size: &'static str,
    pub bytes: u64,
}

/// English-only ggml models from the whisper.cpp project.
pub const MODELS: &[ModelOption] = &[
    ModelOption { id: "tiny.en", name: "Tiny (fastest)", size: "75 MB", bytes: 77_704_715 },
    ModelOption { id: "base.en", name: "Base (recommended)", size: "142 MB", bytes: 147_964_211 },
    ModelOption { id: "small.en", name: "Small (most accurate, slower)", size: "466 MB", bytes: 487_614_201 },
];

pub fn model_url(id: &str) -> String {
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{id}.bin")
}

pub fn model_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("ggml-{id}.bin"))
}

pub fn is_downloaded(dir: &Path, id: &str) -> bool {
    let expected = MODELS.iter().find(|m| m.id == id).map_or(1, |m| m.bytes * 9 / 10);
    std::fs::metadata(model_path(dir, id)).is_ok_and(|m| m.len() >= expected)
}

/// Downloads a model to `<dir>/ggml-<id>.bin`, reporting progress 0…1.
pub fn download(dir: &Path, id: &str, progress: impl Fn(f64)) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let dest = model_path(dir, id);
    let partial = dest.with_extension("part");
    let client = reqwest::blocking::Client::builder()
        .timeout(None)
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client.get(model_url(id)).send().map_err(|e| format!("Download failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Download failed: HTTP {}", response.status()));
    }
    let total = response.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(&partial).map_err(|e| e.to_string())?;
    let mut done: u64 = 0;
    let mut buf = vec![0u8; 256 * 1024];
    let mut last_report = 0.0;
    loop {
        let n = response.read(&mut buf).map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if total > 0 {
            let p = done as f64 / total as f64;
            if p - last_report >= 0.01 {
                progress(p);
                last_report = p;
            }
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    if total > 0 && done != total {
        return Err("Download was incomplete; try again.".into());
    }
    std::fs::rename(&partial, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

#[cfg(feature = "whisper")]
pub struct Engine {
    ctx: whisper_rs::WhisperContext,
}

#[cfg(feature = "whisper")]
impl Engine {
    pub fn load(path: &Path) -> Result<Engine, String> {
        whisper_rs::install_logging_hooks();
        let ctx = whisper_rs::WhisperContext::new_with_params(
            path.to_str().ok_or("Bad model path")?,
            whisper_rs::WhisperContextParameters::default(),
        )
        .map_err(|e| format!("Couldn't load the speech model: {e}"))?;
        Ok(Engine { ctx })
    }

    /// `vocabulary` biases recognition toward the user's names and terms (as Whisper's prompt).
    pub fn transcribe(&self, samples: &[f32], vocabulary: &[String]) -> Result<String, String> {
        use whisper_rs::{FullParams, SamplingStrategy};
        let mut state = self.ctx.create_state().map_err(|e| e.to_string())?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        params.set_n_threads(threads as i32);
        params.set_language(Some("en"));
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_special(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        params.set_no_context(true);
        let prompt = (!vocabulary.is_empty()).then(|| vocabulary.iter().take(60).cloned().collect::<Vec<_>>().join(", "));
        if let Some(prompt) = &prompt {
            params.set_initial_prompt(prompt);
        }
        // whisper.cpp needs at least ~1 s; pad short clips with silence.
        let mut audio = samples.to_vec();
        if audio.len() < 16_000 + 1_600 {
            audio.resize(16_000 + 1_600, 0.0);
        }
        state.full(params, &audio).map_err(|e| format!("Transcription failed: {e}"))?;
        let mut text = String::new();
        for segment in state.as_iter() {
            if let Ok(s) = segment.to_str_lossy() {
                text.push_str(&s);
            }
        }
        Ok(text.trim().to_string())
    }
}

/// Builds without whisper.cpp (`--no-default-features`) still run, so the UI and the rest of
/// the pipeline can be checked on machines without a C++ toolchain.
#[cfg(not(feature = "whisper"))]
pub struct Engine;

#[cfg(not(feature = "whisper"))]
impl Engine {
    pub fn load(_path: &Path) -> Result<Engine, String> {
        Ok(Engine)
    }
    pub fn transcribe(&self, _samples: &[f32], _vocabulary: &[String]) -> Result<String, String> {
        Err("This build of Saymuse was made without speech recognition (the `whisper` feature).".into())
    }
}

/// Reads a WAV file (16-bit PCM or 32-bit float, any rate and channel count) as 16 kHz mono.
pub fn read_wav(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a WAV file".into());
    }
    let (mut format, mut channels, mut rate, mut bits) = (0u16, 1u16, 16_000u32, 16u16);
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &bytes[pos + 8..(pos + 8 + len).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            format = u16::from_le_bytes([body[0], body[1]]);
            channels = u16::from_le_bytes([body[2], body[3]]).max(1);
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
            if format == 0xFFFE && body.len() >= 26 {
                format = u16::from_le_bytes([body[24], body[25]]); // WAVE_FORMAT_EXTENSIBLE
            }
        } else if id == b"data" {
            let samples: Vec<f32> = match (format, bits) {
                (1, 16) => body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(),
                (3, 32) => body.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect(),
                _ => return Err(format!("Unsupported WAV format {format} / {bits}-bit")),
            };
            let mono: Vec<f32> = samples
                .chunks(channels as usize)
                .map(|f| f.iter().sum::<f32>() / f.len() as f32)
                .collect();
            return Ok(crate::audio::resample(&mono, rate, crate::audio::SAMPLE_RATE));
        }
        pos += 8 + len + (len & 1);
    }
    Err("WAV file has no audio data".into())
}

/// Developer check without the GUI, for machines where the hotkey can't be pressed:
/// `saymuse --transcribe clip.wav --model ggml-base.en.bin` prints what Whisper heard and what
/// Saymuse would type (without AI polish).
pub fn cli(args: &[String]) -> Option<i32> {
    let i = args.iter().position(|a| a == "--transcribe")?;
    let wav = args.get(i + 1)?;
    let model = args
        .iter()
        .position(|a| a == "--model")
        .and_then(|j| args.get(j + 1))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ggml-base.en.bin"));
    let run = || -> Result<(), String> {
        let samples = read_wav(Path::new(wav))?;
        let started = std::time::Instant::now();
        let engine = Engine::load(&model)?;
        let heard = engine.transcribe(&samples, &[])?;
        let personal = saymuse_core::pipeline::Personal::default();
        let typed = match saymuse_core::pipeline::prepare(&heard, &personal, true) {
            None => "(nothing – silence or a Whisper hallucination)".to_string(),
            Some(raw) => match saymuse_core::pipeline::plan(&raw, &personal, true) {
                saymuse_core::pipeline::Plan::List(list) => list.formatted(),
                saymuse_core::pipeline::Plan::Snippet(s) => s,
                saymuse_core::pipeline::Plan::Text(t) => t,
            },
        };
        println!("audio:  {:.1} s", samples.len() as f64 / crate::audio::SAMPLE_RATE as f64);
        println!("heard:  {heard}");
        println!("typed:  {typed}");
        println!("time:   {:.2} s (load + transcribe)", started.elapsed().as_secs_f64());
        if args.iter().any(|a| a == "--polish") {
            let raw = saymuse_core::pipeline::prepare(&heard, &personal, true).unwrap_or_default();
            let t = std::time::Instant::now();
            let ctx = saymuse_core::CleanupContext::default();
            match crate::cleanup_http::ollama(&raw, saymuse_core::cleanup::OLLAMA_DEFAULT_MODEL, &ctx) {
                Ok(p) => println!("polish: {p}  ({:.1} s, Ollama)", t.elapsed().as_secs_f64()),
                Err(e) => println!("polish: skipped – {e}"),
            }
        }
        Ok(())
    };
    Some(match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    })
}
