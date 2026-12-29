//! Resilient microphone capture (`cpal`), 16 kHz resampling, real-time 16-bin FFT
//! voice spectrum, embedded iOS 27 Siri Liquid Glass chimes, and History playback.

use crate::storage_audio;
use anyhow::{Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use rustfft::{FftPlanner, num_complex::Complex};
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

const CHIME_START: &[u8] = include_bytes!("../assets/siri27_start.wav");
const CHIME_STOP: &[u8] = include_bytes!("../assets/siri27_stop.wav");

pub const TARGET_SR: u32 = 16_000;

/// List all available input device names (fresh query — picks up newly plugged headsets).
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    let mut names: Vec<String> = devices
        .filter_map(|d| d.description().ok().map(|desc| desc.name().to_string()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Active microphone recording handle. Dropping stops and releases the mic immediately
/// (so zero Windows mic-in-use privacy dot when idle!).
pub struct ActiveRecording {
    _stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    peak_rms: Arc<Mutex<f32>>,
    _device_used: String,
    fallback_notice: Option<String>,
}

impl ActiveRecording {
    pub fn start(
        preferred_device: Option<&str>,
        live_pcm_tx: Option<Sender<Vec<f32>>>,
        on_levels: Arc<dyn Fn([f32; 16], f32) + Send + Sync>,
    ) -> Result<Self> {
        let host = cpal::default_host();
        let mut fallback_notice = None;

        let device = if let Some(wanted) = preferred_device.filter(|s| !s.trim().is_empty()) {
            let found = host.input_devices().ok().and_then(|mut devs| {
                devs.find(|d| {
                    d.description()
                        .ok()
                        .map(|desc| desc.name() == wanted)
                        .unwrap_or(false)
                })
            });
            match found {
                Some(d) => d,
                None => {
                    fallback_notice = Some(format!(
                        "Mic '{wanted}' unplugged — using system default"
                    ));
                    host.default_input_device()
                        .ok_or_else(|| anyhow::anyhow!("No microphone detected"))?
                }
            }
        } else {
            host.default_input_device()
                .ok_or_else(|| anyhow::anyhow!("No microphone detected"))?
        };

        let device_used = device
            .description()
            .ok()
            .map(|d| d.name().to_string())
            .unwrap_or_else(|| "Default Microphone".into());

        let supported = device
            .default_input_config()
            .map_err(|e| anyhow::anyhow!("Microphone config error: {e}"))?;
        let in_rate = supported.sample_rate();
        let channels = supported.channels().max(1) as usize;
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity(TARGET_SR as usize * 15)));
        let peak_rms = Arc::new(Mutex::new(0.0f32));

        let processor = Arc::new(Mutex::new(AudioIngest::new(
            in_rate,
            channels,
            Arc::clone(&samples),
            Arc::clone(&peak_rms),
            live_pcm_tx,
            on_levels,
        )));

        let err_fn = |err| {
            log::error!("Microphone stream error: {err}");
        };

        let stream = match sample_format {
            cpal::SampleFormat::F32 => {
                let p = Arc::clone(&processor);
                device.build_input_stream(
                    config,
                    move |data: &[f32], _| p.lock().push_interleaved_f32(data),
                    err_fn,
                    None,
                )?
            }
            cpal::SampleFormat::I16 => {
                let p = Arc::clone(&processor);
                device.build_input_stream(
                    config,
                    move |data: &[i16], _| {
                        let tmp: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                        p.lock().push_interleaved_f32(&tmp);
                    },
                    err_fn,
                    None,
                )?
            }
            cpal::SampleFormat::U16 => {
                let p = Arc::clone(&processor);
                device.build_input_stream(
                    config,
                    move |data: &[u16], _| {
                        let tmp: Vec<f32> = data
                            .iter()
                            .map(|&s| (s as f32 - 32768.0) / 32768.0)
                            .collect();
                        p.lock().push_interleaved_f32(&tmp);
                    },
                    err_fn,
                    None,
                )?
            }
            other => bail!("Unsupported microphone sample format: {other:?}"),
        };

        stream
            .play()
            .map_err(|e| anyhow::anyhow!("Failed to start microphone stream: {e}"))?;

        Ok(Self {
            _stream: stream,
            samples,
            peak_rms,
            _device_used: device_used,
            fallback_notice,
        })
    }

    pub fn fallback_notice(&self) -> Option<&str> {
        self.fallback_notice.as_deref()
    }

    /// Stop the microphone stream and return `(16kHz mono PCM, peak_rms)`.
    pub fn finish(self) -> (Vec<f32>, f32) {
        drop(self._stream);
        let pcm = std::mem::take(&mut *self.samples.lock());
        let rms = *self.peak_rms.lock();
        (pcm, rms)
    }
}

struct AudioIngest {
    in_rate: u32,
    channels: usize,
    resample_phase: f64,
    prev_sample: f32,
    samples: Arc<Mutex<Vec<f32>>>,
    peak_rms: Arc<Mutex<f32>>,
    live_tx: Option<Sender<Vec<f32>>>,
    live_buf: Vec<f32>,
    mono_in_buf: Vec<f32>,
    mono16_buf: Vec<f32>,
    fft_buf: Vec<f32>,
    fft_plan: Arc<dyn rustfft::Fft<f32>>,
    fft_complex: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    hann_win: [f32; 512],
    smooth_bins: [f32; 16],
    on_levels: Arc<dyn Fn([f32; 16], f32) + Send + Sync>,
}

impl AudioIngest {
    fn new(
        in_rate: u32,
        channels: usize,
        samples: Arc<Mutex<Vec<f32>>>,
        peak_rms: Arc<Mutex<f32>>,
        live_tx: Option<Sender<Vec<f32>>>,
        on_levels: Arc<dyn Fn([f32; 16], f32) + Send + Sync>,
    ) -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fft_plan = planner.plan_fft_forward(512);
        let scratch_len = fft_plan.get_inplace_scratch_len();
        let mut hann_win = [0.0f32; 512];
        for (i, w) in hann_win.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / 511.0).cos());
        }
        Self {
            in_rate: in_rate.max(8000),
            channels: channels.max(1),
            resample_phase: 0.0,
            prev_sample: 0.0,
            samples,
            peak_rms,
            live_tx,
            live_buf: Vec::with_capacity(3200),
            mono_in_buf: Vec::with_capacity(4096),
            mono16_buf: Vec::with_capacity(2048),
            fft_buf: Vec::with_capacity(1024),
            fft_plan,
            fft_complex: vec![Complex::new(0.0, 0.0); 512],
            fft_scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            hann_win,
            smooth_bins: [0.0; 16],
            on_levels,
        }
    }

    fn push_interleaved_f32(&mut self, data: &[f32]) {
        if data.is_empty() {
            return;
        }
        let frames = data.len() / self.channels;
        if frames == 0 {
            return;
        }

        // Reuse pre-allocated scratch buffers so the real-time WASAPI audio callback does
        // ZERO heap allocations during normal dictation!
        self.mono_in_buf.clear();
        self.mono16_buf.clear();
        let step = self.in_rate as f64 / TARGET_SR as f64;

        let inv_ch = 1.0 / self.channels as f32;
        for f in 0..frames {
            let mut sum = 0.0f32;
            let base = f * self.channels;
            for c in 0..self.channels {
                sum += data[base + c];
            }
            self.mono_in_buf.push(sum * inv_ch);
        }

        if self.in_rate == TARGET_SR {
            self.mono16_buf.extend_from_slice(&self.mono_in_buf);
        } else {
            let mut pos = self.resample_phase;
            let n_in = self.mono_in_buf.len();
            while pos < n_in as f64 {
                let idx = pos.floor() as isize;
                let frac = (pos - idx as f64) as f32;
                let s0 = if idx < 0 {
                    self.prev_sample
                } else {
                    self.mono_in_buf[idx as usize]
                };
                let s1 = self.mono_in_buf[(idx + 1).min(n_in as isize - 1).max(0) as usize];
                self.mono16_buf.push(s0 + (s1 - s0) * frac);
                pos += step;
            }
            self.resample_phase = pos - n_in as f64;
            if let Some(&last) = self.mono_in_buf.last() {
                self.prev_sample = last;
            }
        }

        if self.mono16_buf.is_empty() {
            return;
        }

        // Append to full recording buffer (cap at 30 min safety limit).
        {
            let mut dst = self.samples.lock();
            if dst.len() < TARGET_SR as usize * 60 * 30 {
                dst.extend_from_slice(&self.mono16_buf);
            }
        }

        // Feed live streaming ASR in ~160 ms chunks (2560 samples).
        if let Some(ref tx) = self.live_tx {
            self.live_buf.extend_from_slice(&self.mono16_buf);
            if self.live_buf.len() >= 2560 {
                let chunk = std::mem::take(&mut self.live_buf);
                let _ = tx.send(chunk);
            }
        }

        // Compute zero-allocation 512-point Hann-windowed FFT & RMS for the Siri pill.
        self.fft_buf.extend_from_slice(&self.mono16_buf);
        while self.fft_buf.len() >= 512 {
            let mut sq_sum = 0.0f32;
            for i in 0..512 {
                let x = self.fft_buf[i];
                sq_sum += x * x;
                self.fft_complex[i] = Complex::new(x * self.hann_win[i], 0.0);
            }
            self.fft_buf.drain(..512);
            let rms = (sq_sum / 512.0).sqrt();
            {
                let mut pk = self.peak_rms.lock();
                if rms > *pk {
                    *pk = rms;
                }
            }

            self.fft_plan
                .process_with_scratch(&mut self.fft_complex, &mut self.fft_scratch);

            // Map vocal range (bins 2..192 = ~62 Hz .. 6000 Hz) into 16 perceptual bands.
            let edges = [2, 4, 6, 9, 12, 16, 21, 27, 35, 45, 57, 72, 90, 112, 136, 162, 192];
            for b in 0..16 {
                let lo = edges[b];
                let hi = edges[b + 1].min(256);
                let mut energy = 0.0f32;
                for c in &self.fft_complex[lo..hi] {
                    energy += c.norm();
                }
                let avg = energy / (hi - lo).max(1) as f32;
                // Calibrated for laptop mics so relaxed conversational speech immediately
                // drives rich 0.45..0.95 levels while room floor stays calm near 0!
                let noise_floor = (avg - 0.012).max(0.0);
                let norm = ((noise_floor * 2.15).ln_1p() * 1.15).clamp(0.0, 1.0);
                let prev = self.smooth_bins[b];
                self.smooth_bins[b] = if norm > prev {
                    prev * 0.24 + norm * 0.76
                } else {
                    prev * 0.68 + norm * 0.32
                };
            }
            (self.on_levels)(self.smooth_bins, rms);
        }
    }
}

