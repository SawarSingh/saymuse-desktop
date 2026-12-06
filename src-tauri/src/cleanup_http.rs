//! Network side of the optional AI cleanup: Ollama on this computer, or the Claude API with a
//! key kept in the OS credential store (Windows Credential Manager / Secret Service on Linux).

use saymuse_core::cleanup::{self, CleanupContext, CleanupError};
use serde_json::Value;
use std::io::BufRead;
use std::time::Duration;

const KEYRING_SERVICE: &str = "Saymuse";
const KEYRING_USER: &str = "anthropic-api-key";
const GEMINI_KEYRING_USER: &str = "gemini-api-key";

fn key_entry(user: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, user).map_err(|e| e.to_string())
}

fn stored_key(user: &str) -> Option<String> {
    key_entry(user).ok()?.get_password().ok().filter(|k| !k.trim().is_empty())
}

fn store_key(user: &str, key: Option<&str>) -> Result<(), String> {
    let entry = key_entry(user)?;
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => entry.set_password(k).map_err(|e| format!("Couldn't save the key in the system keychain: {e}")),
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        },
    }
}

pub fn api_key() -> Option<String> {
    stored_key(KEYRING_USER)
}

pub fn set_api_key(key: Option<&str>) -> Result<(), String> {
    store_key(KEYRING_USER, key)
}

pub fn gemini_api_key() -> Option<String> {
    stored_key(GEMINI_KEYRING_USER)
}

pub fn set_gemini_api_key(key: Option<&str>) -> Result<(), String> {
    store_key(GEMINI_KEYRING_USER, key)
}

fn client(timeout: Duration) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().timeout(timeout).build().expect("http client")
}

pub fn claude(transcript: &str, key: &str, ctx: &CleanupContext) -> Result<String, CleanupError> {
    let response = client(Duration::from_secs(25))
        .post(cleanup::CLAUDE_ENDPOINT)
        .header("x-api-key", key)
        .header("anthropic-version", cleanup::ANTHROPIC_VERSION)
        .header("anthropic-beta", cleanup::ANTHROPIC_BETA)
        .json(&cleanup::claude_request_body(transcript, ctx))
        .send()
        .map_err(|e| CleanupError::Message(format!("Couldn't reach the Claude API: {e}")))?;
    let status = response.status().as_u16();
    let body: Value = response.json().unwrap_or(Value::Null);
    cleanup::parse_claude_response(status, &body)
}

pub fn gemini(transcript: &str, key: &str, model: &str, ctx: &CleanupContext) -> Result<String, CleanupError> {
    let response = client(Duration::from_secs(25))
        .post(cleanup::gemini_url(model))
        .header("x-goog-api-key", key)
        .json(&cleanup::gemini_request_body(transcript, ctx))
        .send()
        .map_err(|e| CleanupError::Message(format!("Couldn't reach the Gemini API: {e}")))?;
    let status = response.status().as_u16();
    let body: Value = response.json().unwrap_or(Value::Null);
    let text = cleanup::parse_gemini_response(status, &body)?;
    cleanup::sanitize(&text, transcript, &ctx.vocabulary)
}

fn ollama_post(path: &str, body: &Value, timeout: Duration) -> Result<Value, CleanupError> {
    let response = client(timeout)
        .post(format!("{}/{path}", cleanup::OLLAMA_URL))
        .json(body)
        .send()
        .map_err(|e| if e.is_connect() { CleanupError::NotRunning } else { CleanupError::Message(e.to_string()) })?;
    let status = response.status();
    let json: Value = response.json().unwrap_or(Value::Null);
    if !status.is_success() {
        let message = json["error"].as_str().map(String::from).unwrap_or(format!("HTTP {status}"));
        if message.contains("not found") {
            return Err(CleanupError::ModelMissing(body["model"].as_str().unwrap_or("").into()));
        }
        return Err(CleanupError::Message(message));
    }
    Ok(json)
}

/// Cleans a transcript with a local model, piece by piece, rejecting unfaithful output.
pub fn ollama(transcript: &str, model: &str, ctx: &CleanupContext) -> Result<String, CleanupError> {
    saymuse_core::pipeline::clean_in_pieces(transcript, |piece| {
        let json = ollama_post("api/chat", &cleanup::ollama_request_body(piece, model, ctx), Duration::from_secs(30))?;
        let content = json["message"]["content"]
            .as_str()
            .ok_or_else(|| CleanupError::Message(json["error"].as_str().unwrap_or("Unexpected response from Ollama.").into()))?;
        cleanup::sanitize(content, piece, &ctx.vocabulary)
    })
}

/// Loads the model ahead of time (when recording starts) so cleanup doesn't pay the load time.
pub fn ollama_warm_up(model: &str) {
    let model = model.to_string();
    std::thread::spawn(move || {
        let _ = ollama_post("api/generate", &serde_json::json!({"model": model, "keep_alive": "30m"}), Duration::from_secs(60));
    });
}

/// Installed model tags, or None if Ollama isn't running.
pub fn ollama_models() -> Option<Vec<String>> {
    let json: Value = client(Duration::from_secs(2)).get(format!("{}/api/tags", cleanup::OLLAMA_URL)).send().ok()?.json().ok()?;
    Some(json["models"].as_array()?.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
}

/// Downloads a model through Ollama, reporting 0…1 progress (or -1 while preparing).
pub fn ollama_pull(model: &str, progress: impl Fn(f64, &str)) -> Result<(), String> {
    let response = client(Duration::from_secs(3600))
        .post(format!("{}/api/pull", cleanup::OLLAMA_URL))
        .json(&serde_json::json!({"model": model, "stream": true}))
        .send()
        .map_err(|_| CleanupError::NotRunning.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Ollama returned HTTP {}", response.status()));
    }
    for line in std::io::BufReader::new(response).lines() {
        let Ok(line) = line else { break };
        let Ok(json) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(error) = json["error"].as_str() {
            return Err(error.to_string());
        }
        let status = json["status"].as_str().unwrap_or("");
        match (json["total"].as_f64(), json["completed"].as_f64()) {
            (Some(total), Some(done)) if total > 0.0 => progress(done / total, status),
            _ => progress(if status == "success" { 1.0 } else { -1.0 }, status),
        }
    }
    Ok(())
}

/// Copies a key saved under an earlier service name to the current one, then removes the old one.
pub fn migrate_api_key(old_service: &str) -> Result<(), String> {
    let old = keyring::Entry::new(old_service, KEYRING_USER).map_err(|e| e.to_string())?;
    let Ok(key) = old.get_password() else { return Ok(()) };
    if api_key().is_none() {
        set_api_key(Some(&key))?;
    }
    old.delete_credential().map_err(|e| e.to_string())
}
