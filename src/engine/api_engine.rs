//! OpenAI-compatible remote / LAN speech transcription client (`/v1/audio/transcriptions`).
//!
//! Pure-Rust zero-extra-dependency multipart/form-data implementation over existing `reqwest`:
//! - Works with local self-hosted servers (`whisper.cpp`, `speaches`, LocalAI, self-hosted
//!   Parakeet / TinyASR gateways) as well as cloud OpenAI & Groq APIs.
//! - Encodes 16 kHz mono PCM into an in-memory 16-bit WAV (zero temp disk writes!).
//! - Passes optional `language` and top-priority active Vocabulary terms in `prompt`.
//! - Never logs API keys; checks `cancel` before and after upload.

use crate::audio::TARGET_SR;
use crate::settings::ApiEndpointConfig;
use crate::vocab::VocabConfig;
use anyhow::{Result, anyhow, bail};
use reqwest::blocking::Client;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Build the full transcription endpoint URL from a flexible user-provided base URL.
pub fn transcription_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/audio/transcriptions") {
        trimmed.to_string()
    } else if trimmed.ends_with("/v1") {
        format!("{trimmed}/audio/transcriptions")
    } else {
        format!("{trimmed}/v1/audio/transcriptions")
    }
}

/// Build the `/v1/models` probe URL for testing an OpenAI-compatible endpoint.
pub fn models_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if let Some(root) = trimmed.strip_suffix("/audio/transcriptions") {
        format!("{root}/models")
    } else if trimmed.ends_with("/v1") {
        format!("{trimmed}/models")
    } else {
        format!("{trimmed}/v1/models")
    }
}