/// Manages sound effects (iOS 27 Siri chimes) and History recording playback.
pub struct SoundPlayer {
    playback_stop: Arc<AtomicBool>,
    playing_id: Arc<Mutex<Option<i64>>>,
}

impl SoundPlayer {
    pub fn new() -> Self {
        Self {
            playback_stop: Arc::new(AtomicBool::new(false)),
            playing_id: Arc::new(Mutex::new(None)),
        }
    }

    pub fn playing_history_id(&self) -> Option<i64> {
        *self.playing_id.lock()
    }

    pub fn stop_playback(&self) {
        self.playback_stop.store(true, Ordering::SeqCst);
        *self.playing_id.lock() = None;
    }

    /// Play embedded iOS 27 Liquid Glass start or stop chime asynchronously.
    pub fn play_chime(&self, start: bool, volume: f32) {
        let bytes = if start { CHIME_START } else { CHIME_STOP };
        let vol = volume.clamp(0.0, 1.0);
        if vol <= 0.01 {
            return;
        }
        std::thread::Builder::new()
            .name("siri27-chime".into())
            .spawn(move || {
                let Ok(sink_handle): Result<MixerDeviceSink, _> =
                    DeviceSinkBuilder::open_default_sink()
                else {
                    return;
                };
                let player = Player::connect_new(sink_handle.mixer());
                player.set_volume(vol);
                if let Ok(src) = Decoder::new(Cursor::new(bytes)) {
                    player.append(src);
                    player.sleep_until_end();
                }
            })
            .ok();
    }

