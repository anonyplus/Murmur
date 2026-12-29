//! Space-optimized pure-Rust 16 kHz mono 4:1 IMA-ADPCM WAV audio storage.
//!
//! Cuts recording disk footprint by **75%** (~486 KB/minute vs 1.92 MB/minute for
//! standard 16-bit PCM) with zero external C/C++ codecs, sub-millisecond encode/decode,
//! and standard RIFF WAV headers (`WAVE_FORMAT_DVI_ADPCM = 0x0011`).

use anyhow::{Result, bail};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub const SAMPLE_RATE: u32 = 16_000;
const BLOCK_ALIGN: usize = 256;
// Header is 4 bytes (predictor i16 + step_index u8 + reserved u8), followed by
// (256 - 4) * 2 = 504 nibbles => 1 + 504 = 505 samples per 256-byte block.
const SAMPLES_PER_BLOCK: usize = 1 + (BLOCK_ALIGN - 4) * 2;

const INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

/// Encode 16 kHz mono f32 samples in `[-1.0, 1.0]` to a compact 4:1 IMA-ADPCM WAV file.
/// Returns the written byte size.
pub fn write_adpcm_wav(path: &Path, samples: &[f32]) -> Result<u64> {
    let pcm: Vec<i16> = samples
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .collect();
    let total_samples = pcm.len();
    let num_blocks = total_samples.div_ceil(SAMPLES_PER_BLOCK).max(1);
    let data_bytes = num_blocks * BLOCK_ALIGN;

    let mut data = Vec::with_capacity(data_bytes);
    let mut step_index: i32 = 0;

    for blk in 0..num_blocks {
        let start = blk * SAMPLES_PER_BLOCK;
        let first = if start < pcm.len() { pcm[start] } else { 0 };
        let mut predictor: i32 = first as i32;

        // Block header: 4 bytes
        data.extend_from_slice(&first.to_le_bytes());
        data.push(step_index.clamp(0, 88) as u8);
        data.push(0u8);

        let mut i = 1usize;
        while i < SAMPLES_PER_BLOCK {
            let s0 = pcm.get(start + i).copied().unwrap_or(0) as i32;
            let n0 = encode_nibble(s0, &mut predictor, &mut step_index);
            let s1 = pcm.get(start + i + 1).copied().unwrap_or(0) as i32;
            let n1 = encode_nibble(s1, &mut predictor, &mut step_index);
            data.push((n0 & 0x0F) | ((n1 & 0x0F) << 4));
            i += 2;
        }
    }

    // Build standard RIFF WAV with fmt (20 bytes) + fact (12 bytes) + data chunk.
    let avg_bytes_per_sec = ((SAMPLE_RATE as usize * BLOCK_ALIGN) / SAMPLES_PER_BLOCK) as u32;
    let riff_size = (4 + 28 + 12 + 8 + data.len()) as u32;

    let mut out = Vec::with_capacity(riff_size as usize + 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");

    // fmt chunk (format 0x0011 = DVI/IMA ADPCM)
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&20u32.to_le_bytes());
    out.extend_from_slice(&0x0011u16.to_le_bytes()); // wFormatTag
    out.extend_from_slice(&1u16.to_le_bytes()); // nChannels = 1
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&avg_bytes_per_sec.to_le_bytes());
    out.extend_from_slice(&(BLOCK_ALIGN as u16).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // wBitsPerSample = 4
    out.extend_from_slice(&2u16.to_le_bytes()); // cbSize = 2
    out.extend_from_slice(&(SAMPLES_PER_BLOCK as u16).to_le_bytes());

    // fact chunk (exact sample count)
    out.extend_from_slice(b"fact");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&(total_samples as u32).to_le_bytes());

    // data chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);

    let mut f = File::create(path)?;
    f.write_all(&out)?;
    f.flush()?;
    Ok(out.len() as u64)
}

