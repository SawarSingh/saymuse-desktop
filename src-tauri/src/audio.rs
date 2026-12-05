//! Microphone capture with cpal (WASAPI on Windows, ALSA/PulseAudio/PipeWire on Linux),
//! returned as 16 kHz mono f32 for Whisper.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const SAMPLE_RATE: u32 = 16_000;

type LevelFn = Arc<dyn Fn(f32) + Send + Sync>;

enum Cmd {
    Start(Sender<Result<(), String>>),
    Stop(Sender<Vec<f32>>),
}

/// cpal streams can't move between threads on every platform, so one thread owns the stream.
pub struct Recorder {
    cmd: Sender<Cmd>,
}

struct Active {
    _stream: Stream,
    buffer: Arc<Mutex<Vec<f32>>>,
    rate: u32,
}

impl Recorder {
    pub fn new(on_level: LevelFn) -> Recorder {
        let (tx, rx) = channel::<Cmd>();
        std::thread::Builder::new()
            .name("saymuse-audio".into())
            .spawn(move || {
                let mut active: Option<Active> = None;
                for cmd in rx {
                    match cmd {
                        Cmd::Start(reply) => {
                            active = None;
                            match open(on_level.clone()) {
                                Ok(a) => {
                                    active = Some(a);
                                    let _ = reply.send(Ok(()));
                                }
                                Err(e) => {
                                    let _ = reply.send(Err(e));
                                }
                            }
                        }
                        Cmd::Stop(reply) => {
                            let samples = active.take().map(|a| {
                                let raw = std::mem::take(&mut *a.buffer.lock().unwrap());
                                resample(&raw, a.rate, SAMPLE_RATE)
                            });
                            let _ = reply.send(samples.unwrap_or_default());
                        }
                    }
                }
            })
            .expect("spawn audio thread");
        Recorder { cmd: tx }
    }

    pub fn start(&self) -> Result<(), String> {
        let (tx, rx) = channel();
        self.cmd.send(Cmd::Start(tx)).map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The microphone didn't start.".to_string())?
    }

    pub fn stop(&self) -> Vec<f32> {
        let (tx, rx) = channel();
        if self.cmd.send(Cmd::Stop(tx)).is_err() {
            return Vec::new();
        }
        rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default()
    }
}

fn open(on_level: LevelFn) -> Result<Active, String> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or("No microphone found.")?;
    let supported = device.default_input_config().map_err(|e| format!("Microphone unavailable: {e}"))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels.max(1) as usize;
    let rate = config.sample_rate.0;
    let buffer = Arc::new(Mutex::new(Vec::<f32>::with_capacity(rate as usize * 30)));

    let sink = {
        let buffer = buffer.clone();
        let mut last_level = Instant::now();
        let mut peak_rms = 0f32;
        move |mono: &mut dyn Iterator<Item = f32>| {
            let mut buf = buffer.lock().unwrap();
            let start = buf.len();
            buf.extend(mono);
            let chunk = &buf[start..];
            if !chunk.is_empty() {
                let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32).sqrt();
                peak_rms = peak_rms.max(rms);
            }
            // ~30 level updates a second for the waveform.
            if last_level.elapsed() >= Duration::from_millis(33) {
                let db = 20.0 * peak_rms.max(1e-6).log10();
                on_level(((db + 50.0) / 40.0).clamp(0.0, 1.0));
                peak_rms = 0.0;
                last_level = Instant::now();
            }
        }
    };
    let err = |e| log::error!("Audio stream error: {e}");
    let stream = match format {
        SampleFormat::F32 => {
            let mut sink = sink;
            device.build_input_stream(
                &config,
                move |data: &[f32], _| sink(&mut data.chunks(channels).map(|f| f.iter().sum::<f32>() / f.len() as f32)),
                err,
                None,
            )
        }
        SampleFormat::I16 => {
            let mut sink = sink;
            device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    sink(&mut data.chunks(channels).map(|f| f.iter().map(|s| *s as f32 / 32768.0).sum::<f32>() / f.len() as f32))
                },
                err,
                None,
            )
        }
        SampleFormat::U16 => {
            let mut sink = sink;
            device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    sink(&mut data
                        .chunks(channels)
                        .map(|f| f.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).sum::<f32>() / f.len() as f32))
                },
                err,
                None,
            )
        }
        SampleFormat::I32 => {
            let mut sink = sink;
            device.build_input_stream(
                &config,
                move |data: &[i32], _| {
                    sink(&mut data
                        .chunks(channels)
                        .map(|f| f.iter().map(|s| *s as f32 / 2_147_483_648.0).sum::<f32>() / f.len() as f32))
                },
                err,
                None,
            )
        }
        other => return Err(format!("Unsupported microphone sample format: {other:?}")),
    }
    .map_err(|e| format!("Couldn't open the microphone: {e}"))?;
    stream.play().map_err(|e| format!("Couldn't start the microphone: {e}"))?;
    Ok(Active { _stream: stream, buffer, rate })
}

/// Box-filtered linear resampling. Speech below 8 kHz survives fine, which is all Whisper uses.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio).floor() as usize;
    let half = (ratio / 2.0).max(0.5);
    (0..out_len)
        .map(|i| {
            let center = i as f64 * ratio;
            if ratio > 1.0 {
                let lo = (center - half).max(0.0) as usize;
                let hi = ((center + half).ceil() as usize).min(input.len()).max(lo + 1);
                input[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
            } else {
                let j = center.floor() as usize;
                let frac = (center - j as f64) as f32;
                let a = input[j.min(input.len() - 1)];
                let b = input[(j + 1).min(input.len() - 1)];
                a + (b - a) * frac
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::resample;

    #[test]
    fn resamples_48k_to_16k() {
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin()).collect();
        let out = resample(&input, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        assert!((out[1000] - input[3000]).abs() < 0.05);
    }
}