    /// Play a saved History audio file (4:1 ADPCM or PCM WAV). Automatically stops
    /// any currently playing item. Calls `on_done` when playback stops/ends.
    pub fn play_history_file(
        &self,
        entry_id: i64,
        path: &Path,
        on_done: Arc<dyn Fn() + Send + Sync>,
    ) {
        self.stop_playback();
        // Tiny yield so prior playback thread observes stop flag.
        std::thread::sleep(std::time::Duration::from_millis(25));

        let stop_flag = Arc::new(AtomicBool::new(false));
        self.playback_stop.store(false, Ordering::SeqCst);
        let shared_stop = Arc::clone(&self.playback_stop);
        let playing_id = Arc::clone(&self.playing_id);
        *playing_id.lock() = Some(entry_id);
        let path_owned = path.to_path_buf();

        std::thread::Builder::new()
            .name("history-play".into())
            .spawn(move || {
                if let Ok((samples, sr)) = storage_audio::read_wav_to_f32(&path_owned)
                    && let Ok(sink_handle) = DeviceSinkBuilder::open_default_sink() {
                        let player = Player::connect_new(sink_handle.mixer());
                        let buf = rodio::buffer::SamplesBuffer::new(
                            std::num::NonZero::new(1).unwrap(),
                            std::num::NonZero::new(sr.max(8000)).unwrap(),
                            samples,
                        );
                        player.append(buf);
                        while !player.empty() {
                            if shared_stop.load(Ordering::Relaxed)
                                || stop_flag.load(Ordering::Relaxed)
                            {
                                player.stop();
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(40));
                        }
                    }
                let mut guard = playing_id.lock();
                if *guard == Some(entry_id) {
                    *guard = None;
                }
                drop(guard);
                on_done();
            })
            .ok();
    }
}
