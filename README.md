<p align="center"><img src="AppIcon.png" width="128" alt="Saymuse icon"></p>

# Saymuse for Windows and Linux

**Hold a key, say it, let go.** Saymuse is push-to-talk dictation that works in any app. Hold
**Right Ctrl**, speak, release, and the text is pasted into whatever field has focus: Outlook,
Slack, Word, a browser text box, your editor. Double-tap the key to keep listening hands-free,
then tap it once more to finish. **Esc** cancels.

This is the Windows and Linux version of [Saymuse for Mac](https://github.com/SawarSingh/saymuse). Website: [saymuse.vercel.app](https://saymuse.vercel.app).
It's a separate codebase that follows the Mac app's behaviour, prompts and safety checks.

- **On-device transcription** with [whisper.cpp](https://github.com/ggml-org/whisper.cpp) (English `base.en` model by default, downloaded once on first run). Audio never leaves the computer.
- **Filler removal, free and instant:** "um", "uh", "er", "hmm" and stutters ("the, the") are removed with rules, no AI.
- **Optional AI polish:** a local model through [Ollama](https://ollama.com) (default `qwen2.5:3b`; free, offline), the Claude API, or the Gemini API (free tier available). It removes "like"/"you know", false starts and self-corrections ("at 3, no wait, at 4" → "at 4") and fixes punctuation. Long dictations are polished in pieces, and any piece where the local model adds, drops or swaps words is kept as you said it.
- **Spoken lists:** "first…, second…", "number one…", "bullet point…" become a bulleted or numbered list.
- **Dictionary and snippets:** words Saymuse should spell your way (and their misheard spellings), and trigger phrases that type saved text.
- **Per-app style:** formal in email and documents, casual in chat apps, based on the focused app (and the page title in browsers).
- **Floating recording pill** at the bottom of the screen with a live waveform, in Saymuse's ink, lilac and coral.
- **First-run onboarding** that checks the microphone, explains what each OS needs, downloads the speech model, offers polish, and ends with a short "try it" tutorial.
- **Settings:** dictation key, speech model, polish provider, style per app, dictionary, launch at login, and your last 50 dictations (stored only on this computer).

## What has and hasn't been tested

Built on a Mac. **Nothing has been run on Windows or Linux yet.** Treat the first builds as a beta
and expect platform fixes.

| Verified on macOS (dev machine) | Not verified |
| --- | --- |
| `saymuse-core` text pipeline: 51 unit tests pass (`cargo test -p saymuse-core`); 54 pass with the app tests (`cargo test --workspace`) | Anything on Windows or Linux: hotkey hook, pasting, tray, pill transparency, microphone, installers |
| Whole app compiles and bundles (`npx tauri build`) | Cross-compiling for Windows/Linux from the Mac (not practical: needs the MSVC toolchain / Linux system libraries) |
| whisper.cpp transcription of real speech files, filler removal and list formatting (via `saymuse --transcribe`) | The GitHub Actions workflow (written, not run) |
| Local polish through Ollama `qwen2.5:3b` ("lunch at 1, no wait, at 2" → "lunch at 2") | Claude API polish against the live API (request shape and response handling are unit-tested) |
| Gemini API polish: request shape, URL handling and response parsing are unit-tested | Gemini API polish against the live API (no key was provided) |
| Settings window and onboarding load and talk to the Rust side; layout checked in a browser preview | Pill focus behaviour (it must not take focus from the app you're typing in) on Windows/X11/Wayland |

## Download

Version 0.1.1 is a **beta**: built and tested on a Mac, not yet on real Windows or Linux machines.
Please [open an issue](https://github.com/SawarSingh/saymuse-desktop/issues) if something doesn't work.

- **Windows 10/11 (x64):** [Saymuse-Windows-x64-setup.exe](https://github.com/SawarSingh/saymuse-desktop/releases/latest/download/Saymuse-Windows-x64-setup.exe)
  (per-user install, no admin needed) or the [.msi](https://github.com/SawarSingh/saymuse-desktop/releases/latest/download/Saymuse-Windows-x64.msi).
  This free build isn't code-signed, so SmartScreen may say "Windows protected your PC": click
  **More info › Run anyway** (once).
- **Linux (x64):** [AppImage](https://github.com/SawarSingh/saymuse-desktop/releases/latest/download/Saymuse-Linux-x86_64.AppImage) (any distro; `chmod +x` it and run),
  [.deb](https://github.com/SawarSingh/saymuse-desktop/releases/latest/download/Saymuse-Linux-amd64.deb) (Debian, Ubuntu, Mint) or [.rpm](https://github.com/SawarSingh/saymuse-desktop/releases/latest/download/Saymuse-Linux-x86_64.rpm) (Fedora, openSUSE).
- **Mac:** [Saymuse for Mac](https://github.com/SawarSingh/saymuse) is a separate native app.

All releases: [Releases](https://github.com/SawarSingh/saymuse-desktop/releases). Saymuse starts in
the system tray and opens onboarding the first time.

## Setup and permissions per OS

### Windows

- **Microphone:** Settings › Privacy & security › Microphone › **Let desktop apps access your microphone** must be on. The onboarding microphone test catches this and links to the page.
- **Keyboard and typing:** nothing to grant. Saymuse uses a low-level keyboard hook to see the dictation key and `SendInput` to press Ctrl+V.
- **Limitation:** Windows doesn't let normal apps send keystrokes to apps running **as administrator** (UIPI). Dictation won't reach an elevated terminal or installer unless Saymuse also runs as administrator.
- The settings window and pill use WebView2 (preinstalled on Windows 10 21H2+ and 11; the installer fetches it otherwise).

### Linux on X11

Works without setup. The dictation key is seen through the X Record extension and the paste
shortcut is sent with XTest. Terminals (GNOME Terminal, Konsole, kitty, Alacritty and others)
get **Ctrl+Shift+V** automatically.

- **Microphone:** the default input from PipeWire/PulseAudio (through ALSA). Pick it in Sound settings or `pavucontrol`.
- **Tray icon:** needs an AppIndicator/StatusNotifier host. KDE and Ubuntu have one; on stock GNOME install the "AppIndicator and KStatusNotifierItem Support" extension.
- **API key storage** uses the Secret Service (GNOME Keyring or KWallet). Without one, the Claude key can't be saved (Saymuse never falls back to a plain file).

### Linux on Wayland

Wayland deliberately stops apps from reading other apps' keystrokes and from typing into them,
which is exactly what dictation needs. What works:

| | How Saymuse does it on Wayland | Without the extra step |
| --- | --- | --- |
| **Hearing the dictation key** | Reads keyboards from `/dev/input` (evdev). Needs your user in the `input` group: `sudo usermod -aG input $USER`, then log out and in. | Falls back to X11, so the key only works while an XWayland app has focus. |
| **Typing the text** | Runs [`wtype`](https://github.com/atx/wtype) (Sway, Hyprland and other wlroots compositors) or [`ydotool`](https://github.com/ReimuNotMoe/ydotool) (any compositor; needs `ydotoold` running and access to `/dev/uinput`). | Saymuse leaves the text on the clipboard and shows "press Ctrl+V". XWayland apps may still get it pasted. |
| **Clipboard** | `wlr-data-control` / `ext-data-control` where the compositor offers it (KDE, wlroots, recent GNOME), else the XWayland clipboard. | |
| **Per-app style** | Only sees XWayland windows; native Wayland apps use the "Everything else" style. | |

Being in the `input` group lets any program you run read raw keyboard input. That's the
trade-off Wayland is protecting against, so it's your call. Logging into an X11 session
("Ubuntu on Xorg", "Plasma (X11)") avoids all of this. Settings › General › Keyboard source
switches between X11 and `/dev/input` manually.

## Using it

| Do this | To |
| --- | --- |
| Hold **Right Ctrl**, talk, let go | Dictate (push-to-talk) |
| Double-tap **Right Ctrl**, talk, tap once more | Dictate hands-free (up to 10 minutes) |
| **Esc** while listening | Cancel |
| Any other key while holding (e.g. Right Ctrl+C) | Cancel, so shortcuts keep working |
| Tray › Paste last dictation | Paste the previous result again |

The dictation key can be Right Ctrl, Right Alt, Right Shift, Scroll Lock or Pause. (On keyboard
layouts where Right Alt is AltGr, pick something else.)

Polish choices (Settings › Polish):

- **Off:** only the instant filler removal.
- **On this computer (Ollama):** install Ollama, start it, and click **Download qwen2.5:3b** (1.9 GB) in Saymuse. Free and private. Dictation still works if Ollama isn't running; polish is just skipped.
- **Claude API:** paste a key from [console.anthropic.com](https://console.anthropic.com/settings/keys). It's stored in Windows Credential Manager or the Secret Service, never in a file. Only the transcript text is sent (model `claude-opus-5-5`, low effort). API usage is billed by Anthropic separately from a Claude Pro/Max plan.
- **Gemini API:** paste a key from [aistudio.google.com](https://aistudio.google.com/api-keys). It's stored in the same keychain as the Claude key, never in a file. Only the transcript text is sent (default model `gemini-3.5-flash-lite`, which has a free tier). On the free tier, Google may use the text to improve its products and human reviewers may read it, so don't use it for anything private. With billing turned on in AI Studio, Google doesn't use it to improve its products.

Polish is skipped in AI chats (Claude, ChatGPT, Gemini, Perplexity), which understand raw speech
fine; turn that off in Settings › Polish.

## Build from source

Prerequisites everywhere: [Rust](https://rustup.rs) (stable), Node.js 20+, CMake, and a C++
compiler (whisper.cpp is compiled in). Then:

```bash
npm ci
```

```bash
cargo test --workspace
```

```bash
npx tauri dev
```

```bash
npx tauri build
```

`tauri build` writes installers to `target/release/bundle/`.

**Windows:** Visual Studio 2022 Build Tools with "Desktop development with C++", CMake, and LLVM
(for whisper.cpp's bindings: `winget install LLVM.LLVM`).

**Linux (Debian/Ubuntu 22.04+):**

```bash
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libasound2-dev libxdo-dev libxtst-dev libx11-dev libxi-dev libdbus-1-dev libssl-dev pkg-config cmake clang libclang-dev patchelf
```

Other useful commands:

```bash
cargo test -p saymuse-core
```

```bash
cargo run -p saymuse --release -- --transcribe clip.wav --model ggml-base.en.bin --polish
```

The second one runs the pipeline on a WAV file without the GUI: what Whisper heard, what
Saymuse would type, and (with `--polish`) the Ollama result. Get the model from
`https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin`.

`cargo build -p saymuse --no-default-features` builds without whisper.cpp (no C++ toolchain
needed; dictation then reports that speech recognition isn't built in). The `vulkan` feature
enables GPU acceleration for whisper.cpp.

### Build installers with GitHub Actions

[`.github/workflows/build.yml`](.github/workflows/build.yml) runs the pipeline tests, then builds
on `windows-latest` (NSIS `.exe` + `.msi`) and `ubuntu-22.04` (`.deb`, `.rpm`, `.AppImage`) and
uploads them as workflow artifacts. It runs on pull requests, on `v*` tags, and on demand
(Actions › Build › Run workflow). It doesn't publish a release.

## How it's built

**Why Tauri:** one Rust codebase for Windows and Linux, a ~12 MB app instead of a ~150 MB
Electron one, and Rust is the natural home for the parts that matter: whisper.cpp bindings,
low-level keyboard hooks, audio capture. The Mac app's text pipeline ports to plain Rust with
tests, and the small UI is static HTML/CSS/JS with no build step. Electron's global shortcuts
can't report key *release*, which push-to-talk needs, so it would need the same native modules
anyway.

```
crates/saymuse-core/   Text pipeline, no OS code, fully unit-tested
  text_rules.rs       filler/stutter removal, Title Case fix, dictionary, snippets, tone, chunking, corrections
  spoken_lists.rs     "first… second…" → bullet points
  cleanup.rs          Claude + Ollama prompts, request bodies, faithfulness checks (sanitize)
  pipeline.rs         the order steps run in after Whisper; piece-by-piece local cleanup
  app_context.rs      app category from Windows exe / Linux WM_CLASS + window title
src-tauri/src/
  controller.rs       gesture state machine (hold / double-tap / Esc), record → transcribe → polish → paste
  hotkey.rs           global key press+release: rdev (Windows hook, X11) or evdev (Wayland)
  audio.rs            cpal capture → 16 kHz mono
  transcribe.rs       whisper.cpp via whisper-rs, model download
  paste.rs            clipboard + Ctrl+V (enigo / wtype / ydotool), clipboard restore
  foreground.rs       focused app (Win32 / X11)
  cleanup_http.rs     Ollama and Claude HTTP, API key in the OS credential store
  indicator.rs        the floating pill window
ui/                   settings, onboarding and tutorial (index.html, app.js), pill (indicator.html)
```

Ported from the Mac app: `TextRules.swift`, `SpokenLists.swift`, `CleanupService.swift`,
`OllamaCleanup.swift`, the transcript post-processing, the gesture timings (0.3 s tap, 0.45 s
double-tap window) and recording limits (5 min hold, 10 min hands-free).

Not ported yet: learning from your corrections (needs reading other apps' text fields, which has
no portable API; the `correction` rule is ported and tested for when it is), suggested words,
style learning, start/stop sounds, and the per-dictation few-shot examples.

## Data and privacy

- Settings: `%APPDATA%\dev.saymuse.Saymuse\settings.json` (Windows), `~/.config/dev.saymuse.Saymuse/` (Linux).
- Speech models and history: `%APPDATA%\dev.saymuse.Saymuse\` (Windows), `~/.local/share/dev.saymuse.Saymuse/` (Linux).
- Network use: the one-time model download from Hugging Face; Ollama on `127.0.0.1`; and the Claude or Gemini API only if you choose one and save a key. On Gemini's free tier, Google may use the text to improve its products and human reviewers may read it.
- Renamed from Murmur: on first launch Saymuse moves an existing `app.murmur.desktop` settings/data folder (including downloaded models) to `dev.saymuse.Saymuse`, moves a saved Claude key from the old credential-store entry, and moves launch-at-login over. An old Murmur install is a separate app; uninstall it yourself.
