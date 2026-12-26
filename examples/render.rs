//! Cleans a WAV file and tells what was found: `render in.wav out.wav [channel] [key=value …]`.
use epure::clean::{kind, Cleaner, Column, Settings};
use std::io::{Read, Write};

fn read(path: &str) -> (u32, usize, Vec<Vec<f32>>) {
    let mut bytes = Vec::new();
    std::fs::File::open(path).unwrap().read_to_end(&mut bytes).unwrap();
    let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]) as usize;
    let u32_at = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as usize;
    let (mut at, mut format, mut channels, mut rate, mut bits) = (12, 1, 1, 48_000, 16);
    loop {
        let (id, size) = (&bytes[at..at + 4], u32_at(at + 4));
        if id == b"fmt " {
            (format, channels, rate, bits) = (u16_at(at + 8), u16_at(at + 10), u32_at(at + 12), u16_at(at + 22));
        } else if id == b"data" {
            let width = bits / 8;
            let data = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
            let mut out = vec![Vec::new(); channels];
            for (n, sample) in data.chunks_exact(width).enumerate() {
                let value = if format == 3 {
                    f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]])
                } else {
                    let mut raw = [0u8; 4];
                    raw[4 - width..].copy_from_slice(sample);
                    i32::from_le_bytes(raw) as f32 / 2_147_483_648.0
                };
                out[n % channels].push(value);
            }
            return (rate as u32, channels, out);
        }
        at += 8 + size + size % 2;
    }
}

