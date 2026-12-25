use nih_plug::prelude::*;
use std::io::Read;
use std::sync::atomic::Ordering;

/// The first channel that carries something of a 16, 24 or 32-bit WAV file.
fn read_wav(path: &str) -> Option<Vec<f32>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.read_to_end(&mut bytes).ok()?;
    let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]) as usize;
    let u32_at = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as usize;
    let (mut at, mut format, mut channels, mut bits) = (12, 1, 1, 16);
    while at + 8 <= bytes.len() {
        let (id, size) = (&bytes[at..at + 4], u32_at(at + 4));
        if id == b"fmt " {
            (format, channels, bits) = (u16_at(at + 8), u16_at(at + 10), u16_at(at + 22));
        } else if id == b"data" {
            let width = bits / 8;
            let data = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
            let mut all = vec![Vec::new(); channels];
            for (n, sample) in data.chunks_exact(width).enumerate() {
                let value = if format == 3 {
                    f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]])
                } else {
                    let mut raw = [0u8; 4];
                    raw[4 - width..].copy_from_slice(sample);
                    i32::from_le_bytes(raw) as f32 / 2_147_483_648.0
                };
                all[n % channels].push(value);
            }
            let power = |channel: &Vec<f32>| channel.iter().map(|x| x * x).sum::<f32>();
            return all.into_iter().max_by(|a, b| power(a).total_cmp(&power(b)));
        }
        at += 8 + size + size % 2;
    }
    None
}

fn main() {
    // `EPURE_DEMO=1` plays a made-up take into the cleaner, to work on the interface without a
    // host; `EPURE_TAKE=some.wav` plays that recording instead (at 48 kHz, as it is).
    if let Ok(path) = std::env::var("EPURE_TAKE") {
        match read_wav(&path) {
            Some(take) if !take.is_empty() => {
                let _ = epure::DEMO_TAKE.set(take);
                epure::DEMO.store(true, Ordering::Relaxed);
            }
            _ => eprintln!("{path}: not a WAV file this can read"),
        }
    }
    if std::env::var("EPURE_DEMO").is_ok_and(|value| !value.is_empty()) {
        epure::DEMO.store(true, Ordering::Relaxed);
    }
    nih_export_standalone::<epure::Epure>();
}