/// Decode either our 4:1 IMA-ADPCM WAV or standard 16-bit PCM WAV back into
/// 16 kHz mono `Vec<f32>` in `[-1.0, 1.0]` (for playback and Re-transcribe).
pub fn read_wav_to_f32(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("not a valid WAV file");
    }

    let mut format_tag = 0u16;
    let mut channels = 1u16;
    let mut sample_rate = SAMPLE_RATE;
    let mut block_align = BLOCK_ALIGN;
    let mut samples_per_block = SAMPLES_PER_BLOCK;
    let mut fact_samples: Option<usize> = None;
    let mut data_slice: Option<&[u8]> = None;

    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let payload_start = pos + 8;
        let payload_end = (payload_start + size).min(bytes.len());
        let chunk = &bytes[payload_start..payload_end];

        if id == b"fmt " && chunk.len() >= 16 {
            format_tag = u16::from_le_bytes(chunk[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(chunk[2..4].try_into().unwrap()).max(1);
            sample_rate = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
            block_align = u16::from_le_bytes(chunk[12..14].try_into().unwrap()) as usize;
            if format_tag == 0x0011 && chunk.len() >= 20 {
                samples_per_block = u16::from_le_bytes(chunk[18..20].try_into().unwrap()) as usize;
            }
        } else if id == b"fact" && chunk.len() >= 4 {
            fact_samples = Some(u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as usize);
        } else if id == b"data" {
            data_slice = Some(chunk);
        }

        pos = payload_start + size + (size & 1);
    }

    let Some(data) = data_slice else {
        bail!("WAV missing data chunk");
    };

    match format_tag {
        0x0011 => {
            if block_align < 4 {
                bail!("invalid ADPCM block align");
            }
            let num_blocks = data.len() / block_align;
            let mut out = Vec::with_capacity(num_blocks * samples_per_block);
            for b in 0..num_blocks {
                let blk = &data[b * block_align..(b + 1) * block_align];
                let mut predictor = i16::from_le_bytes([blk[0], blk[1]]) as i32;
                let mut step_index = (blk[2] as i32).clamp(0, 88);
                out.push(predictor as f32 / 32768.0);
                for &byte in &blk[4..] {
                    let n0 = byte & 0x0F;
                    let n1 = (byte >> 4) & 0x0F;
                    out.push(decode_nibble(n0, &mut predictor, &mut step_index) as f32 / 32768.0);
                    out.push(decode_nibble(n1, &mut predictor, &mut step_index) as f32 / 32768.0);
                }
            }
            if let Some(exact) = fact_samples {
                out.truncate(exact);
            }
            Ok((out, sample_rate))
        }
        0x0001 => {
            // Standard 16-bit PCM fallback
            let ch = channels as usize;
            let frames = data.len() / (2 * ch);
            let mut out = Vec::with_capacity(frames);
            for f in 0..frames {
                let mut sum = 0.0f32;
                for c in 0..ch {
                    let idx = (f * ch + c) * 2;
                    let s = i16::from_le_bytes([data[idx], data[idx + 1]]);
                    sum += s as f32 / 32768.0;
                }
                out.push(sum / ch as f32);
            }
            Ok((out, sample_rate))
        }
        other => bail!("unsupported WAV format tag 0x{other:04x}"),
    }
}

#[inline]
fn encode_nibble(sample: i32, predictor: &mut i32, step_index: &mut i32) -> u8 {
    let step = STEP_TABLE[*step_index as usize];
    let mut diff = sample - *predictor;
    let mut nibble = 0u8;
    if diff < 0 {
        nibble = 8;
        diff = -diff;
    }
    let mut delta = step >> 3;
    if diff >= step {
        nibble |= 4;
        diff -= step;
        delta += step;
    }
    if diff >= (step >> 1) {
        nibble |= 2;
        diff -= step >> 1;
        delta += step >> 1;
    }
    if diff >= (step >> 2) {
        nibble |= 1;
        delta += step >> 2;
    }
    if (nibble & 8) != 0 {
        *predictor = (*predictor - delta).clamp(-32768, 32767);
    } else {
        *predictor = (*predictor + delta).clamp(-32768, 32767);
    }
    *step_index = (*step_index + INDEX_TABLE[nibble as usize]).clamp(0, 88);
    nibble
}

#[inline]
fn decode_nibble(nibble: u8, predictor: &mut i32, step_index: &mut i32) -> i32 {
    let step = STEP_TABLE[*step_index as usize];
    let mut delta = step >> 3;
    if (nibble & 4) != 0 {
        delta += step;
    }
    if (nibble & 2) != 0 {
        delta += step >> 1;
    }
    if (nibble & 1) != 0 {
        delta += step >> 2;
    }
    if (nibble & 8) != 0 {
        *predictor = (*predictor - delta).clamp(-32768, 32767);
    } else {
        *predictor = (*predictor + delta).clamp(-32768, 32767);
    }
    *step_index = (*step_index + INDEX_TABLE[nibble as usize]).clamp(0, 88);
    *predictor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adpcm_roundtrip_and_4x_compression() {
        // 2 seconds of 440 Hz tone @ 16 kHz = 32,000 samples (64 KB raw PCM)
        let src: Vec<f32> = (0..32_000)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin() * 0.6)
            .collect();
        let tmp = std::env::temp_dir().join(format!("murmur_adpcm_{}.wav", std::process::id()));
        let written = write_adpcm_wav(&tmp, &src).unwrap();
        assert!(written < 18_000, "expected ~4:1 compression (<18 KB), got {written}");

        let (decoded, sr) = read_wav_to_f32(&tmp).unwrap();
        assert_eq!(sr, 16_000);
        assert_eq!(decoded.len(), src.len());

        let mse: f32 = src
            .iter()
            .zip(&decoded)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            / src.len() as f32;
        assert!(mse < 0.002, "ADPCM reconstruction MSE too high: {mse}");
        let _ = std::fs::remove_file(&tmp);
    }
}