/// Encode 16 kHz mono `f32` samples directly into an in-memory 16-bit PCM WAV buffer.
pub fn encode_pcm16_wav(pcm: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in pcm {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

/// Assemble an RFC 7578 `multipart/form-data` payload containing `file`, `model`,
/// `response_format=json`, plus optional `language` and `prompt`.
fn build_multipart_body(
    boundary: &str,
    wav_bytes: &[u8],
    model: &str,
    language: Option<&str>,
    prompt: Option<&str>,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav_bytes.len() + 1024);

    let mut push_field = |name: &str, value: &str| {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    };

    push_field("model", model);
    push_field("response_format", "json");
    if let Some(lang) = language
        && !lang.is_empty()
        && lang != "auto"
    {
        push_field("language", lang);
    }
    if let Some(pr) = prompt
        && !pr.trim().is_empty()
    {
        push_field("prompt", pr.trim());
    }

    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(wav_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// Transcribe 16 kHz mono PCM via an OpenAI-compatible `/v1/audio/transcriptions` endpoint.
pub fn transcribe_via_api(
    endpoint: &ApiEndpointConfig,
    pcm: &[f32],
    vocab: &VocabConfig,
    cancel: &AtomicBool,
) -> Result<(String, String)> {
    if cancel.load(Ordering::SeqCst) {
        bail!("cancelled");
    }
    if endpoint.base_url.trim().is_empty() {
        bail!("API base URL is empty");
    }
    let model = if endpoint.model.trim().is_empty() {
        "whisper-1"
    } else {
        endpoint.model.trim()
    };
    let lang = endpoint.language.trim();
    let lang_opt = if lang.is_empty() || lang.eq_ignore_ascii_case("auto") {
        None
    } else {
        Some(lang)
    };

    // Pass top active domain terms as an optional Whisper/OpenAI prompt (capped cleanly ~600 chars)
    let prompt_str = {
        let phrases = vocab.decoder_priority_phrases(48);
        if phrases.is_empty() {
            None
        } else {
            let mut s = String::new();
            for p in phrases {
                if s.len() + p.len() + 2 > 600 {
                    break;
                }
                if !s.is_empty() {
                    s.push_str(", ");
                }
                s.push_str(&p);
            }
            Some(s)
        }
    };

    let wav = encode_pcm16_wav(pcm, TARGET_SR);
    let boundary = format!(
        "----MurmurBoundary{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0x4D55524D)
    );
    let body = build_multipart_body(
        &boundary,
        &wav,
        model,
        lang_opt,
        prompt_str.as_deref(),
    );

    let url = transcription_url(&endpoint.base_url);
    let timeout = Duration::from_secs(endpoint.timeout_secs.clamp(5, 180));
    let client = Client::builder()
        .timeout(timeout)
        .user_agent(concat!("Murmur/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| anyhow!("HTTP client error: {e}"))?;

    let mut req = client
        .post(&url)
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body);
    if !endpoint.api_key.trim().is_empty() {
        req = req.bearer_auth(endpoint.api_key.trim());
    }

    log::info!(
        "API transcribe POST {} (model='{}', wav={} KB)",
        url,
        model,
        wav.len() / 1024
    );

    let resp = req.send().map_err(|e| anyhow!("API request failed: {e}"))?;
    if cancel.load(Ordering::SeqCst) {
        bail!("cancelled");
    }

    let status = resp.status();
    let resp_text = resp
        .text()
        .map_err(|e| anyhow!("Failed reading API response: {e}"))?;
    if !status.is_success() {
        let preview: String = resp_text.chars().take(180).collect();
        bail!("API HTTP {} — {}", status.as_u16(), preview.trim());
    }

    // Parse OpenAI JSON `{"text": "...", "language": "..."}` or fall back to plain text.
    let (text, detected_lang) = if let Ok(val) = serde_json::from_str::<serde_json::Value>(&resp_text)
    {
        let txt = val
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let det = val
            .get("language")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| lang_opt.map(|s| s.to_string()))
            .unwrap_or_else(|| "auto".to_string());
        (txt, det)
    } else {
        (
            resp_text.trim().to_string(),
            lang_opt.unwrap_or("auto").to_string(),
        )
    };

    Ok((text, detected_lang))
}

/// Probe an OpenAI-compatible API endpoint (`GET /v1/models`) and return a human summary
/// with latency and available model count (never leaks API key!).
pub fn test_api_connection(endpoint: &ApiEndpointConfig) -> Result<String> {
    if endpoint.base_url.trim().is_empty() {
        bail!("Enter a Base URL first");
    }
    let url = models_url(&endpoint.base_url);
    let client = Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(concat!("Murmur/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| anyhow!("HTTP client error: {e}"))?;

    let t0 = Instant::now();
    let mut req = client.get(&url);
    if !endpoint.api_key.trim().is_empty() {
        req = req.bearer_auth(endpoint.api_key.trim());
    }
    let resp = req
        .send()
        .map_err(|e| anyhow!("Could not reach endpoint: {e}"))?;
    let ms = t0.elapsed().as_millis();
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        bail!("Auth rejected (HTTP {}) — check API key", status.as_u16());
    }
    if !status.is_success() {
        // Some minimal whisper servers only expose POST /v1/audio/transcriptions (404 on /models)
        if status.as_u16() == 404 || status.as_u16() == 405 {
            return Ok(format!("Server reachable ({ms} ms) — ready for /audio/transcriptions"));
        }
        bail!("HTTP {}", status.as_u16());
    }

    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body)
        && let Some(arr) = val.get("data").and_then(|d| d.as_array())
    {
        return Ok(format!("Connected ({ms} ms · {} models advertised)", arr.len()));
    }
    Ok(format!("Connected ({ms} ms)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_url_normalization_handles_variants() {
        assert_eq!(
            transcription_url("http://127.0.0.1:8000"),
            "http://127.0.0.1:8000/v1/audio/transcriptions"
        );
        assert_eq!(
            transcription_url("http://127.0.0.1:8000/v1/"),
            "http://127.0.0.1:8000/v1/audio/transcriptions"
        );
        assert_eq!(
            transcription_url("https://api.openai.com/v1/audio/transcriptions"),
            "https://api.openai.com/v1/audio/transcriptions"
        );
        assert_eq!(
            models_url("https://api.groq.com/openai/v1"),
            "https://api.groq.com/openai/v1/models"
        );
    }

    #[test]
    fn wav_encoder_produces_valid_riff_header() {
        let pcm = vec![0.0f32, 0.5, -0.5, 1.0];
        let wav = encode_pcm16_wav(&pcm, 16000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + pcm.len() * 2);
    }
}