fn write(path: &str, rate: u32, channels: &[Vec<f32>]) {
    let count = channels[0].len();
    let size = (count * channels.len() * 3) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(channels.len() as u16).to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels.len() as u32 * 3).to_le_bytes());
    out.extend_from_slice(&((channels.len() * 3) as u16).to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    for n in 0..count {
        for channel in channels {
            let value = (channel[n].clamp(-1.0, 1.0) * 8_388_607.0) as i32;
            out.extend_from_slice(&value.to_le_bytes()[..3]);
        }
    }
    std::fs::File::create(path).unwrap().write_all(&out).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (rate, _, all) = read(&args[1]);
    // The takes this was written for have the microphone on one channel only.
    let pick: Option<usize> = args.get(3).and_then(|c| c.parse().ok());
    let mut channels: Vec<Vec<f32>> = match pick {
        Some(c) => vec![all[c.min(all.len() - 1)].clone()],
        None => all,
    };
    let mut settings = Settings::default();
    let mut verbose = false;
    for arg in &args[3..] {
        let Some((key, value)) = arg.split_once('=') else {
            continue;
        };
        let number: f64 = value.parse().unwrap_or(0.0);
        match key {
            "lowcut" => settings.low_cut_hz = number,
            "noise" => settings.noise_db = number,
            "breath" => settings.breath_db = number,
            "sibilance" => settings.sibilance_db = number,
            "pop" => settings.pop_db = number,
            "click" => settings.click = number,
            "gap" => settings.gap_db = number,
            "delta" => settings.delta = number > 0.0,
            "centre" => settings.centre = number > 0.0,
            "gain" => channels
                .iter_mut()
                .flatten()
                .for_each(|x| *x *= 10f32.powf(number as f32 / 20.0)),
            "verbose" => verbose = number > 0.0,
            _ => panic!("unknown setting {key}"),
        }
    }
    let mut cleaner = Cleaner::new(rate as f64, channels.len());
    let latency = cleaner.latency();
    let step = cleaner.step_seconds();
    for channel in &mut channels {
        channel.extend(std::iter::repeat_n(0.0, latency));
    }
    let mut columns: Vec<Column> = Vec::new();
    let start = std::time::Instant::now();
    {
        let mut slices: Vec<&mut [f32]> = channels.iter_mut().map(|c| c.as_mut_slice()).collect();
        let count = slices[0].len();
        let mut at = 0;
        while at < count {
            let end = (at + 512).min(count);
            let mut block: Vec<&mut [f32]> = slices.iter_mut().map(|s| &mut s[at..end]).collect();
            cleaner.process(&settings, &mut block, |column| columns.push(column));
            at = end;
        }
    }
    let seconds = channels[0].len() as f64 / rate as f64;
    println!(
        "{rate} Hz, {:.1} s, latency {latency} samples ({:.0} ms), {:.2} % of a core",
        seconds,
        latency as f64 / rate as f64 * 1e3,
        start.elapsed().as_secs_f64() / seconds * 100.0
    );
    for channel in &mut channels {
        channel.drain(..latency);
    }
    write(&args[2], rate, &channels);

    // The columns are late by the latency too.
    let late = (latency as f64 / rate as f64 / step).round() as usize;
    let columns = &columns[late.min(columns.len())..];
    for (name, bit) in [
        ("voice", kind::VOICE),
        ("breath", kind::BREATH),
        ("sibilant", kind::SIBILANT),
        ("pop", kind::POP),
        ("gap", kind::GAP),
        ("click", kind::CLICK),
    ] {
        let mut events = Vec::new();
        let mut from = None;
        for (n, column) in columns.iter().enumerate() {
            match (column.kinds & bit != 0, from) {
                (true, None) => from = Some(n),
                (false, Some(start)) => {
                    events.push((start, n));
                    from = None;
                }
                _ => {}
            }
        }
        let total: usize = events.iter().map(|(a, b)| b - a).sum();
        println!(
            "{name:9} {:3} times, {:5.1} % of the time",
            events.len(),
            100.0 * total as f64 / columns.len() as f64
        );
        if verbose && bit != kind::VOICE && bit != kind::GAP {
            for (a, b) in &events {
                let deepest = columns[*a..*b]
                    .iter()
                    .fold(0.0f32, |m, c| m.min(c.gain_db).min(c.sibilance_db).min(c.pop_db));
                let level = columns[*a..*b].iter().map(|c| c.level_db).sum::<f32>() / (b - a) as f32;
                println!(
                    "    {:7.3} s, {:4.0} ms, level {level:6.1} dBFS, deepest {deepest:5.1} dB",
                    *a as f64 * step,
                    (b - a) as f64 * step * 1e3
                );
            }
        }
    }
    if std::env::var("TIMELINE").is_ok() {
        for (n, chunk) in columns.chunks(8).enumerate() {
            let m = |f: &dyn Fn(&Column) -> f32| chunk.iter().map(f).sum::<f32>() / chunk.len() as f32;
            let kinds = chunk.iter().fold(0, |k, c| k | c.kinds);
            let letters: String = [
                (kind::VOICE, 'V'),
                (kind::BREATH, 'B'),
                (kind::SIBILANT, 'S'),
                (kind::POP, 'P'),
                (kind::GAP, 'G'),
                (kind::CLICK, 'C'),
            ]
            .iter()
            .map(|(bit, letter)| if kinds & bit != 0 { *letter } else { '.' })
            .collect();
            println!(
                "{:6.2} s  level {:6.1}  voicing {:.2}  tilt {:6.1}  noise {:5.1}  {letters}",
                n as f64 * 8.0 * step,
                m(&|c| c.level_db),
                m(&|c| c.voicing),
                m(&|c| c.tilt_db),
                m(&|c| c.noise_db)
            );
        }
    }
    let mean = |f: &dyn Fn(&Column) -> f32, bit: u8| {
        let picked: Vec<f32> = columns.iter().filter(|c| c.kinds & bit != 0).map(f).collect();
        picked.iter().sum::<f32>() / picked.len().max(1) as f32
    };
    println!(
        "noise gain: {:.1} dB on notes, {:.1} dB in gaps",
        mean(&|c| c.noise_db, kind::VOICE),
        mean(&|c| c.noise_db, kind::GAP)
    );
    println!(
        "level: {:.1} dBFS on notes, {:.1} dBFS in gaps",
        mean(&|c| c.level_db, kind::VOICE),
        mean(&|c| c.level_db, kind::GAP)
    );
}
